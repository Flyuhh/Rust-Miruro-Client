//! Looks for a newer release on GitHub, downloads it when the user clicks the
//! button in the title bar, and puts it in place of the running app.

use std::{
    ffi::OsStr,
    fmt, fs, io,
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::Duration,
};

use tao::event_loop::EventLoopProxy;

use crate::{Action, platform};

const RELEASES: &str = "https://github.com/Flyuhh/Rust-Miruro-Client/releases";
const INTERVAL: Duration = Duration::from_secs(30 * 60);

/// How far the update has come.
pub enum Update {
    None,
    Available(Version),
    Downloading(Version),
    /// The new app is on disk, waiting to be installed.
    Ready(Version, PathBuf),
}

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
    fn download_url(self) -> String {
        let tag = format!("v{self}");
        let extension = if cfg!(windows) { "exe" } else { "dmg" };
        format!("{RELEASES}/download/{tag}/Miruro-{tag}.{extension}")
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [major, minor, patch] = self.0;
        write!(f, "{major}.{minor}.{patch}")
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

/// Gets the new app into `folder` and reports when it can be installed.
pub fn download(version: Version, folder: PathBuf, proxy: EventLoopProxy<Action>) {
    thread::spawn(move || {
        let result = fetch(version, &folder).map_err(|error| error.to_string());
        let _ = proxy.send_event(Action::Downloaded(version, result));
    });
}

fn fetch(version: Version, folder: &Path) -> io::Result<PathBuf> {
    fs::create_dir_all(folder)?;
    let file = folder.join("download");
    let output = curl()
        .ok_or_else(|| io::Error::other("curl was not found"))?
        .args(["-q", "--silent", "--show-error", "--fail", "--location"])
        .args(["--proto", "=https", "--connect-timeout", "20"])
        .args(["--max-time", "600", "--output"])
        .arg(&file)
        .arg(version.download_url())
        .output()?;
    if !output.status.success() {
        let reason = String::from_utf8_lossy(&output.stderr);
        return Err(io::Error::other(reason.trim().to_owned()));
    }
    platform::unpack(&file, folder)
}

/// Replaces the running app and returns its path, so it can be started again.
pub fn install(new: &Path) -> io::Result<PathBuf> {
    let app = platform::app_path()?;
    replace(&app, new)?;
    Ok(app)
}

/// A running app cannot be overwritten, but it can be renamed. The old one is
/// put back if the new one does not fit in its place.
fn replace(app: &Path, new: &Path) -> io::Result<()> {
    let (fresh, old) = (beside(app, ".new"), beside(app, ".old"));
    remove(&fresh);
    remove(&old);
    let result = platform::copy_app(new, &fresh).and_then(|()| {
        fs::rename(app, &old)?;
        fs::rename(&fresh, app).inspect_err(|_| drop(fs::rename(&old, app)))
    });
    if result.is_err() {
        remove(&fresh);
    }
    result
}

/// Removes what the last update left behind.
pub fn clean_up(folder: PathBuf) {
    thread::spawn(move || {
        remove(&folder);
        let Ok(app) = platform::app_path() else {
            return;
        };
        let old = beside(&app, ".old");
        // The previous version may still be closing.
        for _ in 0..20 {
            remove(&old);
            if !old.exists() {
                break;
            }
            thread::sleep(Duration::from_millis(500));
        }
    });
}

fn beside(app: &Path, suffix: &str) -> PathBuf {
    let mut name = app.file_name().unwrap_or(OsStr::new("miruro")).to_owned();
    name.push(suffix);
    app.with_file_name(name)
}

fn remove(path: &Path) {
    let _ = if path.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    };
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

    #[cfg(windows)]
    #[test]
    fn replaces_the_app_or_leaves_it_alone() {
        let folder = std::env::temp_dir().join(format!("miruro-test-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let (app, new) = (folder.join("miruro.exe"), folder.join("download"));
        fs::write(&app, "old").unwrap();

        assert!(replace(&app, &new).is_err());
        assert_eq!(fs::read_to_string(&app).unwrap(), "old");

        fs::write(&new, "new").unwrap();
        replace(&app, &new).unwrap();
        assert_eq!(fs::read_to_string(&app).unwrap(), "new");
        assert!(!beside(&app, ".new").exists());
        remove(&folder);
    }

    /// Run by the build with the disk image it just made and a copy of the app.
    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "needs a disk image"]
    fn installs_from_the_disk_image() {
        let path = |name| PathBuf::from(std::env::var_os(name).unwrap());
        let (image, app) = (path("MIRURO_DMG"), path("MIRURO_APP"));
        let folder = std::env::temp_dir().join("miruro update test");
        fs::create_dir_all(&folder).unwrap();
        fs::write(app.join("old version"), "").unwrap();

        let new = platform::unpack(&image, &folder).unwrap();
        replace(&app, &new).unwrap();
        assert!(!app.join("old version").exists());
        assert!(beside(&app, ".old").join("old version").exists());
        platform::start(&app).unwrap();
        remove(&folder);
    }
}
