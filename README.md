# Miruro desktop client (unofficial)

A small Rust app that shows the Miruro website in its own window, using the
browser engine built into the system: WebView2 on Windows, WebKit on macOS. It is
not affiliated with Miruro.

## Install

From the Releases page, download the `.exe` for Windows or the `.dmg` for macOS 11
or later (Apple silicon and Intel).

The Mac app is not notarized by Apple, so macOS blocks it the first time. Open it
once, then go to System Settings > Privacy & Security and click Open Anyway.

## Features

- Opens `miruro.moe`, which redirects to the current official domain.
- Keeps its own sign-in, history and settings, separate from your browser.
- Blocks pop-up windows and redirects to unknown sites. It does not remove ads
  inside pages.
- Remembers the window's size and position.
- Shows a download button next to Home when a newer version is released here. One
  click downloads it; then choose to quit and install it right away, or later. The
  app asks GitHub at start and every 30 minutes.
- Shows the anime, season, episode and time on your Discord profile while Discord is
  open. To hide it, turn off activity sharing in Discord's settings.
- On Windows, frees memory while minimized, unless something is playing.

| Windows | macOS | Action |
| --- | --- | --- |
| F11 | Ctrl+Cmd+F | Fullscreen on/off |
| F9 | Shift+Cmd+T | Keep window on top on/off |
| Alt+Home | Shift+Cmd+H | Home page |
| Alt+Left / Alt+Right | Cmd+[ / Cmd+] | Back / forward |
| F5 | Cmd+R | Reload |
| Ctrl + / Ctrl - | Cmd + / Cmd - | Zoom |

## Build

    cargo build --release

The app is then `target\release\miruro.exe`, a single file you can move anywhere.

On a Mac, `bash packaging/macos.sh` creates `dist/Miruro.dmg`.

## Release

GitHub builds and tests every push to `main`. To publish a new version, change
`version` in `Cargo.toml`, run `cargo build` so `Cargo.lock` follows, then commit and
push. When both builds pass, the release appears with files named after the
version, such as `Miruro-v0.3.0.exe` and `Miruro-v0.3.0.dmg`.

## Notes

The title bar is drawn natively, in `src/titlebar/`. Its background follows the colour at the
top of the site, including theme changes.

The site puts invisible layers over the page that turn a click into a pop-up ad. The
app blocks the pop-up and lets the mouse pass through (`assets/click-through.js`). If
the player needs a click before it reacts again, those layers have changed.

If a legitimate link never works, its domain is probably not listed in
`src/links.rs`. To see every decision, run this in PowerShell, then add the
domain and rebuild:

    $env:MIRURO_LOG=1; .\target\release\miruro.exe 2>&1 | Out-Host

App data is in `%LOCALAPPDATA%\MiruroClient` on Windows. On macOS it is in
`~/Library/Application Support/MiruroClient` and `~/Library/WebKit`.

The Miruro name and logo belong to Miruro.
