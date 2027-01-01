//! Draws the bar with GDI straight onto the app window and tells Windows which
//! parts are caption, maximize button and so on, so dragging, double-click,
//! the system menu and snap layouts are the real ones.

use std::{
    cell::{Cell, RefCell},
    mem::size_of,
};

use tao::{event_loop::EventLoopProxy, platform::windows::WindowExtWindows, window::Window};
use windows::{
    Win32::{
        Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM},
        Graphics::Gdi::*,
        UI::{
            Controls::{
                SetWindowTheme, TOOLTIPS_CLASSW, TTF_SUBCLASS, TTM_ADDTOOLW, TTM_NEWTOOLRECTW,
                TTS_ALWAYSTIP, TTTOOLINFOW, WM_MOUSELEAVE,
            },
            HiDpi::GetDpiForWindow,
            Input::KeyboardAndMouse::{
                ReleaseCapture, SetCapture, TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT,
                TrackMouseEvent,
            },
            Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
            WindowsAndMessaging::*,
        },
    },
    core::{HSTRING, PCWSTR, PWSTR, w},
};

use super::{Look, Rgb};
use crate::Action;

const SUBCLASS_ID: usize = 0x4D49;
/// Square pictures stored as one opacity value per pixel.
const LOGO: &[u8; 128 * 128] = include_bytes!("../../assets/logo.alpha");
/// Rounder than the icon font's own download icon.
const DOWNLOAD: &[u8; 120 * 120] = include_bytes!("../../assets/download.alpha");

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Button {
    Back,
    Forward,
    Download,
    Home,
    Pin,
    Minimize,
    Maximize,
    Close,
}

/// Left edge and width of each button in logical pixels. Negative positions
/// count from the right edge of the window.
const BUTTONS: [(Button, i32, i32); 8] = [
    (Button::Back, 0, 32),
    (Button::Forward, 32, 32),
    (Button::Download, -217, 32),
    (Button::Home, -185, 32),
    (Button::Pin, -153, 32),
    (Button::Minimize, -108, 36),
    (Button::Maximize, -72, 36),
    (Button::Close, -36, 36),
];
const DIVIDER: i32 = -115;

impl Button {
    fn tooltip(self) -> Option<PCWSTR> {
        Some(match self {
            Self::Back => w!("Back (Alt+Left)"),
            Self::Forward => w!("Forward (Alt+Right)"),
            Self::Download => w!("Download the new version"),
            Self::Home => w!("Home (Alt+Home)"),
            Self::Pin => w!("Keep on top (F9)"),
            Self::Minimize => w!("Minimize"),
            Self::Close => w!("Close"),
            // Windows shows the snap layouts here.
            Self::Maximize => return None,
        })
    }

    fn action(self) -> Action {
        match self {
            Self::Back => Action::Back,
            Self::Forward => Action::Forward,
            Self::Download => Action::Download,
            Self::Home => Action::Home,
            Self::Pin => Action::TogglePin,
            Self::Minimize => Action::Minimize,
            Self::Maximize => Action::ToggleMaximize,
            Self::Close => Action::Close,
        }
    }

    /// Characters of the icon font that ships with Windows.
    fn glyph(self, look: &Look) -> Option<u16> {
        Some(match self {
            Self::Back => 0xE72B,
            Self::Forward => 0xE72A,
            Self::Download => return None,
            Self::Home => 0xE80F,
            Self::Pin if look.pinned => 0xE841,
            Self::Pin => 0xE718,
            Self::Minimize => 0xE921,
            Self::Maximize if look.maximized => 0xE923,
            Self::Maximize => 0xE922,
            Self::Close => 0xE8BB,
        })
    }

    fn visible(self, look: &Look) -> bool {
        self != Self::Download || look.update
    }

    fn enabled(self, look: &Look) -> bool {
        match self {
            Self::Back => look.back,
            Self::Forward => look.forward,
            _ => true,
        }
    }
}

/// Horizontal range of a button in physical pixels.
fn span(left: i32, width: i32, window_width: i32, dpi: i32) -> (i32, i32) {
    let start = if left < 0 { window_width } else { 0 };
    (start + scale(left, dpi), start + scale(left + width, dpi))
}

fn scale(value: i32, dpi: i32) -> i32 {
    (f64::from(value * dpi) / 96.0).round() as i32
}

