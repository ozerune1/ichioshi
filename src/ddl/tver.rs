//! TVer: Japanese broadcast TV's own catch-up service, free, no account,
//! Japan only. An anime that airs on TV is there for about a week after
//! each episode. Its web player opens an anonymous session (no account),
//! finds a show by keyword and lists its series' episodes; an episode
//! plays from STREAKS, the video platform the broadcasters use: clear HLS.
//!
//! Only what TVer's own web player is given is used: the session its API
//! hands out, and the STREAKS playback key, which TVer serves to every
//! player in a public file (`streaks_info_v2.json`, one key a month per
//! broadcaster, picked by the month in Japan as its player picks it).
//! Nothing is taken from inside its player's code, and its old Brightcove
//! streams (whose key would have to be) are left out. A stream that lists
//! DRM key systems (Widevine, PlayReady, FairPlay) isn't played. STREAKS
//! is asked with TVer's ad template, as its player asks, so ads it splices
//! into the stream stay in. TVer is for Japan only: elsewhere STREAKS says
//! so, and a show isn't offered there. Streamed only, never downloaded
//! (`StreamSite::stream_only`).

use std::sync::Mutex;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use serde_json::Value;

use super::anizone::Wanted;
use super::ja;
use super::pluto::audio_language;
use super::{AGENT, Found, Stream, Sub};
use crate::streams::{StreamEpisode, StreamSite};

/// A stand-in for all of TVer's hosts and STREAKS', for tests (none:
/// nothing there, unless `REAL`).
#[cfg_attr(not(test), allow(dead_code))]
pub static BASE: Mutex<Option<String>> = Mutex::new(None);

/// The real TVer, for the tests that go to it.
#[cfg(test)]
static REAL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Where its API, its episodes' files, its player's files and STREAKS'
/// playback and ad APIs are.
struct Hosts {
    platform: String,
    statics: String,
    player: String,
    playback: String,
    ssai: String,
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
            platform: b.clone(),
            statics: b.clone(),
            player: b.clone(),
            playback: b.clone(),
            ssai: b,
        };
    }
    Hosts {
        platform: "https://platform-api.tver.jp".into(),
        statics: "https://statics.tver.jp".into(),
        player: "https://player.tver.jp".into(),
        playback: "https://playback.api.streaks.jp".into(),
        ssai: "https://ssai.api.streaks.jp".into(),
    }
}

const SITE: &str = "TVer";
const WEB: &str = "https://tver.jp";
const REFERER: &str = "https://tver.jp/";
const NOT_HERE: &str = "TVer is only available in Japan";

/// An anonymous session (as its web player opens one; never shown or
/// logged), and where it's from.
#[derive(Clone)]
struct Session {
    platform: String,
    uid: String,
    token: String,
    started: Instant,
}

static SESSION: Mutex<Option<Session>> = Mutex::new(None);

/// STREAKS' keys and ad templates, by project, as TVer serves them (kept
/// an hour).
static STREAKS_INFO: Mutex<Option<(String, Instant, Value)>> = Mutex::new(None);

/// A request's error, without its address (a session's token is in it).
fn plain_error(e: reqwest::Error) -> anyhow::Error {
    anyhow::Error::new(e.without_url()).context(format!("couldn't reach {SITE}"))
}

/// What an answer's status means (none: it's fine).
fn refused(status: reqwest::StatusCode) -> Option<anyhow::Error> {
    match status.as_u16() {
        200..=299 => None,
        403 | 451 => Some(anyhow::anyhow!(NOT_HERE)),
        _ => Some(anyhow::anyhow!("{SITE} returned HTTP {status}")),
    }
}

