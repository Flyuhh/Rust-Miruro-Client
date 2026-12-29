//! macOS: the app menu, the native window buttons and the system browser.

use std::{
    env,
    path::PathBuf,
    process::Command,
    sync::{Arc, Mutex},
};

use muda::{Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use tao::{
    dpi::LogicalPosition, event_loop::EventLoopProxy, platform::macos::WindowBuilderExtMacOS,
    window::WindowBuilder,
};
use wry::{PageLoadEvent, WebView, WebViewBuilder};

use crate::{
    Action,
    links::{Target, decide},
};

pub fn data_dir() -> Option<PathBuf> {
    Some(PathBuf::from(env::var_os("HOME")?).join("Library/Application Support/MiruroClient"))
}

pub fn show_error(error: &str) {
    eprintln!("Miruro could not start: {error}");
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

pub fn style_title_bar(builder: WebViewBuilder<'_>) -> WebViewBuilder<'_> {
    builder.with_accept_first_mouse(true)
}

/// WebKit handles fullscreen video itself and the menu handles shortcuts.
pub fn watch_site(_: &WebView, _: EventLoopProxy<Action>) -> wry::Result<()> {
    Ok(())
}

pub fn watch_shortcuts(_: &WebView, _: EventLoopProxy<Action>) -> wry::Result<()> {
    Ok(())
}

/// Only called with http(s) addresses that `classify` recognised.
pub fn open_in_browser(url: &str) {
    let _ = Command::new("/usr/bin/open").arg(url).spawn();
}
