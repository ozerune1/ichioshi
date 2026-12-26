//! Pluto TV: free, with its ads, no account. A session from its "boot"
//! API (as its web player starts one) gives the token that opens its
//! catalogue and its streams. A show is found among its on-demand series
//! and films by its names, and its episodes matched to AniList's
//! numbering; an episode plays as Pluto's web player has it: HLS, AES-128
//! with the keys in the playlist, the ads Pluto splices in left in.
//!
//! Pluto is told the app has no DRM, so it offers no Widevine, PlayReady
//! or FairPlay; a title it would offer only with DRM is said so and not
//! played. Its catalogue is the one for where you are (nothing is sent to
//! say otherwise). Streamed only, never downloaded
//! (`StreamSite::stream_only`).

use std::sync::{LazyLock, Mutex, OnceLock};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use regex::Regex;
use serde_json::Value;

use super::anizone::{Wanted, plain};
use super::{AGENT, Found, Stream};
use crate::streams::{StreamEpisode, StreamSite};

/// A stand-in for Pluto's boot API, for tests (its answer says where the
/// rest is).
#[cfg_attr(not(test), allow(dead_code))]
pub static BASE: Mutex<Option<String>> = Mutex::new(None);

fn boot_base() -> String {
    #[cfg(test)]
    {
        if let Some(b) = BASE.lock().unwrap().clone() {
            return b;
        }
        return "http://127.0.0.1:9".into();
    }
    #[allow(unreachable_code)]
    "https://boot.pluto.tv".into()
}

const SITE: &str = "Pluto TV";
const REFERER: &str = "https://pluto.tv/";

/// A session: its token (sent as Pluto's web player sends it, never shown
/// or logged), where its catalogue, search and streams are, and what its
/// streams are asked with.
#[derive(Clone)]
struct Session {
    /// The boot API it's from.
    boot: String,
    token: String,
    vod: String,
    search: String,
    stitcher: String,
    params: String,
    /// Where you are, as Pluto tells by your address ("US").
    country: Option<String>,
    started: Instant,
    life: Duration,
}

static SESSION: Mutex<Option<Session>> = Mutex::new(None);

/// Where you are (a country's two letters), as Pluto TV's session says
/// (it tells by your address); none if it can't be had.
pub async fn country(http: &reqwest::Client) -> Option<String> {
    session(http)
        .await
        .inspect_err(|e| tracing::info!("{SITE}: {e:#}"))
        .ok()?
        .country
}

