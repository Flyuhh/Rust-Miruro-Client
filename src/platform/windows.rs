//! Windows: WebView2 events, the borderless window and the system browser.

use std::{
    env, fs, io,
    path::{Path, PathBuf},
    process::Command,
};

use tao::{
    event_loop::EventLoopProxy,
    platform::windows::{IconExtWindows, WindowBuilderExtWindows, WindowExtWindows},
    window::{Icon, Window, WindowBuilder},
};
use webview2_com::{
    AcceleratorKeyPressedEventHandler, ContainsFullScreenElementChangedEventHandler,
    HistoryChangedEventHandler,
    Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN, COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN,
        ICoreWebView2_3, ICoreWebView2_8,
    },
    TrySuspendCompletedHandler,
};
use windows::{
    Win32::Foundation::HWND,
    Win32::UI::{
        Controls::{
            TASKDIALOG_BUTTON, TASKDIALOGCONFIG, TDF_ALLOW_DIALOG_CANCELLATION,
            TDF_POSITION_RELATIVE_TO_WINDOW, TaskDialogIndirect,
        },
        Input::KeyboardAndMouse::{GetKeyState, VK_F9, VK_F11, VK_HOME, VK_MENU},
        Shell::ShellExecuteW,
        WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW, SW_SHOWNORMAL},
    },
    core::{BOOL, HSTRING, Interface, PCWSTR, w},
};
use wry::{MemoryUsageLevel, WebView, WebViewBuilder, WebViewBuilderExtWindows, WebViewExtWindows};

use crate::{
    Action,
    links::{Target, decide},
    update::Version,
};

/// The last one makes the JavaScript engine favour memory over peak speed, which
/// saves about 50 MB. Setting any replaces wry's own, so those come first.
const BROWSER_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection \
    --autoplay-policy=no-user-gesture-required \
    --js-flags=--optimize-for-size";

pub fn data_dir() -> Option<PathBuf> {
    Some(PathBuf::from(env::var_os("LOCALAPPDATA")?).join("MiruroClient"))
}

pub fn show_error(error: &str) {
    let text = HSTRING::from(format!(
        "Miruro could not start.\n\n{error}\n\nCheck that the Microsoft Edge WebView2 Runtime is installed."
    ));
    unsafe { MessageBoxW(None, &text, w!("Miruro"), MB_OK | MB_ICONERROR) };
}

pub fn show_update_error(window: &Window, error: &str) {
    let text = HSTRING::from(format!("Miruro could not be updated.\n\n{error}"));
    let owner = HWND(window.hwnd() as _);
    unsafe { MessageBoxW(Some(owner), &text, w!("Miruro"), MB_OK | MB_ICONERROR) };
}

/// Sends `Action::Install` if the user wants the new version now.
pub fn ask_to_install(window: &Window, version: Version, proxy: EventLoopProxy<Action>) {
    const INSTALL: i32 = 100;
    const LATER: i32 = 101;
    let heading = HSTRING::from(format!("Miruro {version} is ready"));
    let button = |id, text| TASKDIALOG_BUTTON {
        nButtonID: id,
        pszButtonText: text,
    };
    let buttons = [
        button(INSTALL, w!("Quit and install")),
        button(LATER, w!("Later")),
    ];
    let config = TASKDIALOGCONFIG {
        cbSize: size_of::<TASKDIALOGCONFIG>() as u32,
        hwndParent: HWND(window.hwnd() as _),
        dwFlags: TDF_ALLOW_DIALOG_CANCELLATION | TDF_POSITION_RELATIVE_TO_WINDOW,
        pszWindowTitle: w!("Miruro"),
        pszMainInstruction: PCWSTR(heading.as_ptr()),
        pszContent: w!(
            "Miruro will close, update itself and open again.\nIf you choose Later, click the download button when you are ready."
        ),
        cButtons: buttons.len() as u32,
        pButtons: buttons.as_ptr(),
        nDefaultButton: INSTALL,
        ..Default::default()
    };
    let mut choice = 0;
    let shown = unsafe { TaskDialogIndirect(&config, Some(&mut choice), None, None) };
    if shown.is_ok() && choice == INSTALL {
        let _ = proxy.send_event(Action::Install);
    }
}

/// The release is a single program, so there is nothing to unpack.
pub fn unpack(download: &Path, _: &Path) -> io::Result<PathBuf> {
    Ok(download.to_owned())
}

pub fn app_path() -> io::Result<PathBuf> {
    env::current_exe()
}

pub fn copy_app(from: &Path, to: &Path) -> io::Result<()> {
    fs::copy(from, to).map(drop)
}

pub fn start(app: &Path) -> io::Result<()> {
    Command::new(app).spawn().map(drop)
}

/// The app draws its own title bar; the shadow keeps native resizing.
pub fn style_window(builder: WindowBuilder) -> WindowBuilder {
    builder
        .with_decorations(false)
        .with_undecorated_shadow(true)
        .with_window_icon(Icon::from_resource(1, None).ok())
}

/// Windows has no app menu: the title bar and shortcuts cover everything.
pub fn create_menu(_: EventLoopProxy<Action>) -> wry::Result<()> {
    Ok(())
}

