//! macOS: the app menu, the native window buttons and the system browser.

use std::{
    env, fs, io,
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, Mutex},
};

use block2::RcBlock;
use muda::{Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use objc2::{MainThreadMarker, rc::Retained};
use objc2_app_kit::{NSAlert, NSAlertFirstButtonReturn, NSModalResponse, NSWindow};
use objc2_foundation::NSString;
use tao::{
    dpi::LogicalPosition,
    event_loop::EventLoopProxy,
    platform::macos::{WindowBuilderExtMacOS, WindowExtMacOS},
    window::{Window, WindowBuilder},
};
use wry::{PageLoadEvent, WebView, WebViewBuilder};

use crate::{
    Action,
    links::{Target, decide},
    update::Version,
};

pub fn data_dir() -> Option<PathBuf> {
    Some(PathBuf::from(env::var_os("HOME")?).join("Library/Application Support/MiruroClient"))
}

pub fn show_error(error: &str) {
    eprintln!("Miruro could not start: {error}");
}

pub fn show_update_error(window: &Window, error: &str) {
    let alert = create_alert("Miruro could not be updated", error);
    // SAFETY: tao returns the live window.
    let parent = unsafe { &*window.ns_window().cast::<NSWindow>() };
    alert.beginSheetModalForWindow_completionHandler(parent, None);
}

/// Sends `Action::Install` if the user wants the new version now.
pub fn ask_to_install(window: &Window, version: Version, proxy: EventLoopProxy<Action>) {
    let alert = create_alert(
        &format!("Miruro {version} is ready"),
        "Miruro will close, update itself and open again. If you choose Later, click the download button when you are ready.",
    );
    alert.addButtonWithTitle(&NSString::from_str("Quit and Install"));
    alert.addButtonWithTitle(&NSString::from_str("Later"));
    let answered = RcBlock::new(move |choice: NSModalResponse| {
        if choice == NSAlertFirstButtonReturn {
            let _ = proxy.send_event(Action::Install);
        }
    });
    // SAFETY: tao returns the live window.
    let parent = unsafe { &*window.ns_window().cast::<NSWindow>() };
    alert.beginSheetModalForWindow_completionHandler(parent, Some(&answered));
}

fn create_alert(heading: &str, text: &str) -> Retained<NSAlert> {
    let mtm = MainThreadMarker::new().expect("the event loop runs on the main thread");
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str(heading));
    alert.setInformativeText(&NSString::from_str(text));
    alert
}

/// Copies the app out of the downloaded disk image.
pub fn unpack(download: &Path, folder: &Path) -> io::Result<PathBuf> {
    let image = folder.join("image");
    let app = folder.join("Miruro.app");
    fs::create_dir_all(&image)?;
    let mut attach = Command::new("/usr/bin/hdiutil");
    attach.args([
        "attach",
        "-nobrowse",
        "-readonly",
        "-noautoopen",
        "-mountpoint",
    ]);
    finish(attach.arg(&image).arg(download))?;
    let copied = copy_app(&image.join("Miruro.app"), &app);
    let mut detach = Command::new("/usr/bin/hdiutil");
    let _ = finish(detach.args(["detach", "-force"]).arg(&image));
    copied?;
    let mut check = Command::new("/usr/bin/codesign");
    finish(check.args(["--verify", "--strict"]).arg(&app))?;
    Ok(app)
}

/// The bundle around the running program.
pub fn app_path() -> io::Result<PathBuf> {
    let program = env::current_exe()?;
    // macOS runs a freshly downloaded app from a hidden read-only copy.
    if program.to_string_lossy().contains("/AppTranslocation/") {
        return Err(io::Error::other(
            "Move Miruro to the Applications folder, open it from there and try again.",
        ));
    }
    program
        .ancestors()
        .nth(3)
        .filter(|path| path.extension().is_some_and(|extension| extension == "app"))
        .map(Path::to_owned)
        .ok_or_else(|| io::Error::other("Miruro.app was not found"))
}

pub fn copy_app(from: &Path, to: &Path) -> io::Result<()> {
    finish(Command::new("/usr/bin/ditto").arg(from).arg(to))
}

/// "-n" because the old version is still closing.
pub fn start(app: &Path) -> io::Result<()> {
    finish(Command::new("/usr/bin/open").arg("-n").arg(app))
}

fn finish(command: &mut Command) -> io::Result<()> {
    let output = command.output()?;
    if output.status.success() {
        return Ok(());
    }
    let reason = String::from_utf8_lossy(&output.stderr);
    Err(io::Error::other(reason.trim().to_owned()))
}

