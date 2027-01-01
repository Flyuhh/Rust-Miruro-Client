//! Builds the bar from AppKit controls, beside the window's own buttons.

use std::cell::Cell;

use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::Retained,
    runtime::{AnyObject, NSObjectProtocol},
    sel,
};
use objc2_app_kit::{
    NSBezierPath, NSButton, NSCellImagePosition, NSColor, NSEvent, NSFont, NSImage, NSImageScaling,
    NSImageView, NSLineBreakMode, NSTextField, NSView,
};
use objc2_foundation::{NSData, NSPoint, NSRect, NSSize, NSString};
use tao::{event_loop::EventLoopProxy, platform::macos::WindowExtMacOS, window::Window};

use super::{HEIGHT, Look, Rgb};
use crate::Action;

/// Symbol, description and tag of each button.
const BUTTONS: [(&str, &str); 5] = [
    ("chevron.left", "Back (⌘[)"),
    ("chevron.right", "Forward (⌘])"),
    ("house", "Home (⇧⌘H)"),
    ("pin", "Keep on top (⇧⌘T)"),
    ("", "Download the new version"), // Has its own picture.
];
const BUTTON_WIDTH: f64 = 32.0;
/// Room for the close, minimize and zoom buttons.
const WINDOW_BUTTONS: f64 = 76.0;

struct Ivars {
    proxy: EventLoopProxy<Action>,
    color: Cell<Rgb>,
}

define_class!(
    // SAFETY: NSView has no subclassing requirements, and this type has no Drop.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    struct BarView;

    unsafe impl NSObjectProtocol for BarView {}

    impl BarView {
        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            color(self.ivars().color.get()).setFill();
            NSBezierPath::fillRect(self.bounds());
        }

        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _event: Option<&NSEvent>) -> bool {
            true
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            if event.clickCount() == 2 {
                self.send(Action::ToggleMaximize);
            } else if let Some(window) = self.window() {
                window.performWindowDragWithEvent(event);
            }
        }

        #[unsafe(method(pressed:))]
        fn pressed(&self, sender: &NSButton) {
            self.send(match sender.tag() {
                0 => Action::Back,
                1 => Action::Forward,
                2 => Action::Home,
                3 => Action::TogglePin,
                _ => Action::Download,
            });
        }
    }
);

impl BarView {
    fn send(&self, action: Action) {
        let _ = self.ivars().proxy.send_event(action);
    }
}

pub struct NativeBar {
    view: Retained<BarView>,
    buttons: [Retained<NSButton>; 5],
    logo: Retained<NSImageView>,
    title: Retained<NSTextField>,
}

impl NativeBar {
    pub fn new(window: &Window, look: Look, proxy: EventLoopProxy<Action>) -> Self {
        let mtm = MainThreadMarker::new().expect("windows are created on the main thread");
        let ivars = Ivars {
            proxy,
            color: Cell::new(look.color),
        };
        let this = BarView::alloc(mtm).set_ivars(ivars);
        let view: Retained<BarView> = unsafe { msg_send![super(this), init] };

        let buttons: [Retained<NSButton>; 5] = std::array::from_fn(|index| {
            let (symbol, help) = BUTTONS[index];
            let target: &AnyObject = view.as_ref();
            let button = unsafe {
                NSButton::buttonWithTitle_target_action(
                    &NSString::new(),
                    Some(target),
                    Some(sel!(pressed:)),
                    mtm,
                )
            };
            button.setTag(index as isize);
            button.setBordered(false);
            button.setImagePosition(NSCellImagePosition::ImageOnly);
            button.setImage(symbol_image(symbol, help).as_deref());
            button.setToolTip(Some(&NSString::from_str(help)));
            view.addSubview(&button);
            button
        });

        let download = template(include_bytes!("../../assets/download.png"), 15.0);
        buttons[4].setImage(download.as_deref());

        let logo = NSImageView::new(mtm);
        logo.setImage(template(include_bytes!("../../assets/logo.png"), 18.0).as_deref());
        logo.setImageScaling(NSImageScaling::ScaleProportionallyUpOrDown);
        view.addSubview(&logo);

        let title = NSTextField::labelWithString(&NSString::new(), mtm);
        title.setFont(Some(&NSFont::boldSystemFontOfSize(13.0)));
        title.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
        view.addSubview(&title);

        // SAFETY: tao returns the window's live content view.
        let parent = unsafe { &*window.ns_view().cast::<NSView>() };
        parent.addSubview(&view);

        let bar = Self {
            view,
            buttons,
            logo,
            title,
        };
        bar.update(look);
        bar
    }

