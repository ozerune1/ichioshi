//! Tubi: free, no account. Its web player signs in as a device, with no
//! account (a signing key asked for, then a token for a request signed
//! with it); that token opens its search, its catalogue and its streams. A
//! show is found among its series and films by its names, its episodes
//! matched to AniList's numbering as Pluto TV's are; an episode plays as
//! Tubi's web player has it when it can play it without DRM: clear HLS
//! (often only up to 480p).
//!
//! Tubi is asked only for its clear streams, never its Widevine,
//! PlayReady or FairPlay ones: a title it has only with DRM is said so and
//! not played. Its catalogue is the one for where you are (nothing is sent
//! to say otherwise). Streamed only, never downloaded
//! (`StreamSite::stream_only`). Its ads are its web player's own, not in
//! the stream.

use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use base64::Engine as _;
use ring::rand::SecureRandom as _;
use serde_json::Value;

use super::anizone::{Wanted, plain};
use super::pluto::{Episode, audio_language, bare_name, numbered};
use super::{AGENT, Found, Stream, Sub};
use crate::streams::{StreamEpisode, StreamSite};

/// A stand-in for all of Tubi's APIs, for tests (none: nothing there,
/// unless `REAL`).
#[cfg_attr(not(test), allow(dead_code))]
pub static BASE: Mutex<Option<String>> = Mutex::new(None);

/// The real Tubi, for the tests that go to it.
#[cfg(test)]
static REAL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Where its device sign-in, its search and its catalogue are.
struct Hosts {
    account: String,
    search: String,
    content: String,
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
            account: b.clone(),
            search: b.clone(),
            content: b,
        };
    }
    Hosts {
        account: "https://account.production-public.tubi.io".into(),
        search: "https://search.production-public.tubi.io".into(),
        content: "https://content-cdn.production-public.tubi.io".into(),
    }
}

const SITE: &str = "Tubi";
const WEB: &str = "https://tubitv.com";
const REFERER: &str = "https://tubitv.com/";
/// How its web player signs a request (its own name for it).
const ALGORITHM: &str = "TUBI-HMAC-SHA256";
/// Episodes asked for at a time, as its web player asks.
const PAGE: usize = 20;

/// The device's token (sent as Tubi's web player sends it, never shown or
/// logged), and for which sign-in it is.
#[derive(Clone)]
struct Token {
    account: String,
    token: String,
    started: Instant,
    life: Duration,
}

static TOKEN: Mutex<Option<Token>> = Mutex::new(None);

/// Random bytes as lowercase hex.
fn random_hex(bytes: usize) -> Result<String> {
    let mut b = vec![0u8; bytes];
    ring::rand::SystemRandom::new()
        .fill(&mut b)
        .map_err(|_| anyhow::anyhow!("no secure randomness available"))?;
    Ok(hex(&b))
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn sha256_hex(b: &[u8]) -> String {
    hex(ring::digest::digest(&ring::digest::SHA256, b).as_ref())
}

/// This app's device ID for Tubi (as its web player makes one: a random
/// UUID), for as long as the app runs.
fn device_id() -> &'static str {
    static ID: OnceLock<String> = OnceLock::new();
    ID.get_or_init(|| {
        let hex = random_hex(16).unwrap_or_else(|_| "0".repeat(32));
        format!(
            "{}-{}-4{}-a{}-{}",
            &hex[0..8],
            &hex[8..12],
            &hex[13..16],
            &hex[17..20],
            &hex[20..32]
        )
    })
}

/// What its signing key is asked for with: its proof's hash, as its web
/// player sends it (URL-safe base64, padded).
fn challenge(verifier: &str) -> String {
    base64::engine::general_purpose::URL_SAFE
        .encode(ring::digest::digest(&ring::digest::SHA256, verifier.as_bytes()).as_ref())
}