/// This app's device ID for Pluto (as its web player makes one), for as
/// long as the app runs.
fn client_id() -> &'static str {
    static ID: OnceLock<String> = OnceLock::new();
    ID.get_or_init(|| {
        use std::hash::{BuildHasher, Hasher};
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u128(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos(),
        );
        let a = h.finish();
        h.write_u64(a);
        let b = h.finish();
        let hex = format!("{a:016x}{b:016x}");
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

/// A request's error, without its address (a stream's has the token).
fn plain_error(e: reqwest::Error) -> anyhow::Error {
    anyhow::Error::new(e.without_url()).context(format!("couldn't reach {SITE}"))
}

/// A session, kept while it's good (Pluto says how long; at most four
/// hours).
async fn session(http: &reqwest::Client) -> Result<Session> {
    let boot = boot_base();
    if let Some(s) = SESSION.lock().unwrap().clone()
        && s.started.elapsed() < s.life
        && s.boot == boot
    {
        return Ok(s);
    }
    let query: String = url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs([
            ("appName", "web"),
            ("appVersion", "9.0.0"),
            ("deviceVersion", "140.0.0"),
            ("deviceModel", "web"),
            ("deviceMake", "chrome"),
            ("deviceType", "web"),
            ("clientID", client_id()),
            ("clientModelNumber", "1.0.0"),
            // Its ads, spliced into the stream as its web player has them.
            ("serverSideAds", "true"),
            // No DRM here: Pluto offers no stream that needs it.
            ("drmCapabilities", ""),
        ])
        .finish();
    let resp = http
        .get(format!("{boot}/v4/start?{query}"))
        .header(reqwest::header::USER_AGENT, AGENT)
        .header(reqwest::header::REFERER, REFERER)
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .map_err(plain_error)?;
    let status = resp.status();
    if !status.is_success() {
        bail!("{SITE} returned HTTP {status}");
    }
    let v: Value = resp
        .json()
        .await
        .map_err(|e| anyhow::Error::new(e.without_url()))
        .context("Pluto TV sent an unexpected response")?;
    let server = |name: &str| {
        v["servers"][name]
            .as_str()
            .filter(|s| s.starts_with("http"))
            .map(|s| s.trim_end_matches('/').to_owned())
    };
    let (Some(token), Some(vod), Some(search), Some(stitcher)) = (
        v["sessionToken"].as_str().filter(|t| !t.is_empty()),
        server("vod"),
        server("search"),
        server("stitcher"),
    ) else {
        bail!("{SITE} isn't available in your region");
    };
    let refresh = v["refreshInSec"].as_u64().unwrap_or(3600);
    let s = Session {
        boot,
        token: token.to_owned(),
        vod,
        search,
        stitcher,
        params: v["stitcherParams"].as_str().unwrap_or("").to_owned(),
        country: v["session"]["countryCode"]
            .as_str()
            .filter(|c| c.len() == 2)
            .map(str::to_ascii_uppercase),
        started: Instant::now(),
        life: Duration::from_secs(refresh.clamp(300, 4 * 3600)),
    };
    *SESSION.lock().unwrap() = Some(s.clone());
    Ok(s)
}

/// Its API's JSON (none: it hasn't that).
async fn api(http: &reqwest::Client, s: &Session, url: &str) -> Result<Option<Value>> {
    let resp = http
        .get(url)
        .header(reqwest::header::USER_AGENT, AGENT)
        .header(reqwest::header::REFERER, REFERER)
        .bearer_auth(&s.token)
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .map_err(plain_error)?;
    let status = resp.status();
    if status == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    if status == reqwest::StatusCode::UNAUTHORIZED {
        // A session that's gone: a new one next time.
        *SESSION.lock().unwrap() = None;
    }
    if !status.is_success() {
        bail!("{SITE} returned HTTP {status}");
    }
    let body = resp.text().await.map_err(plain_error)?;
    Ok(Some(
        serde_json::from_str(&body).context("Pluto TV sent an unexpected response")?,
    ))
}

/// A title's name without what Pluto adds to say its language ("Lamp
/// Street (English Dubbed)" is "Lamp Street"), and whether it's a dub.
/// (Tubi names its titles the same way.)
pub(super) fn bare_name(name: &str) -> (String, bool) {
    static LANG: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?i)\s*\(([^()]*\b(?:english|japanese|dub|dubbed|sub|subbed|subtitled|original|language|version)\b[^()]*)\)\s*$",
        )
        .unwrap()
    });
    match LANG.captures(name) {
        Some(c) => {
            let said = c[1].to_ascii_lowercase();
            let dub = said.contains("dub") || said.contains("english language");
            (name[..c.get(0).unwrap().start()].to_owned(), dub)
        }
        None => (name.to_owned(), false),
    }
}

/// The year in an episode's or film's address, as Pluto makes them:
/// "<name>-2031-1-4" (a year, the season, the episode).
fn slug_year(slug: &str) -> Option<i32> {
    static YEAR: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"-((?:19|20)\d\d)-\d{1,3}-\d{1,4}(?:-[a-z]+\d*)?$").unwrap());
    YEAR.captures(slug)?[1].parse().ok()
}

/// One of an official service's episodes of a series (or a film, its
/// one): Pluto's, Tubi's.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Episode {
    pub season: u32,
    pub number: u32,
    /// The year it aired, where the service says (Pluto in its address).
    pub year: Option<i32>,
    /// What streams it (Pluto: its stream's path,
    /// "/stitch/hls/episode/<id>/master.m3u8"; Tubi: its ID).
    pub path: String,
}