/// The anonymous session, kept an hour.
async fn session(http: &reqwest::Client) -> Result<Session> {
    let platform = hosts().platform;
    if let Some(s) = SESSION.lock().unwrap().clone()
        && s.platform == platform
        && s.started.elapsed() < Duration::from_secs(3600)
    {
        return Ok(s);
    }
    let resp = http
        .post(format!("{platform}/v2/api/platform_users/browser/create"))
        .header(reqwest::header::USER_AGENT, AGENT)
        .header(
            reqwest::header::CONTENT_TYPE,
            "application/x-www-form-urlencoded",
        )
        .header(reqwest::header::ORIGIN, WEB)
        .header(reqwest::header::REFERER, REFERER)
        .body("device_type=pc")
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .map_err(plain_error)?;
    if let Some(e) = refused(resp.status()) {
        return Err(e);
    }
    let v: Value = serde_json::from_str(&resp.text().await.map_err(plain_error)?)
        .context("TVer sent an unexpected response")?;
    let (Some(uid), Some(token)) = (
        v["result"]["platform_uid"]
            .as_str()
            .filter(|s| !s.is_empty()),
        v["result"]["platform_token"]
            .as_str()
            .filter(|s| !s.is_empty()),
    ) else {
        bail!("{SITE} gave no session");
    };
    let s = Session {
        platform,
        uid: uid.to_owned(),
        token: token.to_owned(),
        started: Instant::now(),
    };
    *SESSION.lock().unwrap() = Some(s.clone());
    Ok(s)
}

/// Its API's JSON (`path` under its service API), asked with the session
/// (none: it hasn't that).
async fn api(http: &reqwest::Client, path: &str, query: &[(&str, &str)]) -> Result<Option<Value>> {
    let s = session(http).await?;
    let resp = http
        .get(format!("{}/service/api/{path}", s.platform))
        .query(&[
            ("platform_uid", s.uid.as_str()),
            ("platform_token", s.token.as_str()),
        ])
        .query(query)
        .header(reqwest::header::USER_AGENT, AGENT)
        .header("x-tver-platform-type", "web")
        .header(reqwest::header::ORIGIN, WEB)
        .header(reqwest::header::REFERER, REFERER)
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .map_err(plain_error)?;
    let status = resp.status();
    match status.as_u16() {
        404 => return Ok(None),
        401 => {
            // A session that's gone: a new one next time.
            *SESSION.lock().unwrap() = None;
            bail!("{SITE}'s session ended; try again");
        }
        _ => {}
    }
    if let Some(e) = refused(status) {
        return Err(e);
    }
    let body = resp.text().await.map_err(plain_error)?;
    Ok(Some(
        serde_json::from_str(&body).context("TVer sent an unexpected response")?,
    ))
}

/// What an answer lists: its `result.contents`, each `{type, content}`.
fn contents(v: &Value) -> impl Iterator<Item = (&str, &Value)> {
    v["result"]["contents"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| Some((c["type"].as_str()?, &c["content"])))
}

/// One of a series' episodes on TVer.
#[derive(Clone, Debug, PartialEq)]
struct Episode {
    id: String,
    number: Option<u32>,
    /// When TVer stops showing it (seconds since 1970), if it says.
    ends: Option<i64>,
}

/// A series' episodes, season by season, as its page lists them.
async fn series_episodes(http: &reqwest::Client, id: &str) -> Result<Vec<Episode>> {
    let Some(seasons) = api(http, &format!("v1/callSeriesSeasons/{id}"), &[]).await? else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for (kind, season) in contents(&seasons) {
        let Some(sid) = season["id"].as_str().filter(|_| kind == "season") else {
            continue;
        };
        let Some(eps) = api(http, &format!("v1/callSeasonEpisodes/{sid}"), &[]).await? else {
            continue;
        };
        for (kind, e) in contents(&eps) {
            let Some(eid) = e["id"].as_str().filter(|_| kind == "episode") else {
                continue;
            };
            out.push(Episode {
                id: eid.to_owned(),
                number: e["title"].as_str().and_then(ja::episode_number),
                ends: e["endAt"].as_i64(),
            });
        }
    }
    Ok(out)
}

/// An episode's file on TVer's own servers (what it is, and where its
/// stream is).
async fn episode_file(http: &reqwest::Client, id: &str) -> Result<Option<Value>> {
    let resp = http
        .get(format!("{}/content/episode/{id}.json", hosts().statics))
        .header(reqwest::header::USER_AGENT, AGENT)
        .header(reqwest::header::REFERER, REFERER)
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .map_err(plain_error)?;
    let status = resp.status();
    if matches!(status.as_u16(), 404 | 410) {
        return Ok(None);
    }
    if let Some(e) = refused(status) {
        return Err(e);
    }
    let body = resp.text().await.map_err(plain_error)?;
    Ok(Some(
        serde_json::from_str(&body).context("TVer sent an unexpected response")?,
    ))
}

