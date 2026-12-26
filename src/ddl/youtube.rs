//! Official YouTube channels' free episodes (studios' and distributors'
//! own uploads): found with the YouTube Data API (v3, the app's own key,
//! built in from the repository's secrets as `ICHIOSHI_YOUTUBE_API_KEY`;
//! without one, YouTube isn't offered), played only in YouTube's own
//! embedded player (its IFrame Player API, `youtube_player.html`) in a web
//! view: the phone app's own, and on a computer a window of the system's
//! (`ichioshi-web`). Never downloaded: YouTube's terms allow only its own
//! player. Its ads are YouTube's to play.
//!
//! A channel's playlists (one a show, mostly) are listed, a show's found
//! by its names, its videos' titles say which episode each is. A video
//! that can't be embedded (its uploader turned that off), isn't public, is
//! age-restricted, or is blocked where you are isn't offered. Where you
//! are is as Pluto TV's session says (by your address); not known, a video
//! limited to some countries isn't offered.
//!
//! Each request costs the key's daily quota (a playlist page, a page of a
//! playlist's videos, or 50 videos' status: one unit each; never a search,
//! which costs a hundred): the channels' playlists are kept for half a day.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use regex::Regex;
use serde_json::Value;

use super::anizone::{Wanted, plain};
use super::{AGENT, Found};
use crate::streams::{StreamEpisode, StreamSite};

/// The channels whose own uploads are looked through: (channel ID, whose).
pub const CHANNELS: &[(&str, &str)] = &[
    ("UCGbshtvS9t-8CW11W7TooQg", "Muse Asia"),
    ("UC0wNSTMWIL3qaorLx0jie6A", "Ani-One Asia"),
    ("UC6pGDc4bFGD1_36IKv3FnYg", "Crunchyroll"),
    ("UC2hkXRtoHZLbUUwQwFGmI7Q", "TMS Entertainment"),
    ("UCTTv0NxWnJsNzAY3Ivj61zg", "Toei Animation"),
    ("UCV1da9peoqEwqr45bpTJsbQ", "VIZ Media"),
    ("UCQ5URCSs1f5Cz9rh-cDGxNQ", "Bandai Namco Filmworks"),
    // Bandai Namco Filmworks' international channel for one of its series.
    ("UCejtUitnpnf8Be-v5NuDSLw", "Bandai Namco Filmworks"),
];

/// A stand-in for the Data API, for tests (its key then a made-up one).
#[cfg_attr(not(test), allow(dead_code))]
pub static BASE: Mutex<Option<String>> = Mutex::new(None);

fn api_base() -> Option<String> {
    #[cfg(test)]
    {
        return BASE.lock().unwrap().clone();
    }
    #[allow(unreachable_code)]
    Some("https://www.googleapis.com/youtube/v3".into())
}

/// The app's key for the Data API, as built in (never shown or logged).
fn key() -> Option<String> {
    #[cfg(test)]
    {
        return BASE.lock().unwrap().as_ref().map(|_| "test-key".to_owned());
    }
    #[allow(unreachable_code)]
    option_env!("ICHIOSHI_YOUTUBE_API_KEY")
        .map(str::trim)
        .filter(|k| !k.is_empty())
        .map(str::to_owned)
}

/// Whether YouTube can be offered (this build has the app's key).
pub fn available() -> bool {
    key().is_some()
}

const SITE: &str = "YouTube";