/// Its episodes as AniList numbers them: (AniList's number, its stream's
/// path). The show's first season is the AniList entry's, unless a later
/// season's year is the entry's (a sequel AniList has apart); a year that
/// can't be either isn't this show. With no year to go by, only an anime
/// (or as many episodes as AniList has) is taken to be it.
pub(super) fn numbered(eps: &[Episode], want: &Wanted, anime: bool) -> Vec<(u32, String)> {
    let mut eps: Vec<&Episode> = eps.iter().filter(|e| e.number > 0).collect();
    eps.sort_by_key(|e| (e.season, e.number));
    let Some(first) = eps.first() else {
        return Vec::new();
    };
    let season_year = |s: u32| {
        eps.iter()
            .filter(|e| e.season == s)
            .filter_map(|e| e.year)
            .min()
    };
    let mut seasons: Vec<u32> = eps.iter().map(|e| e.season).collect();
    seasons.dedup();
    let wanted = want.episodes.filter(|n| *n > 0);
    // Where the AniList entry starts, and whether a year said so.
    let (start, dated) = match (want.year, season_year(first.season)) {
        (Some(y), first_year) => match seasons.iter().find(|s| season_year(**s) == Some(y)) {
            Some(s) => (*s, true),
            None => match first_year {
                Some(f) if (f - y).abs() <= 1 => (first.season, true),
                Some(_) => return Vec::new(),
                None => (first.season, false),
            },
        },
        (None, first_year) => (first.season, first_year.is_some()),
    };
    let mut span: Vec<&Episode> = eps.iter().copied().filter(|e| e.season >= start).collect();
    // A later season, its count unknown: that season alone.
    if start != first.season && wanted.is_none() {
        span.retain(|e| e.season == start);
    }
    if !dated && !anime && wanted != Some(span.len() as u32) {
        return Vec::new();
    }
    // Numbered on from its first (gaps kept), or, where the numbers start
    // again each season, in order.
    let rising = span.windows(2).all(|w| w[1].number > w[0].number);
    let offset = span.first().map_or(0, |e| e.number - 1);
    span.iter()
        .enumerate()
        .map(|(i, e)| {
            let n = if rising {
                e.number - offset
            } else {
                i as u32 + 1
            };
            (n, e.path.clone())
        })
        .filter(|(n, _)| wanted.is_none_or(|w| *n <= w))
        .collect()
}

/// A stream's path, as Pluto gives it.
fn stitched(v: &Value) -> Option<String> {
    v["stitched"]["path"]
        .as_str()
        .filter(|p| p.starts_with("/stitch/") && p.ends_with(".m3u8"))
        .map(str::to_owned)
}

/// A series' episodes (seasons and all), and whether Pluto says it's anime.
async fn series(
    http: &reqwest::Client,
    s: &Session,
    id: &str,
) -> Result<Option<(Vec<Episode>, bool)>> {
    let Some(v) = api(
        http,
        s,
        &format!("{}/v4/vod/series/{id}/seasons?offset=1000&page=1", s.vod),
    )
    .await?
    else {
        return Ok(None);
    };
    let anime = v["genre"]
        .as_str()
        .is_some_and(|g| g.to_ascii_lowercase().contains("anime"));
    let mut eps = Vec::new();
    for season in v["seasons"].as_array().into_iter().flatten() {
        for e in season["episodes"].as_array().into_iter().flatten() {
            let Some(path) = stitched(e) else { continue };
            eps.push(Episode {
                season: e["season"]
                    .as_u64()
                    .or(season["number"].as_u64())
                    .unwrap_or(1) as u32,
                number: e["number"].as_u64().unwrap_or(0) as u32,
                year: e["slug"].as_str().and_then(slug_year),
                path,
            });
        }
    }
    Ok(Some((eps, anime)))
}

/// A film: its one "episode", and whether Pluto says it's anime.
async fn film(
    http: &reqwest::Client,
    s: &Session,
    id: &str,
) -> Result<Option<(Vec<Episode>, bool)>> {
    let Some(v) = api(http, s, &format!("{}/v4/vod/items?ids={id}", s.vod)).await? else {
        return Ok(None);
    };
    let Some(item) = v.as_array().and_then(|a| a.first()) else {
        return Ok(None);
    };
    let Some(path) = stitched(item) else {
        return Ok(None);
    };
    let anime = item["genre"]
        .as_str()
        .is_some_and(|g| g.to_ascii_lowercase().contains("anime"));
    Ok(Some((
        vec![Episode {
            season: 1,
            number: 1,
            year: item["slug"].as_str().and_then(slug_year),
            path,
        }],
        anime,
    )))
}

