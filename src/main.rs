#![cfg_attr(windows, windows_subsystem = "windows")]

mod discord;
mod links;
#[cfg_attr(windows, path = "platform/windows.rs")]
#[cfg_attr(target_os = "macos", path = "platform/macos.rs")]
mod platform;
mod state;
mod titlebar;
mod update;

use std::{error::Error, fs, path::PathBuf};

use discord::{Presence, Watching, parse_watching};
use links::{Target, decide};
use state::WindowState;
use tao::{
    dpi::{LogicalSize, PhysicalPosition, PhysicalSize},
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoop, EventLoopBuilder, EventLoopProxy},
    window::{Fullscreen, Theme, Window, WindowBuilder},
};
use titlebar::{Look, Rgb, TitleBar, parse_color};
use update::{Update, Version};
use wry::{NewWindowResponse, WebContext, WebView, WebViewBuilder};

/// Official address that redirects to whichever Miruro domain is current.
const HOME: &str = "https://miruro.moe/";
/// The site's header colour in dark mode, used until the page reports its own.
const HEADER: Rgb = (14, 14, 14);
const BACKGROUND: (u8, u8, u8, u8) = (8, 8, 8, 255);

/// Some of these are only sent on one platform.
#[allow(dead_code)]
enum Action {
    Title(String),
    /// The colour at the top of the page changed.
    Color(Rgb),
    /// The episode on the page started, stopped or jumped.
    Watching(Option<Watching>),
    Open(String),
    Home,
    ToggleFullscreen,
    TogglePin,
    /// The page (normally the video player) entered or left fullscreen.
    PageFullscreen(bool),
    Back,
    Forward,
    Reload,
    /// A newer version of the app was released.
    Update(Version),
    /// The button for that version was clicked.
    Download,
    /// That version is ready to install, or the reason it is not.
    Downloaded(Version, Result<PathBuf, String>),
    /// The user agreed to quit and install it.
    Install,
    Minimize,
    ToggleMaximize,
    Close,
    /// Nothing is playing, so the page can sleep while the window is minimized.
    Sleep,
    /// Something shown in the title bar may have changed.
    Refresh,
}

fn main() {
    if let Err(error) = run() {
        platform::show_error(&error.to_string());
    }
}

