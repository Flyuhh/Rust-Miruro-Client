//! The custom title bar: a small local page above the site. Only this page can
//! send window commands; the website can only report its colour.

use tao::{
    dpi::{PhysicalPosition, PhysicalSize},
    event_loop::EventLoopProxy,
    window::Window,
};
use wry::{NewWindowResponse, Rect, Result, WebContext, WebView, WebViewBuilder};

use crate::{Action, HEADER, platform};

pub type Rgb = (u8, u8, u8);

/// Height in logical pixels.
const HEIGHT: f64 = 34.0;

pub struct TitleBar(WebView);

impl TitleBar {
    pub fn new(
        window: &Window,
        context: &mut WebContext,
        proxy: EventLoopProxy<Action>,
    ) -> Result<Self> {
        let builder = WebViewBuilder::new_with_web_context(context)
            .with_background_color((HEADER.0, HEADER.1, HEADER.2, 255))
            .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
            .with_ipc_handler(move |request| {
                if let Some(action) = parse(request.body()) {
                    let _ = proxy.send_event(action);
                }
            })
            .with_html(include_str!("../assets/titlebar.html"));
        platform::style_title_bar(builder)
            .build_as_child(window)
            .map(Self)
    }

    pub fn webview(&self) -> &WebView {
        &self.0
    }

    /// Places the bar above the site, or gives the site everything in fullscreen.
    pub fn layout(&self, window: &Window, site: &WebView, fullscreen: bool) -> Result<()> {
        if window.is_minimized() {
            return Ok(());
        }
        let size = window.inner_size();
        let bar = if fullscreen {
            0
        } else {
            ((HEIGHT * window.scale_factor()).round() as u32).min(size.height)
        };
        self.0.set_visible(!fullscreen)?;
        self.0.set_bounds(area(0, size.width, bar))?;
        site.set_bounds(area(bar, size.width, size.height - bar))
    }

    pub fn update(&self, title: &str, (r, g, b): Rgb, site: &WebView, window: &Window) {
        // Rust's debug form of a string is also a valid JavaScript literal.
        let _ = self.0.evaluate_script(&format!(
            "update({{color:[{r},{g},{b}],title:{:?},back:{},forward:{},pinned:{},maximized:{}}})",
            short_title(title),
            site.can_go_back().unwrap_or(false),
            site.can_go_forward().unwrap_or(false),
            window.is_always_on_top(),
            window.is_maximized(),
        ));
    }
}

fn area(top: u32, width: u32, height: u32) -> Rect {
    Rect {
        position: PhysicalPosition::new(0, top as i32).into(),
        size: PhysicalSize::new(width, height).into(),
    }
}

fn parse(message: &str) -> Option<Action> {
    Some(match message {
        "ready" => Action::Refresh,
        "back" => Action::Back,
        "forward" => Action::Forward,
        "home" => Action::Home,
        "pin" => Action::TogglePin,
        "drag" => Action::Drag,
        "resize" => Action::ResizeTop,
        "minimize" => Action::Minimize,
        "maximize" => Action::ToggleMaximize,
        "close" => Action::Close,
        _ => return None,
    })
}

/// Reads the "rgb r g b" message sent by `site-color.js`.
pub fn parse_color(message: &str) -> Option<Rgb> {
    let mut parts = message.strip_prefix("rgb ")?.split(' ');
    let mut next = || parts.next()?.parse().ok();
    let color = (next()?, next()?, next()?);
    parts.next().is_none().then_some(color)
}

/// Drops the slogan the site appends: "Miruro · Watch Free Anime · ...".
fn short_title(title: &str) -> &str {
    match title.split(" · ").next().map(str::trim) {
        Some(first) if !first.is_empty() => first,
        _ => "Miruro",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortens_titles() {
        assert_eq!(short_title("Miruro · Watch Free Anime Online"), "Miruro");
        assert_eq!(short_title("ONE PIECE"), "ONE PIECE");
        assert_eq!(short_title(""), "Miruro");
    }

    #[test]
    fn accepts_only_colors_from_the_site() {
        assert_eq!(parse_color("rgb 14 14 14"), Some((14, 14, 14)));
        for message in [
            "close",
            "",
            "rgb",
            "rgb 1 2",
            "rgb 1 2 3 4",
            "rgb 256 0 0",
            "rgb 1 2 x",
        ] {
            assert_eq!(parse_color(message), None, "{message}");
        }
    }

    #[test]
    fn every_button_in_the_page_has_an_action() {
        let page = include_str!("../assets/titlebar.html");
        let ids: Vec<_> = page
            .split("<button id=\"")
            .skip(1)
            .map(|rest| rest.split('"').next().unwrap())
            .collect();
        assert_eq!(ids.len(), 7);
        for id in ids {
            assert!(parse(id).is_some(), "{id}");
        }
    }
}