fn button_at(x: i32, window_width: i32, dpi: i32) -> Option<Button> {
    // The right-hand group wins when a very narrow window makes them overlap.
    BUTTONS.iter().rev().find_map(|&(button, left, width)| {
        let (start, end) = span(left, width, window_width, dpi);
        (start..end).contains(&x).then_some(button)
    })
}

struct Bar {
    hwnd: HWND,
    proxy: EventLoopProxy<Action>,
    look: RefCell<Look>,
    /// Physical height; zero in fullscreen.
    height: Cell<i32>,
    hover: Cell<Option<Button>>,
    pressed: Cell<Option<Button>>,
    tooltip: HWND,
}

/// Boxed so that Windows can keep a pointer to it.
pub struct NativeBar(Box<Bar>);

impl NativeBar {
    pub fn new(window: &Window, look: Look, proxy: EventLoopProxy<Action>) -> Self {
        let hwnd = HWND(window.hwnd() as _);
        let bar = Box::new(Bar {
            hwnd,
            proxy,
            look: RefCell::new(look),
            height: Cell::new(0),
            hover: Cell::new(None),
            pressed: Cell::new(None),
            tooltip: create_tooltips(hwnd),
        });
        let data = &*bar as *const Bar as usize;
        let _ = unsafe { SetWindowSubclass(hwnd, Some(bar_proc), SUBCLASS_ID, data) };
        Self(bar)
    }

    pub fn set_height(&self, height: u32) {
        self.0.height.set(height as i32);
        self.0.place_tooltips();
        self.0.redraw();
    }

    pub fn update(&self, look: Look) {
        if *self.0.look.borrow() != look {
            self.0.look.replace(look);
            self.0.place_tooltips();
            self.0.redraw();
        }
    }
}

impl Drop for NativeBar {
    fn drop(&mut self) {
        unsafe {
            let _ = RemoveWindowSubclass(self.0.hwnd, Some(bar_proc), SUBCLASS_ID);
            let _ = DestroyWindow(self.0.tooltip);
        }
    }
}

impl Bar {
    fn width(&self) -> i32 {
        let mut rect = RECT::default();
        let _ = unsafe { GetClientRect(self.hwnd, &mut rect) };
        rect.right
    }

    fn dpi(&self) -> i32 {
        unsafe { GetDpiForWindow(self.hwnd) as i32 }
    }

    fn area(&self) -> RECT {
        RECT {
            left: 0,
            top: 0,
            right: self.width(),
            bottom: self.height.get(),
        }
    }

    fn redraw(&self) {
        let _ = unsafe { InvalidateRect(Some(self.hwnd), Some(&self.area()), false) };
    }

    /// The button shown at this distance from the left edge.
    fn button(&self, x: i32) -> Option<Button> {
        button_at(x, self.width(), self.dpi()).filter(|b| b.visible(&self.look.borrow()))
    }

    /// The usable button at a point in client coordinates.
    fn hit(&self, x: i32, y: i32) -> Option<Button> {
        if !(0..self.height.get()).contains(&y) {
            return None;
        }
        self.button(x).filter(|b| b.enabled(&self.look.borrow()))
    }

    fn set_hover(&self, button: Option<Button>) {
        if self.hover.replace(button) != button {
            self.redraw();
        }
    }

    fn click(&self, button: Button) {
        let _ = self.proxy.send_event(button.action());
    }

    fn track_leave(
        &self,
        extra: windows::Win32::UI::Input::KeyboardAndMouse::TRACKMOUSEEVENT_FLAGS,
    ) {
        let mut track = TRACKMOUSEEVENT {
            cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: TME_LEAVE | extra,
            hwndTrack: self.hwnd,
            dwHoverTime: 0,
        };
        let _ = unsafe { TrackMouseEvent(&mut track) };
    }

    fn place_tooltips(&self) {
        let (width, dpi) = (self.width(), self.dpi());
        for (index, &(button, left, size)) in BUTTONS.iter().enumerate() {
            let (left, right) = span(left, size, width, dpi);
            let mut tool = tool_info(self.hwnd, index);
            tool.rect = RECT {
                left,
                top: 0,
                right,
                bottom: if button.visible(&self.look.borrow()) {
                    self.height.get()
                } else {
                    0
                },
            };
            send_tool(self.tooltip, TTM_NEWTOOLRECTW, &tool);
        }
    }