/// Also the place where the browser options are set.
pub fn filter_navigation(
    builder: WebViewBuilder<'_>,
    _: EventLoopProxy<Action>,
) -> WebViewBuilder<'_> {
    builder
        .with_additional_browser_args(BROWSER_ARGS)
        .with_navigation_handler(|url| match decide("page", &url) {
            Target::Site | Target::SignIn => true,
            Target::Browser => {
                open_in_browser(&url);
                false
            }
            Target::Blocked => url == "about:blank",
        })
}

/// Asks the page whether a video is running, muted ones included, and sends
/// `Action::Sleep` if not. Sound from embedded players is checked separately.
pub fn sleep_if_quiet(site: &WebView, proxy: EventLoopProxy<Action>) {
    if is_playing_audio(site) {
        return;
    }
    let playing = "[...document.querySelectorAll('video, audio')].some(m => !m.paused)";
    let _ = site.evaluate_script_with_callback(playing, move |playing| {
        if playing == "false" {
            let _ = proxy.send_event(Action::Sleep);
        }
    });
}

fn is_playing_audio(site: &WebView) -> bool {
    let mut playing = BOOL::default();
    let known = site
        .webview()
        .cast::<ICoreWebView2_8>()
        .and_then(|core| unsafe { core.IsDocumentPlayingAudio(&mut playing) });
    // Without an answer, assume something is playing and leave the page alone.
    known.is_err() || playing.as_bool()
}

/// Pauses the page and lets the browser give its memory back to Windows.
pub fn sleep(site: &WebView) {
    let _ = site.set_memory_usage_level(MemoryUsageLevel::Low);
    // Only a hidden page can be suspended.
    let _ = site.set_visible(false);
    if let Ok(core) = site.webview().cast::<ICoreWebView2_3>() {
        let done = TrySuspendCompletedHandler::create(Box::new(|_, _| Ok(())));
        let _ = unsafe { core.TrySuspend(&done) };
    }
}

/// Showing the page again also resumes it.
pub fn wake(site: &WebView) {
    let _ = site.set_visible(true);
    let _ = site.set_memory_usage_level(MemoryUsageLevel::Normal);
}

pub fn watch_site(site: &WebView, proxy: EventLoopProxy<Action>) -> wry::Result<()> {
    watch_history(site, proxy.clone())?;
    watch_fullscreen(site, proxy.clone())?;
    watch_shortcuts(site, proxy)
}

/// Keeps the back and forward buttons up to date.
fn watch_history(webview: &WebView, proxy: EventLoopProxy<Action>) -> wry::Result<()> {
    let handler = HistoryChangedEventHandler::create(Box::new(move |_, _| {
        let _ = proxy.send_event(Action::Refresh);
        Ok(())
    }));
    let mut token = 0;
    unsafe { webview.webview().add_HistoryChanged(&handler, &mut token)? };
    Ok(())
}

/// WebView2 only stretches a fullscreen video to its own window, so the app
/// has to make that window cover the screen.
fn watch_fullscreen(webview: &WebView, proxy: EventLoopProxy<Action>) -> wry::Result<()> {
    let handler =
        ContainsFullScreenElementChangedEventHandler::create(Box::new(move |sender, _| {
            if let Some(sender) = sender {
                let mut on = BOOL::default();
                unsafe { sender.ContainsFullScreenElement(&mut on)? };
                let _ = proxy.send_event(Action::PageFullscreen(on.as_bool()));
            }
            Ok(())
        }));
    let mut token = 0;
    unsafe {
        webview
            .webview()
            .add_ContainsFullScreenElementChanged(&handler, &mut token)?
    };
    Ok(())
}

/// Handled natively so the keys work even while an embedded player has focus.
fn watch_shortcuts(webview: &WebView, proxy: EventLoopProxy<Action>) -> wry::Result<()> {
    let handler = AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
        let Some(args) = args else { return Ok(()) };
        let (mut kind, mut key) = (Default::default(), 0);
        unsafe {
            args.KeyEventKind(&mut kind)?;
            args.VirtualKey(&mut key)?;
        }
        if kind != COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN
            && kind != COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN
        {
            return Ok(());
        }
        let alt = unsafe { GetKeyState(VK_MENU.0.into()) } < 0;
        let action = match key as u16 {
            k if k == VK_F11.0 => Action::ToggleFullscreen,
            k if k == VK_F9.0 => Action::TogglePin,
            k if k == VK_HOME.0 && alt => Action::Home,
            _ => return Ok(()),
        };
        unsafe { args.SetHandled(true)? };
        let mut status = Default::default();
        unsafe { args.PhysicalKeyStatus(&mut status)? };
        if !status.WasKeyDown.as_bool() {
            let _ = proxy.send_event(action);
        }
        Ok(())
    }));
    let mut token = 0;
    unsafe {
        webview
            .controller()
            .add_AcceleratorKeyPressed(&handler, &mut token)?
    };
    Ok(())
}

/// Only called with addresses that `classify` recognised.
pub fn open_in_browser(url: &str) {
    let url = HSTRING::from(url);
    unsafe { ShellExecuteW(None, w!("open"), &url, None, None, SW_SHOWNORMAL) };
}
