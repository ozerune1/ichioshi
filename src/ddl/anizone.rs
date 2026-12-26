//! AniZone: shows found by their names (its search lists each one's titles
//! in many languages, its year and episode count: matched strictly); an
//! episode's page has its player's stream (HLS, the audio apart: the
//! original's and dubs) and subtitle files (ASS: often a fansub's, the
//! release's own).

use std::sync::Mutex;

use anyhow::{Context, Result, bail};
use regex::Regex;
use serde_json::Value;

use super::{Found, Stream, Sub, text};
use crate::streams::{StreamEpisode, StreamSite};

/// A stand-in for the site, for tests.
#[cfg_attr(not(test), allow(dead_code))]
pub static BASE: Mutex<Option<String>> = Mutex::new(None);

fn base() -> String {
    #[cfg(test)]
    {
        if let Some(b) = BASE.lock().unwrap().clone() {
            return b;
        }
        return "http://127.0.0.1:9".into();
    }
    #[allow(unreachable_code)]
    "https://anizone.to".into()
}

const SITE: &str = "AniZone";

/// A JavaScript string's text (""" is '"', "\/" is '/').
fn js_unescaped(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('u') => {
                let hex: String = chars.by_ref().take(4).collect();
                if let Some(ch) = u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
                    out.push(ch);
                }
            }
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some(other) => out.push(other),
            None => {}
        }
    }
    out
}

/// The JSON a page hands its script: what follows `before` (`items: `,
/// `vidstackPlayer(`) as `JSON.parse('…')`.
fn page_json(page: &str, before: &str) -> Option<Value> {
    let re = Regex::new(&format!(
        r"(?s){}JSON\.parse\('(.*?)'\)",
        regex::escape(before)
    ))
    .ok()?;
    let raw = re.captures(page)?.get(1)?.as_str();
    serde_json::from_str(&js_unescaped(raw)).ok()
}

/// A name, plainly: lowercase, letters and digits ("Ink Road: Again!" is
/// "ink road again").
pub(super) fn plain(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                ' '
            }
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// What a show is, to tell it from others of its name.
#[derive(Clone, Debug, Default)]
pub struct Wanted {
    pub names: Vec<String>,
    pub year: Option<i32>,
    /// AniList's format ("TV", "MOVIE", "ONA"…).
    pub format: Option<String>,
    pub episodes: Option<u32>,
    pub title: String,
}

/// The show there: one of its titles is one of its names, its year (and
/// kind) the same; then its episodes.
pub async fn find(http: &reqwest::Client, want: &Wanted) -> Result<Option<Found>> {
    // Each of its names searched for in turn (its search doesn't find
    // every way of writing one), until it's found.
    for query in want.names.iter().filter(|n| plain(n).len() >= 3).take(3) {
        if let Some(found) = find_by(http, want, query).await? {
            return Ok(Some(found));
        }
    }
    Ok(None)
}

