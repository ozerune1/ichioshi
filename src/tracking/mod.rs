//! Your anime lists on AniList and MyAnimeList: signing in, reading the
//! lists, and changing an entry's status, score and progress.
//!
//! Both sites need an API client registered by the user (they don't let
//! apps sign people in otherwise). Sign-in sends the browser back to a
//! server on 127.0.0.1 at a fixed port, the redirect URL given when
//! registering the client.

pub mod anilist;
pub(crate) mod callback;
pub mod mal;
pub mod queue;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::time::Duration;

use anyhow::Result;
use serde::{Deserialize, Serialize};

/// The port in the redirect URLs registered with AniList and MyAnimeList.
pub const PORT: u16 = 47341;

/// An API client: its ID, and its secret ("" if it has none).
pub type Client = (String, String);

/// The API client a release build carries for `service`, so signing in
/// needs no setup: given when building (`ICHIOSHI_ANILIST_CLIENT_ID` and
/// `_SECRET`; `ICHIOSHI_MAL_CLIENT_ID`, and `_SECRET` if it has one), never
/// in the repository. AniList's needs both.
pub fn built_in(service: Service) -> Option<Client> {
    let given = |s: Option<&'static str>| s.map(str::trim).filter(|s| !s.is_empty());
    match service {
        Service::AniList => Some((
            given(option_env!("ICHIOSHI_ANILIST_CLIENT_ID"))?.to_owned(),
            given(option_env!("ICHIOSHI_ANILIST_CLIENT_SECRET"))?.to_owned(),
        )),
        Service::Mal => Some((
            given(option_env!("ICHIOSHI_MAL_CLIENT_ID"))?.to_owned(),
            given(option_env!("ICHIOSHI_MAL_CLIENT_SECRET"))
                .unwrap_or_default()
                .to_owned(),
        )),
    }
}

/// The client to use: your own, if you've given its ID; else the one built
/// in (if there's one).
pub fn client(own_id: &str, own_secret: &str, built_in: Option<&Client>) -> Option<Client> {
    let id = own_id.trim();
    if !id.is_empty() {
        return Some((id.to_owned(), own_secret.trim().to_owned()));
    }
    built_in.cloned()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Service {
    AniList,
    Mal,
}

impl Service {
    pub fn name(self) -> &'static str {
        match self {
            Service::AniList => "AniList",
            Service::Mal => "MyAnimeList",
        }
    }

    fn path(self) -> &'static str {
        match self {
            Service::AniList => "anilist",
            Service::Mal => "mal",
        }
    }
}

/// Where a list entry stands (the same on both sites).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Status {
    #[default]
    Watching,
    Planning,
    Completed,
    Rewatching,
    Paused,
    Dropped,
}

impl Status {
    pub const ALL: [Status; 6] = [
        Status::Watching,
        Status::Planning,
        Status::Completed,
        Status::Rewatching,
        Status::Paused,
        Status::Dropped,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Status::Watching => "Watching",
            Status::Planning => "Plan to watch",
            Status::Completed => "Completed",
            Status::Rewatching => "Rewatching",
            Status::Paused => "On hold",
            Status::Dropped => "Dropped",
        }
    }

    /// Its name for a kind: manga are read ("Reading", "Plan to read").
    pub fn label(self, kind: crate::media::MediaKind) -> &'static str {
        match (kind.lists(), self) {
            (crate::media::MediaKind::Manga, Status::Watching) => "Reading",
            (crate::media::MediaKind::Manga, Status::Planning) => "Plan to read",
            (crate::media::MediaKind::Manga, Status::Rewatching) => "Rereading",
            _ => self.name(),
        }
    }
}

/// An anime (or manga) on a list.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub status: Status,
    /// Out of 10 (AniList keeps tenths); 0 is no score.
    pub score: f32,
    /// Episodes watched (manga: chapters read).
    pub progress: u32,
    /// A manga's volumes read.
    #[serde(default)]
    pub volumes: u32,
    /// The day it was started, and finished: "2027-01-31" (or only the
    /// month, or the year, if that's all the list says).
    #[serde(default)]
    pub started: Option<String>,
    #[serde(default)]
    pub finished: Option<String>,
    /// Your notes on it (MyAnimeList calls them comments).
    #[serde(default)]
    pub notes: String,
}

impl Entry {
    /// "8", "7.5", or "–".
    pub fn score_text(&self) -> String {
        score_text(self.score)
    }
}

pub fn score_text(score: f32) -> String {
    if score <= 0.0 {
        "–".to_owned()
    } else if (score - score.round()).abs() < 0.05 {
        format!("{:.0}", score.round())
    } else {
        format!("{score:.1}")
    }
}

