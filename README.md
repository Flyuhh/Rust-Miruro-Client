# Miruro desktop client (unofficial)

A small Rust app that shows the Miruro website in its own window, using the
WebView2 engine built into Windows 11. It is not affiliated with Miruro.

- Opens `miruro.moe`, which redirects to the current official domain.
- Keeps its own sign-in, history and settings, separate from your browser.
- Blocks pop-up windows and redirects to unknown sites. It does not remove ads
  inside pages.
- Remembers the window's size and position.

| Key | Action |
| --- | --- |
| F11 | Fullscreen on/off |
| F9 | Keep window on top on/off |
| Alt+Home | Home page |
| Alt+Left / Alt+Right | Back / forward |
| F5 | Reload |
| Ctrl + / Ctrl - / Ctrl 0 | Zoom |

## Build

    cargo build --release

The app is then `target\release\miruro.exe`, a single file you can move anywhere.

## Release

GitHub builds and tests every push to `main`. To publish a new version, change
`version` in `Cargo.toml`, run `cargo build`, commit, then push a matching tag:

    git tag v0.2.0
    git push origin main v0.2.0

The release then appears on GitHub with `miruro.exe` attached.

## Notes

The title bar is `assets/titlebar.html`. Its background follows the colour at the
top of the site, including theme changes.

The site attaches pop-up ads to clicks. The app blocks the pop-up, but the click
is used up, so the first one or two clicks may need repeating.

If a legitimate link never works, its domain is probably not listed in
`src/links.rs`. To see every decision, run this in PowerShell, then add the
domain and rebuild:

    $env:MIRURO_LOG=1; .\target\release\miruro.exe 2>&1 | Out-Host

App data is in `%LOCALAPPDATA%\MiruroClient`.

The Miruro name and logo belong to Miruro.