async fn find_by(http: &reqwest::Client, want: &Wanted, query: &str) -> Result<Option<Found>> {
    let names: Vec<String> = want
        .names
        .iter()
        .map(|n| plain(n))
        .filter(|n| n.len() >= 3)
        .collect();
    let url = format!(
        "{}/anime?search={}",
        base(),
        url::form_urlencoded::byte_serialize(query.as_bytes()).collect::<String>()
    );
    let (status, page) = text(http, &url, Some(&format!("{}/", base())), SITE).await?;
    if !status.is_success() {
        bail!("{SITE} returned HTTP {status}");
    }
    let Some(Value::Array(items)) = page_json(&page, "items: ") else {
        return Ok(None);
    };
    let kind_ok = |t: &str| match want.format.as_deref() {
        Some("MOVIE") => t.contains("Movie"),
        Some("TV" | "TV_SHORT") => t.contains("TV"),
        Some("ONA") => t.contains("ONA") || t.contains("Web"),
        Some("OVA") => t.contains("OVA"),
        Some("SPECIAL") => t.contains("Special"),
        _ => true,
    };
    let matches: Vec<&Value> = items
        .iter()
        .filter(|i| {
            let mut titles: Vec<String> = i["title_list"]
                .as_object()
                .map(|m| m.values().filter_map(|v| v.as_str()).map(plain).collect())
                .unwrap_or_default();
            titles.extend(i["main_title"].as_str().map(plain));
            titles.iter().any(|t| names.contains(t))
        })
        .filter(|i| {
            want.year
                .is_none_or(|y| i["start_year"].as_i64().is_none_or(|s| s == i64::from(y)))
        })
        .filter(|i| kind_ok(i["type"].as_str().unwrap_or("")))
        .collect();
    // Two of the same name and year: not to be guessed between.
    let [show] = matches[..] else {
        return Ok(None);
    };
    let slug = show["slug"]
        .as_str()
        .context("AniZone's show has no address")?;
    let count = show["episode_count"].as_u64().unwrap_or(0) as u32;
    // (Its count may run past AniList's, counting specials.)
    let count = want
        .episodes
        .filter(|n| *n > 0)
        .map_or(count, |n| count.min(n));
    if count == 0 {
        return Ok(None);
    }
    let episodes: Vec<StreamEpisode> = (1..=count)
        .map(|n| StreamEpisode {
            site: StreamSite::AniZone,
            episode: n,
            url: format!("{}/anime/{slug}/{n}", base()),
            title: format!("{} - {n:02}", want.title),
        })
        .collect();
    // Its best resolution: the first episode's master playlist says.
    let resolution = match stream(http, &episodes[0].url).await {
        Ok(s) => super::resolution(http, &s, SITE).await,
        Err(e) => {
            tracing::info!("{SITE}: {e:#}");
            None
        }
    };
    Ok(Some(Found {
        episodes,
        resolution,
    }))
}