/// A request's signature, as Tubi's web player makes it: its body's hash,
/// signed with a key made from the signing key Tubi gave, the day and
/// "tubi_request" (`stamp` is "20261211T153000Z", UTC).
fn signature(body: &str, path: &str, key: &str, stamp: &str) -> Result<String> {
    use ring::hmac;
    let canonical = format!(
        "POST\n{path}\n\ncontent-type:application/json\n\ncontent-type\n{}",
        sha256_hex(body.as_bytes())
    );
    let to_sign = format!("{ALGORITHM}\n{stamp}\n{}", sha256_hex(canonical.as_bytes()));
    let mut k = b"TUBI".to_vec();
    k.extend(
        base64::engine::general_purpose::STANDARD
            .decode(key.trim())
            .context("Tubi sent an invalid signing key")?,
    );
    let day = stamp.split('T').next().unwrap_or(stamp);
    let k = hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, &k), day.as_bytes());
    let k = hmac::sign(
        &hmac::Key::new(hmac::HMAC_SHA256, k.as_ref()),
        b"tubi_request",
    );
    let s = hmac::sign(
        &hmac::Key::new(hmac::HMAC_SHA256, k.as_ref()),
        to_sign.as_bytes(),
    );
    Ok(hex(s.as_ref()))
}

/// A request's error, without its address (a stream's has its token).
fn plain_error(e: reqwest::Error) -> anyhow::Error {
    anyhow::Error::new(e.without_url()).context(format!("couldn't reach {SITE}"))
}

/// A JSON string, as JSON writes it.
fn quoted(s: &str) -> String {
    Value::String(s.to_owned()).to_string()
}

/// A POST to its device sign-in, as its web player makes it.
async fn post(
    http: &reqwest::Client,
    url: &str,
    body: String,
    query: &[(&str, String)],
) -> Result<Value> {
    let resp = http
        .post(url)
        .query(query)
        .header(reqwest::header::USER_AGENT, AGENT)
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        .header(reqwest::header::ACCEPT, "application/json")
        .header(reqwest::header::ORIGIN, WEB)
        .header(reqwest::header::REFERER, REFERER)
        .body(body)
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .map_err(plain_error)?;
    let status = resp.status();
    match status.as_u16() {
        200..=299 => {}
        403 | 451 => bail!("{SITE} isn't available in your region"),
        _ => bail!("{SITE} returned HTTP {status}"),
    }
    let text = resp.text().await.map_err(plain_error)?;
    serde_json::from_str(&text).context("Tubi sent an unexpected response")
}

/// The device's token, kept while it's good (Tubi says how long).
async fn token(http: &reqwest::Client) -> Result<String> {
    let account = hosts().account;
    if let Some(t) = TOKEN.lock().unwrap().clone()
        && t.started.elapsed() < t.life
        && t.account == account
    {
        return Ok(t.token);
    }
    let device = device_id();
    let verifier = random_hex(16)?;
    let body = format!(
        r#"{{"challenge":{},"version":"1.0.0","platform":"web","device_id":{}}}"#,
        quoted(&challenge(&verifier)),
        quoted(device)
    );
    let key = post(
        http,
        &format!("{account}/device/anonymous/signing_key"),
        body,
        &[],
    )
    .await?;
    let (Some(id), Some(secret)) = (key["id"].as_str(), key["key"].as_str()) else {
        bail!("{SITE} gave no signing key");
    };
    // In this order: the signature is of exactly this text.
    let body = format!(
        r#"{{"verifier":{},"id":{},"platform":"web","device_id":{}}}"#,
        quoted(&verifier),
        quoted(id),
        quoted(device)
    );
    let path = "/device/anonymous/token";
    let stamp = chrono::Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
    let sig = signature(&body, path, secret, &stamp)?;
    let got = post(
        http,
        &format!("{account}{path}"),
        body,
        &[
            ("X-Tubi-Algorithm", ALGORITHM.to_owned()),
            ("X-Tubi-Date", stamp),
            ("X-Tubi-Expires", "30".to_owned()),
            ("X-Tubi-SignedHeaders", "content-type".to_owned()),
            ("X-Tubi-Signature", sig),
        ],
    )
    .await?;
    let Some(token) = got["access_token"].as_str().filter(|t| !t.is_empty()) else {
        bail!("{SITE} gave no token");
    };
    let expires = got["expires_in"].as_u64().unwrap_or(3600);
    // Renewed five minutes before it runs out.
    let life = Duration::from_secs(expires.clamp(600, 24 * 3600) - 300);
    *TOKEN.lock().unwrap() = Some(Token {
        account,
        token: token.to_owned(),
        started: Instant::now(),
        life,
    });
    Ok(token.to_owned())
}

