//! Niconico: d Anime Store's Niconico branch, its channel of anime on
//! Niconico. Most of it is for the store's members, but some episodes are
//! free to anyone (often a series' first, and its newest for a while after
//! it airs), and those play here with no account, as Niconico's own player
//! plays them for a visitor who isn't signed in. Mostly Japan only.
//!
//! A show is found by its Japanese name in Niconico's public search
//! ("snapshot" search API), among the branch's videos ("<name> 第N話
//! <title>"); each episode is asked of Niconico's watch API as a guest,
//! and only one it lets a guest play is offered (none outside Japan, where
//! it says so). An episode plays as its player has it ("domand"): the
//! watch API's access key, which Niconico hands every visitor with the
//! page, asks for the stream; Niconico answers with an HLS playlist
//! (AES-128, its keys in the playlist) and a cookie for it, which the
//! stream server sends with what it asks of Niconico's hosts only. Nothing
//! is taken from inside its player. Streamed only, never downloaded
//! (`StreamSite::stream_only`); nothing with DRM is played.

use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use regex::Regex;
use serde_json::Value;

use super::anizone::Wanted;
use super::{AGENT, Found, Stream, ja};
use crate::streams::{StreamEpisode, StreamSite};

/// A stand-in for all of Niconico's hosts, for tests (none: nothing
/// there).
#[cfg_attr(not(test), allow(dead_code))]
pub static BASE: Mutex<Option<String>> = Mutex::new(None);

/// Whether a test asks Niconico itself (the live test).
#[cfg(test)]
static REAL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Where its search, its pages' API and its newer API are.
struct Hosts {
    search: String,
    www: String,
    nvapi: String,
}

fn hosts() -> Hosts {
    #[cfg(test)]
    if !REAL.load(std::sync::atomic::Ordering::SeqCst) {
        let b = BASE
            .lock()
            .unwrap()
            .clone()
            .unwrap_or_else(|| "http://127.0.0.1:9".into());
        return Hosts {
            search: b.clone(),
            www: b.clone(),
            nvapi: b,
        };
    }
    #[allow(unreachable_code)]
    Hosts {
        search: "https://snapshot.search.nicovideo.jp".into(),
        www: "https://www.nicovideo.jp".into(),
        nvapi: "https://nvapi.nicovideo.jp".into(),
    }
}

const SITE: &str = "Niconico";
const WEB: &str = "https://www.nicovideo.jp";
const REFERER: &str = "https://www.nicovideo.jp/";
/// d Anime Store's Niconico branch (its channel).
const CHANNEL: u64 = 2_632_720;
/// What its search is told is asking (its rules ask a name of the app).
const CONTEXT: &str = "Ichioshi";
const NOT_HERE: &str = "Niconico only shows this in Japan";
const MEMBERS: &str =
    "Niconico only shows this to d Anime Store members, and Ichioshi doesn't sign in there";
/// How many episodes are asked about at once.
const AT_ONCE: usize = 6;

/// A request's error, without its address.
fn plain_error(e: reqwest::Error) -> anyhow::Error {
    anyhow::Error::new(e.without_url()).context(format!("couldn't reach {SITE}"))
}

/// What a request is sent with, as Niconico's own pages send it.
fn as_its_pages(req: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
    req.header(reqwest::header::USER_AGENT, AGENT)
        .header("X-Frontend-Id", "6")
        .header("X-Frontend-Version", "0")
        .header(reqwest::header::REFERER, REFERER)
        .timeout(Duration::from_secs(30))
}

/// A watch's ID, as its player makes one (ten letters or digits, then the
/// time in milliseconds).
fn track_id() -> String {
    use std::hash::{BuildHasher, Hasher};
    const CHARS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u128(now.as_nanos());
    let mut x = h.finish();
    let mut out = String::new();
    for _ in 0..10 {
        out.push(CHARS[(x % CHARS.len() as u64) as usize] as char);
        x /= CHARS.len() as u64;
    }
    format!("{out}_{}", now.as_millis())
}