    fn paint(&self) {
        let area = self.area();
        if area.right <= 0 || area.bottom <= 0 {
            return;
        }
        unsafe {
            let screen = GetDC(Some(self.hwnd));
            let memory = CreateCompatibleDC(Some(screen));
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: area.right,
                    biHeight: -area.bottom,
                    biPlanes: 1,
                    biBitCount: 32,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            if let Ok(bitmap) =
                CreateDIBSection(Some(memory), &info, DIB_RGB_COLORS, &mut bits, None, 0)
            {
                let previous = SelectObject(memory, bitmap.into());
                let count = (area.right * area.bottom) as usize;
                let pixels = std::slice::from_raw_parts_mut(bits.cast::<u32>(), count);
                self.draw(memory, area, pixels);
                let _ = GdiFlush();
                let _ = BitBlt(
                    screen,
                    0,
                    0,
                    area.right,
                    area.bottom,
                    Some(memory),
                    0,
                    0,
                    SRCCOPY,
                );
                SelectObject(memory, previous);
                let _ = DeleteObject(bitmap.into());
            }
            let _ = DeleteDC(memory);
            ReleaseDC(Some(self.hwnd), screen);
        }
    }

    unsafe fn draw(&self, dc: HDC, area: RECT, pixels: &mut [u32]) {
        let look = self.look.borrow();
        let dpi = self.dpi();
        let light = look.is_light();
        let pick = |dark: Rgb, bright: Rgb| if light { bright } else { dark };
        let text = pick((242, 242, 242), (17, 17, 17));
        let icon = pick((168, 168, 168), (85, 85, 85));
        let off = pick((76, 76, 76), (180, 180, 180));

        unsafe {
            fill(dc, area, look.color);
            SetBkMode(dc, TRANSPARENT);

            // Grey smoothing: ClearType leaves coloured edges on thin icons.
            let name = icon_font(dc);
            let icons = font(name, 15, 400, dpi, ANTIALIASED_QUALITY);
            let frame_icons = font(name, 10, 400, dpi, ANTIALIASED_QUALITY);
            let previous = SelectObject(dc, icons.into());
            for &(button, left, width) in &BUTTONS {
                if !button.visible(&look) {
                    continue;
                }
                let (left, right) = span(left, width, area.right, dpi);
                let mut rect = RECT {
                    left,
                    right,
                    ..area
                };
                let enabled = button.enabled(&look);
                let hover = enabled && self.hover.get() == Some(button);
                let framed = matches!(button, Button::Minimize | Button::Maximize | Button::Close);
                if hover && button == Button::Close {
                    fill(dc, rect, (218, 55, 60));
                } else if hover && framed {
                    fill(dc, rect, mix(look.color, text, 0.09));
                }
                let color = match button {
                    _ if !enabled => off,
                    Button::Close if hover => (255, 255, 255),
                    Button::Pin if look.pinned => (127, 120, 240),
                    _ if hover => text,
                    _ => icon,
                };
                SelectObject(dc, if framed { frame_icons } else { icons }.into());
                SetTextColor(dc, colorref(color));
                let flags = DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX;
                if let Some(glyph) = button.glyph(&look) {
                    DrawTextW(dc, &mut [glyph], &mut rect, flags);
                } else {
                    let size = scale(15, dpi);
                    let (x, y) = ((left + right - size) / 2, (area.bottom - size) / 2);
                    let _ = GdiFlush();
                    draw_mask(DOWNLOAD, pixels, area.right, x, y, size, color);
                }
            }

            let divider = span(DIVIDER, 1, area.right, dpi);
            let inset = scale(9, dpi);
            let line = RECT {
                left: divider.0,
                right: divider.1.max(divider.0 + 1),
                top: inset,
                bottom: area.bottom - inset,
            };
            fill(dc, line, mix(look.color, text, 0.14));

            // The title is centred in the window, clear of the buttons.
            let title_font = font(w!("Segoe UI"), 13, 600, dpi, CLEARTYPE_QUALITY);
            SelectObject(dc, title_font.into());
            let mut title: Vec<u16> = look.title.encode_utf16().collect();
            let mut size = SIZE::default();
            let _ = GetTextExtentPoint32W(dc, &title, &mut size);
            let (logo, gap) = (scale(18, dpi), scale(8, dpi));
            let side = if look.update { 227 } else { 195 };
            let room = area.right - 2 * scale(side, dpi) - logo - gap;
            if room > 0 {
                let width = size.cx.min(room);
                let left = (area.right - logo - gap - width) / 2;
                let mut rect = RECT {
                    left: left + logo + gap,
                    right: left + logo + gap + width + 1,
                    ..area
                };
                SetTextColor(dc, colorref(text));
                let flags = DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS;
                DrawTextW(dc, &mut title, &mut rect, flags);
                let _ = GdiFlush();
                draw_mask(
                    LOGO,
                    pixels,
                    area.right,
                    left,
                    (area.bottom - logo) / 2,
                    logo,
                    text,
                );
            }

            SelectObject(dc, previous);
            let _ = DeleteObject(icons.into());
            let _ = DeleteObject(frame_icons.into());
            let _ = DeleteObject(title_font.into());
        }
    }
}

