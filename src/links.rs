//! Decides what happens to every page the site tries to open.

use std::env;

use url::Url;

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Target {
    /// Miruro itself: show it in the main window.
    Site,
    /// An account provider: allowed in the app so sign-in can complete.
    SignIn,
    /// A known outside link: hand it to the default browser.
    Browser,
    /// Anything else, which in practice is pop-up ads.
    Blocked,
}

const PARTNERS: &[&str] = &["anivault.moe"];
const SIGN_IN: &[&str] = &["anilist.co", "myanimelist.net"];
const BROWSER: &[&str] = &[
    "reddit.com",
    "discord.com",
    "discord.gg",
    "github.com",
    "x.com",
    "twitter.com",
    "youtube.com",
    "t.me",
];

pub fn classify(address: &str) -> Target {
    let Ok(url) = Url::parse(address) else {
        return Target::Blocked;
    };
    if !matches!(url.scheme(), "http" | "https") {
        return Target::Blocked;
    }
    let Some(host) = url.domain() else {
        return Target::Blocked;
    };

    if is_miruro(host) || matches(host, PARTNERS) {
        Target::Site
    } else if matches(host, SIGN_IN) {
        Target::SignIn
    } else if matches(host, BROWSER) {
        Target::Browser
    } else {
        Target::Blocked
    }
}

/// Classifies an address, printing the decision when MIRURO_LOG is set.
pub fn decide(kind: &str, url: &str) -> Target {
    let target = classify(url);
    if env::var_os("MIRURO_LOG").is_some() {
        eprintln!("{kind} {target:?} {url}");
    }
    target
}

/// Matches `miruro.<tld>` and its subdomains. The site changes TLD now and
/// then, so the list is deliberately not fixed.
fn is_miruro(host: &str) -> bool {
    host.rsplit('.').nth(1) == Some("miruro")
}

fn matches(host: &str, domains: &[&str]) -> bool {
    domains.iter().any(|domain| {
        host.strip_suffix(domain)
            .is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn miruro_domains_stay_in_the_app() {
        for url in [
            "https://miruro.moe",
            "https://www.miruro.cx/info/abc/one-piece",
            "https://status.miruro.com/",
            "https://anivault.moe/",
        ] {
            assert_eq!(classify(url), Target::Site, "{url}");
        }
    }

    #[test]
    fn known_links_are_routed() {
        assert_eq!(classify("https://anilist.co/api/v2/oauth"), Target::SignIn);
        assert_eq!(classify("https://www.reddit.com/r/x"), Target::Browser);
    }

    #[test]
    fn everything_else_is_blocked() {
        for url in [
            "https://link.asd-968.workers.dev/",
            "https://miruro.evil.com/",
            "https://notmiruro.com/",
            "https://notreddit.com/",
            "https://miruro.cx@evil.com/",
            "https://127.0.0.1/",
            "file:///C:/Windows/System32/calc.exe",
            "ms-settings:",
            "about:blank",
            "",
        ] {
            assert_eq!(classify(url), Target::Blocked, "{url}");
        }
    }
}