/// A title split at its episode's number: its name before it (as it's
/// compared) and the number ("<name> 第3話 <title>"); none if it has none.
fn split(title: &str) -> Option<(String, u32)> {
    static MARK: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"第\s*(?:[0-9]+|[〇一二三四五六七八九十百]+)\s*[話回]|#\s*[0-9]+").unwrap()
    });
    let t = ja::narrow(title);
    let m = MARK.find(&t)?;
    let n = ja::episode_number(&t[m.start()..])?;
    Some((ja::key(&t[..m.start()]), n))
}

/// The branch's videos whose title is one of `names` and an episode's
/// number: each number's videos, the newest first.
fn episodes_in(found: &Value, names: &[String]) -> Vec<(u32, Vec<String>)> {
    let mut items: Vec<(&str, u32, &str)> = found["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|v| v["channelId"].as_u64() == Some(CHANNEL))
        .filter_map(|v| {
            let id = v["contentId"].as_str().filter(|i| plain_id(i))?;
            let (name, n) = split(v["title"].as_str()?)?;
            names
                .contains(&name)
                .then(|| (id, n, v["startTime"].as_str().unwrap_or("")))
        })
        .collect();
    // The newest first (an episode put up again).
    items.sort_by(|a, b| b.2.cmp(a.2));
    let mut out: Vec<(u32, Vec<String>)> = Vec::new();
    for (id, n, _) in items {
        match out.iter_mut().find(|(m, _)| *m == n) {
            Some((_, ids)) => ids.push(id.to_owned()),
            None => out.push((n, vec![id.to_owned()])),
        }
    }
    out.sort_by_key(|(n, _)| *n);
    out
}

/// Whether an ID is one of Niconico's videos' ("so12345", "sm12345").
fn plain_id(id: &str) -> bool {
    id.len() > 2
        && id[..2].chars().all(|c| c.is_ascii_lowercase())
        && id[2..].chars().all(|c| c.is_ascii_digit())
}

/// What Niconico's watch API says of a video for a guest: what it can
/// play (its video and audio choices, the key that asks for them).
#[derive(Clone, Debug, PartialEq)]
struct Watch {
    /// (ID, height), those it may have.
    videos: Vec<(String, u32)>,
    /// The best audio it may have.
    audio: String,
    key: String,
    track: String,
}

/// A video, as Niconico's watch API has it for a guest.
async fn watch(http: &reqwest::Client, id: &str) -> Result<Watch> {
    if !plain_id(id) {
        bail!("that isn't one of Niconico's videos");
    }
    let resp = as_its_pages(
        http.get(format!("{}/api/watch/v3_guest/{id}", hosts().www))
            .query(&[("actionTrackId", track_id())]),
    )
    .send()
    .await
    .map_err(plain_error)?;
    let status = resp.status();
    let v: Value = serde_json::from_str(&resp.text().await.map_err(plain_error)?)
        .with_context(|| format!("{SITE} returned HTTP {status}"))?;
    let reason = v["data"]["reasonCode"].as_str().unwrap_or("");
    if v["meta"]["status"].as_u64() != Some(200) || !status.is_success() {
        match reason {
            "DOMESTIC_VIDEO" | "HIGH_RISK_COUNTRY_VIDEO" => bail!(NOT_HERE),
            "CHANNEL_MEMBER_ONLY" | "PPV_VIDEO" | "PREMIUM_ONLY" | "HARMFUL_VIDEO" => {
                bail!(MEMBERS)
            }
            "HIDDEN_VIDEO" | "DELETED_VIDEO" | "DELETED_CHANNEL_VIDEO" => {
                bail!("{SITE} no longer has this")
            }
            _ if status.as_u16() == 404 => bail!("{SITE} no longer has this"),
            _ => bail!("{SITE} returned HTTP {status}"),
        }
    }
    let domand = &v["data"]["media"]["domand"];
    let available = |k: &str| -> Vec<&Value> {
        domand[k]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|x| x["isAvailable"] == true && x["id"].as_str().is_some())
            .collect()
    };
    let videos: Vec<(String, u32)> = available("videos")
        .into_iter()
        .map(|x| {
            (
                x["id"].as_str().unwrap_or("").to_owned(),
                x["height"].as_u64().unwrap_or(0) as u32,
            )
        })
        .collect();
    let audio = available("audios")
        .into_iter()
        .max_by_key(|x| (x["qualityLevel"].as_i64(), x["bitRate"].as_i64()))
        .and_then(|x| x["id"].as_str())
        .map(str::to_owned);
    let key = domand["accessRightKey"].as_str().filter(|k| !k.is_empty());
    let track = v["data"]["client"]["watchTrackId"]
        .as_str()
        .filter(|t| !t.is_empty());
    match (audio, key, track) {
        (Some(audio), Some(key), Some(track)) if !videos.is_empty() => Ok(Watch {
            videos,
            audio,
            key: key.to_owned(),
            track: track.to_owned(),
        }),
        // Nothing a guest may have: it's for members.
        _ => bail!(MEMBERS),
    }
}