/// Shrinks a picture by averaging, which keeps thin lines smooth.
fn draw_mask(
    mask: &[u8],
    pixels: &mut [u32],
    stride: i32,
    left: i32,
    top: i32,
    size: i32,
    color: Rgb,
) {
    let side = mask.len().isqrt();
    let edge = |i: i32| (i as usize * side) / size as usize;
    for y in 0..size {
        for x in 0..size {
            let (x0, x1) = (edge(x), edge(x + 1).max(edge(x) + 1));
            let (y0, y1) = (edge(y), edge(y + 1).max(edge(y) + 1));
            let sum: usize = (y0..y1)
                .flat_map(|row| &mask[row * side + x0..row * side + x1])
                .map(|&alpha| usize::from(alpha))
                .sum();
            let alpha = sum as f64 / ((x1 - x0) * (y1 - y0) * 255) as f64;
            let index = (top + y) * stride + left + x;
            if let Some(pixel) = pixels.get_mut(index as usize) {
                let under = ((*pixel >> 16) as u8, (*pixel >> 8) as u8, *pixel as u8);
                let (r, g, b) = mix(under, color, alpha);
                *pixel = u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b);
            }
        }
    }
}

fn mix(from: Rgb, to: Rgb, amount: f64) -> Rgb {
    let channel =
        |a: u8, b: u8| (f64::from(a) + (f64::from(b) - f64::from(a)) * amount).round() as u8;
    (
        channel(from.0, to.0),
        channel(from.1, to.1),
        channel(from.2, to.2),
    )
}

fn colorref((r, g, b): Rgb) -> COLORREF {
    COLORREF(u32::from(r) | u32::from(g) << 8 | u32::from(b) << 16)
}

unsafe fn fill(dc: HDC, rect: RECT, color: Rgb) {
    unsafe {
        let brush = CreateSolidBrush(colorref(color));
        FillRect(dc, &rect, brush);
        let _ = DeleteObject(brush.into());
    }
}

unsafe fn font(name: PCWSTR, size: i32, weight: i32, dpi: i32, quality: FONT_QUALITY) -> HFONT {
    unsafe {
        CreateFontW(
            -scale(size, dpi),
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            quality,
            0,
            name,
        )
    }
}

/// Windows 11 has the Fluent icons; Windows 10 has the same characters in MDL2.
unsafe fn icon_font(dc: HDC) -> PCWSTR {
    let fluent = w!("Segoe Fluent Icons");
    unsafe {
        let candidate = font(fluent, 11, 400, 96, DEFAULT_QUALITY);
        let previous = SelectObject(dc, candidate.into());
        let mut face = [0u16; 64];
        let length = GetTextFaceW(dc, Some(&mut face)) as usize;
        SelectObject(dc, previous);
        let _ = DeleteObject(candidate.into());
        let found = face[..length.min(64)].split(|&c| c == 0).next();
        if found == Some(fluent.as_wide()) {
            fluent
        } else {
            w!("Segoe MDL2 Assets")
        }
    }
}

fn create_tooltips(hwnd: HWND) -> HWND {
    let style = WS_POPUP | WINDOW_STYLE(TTS_ALWAYSTIP);
    let window = unsafe {
        CreateWindowExW(
            WS_EX_TOPMOST,
            TOOLTIPS_CLASSW,
            None,
            style,
            0,
            0,
            0,
            0,
            Some(hwnd),
            None,
            None,
            None,
        )
    };
    let Ok(window) = window else {
        return HWND::default();
    };
    let _ = unsafe { SetWindowTheme(window, w!("DarkMode_Explorer"), None) };
    for (index, (button, ..)) in BUTTONS.iter().enumerate() {
        if let Some(text) = button.tooltip() {
            let text = HSTRING::from(unsafe { text.to_hstring() });
            let mut tool = tool_info(hwnd, index);
            tool.lpszText = PWSTR(text.as_ptr().cast_mut());
            send_tool(window, TTM_ADDTOOLW, &tool);
        }
    }
    window
}