/// The Data API's answer to `what` (`playlists`, `playlistItems`,
/// `videos`) with `query`; its error said (the key never is).
async fn api(http: &reqwest::Client, what: &str, query: &[(&str, &str)]) -> Result<Value> {
    let (Some(base), Some(key)) = (api_base(), key()) else {
        bail!("this build of Ichioshi has no YouTube key");
    };
    let resp = http
        .get(format!("{base}/{what}"))
        .query(query)
        .query(&[("key", key.as_str())])
        .header(reqwest::header::USER_AGENT, AGENT)
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .map_err(|e| anyhow::Error::new(e.without_url()).context("couldn't reach YouTube"))?;
    let status = resp.status();
    let body = resp
        .text()
        .await
        .map_err(|e| anyhow::Error::new(e.without_url()))?;
    let v: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
    if !status.is_success() {
        let reason = v["error"]["errors"][0]["reason"]
            .as_str()
            .or(v["error"]["status"].as_str())
            .unwrap_or("");
        match reason {
            "quotaExceeded" | "dailyLimitExceeded" | "rateLimitExceeded" => {
                bail!("{SITE}'s daily allowance for Ichioshi is used up; try again tomorrow")
            }
            "playlistNotFound" | "channelNotFound" => return Ok(Value::Null),
            _ => bail!("{SITE} returned HTTP {status} {reason}"),
        }
    }
    Ok(v)
}

/// A channel's playlist.
#[derive(Clone, Debug, PartialEq)]
struct Playlist {
    id: String,
    title: String,
}

/// The channels' playlists, kept for half a day.
static PLAYLISTS: Mutex<Option<(Instant, Vec<Playlist>)>> = Mutex::new(None);

/// The playlists kept, forgotten (tests: another stand-in's).
#[cfg(test)]
pub(super) fn forget_playlists() {
    *PLAYLISTS.lock().unwrap() = None;
}

/// Pages of a channel's playlists at most (fifty a page).
const PLAYLIST_PAGES: usize = 30;
/// Pages of a playlist's videos at most (fifty a page).
const VIDEO_PAGES: usize = 12;

/// Every page of a list (`items`, its `nextPageToken`), up to `pages`.
async fn all_pages(
    http: &reqwest::Client,
    what: &str,
    query: &[(&str, &str)],
    pages: usize,
) -> Result<Vec<Value>> {
    let mut out = Vec::new();
    let mut token = String::new();
    for _ in 0..pages {
        let v = {
            let mut q = query.to_vec();
            if !token.is_empty() {
                q.push(("pageToken", token.as_str()));
            }
            api(http, what, &q).await?
        };
        out.extend(v["items"].as_array().cloned().unwrap_or_default());
        match v["nextPageToken"].as_str() {
            Some(t) if !t.is_empty() => token = t.to_owned(),
            _ => break,
        }
    }
    Ok(out)
}

async fn playlists(http: &reqwest::Client) -> Result<Vec<Playlist>> {
    if let Some((at, all)) = PLAYLISTS.lock().unwrap().clone()
        && at.elapsed() < Duration::from_secs(12 * 3600)
    {
        return Ok(all);
    }
    let mut all = Vec::new();
    for (channel, whose) in CHANNELS {
        let items = match all_pages(
            http,
            "playlists",
            &[
                ("part", "snippet"),
                ("channelId", channel),
                ("maxResults", "50"),
                ("fields", "nextPageToken,items(id,snippet/title)"),
            ],
            PLAYLIST_PAGES,
        )
        .await
        {
            Ok(i) => i,
            Err(e) if format!("{e:#}").contains("allowance") => return Err(e),
            Err(e) => {
                tracing::info!("{SITE}: {whose}'s playlists: {e:#}");
                continue;
            }
        };
        all.extend(items.iter().filter_map(|p| {
            Some(Playlist {
                id: p["id"].as_str()?.to_owned(),
                title: p["snippet"]["title"].as_str()?.to_owned(),
            })
        }));
    }
    *PLAYLISTS.lock().unwrap() = Some((Instant::now(), all.clone()));
    Ok(all)
}

/// A playlist's title as a show's name: without the tags channels put
/// around it ("[2031 Oct] Lamp Street [English Sub]", "《Lamp Street》",
/// "Lamp Street (Multi-Subs)" are "Lamp Street").
fn show_name(title: &str) -> String {
    static LEAD: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^\s*(?:\[[^\]]*\]|【[^】]*】)\s*").unwrap());
    static TAIL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\s*(?:\[[^\]]*\]|【[^】]*】|\((?:[^()]*\b(?:sub|subs|subbed|subtitles?|dub|dubbed|english|multi|full episodes?|eng|chinese|indonesian|thai|vietnamese)\b[^()]*)\))\s*$").unwrap()
    });
    let mut t = title.trim().to_owned();
    while let Some(m) = LEAD.find(&t) {
        t = t[m.end()..].to_owned();
    }
    while let Some(m) = TAIL.find(&t) {
        if m.start() == 0 {
            break;
        }
        t = t[..m.start()].to_owned();
    }
    t.trim()
        .trim_start_matches('《')
        .trim_end_matches('》')
        .trim()
        .to_owned()
}