/// Of each number's videos, the first a guest can play (at most
/// [`AT_ONCE`] asked at a time); and whether Niconico said it isn't shown
/// where you are.
async fn playable(
    http: &reqwest::Client,
    eps: Vec<(u32, Vec<String>)>,
) -> (Vec<(u32, String)>, bool) {
    let gate = Arc::new(tokio::sync::Semaphore::new(AT_ONCE));
    let mut set = tokio::task::JoinSet::new();
    for (n, ids) in eps {
        let (http, gate) = (http.clone(), gate.clone());
        set.spawn(async move {
            let _turn = gate.acquire_owned().await;
            let mut away = false;
            for id in ids {
                match watch(&http, &id).await {
                    Ok(_) => return (n, Some(id), false),
                    Err(e) => {
                        away |= e.to_string() == NOT_HERE;
                        tracing::debug!("{SITE}: {id}: {e:#}");
                    }
                }
            }
            (n, None, away)
        });
    }
    let mut out = Vec::new();
    let mut away = false;
    while let Some(done) = set.join_next().await {
        if let Ok((n, id, a)) = done {
            away |= a;
            if let Some(id) = id {
                out.push((n, id));
            }
        }
    }
    out.sort_by_key(|(n, _)| *n);
    (out, away)
}

/// The show on Niconico: d Anime Store's branch's episodes of one of its
/// Japanese names (however it's written), numbered by their titles; only
/// those Niconico lets a guest play (none where it says it isn't shown).
pub async fn find(http: &reqwest::Client, want: &Wanted) -> Result<Option<Found>> {
    let jp: Vec<&String> = want.names.iter().filter(|n| ja::is_japanese(n)).collect();
    let names: Vec<String> = jp
        .iter()
        .map(|n| ja::key(n))
        .filter(|k| k.chars().count() >= 2)
        .collect();
    if names.is_empty() {
        return Ok(None);
    }
    for query in jp.into_iter().take(2) {
        let resp = http
            .get(format!(
                "{}/api/v2/snapshot/video/contents/search",
                hosts().search
            ))
            .query(&[
                ("q", query.as_str()),
                ("targets", "title"),
                ("fields", "contentId,title,channelId,startTime"),
                ("filters[genre][0]", "アニメ"),
                ("_sort", "-startTime"),
                ("_limit", "100"),
                ("_context", CONTEXT),
            ])
            .header(reqwest::header::USER_AGENT, AGENT)
            .timeout(Duration::from_secs(30))
            .send()
            .await
            .map_err(plain_error)?;
        let status = resp.status();
        if !status.is_success() {
            bail!("{SITE}'s search returned HTTP {status}");
        }
        let found: Value = serde_json::from_str(&resp.text().await.map_err(plain_error)?)
            .context("Niconico's search sent an unexpected response")?;
        let mut eps = episodes_in(&found, &names);
        eps.retain(|(n, _)| want.episodes.is_none_or(|max| *n <= max));
        if eps.is_empty() {
            continue;
        }
        let (eps, away) = playable(http, eps).await;
        if away && eps.is_empty() {
            tracing::info!("{SITE}: {NOT_HERE}");
            return Ok(None);
        }
        if eps.is_empty() {
            continue;
        }
        let episodes = eps
            .into_iter()
            .map(|(n, id)| StreamEpisode {
                site: StreamSite::Niconico,
                episode: n,
                url: id,
                title: format!("{} - {n:02}", want.title),
            })
            .collect();
        return Ok(Some(Found {
            episodes,
            resolution: None,
        }));
    }
    Ok(None)
}

