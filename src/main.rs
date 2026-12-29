#![windows_subsystem = "windows"]

mod links;
mod state;
mod titlebar;

use std::{env, error::Error, fs, path::PathBuf};

use links::{Target, classify};
use state::WindowState;
use titlebar::{Rgb, TitleBar, parse_color};
use tao::{
    dpi::{LogicalSize, PhysicalPosition, PhysicalSize},
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoop, EventLoopBuilder, EventLoopProxy},
    platform::windows::{IconExtWindows, WindowBuilderExtWindows},
    window::{Fullscreen, Icon, ResizeDirection, Theme, Window, WindowBuilder},
};
use webview2_com::{
    AcceleratorKeyPressedEventHandler, ContainsFullScreenElementChangedEventHandler,
    HistoryChangedEventHandler,
    Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN, COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN,
    },
};
use windows::{
    Win32::UI::{
        Input::KeyboardAndMouse::{GetKeyState, VK_F9, VK_F11, VK_HOME, VK_MENU},
        Shell::ShellExecuteW,
        WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW, SW_SHOWNORMAL},
    },
    core::{BOOL, HSTRING, w},
};
use wry::{NewWindowResponse, WebContext, WebView, WebViewBuilder, WebViewExtWindows};

/// Official address that redirects to whichever Miruro domain is current.
const HOME: &str = "https://miruro.moe/";
/// The site's header colour in dark mode, used until the page reports its own.
const HEADER: Rgb = (14, 14, 14);
const BACKGROUND: (u8, u8, u8, u8) = (8, 8, 8, 255);

enum Action {
    Title(String),
    /// The colour at the top of the page changed.
    Color(Rgb),
    Open(String),
    Home,
    ToggleFullscreen,
    TogglePin,
    /// The page (normally the video player) entered or left fullscreen.
    PageFullscreen(bool),
    Back,
    Forward,
    Drag,
    ResizeTop,
    Minimize,
    ToggleMaximize,
    Close,
    /// Something shown in the title bar may have changed.
    Refresh,
}

fn main() {
    if let Err(error) = run() {
        let text = HSTRING::from(format!(
            "Miruro could not start.\n\n{error}\n\nCheck that the Microsoft Edge WebView2 Runtime is installed."
        ));
        unsafe { MessageBoxW(None, &text, w!("Miruro"), MB_OK | MB_ICONERROR) };
    }
}

fn run() -> Result<(), Box<dyn Error>> {
    let data_dir = PathBuf::from(env::var_os("LOCALAPPDATA").ok_or("LOCALAPPDATA is not set")?)
        .join("MiruroClient");
    fs::create_dir_all(&data_dir)?;
    let state_file = data_dir.join("window.txt");

    let event_loop = EventLoopBuilder::<Action>::with_user_event().build();
    let saved = WindowState::load(&state_file).filter(|state| is_on_screen(&event_loop, state));
    let window = create_window(&event_loop, saved)?;
    let mut context = WebContext::new(Some(data_dir.join("browser")));
    let site = create_webview(&window, &mut context, event_loop.create_proxy())?;
    let bar = TitleBar::new(&window, &mut context, event_loop.create_proxy())?;
    watch_shortcuts(bar.webview(), event_loop.create_proxy())?;
    bar.layout(&window, &site, false)?;
    let mut views = Some((site, bar));
    let mut title = String::from("Miruro");
    let mut color = HEADER;

    let mut bounds = saved.unwrap_or_else(|| current_bounds(&window));
    let mut bounds_changed = false;
    let mut user_fullscreen = false;
    let mut page_fullscreen = false;

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        // The context owns the browser profile and must outlive the webviews.
        let _ = &context;
        let Some((site, bar)) = &views else { return };
        let mut close = false;

        match event {
            Event::UserEvent(action) => {
                // Clicking the title bar takes keyboard focus from the site, which
                // would break player shortcuts, so hand it straight back.
                let from_page = matches!(
                    action,
                    Action::Title(_)
                        | Action::Color(_)
                        | Action::Refresh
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
                    Action::Drag => drop(window.drag_window()),
                    Action::ResizeTop => drop(window.drag_resize_window(ResizeDirection::North)),
                    Action::Minimize => window.set_minimized(true),
                    Action::ToggleMaximize => window.set_maximized(!window.is_maximized()),
                    Action::Close => close = true,
                    Action::Refresh => {}
                }
                let wanted = user_fullscreen || page_fullscreen;
                if wanted != window.fullscreen().is_some() {
                    window.set_fullscreen(wanted.then_some(Fullscreen::Borderless(None)));
                    let _ = bar.layout(&window, site, wanted);
                }
                bar.update(&title, color, site, &window);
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
                let _ = bar.layout(&window, site, window.fullscreen().is_some());
                bar.update(&title, color, site, &window);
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
            *control_flow = ControlFlow::Exit;
        }
    })
}

