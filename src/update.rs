//! Looks for a newer release on GitHub. Nothing is downloaded or installed
//! until the user clicks the button in the title bar.

use std::{process::Command, thread, time::Duration};

use tao::event_loop::EventLoopProxy;

use crate::Action;

const RELEASES: &str = "https://github.com/Flyuhh/Rust-Miruro-Client/releases";
const INTERVAL: Duration = Duration::from_secs(30 * 60);

/// Ordered by major, minor and patch number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version([u32; 3]);

impl Version {
    fn parse(text: &str) -> Option<Self> {
        let mut parts = text.split('.').map(|part| part.parse().ok());
        let version = Self([parts.next()??, parts.next()??, parts.next()??]);
        parts.next().is_none().then_some(version)
    }

    /// The file for this system, named by `.github/workflows/build.yml`.
    pub fn download_url(self) -> String {
        let [major, minor, patch] = self.0;
        let tag = format!("v{major}.{minor}.{patch}");
        let extension = if cfg!(windows) { "exe" } else { "dmg" };
        format!("{RELEASES}/download/{tag}/Miruro-{tag}.{extension}")
    }
}

/// Reports a newer version now, or as soon as one is released.
pub fn watch(proxy: EventLoopProxy<Action>) {
    thread::spawn(move || {
        let mut known = Version::parse(env!("CARGO_PKG_VERSION"));
        loop {
            let latest = latest_address().as_deref().and_then(released_version);
            if latest > known {
                known = latest;
                if let Some(version) = latest {
                    let _ = proxy.send_event(Action::Update(version));
                }
            }
            thread::sleep(INTERVAL);
        }
    });
}

/// "releases/latest" redirects to the newest release, whose address ends in its
/// version. Windows and macOS both include curl, so no HTTP library is needed.
fn latest_address() -> Option<String> {
    let output = curl()?
        // "-q" has to come first; it skips the user's own curl settings.
        .args(["-q", "--silent", "--head", "--max-time", "20"])
        .args(["--proto", "=https", "--write-out", "\n%{redirect_url}"])
        .arg(format!("{RELEASES}/latest"))
        .output()
        .ok()?;
    let text = String::from_utf8(output.stdout).ok()?;
    Some(text.lines().last()?.to_owned())
}

#[cfg(windows)]
fn curl() -> Option<Command> {
    use std::{env, os::windows::process::CommandExt, path::PathBuf};
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let windows = PathBuf::from(env::var_os("SystemRoot")?);
    let mut command = Command::new(windows.join("System32").join("curl.exe"));
    command.creation_flags(CREATE_NO_WINDOW);
    Some(command)
}

#[cfg(target_os = "macos")]
fn curl() -> Option<Command> {
    Some(Command::new("/usr/bin/curl"))
}

fn released_version(address: &str) -> Option<Version> {
    Version::parse(address.strip_prefix(RELEASES)?.strip_prefix("/tag/v")?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_versions_as_numbers() {
        let version = |text| Version::parse(text).unwrap();
        assert!(version("0.3.10") > version("0.3.9"));
        assert!(version("1.0.0") > version("0.99.99"));
        assert!(Version::parse(env!("CARGO_PKG_VERSION")).is_some());
        for bad in ["", "1", "1.2", "1.2.3.4", "1.2.x", "1.2.3-beta"] {
            assert_eq!(Version::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn reads_only_our_releases() {
        let address = format!("{RELEASES}/tag/v0.4.1");
        assert_eq!(released_version(&address), Some(Version([0, 4, 1])));
        for bad in ["", "https://evil.com/releases/tag/v9.9.9", RELEASES] {
            assert_eq!(released_version(bad), None, "{bad}");
        }
    }

    #[test]
    fn downloads_the_file_for_this_system() {
        let url = Version([0, 4, 1]).download_url();
        assert!(url.starts_with(&format!("{RELEASES}/download/v0.4.1/Miruro-v0.4.1.")));
    }
}