fn run() -> Result<(), Box<dyn Error>> {
    let data_dir = platform::data_dir().ok_or("the user data folder was not found")?;
    fs::create_dir_all(&data_dir)?;
    let state_file = data_dir.join("window.txt");

    let event_loop = EventLoopBuilder::<Action>::with_user_event().build();
    let _menu = platform::create_menu(event_loop.create_proxy())?;
    let saved = WindowState::load(&state_file).filter(|state| is_on_screen(&event_loop, state));
    let window = create_window(&event_loop, saved)?;
    let mut context = WebContext::new(Some(data_dir.join("browser")));
    let site = create_webview(&window, &mut context, event_loop.create_proxy())?;
    let look = Look::new("Miruro", HEADER, false, &site, &window);
    let bar = TitleBar::new(&window, look, event_loop.create_proxy());
    bar.layout(&window, &site, false)?;
    let mut views = Some((site, bar));
    let mut title = String::from("Miruro");
    let mut color = HEADER;

    let mut bounds = saved.unwrap_or_else(|| current_bounds(&window));
    let mut bounds_changed = false;
    let mut user_fullscreen = false;
    let mut page_fullscreen = false;
    let mut minimized = false;
    let mut playing = false;
    let presence = Presence::start();
    let proxy = event_loop.create_proxy();
    let update_dir = data_dir.join("update");
    let mut update = Update::None;
    update::clean_up(update_dir.clone());
    update::watch(event_loop.create_proxy());

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        // The context owns the browser profile and must outlive the webviews.
        let _ = &context;
        let Some((site, bar)) = &views else { return };
        let mut close = false;
        let mut restart = None;

        match event {
            Event::UserEvent(action) => {
                // Keep keyboard focus on the site so player shortcuts always work.
                let from_page = matches!(
                    action,
                    Action::Title(_)
                        | Action::Color(_)
                        | Action::Watching(_)
                        | Action::Update(_)
                        | Action::Downloaded(..)
                        | Action::Refresh
                        | Action::Sleep
                        | Action::PageFullscreen(_)
                );
                if !from_page {
                    let _ = site.focus();
                }
                match action {
                    Action::Title(text) => {
                        window.set_title(&text);
                        title = text;
                    }
                    Action::Color(rgb) => color = rgb,
                    Action::Watching(watching) => {
                        playing = watching.as_ref().is_some_and(|w| !w.paused);
                        presence.show(watching);
                    }
                    Action::Open(url) => drop(site.load_url(&url)),
                    Action::Home => drop(site.load_url(HOME)),
                    Action::TogglePin => window.set_always_on_top(!window.is_always_on_top()),
                    Action::ToggleFullscreen if page_fullscreen => {
                        user_fullscreen = false;
                        let _ = site.evaluate_script("document.exitFullscreen()");
                    }
                    Action::ToggleFullscreen => user_fullscreen = !user_fullscreen,
                    Action::PageFullscreen(on) => page_fullscreen = on,
                    Action::Back => drop(site.go_back()),
                    Action::Forward => drop(site.go_forward()),
                    Action::Reload => drop(site.reload()),
                    Action::Update(version) => update = Update::Available(version),
                    Action::Download => match &update {
                        Update::Available(version) => {
                            let version = *version;
                            update::download(version, update_dir.clone(), proxy.clone());
                            update = Update::Downloading(version);
                        }
                        Update::Ready(version, _) => {
                            platform::ask_to_install(&window, *version, proxy.clone());
                        }
                        Update::None | Update::Downloading(_) => {}
                    },
                    // Ignored if an even newer version came out meanwhile.
                    Action::Downloaded(version, result) => {
                        if matches!(update, Update::Downloading(wanted) if wanted == version) {
                            match result {
                                Ok(path) => {
                                    update = Update::Ready(version, path);
                                    // Otherwise the next click on the button asks.
                                    if !window.is_minimized() {
                                        platform::ask_to_install(&window, version, proxy.clone());
                                    }
                                }
                                Err(error) => {
                                    update = Update::Available(version);
                                    platform::show_update_error(&window, &error);
                                }
                            }
                        }
                    }
                    Action::Install => {
                        if let Update::Ready(version, path) = &update {
                            match update::install(path) {
                                Ok(app) => {
                                    restart = Some(app);
                                    close = true;
                                }
                                Err(error) => {
                                    update = Update::Available(*version);
                                    platform::show_update_error(&window, &error.to_string());
                                }
                            }
                        }
                    }
                    Action::Minimize => window.set_minimized(true),
                    Action::ToggleMaximize => window.set_maximized(!window.is_maximized()),
                    Action::Close => close = true,
                    Action::Sleep if minimized => platform::sleep(site),
                    Action::Sleep | Action::Refresh => {}
                }
                let wanted = user_fullscreen || page_fullscreen;
                if wanted != window.fullscreen().is_some() {
                    window.set_fullscreen(wanted.then_some(Fullscreen::Borderless(None)));
                    let _ = bar.layout(&window, site, wanted);
                }
                bar.update(current_look(&title, color, &update, site, &window));
            }
            Event::WindowEvent { event, .. } => match event {
                WindowEvent::Moved(_) | WindowEvent::Resized(_) => bounds_changed = true,
                WindowEvent::Focused(true) => {
                    let _ = site.focus();
                }
                WindowEvent::CloseRequested => close = true,
                _ => {}
            },
            // Read the bounds only now: while a window is being maximized, it
            // reports its new position before it reports being maximized.
            Event::MainEventsCleared if bounds_changed => {
                bounds_changed = false;
                if minimized != window.is_minimized() {
                    minimized = !minimized;
                    if !minimized {
                        platform::wake(site);
                        // A hidden page cannot take focus, so it missed the window's.
                        if window.is_focused() {
                            let _ = site.focus();
                        }
                    } else if !playing {
                        platform::sleep_if_quiet(site, proxy.clone());
                    }
                }
                if cfg!(target_os = "macos") {
                    // The green window button changes this without asking us.
                    user_fullscreen = window.fullscreen().is_some();
                }
                let _ = bar.layout(&window, site, window.fullscreen().is_some());
                bar.update(current_look(&title, color, &update, site, &window));
                let normal = !window.is_maximized()
                    && !window.is_minimized()
                    && window.fullscreen().is_none();
                if normal {
                    bounds = current_bounds(&window);
                }
            }
            _ => {}
        }

        if close {
            // Leave fullscreen first so "maximized" reads correctly.
            window.set_fullscreen(None);
            bounds.maximized = window.is_maximized();
            bounds.save(&state_file);
            views.take();
            if let Some(app) = restart
                && let Err(error) = platform::start(&app)
            {
                platform::show_error(&error.to_string());
            }
            *control_flow = ControlFlow::Exit;
        }
    })
}