/// Which episode a video is, from its title ("Lamp Street - Episode 03
/// [English Sub]", "《Lamp Street》EP3", "#03", "第3話"); none for a
/// preview, a trailer, a recap or the like.
fn episode_number(title: &str) -> Option<u32> {
    static EXTRA: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\b(?:preview|trailer|teaser|pv|cm|promo|promotion|recap|creditless|mini animation|sneak peek|announcement|behind the scenes|making of)\b|予告").unwrap()
    });
    static NUMBER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)(?:\bepisod(?:e|io|ue)?|\bep\.?|\btập|ตอนที่|第)\s*#?\s*0*(\d{1,4})(?:\D|$)|#0*(\d{1,4})(?:\D|$)").unwrap()
    });
    if EXTRA.is_match(title) {
        return None;
    }
    let c = NUMBER.captures(title)?;
    let n: u32 = c.get(1).or(c.get(2))?.as_str().parse().ok()?;
    (n > 0).then_some(n)
}

/// Whether a video can be played here: embeddable, public, not
/// age-restricted, and not blocked where you are (`country`; not known: not
/// one limited to some countries).
fn playable_here(v: &Value, country: Option<&str>) -> bool {
    if v["status"]["embeddable"] != true || v["status"]["privacyStatus"] != "public" {
        return false;
    }
    if v["contentDetails"]["contentRating"]["ytRating"] == "ytAgeRestricted" {
        return false;
    }
    let r = &v["contentDetails"]["regionRestriction"];
    let has = |list: &Value, c: &str| {
        list.as_array()
            .is_some_and(|a| a.iter().any(|x| x.as_str() == Some(c)))
    };
    match (country, r.is_object()) {
        (_, false) => true,
        (None, true) => false,
        (Some(c), true) => {
            (r["allowed"].is_null() || has(&r["allowed"], c)) && !has(&r["blocked"], c)
        }
    }
}

/// A playlist's episodes (its videos that say which they are; the first of
/// each), as (episode, video ID).
async fn playlist_episodes(http: &reqwest::Client, playlist: &str) -> Result<Vec<(u32, String)>> {
    let items = all_pages(
        http,
        "playlistItems",
        &[
            ("part", "snippet"),
            ("playlistId", playlist),
            ("maxResults", "50"),
            (
                "fields",
                "nextPageToken,items(snippet(title,resourceId/videoId))",
            ),
        ],
        VIDEO_PAGES,
    )
    .await?;
    let mut out: Vec<(u32, String)> = Vec::new();
    for i in &items {
        let (Some(title), Some(id)) = (
            i["snippet"]["title"].as_str(),
            i["snippet"]["resourceId"]["videoId"].as_str(),
        ) else {
            continue;
        };
        if let Some(n) = episode_number(title)
            && !out.iter().any(|(m, _)| *m == n)
        {
            out.push((n, id.to_owned()));
        }
    }
    Ok(out)
}

/// Which of these videos can be played here (fifty asked at a time).
async fn playable_videos(
    http: &reqwest::Client,
    ids: &[String],
    country: Option<&str>,
) -> Result<Vec<String>> {
    let mut ok = Vec::new();
    for chunk in ids.chunks(50) {
        let joined = chunk.join(",");
        let v = api(
            http,
            "videos",
            &[
                ("part", "status,contentDetails"),
                ("id", &joined),
                ("maxResults", "50"),
                (
                    "fields",
                    "items(id,status(embeddable,privacyStatus),contentDetails(regionRestriction,contentRating/ytRating))",
                ),
            ],
        )
        .await?;
        ok.extend(
            v["items"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|v| playable_here(v, country))
                .filter_map(|v| v["id"].as_str().map(str::to_owned)),
        );
    }
    Ok(ok)
}