/// Today, here, as the lists write days.
pub fn today() -> String {
    chrono::Local::now().date_naive().to_string()
}

/// The day it was here at a Unix time (none: today).
pub fn day_at(at: i64) -> String {
    chrono::DateTime::from_timestamp(at, 0)
        .filter(|_| at > 0)
        .map_or_else(today, |t| {
            t.with_timezone(&chrono::Local).date_naive().to_string()
        })
}

/// "31 Jan 2027", "Jan 2027" or "2027"; none for one without a year.
fn day_text(day: &str) -> Option<String> {
    use chrono::NaiveDate;
    if day.is_empty() || day.starts_with("0000") {
        return None;
    }
    if let Ok(d) = NaiveDate::parse_from_str(day, "%Y-%m-%d") {
        return Some(d.format("%-d %b %Y").to_string());
    }
    if let Ok(d) = NaiveDate::parse_from_str(&format!("{day}-01"), "%Y-%m-%d") {
        return Some(d.format("%b %Y").to_string());
    }
    Some(day.to_owned())
}

/// "Started 3 Jan 2027 · Finished 31 Jan 2027", or what's known of it.
pub fn days_text(started: Option<&str>, finished: Option<&str>) -> Option<String> {
    let said: Vec<String> = [("Started", started), ("Finished", finished)]
        .into_iter()
        .filter_map(|(what, day)| Some(format!("{what} {}", day_text(day?)?)))
        .collect();
    (!said.is_empty()).then(|| said.join(" · "))
}

/// MyAnimeList's words for its scores.
pub fn score_word(score: u32) -> &'static str {
    match score {
        10 => "Masterpiece",
        9 => "Great",
        8 => "Very good",
        7 => "Good",
        6 => "Fine",
        5 => "Average",
        4 => "Bad",
        3 => "Very bad",
        2 => "Horrible",
        1 => "Appalling",
        _ => "No score",
    }
}

/// One change to an entry.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Change {
    Status(Status),
    Score(f32),
    Progress(u32),
    /// Episode n was watched (in the player): progress up to it (never
    /// back), and the status follows: watching, or completed at the end.
    Watched(u32),
    /// A manga's volume n was read: its volumes up to it (never back), and
    /// it's being read.
    Volumes(u32),
    /// Your notes on it, in place of what they were (not for a title that
    /// isn't on the list: they don't put it there).
    Notes(String),
    /// Off the list.
    Remove,
}

impl Change {
    /// Made by you on a list, not by watching or reading.
    pub fn by_hand(&self) -> bool {
        !matches!(self, Change::Watched(_) | Change::Volumes(_))
    }

    /// The entry after the change (none: it's off the list). Completing
    /// sets progress to the episode count (when known), and reaching that
    /// completes it, as on both sites.
    pub fn apply(&self, entry: Option<&Entry>, episodes: Option<u32>) -> Option<Entry> {
        let total = episodes.filter(|n| *n > 0);
        if let (Change::Notes(_), None) = (self, entry) {
            return None;
        }
        let mut e = entry.cloned().unwrap_or_default();
        match *self {
            Change::Remove => return None,
            Change::Notes(ref n) => e.notes = n.clone(),
            Change::Status(s) => {
                e.status = s;
                if s == Status::Completed
                    && let Some(n) = total
                {
                    e.progress = n;
                }
            }
            Change::Score(s) => e.score = s.clamp(0.0, 10.0),
            Change::Progress(p) => {
                let p = total.map_or(p, |n| p.min(n));
                if total == Some(p) && p > e.progress {
                    e.status = Status::Completed;
                }
                e.progress = p;
            }
            Change::Volumes(n) => {
                if n <= e.volumes && entry.is_some() {
                    return Some(e);
                }
                e.volumes = n;
                if matches!(
                    e.status,
                    Status::Planning | Status::Paused | Status::Dropped
                ) {
                    e.status = Status::Watching;
                }
            }
            Change::Watched(n) => {
                let n = total.map_or(n, |t| n.min(t));
                // (All of them watched before how many there are was known:
                // completed by the last one, though it's counted already.)
                let last = total == Some(n);
                let finishes = last && e.status != Status::Completed;
                if n <= e.progress && entry.is_some() && !finishes {
                    return Some(e);
                }
                e.progress = n.max(e.progress);
                e.status = match e.status {
                    _ if last => Status::Completed,
                    Status::Planning | Status::Paused | Status::Dropped => Status::Watching,
                    other => other,
                };
            }
        }
        Some(e)
    }
}

