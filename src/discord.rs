//! Shows the current episode on the user's Discord profile, through the local
//! connection that the Discord app offers. Nothing happens without Discord.

use std::{
    env,
    io::{self, Read, Write},
    process,
    sync::mpsc::{self, RecvTimeoutError, Sender},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use serde_json::{Value, json};
use url::Url;

/// Public number of the Discord application that the status belongs to.
const APPLICATION_ID: &str = "1588250250697515060";

const HANDSHAKE: u32 = 0;
const FRAME: u32 = 1;
const CLOSE: u32 = 2;

/// How often to look for Discord while it is not running.
const RETRY: Duration = Duration::from_secs(5);
/// Discord ignores updates that come faster than this.
const PAUSE_BETWEEN_UPDATES: Duration = Duration::from_secs(4);
/// Repeating the status notices when Discord was restarted.
const REPEAT: Duration = Duration::from_secs(60);
/// A paused episode disappears after this long.
const FORGET_PAUSED: Duration = Duration::from_secs(10 * 60);

/// The episode reported by `now-playing.js`.
#[derive(Debug, Clone, PartialEq)]
pub struct Watching {
    title: String,
    season: String,
    episode: String,
    cover: Option<String>,
    position: f64,
    duration: f64,
    pub paused: bool,
}

/// Reads a "watch {...}" message. The inner `None` means nothing is open.
pub fn parse_watching(message: &str) -> Option<Option<Watching>> {
    let value: Value = serde_json::from_str(message.strip_prefix("watch ")?).ok()?;
    if value.is_null() {
        return Some(None);
    }
    let text = |key: &str| Some(value.get(key)?.as_str()?.trim().to_owned());
    let seconds = |key: &str| value.get(key)?.as_f64().filter(|s| (0.0..1e6).contains(s));
    Some(Some(Watching {
        title: text("title").filter(|title| !title.is_empty())?,
        season: text("season")?,
        episode: text("episode")?,
        cover: text("cover").filter(|url| is_cover(url)),
        position: seconds("position")?,
        duration: seconds("duration")?,
        paused: value.get("paused")?.as_bool()?,
    }))
}

/// Other people's Discord apps load this image, so only AniList's is accepted.
fn is_cover(address: &str) -> bool {
    address.len() <= 256
        && Url::parse(address)
            .is_ok_and(|url| url.scheme() == "https" && url.domain() == Some("s4.anilist.co"))
}

impl Watching {
    /// `seen` is when the page reported this, in milliseconds since 1970.
    fn activity(&self, seen: u64) -> Value {
        // "Some Anime Season 2" already has its season on the line below.
        let title = match self.title.strip_suffix(&self.season) {
            Some(short) if !short.trim().is_empty() => short.trim_end_matches([' ', ':', '-']),
            _ => &self.title,
        };
        let mut details = Vec::new();
        if !self.season.is_empty() {
            details.push(self.season.clone());
        }
        if !self.episode.is_empty() {
            details.push(format!("Episode {}", self.episode));
        }

        let mut activity = json!({
            "type": 3,         // "Watching ..."
            "name": fit(title), // ... the anime, instead of the application's name.
            "status_display_type": 0, // The member list shows the name too.
        });
        if !details.is_empty() {
            activity["details"] = fit(&details.join(" · ")).into();
        }
        if let Some(cover) = &self.cover {
            activity["assets"] = json!({ "large_image": cover, "large_text": fit(&self.title) });
        }
        if self.paused {
            activity["state"] = format!("Paused at {}", clock(self.position)).into();
        } else {
            // With both ends Discord draws a progress bar.
            let start = seen.saturating_sub((self.position * 1000.0) as u64);
            let end = start + (self.duration * 1000.0) as u64;
            activity["timestamps"] = json!({ "start": start, "end": end });
        }
        activity
    }
}

/// Discord accepts 2 to 128 characters.
fn fit(text: &str) -> String {
    match text.chars().count() {
        0 | 1 => format!("{text} (anime)"),
        2..=128 => text.to_owned(),
        _ => text.chars().take(127).chain(['…']).collect(),
    }
}

fn clock(seconds: f64) -> String {
    let total = seconds as u64;
    let (hours, minutes, seconds) = (total / 3600, total / 60 % 60, total % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

/// Talks to Discord on its own thread, so a slow answer never blocks the window.
pub struct Presence(Sender<Option<Watching>>);

impl Presence {
    pub fn start() -> Self {
        let (sender, updates) = mpsc::channel();
        let id = env::var("MIRURO_DISCORD_ID").unwrap_or_else(|_| APPLICATION_ID.to_owned());
        if !id.is_empty() {
            thread::spawn(move || run(&id, &updates));
        }
        Self(sender)
    }

    pub fn show(&self, watching: Option<Watching>) {
        let _ = self.0.send(watching);
    }
}

fn run(id: &str, updates: &mpsc::Receiver<Option<Watching>>) {
    let mut current: Option<(Watching, u64)> = None;
    let mut received = Instant::now();
    let mut sent = Instant::now();
    let mut waiting = false;
    let mut discord = None;

    loop {
        match updates.recv_timeout(RETRY) {
            Ok(first) => {
                let newest = updates.try_iter().last().unwrap_or(first);
                current = newest.map(|watching| (watching, now()));
                received = Instant::now();
                waiting = true;
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        if let Some((watching, _)) = &current {
            if watching.paused && received.elapsed() > FORGET_PAUSED {
                current = None;
                waiting = true;
            } else if sent.elapsed() > REPEAT {
                waiting = true;
            }
        }
        if !waiting {
            continue;
        }
        if discord.is_none() {
            if current.is_none() {
                waiting = false;
                continue;
            }
            discord = connect(id);
        }
        let Some(connection) = &mut discord else {
            continue;
        };
        let activity = current
            .as_ref()
            .map(|(watching, seen)| watching.activity(*seen));
        if set_activity(connection, activity).is_ok() {
            waiting = false;
            sent = Instant::now();
            thread::sleep(PAUSE_BETWEEN_UPDATES);
        } else {
            discord = None;
        }
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_millis() as u64)
}

#[cfg(windows)]
type Connection = std::fs::File;
#[cfg(unix)]
type Connection = std::os::unix::net::UnixStream;

#[cfg(windows)]
fn open(number: u32) -> io::Result<Connection> {
    std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(format!(r"\\.\pipe\discord-ipc-{number}"))
}

#[cfg(unix)]
fn open(number: u32) -> io::Result<Connection> {
    Connection::connect(env::temp_dir().join(format!("discord-ipc-{number}")))
}

/// Several Discord apps can run at once, each with its own number.
fn connect(id: &str) -> Option<Connection> {
    (0..10).find_map(|number| {
        let mut connection = open(number).ok()?;
        let hello = json!({ "v": 1, "client_id": id });
        write_message(&mut connection, HANDSHAKE, &hello).ok()?;
        read_answer(&mut connection).ok()?;
        Some(connection)
    })
}

fn set_activity(discord: &mut (impl Read + Write), activity: Option<Value>) -> io::Result<()> {
    let command = json!({
        "cmd": "SET_ACTIVITY",
        "args": { "pid": process::id(), "activity": activity },
        "nonce": now().to_string(),
    });
    write_message(discord, FRAME, &command)?;
    let answer = read_answer(discord)?;
    if env::var_os("MIRURO_LOG").is_some() {
        eprintln!("discord {answer}");
    }
    Ok(())
}

/// Every message is its kind and length, then JSON.
fn write_message(discord: &mut impl Write, kind: u32, body: &Value) -> io::Result<()> {
    let body = body.to_string();
    let mut message = Vec::with_capacity(8 + body.len());
    message.extend(kind.to_le_bytes());
    message.extend((body.len() as u32).to_le_bytes());
    message.extend(body.as_bytes());
    discord.write_all(&message)
}

fn read_answer(discord: &mut impl Read) -> io::Result<Value> {
    loop {
        let (mut kind, mut length) = ([0; 4], [0; 4]);
        discord.read_exact(&mut kind)?;
        discord.read_exact(&mut length)?;
        let length = u32::from_le_bytes(length);
        if length > 1 << 20 {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut body = vec![0; length as usize];
        discord.read_exact(&mut body)?;
        match u32::from_le_bytes(kind) {
            FRAME => return Ok(serde_json::from_slice(&body)?),
            CLOSE => return Err(io::ErrorKind::ConnectionAborted.into()),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const COVER: &str = "https://s4.anilist.co/file/anilistcdn/media/anime/cover/large/bx1.png";

    fn message(season: &str, paused: bool) -> String {
        let page = json!({
            "title": "Some Anime Season 2", "season": season, "episode": "2",
            "cover": COVER, "position": 152.5, "duration": 1420.0, "paused": paused,
        });
        format!("watch {page}")
    }

    fn activity(message: &str) -> Value {
        parse_watching(message)
            .unwrap()
            .unwrap()
            .activity(1_000_000)
    }

    #[test]
    fn shows_a_playing_episode() {
        let shown = activity(&message("Season 2", false));
        assert_eq!(shown["type"], 3);
        assert_eq!(shown["name"], "Some Anime");
        assert_eq!(shown["details"], "Season 2 · Episode 2");
        assert_eq!(shown["assets"]["large_image"], COVER);
        assert_eq!(
            shown["timestamps"],
            json!({ "start": 847_500, "end": 2_267_500 })
        );
    }

    #[test]
    fn shows_where_an_episode_is_paused() {
        let shown = activity(&message("", true));
        assert_eq!(shown["name"], "Some Anime Season 2");
        assert_eq!(shown["details"], "Episode 2");
        assert_eq!(shown["state"], "Paused at 2:32");
        assert!(shown.get("timestamps").is_none());
        assert_eq!(clock(3725.0), "1:02:05");
    }

    #[test]
    fn rejects_unexpected_messages() {
        assert_eq!(parse_watching("watch null"), Some(None));
        for bad in ["", "watch", "watch {}", "watch 1", "rgb 1 2 3"] {
            assert_eq!(parse_watching(bad), None, "{bad}");
        }
        assert!(is_cover(COVER));
        for bad in [
            "",
            "http://s4.anilist.co/a",
            "https://evil.com/a",
            "https://s4.anilist.co.evil.com/",
        ] {
            assert!(!is_cover(bad), "{bad}");
        }
    }

    #[test]
    fn keeps_text_within_discords_limits() {
        assert_eq!(fit("K"), "K (anime)");
        assert_eq!(fit(&"あ".repeat(200)).chars().count(), 128);
    }

    #[test]
    fn frames_messages() {
        let mut wire = Vec::new();
        write_message(&mut wire, FRAME, &json!({ "a": 1 })).unwrap();
        assert_eq!(wire[..8], [1, 0, 0, 0, 7, 0, 0, 0]);
        assert_eq!(read_answer(&mut &wire[..]).unwrap(), json!({ "a": 1 }));
        wire[0] = 2;
        assert!(read_answer(&mut &wire[..]).is_err());
    }
}