/// Keeps the native window buttons and lets the title bar fill in behind them.
pub fn style_window(builder: WindowBuilder) -> WindowBuilder {
    builder
        .with_titlebar_transparent(true)
        .with_title_hidden(true)
        .with_fullsize_content_view(true)
        .with_traffic_light_inset(LogicalPosition::new(12.0, 17.0))
}

/// Copy, paste and the other standard shortcuts only exist through this menu.
pub fn create_menu(proxy: EventLoopProxy<Action>) -> Result<Menu, muda::Error> {
    let item =
        |id: &str, text: &str, keys: &str| MenuItem::with_id(id, text, true, keys.parse().ok());
    let line = PredefinedMenuItem::separator;

    let menu = Menu::with_items(&[
        &Submenu::with_items(
            "Miruro",
            true,
            &[
                &PredefinedMenuItem::about(None, None),
                &line(),
                &PredefinedMenuItem::hide(None),
                &PredefinedMenuItem::hide_others(None),
                &line(),
                &item("close", "Quit Miruro", "Cmd+Q"),
            ],
        )?,
        &Submenu::with_items(
            "Edit",
            true,
            &[
                &PredefinedMenuItem::undo(None),
                &PredefinedMenuItem::redo(None),
                &line(),
                &PredefinedMenuItem::cut(None),
                &PredefinedMenuItem::copy(None),
                &PredefinedMenuItem::paste(None),
                &PredefinedMenuItem::select_all(None),
            ],
        )?,
        &Submenu::with_items(
            "View",
            true,
            &[
                &item("home", "Home", "Cmd+Shift+H"),
                &item("back", "Back", "Cmd+["),
                &item("forward", "Forward", "Cmd+]"),
                &item("reload", "Reload", "Cmd+R"),
                &line(),
                &item("fullscreen", "Toggle Full Screen", "Cmd+Ctrl+F"),
                &item("pin", "Keep on Top", "Cmd+Shift+T"),
            ],
        )?,
        &Submenu::with_items(
            "Window",
            true,
            &[
                &PredefinedMenuItem::minimize(None),
                &PredefinedMenuItem::close_window(None),
            ],
        )?,
    ])?;
    menu.init_for_nsapp();

    let proxy = Mutex::new(proxy);
    MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
        let action = match event.id().as_ref() {
            "home" => Action::Home,
            "back" => Action::Back,
            "forward" => Action::Forward,
            "reload" => Action::Reload,
            "fullscreen" => Action::ToggleFullscreen,
            "pin" => Action::TogglePin,
            "close" => Action::Close,
            _ => return,
        };
        if let Ok(proxy) = proxy.lock() {
            let _ = proxy.send_event(action);
        }
    })));
    Ok(menu)
}

/// WebKit asks about embedded frames too, without saying which is which, so
/// refusing unknown addresses up front would break the video players. Frames
/// are let through, and the main page turns back if it lands somewhere unknown.
pub fn filter_navigation(
    builder: WebViewBuilder<'_>,
    proxy: EventLoopProxy<Action>,
) -> WebViewBuilder<'_> {
    builder
        .with_navigation_handler(|url| {
            ["https:", "http:", "about:", "blob:", "data:"]
                .iter()
                .any(|scheme| url.starts_with(scheme))
        })
        .with_on_page_load_handler(move |event, url| {
            let action = match (event, decide("page", &url)) {
                (PageLoadEvent::Started, Target::Browser) => {
                    open_in_browser(&url);
                    Action::Back
                }
                (PageLoadEvent::Started, Target::Blocked) if url.starts_with("http") => {
                    Action::Back
                }
                _ => Action::Refresh,
            };
            let _ = proxy.send_event(action);
        })
}

/// macOS already slows down pages in minimized windows by itself.
pub fn sleep_if_quiet(_: &WebView, _: EventLoopProxy<Action>) {}

pub fn sleep(_: &WebView) {}

pub fn wake(_: &WebView) {}

/// WebKit handles fullscreen video itself and the menu handles shortcuts.
pub fn watch_site(_: &WebView, _: EventLoopProxy<Action>) -> wry::Result<()> {
    Ok(())
}

/// Only called with addresses that `classify` recognised.
pub fn open_in_browser(url: &str) {
    let _ = Command::new("/usr/bin/open").arg(url).spawn();
}