/// The show on the channels: its playlists (one of its names, the
/// channels' tags aside), their episodes that can be played here (the
/// first channel's of each, as many as AniList has). Films aren't looked
/// for (they're seldom whole on these channels).
pub async fn find(
    http: &reqwest::Client,
    want: &Wanted,
    country: Option<&str>,
) -> Result<Option<Found>> {
    if !available() || want.format.as_deref() == Some("MOVIE") {
        return Ok(None);
    }
    let names: Vec<String> = (want.names.iter())
        .map(|n| plain(n))
        .filter(|n| n.len() >= 3)
        .collect();
    if names.is_empty() {
        return Ok(None);
    }
    let lists: Vec<Playlist> = playlists(http)
        .await?
        .into_iter()
        .filter(|p| names.contains(&plain(&show_name(&p.title))))
        .take(4)
        .collect();
    let wanted = want.episodes.filter(|n| *n > 0);
    let mut found: HashMap<u32, String> = HashMap::new();
    for list in &lists {
        let eps: Vec<(u32, String)> = playlist_episodes(http, &list.id)
            .await?
            .into_iter()
            .filter(|(n, _)| wanted.is_none_or(|w| *n <= w) && !found.contains_key(n))
            .collect();
        if eps.is_empty() {
            continue;
        }
        let ids: Vec<String> = eps.iter().map(|(_, id)| id.clone()).collect();
        let ok = playable_videos(http, &ids, country).await?;
        for (n, id) in eps {
            if ok.contains(&id) {
                found.entry(n).or_insert(id);
            }
        }
    }
    if found.is_empty() {
        return Ok(None);
    }
    let mut episodes: Vec<StreamEpisode> = found
        .into_iter()
        .map(|(n, id)| StreamEpisode {
            site: StreamSite::YouTube,
            episode: n,
            url: id,
            title: format!("{} - {n:02}", want.title),
        })
        .collect();
    episodes.sort_by_key(|e| e.episode);
    Ok(Some(Found {
        episodes,
        resolution: None,
    }))
}

/// Whether this is a YouTube video's ID (eleven of its letters).
pub fn is_video_id(id: &str) -> bool {
    id.len() == 11
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// The player's page for a video (`youtube_player.html`, filled in): where
/// it starts is said in its address (`?start=` seconds).
pub fn player_page(video: &str, title: &str) -> Result<String> {
    if !is_video_id(video) {
        bail!("that isn't a YouTube video");
    }
    let escaped: String = title
        .chars()
        .map(|c| match c {
            '<' => "&lt;".to_owned(),
            '>' => "&gt;".to_owned(),
            '&' => "&amp;".to_owned(),
            '"' => "&quot;".to_owned(),
            c => c.to_string(),
        })
        .collect();
    Ok(include_str!("youtube_player.html")
        .replace("__VIDEO__", video)
        .replace("__TITLE__", &escaped))
}

/// What YouTube's player's error means, said (`error` from its page).
pub fn error_text(code: i64) -> &'static str {
    match code {
        100 => "YouTube says this video was removed or is private",
        101 | 150 => {
            "YouTube won't play this video here (blocked by the uploader or in your region); it \
             may still play on YouTube's site"
        }
        153 => "YouTube's player wasn't told where it's shown (no Referer); it can't play",
        5 => "This web view can't play YouTube's video",
        _ => "YouTube's player couldn't play it",
    }
}

/// How far YouTube's player got, as its page says it (a line of JSON:
/// position, duration, state; or an error's code).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Said {
    pub position: f64,
    pub duration: f64,
    pub error: Option<i64>,
    pub ended: bool,
}