/// The show on Pluto: a series (or, for a film, a film) of one of its
/// names (what Pluto adds to say a title's language aside; the original
/// language's before a dub), free to watch; then its episodes, matched.
pub async fn find(http: &reqwest::Client, want: &Wanted) -> Result<Option<Found>> {
    let s = session(http).await?;
    let names: Vec<String> = (want.names.iter())
        .map(|n| plain(n))
        .filter(|n| n.len() >= 3)
        .collect();
    let film_wanted = want.format.as_deref() == Some("MOVIE");
    let mut tried: Vec<String> = Vec::new();
    for query in want.names.iter().filter(|n| plain(n).len() >= 3).take(3) {
        let url = format!(
            "{}/v1/search?q={}&limit=100",
            s.search,
            url::form_urlencoded::byte_serialize(query.as_bytes()).collect::<String>()
        );
        let Some(found) = api(http, &s, &url).await? else {
            continue;
        };
        let mut matches: Vec<(bool, String, bool)> = found["data"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|i| i["distributeAs"]["AVOD"] != false)
            .filter_map(|i| {
                let kind = i["type"].as_str()?;
                let film = match kind {
                    "movie" => true,
                    "series" => false,
                    _ => return None,
                };
                if want.format.is_some() && film != film_wanted {
                    return None;
                }
                let (name, dub) = bare_name(i["name"].as_str()?);
                names
                    .contains(&plain(&name))
                    .then(|| (dub, i["id"].as_str().unwrap_or("").to_owned(), film))
            })
            .filter(|(_, id, _)| !id.is_empty() && !tried.contains(id))
            .collect();
        // The original's first, a dub after.
        matches.sort_by_key(|(dub, _, _)| *dub);
        for (_, id, film_found) in matches.into_iter().take(3) {
            tried.push(id.clone());
            let got = if film_found {
                film(http, &s, &id).await?
            } else {
                series(http, &s, &id).await?
            };
            let Some((eps, anime)) = got else { continue };
            let episodes: Vec<StreamEpisode> = numbered(&eps, want, anime)
                .into_iter()
                .map(|(n, path)| StreamEpisode {
                    site: StreamSite::PlutoTv,
                    episode: n,
                    url: path,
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

/// An episode's stream: Pluto's playlist for it in this session (its ads
/// spliced in), read first to see it's one that can be played here (no
/// DRM), and what its audio's language is.
pub async fn stream(http: &reqwest::Client, path: &str) -> Result<Stream> {
    if !(path.starts_with("/stitch/") && path.ends_with(".m3u8")) {
        bail!("that isn't a stream of Pluto TV's");
    }
    let s = session(http).await?;
    let mut master = url::Url::parse(&format!("{}/v2{path}", s.stitcher))
        .context("Pluto TV's stream address isn't one")?;
    {
        let mut q = master.query_pairs_mut();
        for (k, v) in url::form_urlencoded::parse(s.params.as_bytes()) {
            q.append_pair(&k, &v);
        }
        q.append_pair("jwt", &s.token);
        q.append_pair("masterJWTPassthrough", "true");
    }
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
        401 => {
            *SESSION.lock().unwrap() = None;
            bail!("{SITE}'s session ended; try again");
        }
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
    let language = audio_language(&text, &master);
    Ok(Stream {
        master: master.to_string(),
        referer: Some(REFERER.to_owned()),
        subtitles: Vec::new(),
        language,
    })
}

/// A master playlist's audio's language (ISO 639-2): its best variant's
/// default audio (none if it doesn't say). Tubi's too.
pub(super) fn audio_language(text: &str, master: &url::Url) -> Option<String> {
    let Ok(crate::hls::m3u8::Playlist::Master(m)) = crate::hls::m3u8::parse(text, master) else {
        return None;
    };
    let group = m.best_variant(None).and_then(|v| v.audio.clone());
    let mut audio: Vec<&crate::hls::m3u8::Rendition> = (m.renditions.iter())
        .filter(|r| r.kind == crate::hls::m3u8::RenditionKind::Audio)
        .filter(|r| group.as_ref().is_none_or(|g| r.group_id == *g))
        .collect();
    audio.sort_by_key(|r| !r.default);
    audio
        .first()
        .and_then(|r| r.language.as_deref())
        .map(crate::remux::normalize_language)
        .filter(|l| l != "und")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock_http::{Resp, mock, reply};
    use serde_json::json;

    fn ep(season: u32, number: u32, slug: &str) -> Episode {
        Episode {
            season,
            number,
            year: slug_year(slug),
            path: format!("/stitch/hls/episode/s{season}e{number}/master.m3u8"),
        }
    }

    fn want(year: Option<i32>, episodes: Option<u32>) -> Wanted {
        Wanted {
            names: vec!["Lamp Street".into()],
            year,
            format: Some("TV".into()),
            episodes,
            title: "Lamp Street".into(),
        }
    }

    fn numbers(got: &[(u32, String)]) -> Vec<u32> {
        got.iter().map(|(n, _)| *n).collect()
    }

    #[test]
    fn reads_its_names_and_addresses() {
        assert_eq!(
            bare_name("Lamp Street (English Dubbed)"),
            ("Lamp Street".into(), true)
        );
        assert_eq!(
            bare_name("Lamp Street (Japanese Language, English Subtitled)"),
            ("Lamp Street".into(), false)
        );
        assert_eq!(
            bare_name("Lamp Street (Original Japanese)"),
            ("Lamp Street".into(), false)
        );
        // A name's own brackets stay.
        assert_eq!(
            bare_name("Night Tide (Lamp Street)"),
            ("Night Tide (Lamp Street)".into(), false)
        );
        assert_eq!(slug_year("the-first-lamp-2031-1-1"), Some(2031));
        assert_eq!(slug_year("the-first-lamp-2031-2-25"), Some(2031));
        assert_eq!(slug_year("lamp-street-2049-the-film-1999-1-1"), Some(1999));
        assert_eq!(slug_year("the-first-lamp-1-1-ptv3"), None);
        assert_eq!(slug_year("night-tide-2033-1-1-ptv2"), Some(2033));
        let id = client_id();
        assert_eq!(id.len(), 36);
        assert_eq!(id, client_id(), "one for as long as the app runs");
    }

    /// Its seasons matched to AniList's entries: by number from the first
    /// (gaps kept, as many as AniList has); a sequel's own season by its
    /// year; seasons that start again at 1 in order; another show of the
    /// name (another year) not.
    #[test]
    fn numbers_its_episodes_as_anilist_does() {
        // Numbered on through two seasons (2031, 2032): AniList's first
        // entry is the first season, its sequel the second.
        let mut two: Vec<Episode> = (1..=12)
            .map(|n| ep(1, n, &format!("x-2031-1-{n}")))
            .collect();
        two.extend((13..=24).map(|n| ep(2, n, &format!("x-2032-2-{n}"))));
        let got = numbered(&two, &want(Some(2031), Some(12)), false);
        assert_eq!(numbers(&got), (1..=12).collect::<Vec<_>>());
        assert_eq!(got[0].1, "/stitch/hls/episode/s1e1/master.m3u8");
        let sequel = numbered(&two, &want(Some(2032), Some(12)), false);
        assert_eq!(numbers(&sequel), (1..=12).collect::<Vec<_>>());
        assert_eq!(sequel[0].1, "/stitch/hls/episode/s2e13/master.m3u8");
        // Its count unknown (still airing): the sequel's season alone.
        assert_eq!(numbered(&two, &want(Some(2032), None), false).len(), 12);
        // Another show of the name.
        assert!(numbered(&two, &want(Some(1985), Some(12)), true).is_empty());
        // A year off by one (aired late in the year): still it.
        assert_eq!(numbered(&two, &want(Some(2030), Some(24)), false).len(), 24);

        // Seasons that start again at 1, no years: one entry of all of
        // them, in order; a gap in a numbering kept.
        let mut again: Vec<Episode> = (1..=3).map(|n| ep(1, n, "x-1-1")).collect();
        again.extend((1..=3).map(|n| ep(2, n, "x-2-1")));
        let got = numbered(&again, &want(None, Some(6)), false);
        assert_eq!(numbers(&got), [1, 2, 3, 4, 5, 6]);
        assert_eq!(got[3].1, "/stitch/hls/episode/s2e1/master.m3u8");
        // No year and not as many as AniList has: an anime only.
        assert!(numbered(&again, &want(None, Some(26)), false).is_empty());
        assert_eq!(numbered(&again, &want(None, Some(26)), true).len(), 6);
        let gap = [ep(1, 1, "x"), ep(1, 2, "x"), ep(1, 4, "x")];
        assert_eq!(numbers(&numbered(&gap, &want(None, None), true)), [1, 2, 4]);
    }

    /// The real API's shapes, from a stand-in: a session, the search, a
    /// series' seasons (its dub passed over for the original); its stream,
    /// with the session's token, read for DRM and its audio's language.
    #[test]
    fn finds_a_show_and_streams_it() {
        let _net = crate::mock_http::mocked();
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                *BASE.lock().unwrap() = None;
                *SESSION.lock().unwrap() = None;
            }
        }
        let _reset = Reset;
        let rt = tokio::runtime::Runtime::new().unwrap();
        let here = std::sync::Arc::new(Mutex::new(String::new()));
        let at = here.clone();
        let boots = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let booted = boots.clone();
        let server = rt.block_on(mock(move |req| {
            let me = at.lock().unwrap().clone();
            let path = req.target.split('?').next().unwrap();
            let q = req.query();
            let authed = req.headers.get("authorization").map(String::as_str)
                == Some("Bearer tok-123");
            match path {
                "/v4/start" => {
                    booted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    assert_eq!(q["drmCapabilities"], "", "no DRM");
                    assert_eq!(q["serverSideAds"], "true", "its ads");
                    assert_eq!(q["appName"], "web");
                    reply(
                        200,
                        json!({
                            "servers": {"vod": me, "search": me, "stitcher": me},
                            "session": {"countryCode": "US"},
                            "stitcherParams": "appName=web&sid=s-1&deviceId=d-1",
                            "refreshInSec": 28800,
                            "sessionToken": "tok-123",
                        }),
                    )
                }
                "/v1/search" => {
                    assert!(authed);
                    assert_eq!(q["q"], "Lamp Street");
                    reply(
                        200,
                        json!({"data": [
                            {"id": "dub1", "name": "Lamp Street (English Dubbed)", "type": "series", "distributeAs": {"AVOD": true}},
                            {"id": "sub1", "name": "Lamp Street", "type": "series", "distributeAs": {"AVOD": true}},
                            {"id": "air1", "name": "Lamp Street", "type": "timeline", "distributeAs": {"AVOD": false}},
                            {"id": "other", "name": "Night Tide", "type": "series", "distributeAs": {"AVOD": true}},
                        ]}),
                    )
                }
                "/v4/vod/series/sub1/seasons" => {
                    assert!(authed);
                    let eps: Vec<Value> = (1..=3)
                        .map(|n| {
                            json!({
                                "_id": format!("e{n}"),
                                "number": n,
                                "season": 1,
                                "slug": format!("lamp-{n}-2031-1-{n}"),
                                "stitched": {"path": format!("/stitch/hls/episode/e{n}/master.m3u8")},
                            })
                        })
                        .collect();
                    reply(
                        200,
                        json!({"name": "Lamp Street", "genre": "Anime", "seasons": [{"number": 1, "episodes": eps}]}),
                    )
                }
                "/v2/stitch/hls/episode/e2/master.m3u8" => {
                    assert_eq!(q["jwt"], "tok-123");
                    assert_eq!(q["sid"], "s-1");
                    assert_eq!(q["masterJWTPassthrough"], "true");
                    Resp::html(
                        200,
                        "#EXTM3U\n#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"audio\",LANGUAGE=\"ja\",NAME=\"Japanese [Original]\",DEFAULT=YES,URI=\"a.m3u8\"\n\
                         #EXT-X-STREAM-INF:BANDWIDTH=3321280,AUDIO=\"audio\"\nv.m3u8\n",
                    )
                }
                "/v2/stitch/hls/episode/e3/master.m3u8" => Resp::html(
                    200,
                    "#EXTM3U\n#EXT-X-SESSION-KEY:METHOD=SAMPLE-AES,URI=\"skd://k\",KEYFORMAT=\"com.apple.streamingkeydelivery\"\n\
                     #EXT-X-STREAM-INF:BANDWIDTH=3321280\nv.m3u8\n",
                ),
                "/v2/stitch/hls/episode/e1/master.m3u8" => Resp::html(403, "region"),
                other => panic!("unexpected {other}"),
            }
        }));
        *here.lock().unwrap() = server.clone();
        *BASE.lock().unwrap() = Some(server.clone());
        *SESSION.lock().unwrap() = None;
        let http = reqwest::Client::new();
        let found = rt
            .block_on(find(&http, &want(Some(2031), Some(3))))
            .unwrap()
            .expect("on Pluto TV");
        assert_eq!(found.episodes.len(), 3);
        assert_eq!(found.episodes[1].site, StreamSite::PlutoTv);
        assert_eq!(found.episodes[1].episode, 2);
        assert_eq!(found.episodes[1].url, "/stitch/hls/episode/e2/master.m3u8");
        let s = rt.block_on(stream(&http, &found.episodes[1].url)).unwrap();
        assert!(
            s.master
                .starts_with(&format!("{server}/v2/stitch/hls/episode/e2/master.m3u8?"))
        );
        assert_eq!(s.referer.as_deref(), Some("https://pluto.tv/"));
        assert_eq!(s.language.as_deref(), Some("jpn"));
        assert!(s.subtitles.is_empty(), "its subtitles are in the picture");
        // Offered only with DRM: said so.
        let e = rt
            .block_on(stream(&http, &found.episodes[2].url))
            .unwrap_err();
        assert!(format!("{e:#}").contains("with DRM"), "{e:#}");
        // Not where you are: said so, and the token isn't in it.
        let e = rt
            .block_on(stream(&http, &found.episodes[0].url))
            .unwrap_err();
        assert!(format!("{e:#}").contains("in your region"), "{e:#}");
        assert!(!format!("{e:#}").contains("tok-123"));
        // One session for all of it.
        assert_eq!(boots.load(std::sync::atomic::Ordering::SeqCst), 1);
        // Nothing else of that name; nor a film of it.
        let other = Wanted {
            names: vec!["Lamp Street".into()],
            format: Some("MOVIE".into()),
            ..want(Some(2031), Some(1))
        };
        assert!(rt.block_on(find(&http, &other)).unwrap().is_none());
        assert!(
            rt.block_on(stream(&http, "https://elsewhere/x.m3u8"))
                .is_err()
        );
    }

    /// The real Pluto TV, from where this runs (it's mostly the US's): a
    /// series of its anime found by its own name, its first episode's
    /// stream through the stream server here (none if Pluto isn't offered
    /// here: said so).
    fn live_episode(
        rt: &tokio::runtime::Runtime,
        http: &reqwest::Client,
    ) -> Option<(String, Stream)> {
        *BASE.lock().unwrap() = Some("https://boot.pluto.tv".into());
        *SESSION.lock().unwrap() = None;
        let s = match rt.block_on(session(http)) {
            Ok(s) => s,
            Err(e) if format!("{e:#}").contains("isn't available in your region") => {
                println!("Pluto TV here: {e:#}");
                return None;
            }
            Err(e) => panic!("{e:#}"),
        };
        let cats = rt
            .block_on(api(
                http,
                &s,
                &format!(
                    "{}/v4/vod/categories?includeItems=false&offset=1000&page=1",
                    s.vod
                ),
            ))
            .unwrap()
            .unwrap();
        let Some(cat) = cats["categories"].as_array().unwrap().iter().find(|c| {
            c["name"]
                .as_str()
                .is_some_and(|n| n.to_ascii_lowercase().contains("anime"))
        }) else {
            println!("Pluto TV here has no anime");
            return None;
        };
        let items = rt
            .block_on(api(
                http,
                &s,
                &format!(
                    "{}/v4/vod/categories/{}/items?offset=1000&page=1",
                    s.vod,
                    cat["_id"].as_str().unwrap()
                ),
            ))
            .unwrap()
            .unwrap();
        let show = items["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["type"] == "series")
            .expect("a series");
        let want = Wanted {
            names: vec![bare_name(show["name"].as_str().unwrap()).0],
            year: None,
            format: Some("TV".into()),
            episodes: None,
            title: "Test".into(),
        };
        let found = rt
            .block_on(find(http, &want))
            .unwrap()
            .expect("found by its own name");
        println!(
            "Pluto TV: a series of its \"{}\", {} episodes",
            cat["name"].as_str().unwrap_or(""),
            found.episodes.len()
        );
        assert!(found.episodes.iter().any(|e| e.episode == 1));
        let first = found.episodes.iter().find(|e| e.episode == 1).unwrap();
        let st = rt.block_on(stream(http, &first.url)).unwrap();
        println!("its audio: {:?}", st.language);
        let local = rt
            .block_on(super::super::proxy::serve(
                http,
                &st.master,
                st.referer.as_deref(),
            ))
            .unwrap();
        Some((local, st))
    }

    /// Through the stream server: one choice; its media playlist's key
    /// AES-128 (none DRM's), its ads spliced in; its key and a segment
    /// fetched and decrypted to MPEG-TS. Playlists and one segment only.
    /// (The real Pluto's address set aside after.)
    struct Real;
    impl Drop for Real {
        fn drop(&mut self) {
            *BASE.lock().unwrap() = None;
            *SESSION.lock().unwrap() = None;
        }
    }

    #[test]
    #[ignore = "network"]
    fn live_pluto() {
        let _net = crate::mock_http::real();
        let _real = Real;
        let rt = tokio::runtime::Runtime::new().unwrap();
        let http = reqwest::Client::new();
        let Some((local, _)) = live_episode(&rt, &http) else {
            return;
        };
        let get = |u: &str| {
            rt.block_on(async {
                let r = reqwest::get(u).await.unwrap();
                assert!(r.status().is_success(), "{u}: {}", r.status());
                r.bytes().await.unwrap().to_vec()
            })
        };
        let master = String::from_utf8(get(&local)).unwrap();
        let root = local.split('/').take(3).collect::<Vec<_>>().join("/");
        let lists: Vec<&str> = master
            .lines()
            .filter(|l| !l.starts_with('#') && !l.is_empty())
            .collect();
        assert_eq!(lists.len(), 1, "{master}");
        assert!(!super::super::drm(&master));
        let media_url = url::Url::parse(&format!("{root}{}", lists[0])).unwrap();
        let media = String::from_utf8(get(media_url.as_str())).unwrap();
        assert!(!super::super::drm(&media));
        assert!(media.contains("#EXT-X-ENDLIST"), "on demand: all of it");
        let breaks = media.matches("#EXT-X-DISCONTINUITY\n").count();
        let Ok(crate::hls::m3u8::Playlist::Media(m)) = crate::hls::m3u8::parse(&media, &media_url)
        else {
            panic!("{media}");
        };
        println!(
            "{} segments, {:.0} minutes, {breaks} breaks (its ads), {} encrypted",
            m.segments.len(),
            m.duration() / 60.0,
            m.segments.iter().filter(|s| s.key.is_some()).count()
        );
        assert!(m.segments.len() > 50);
        assert!(
            m.segments.iter().all(|s| s.url.as_str().starts_with(&root)),
            "all through here"
        );
        let seg = m
            .segments
            .iter()
            .find(|s| s.key.is_some())
            .expect("AES-128");
        let key = seg.key.as_ref().unwrap();
        assert_eq!(key.method, crate::hls::m3u8::KeyMethod::Aes128);
        let k: [u8; 16] = get(key.url.as_ref().unwrap().as_str())
            .try_into()
            .expect("a 16-byte key");
        let data = get(seg.url.as_str());
        let plain = crate::hls::aes128::decrypt(&k, &seg.iv().unwrap(), &data).unwrap();
        assert_eq!(plain[0], 0x47, "MPEG-TS");
        println!("a segment: {} bytes, decrypted", plain.len());
    }

    /// Through the desktop's player (GStreamer): a few seconds of an
    /// episode, decrypted and decoded, its audio apart.
    #[test]
    #[ignore = "network; needs GStreamer"]
    #[cfg(not(target_os = "android"))]
    fn live_pluto_plays() {
        use gstreamer::prelude::*;
        if !crate::gst_video::available() {
            eprintln!("skipping: no GStreamer");
            return;
        }
        let _net = crate::mock_http::real();
        let _real = Real;
        let rt = tokio::runtime::Runtime::new().unwrap();
        let http = reqwest::Client::new();
        let Some((local, _)) = live_episode(&rt, &http) else {
            return;
        };
        let (pipeline, sink) =
            crate::gst_video::pipeline(&local, crate::gst_video::Frames::Nv12).unwrap();
        pipeline.set_state(gstreamer::State::Playing).unwrap();
        let started = Instant::now();
        let mut frames = 0;
        let bus = pipeline.bus().unwrap();
        let mut errors = Vec::new();
        while frames < 72 && started.elapsed() < Duration::from_secs(90) {
            if sink
                .try_pull_sample(gstreamer::ClockTime::from_seconds(5))
                .is_some()
            {
                frames += 1;
            }
            while let Some(m) = bus.pop_filtered(&[gstreamer::MessageType::Error]) {
                if let gstreamer::MessageView::Error(e) = m.view() {
                    errors.push(format!("{} ({:?})", e.error(), e.debug()));
                }
            }
        }
        let (n_video, n_audio): (i32, i32) =
            (pipeline.property("n-video"), pipeline.property("n-audio"));
        let _ = pipeline.set_state(gstreamer::State::Null);
        println!(
            "{frames} frames in {:.1}s; {n_video} video, {n_audio} audio; errors: {errors:?}",
            started.elapsed().as_secs_f64()
        );
        assert_eq!(frames, 72, "three seconds of it");
        // (Its audio is in the video's segments too, beside the audio
        // playlist: either is the episode's.)
        assert!(n_video == 1 && n_audio >= 1);
    }
}