/// Its episodes as AniList numbers them: each number once (the first
/// season's that has it), none past the episodes AniList has, none TVer
/// has stopped showing. One whose title gives no number is asked of its
/// episode's file.
async fn numbered(
    http: &reqwest::Client,
    eps: Vec<Episode>,
    want: &Wanted,
    now: i64,
) -> Vec<(u32, String)> {
    let mut out: Vec<(u32, String)> = Vec::new();
    for e in eps {
        if e.ends.is_some_and(|t| t > 0 && t <= now) {
            continue;
        }
        let number = match e.number {
            Some(n) => Some(n),
            None => episode_file(http, &e.id)
                .await
                .ok()
                .flatten()
                .and_then(|v| v["no"].as_u64())
                .map(|n| n as u32)
                .filter(|n| *n > 0),
        };
        let Some(n) = number else { continue };
        if want.episodes.is_some_and(|max| n > max) || out.iter().any(|(m, _)| *m == n) {
            continue;
        }
        out.push((n, e.id));
    }
    out.sort_by_key(|(n, _)| *n);
    out
}

/// The show on TVer: a series whose name is one of the show's Japanese
/// names (however it's written), found by keyword; then its episodes
/// still shown, numbered by their titles. Only where TVer plays (it says
/// when it doesn't, for its newest episode): elsewhere it isn't offered.
pub async fn find(http: &reqwest::Client, want: &Wanted) -> Result<Option<Found>> {
    // (A film isn't what TVer has.)
    if want.format.as_deref() == Some("MOVIE") {
        return Ok(None);
    }
    let names: Vec<String> = (want.names.iter())
        .filter(|n| ja::is_japanese(n))
        .map(|n| ja::key(n))
        .filter(|k| k.chars().count() >= 2)
        .collect();
    if names.is_empty() {
        return Ok(None);
    }
    let mut tried: Vec<String> = Vec::new();
    let queries: Vec<&String> = want.names.iter().filter(|n| ja::is_japanese(n)).collect();
    for query in queries.into_iter().take(2) {
        let Some(found) = api(http, "v2/callKeywordSearch", &[("keyword", query)]).await? else {
            continue;
        };
        // A series of the name, or an episode of one.
        let mut series: Vec<String> = Vec::new();
        for (kind, c) in contents(&found) {
            let (id, name) = match kind {
                "series" => (c["id"].as_str(), c["title"].as_str()),
                "episode" => (c["seriesID"].as_str(), c["seriesTitle"].as_str()),
                _ => continue,
            };
            let (Some(id), Some(name)) = (id, name) else {
                continue;
            };
            if names.contains(&ja::key(name))
                && !series.iter().any(|s| s == id)
                && !tried.iter().any(|s| s == id)
            {
                series.push(id.to_owned());
            }
        }
        for id in series.into_iter().take(2) {
            tried.push(id.clone());
            let eps = series_episodes(http, &id).await?;
            let now = chrono::Utc::now().timestamp();
            let eps = numbered(http, eps, want, now).await;
            let Some((_, newest)) = eps.last() else {
                continue;
            };
            // Only where TVer plays (as STREAKS says for its newest).
            if let Err(e) = media(http, newest).await
                && format!("{e:#}").contains(NOT_HERE)
            {
                tracing::info!("{SITE}: {e:#}");
                return Ok(None);
            }
            let episodes: Vec<StreamEpisode> = eps
                .into_iter()
                .map(|(n, id)| StreamEpisode {
                    site: StreamSite::TVer,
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
    }
    Ok(None)
}

/// STREAKS' keys and ad templates, by project, from the file TVer serves
/// its players.
async fn streaks_info(http: &reqwest::Client) -> Result<Value> {
    let player = hosts().player;
    if let Some((from, at, v)) = STREAKS_INFO.lock().unwrap().clone()
        && from == player
        && at.elapsed() < Duration::from_secs(3600)
    {
        return Ok(v);
    }
    let resp = http
        .get(format!("{player}/player/streaks_info_v2.json"))
        .header(reqwest::header::USER_AGENT, AGENT)
        .header(reqwest::header::REFERER, REFERER)
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .map_err(plain_error)?;
    if let Some(e) = refused(resp.status()) {
        return Err(e);
    }
    let v: Value = serde_json::from_str(&resp.text().await.map_err(plain_error)?)
        .context("TVer's player file isn't JSON")?;
    *STREAKS_INFO.lock().unwrap() = Some((player, Instant::now(), v.clone()));
    Ok(v)
}

/// Which of a project's six keys its player uses: by the month in Japan
/// (January and July the first, June and December the sixth).
fn key_name(month: u32) -> String {
    let n = match month % 6 {
        0 => 6,
        n => n,
    };
    format!("key0{n}")
}

/// The month it is in Japan (UTC+9).
fn month_in_japan() -> u32 {
    use chrono::Datelike;
    (chrono::Utc::now() + chrono::Duration::hours(9)).month()
}

/// What STREAKS says it's refusing, as the app says it.
fn streaks_refusal(status: reqwest::StatusCode, body: &str) -> anyhow::Error {
    let v: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    match (v["code"].as_str(), v["id"].as_u64()) {
        (Some("REQUEST_FAILED"), Some(124)) => anyhow::anyhow!(NOT_HERE),
        (Some("MEDIA_NOT_FOUND"), _) => anyhow::anyhow!("{SITE} no longer has this"),
        _ if status.as_u16() == 451 => anyhow::anyhow!(NOT_HERE),
        _ => anyhow::anyhow!("{SITE}'s video platform returned HTTP {status}"),
    }
}

/// A source's address with what an ad session asks it to be played with
/// (as its player opens one, where the source has ads spliced in); as it
/// is if none could be had.
async fn with_ads(http: &reqwest::Client, project: &str, media: &str, source: &Value) -> String {
    let src = source["src"].as_str().unwrap_or("").to_owned();
    if !source["ssai"].is_object() {
        return src;
    }
    let Some(id) = source["id"].as_str() else {
        return src;
    };
    let resp = http
        .post(format!(
            "{}/v1/projects/{project}/medias/{media}/ssai/session",
            hosts().ssai
        ))
        .header(reqwest::header::USER_AGENT, AGENT)
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        .header(reqwest::header::ACCEPT, "application/json")
        .header(reqwest::header::ORIGIN, WEB)
        .header(reqwest::header::REFERER, REFERER)
        .body(serde_json::json!({ "id": id }).to_string())
        .timeout(Duration::from_secs(30))
        .send()
        .await;
    let query = match resp {
        Ok(r) if r.status().is_success() => r
            .json::<Value>()
            .await
            .ok()
            .and_then(|v| v[0]["query"].as_str().map(str::to_owned)),
        Ok(r) => {
            tracing::info!("{SITE}: its ads' session: {}", r.status());
            None
        }
        Err(e) => {
            tracing::info!("{SITE}: its ads' session: {:#}", e.without_url());
            None
        }
    };
    match (url::Url::parse(&src), query) {
        (Ok(mut u), Some(q)) if !q.is_empty() => {
            let extra: Vec<(String, String)> = url::form_urlencoded::parse(q.as_bytes())
                .into_owned()
                .collect();
            u.query_pairs_mut().extend_pairs(extra);
            u.to_string()
        }
        _ => src,
    }
}

/// What STREAKS has of an episode (and its project there): its file says
/// where it is; STREAKS is asked as TVer's player asks (its key for the
/// month, its ad template).
async fn media(http: &reqwest::Client, id: &str) -> Result<(String, Value)> {
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric()) {
        bail!("that isn't a TVer episode");
    }
    let Some(file) = episode_file(http, id).await? else {
        bail!("{SITE} no longer has this");
    };
    let (Some(project), Some(reference)) = (
        file["streaks"]["projectID"]
            .as_str()
            .filter(|s| !s.is_empty()),
        file["streaks"]["videoRefID"]
            .as_str()
            .filter(|s| !s.is_empty()),
    ) else {
        bail!("{SITE} only plays this in its old player, which Ichioshi doesn't support");
    };
    if !project
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        bail!("{SITE} sent an invalid episode file");
    }
    let reference = reference.strip_prefix("ref:").unwrap_or(reference);
    let info = streaks_info(http).await?;
    let Some(key) = info[project]["api_key"][key_name(month_in_japan())]
        .as_str()
        .filter(|k| !k.is_empty())
    else {
        bail!("{SITE}'s player has no key for this one");
    };
    let mut url = url::Url::parse(&format!(
        "{}/v1/projects/{project}/medias/",
        hosts().playback
    ))
    .context("TVer's video platform sent an invalid address")?;
    url.path_segments_mut()
        .map_err(|_| anyhow::anyhow!("TVer's video platform sent an invalid address"))?
        .pop_if_empty()
        .push(&format!("ref:{reference}"));
    if let Some(ati) = info[project]["ad_template_id"]["pc"]
        .as_str()
        .filter(|a| !a.is_empty())
    {
        url.query_pairs_mut().append_pair("ati", ati);
    }
    let resp = http
        .get(url)
        .header(reqwest::header::USER_AGENT, AGENT)
        .header(reqwest::header::ACCEPT, "application/json")
        .header(reqwest::header::ORIGIN, WEB)
        .header(reqwest::header::REFERER, REFERER)
        .header("X-Streaks-Api-Key", key)
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .map_err(plain_error)?;
    let status = resp.status();
    let body = resp.text().await.map_err(plain_error)?;
    if !status.is_success() {
        return Err(streaks_refusal(status, &body));
    }
    let media: Value = serde_json::from_str(&body).context("STREAKS' answer isn't JSON")?;
    Ok((project.to_owned(), media))
}

/// An episode's stream: STREAKS' sources for it; a clear HLS one is
/// played (one that lists DRM key systems isn't), with its ad session
/// where it has ads spliced in, read first for DRM keys and its audio's
/// language; its captions come along.
pub async fn stream(http: &reqwest::Client, id: &str) -> Result<Stream> {
    let (project, media) = media(http, id).await?;
    let project = project.as_str();
    let media_id = media["id"].as_str().unwrap_or("").to_owned();
    let sources: Vec<&Value> = media["sources"].as_array().into_iter().flatten().collect();
    let clear: Vec<&Value> = sources
        .iter()
        .copied()
        .filter(|s| {
            s["key_systems"].is_null()
                || s["key_systems"].as_object().is_some_and(|o| o.is_empty())
                || s["key_systems"].as_array().is_some_and(|a| a.is_empty())
        })
        .filter(|s| {
            s["type"]
                .as_str()
                .is_some_and(|t| t.to_ascii_lowercase().contains("mpegurl"))
                || s["src"].as_str().is_some_and(|u| u.contains(".m3u8"))
        })
        .filter(|s| {
            s["src"]
                .as_str()
                .is_some_and(|u| u.starts_with("https://") || cfg!(test))
        })
        .collect();
    let Some(source) = clear.first() else {
        if sources.is_empty() {
            bail!("{SITE} gave no stream for this");
        }
        bail!("{SITE} only offers this with DRM, which Ichioshi doesn't support");
    };
    let src = if media_id.is_empty() {
        source["src"].as_str().unwrap_or("").to_owned()
    } else {
        with_ads(http, project, &media_id, source).await
    };
    let master = url::Url::parse(&src).context("TVer sent an invalid stream address")?;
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
        403 | 451 => bail!(NOT_HERE),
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
    let subtitles = media["tracks"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|t| matches!(t["kind"].as_str(), Some("captions" | "subtitles")))
        .filter_map(|t| {
            let url = t["src"].as_str().filter(|u| u.starts_with("http"))?;
            let lang = t["srclang"].as_str().unwrap_or("ja").to_ascii_lowercase();
            let label = t["label"]
                .as_str()
                .filter(|l| !l.is_empty())
                .map(str::to_owned)
                .unwrap_or_else(|| {
                    format!(
                        "{} (CC)",
                        crate::remux::language_name(&crate::remux::normalize_language(&lang))
                    )
                });
            Some(Sub {
                language: lang,
                label,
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

    fn want(episodes: Option<u32>) -> Wanted {
        Wanted {
            names: vec!["Lamp Street".into(), "灯のともる街".into()],
            year: Some(2031),
            format: Some("TV".into()),
            episodes,
            title: "Lamp Street".into(),
        }
    }

    /// The key its player uses: by the month in Japan, six a year round.
    #[test]
    fn picks_the_months_key() {
        assert_eq!(key_name(1), "key01");
        assert_eq!(key_name(6), "key06");
        assert_eq!(key_name(7), "key01");
        assert_eq!(key_name(12), "key06");
        assert!((1..=12).contains(&month_in_japan()));
    }

    /// What STREAKS refuses with, said as the app says it.
    #[test]
    fn says_what_streaks_refuses() {
        let f = reqwest::StatusCode::FORBIDDEN;
        let e = streaks_refusal(f, r#"{"code":"REQUEST_FAILED","id":124,"message":"x"}"#);
        assert_eq!(e.to_string(), NOT_HERE);
        let e = streaks_refusal(
            reqwest::StatusCode::NOT_FOUND,
            r#"{"code":"MEDIA_NOT_FOUND"}"#,
        );
        assert!(e.to_string().contains("no longer"));
        let e = streaks_refusal(f, "not json");
        assert!(e.to_string().contains("403"));
    }

    /// A stand-in for TVer and STREAKS: the anonymous session, the
    /// keyword search (a drama of another name passed over), a series'
    /// seasons and episodes (one past AniList's count, one TVer has
    /// stopped showing, one numbered only in its file); a clear stream
    /// played with its ad session, its captions; a DRM one said so; and
    /// nothing offered where STREAKS says TVer isn't.
    #[test]
    fn finds_a_show_and_streams_it() {
        let _net = crate::mock_http::mocked();
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                *BASE.lock().unwrap() = None;
                *SESSION.lock().unwrap() = None;
                *STREAKS_INFO.lock().unwrap() = None;
            }
        }
        let _reset = Reset;
        let rt = tokio::runtime::Runtime::new().unwrap();
        let here = std::sync::Arc::new(Mutex::new(String::new()));
        let at = here.clone();
        let abroad = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let away = abroad.clone();
        let sessions = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let opened = sessions.clone();
        let key = key_name(month_in_japan());
        let server = rt.block_on(mock(move |req| {
            let me = at.lock().unwrap().clone();
            let path = req.target.split('?').next().unwrap();
            let q = req.query();
            let api = path.starts_with("/service/api/");
            if api {
                assert_eq!(q["platform_uid"], "uid-1");
                assert_eq!(q["platform_token"], "tok-1");
                assert_eq!(
                    req.headers.get("x-tver-platform-type").map(String::as_str),
                    Some("web")
                );
            }
            match path {
                "/v2/api/platform_users/browser/create" => {
                    assert_eq!(req.method, "POST");
                    assert_eq!(req.form()["device_type"], "pc");
                    opened.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    reply(
                        200,
                        json!({"result": {"platform_uid": "uid-1", "platform_token": "tok-1"}}),
                    )
                }
                "/service/api/v2/callKeywordSearch" => {
                    assert_eq!(q["keyword"], "灯のともる街");
                    reply(
                        200,
                        json!({"result": {"contents": [
                            {"type": "series", "content": {"id": "srdrama", "title": "灯のともる街の人々"}},
                            {"type": "episode", "content": {"id": "epx", "title": "第3話", "seriesID": "srlamp", "seriesTitle": "TVアニメ『灯のともる街』"}},
                            {"type": "live", "content": {"id": "lv1"}},
                        ]}}),
                    )
                }
                "/service/api/v1/callSeriesSeasons/srlamp" => reply(
                    200,
                    json!({"result": {"contents": [
                        {"type": "season", "content": {"id": "ss1", "title": "本編"}},
                        {"type": "season", "content": {"id": "ss2", "title": "特別編"}},
                    ]}}),
                ),
                "/service/api/v1/callSeasonEpisodes/ss1" => reply(
                    200,
                    json!({"result": {"contents": [
                        {"type": "episode", "content": {"id": "ep13", "title": "第13話 インクの道", "endAt": 4_000_000_000i64}},
                        {"type": "episode", "content": {"id": "ep12", "title": "第１２話　夜の潮", "endAt": 4_000_000_000i64}},
                        {"type": "episode", "content": {"id": "ep11", "title": "第十一話", "endAt": 1_000}},
                        {"type": "episode", "content": {"id": "epno", "title": "インクの道", "endAt": 4_000_000_000i64}},
                    ]}}),
                ),
                "/service/api/v1/callSeasonEpisodes/ss2" => reply(
                    200,
                    json!({"result": {"contents": [
                        {"type": "episode", "content": {"id": "epsp", "title": "特別編 第12話"}},
                    ]}}),
                ),
                "/content/episode/epno.json" => reply(
                    200,
                    json!({"no": 10, "streaks": {"projectID": "tver-lamp", "videoRefID": "ref-10"}}),
                ),
                "/content/episode/ep12.json" => reply(
                    200,
                    json!({"no": 12, "streaks": {"projectID": "tver-lamp", "videoRefID": "ref-12"}}),
                ),
                "/content/episode/ep10.json" => reply(
                    200,
                    json!({"no": 10, "streaks": {"projectID": "tver-lamp", "videoRefID": "drm-10"}}),
                ),
                "/content/episode/epold.json" => reply(200, json!({"no": 1, "video": {"accountID": "1"}})),
                "/player/streaks_info_v2.json" => reply(
                    200,
                    json!({"tver-lamp": {
                        "api_key": {"key01": "k1", "key02": "k2", "key03": "k3", "key04": "k4", "key05": "k5", "key06": "k6"},
                        "ad_template_id": {"pc": "ati-pc", "ios": "ati-ios"},
                    }}),
                ),
                "/v1/projects/tver-lamp/medias/ref:ref-12" | "/v1/projects/tver-lamp/medias/ref:drm-10" => {
                    let want_key = format!("k{}", &key[4..]);
                    assert_eq!(
                        req.headers.get("x-streaks-api-key").map(String::as_str),
                        Some(want_key.as_str())
                    );
                    assert_eq!(q["ati"], "ati-pc");
                    if away.load(std::sync::atomic::Ordering::SeqCst) {
                        return reply(403, json!({"code": "REQUEST_FAILED", "id": 124, "message": "geo"}));
                    }
                    if path.ends_with("drm-10") {
                        return reply(
                            200,
                            json!({"id": "m10", "sources": [
                                {"id": "s1", "src": format!("{me}/drm.m3u8"), "type": "application/x-mpegURL", "key_systems": {"com.widevine.alpha": {"license_url": "https://x"}}},
                            ]}),
                        );
                    }
                    reply(
                        200,
                        json!({"id": "m12", "sources": [
                            {"id": "s1", "src": format!("{me}/drm.m3u8"), "type": "application/x-mpegURL", "key_systems": {"com.widevine.alpha": {"license_url": "https://x"}}},
                            {"id": "s2", "src": format!("{me}/hls/12.m3u8?a=1"), "type": "application/x-mpegURL", "ssai": {"enabled": true}},
                        ], "tracks": [
                            {"kind": "captions", "srclang": "ja", "src": format!("{me}/cc/12.vtt")},
                            {"kind": "thumbnails", "src": format!("{me}/thumbs.vtt")},
                        ]}),
                    )
                }
                "/v1/projects/tver-lamp/medias/m12/ssai/session" => {
                    assert_eq!(req.method, "POST");
                    let b: Value = serde_json::from_slice(&req.body).unwrap();
                    assert_eq!(b["id"], "s2");
                    reply(200, json!([{"query": "sid=ad-session"}]))
                }
                "/hls/12.m3u8" => {
                    assert_eq!(q["a"], "1");
                    assert_eq!(q["sid"], "ad-session");
                    Resp::html(200, "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=4000000,RESOLUTION=1920x1080\nv.m3u8\n")
                }
                other => Resp::html(404, &format!("no {other}")),
            }
        }));
        *here.lock().unwrap() = server.clone();
        *BASE.lock().unwrap() = Some(server.clone());
        let http = reqwest::Client::new();
        let found = rt
            .block_on(find(&http, &want(Some(12))))
            .unwrap()
            .expect("on TVer");
        let got: Vec<(u32, &str)> = found
            .episodes
            .iter()
            .map(|e| (e.episode, e.url.as_str()))
            .collect();
        // 13 is past AniList's 12, 11 has ended, the special's 12 is the
        // main season's already, 10 is numbered by its file.
        assert_eq!(got, [(10, "epno"), (12, "ep12")]);
        assert_eq!(found.episodes[0].site, StreamSite::TVer);
        let s = rt.block_on(stream(&http, "ep12")).unwrap();
        assert_eq!(s.master, format!("{server}/hls/12.m3u8?a=1&sid=ad-session"));
        assert_eq!(s.referer.as_deref(), Some(REFERER));
        assert_eq!(s.language, None);
        assert_eq!(s.subtitles.len(), 1);
        assert_eq!(s.subtitles[0].language, "ja");
        assert_eq!(s.subtitles[0].label, "Japanese (CC)");
        // Only with DRM; only its old player; not TVer's.
        let e = rt.block_on(stream(&http, "ep10")).unwrap_err();
        assert!(format!("{e:#}").contains("with DRM"), "{e:#}");
        let e = rt.block_on(stream(&http, "epold")).unwrap_err();
        assert!(format!("{e:#}").contains("old player"), "{e:#}");
        assert!(rt.block_on(stream(&http, "../x")).is_err());
        // One session for all of it.
        assert_eq!(sessions.load(std::sync::atomic::Ordering::SeqCst), 1);
        // Away from Japan: not offered.
        abroad.store(true, std::sync::atomic::Ordering::SeqCst);
        assert!(rt.block_on(find(&http, &want(Some(12)))).unwrap().is_none());
        let e = rt.block_on(stream(&http, "ep12")).unwrap_err();
        assert_eq!(e.to_string(), NOT_HERE);
        // No Japanese name, or a film: not asked.
        let english = Wanted {
            names: vec!["Lamp Street".into()],
            ..want(Some(12))
        };
        assert!(rt.block_on(find(&http, &english)).unwrap().is_none());
        let film = Wanted {
            format: Some("MOVIE".into()),
            ..want(Some(1))
        };
        assert!(rt.block_on(find(&http, &film)).unwrap().is_none());
    }

    /// The real TVer, from where this runs (TVER_QUERY: a show's Japanese
    /// name to look for): found, and its newest episode's stream; or, away
    /// from Japan, said so.
    #[test]
    #[ignore = "network"]
    fn live_tver() {
        let _net = crate::mock_http::real();
        struct Real;
        impl Drop for Real {
            fn drop(&mut self) {
                REAL.store(false, std::sync::atomic::Ordering::SeqCst);
                *SESSION.lock().unwrap() = None;
                *STREAKS_INFO.lock().unwrap() = None;
            }
        }
        REAL.store(true, std::sync::atomic::Ordering::SeqCst);
        let _real = Real;
        let Ok(query) = std::env::var("TVER_QUERY") else {
            println!("TVER_QUERY not set");
            return;
        };
        let rt = tokio::runtime::Runtime::new().unwrap();
        let http = reqwest::Client::new();
        let want = Wanted {
            names: vec![query.clone()],
            year: None,
            format: Some("TV".into()),
            episodes: None,
            title: "Test".into(),
        };
        match rt.block_on(find(&http, &want)) {
            Ok(Some(f)) => {
                println!("TVer: {} episodes", f.episodes.len());
                let newest = f.episodes.last().unwrap();
                match rt.block_on(stream(&http, &newest.url)) {
                    Ok(s) => println!("its stream: {} captions", s.subtitles.len()),
                    Err(e) => println!("its stream: {e:#}"),
                }
            }
            Ok(None) => println!("TVer: not found for {query:?}, or not offered here"),
            Err(e) => println!("TVer: {e:#}"),
        }
    }
}