fn tool_info(hwnd: HWND, index: usize) -> TTTOOLINFOW {
    TTTOOLINFOW {
        // Without its last field, so that every version of the control accepts it.
        cbSize: std::mem::offset_of!(TTTOOLINFOW, lpReserved) as u32,
        uFlags: TTF_SUBCLASS,
        hwnd,
        uId: index,
        ..Default::default()
    }
}

fn send_tool(tooltip: HWND, message: u32, tool: &TTTOOLINFOW) {
    let tool = LPARAM(tool as *const TTTOOLINFOW as isize);
    unsafe { SendMessageW(tooltip, message, Some(WPARAM(0)), Some(tool)) };
}

fn point(lparam: LPARAM) -> POINT {
    POINT {
        x: i32::from(lparam.0 as i16),
        y: i32::from((lparam.0 >> 16) as i16),
    }
}

unsafe extern "system" fn bar_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    data: usize,
) -> LRESULT {
    // Valid until `NativeBar` is dropped, which removes this function first.
    let bar = unsafe { &*(data as *const Bar) };
    let pass = || unsafe { DefSubclassProc(hwnd, message, wparam, lparam) };
    let on_maximize = wparam.0 as u32 == HTMAXBUTTON;

    match message {
        WM_PAINT => {
            let result = pass();
            bar.paint();
            return result;
        }
        WM_NCHITTEST => {
            let result = pass();
            let mut at = point(lparam);
            let _ = unsafe { ScreenToClient(hwnd, &mut at) };
            if result.0 as u32 != HTCLIENT || !(0..bar.height.get()).contains(&at.y) {
                return result;
            }
            let area = match bar.button(at.x) {
                Some(Button::Maximize) => HTMAXBUTTON,
                Some(_) => HTCLIENT,
                None => HTCAPTION,
            };
            return LRESULT(area as isize);
        }
        // The maximize button belongs to the window frame, so it has its own messages.
        WM_NCMOUSEMOVE => {
            bar.set_hover(on_maximize.then_some(Button::Maximize));
            bar.track_leave(TME_NONCLIENT);
        }
        WM_NCMOUSELEAVE if bar.hover.get() == Some(Button::Maximize) => bar.set_hover(None),
        WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK if on_maximize => {
            bar.pressed.set(Some(Button::Maximize));
            return LRESULT(0);
        }
        WM_NCLBUTTONUP if on_maximize => {
            if bar.pressed.take() == Some(Button::Maximize) {
                bar.click(Button::Maximize);
            }
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let at = point(lparam);
            bar.set_hover(bar.hit(at.x, at.y));
            bar.track_leave(Default::default());
        }
        WM_MOUSELEAVE if bar.hover.get() != Some(Button::Maximize) => bar.set_hover(None),
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            let at = point(lparam);
            bar.pressed.set(bar.hit(at.x, at.y));
            unsafe { SetCapture(hwnd) };
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            let _ = unsafe { ReleaseCapture() };
            let at = point(lparam);
            if let Some(button) = bar.pressed.take()
                && bar.hit(at.x, at.y) == Some(button)
            {
                bar.click(button);
            }
            return LRESULT(0);
        }
        _ => {}
    }
    pass()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_buttons_at_any_scale() {
        for dpi in [96, 144, 192] {
            let width = scale(1000, dpi);
            let at = |x: i32| button_at(scale(x, dpi), width, dpi);
            assert_eq!(at(10), Some(Button::Back));
            assert_eq!(at(40), Some(Button::Forward));
            assert_eq!(at(500), None);
            assert_eq!(at(1000 - 200), Some(Button::Download));
            assert_eq!(at(1000 - 170), Some(Button::Home));
            assert_eq!(at(1000 - 140), Some(Button::Pin));
            assert_eq!(at(1000 - 90), Some(Button::Minimize));
            assert_eq!(at(1000 - 50), Some(Button::Maximize));
            assert_eq!(at(999), Some(Button::Close));
        }
    }

    #[test]
    fn buttons_do_not_overlap() {
        let mut spans: Vec<_> = BUTTONS
            .iter()
            .map(|&(_, left, width)| span(left, width, 420, 96))
            .collect();
        spans.sort();
        assert!(spans.windows(2).all(|pair| pair[0].1 <= pair[1].0));
    }
}