fn current_look(title: &str, color: Rgb, update: &Update, site: &WebView, window: &Window) -> Look {
    let has_update = !matches!(update, Update::None);
    if let Update::Downloading(version) = update {
        let title = format!("Downloading Miruro {version}…");
        return Look::new(&title, color, has_update, site, window);
    }
    Look::new(title, color, has_update, site, window)
}

fn create_window(
    event_loop: &EventLoop<Action>,
    saved: Option<WindowState>,
) -> Result<Window, Box<dyn Error>> {
    let mut builder = WindowBuilder::new()
        .with_title("Miruro")
        .with_theme(Some(Theme::Dark))
        .with_background_color(BACKGROUND)
        .with_min_inner_size(LogicalSize::new(420.0, 300.0))
        .with_inner_size(LogicalSize::new(1280.0, 800.0));

    builder = platform::style_window(builder);
    if let Some(s) = saved {
        builder = builder
            .with_position(PhysicalPosition::new(s.x, s.y))
            .with_inner_size(PhysicalSize::new(s.width, s.height))
            .with_maximized(s.maximized);
    }
    Ok(builder.build(event_loop)?)
}

/// False when the saved position was on a monitor that is no longer connected.
fn is_on_screen(event_loop: &EventLoop<Action>, state: &WindowState) -> bool {
    event_loop.available_monitors().any(|monitor| {
        let (origin, size) = (monitor.position(), monitor.size());
        let x = state.x + state.width as i32 / 2;
        (origin.x..origin.x + size.width as i32).contains(&x)
            && (origin.y - 10..origin.y + size.height as i32 - 40).contains(&state.y)
    })
}

fn current_bounds(window: &Window) -> WindowState {
    let position = window.outer_position().unwrap_or_default();
    let size = window.inner_size();
    WindowState {
        x: position.x,
        y: position.y,
        width: size.width,
        height: size.height,
        maximized: false,
    }
}

fn create_webview(
    window: &Window,
    context: &mut WebContext,
    proxy: EventLoopProxy<Action>,
) -> Result<WebView, Box<dyn Error>> {
    let title_proxy = proxy.clone();
    let popup_proxy = proxy.clone();
    let page_proxy = proxy.clone();

    let builder = WebViewBuilder::new_with_web_context(context)
        .with_background_color(BACKGROUND)
        .with_hotkeys_zoom(true)
        .with_initialization_script_for_main_only(include_str!("../assets/site-color.js"), true)
        .with_initialization_script_for_main_only(include_str!("../assets/now-playing.js"), false)
        .with_initialization_script_for_main_only(include_str!("../assets/click-through.js"), false)
        .with_ipc_handler(move |request| {
            // The site is untrusted: these are the only messages it can send.
            let message = request.body();
            if let Some(rgb) = parse_color(message) {
                let _ = page_proxy.send_event(Action::Color(rgb));
            } else if let Some(watching) = parse_watching(message) {
                let _ = page_proxy.send_event(Action::Watching(watching));
            }
        })
        .with_document_title_changed_handler(move |title| {
            let _ = title_proxy.send_event(Action::Title(title));
        })
        .with_new_window_req_handler(move |url, _| match decide("popup", &url) {
            Target::Site => {
                let _ = popup_proxy.send_event(Action::Open(url));
                NewWindowResponse::Deny
            }
            Target::SignIn => NewWindowResponse::Allow,
            Target::Browser => {
                platform::open_in_browser(&url);
                NewWindowResponse::Deny
            }
            Target::Blocked => NewWindowResponse::Deny,
        })
        .with_url(HOME);
    let webview = platform::filter_navigation(builder, proxy.clone()).build_as_child(window)?;

    platform::watch_site(&webview, proxy)?;
    Ok(webview)
}