fn create_window(
    event_loop: &EventLoop<Action>,
    saved: Option<WindowState>,
) -> Result<Window, Box<dyn Error>> {
    let mut builder = WindowBuilder::new()
        .with_title("Miruro")
        // The app draws its own title bar; the shadow keeps native resizing.
        .with_decorations(false)
        .with_undecorated_shadow(true)
        .with_theme(Some(Theme::Dark))
        .with_background_color(BACKGROUND)
        .with_window_icon(Icon::from_resource(1, None).ok())
        .with_min_inner_size(LogicalSize::new(420.0, 300.0))
        .with_inner_size(LogicalSize::new(1280.0, 800.0));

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
    let color_proxy = proxy.clone();

    let webview = WebViewBuilder::new_with_web_context(context)
        .with_background_color(BACKGROUND)
        .with_hotkeys_zoom(true)
        .with_initialization_script_for_main_only(include_str!("../assets/site-color.js"), true)
        .with_ipc_handler(move |request| {
            // The site is untrusted: a colour is all it can send.
            if let Some(rgb) = parse_color(request.body()) {
                let _ = color_proxy.send_event(Action::Color(rgb));
            }
        })
        .with_document_title_changed_handler(move |title| {
            let _ = title_proxy.send_event(Action::Title(title));
        })
        .with_navigation_handler(|url| match decide("page", &url) {
            Target::Site | Target::SignIn => true,
            Target::Browser => {
                open_in_browser(&url);
                false
            }
            Target::Blocked => url == "about:blank",
        })
        .with_new_window_req_handler(move |url, _| match decide("popup", &url) {
            Target::Site => {
                let _ = popup_proxy.send_event(Action::Open(url));
                NewWindowResponse::Deny
            }
            Target::SignIn => NewWindowResponse::Allow,
            Target::Browser => {
                open_in_browser(&url);
                NewWindowResponse::Deny
            }
            Target::Blocked => NewWindowResponse::Deny,
        })
        .with_url(HOME)
        .build_as_child(window)?;

    watch_history(&webview, proxy.clone())?;
    watch_fullscreen(&webview, proxy.clone())?;
    watch_shortcuts(&webview, proxy)?;
    Ok(webview)
}

/// Keeps the back and forward buttons up to date.
fn watch_history(webview: &WebView, proxy: EventLoopProxy<Action>) -> windows::core::Result<()> {
    let handler = HistoryChangedEventHandler::create(Box::new(move |_, _| {
        let _ = proxy.send_event(Action::Refresh);
        Ok(())
    }));
    let mut token = 0;
    unsafe { webview.webview().add_HistoryChanged(&handler, &mut token) }
}

/// WebView2 only stretches a fullscreen video to its own window, so the app
/// has to make that window cover the screen.
fn watch_fullscreen(webview: &WebView, proxy: EventLoopProxy<Action>) -> windows::core::Result<()> {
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
            .add_ContainsFullScreenElementChanged(&handler, &mut token)
    }
}

/// Handled natively so the keys work even while an embedded player has focus.
fn watch_shortcuts(webview: &WebView, proxy: EventLoopProxy<Action>) -> windows::core::Result<()> {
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
            .add_AcceleratorKeyPressed(&handler, &mut token)
    }
}

/// Classifies an address, printing the decision when MIRURO_LOG is set.
fn decide(kind: &str, url: &str) -> Target {
    let target = classify(url);
    if env::var_os("MIRURO_LOG").is_some() {
        eprintln!("{kind} {target:?} {url}");
    }
    target
}

/// Only called with http(s) addresses that `classify` recognised.
fn open_in_browser(url: &str) {
    let url = HSTRING::from(url);
    unsafe { ShellExecuteW(None, w!("open"), &url, None, None, SW_SHOWNORMAL) };
}
