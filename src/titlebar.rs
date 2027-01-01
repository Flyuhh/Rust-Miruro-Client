//! The title bar above the site. It is drawn natively on each system instead of
//! being a web page, which saves a whole browser process.

#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "macos")]
use self::macos::NativeBar;
#[cfg(windows)]
use self::windows::NativeBar;

use tao::{
    dpi::{PhysicalPosition, PhysicalSize},
    event_loop::EventLoopProxy,
    window::Window,
};
use wry::{Rect, Result, WebView};

use crate::Action;

pub type Rgb = (u8, u8, u8);

/// Height in logical pixels.
const HEIGHT: f64 = 34.0;

/// Everything the bar shows.
#[derive(Clone, PartialEq)]
pub struct Look {
    pub title: String,
    pub color: Rgb,
    /// A newer version can be downloaded.
    pub update: bool,
    pub back: bool,
    pub forward: bool,
    pub pinned: bool,
    pub maximized: bool,
}

impl Look {
    pub fn new(title: &str, color: Rgb, update: bool, site: &WebView, window: &Window) -> Self {
        Self {
            title: short_title(title).to_owned(),
            color,
            update,
            back: site.can_go_back().unwrap_or(false),
            forward: site.can_go_forward().unwrap_or(false),
            pinned: window.is_always_on_top(),
            maximized: window.is_maximized(),
        }
    }

    /// Light backgrounds need dark text and icons.
    fn is_light(&self) -> bool {
        let (r, g, b) = self.color;
        0.299 * f64::from(r) + 0.587 * f64::from(g) + 0.114 * f64::from(b) > 140.0
    }
}

pub struct TitleBar(NativeBar);

impl TitleBar {
    pub fn new(window: &Window, look: Look, proxy: EventLoopProxy<Action>) -> Self {
        Self(NativeBar::new(window, look, proxy))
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
        self.0.set_height(bar);
        site.set_bounds(Rect {
            position: PhysicalPosition::new(0, bar as i32).into(),
            size: PhysicalSize::new(size.width, size.height - bar).into(),
        })
    }

    pub fn update(&self, look: Look) {
        self.0.update(look);
    }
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
}
