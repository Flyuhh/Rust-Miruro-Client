//! Remembers the window's size and position between runs.

use std::{fs, path::Path};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowState {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub maximized: bool,
}

impl WindowState {
    pub fn load(path: &Path) -> Option<Self> {
        Self::parse(&fs::read_to_string(path).ok()?)
    }

    /// Losing the window position is harmless, so a failed write is ignored.
    pub fn save(&self, path: &Path) {
        let _ = fs::write(path, self.to_text());
    }

    fn to_text(self) -> String {
        format!(
            "{} {} {} {} {}",
            self.x, self.y, self.width, self.height, self.maximized
        )
    }

    fn parse(text: &str) -> Option<Self> {
        let mut parts = text.split_whitespace();
        Some(Self {
            x: parts.next()?.parse().ok()?,
            y: parts.next()?.parse().ok()?,
            width: parts.next()?.parse().ok()?,
            height: parts.next()?.parse().ok()?,
            maximized: parts.next()?.parse().ok()?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips() {
        let state = WindowState {
            x: -1200,
            y: 40,
            width: 1280,
            height: 800,
            maximized: true,
        };
        assert_eq!(WindowState::parse(&state.to_text()), Some(state));
    }

    #[test]
    fn rejects_damaged_files() {
        assert_eq!(WindowState::parse(""), None);
        assert_eq!(WindowState::parse("1 2 3"), None);
        assert_eq!(WindowState::parse("a b c d e"), None);
    }
}