impl Said {
    /// Takes in what the page said (a line of JSON).
    pub fn take(&mut self, line: &str) {
        let Ok(v) = serde_json::from_str::<Value>(line.trim()) else {
            return;
        };
        if let Some(e) = v["error"].as_i64() {
            self.error = Some(e);
        }
        if let (Some(p), Some(d)) = (v["position"].as_f64(), v["duration"].as_f64())
            && d > 0.0
        {
            self.position = p.max(0.0);
            self.duration = d;
        }
        // (YT.PlayerState.ENDED.)
        if v["state"].as_i64() == Some(0) {
            self.ended = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock_http::{Resp, mock, reply};
    use serde_json::json;

    #[test]
    fn reads_playlists_and_titles() {
        assert_eq!(
            show_name("[2031 Oct] Lamp Street [English Sub]"),
            "Lamp Street"
        );
        assert_eq!(show_name("《Lamp Street》"), "Lamp Street");
        assert_eq!(show_name("Lamp Street (Multi-Subs)"), "Lamp Street");
        assert_eq!(
            show_name("Lamp Street Season 2 [English Sub]"),
            "Lamp Street Season 2"
        );
        assert_eq!(
            show_name("Night Tide (Lamp Street)"),
            "Night Tide (Lamp Street)"
        );
        assert_eq!(show_name("【Full Episodes】Night Tide"), "Night Tide");

        assert_eq!(
            episode_number("《Lamp Street》 - Episode 03 [English Sub]"),
            Some(3)
        );
        assert_eq!(episode_number("Lamp Street EP12 | Multi-Subs"), Some(12));
        assert_eq!(episode_number("Lamp Street Ep. 7"), Some(7));
        assert_eq!(episode_number("Lamp Street #04"), Some(4));
        assert_eq!(episode_number("ランプ通り 第5話"), Some(5));
        assert_eq!(episode_number("Lamp Street Tập 9"), Some(9));
        assert_eq!(
            episode_number("《Lamp Street》 - Preview of Episode 09"),
            None
        );
        assert_eq!(episode_number("《Lamp Street》 - Mini Animation 07"), None);
        assert_eq!(episode_number("Lamp Street | Official Trailer"), None);
        assert_eq!(episode_number("Lamp Street PV 2"), None);
        assert_eq!(episode_number("Lamp Street"), None);

        assert!(is_video_id("M7lc1UVf-VE"));
        assert!(!is_video_id("M7lc1UVf-V\""));
        assert!(!is_video_id("short"));
    }

    #[test]
    fn plays_only_what_may_be_played_here() {
        let v = |embeddable: bool, privacy: &str, region: Value, rating: &str| {
            json!({
                "status": {"embeddable": embeddable, "privacyStatus": privacy},
                "contentDetails": {"regionRestriction": region, "contentRating": {"ytRating": rating}},
            })
        };
        let open = v(true, "public", Value::Null, "");
        assert!(playable_here(&open, None));
        assert!(playable_here(&open, Some("US")));
        assert!(!playable_here(
            &v(false, "public", Value::Null, ""),
            Some("US")
        ));
        assert!(!playable_here(
            &v(true, "unlisted", Value::Null, ""),
            Some("US")
        ));
        assert!(!playable_here(
            &v(true, "public", Value::Null, "ytAgeRestricted"),
            Some("US")
        ));
        let asia = v(true, "public", json!({"allowed": ["SG", "MY", "PH"]}), "");
        assert!(playable_here(&asia, Some("SG")));
        assert!(!playable_here(&asia, Some("US")));
        assert!(!playable_here(&asia, None), "where you are not known");
        let not_jp = v(true, "public", json!({"blocked": ["JP"]}), "");
        assert!(playable_here(&not_jp, Some("US")));
        assert!(!playable_here(&not_jp, Some("JP")));
        let nowhere = v(true, "public", json!({"allowed": []}), "");
        assert!(!playable_here(&nowhere, Some("US")));
    }

    #[test]
    fn its_page_and_what_it_says() {
        let page = player_page("M7lc1UVf-VE", "Lamp Street <1>").unwrap();
        assert!(page.contains("var video = \"M7lc1UVf-VE\";"));
        assert!(page.contains("<title>Lamp Street &lt;1&gt;</title>"));
        assert!(page.contains("https://www.youtube.com/iframe_api"));
        assert!(page.contains("strict-origin-when-cross-origin"));
        assert!(!page.contains("__"), "all filled in");
        assert!(player_page("<script>", "x").is_err());
        let mut said = Said::default();
        said.take(r#"{"ready":true}"#);
        said.take(r#"{"position":61.5,"duration":1440,"state":1}"#);
        assert_eq!(
            (said.position, said.duration, said.ended),
            (61.5, 1440.0, false)
        );
        said.take(r#"{"position":0,"duration":0,"state":-1}"#);
        assert_eq!(said.position, 61.5, "a player not started yet says nothing");
        said.take(r#"{"error":150}"#);
        assert_eq!(said.error, Some(150));
        said.take(r#"{"position":1440,"duration":1440,"state":0}"#);
        assert!(said.ended);
        said.take("not JSON");
        assert!(error_text(150).contains("won't play this video here"));
    }

    /// The Data API's shapes, from a stand-in: the channels' playlists
    /// (pages of them), a show's (another channel's too), its videos that
    /// say their episode, each one's status; those that can't be played
    /// here left out; the key sent, never a search.
    #[test]
    fn finds_a_shows_episodes_on_the_channels() {
        let _net = crate::mock_http::mocked();
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                *BASE.lock().unwrap() = None;
                *PLAYLISTS.lock().unwrap() = None;
            }
        }
        let _reset = Reset;
        let rt = tokio::runtime::Runtime::new().unwrap();
        let asked = std::sync::Arc::new(Mutex::new(Vec::<String>::new()));
        let log = asked.clone();
        let server = rt.block_on(mock(move |req| {
            let path = req.target.split('?').next().unwrap().to_owned();
            let q = req.query();
            assert_eq!(q["key"], "test-key");
            log.lock().unwrap().push(path.clone());
            match path.as_str() {
                "/playlists" => match (q["channelId"].as_str(), q.get("pageToken").map(String::as_str)) {
                    ("UCGbshtvS9t-8CW11W7TooQg", None) => reply(
                        200,
                        json!({"nextPageToken": "p2", "items": [
                            {"id": "PLother", "snippet": {"title": "[2031 Oct] Night Tide [English Sub]"}},
                        ]}),
                    ),
                    ("UCGbshtvS9t-8CW11W7TooQg", Some("p2")) => reply(
                        200,
                        json!({"items": [
                            {"id": "PLlamp", "snippet": {"title": "[2031 Oct] Lamp Street [English Sub]"}},
                        ]}),
                    ),
                    ("UC0wNSTMWIL3qaorLx0jie6A", None) => reply(
                        200,
                        json!({"items": [
                            {"id": "PLlamp2", "snippet": {"title": "Lamp Street (Multi-Subs)"}},
                        ]}),
                    ),
                    // A channel that's gone.
                    ("UC6pGDc4bFGD1_36IKv3FnYg", None) => reply(
                        404,
                        json!({"error": {"code": 404, "errors": [{"reason": "channelNotFound"}]}}),
                    ),
                    _ => reply(200, json!({"items": []})),
                },
                "/playlistItems" => {
                    let item = |t: &str, id: &str| json!({"snippet": {"title": t, "resourceId": {"videoId": id}}});
                    match q["playlistId"].as_str() {
                        "PLlamp" => reply(
                            200,
                            json!({"items": [
                                item("《Lamp Street》 - Episode 01 [English Sub]", "aaaaaaaaa01"),
                                item("《Lamp Street》 - Preview of Episode 02", "aaaaaaaaapv"),
                                item("《Lamp Street》 - Episode 02 [English Sub]", "aaaaaaaaa02"),
                                item("《Lamp Street》 - Episode 03 [English Sub]", "aaaaaaaaa03"),
                                item("《Lamp Street》 - Episode 13 [English Sub]", "aaaaaaaaa13"),
                            ]}),
                        ),
                        "PLlamp2" => reply(
                            200,
                            json!({"items": [
                                item("Lamp Street EP03 | Multi-Subs", "bbbbbbbbb03"),
                                item("Lamp Street EP04 | Multi-Subs", "bbbbbbbbb04"),
                            ]}),
                        ),
                        other => panic!("unexpected playlist {other}"),
                    }
                }
                "/videos" => {
                    let ids: Vec<&str> = q["id"].split(',').collect();
                    let items: Vec<Value> = ids
                        .iter()
                        .map(|id| {
                            let (embeddable, region) = match *id {
                                // Its uploader turned embedding off.
                                "aaaaaaaaa02" => (false, Value::Null),
                                // Not here.
                                "aaaaaaaaa03" => (true, json!({"allowed": ["SG"]})),
                                _ => (true, json!({"blocked": ["JP"]})),
                            };
                            json!({"id": id, "status": {"embeddable": embeddable, "privacyStatus": "public"},
                                   "contentDetails": {"regionRestriction": region}})
                        })
                        .collect();
                    reply(200, json!({"items": items}))
                }
                other => Resp::html(404, &format!("no {other}")),
            }
        }));
        *BASE.lock().unwrap() = Some(server);
        *PLAYLISTS.lock().unwrap() = None;
        let http = reqwest::Client::new();
        let want = Wanted {
            names: vec!["Lamp Street".into()],
            year: Some(2031),
            format: Some("TV".into()),
            episodes: Some(12),
            title: "Lamp Street".into(),
        };
        let found = rt
            .block_on(find(&http, &want, Some("US")))
            .unwrap()
            .expect("on the channels");
        let got: Vec<(u32, &str)> = found
            .episodes
            .iter()
            .map(|e| (e.episode, e.url.as_str()))
            .collect();
        // 1 from the first channel; 2 can't be embedded; 3 isn't offered
        // here, so the other channel's; 4 only there; 13 past AniList's 12.
        assert_eq!(
            got,
            [(1, "aaaaaaaaa01"), (3, "bbbbbbbbb03"), (4, "bbbbbbbbb04")]
        );
        assert!(found.episodes.iter().all(|e| e.site == StreamSite::YouTube));
        let calls = asked.lock().unwrap().clone();
        assert!(!calls.iter().any(|c| c.contains("search")), "no searches");
        // The playlists kept: another show asks only for its own.
        asked.lock().unwrap().clear();
        let other = Wanted {
            names: vec!["Unheard Of".into()],
            ..want.clone()
        };
        assert!(
            rt.block_on(find(&http, &other, Some("US")))
                .unwrap()
                .is_none()
        );
        assert!(
            asked.lock().unwrap().is_empty(),
            "{:?}",
            asked.lock().unwrap()
        );
        // Where you are not known: those limited to some countries aren't.
        assert!(rt.block_on(find(&http, &want, None)).unwrap().is_none());
        // A film isn't looked for.
        let film = Wanted {
            format: Some("MOVIE".into()),
            ..want.clone()
        };
        assert!(
            rt.block_on(find(&http, &film, Some("US")))
                .unwrap()
                .is_none()
        );
    }

    /// Its daily allowance used up: said so.
    #[test]
    fn says_when_its_allowance_is_used_up() {
        let _net = crate::mock_http::mocked();
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                *BASE.lock().unwrap() = None;
                *PLAYLISTS.lock().unwrap() = None;
            }
        }
        let _reset = Reset;
        let rt = tokio::runtime::Runtime::new().unwrap();
        let server = rt.block_on(mock(|_| {
            reply(
                403,
                json!({"error": {"code": 403, "errors": [{"reason": "quotaExceeded"}]}}),
            )
        }));
        *BASE.lock().unwrap() = Some(server);
        *PLAYLISTS.lock().unwrap() = None;
        let want = Wanted {
            names: vec!["Lamp Street".into()],
            title: "Lamp Street".into(),
            ..Default::default()
        };
        let e = rt
            .block_on(find(&reqwest::Client::new(), &want, Some("US")))
            .unwrap_err();
        assert!(format!("{e:#}").contains("used up"), "{e:#}");
        assert!(!format!("{e:#}").contains("test-key"));
    }
}