    /// The height is only used to tell whether the bar is shown.
    pub fn set_height(&self, height: u32) {
        self.view.setHidden(height == 0);
        self.arrange();
    }

    pub fn update(&self, look: Look) {
        let light = look.is_light();
        let pick = |dark: Rgb, bright: Rgb| color(if light { bright } else { dark });
        let text = pick((242, 242, 242), (17, 17, 17));
        let icon = pick((168, 168, 168), (85, 85, 85));

        for button in &self.buttons {
            button.setContentTintColor(Some(&icon));
        }
        if look.pinned {
            self.buttons[3].setContentTintColor(Some(&color((127, 120, 240))));
        }
        self.buttons[0].setEnabled(look.back);
        self.buttons[1].setEnabled(look.forward);
        self.buttons[4].setHidden(!look.update);
        self.logo.setContentTintColor(Some(&text));
        self.title.setTextColor(Some(&text));
        self.title.setStringValue(&NSString::from_str(&look.title));
        self.view.ivars().color.set(look.color);
        self.view.setNeedsDisplay(true);
        self.arrange();
    }

    fn arrange(&self) {
        // SAFETY: the parent is the content view this was added to.
        let Some(parent) = (unsafe { self.view.superview() }) else {
            return;
        };
        let size = parent.frame().size;
        let top = if parent.isFlipped() {
            0.0
        } else {
            size.height - HEIGHT
        };
        self.view.setFrame(rect(0.0, top, size.width, HEIGHT));

        let lefts = [
            WINDOW_BUTTONS,
            WINDOW_BUTTONS + BUTTON_WIDTH,
            size.width - 6.0 - 2.0 * BUTTON_WIDTH,
            size.width - 6.0 - BUTTON_WIDTH,
            size.width - 6.0 - 3.0 * BUTTON_WIDTH,
        ];
        for (button, left) in self.buttons.iter().zip(lefts) {
            button.setFrame(rect(left, 0.0, BUTTON_WIDTH, HEIGHT));
        }

        let (logo, gap) = (18.0, 8.0);
        let margin = WINDOW_BUTTONS + 3.0 * BUTTON_WIDTH + 10.0;
        let room = (size.width - 2.0 * margin - logo - gap).max(0.0);
        self.title.sizeToFit();
        let natural = self.title.frame().size;
        let width = natural.width.min(room);
        let left = (size.width - logo - gap - width) / 2.0;
        self.logo
            .setFrame(rect(left, (HEIGHT - logo) / 2.0, logo, logo));
        self.title.setFrame(rect(
            left + logo + gap,
            (HEIGHT - natural.height) / 2.0,
            width,
            natural.height,
        ));
    }
}

impl Drop for NativeBar {
    fn drop(&mut self) {
        self.view.removeFromSuperview();
    }
}

fn rect(x: f64, y: f64, width: f64, height: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(width, height))
}

fn color((r, g, b): Rgb) -> Retained<NSColor> {
    let part = |value: u8| f64::from(value) / 255.0;
    NSColor::colorWithSRGBRed_green_blue_alpha(part(r), part(g), part(b), 1.0)
}

/// A template image takes on the tint colour.
fn template(png: &[u8], size: f64) -> Option<Retained<NSImage>> {
    let image = NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(png))?;
    image.setTemplate(true);
    image.setSize(NSSize::new(size, size));
    Some(image)
}

fn symbol_image(name: &str, description: &str) -> Option<Retained<NSImage>> {
    NSImage::imageWithSystemSymbolName_accessibilityDescription(
        &NSString::from_str(name),
        Some(&NSString::from_str(description)),
    )
}