/// Its API's JSON (none: it hasn't that).
async fn api(http: &reqwest::Client, url: &str, query: &[(&str, String)]) -> Result<Option<Value>> {
    let token = token(http).await?;
    let resp = http
        .get(url)
        .query(query)
        .header(reqwest::header::USER_AGENT, AGENT)
        .header(reqwest::header::ORIGIN, WEB)
        .header(reqwest::header::REFERER, REFERER)
        .header(
            reqwest::header::COOKIE,
            format!("deviceId={};", device_id()),
        )
        .bearer_auth(&token)
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .map_err(plain_error)?;
    let status = resp.status();
    match status.as_u16() {
        200..=299 => {}
        404 => return Ok(None),
        401 => {
            // A token that's gone: a new one next time.
            *TOKEN.lock().unwrap() = None;
            bail!("{SITE}'s session ended; try again");
        }
        403 | 451 => bail!("{SITE} isn't available in your region"),
        _ => bail!("{SITE} returned HTTP {status}"),
    }
    let body = resp.text().await.map_err(plain_error)?;
    Ok(Some(
        serde_json::from_str(&body).context("Tubi sent an unexpected response")?,
    ))
}

/// A number, as Tubi writes it (a number or a string of one).
fn number(v: &Value) -> Option<u64> {
    v.as_u64()
        .or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
}

/// What a title's details are asked with: only its clear streams.
fn content_query(id: &str) -> Vec<(&'static str, String)> {
    vec![
        ("app_id", "tubitv".into()),
        ("platform", "web".into()),
        ("content_id", id.into()),
        ("device_id", device_id().into()),
        ("video_resources[]", "hlsv6".into()),
        ("video_resources[]", "hlsv3".into()),
        ("limit_resolutions[]", "h264_1080p".into()),
        ("limit_resolutions[]", "h265_1080p".into()),
    ]
}