/// A list as a site gave it, by the site's IDs.
#[derive(Debug, Default)]
pub struct Listing {
    pub entries: HashMap<u64, Entry>,
    /// What it says of the titles themselves (AniList's lists).
    pub about: HashMap<u64, About>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct About {
    pub title: String,
    /// Episodes, or chapters.
    pub episodes: Option<u32>,
    pub mal: Option<u64>,
    pub adult: bool,
}

/// A site answered, but with an error.
#[derive(Debug)]
pub struct SiteError {
    pub service: Service,
    /// HTTP's.
    pub status: u16,
    /// In its words, if it said.
    pub said: String,
    /// How long it asks to be left alone.
    pub wait: Option<Duration>,
}

impl SiteError {
    /// It may well work later: too many requests, or the site's trouble
    /// (both say 403 when they're overwhelmed).
    pub fn passing(&self) -> bool {
        matches!(self.status, 403 | 408 | 425 | 429 | 500..)
    }
}

impl std::fmt::Display for SiteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let name = self.service.name();
        match self.status {
            429 => write!(f, "{name} is getting too many requests"),
            s if self.passing() => write!(f, "{name} is having trouble (HTTP {s})"),
            s if self.said.is_empty() => write!(f, "{name} refused (HTTP {s})"),
            _ => write!(f, "{name} refused: {}", self.said),
        }
    }
}

impl std::error::Error for SiteError {}

/// Why a change didn't get through, in a few words ("MyAnimeList couldn't
/// be reached").
pub fn trouble(service: Service, e: &anyhow::Error) -> String {
    let name = service.name();
    let timed_out = e.chain().any(|c| {
        c.downcast_ref::<reqwest::Error>()
            .is_some_and(|r| r.is_timeout())
    });
    if timed_out {
        format!("{name} took too long to answer")
    } else if crate::net::dropped(e) {
        format!("{name} couldn't be reached")
    } else {
        e.to_string()
    }
}

/// The token stopped working: sign in again.
#[derive(Debug)]
pub struct SignedOut;

impl std::fmt::Display for SignedOut {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("signed out; sign in again")
    }
}

impl std::error::Error for SignedOut {}

/// The sites' addresses (tests point them at mock servers).
#[derive(Clone, Debug)]
pub struct Endpoints {
    pub anilist_auth: String,
    pub anilist_token: String,
    pub anilist_api: String,
    pub mal_auth: String,
    pub mal_token: String,
    pub mal_api: String,
    /// The sign-in callback's port: `PORT`, or 0 for any (tests).
    pub port: u16,
}

impl Default for Endpoints {
    fn default() -> Self {
        Self {
            anilist_auth: "https://anilist.co/api/v2/oauth/authorize".into(),
            anilist_token: "https://anilist.co/api/v2/oauth/token".into(),
            anilist_api: "https://graphql.anilist.co".into(),
            mal_auth: "https://myanimelist.net/v1/oauth2/authorize".into(),
            mal_token: "https://myanimelist.net/v1/oauth2/token".into(),
            mal_api: "https://api.myanimelist.net/v2".into(),
            port: PORT,
        }
    }
}

/// The redirect URL to register for a service.
pub fn redirect_url(service: Service) -> String {
    format!("http://127.0.0.1:{PORT}/{}", service.path())
}

/// The accounts, saved in `tracking.json` (only you can read it).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub anilist: AniListAccount,
    pub mal: MalAccount,
    /// MyAnimeList's IDs for AniList's, as AniList gives them.
    pub mal_ids: BTreeMap<u64, u64>,
    /// Update the lists when an episode is finished in the player.
    pub sync_watched: bool,
    /// Titles kept off the lists (AniList's IDs): watching them doesn't
    /// add them.
    pub off_lists: BTreeSet<u64>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            anilist: Default::default(),
            mal: Default::default(),
            mal_ids: BTreeMap::new(),
            sync_watched: true,
            off_lists: BTreeSet::new(),
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AniListAccount {
    pub client_id: String,
    pub client_secret: String,
    pub token: Option<String>,
    /// Unix time.
    pub expires_at: i64,
    pub user: Option<anilist::User>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MalAccount {
    pub client_id: String,
    /// Only for clients MyAnimeList gave one.
    pub client_secret: String,
    pub tokens: Option<mal::Tokens>,
    pub user: Option<String>,
}

impl Config {
    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|t| match serde_json::from_str(&t) {
                Ok(c) => Some(c),
                Err(e) => {
                    tracing::warn!("ignoring unreadable {}: {e}", path.display());
                    None
                }
            })
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        crate::fsutil::write_private(path, &serde_json::to_vec_pretty(self)?)
    }

    pub fn signed_in(&self, service: Service) -> bool {
        match service {
            Service::AniList => self.anilist.token.is_some() && self.anilist.user.is_some(),
            Service::Mal => self.mal.tokens.is_some(),
        }
    }
}

#[cfg(test)]
pub(crate) mod pretend;
#[cfg(test)]
mod tests;