/// An episode's stream: its page's player (the master playlist) and its
/// subtitle files.
pub async fn stream(http: &reqwest::Client, url: &str) -> Result<Stream> {
    let (status, page) = text(http, url, Some(&format!("{}/", base())), SITE).await?;
    if !status.is_success() {
        bail!("{SITE} returned HTTP {status}");
    }
    let player = page_json(&page, "vidstackPlayer(").context("AniZone's page has no player")?;
    let master = player["src"]
        .as_str()
        .context("AniZone's player has no stream")?
        .to_owned();
    let subtitles = player["subtitles"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|s| {
            Some(Sub {
                language: s["language"].as_str().unwrap_or("").to_owned(),
                label: s["title"].as_str().unwrap_or("").to_owned(),
                url: s["file"].as_str()?.to_owned(),
                ass: s["format"]
                    .as_str()
                    .is_some_and(|f| f.eq_ignore_ascii_case("ass")),
            })
        })
        .collect();
    Ok(Stream {
        master,
        referer: Some(format!("{}/", base())),
        subtitles,
        language: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_its_pages_json() {
        let page = r#"<div x-data="{ items: JSON.parse('[{"slug":"ab12cd34","url":"https:\\\/\\\/anizone.to\\\/anime\\\/ab12cd34","main_title":"Ink Road"}]') }">"#;
        let v = page_json(page, "items: ").unwrap();
        assert_eq!(v[0]["slug"], "ab12cd34");
        assert_eq!(v[0]["url"], "https://anizone.to/anime/ab12cd34");
        assert_eq!(plain("Ink Road: Again!"), "ink road again");
    }

    /// Found by name and year (another of its name, another year, isn't
    /// it); its episodes as AniList counts them at most; an episode's
    /// stream and subtitles from its page.
    #[test]
    fn finds_a_show_and_its_episodes_stream() {
        let _net = crate::mock_http::mocked();
        use crate::mock_http::{Resp, mock};
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                *BASE.lock().unwrap() = None;
            }
        }
        let item = |slug: &str, title: &str, year: u32, count: u32| {
            format!(
                "{{\\u0022slug\\u0022:\\u0022{slug}\\u0022,\\u0022main_title\\u0022:\\u0022{title}\\u0022,\\u0022title_list\\u0022:{{\\u00221\\u0022:\\u0022Ink Road: The Long Way\\u0022}},\\u0022type\\u0022:\\u0022TV Series\\u0022,\\u0022start_year\\u0022:{year},\\u0022episode_count\\u0022:{count}}}"
            )
        };
        let search = format!(
            "<div x-data=\"{{ items: JSON.parse('[{},{}]') }}\">",
            item("old11111", "Ink Road", 2019, 12),
            item("new22222", "Ink Road (2026)", 2026, 14)
        );
        let rt = tokio::runtime::Runtime::new().unwrap();
        let here = std::sync::Arc::new(Mutex::new(String::new()));
        let at = here.clone();
        let server = rt.block_on(mock(move |req| {
            let path = req.target.split('?').next().unwrap();
            match path {
                // The first episode's player: its master playlist says the
                // show's resolution.
                "/anime/new22222/1" => Resp::html(
                    200,
                    &format!(
                        r#"<div x-data="vidstackPlayer(JSON.parse('{{\u0022src\u0022:\u0022{}/master.m3u8\u0022}}'))">"#,
                        at.lock().unwrap()
                    ),
                ),
                "/master.m3u8" => Resp::html(
                    200,
                    "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=946000,RESOLUTION=640x360\nlow.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH=3476000,RESOLUTION=1920x1080\nhigh.m3u8\n",
                ),
                "/anime" => {
                    assert_eq!(req.query()["search"], "Ink Road: The Long Way");
                    Resp::html(200, &search)
                }
                "/anime/new22222/3" => Resp::html(
                    200,
                    r#"<div x-data="vidstackPlayer(JSON.parse('{\u0022src\u0022:\u0022https:\\\/\\\/cdn.example\\\/x\\\/master.m3u8\u0022,\u0022subtitles\u0022:[{\u0022title\u0022:\u0022English \\\/ Full \\\/ ASS \\\/ Fansub\u0022,\u0022format\u0022:\u0022ass\u0022,\u0022language\u0022:\u0022en\u0022,\u0022file\u0022:\u0022https:\\\/\\\/cdn.example\\\/x\\\/subtitles\\\/0_en.ass\u0022}]}'))">"#,
                ),
                other => panic!("unexpected {other}"),
            }
        }));
        *here.lock().unwrap() = server.clone();
        *BASE.lock().unwrap() = Some(server.clone());
        let _reset = Reset;
        let http = reqwest::Client::new();
        let want = Wanted {
            names: vec!["Ink Road: The Long Way".into()],
            year: Some(2026),
            format: Some("TV".into()),
            episodes: Some(12),
            title: "Ink Road: The Long Way".into(),
        };
        let found = rt.block_on(find(&http, &want)).unwrap().expect("there");
        assert_eq!(found.episodes.len(), 12, "AniList's count, not its 14");
        assert_eq!(found.episodes[2].url, format!("{server}/anime/new22222/3"));
        assert_eq!(found.resolution, Some(1080));
        // Of its name, but no year said: two, so neither.
        let unsure = Wanted {
            year: None,
            ..want.clone()
        };
        assert!(rt.block_on(find(&http, &unsure)).unwrap().is_none());

        let s = rt.block_on(stream(&http, &found.episodes[2].url)).unwrap();
        assert_eq!(s.master, "https://cdn.example/x/master.m3u8");
        assert_eq!(s.subtitles.len(), 1);
        assert!(s.subtitles[0].ass && s.subtitles[0].language == "en");
        assert_eq!(
            s.subtitles[0].url,
            "https://cdn.example/x/subtitles/0_en.ass"
        );
    }
}