/// Whether Tubi files a title under anime.
fn anime(v: &Value) -> bool {
    v["tags"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .any(|t| t.to_ascii_lowercase().contains("anime"))
}

/// A search's titles in the order Tubi ranks them.
fn in_order(v: &Value) -> Vec<&Value> {
    let contents = &v["contents"];
    let mut out: Vec<&Value> = Vec::new();
    for c in v["containers"].as_array().into_iter().flatten() {
        let keys = c["items"]
            .as_array()
            .filter(|a| !a.is_empty())
            .or(c["children"].as_array());
        for k in keys.into_iter().flatten() {
            let key = k.as_str().or(k["id"].as_str()).unwrap_or("");
            if let Some(item) = contents.get(key)
                && !out.iter().any(|o| std::ptr::eq(*o, item))
            {
                out.push(item);
            }
        }
    }
    if out.is_empty()
        && let Some(map) = contents.as_object()
    {
        out.extend(map.values());
    }
    out
}

/// A series' episodes, season by season (and the year its first season
/// aired, for that season's episodes that don't say).
async fn series(http: &reqwest::Client, id: &str, year: Option<i32>) -> Result<Vec<Episode>> {
    let h = hosts();
    let Some(index) = api(
        http,
        &format!("{}/api/v3/series/{id}/episodes", h.content),
        &[("platform", "web".into())],
    )
    .await?
    else {
        return Ok(Vec::new());
    };
    let mut seasons: Vec<u32> = index["episodes_by_season"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|s| number(&s["season"]))
        .map(|s| s as u32)
        .collect();
    seasons.sort_unstable();
    seasons.dedup();
    let first = seasons.first().copied();
    let mut eps = Vec::new();
    for season in seasons {
        for page in 1..=50 {
            let mut q = content_query(id);
            q.push(("pagination[season]", season.to_string()));
            q.push(("pagination[page_in_season]", page.to_string()));
            q.push(("pagination[page_size_in_season]", PAGE.to_string()));
            let Some(v) = api(http, &format!("{}/api/v3/content", h.content), &q).await? else {
                break;
            };
            let found: Vec<&Value> = v["children"]
                .as_array()
                .into_iter()
                .flatten()
                .flat_map(|c| c["children"].as_array().into_iter().flatten())
                .collect();
            for e in &found {
                let Some(eid) = e["id"]
                    .as_str()
                    .map(str::to_owned)
                    .or_else(|| number(&e["id"]).map(|n| n.to_string()))
                else {
                    continue;
                };
                eps.push(Episode {
                    season,
                    number: number(&e["episode_number"]).unwrap_or(0) as u32,
                    year: number(&e["year"])
                        .map(|y| y as i32)
                        .or(year.filter(|_| Some(season) == first)),
                    path: eid,
                });
            }
            if found.len() < PAGE {
                break;
            }
        }
    }
    Ok(eps)
}

/// The show on Tubi: a series (or, for a film, a film) of one of its names
/// (what Tubi adds to say a title's language aside; the original
/// language's before a dub), its year not after the show's; then its
/// episodes, matched.
pub async fn find(http: &reqwest::Client, want: &Wanted) -> Result<Option<Found>> {
    let names: Vec<String> = (want.names.iter())
        .map(|n| plain(n))
        .filter(|n| n.len() >= 3)
        .collect();
    let film_wanted = want.format.as_deref() == Some("MOVIE");
    let search = hosts().search;
    let mut tried: Vec<String> = Vec::new();
    for query in want.names.iter().filter(|n| plain(n).len() >= 3).take(3) {
        let Some(found) = api(
            http,
            &format!("{search}/api/v3/search"),
            &[
                ("search", query.clone()),
                ("include_channels", "false".into()),
                ("include_linear", "false".into()),
                ("is_kids_mode", "false".into()),
            ],
        )
        .await?
        else {
            continue;
        };
        // (dub, ID, film, year, anime)
        let mut matches: Vec<(bool, String, bool, Option<i32>, bool)> = in_order(&found)
            .into_iter()
            .filter_map(|i| {
                let film = match i["type"].as_str()? {
                    "v" => true,
                    "s" => false,
                    _ => return None,
                };
                if want.format.is_some() && film != film_wanted {
                    return None;
                }
                let (name, dub) = bare_name(i["title"].as_str()?);
                if !names.contains(&plain(&name)) {
                    return None;
                }
                let id = i["id"]
                    .as_str()
                    .map(str::to_owned)
                    .or_else(|| number(&i["id"]).map(|n| n.to_string()))?;
                // (A series' ID is written with a 0 in front in a search.)
                let id = id.trim_start_matches('0').to_owned();
                let year = number(&i["year"]).map(|y| y as i32).filter(|y| *y > 1900);
                Some((dub, id, film, year, anime(i)))
            })
            .filter(|(_, id, ..)| !id.is_empty() && !tried.contains(id))
            // One that started after the show isn't it.
            .filter(|(.., year, _)| !matches!((want.year, *year), (Some(w), Some(y)) if y > w + 1))
            .collect();
        // The original's first, a dub after.
        matches.sort_by_key(|(dub, ..)| *dub);
        for (_, id, film, year, is_anime) in matches.into_iter().take(3) {
            tried.push(id.clone());
            let eps = if film {
                vec![Episode {
                    season: 1,
                    number: 1,
                    year,
                    path: id,
                }]
            } else {
                series(http, &id, year).await?
            };
            let episodes: Vec<StreamEpisode> = numbered(&eps, want, is_anime)
                .into_iter()
                .map(|(n, id)| StreamEpisode {
                    site: StreamSite::Tubi,
                    episode: n,
                    url: id,
                    title: format!("{} - {n:02}", want.title),
                })
                .collect();
            if !episodes.is_empty() {
                return Ok(Some(Found {
                    episodes,
                    resolution: None,
                }));
            }
        }
    }
    Ok(None)
}

/// A language as Tubi names it ("English") as its code ("eng").
fn language_code(lang: &str) -> String {
    const CODES: [&str; 20] = [
        "eng", "jpn", "spa", "por", "fre", "ger", "ita", "rus", "ara", "chi", "kor", "tha", "vie",
        "ind", "may", "hin", "pol", "tur", "dut", "swe",
    ];
    let l = lang.trim();
    CODES
        .iter()
        .find(|c| crate::remux::language_name(c).eq_ignore_ascii_case(l))
        .map(|c| (*c).to_owned())
        .unwrap_or_else(|| l.to_owned())
}

/// Its clear stream's playlist: the best of its clear HLS (no licence
/// server), the highest resolution first, H.264 before H.265.
fn clear_stream(v: &Value) -> Option<String> {
    let mut clear: Vec<&Value> = v["video_resources"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|r| matches!(r["type"].as_str(), Some("hlsv6" | "hlsv3")))
        .filter(|r| {
            r["license_server"]["url"]
                .as_str()
                .is_none_or(str::is_empty)
        })
        .filter(|r| {
            r["manifest"]["url"]
                .as_str()
                .is_some_and(|u| u.starts_with("https://") || cfg!(test))
        })
        .collect();
    let height = |r: &Value| -> u32 {
        (r["resolution"].as_str().unwrap_or(""))
            .chars()
            .filter(char::is_ascii_digit)
            .collect::<String>()
            .parse()
            .unwrap_or(0)
    };
    clear.sort_by_key(|r| {
        (
            std::cmp::Reverse(height(r)),
            r["codec"].as_str() != Some("VIDEO_CODEC_H264"),
        )
    });
    clear
        .first()
        .and_then(|r| r["manifest"]["url"].as_str())
        .map(str::to_owned)
}

/// An episode's (or film's) stream: its clear playlist, read first to see
/// it's one that can be played here (no DRM), what its audio's language
/// is, and its subtitles.
pub async fn stream(http: &reqwest::Client, id: &str) -> Result<Stream> {
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_digit()) {
        bail!("that isn't a Tubi title");
    }
    let content = hosts().content;
    let Some(v) = api(
        http,
        &format!("{content}/api/v3/content"),
        &content_query(id),
    )
    .await?
    else {
        bail!("{SITE} no longer has this");
    };
    let Some(master) = clear_stream(&v) else {
        if v["needs_login"] == true {
            bail!("{SITE} only shows this to members, and Ichioshi doesn't sign in there");
        }
        bail!("{SITE} only offers this with DRM, which Ichioshi doesn't support");
    };
    let master = url::Url::parse(&master).context("Tubi sent an invalid stream address")?;
    let resp = http
        .get(master.clone())
        .header(reqwest::header::USER_AGENT, AGENT)
        .header(reqwest::header::REFERER, REFERER)
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .map_err(plain_error)?;
    let status = resp.status();
    match status.as_u16() {
        200..=299 => {}
        403 | 451 => bail!("{SITE} doesn't offer this in your region"),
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
    let subtitles = v["subtitles"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|s| {
            let url = s["url"].as_str().filter(|u| u.starts_with("http"))?;
            let lang = s["lang"].as_str().or(s["language"].as_str()).unwrap_or("");
            Some(Sub {
                language: language_code(lang),
                label: lang.to_owned(),
                url: url.to_owned(),
                ass: false,
            })
        })
        .collect();
    Ok(Stream {
        language: audio_language(&text, &master),
        master: master.to_string(),
        referer: Some(REFERER.to_owned()),
        subtitles,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock_http::{Resp, mock, reply};
    use serde_json::json;

    fn want(year: Option<i32>, episodes: Option<u32>) -> Wanted {
        Wanted {
            names: vec!["Lamp Street".into()],
            year,
            format: Some("TV".into()),
            episodes,
            title: "Lamp Street".into(),
        }
    }

    /// Signed as its web player signs (checked against its own way of
    /// doing it, worked through apart); its proof's hash as it sends it; a
    /// device ID that stays.
    #[test]
    fn signs_as_its_web_player_does() {
        let body = r#"{"verifier":"00112233445566778899aabbccddeeff","id":"key-1","platform":"web","device_id":"dev-1"}"#;
        assert_eq!(
            signature(
                body,
                "/device/anonymous/token",
                "c2VjcmV0LWtleS1ieXRlcw==",
                "20261211T153000Z"
            )
            .unwrap(),
            "f94401d06a9859d4740a8632eb9d11d328f32a195e99efaaf04e088ef54c4d71"
        );
        assert_eq!(
            challenge("00112233445566778899aabbccddeeff"),
            "WUfXwz14P5SztMGpbryJke0o8bBptx4DN2y6jKqYpyA="
        );
        assert!(signature(body, "/x", "not base64!", "20261211T153000Z").is_err());
        let id = device_id();
        assert_eq!(id.len(), 36);
        assert_eq!(id.as_bytes()[14], b'4');
        assert_eq!(id, device_id(), "one for as long as the app runs");
        assert_eq!(language_code("English"), "eng");
        assert_eq!(language_code("Spanish"), "spa");
        assert_eq!(language_code("en"), "en");
    }

    /// Its clear streams only: the best of them; none, said so.
    #[test]
    fn takes_only_a_clear_stream() {
        let v = json!({"video_resources": [
            {"type": "hlsv3", "resolution": "VIDEO_RESOLUTION_480P", "codec": "VIDEO_CODEC_H264", "manifest": {"url": "https://x/480.m3u8"}},
            {"type": "hlsv6", "resolution": "VIDEO_RESOLUTION_720P", "codec": "VIDEO_CODEC_H264", "manifest": {"url": "https://x/720-drm.m3u8"}, "license_server": {"url": "https://x/licence"}},
            {"type": "hlsv6_widevine_nonclearlead", "resolution": "VIDEO_RESOLUTION_1080P", "manifest": {"url": "https://x/1080.m3u8"}},
            {"type": "hlsv6", "resolution": "VIDEO_RESOLUTION_480P", "codec": "VIDEO_CODEC_H265", "manifest": {"url": "https://x/480-h265.m3u8"}},
        ]});
        assert_eq!(clear_stream(&v).as_deref(), Some("https://x/480.m3u8"));
        let drm_only = json!({"video_resources": [
            {"type": "hlsv6", "resolution": "VIDEO_RESOLUTION_720P", "manifest": {"url": "https://x/a.m3u8"}, "license_server": {"url": "https://x/l"}},
        ]});
        assert_eq!(clear_stream(&drm_only), None);
        assert_eq!(clear_stream(&json!({})), None);
    }

    /// The real API's shapes, from a stand-in: a device's token (signed),
    /// the search (its dub passed over for the original, a later show of
    /// the name left out), a series' seasons, paged; its stream, read for
    /// DRM, its audio's language and its subtitles.
    #[test]
    fn finds_a_show_and_streams_it() {
        let _net = crate::mock_http::mocked();
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                *BASE.lock().unwrap() = None;
                *TOKEN.lock().unwrap() = None;
            }
        }
        let _reset = Reset;
        let rt = tokio::runtime::Runtime::new().unwrap();
        let here = std::sync::Arc::new(Mutex::new(String::new()));
        let at = here.clone();
        let tokens = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let signed = tokens.clone();
        let server = rt.block_on(mock(move |req| {
            let me = at.lock().unwrap().clone();
            let path = req.target.split('?').next().unwrap();
            let q = req.query();
            let authed = req.headers.get("authorization").map(String::as_str)
                == Some("Bearer tok-123");
            match path {
                "/device/anonymous/signing_key" => {
                    assert_eq!(req.method, "POST");
                    let b: Value = serde_json::from_slice(&req.body).unwrap();
                    assert_eq!(b["platform"], "web");
                    assert_eq!(b["device_id"], device_id());
                    reply(200, json!({"id": "key-1", "key": "c2VjcmV0LWtleS1ieXRlcw=="}))
                }
                "/device/anonymous/token" => {
                    signed.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    let body = String::from_utf8(req.body.clone()).unwrap();
                    let b: Value = serde_json::from_str(&body).unwrap();
                    assert_eq!(b["id"], "key-1");
                    assert!(body.starts_with(r#"{"verifier":"#), "{body}");
                    assert_eq!(q["X-Tubi-Algorithm"], "TUBI-HMAC-SHA256");
                    assert_eq!(
                        q["X-Tubi-Signature"],
                        signature(
                            &body,
                            "/device/anonymous/token",
                            "c2VjcmV0LWtleS1ieXRlcw==",
                            &q["X-Tubi-Date"]
                        )
                        .unwrap()
                    );
                    reply(200, json!({"access_token": "tok-123", "expires_in": 3600}))
                }
                "/api/v3/search" => {
                    assert!(authed);
                    assert_eq!(q["search"], "Lamp Street");
                    reply(
                        200,
                        json!({
                            "containers": [{"items": ["0200", "0100", "0300", "0400", "500"]}],
                            "contents": {
                                "0100": {"id": "0100", "type": "s", "title": "Lamp Street", "year": 2031, "tags": ["Anime", "Action"]},
                                "0200": {"id": "0200", "type": "s", "title": "Lamp Street (Dubbed)", "year": 2031, "tags": ["Anime"]},
                                "0300": {"id": "0300", "type": "s", "title": "Lamp Street", "year": 2045, "tags": ["Drama"]},
                                "0400": {"id": "0400", "type": "s", "title": "Night Tide", "year": 2031},
                                "500": {"id": "500", "type": "v", "title": "Lamp Street", "year": 2033},
                            }
                        }),
                    )
                }
                "/api/v3/series/100/episodes" => {
                    assert!(authed);
                    reply(
                        200,
                        json!({"episodes_by_season": [{"season": "1", "episodes": []}, {"season": "2", "episodes": []}]}),
                    )
                }
                "/api/v3/content" => {
                    assert!(authed);
                    assert_eq!(q["app_id"], "tubitv");
                    let id = q["content_id"].clone();
                    if id == "100" {
                        let season: u32 = q["pagination[season]"].parse().unwrap();
                        let page: u32 = q["pagination[page_in_season]"].parse().unwrap();
                        // Season 1: 25 episodes over two pages; season 2: 3.
                        let numbers: Vec<u32> = match (season, page) {
                            (1, 1) => (1..=20).collect(),
                            (1, 2) => (21..=25).collect(),
                            (2, 1) => (1..=3).collect(),
                            _ => vec![],
                        };
                        let eps: Vec<Value> = numbers
                            .iter()
                            .map(|n| json!({"id": format!("{season}{n:03}"), "episode_number": n.to_string(), "title": format!("S0{season}:E{n:02} - Ink Road")}))
                            .collect();
                        return reply(200, json!({"id": "100", "children": [{"children": eps}]}));
                    }
                    let mut resources = vec![json!({"type": "hlsv6", "resolution": "VIDEO_RESOLUTION_720P", "manifest": {"url": format!("{me}/drm/{id}.m3u8")}, "license_server": {"url": "https://x/licence"}})];
                    match id.as_str() {
                        "1002" => resources.push(json!({"type": "hlsv3", "resolution": "VIDEO_RESOLUTION_480P", "codec": "VIDEO_CODEC_H264", "manifest": {"url": format!("{me}/hls/{id}.m3u8")}})),
                        "1003" => resources.push(json!({"type": "hlsv3", "resolution": "VIDEO_RESOLUTION_480P", "manifest": {"url": format!("{me}/hls/{id}.m3u8")}})),
                        _ => {}
                    }
                    reply(
                        200,
                        json!({"id": id, "video_resources": resources, "subtitles": [{"lang": "English", "url": format!("{me}/subs/{id}.srt")}]}),
                    )
                }
                "/hls/1002.m3u8" => Resp::html(
                    200,
                    "#EXTM3U\n#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"audio\",LANGUAGE=\"ja\",NAME=\"Japanese\",DEFAULT=YES,URI=\"a.m3u8\"\n\
                     #EXT-X-STREAM-INF:BANDWIDTH=1200000,AUDIO=\"audio\"\nv.m3u8\n",
                ),
                "/hls/1003.m3u8" => Resp::html(
                    200,
                    "#EXTM3U\n#EXT-X-SESSION-KEY:METHOD=SAMPLE-AES,URI=\"skd://k\",KEYFORMAT=\"com.apple.streamingkeydelivery\"\n\
                     #EXT-X-STREAM-INF:BANDWIDTH=1200000\nv.m3u8\n",
                ),
                other => panic!("unexpected {other}"),
            }
        }));
        *here.lock().unwrap() = server.clone();
        *BASE.lock().unwrap() = Some(server.clone());
        *TOKEN.lock().unwrap() = None;
        let http = reqwest::Client::new();
        let found = rt
            .block_on(find(&http, &want(Some(2031), Some(25))))
            .unwrap()
            .expect("on Tubi");
        // Its first season, both pages of it (AniList's entry has 25).
        assert_eq!(found.episodes.len(), 25);
        assert_eq!(found.episodes[0].site, StreamSite::Tubi);
        assert_eq!(found.episodes[1].episode, 2);
        assert_eq!(found.episodes[1].url, "1002");
        assert_eq!(found.episodes[24].url, "1025");
        let s = rt.block_on(stream(&http, "1002")).unwrap();
        assert_eq!(s.master, format!("{server}/hls/1002.m3u8"));
        assert_eq!(s.referer.as_deref(), Some("https://tubitv.com/"));
        assert_eq!(s.language.as_deref(), Some("jpn"));
        assert_eq!(s.subtitles.len(), 1);
        assert_eq!(s.subtitles[0].language, "eng");
        assert!(!s.subtitles[0].ass);
        // A clear stream that turns out to be DRM's, and none clear at
        // all: said so.
        for id in ["1003", "1001"] {
            let e = rt.block_on(stream(&http, id)).unwrap_err();
            assert!(format!("{e:#}").contains("with DRM"), "{e:#}");
            assert!(!format!("{e:#}").contains("tok-123"));
        }
        // One sign-in for all of it.
        assert_eq!(tokens.load(std::sync::atomic::Ordering::SeqCst), 1);
        // A film of the name.
        let film = Wanted {
            format: Some("MOVIE".into()),
            ..want(Some(2033), Some(1))
        };
        let f = rt.block_on(find(&http, &film)).unwrap().expect("the movie");
        assert_eq!(f.episodes.len(), 1);
        assert_eq!(f.episodes[0].url, "500");
        // Not a title of Tubi's.
        assert!(
            rt.block_on(stream(&http, "https://elsewhere/x.m3u8"))
                .is_err()
        );
        // An older show of the name: none of these.
        assert!(
            rt.block_on(find(&http, &want(Some(1990), Some(25))))
                .unwrap()
                .is_none()
        );
    }

    /// The real Tubi, from where this runs (TUBI_QUERY: what to search
    /// for, "anime" if not set): the first anime series it finds, found
    /// again by its own name, its first episode's stream (or, if Tubi has
    /// it only with DRM, said so). Tubi isn't offered here: said so.
    #[test]
    #[ignore = "network"]
    fn live_tubi() {
        let _net = crate::mock_http::real();
        struct Real;
        impl Drop for Real {
            fn drop(&mut self) {
                REAL.store(false, std::sync::atomic::Ordering::SeqCst);
                *TOKEN.lock().unwrap() = None;
            }
        }
        REAL.store(true, std::sync::atomic::Ordering::SeqCst);
        *TOKEN.lock().unwrap() = None;
        let _real = Real;
        let rt = tokio::runtime::Runtime::new().unwrap();
        let http = reqwest::Client::new();
        let query = std::env::var("TUBI_QUERY").unwrap_or_else(|_| "anime".into());
        let got = match rt.block_on(api(
            &http,
            &format!("{}/api/v3/search", hosts().search),
            &[
                ("search", query.clone()),
                ("include_channels", "false".into()),
                ("include_linear", "false".into()),
                ("is_kids_mode", "false".into()),
            ],
        )) {
            Ok(v) => v.expect("a search"),
            Err(e) if format!("{e:#}").contains("in your region") => {
                println!("Tubi here: {e:#}");
                return;
            }
            Err(e) => panic!("{e:#}"),
        };
        let Some(show) = in_order(&got)
            .into_iter()
            .find(|i| i["type"] == "s" && anime(i))
        else {
            println!("Tubi here has no anime series for {query:?}");
            return;
        };
        let want = Wanted {
            names: vec![bare_name(show["title"].as_str().unwrap()).0],
            year: None,
            format: Some("TV".into()),
            episodes: None,
            title: "Test".into(),
        };
        let found = rt
            .block_on(find(&http, &want))
            .unwrap()
            .expect("found by its own name");
        println!("Tubi: an anime series, {} episodes", found.episodes.len());
        let first = found
            .episodes
            .iter()
            .find(|e| e.episode == 1)
            .expect("its first");
        match rt.block_on(stream(&http, &first.url)) {
            Ok(s) => {
                println!(
                    "its audio: {:?}; {} subtitles",
                    s.language,
                    s.subtitles.len()
                );
                let local = rt
                    .block_on(super::super::proxy::serve(
                        &http,
                        &s.master,
                        s.referer.as_deref(),
                    ))
                    .unwrap();
                let master = rt
                    .block_on(async { reqwest::get(&local).await.unwrap().text().await.unwrap() });
                assert!(master.starts_with("#EXTM3U"), "{master}");
                assert!(!super::super::drm(&master));
            }
            Err(e) if format!("{e:#}").contains("with DRM") => println!("{e:#}"),
            Err(e) => panic!("{e:#}"),
        }
    }
}