/// The cookies an answer sets ("a=b; c=d").
fn cookies_set(headers: &reqwest::header::HeaderMap) -> Option<String> {
    let pairs: Vec<&str> = headers
        .get_all(reqwest::header::SET_COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .filter_map(|v| v.split(';').next())
        .map(str::trim)
        .filter(|p| {
            p.split_once('=')
                .is_some_and(|(k, v)| !k.is_empty() && !v.is_empty())
        })
        .collect();
    (!pairs.is_empty()).then(|| pairs.join("; "))
}

/// The domain a stream's cookie goes to: Niconico's (its playlists, keys
/// and segments are on hosts under it).
fn cookie_domain(master: &url::Url) -> String {
    let host = master.host_str().unwrap_or("").to_ascii_lowercase();
    if host == "nicovideo.jp" || host.ends_with(".nicovideo.jp") {
        "nicovideo.jp".to_owned()
    } else {
        host
    }
}

/// An episode's stream, as Niconico's player has it for a guest: its
/// video choices with its best audio asked for with the watch's access
/// key; Niconico's playlist (read first for DRM keys), and the cookie it
/// set, which the stream server sends with what it asks of Niconico.
pub async fn stream(http: &reqwest::Client, id: &str) -> Result<Stream> {
    let w = watch(http, id).await?;
    let outputs: Vec<[&str; 2]> = (w.videos.iter())
        .map(|(v, _)| [v.as_str(), w.audio.as_str()])
        .collect();
    let resp = as_its_pages(
        http.post(format!("{}/v1/watch/{id}/access-rights/hls", hosts().nvapi))
            .query(&[("actionTrackId", w.track.as_str())]),
    )
    .header(reqwest::header::ACCEPT, "application/json;charset=utf-8")
    .header(reqwest::header::CONTENT_TYPE, "application/json")
    .header("X-Access-Right-Key", &w.key)
    .header("X-Request-With", WEB)
    .body(serde_json::json!({ "outputs": outputs }).to_string())
    .send()
    .await
    .map_err(plain_error)?;
    let status = resp.status();
    match status.as_u16() {
        200..=299 => {}
        403 | 451 => bail!(MEMBERS),
        _ => bail!("{SITE} returned HTTP {status}"),
    }
    let cookie = cookies_set(resp.headers());
    let v: Value = serde_json::from_str(&resp.text().await.map_err(plain_error)?)
        .context("Niconico sent an unexpected response")?;
    let Some(master) = v["data"]["contentUrl"]
        .as_str()
        .filter(|u| u.starts_with("https://") || cfg!(test))
    else {
        bail!("{SITE} gave no stream for this");
    };
    let master = url::Url::parse(master).context("Niconico's stream address isn't one")?;
    let mut req = http
        .get(master.clone())
        .header(reqwest::header::USER_AGENT, AGENT)
        .header(reqwest::header::REFERER, REFERER)
        .timeout(Duration::from_secs(30));
    if let Some(c) = &cookie {
        req = req.header(reqwest::header::COOKIE, c);
    }
    let resp = req.send().await.map_err(plain_error)?;
    let status = resp.status();
    match status.as_u16() {
        200..=299 => {}
        403 | 451 => bail!(MEMBERS),
        404 | 410 => bail!("{SITE} no longer has this"),
        _ => bail!("{SITE} returned HTTP {status}"),
    }
    let text = resp.text().await.map_err(plain_error)?;
    if !text.trim_start().starts_with("#EXTM3U") {
        bail!("{SITE} gave no stream for this");
    }
    if super::drm(&text) {
        bail!("{SITE} only offers this with DRM, which Ichioshi doesn't support");
    }
    if let Some(c) = cookie {
        super::proxy::send_cookie(master.as_str(), &cookie_domain(&master), c);
    }
    Ok(Stream {
        master: master.to_string(),
        referer: Some(REFERER.to_owned()),
        subtitles: Vec::new(),
        // Japanese, its own.
        language: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock_http::{Resp, mock, reply};
    use serde_json::json;

    fn want(episodes: Option<u32>) -> Wanted {
        Wanted {
            names: vec!["Lamp Street".into(), "灯のともる街".into()],
            year: Some(2031),
            format: Some("TV".into()),
            episodes,
            title: "Lamp Street".into(),
        }
    }

    #[test]
    fn reads_its_titles_and_ids() {
        assert_eq!(
            split("灯のともる街　第１２話　インクの道"),
            Some(("灯のともる街".into(), 12))
        );
        assert_eq!(
            split("灯のともる街 第2期 第三話 夜の潮"),
            Some(("灯のともる街第2期".into(), 3))
        );
        assert_eq!(split("灯のともる街 PV"), None);
        assert!(plain_id("so47093937"));
        assert!(!plain_id("so47/../x"));
        assert!(!plain_id("https://x"));
        let t = track_id();
        let (a, b) = t.split_once('_').unwrap();
        assert_eq!(a.len(), 10);
        assert!(a.chars().all(|c| c.is_ascii_alphanumeric()));
        assert!(b.parse::<u64>().is_ok());
        let mut h = reqwest::header::HeaderMap::new();
        h.append(
            reqwest::header::SET_COOKIE,
            "domand_bid=abc; Domain=.nicovideo.jp; Path=/; Secure"
                .parse()
                .unwrap(),
        );
        h.append(
            reqwest::header::SET_COOKIE,
            "empty=; Path=/".parse().unwrap(),
        );
        assert_eq!(cookies_set(&h).as_deref(), Some("domand_bid=abc"));
        let at = |u: &str| cookie_domain(&url::Url::parse(u).unwrap());
        assert_eq!(at("https://delivery.domand.nicovideo.jp/x"), "nicovideo.jp");
        assert_eq!(at("http://127.0.0.1:5/x"), "127.0.0.1");
    }

    /// The branch's videos of the show's name, by number: another name's,
    /// another channel's and a user's upload passed over, a number put up
    /// twice kept newest first.
    #[test]
    fn picks_the_branchs_episodes() {
        let found = json!({"data": [
            {"contentId": "so3", "title": "灯のともる街 第3話 夜の潮", "channelId": CHANNEL, "startTime": "2031-04-20T00:00:00+09:00"},
            {"contentId": "so1", "title": "灯のともる街　第1話　インクの道", "channelId": CHANNEL, "startTime": "2031-04-06T00:00:00+09:00"},
            {"contentId": "so11", "title": "灯のともる街 第1話 インクの道", "channelId": CHANNEL, "startTime": "2031-05-01T00:00:00+09:00"},
            {"contentId": "so9", "title": "灯のともる街の夜 第1話", "channelId": CHANNEL, "startTime": "2031-04-06T00:00:00+09:00"},
            {"contentId": "so7", "title": "灯のともる街 第2話", "channelId": 12345, "startTime": "2031-04-13T00:00:00+09:00"},
            {"contentId": "sm8", "title": "灯のともる街 第2話", "channelId": null, "startTime": "2031-04-13T00:00:00+09:00"},
        ]});
        let got = episodes_in(&found, &["灯のともる街".to_owned()]);
        assert_eq!(
            got,
            [
                (1, vec!["so11".to_owned(), "so1".to_owned()]),
                (3, vec!["so3".to_owned()])
            ]
        );
    }

    /// A stand-in for Niconico: its search, its watch API as a guest (one
    /// episode free, one for members, one put up again whose newer copy is
    /// gone), the access rights asked with the watch's key and outputs, the
    /// cookie it sets sent with the playlist and handed to the stream
    /// server; DRM said so; away from Japan, nothing offered.
    #[test]
    fn finds_free_episodes_and_streams_them() {
        let _net = crate::mock_http::mocked();
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                *BASE.lock().unwrap() = None;
            }
        }
        let _reset = Reset;
        let rt = tokio::runtime::Runtime::new().unwrap();
        let here = Arc::new(Mutex::new(String::new()));
        let at = here.clone();
        let abroad = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let away = abroad.clone();
        let server = rt.block_on(mock(move |req| {
            let me = at.lock().unwrap().clone();
            let path = req.target.split('?').next().unwrap();
            let q = req.query();
            let guest = |id: &str| {
                json!({"meta": {"status": 200}, "data": {
                    "client": {"watchTrackId": format!("track-{id}")},
                    "media": {"domand": {
                        "accessRightKey": format!("key-{id}"),
                        "videos": [
                            {"id": "video-h264-1080p", "isAvailable": false, "height": 1080},
                            {"id": "video-h264-720p", "isAvailable": true, "height": 720},
                            {"id": "video-h264-360p", "isAvailable": true, "height": 360},
                        ],
                        "audios": [
                            {"id": "audio-aac-64kbps", "isAvailable": true, "qualityLevel": 0},
                            {"id": "audio-aac-192kbps", "isAvailable": true, "qualityLevel": 1},
                        ],
                    }},
                }})
            };
            if path.starts_with("/api/watch/v3_guest/") {
                assert_eq!(req.headers.get("x-frontend-id").map(String::as_str), Some("6"));
                assert!(q["actionTrackId"].contains('_'));
                if away.load(std::sync::atomic::Ordering::SeqCst) {
                    return reply(
                        403,
                        json!({"meta": {"status": 403, "errorCode": "FORBIDDEN"}, "data": {"reasonCode": "DOMESTIC_VIDEO"}}),
                    );
                }
            }
            match path {
                "/api/v2/snapshot/video/contents/search" => {
                    assert_eq!(q["q"], "灯のともる街");
                    assert_eq!(q["_context"], CONTEXT);
                    reply(
                        200,
                        json!({"meta": {"status": 200}, "data": [
                            {"contentId": "so101", "title": "灯のともる街 第1話 インクの道", "channelId": CHANNEL, "startTime": "2031-04-06T00:00:00+09:00"},
                            {"contentId": "so102", "title": "灯のともる街 第2話 夜の潮", "channelId": CHANNEL, "startTime": "2031-04-13T00:00:00+09:00"},
                            {"contentId": "so103", "title": "灯のともる街 第3話", "channelId": CHANNEL, "startTime": "2031-04-20T00:00:00+09:00"},
                            {"contentId": "so113", "title": "灯のともる街 第3話", "channelId": CHANNEL, "startTime": "2031-06-20T00:00:00+09:00"},
                            {"contentId": "so104", "title": "灯のともる街 第4話", "channelId": CHANNEL, "startTime": "2031-04-27T00:00:00+09:00"},
                        ]}),
                    )
                }
                "/api/watch/v3_guest/so101" => reply(200, guest("so101")),
                "/api/watch/v3_guest/so103" => reply(200, guest("so103")),
                "/api/watch/v3_guest/so104" => reply(200, guest("so104")),
                "/api/watch/v3_guest/so102" => reply(
                    403,
                    json!({"meta": {"status": 403}, "data": {"reasonCode": "CHANNEL_MEMBER_ONLY"}}),
                ),
                "/api/watch/v3_guest/so113" => reply(
                    404,
                    json!({"meta": {"status": 404}, "data": {"reasonCode": "DELETED_VIDEO"}}),
                ),
                "/v1/watch/so101/access-rights/hls" | "/v1/watch/so104/access-rights/hls" => {
                    let id = &path[10..15];
                    assert_eq!(req.method, "POST");
                    assert_eq!(q["actionTrackId"], format!("track-{id}"));
                    assert_eq!(
                        req.headers.get("x-access-right-key").cloned(),
                        Some(format!("key-{id}"))
                    );
                    let b: Value = serde_json::from_slice(&req.body).unwrap();
                    assert_eq!(
                        b["outputs"],
                        json!([["video-h264-720p", "audio-aac-192kbps"], ["video-h264-360p", "audio-aac-192kbps"]])
                    );
                    Resp {
                        status: 201,
                        headers: vec![(
                            "Set-Cookie".into(),
                            "domand_bid=bid-1; Domain=.nicovideo.jp; Path=/; Secure".into(),
                        )],
                        body: json!({"data": {"contentUrl": format!("{me}/hls/{id}/master.m3u8")}})
                            .to_string()
                            .into_bytes(),
                    }
                }
                "/hls/so101/master.m3u8" => {
                    assert_eq!(req.headers.get("cookie").map(String::as_str), Some("domand_bid=bid-1"));
                    Resp::html(
                        200,
                        "#EXTM3U\n#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",NAME=\"a\",DEFAULT=YES,URI=\"a.m3u8\"\n\
                         #EXT-X-STREAM-INF:BANDWIDTH=2000000,RESOLUTION=1280x720,AUDIO=\"a\"\nv720.m3u8\n",
                    )
                }
                "/hls/so104/master.m3u8" => Resp::html(
                    200,
                    "#EXTM3U\n#EXT-X-SESSION-KEY:METHOD=SAMPLE-AES,URI=\"skd://k\",KEYFORMAT=\"com.apple.streamingkeydelivery\"\n\
                     #EXT-X-STREAM-INF:BANDWIDTH=2000000\nv.m3u8\n",
                ),
                other => Resp::html(404, &format!("no {other}")),
            }
        }));
        *here.lock().unwrap() = server.clone();
        *BASE.lock().unwrap() = Some(server.clone());
        let http = reqwest::Client::new();
        let found = rt
            .block_on(find(&http, &want(Some(12))))
            .unwrap()
            .expect("on Niconico");
        let got: Vec<(u32, &str)> = found
            .episodes
            .iter()
            .map(|e| (e.episode, e.url.as_str()))
            .collect();
        // 2 is for members; 3's newer copy is gone, its first plays.
        assert_eq!(got, [(1, "so101"), (3, "so103"), (4, "so104")]);
        assert_eq!(found.episodes[0].site, StreamSite::Niconico);
        // AniList's count: none past it.
        let three = rt.block_on(find(&http, &want(Some(3)))).unwrap().unwrap();
        assert_eq!(three.episodes.len(), 2);
        let s = rt.block_on(stream(&http, "so101")).unwrap();
        assert_eq!(s.master, format!("{server}/hls/so101/master.m3u8"));
        assert_eq!(s.referer.as_deref(), Some(REFERER));
        assert_eq!(s.language, None);
        assert_eq!(
            super::super::proxy::cookie_for(&s.master),
            Some(("127.0.0.1".to_owned(), "domand_bid=bid-1".to_owned()))
        );
        let e = rt.block_on(stream(&http, "so104")).unwrap_err();
        assert!(format!("{e:#}").contains("with DRM"), "{e:#}");
        let e = rt.block_on(stream(&http, "so102")).unwrap_err();
        assert_eq!(e.to_string(), MEMBERS);
        assert!(rt.block_on(stream(&http, "../x")).is_err());
        // Away from Japan: not offered.
        abroad.store(true, std::sync::atomic::Ordering::SeqCst);
        assert!(rt.block_on(find(&http, &want(Some(12)))).unwrap().is_none());
        let e = rt.block_on(stream(&http, "so101")).unwrap_err();
        assert_eq!(e.to_string(), NOT_HERE);
        // No Japanese name: not asked.
        let english = Wanted {
            names: vec!["Lamp Street".into()],
            ..want(Some(12))
        };
        assert!(rt.block_on(find(&http, &english)).unwrap().is_none());
    }

    /// Niconico itself (NICONICO_QUERY: a show's Japanese name): its free
    /// episodes found and the newest's stream asked for; away from Japan,
    /// none offered.
    #[test]
    #[ignore = "network"]
    fn live_niconico() {
        let _net = crate::mock_http::real();
        struct Real;
        impl Drop for Real {
            fn drop(&mut self) {
                REAL.store(false, std::sync::atomic::Ordering::SeqCst);
            }
        }
        REAL.store(true, std::sync::atomic::Ordering::SeqCst);
        let _real = Real;
        let Ok(query) = std::env::var("NICONICO_QUERY") else {
            println!("NICONICO_QUERY not set");
            return;
        };
        let rt = tokio::runtime::Runtime::new().unwrap();
        let http = reqwest::Client::new();
        let want = Wanted {
            names: vec![query],
            year: None,
            format: Some("TV".into()),
            episodes: None,
            title: "Test".into(),
        };
        match rt.block_on(find(&http, &want)) {
            Ok(Some(f)) => {
                println!("Niconico: {} free episodes", f.episodes.len());
                let newest = f.episodes.last().unwrap();
                match rt.block_on(stream(&http, &newest.url)) {
                    Ok(s) => println!("its stream: {}", s.master.split('?').next().unwrap_or("")),
                    Err(e) => println!("its stream: {e:#}"),
                }
            }
            Ok(None) => println!("Niconico: none free here"),
            Err(e) => println!("Niconico: {e:#}"),
        }
    }
}
