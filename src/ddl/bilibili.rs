//! Bilibili TV (bilibili.tv, Bilibili's international service, not
//! bilibili.com): its anime that's free to watch with no account, where
//! you are. Its web player plays a guest's free episodes (often only up to
//! 480p; more is for signed-in and Premium viewers), and asks its public
//! API for them as is done here: a show is found by its names in its anime
//! search, its free episodes numbered by their titles ("E3 - …"), and
//! offered only if Bilibili TV lets a guest play them where you are (it
//! says when it doesn't, and then nothing is).
//!
//! An episode is two files, its video and its audio (fragmented MP4, as
//! DASH has them), with an index in each saying where its parts are. That
//! index is read and made an HLS playlist (each part a byte range of the
//! file), which the stream server serves as if Bilibili TV had it (see
//! `proxy::make`): played as any other stream, never downloaded
//! (`StreamSite::stream_only`). A file whose tracks are encrypted (DRM) is
//! said so and not played. Its subtitles come apart, as files.

use std::ops::Range;
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use regex::Regex;
use serde_json::Value;

use super::anizone::{Wanted, plain};
use super::{AGENT, Found, Stream, Sub};
use crate::streams::{StreamEpisode, StreamSite};

/// A stand-in for Bilibili TV's API, for tests (none: nothing there,
/// unless `REAL`).
#[cfg_attr(not(test), allow(dead_code))]
pub static BASE: Mutex<Option<String>> = Mutex::new(None);

/// Whether a test asks Bilibili TV itself (the live test).
#[cfg(test)]
static REAL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn api_host() -> String {
    #[cfg(test)]
    if !REAL.load(std::sync::atomic::Ordering::SeqCst) {
        return BASE
            .lock()
            .unwrap()
            .clone()
            .unwrap_or_else(|| "http://127.0.0.1:9".into());
    }
    "https://api.bilibili.tv".into()
}

const SITE: &str = "Bilibili TV";
const REFERER: &str = "https://www.bilibili.tv/";
const ORIGIN: &str = "https://www.bilibili.tv";
const NOT_HERE: &str = "Bilibili TV doesn't offer this in your region";
const MEMBERS: &str = "Bilibili TV only shows this to signed-in or Premium viewers, and Ichioshi \
                       doesn't sign in there";
/// How much of a file is asked for at first to read its index (more if
/// it's further in).
const HEAD: u64 = 64 * 1024;
/// How far into a file its index may be.
const HEAD_MAX: u64 = 4 * 1024 * 1024;

/// A request's error, without its address.
fn plain_error(e: reqwest::Error) -> anyhow::Error {
    anyhow::Error::new(e.without_url()).context(format!("couldn't reach {SITE}"))
}

/// A number Bilibili TV writes as a number or as text.
fn number(v: &Value) -> Option<u64> {
    v.as_u64().or_else(|| v.as_str()?.trim().parse().ok())
}

/// Bilibili TV's API (`path` under its web gateway), asked as its web
/// player asks (in English): its answer's data. A code that says it isn't
/// shown where you are, or only to those signed in, is said so.
async fn api(http: &reqwest::Client, path: &str, query: &[(&str, String)]) -> Result<Value> {
    let resp = http
        .get(format!("{}/intl/gateway/web{path}", api_host()))
        .query(query)
        .query(&[("s_locale", "en_US"), ("platform", "web")])
        .header(reqwest::header::USER_AGENT, AGENT)
        .header(reqwest::header::REFERER, REFERER)
        .header(reqwest::header::ORIGIN, ORIGIN)
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .map_err(plain_error)?;
    let status = resp.status();
    let text = resp.text().await.map_err(plain_error)?;
    let v: Value =
        serde_json::from_str(&text).with_context(|| format!("{SITE} returned HTTP {status}"))?;
    match v["code"].as_i64().unwrap_or(0) {
        0 => Ok(v["data"].clone()),
        10004001 | 10015001 => bail!(NOT_HERE),
        10004004 | 10004005 | 10023006 => bail!(MEMBERS),
        code => bail!("{SITE} returned HTTP {status} (code {code})"),
    }
}

/// A title as its search writes it, without the marks it puts round what
/// matched.
fn bare_title(t: &str) -> String {
    static TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"</?[a-zA-Z][^>]*>").unwrap());
    TAG.replace_all(t, "").into_owned()
}

/// The shows a search found: (season ID, title), as it ranks them,
/// whether it lists them as items or in modules (a show's seasons beside
/// it).
fn search_results(found: &Value) -> Vec<(String, String)> {
    let mut items: Vec<&Value> = found["items"].as_array().into_iter().flatten().collect();
    for m in found["modules"].as_array().into_iter().flatten() {
        items.extend(m["items"].as_array().into_iter().flatten());
    }
    let mut out: Vec<(String, String)> = Vec::new();
    let mut add = |v: &Value| {
        if let (Some(id), Some(title)) = (number(&v["season_id"]), v["title"].as_str())
            && !out.iter().any(|(i, _)| *i == id.to_string())
        {
            out.push((id.to_string(), bare_title(title)));
        }
    };
    for it in items {
        add(it);
        for s in it["seasons"].as_array().into_iter().flatten() {
            add(s);
        }
    }
    out
}

/// A season's episodes that are free to anyone, numbered by their titles
/// ("E3 - …", "E3"): (number, episode ID), the first of a number kept.
fn free_episodes(season: &Value) -> Vec<(u32, String)> {
    static NUMBER: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^\s*E(\d+)(?:\s*$|\s+-\s)").unwrap());
    let mut out: Vec<(u32, String)> = Vec::new();
    for section in season["sections"].as_array().into_iter().flatten() {
        for ep in section["episodes"].as_array().into_iter().flatten() {
            // 0: free; otherwise for those signed in, or Premium.
            if ep["limit"].as_i64().unwrap_or(0) != 0 {
                continue;
            }
            let Some(id) = number(&ep["episode_id"]) else {
                continue;
            };
            let n = [&ep["title_display"], &ep["short_title_display"]]
                .into_iter()
                .filter_map(|t| t.as_str())
                .find_map(|t| NUMBER.captures(t)?[1].parse::<u32>().ok())
                .filter(|n| *n > 0);
            if let Some(n) = n
                && !out.iter().any(|(m, _)| *m == n)
            {
                out.push((n, id.to_string()));
            }
        }
    }
    out.sort_by_key(|(n, _)| *n);
    out
}

/// The show on Bilibili TV: a season of one of its names (as its anime
/// search has it, in English), its free episodes, numbered, up to
/// AniList's count; only where Bilibili TV lets a guest play them (its
/// first is asked about).
pub async fn find(http: &reqwest::Client, want: &Wanted) -> Result<Option<Found>> {
    let names: Vec<String> = (want.names.iter())
        .map(|n| plain(n))
        .filter(|n| n.chars().count() >= 3)
        .collect();
    let mut tried: Vec<String> = Vec::new();
    for query in want
        .names
        .iter()
        .filter(|n| plain(n).chars().count() >= 3)
        .take(3)
    {
        let found = api(
            http,
            "/v2/search_v2/anime",
            &[
                ("keyword", query.clone()),
                ("pn", "1".into()),
                ("ps", "20".into()),
            ],
        )
        .await?;
        let seasons: Vec<String> = search_results(&found)
            .into_iter()
            .filter(|(id, title)| !tried.contains(id) && names.contains(&plain(title)))
            .map(|(id, _)| id)
            .take(2)
            .collect();
        for season in seasons {
            tried.push(season.clone());
            let eps = api(
                http,
                "/v2/ogv/play/episodes",
                &[("season_id", season.clone())],
            )
            .await?;
            let mut eps = free_episodes(&eps);
            eps.retain(|(n, _)| want.episodes.is_none_or(|max| *n <= max));
            let Some((_, first)) = eps.first() else {
                continue;
            };
            // Whether a guest may play them here.
            match files(http, first).await {
                Ok(_) => {}
                Err(e) if e.to_string() == NOT_HERE => {
                    tracing::info!("{SITE}: {NOT_HERE}");
                    return Ok(None);
                }
                Err(e) => {
                    tracing::info!("{SITE}: {e:#}");
                    continue;
                }
            }
            let episodes = eps
                .into_iter()
                .map(|(n, id)| StreamEpisode {
                    site: StreamSite::BilibiliTv,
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

/// One of an episode's files: its address and what it is.
#[derive(Clone, Debug, PartialEq)]
struct File {
    url: String,
    bandwidth: u64,
    codecs: Option<String>,
    /// Width and height (video).
    size: Option<(u32, u32)>,
}

/// An episode's files for a guest: its best video and best audio.
async fn files(http: &reqwest::Client, ep: &str) -> Result<(File, File)> {
    if ep.is_empty() || !ep.chars().all(|c| c.is_ascii_digit()) {
        bail!("that isn't one of {SITE}'s episodes");
    }
    let data = api(http, "/playurl", &[("ep_id", ep.to_owned())]).await?;
    let play = &data["playurl"];
    let file = |r: &Value| -> Option<File> {
        let url = r["url"].as_str().filter(|u| !u.is_empty())?;
        let codecs = r["codecs"].as_str().filter(|c| !c.is_empty());
        let size = match (r["width"].as_u64(), r["height"].as_u64()) {
            (Some(w), Some(h)) if w > 0 && h > 0 => Some((w as u32, h as u32)),
            _ => None,
        };
        Some(File {
            url: url.to_owned(),
            bandwidth: r["bandwidth"].as_u64().unwrap_or(0),
            codecs: codecs.map(str::to_owned),
            size,
        })
    };
    let video = (play["video"].as_array().into_iter().flatten())
        .filter_map(|v| file(&v["video_resource"]))
        // The tallest; at that, H.264 (played everywhere), then the best.
        .max_by_key(|f| {
            let avc = f.codecs.as_deref().is_some_and(|c| c.starts_with("avc"));
            (f.size.map(|(_, h)| h), avc, f.bandwidth)
        });
    let audio = (play["audio_resource"].as_array().into_iter().flatten())
        .filter_map(file)
        .max_by_key(|f| f.bandwidth);
    match (video, audio) {
        (Some(v), Some(a)) => Ok((v, a)),
        // Nothing a guest may have.
        _ => bail!(MEMBERS),
    }
}

/// A file's parts as its index says: its init section, and each part's
/// bytes and length in seconds; whether its tracks are encrypted.
#[derive(Clone, Debug, PartialEq)]
struct Index {
    init: Range<u64>,
    parts: Vec<(Range<u64>, f64)>,
    encrypted: bool,
}

/// Bytes `range` of a file.
async fn bytes(http: &reqwest::Client, url: &str, range: Range<u64>) -> Result<Vec<u8>> {
    let resp = http
        .get(url)
        .header(reqwest::header::USER_AGENT, AGENT)
        .header(reqwest::header::REFERER, REFERER)
        .header(
            reqwest::header::RANGE,
            format!("bytes={}-{}", range.start, range.end - 1),
        )
        .timeout(Duration::from_secs(60))
        .send()
        .await
        .map_err(plain_error)?;
    let status = resp.status();
    if !status.is_success() {
        match status.as_u16() {
            403 | 451 => bail!(NOT_HERE),
            _ => bail!("{SITE}'s file returned HTTP {status}"),
        }
    }
    let partial = status == reqwest::StatusCode::PARTIAL_CONTENT;
    let body = resp.bytes().await.map_err(plain_error)?;
    if partial {
        return Ok(body.to_vec());
    }
    // All of it sent: the part asked for.
    let end = (range.end as usize).min(body.len());
    Ok(body.get(range.start as usize..end).unwrap_or(&[]).to_vec())
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn u64_at(b: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_be_bytes(b.get(at..at + 8)?.try_into().ok()?))
}

/// What a file's start says (its boxes, up to its index): its index if
/// all of it is there; `Err(n)` if `n` bytes are needed to read on.
fn read_index(b: &[u8]) -> Result<Result<Index, u64>> {
    let mut at = 0u64;
    let mut moov: Option<Range<u64>> = None;
    loop {
        let i = at as usize;
        let (Some(size), Some(kind)) = (u32_at(b, i), b.get(i + 4..i + 8)) else {
            return Ok(Err(at + 16));
        };
        let (size, header) = match size {
            1 => match u64_at(b, i + 8) {
                Some(s) => (s, 16),
                None => return Ok(Err(at + 16)),
            },
            0 => bail!("{SITE}'s file has no index"),
            s => (u64::from(s), 8),
        };
        if size < header {
            bail!("{SITE}'s file can't be read");
        }
        let end = at + size;
        match kind {
            b"moov" => moov = Some(at..end),
            b"sidx" => {
                if (b.len() as u64) < end {
                    return Ok(Err(end));
                }
                // (Its tracks are before it, so they're all here too.)
                let init = moov
                    .clone()
                    .context("the file's index comes before its tracks")?;
                let m = &b[init.start as usize..init.end as usize];
                let encrypted = [b"encv", b"enca", b"pssh", b"tenc", b"sinf"]
                    .iter()
                    .any(|k| m.windows(4).any(|w| w == *k));
                let s = &b[i + header as usize..end as usize];
                let parts = sidx(s, end).context("its index can't be read")?;
                return Ok(Ok(Index {
                    init: 0..init.end,
                    parts,
                    encrypted,
                }));
            }
            b"moof" | b"mdat" => bail!("{SITE}'s file has no index"),
            _ => {}
        }
        at = end;
        if at > HEAD_MAX {
            bail!("{SITE}'s file has no index near its start");
        }
    }
}

/// A segment index's parts ("sidx", without its header), `end` being where
/// it ends in the file: each part's bytes and seconds.
fn sidx(s: &[u8], end: u64) -> Option<Vec<(Range<u64>, f64)>> {
    let version = *s.first()?;
    let timescale = u32_at(s, 8)?;
    let (first, mut at) = if version == 0 {
        (u64::from(u32_at(s, 16)?), 20)
    } else {
        (u64_at(s, 20)?, 28)
    };
    let count = u16::from_be_bytes(s.get(at + 2..at + 4)?.try_into().ok()?);
    at += 4;
    if timescale == 0 || count == 0 {
        return None;
    }
    let mut start = end + first;
    let mut out = Vec::new();
    for _ in 0..count {
        let r = u32_at(s, at)?;
        let duration = u32_at(s, at + 4)?;
        at += 12;
        // An index of indexes isn't read.
        if r >> 31 == 1 {
            return None;
        }
        let size = u64::from(r & 0x7fff_ffff);
        if size == 0 {
            return None;
        }
        out.push((
            start..start + size,
            f64::from(duration) / f64::from(timescale),
        ));
        start += size;
    }
    Some(out)
}

/// A file's index, read from its start.
async fn index(http: &reqwest::Client, url: &str) -> Result<Index> {
    let mut asked = HEAD;
    let mut b = bytes(http, url, 0..asked).await?;
    loop {
        match read_index(&b)? {
            Ok(i) => return Ok(i),
            Err(need) => {
                let have = b.len() as u64;
                // The file ended before its index, or has none near its
                // start.
                if have < asked || need > HEAD_MAX {
                    bail!("{SITE}'s file has no index");
                }
                asked = need.max(have + HEAD);
                b.extend(bytes(http, url, have..asked).await?);
            }
        }
    }
}

/// A media playlist of a file's parts (each a byte range of it).
fn media_playlist(url: &str, i: &Index) -> String {
    let longest = i.parts.iter().map(|(_, d)| *d).fold(1.0, f64::max);
    let mut out = format!(
        "#EXTM3U\n#EXT-X-VERSION:7\n#EXT-X-TARGETDURATION:{}\n#EXT-X-MEDIA-SEQUENCE:0\n\
         #EXT-X-PLAYLIST-TYPE:VOD\n#EXT-X-INDEPENDENT-SEGMENTS\n\
         #EXT-X-MAP:URI=\"{url}\",BYTERANGE=\"{}@{}\"\n",
        longest.ceil() as u64,
        i.init.end - i.init.start,
        i.init.start
    );
    for (r, d) in &i.parts {
        out.push_str(&format!(
            "#EXTINF:{d:.3},\n#EXT-X-BYTERANGE:{}@{}\n{url}\n",
            r.end - r.start,
            r.start
        ));
    }
    out.push_str("#EXT-X-ENDLIST\n");
    out
}

/// The master playlist of an episode's video and audio playlists.
fn master_playlist(video: (&File, &str), audio: (&File, &str)) -> String {
    let mut inf = format!(
        "#EXT-X-STREAM-INF:BANDWIDTH={}",
        (video.0.bandwidth + audio.0.bandwidth).max(1)
    );
    if let Some((w, h)) = video.0.size {
        inf.push_str(&format!(",RESOLUTION={w}x{h}"));
    }
    if let (Some(v), Some(a)) = (&video.0.codecs, &audio.0.codecs) {
        inf.push_str(&format!(",CODECS=\"{v},{a}\""));
    }
    format!(
        "#EXTM3U\n#EXT-X-INDEPENDENT-SEGMENTS\n\
         #EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",NAME=\"Original\",DEFAULT=YES,AUTOSELECT=YES,URI=\"{}\"\n\
         {inf},AUDIO=\"a\"\n{}\n",
        audio.1, video.1
    )
}

/// Whether an address can go in a playlist as it is.
fn fits(url: &str) -> bool {
    url::Url::parse(url).is_ok_and(|u| matches!(u.scheme(), "https" | "http"))
        && !url.contains(['"', '\n', '\r', ' '])
}

/// An episode's subtitles: ASS where there's one, else its own (made ASS
/// when written beside it, see `ddl::subtitle_ass`).
async fn subtitles(http: &reqwest::Client, ep: &str) -> Vec<Sub> {
    let data = match api(http, "/v2/subtitle", &[("episode_id", ep.to_owned())]).await {
        Ok(d) => d,
        Err(e) => {
            tracing::info!("{SITE}: subtitles: {e:#}");
            return Vec::new();
        }
    };
    let mut out = Vec::new();
    for s in ["video_subtitle", "subtitles"]
        .iter()
        .flat_map(|k| data[*k].as_array().into_iter().flatten())
    {
        let Some(language) = s["lang_key"].as_str().filter(|l| !l.is_empty()) else {
            continue;
        };
        let label = s["lang"].as_str().unwrap_or(language).to_owned();
        let (url, ass) = match (
            s["ass"]["url"].as_str(),
            s["srt"]["url"].as_str(),
            s["url"].as_str(),
        ) {
            (Some(u), ..) if !u.is_empty() => (u, true),
            (_, Some(u), _) | (_, _, Some(u)) if !u.is_empty() => {
                (u, u.split('?').next().unwrap_or("").ends_with(".ass"))
            }
            _ => continue,
        };
        if !fits(url) || out.iter().any(|x: &Sub| x.url == url) {
            continue;
        }
        out.push(Sub {
            language: language.to_owned(),
            label,
            url: url.to_owned(),
            ass,
        });
    }
    out
}

/// An episode's stream: its video and audio files' indexes made HLS
/// playlists, served by the stream server as if at `made://` addresses;
/// none with DRM.
pub async fn stream(http: &reqwest::Client, ep: &str) -> Result<Stream> {
    let (video, audio) = files(http, ep).await?;
    if !fits(&video.url) || !fits(&audio.url) {
        bail!("{SITE} gave no stream for this");
    }
    let (vi, ai, subtitles) = tokio::join!(
        index(http, &video.url),
        index(http, &audio.url),
        subtitles(http, ep)
    );
    let (vi, ai) = (vi?, ai?);
    if vi.encrypted || ai.encrypted {
        bail!("{SITE} only offers this with DRM, which Ichioshi doesn't support");
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let base = format!("made://bilibili.tv/{ep}/{stamp}");
    let (v_at, a_at, m_at) = (
        format!("{base}/video.m3u8"),
        format!("{base}/audio.m3u8"),
        format!("{base}/master.m3u8"),
    );
    super::proxy::make(&v_at, media_playlist(&video.url, &vi));
    super::proxy::make(&a_at, media_playlist(&audio.url, &ai));
    super::proxy::make(&m_at, master_playlist((&video, &v_at), (&audio, &a_at)));
    Ok(Stream {
        master: m_at,
        referer: Some(REFERER.to_owned()),
        subtitles,
        // Its own (as the episode was made).
        language: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock_http::{Req, Resp, mock, reply};
    use serde_json::json;
    use std::sync::Arc;

    fn want(episodes: Option<u32>) -> Wanted {
        Wanted {
            names: vec!["Lamp Street".into(), "灯のともる街".into()],
            year: Some(2031),
            format: Some("TV".into()),
            episodes,
            title: "Lamp Street".into(),
        }
    }

    fn boxed(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
        let mut b = ((payload.len() + 8) as u32).to_be_bytes().to_vec();
        b.extend_from_slice(kind);
        b.extend_from_slice(payload);
        b
    }

    /// A made-up fragmented MP4 as DASH has it: its tracks (encrypted, if
    /// so), an index of three two-second parts, the parts; and where its
    /// init section ends.
    fn file(encrypted: bool) -> (Vec<u8>, usize) {
        let mut f = boxed(b"ftyp", b"isom\0\0\x02\0isomdash");
        let sample = if encrypted {
            &b"encv"[..]
        } else {
            &b"avc1"[..]
        };
        f.extend(boxed(
            b"moov",
            &boxed(b"trak", &[sample, &[0u8; 12][..]].concat()),
        ));
        let init = f.len();
        let parts: Vec<Vec<u8>> = (1..=3u8)
            .map(|i| [boxed(b"moof", &[i; 8]), boxed(b"mdat", &[i; 20])].concat())
            .collect();
        let mut s = vec![0u8, 0, 0, 0];
        s.extend(1u32.to_be_bytes());
        s.extend(1000u32.to_be_bytes());
        s.extend(0u32.to_be_bytes());
        s.extend(0u32.to_be_bytes());
        s.extend([0, 0]);
        s.extend(3u16.to_be_bytes());
        for p in &parts {
            s.extend((p.len() as u32).to_be_bytes());
            s.extend(2000u32.to_be_bytes());
            s.extend(0x9000_0000u32.to_be_bytes());
        }
        f.extend(boxed(b"sidx", &s));
        for p in parts {
            f.extend(p);
        }
        (f, init)
    }

    /// A file as a site serves it: the bytes a request's range asks for.
    fn ranged(body: &[u8], req: &Req) -> Resp {
        let Some((a, b)) = (req.headers.get("range"))
            .and_then(|r| r.strip_prefix("bytes="))
            .and_then(|r| r.split_once('-'))
        else {
            return Resp::binary(200, body.to_vec());
        };
        let a: usize = a.parse().unwrap();
        let b: usize = b.parse::<usize>().unwrap().min(body.len() - 1);
        Resp::binary(206, body.get(a..=b).unwrap_or(&[]).to_vec())
    }

    #[test]
    fn reads_a_files_index() {
        let (f, init) = file(false);
        let i = read_index(&f).unwrap().unwrap();
        assert_eq!(i.init, 0..init as u64);
        assert!(!i.encrypted);
        assert_eq!(i.parts.len(), 3);
        assert_eq!(i.parts[0].1, 2.0);
        assert_eq!(i.parts[2].0.end, f.len() as u64);
        let second = i.parts[1].0.start as usize;
        assert_eq!(&f[second + 4..second + 8], b"moof");
        // Not all of it yet: how much more.
        assert_eq!(
            read_index(&f[..init + 10]).unwrap(),
            Err((f.len() - 3 * 44) as u64)
        );
        assert!(read_index(&file(true).0).unwrap().unwrap().encrypted);
        // No index before its parts.
        let mut plain = boxed(b"ftyp", b"isom");
        plain.extend(boxed(b"moov", b"avc1"));
        plain.extend(boxed(b"moof", &[0; 4]));
        assert!(read_index(&plain).is_err());
        let i = read_index(&f).unwrap().unwrap();
        let text = media_playlist("https://cdn.example/v.m4s?x=1", &i);
        assert!(
            text.contains(&format!(
                "#EXT-X-MAP:URI=\"https://cdn.example/v.m4s?x=1\",BYTERANGE=\"{init}@0\"\n"
            )),
            "{text}"
        );
        assert!(
            text.contains(&format!(
                "#EXTINF:2.000,\n#EXT-X-BYTERANGE:44@{}\nhttps://cdn.example/v.m4s?x=1\n",
                i.parts[0].0.start
            )),
            "{text}"
        );
        assert!(text.ends_with("#EXT-X-ENDLIST\n"));
    }

    #[test]
    fn reads_its_search_and_episodes() {
        let found = json!({"modules": [{"items": [
            {"title": "Other", "season_id": 7, "seasons": [
                {"season_id": "8", "title": "<em class=\"keyword\">Lamp</em> Street"},
            ]},
            {"title": "Lamp Street", "season_id": "8"},
        ]}]});
        assert_eq!(
            search_results(&found),
            [
                ("7".to_owned(), "Other".to_owned()),
                ("8".to_owned(), "Lamp Street".to_owned())
            ]
        );
        let season = json!({"sections": [
            {"episodes": [
                {"episode_id": 31, "title_display": "E1 - Ink Road", "limit": 0},
                {"episode_id": "32", "title_display": "E2 - Night Tide", "limit": 2},
                {"episode_id": 33, "short_title_display": "E3", "title_display": "Lanterns", "limit": 0},
                {"episode_id": 34, "title_display": "E12", "limit": 0},
                {"episode_id": 35, "title_display": "Episode PV", "limit": 0},
            ]},
            {"episodes": [{"episode_id": 39, "title_display": "E1 - Again", "limit": 0}]},
        ]});
        assert_eq!(
            free_episodes(&season),
            [
                (1, "31".to_owned()),
                (3, "33".to_owned()),
                (12, "34".to_owned())
            ]
        );
        assert!(fits("https://cdn.example/a.m4s?x=1&y=2"));
        assert!(!fits("https://cdn.example/a\".m4s"));
        assert!(!fits("file:///etc/passwd"));
    }

    /// A stand-in for Bilibili TV: its anime search, a season's episodes
    /// (one for Premium, one only with DRM), an episode's files read and
    /// made HLS, played through the stream server as byte ranges of them,
    /// its subtitles; away from where it's shown, nothing offered.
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
        let (clear, init) = file(false);
        let (drm, _) = file(true);
        let served = clear.clone();
        let server = rt.block_on(mock(move |req| {
            let me = at.lock().unwrap().clone();
            let path = req.target.split('?').next().unwrap();
            let q = req.query();
            if path.starts_with("/intl/") {
                assert_eq!(q["s_locale"], "en_US");
                assert_eq!(q["platform"], "web");
                assert_eq!(req.headers.get("referer").map(String::as_str), Some(REFERER));
            }
            let play = |video: &str| {
                reply(200, json!({"code": 0, "data": {"playurl": {
                    "video": [
                        {"video_resource": {"url": "", "width": 1920, "height": 1080, "codecs": "avc1.640032"}},
                        {"video_resource": {"url": format!("{me}/f/{video}?deadline=1"), "width": 854, "height": 480, "codecs": "avc1.64001F", "bandwidth": 600000}},
                        {"video_resource": {"url": format!("{me}/f/hevc.m4s"), "width": 854, "height": 480, "codecs": "hev1.1.6.L120.90", "bandwidth": 400000}},
                        {"video_resource": {"url": format!("{me}/f/low.m4s"), "width": 640, "height": 360, "codecs": "avc1.64001E", "bandwidth": 300000}},
                    ],
                    "audio_resource": [
                        {"url": format!("{me}/f/a64.m4s"), "bandwidth": 64000, "codecs": "mp4a.40.2"},
                        {"url": format!("{me}/f/a.m4s"), "bandwidth": 128000, "codecs": "mp4a.40.2"},
                    ],
                }}}))
            };
            match path {
                "/intl/gateway/web/v2/search_v2/anime" => {
                    assert_eq!(q["keyword"], "Lamp Street");
                    reply(200, json!({"code": 0, "data": {"items": [
                        {"season_id": "2002", "title": "Lamp Street Nights"},
                        {"season_id": "2001", "title": "<em class=\"keyword\">Lamp Street</em>"},
                    ]}}))
                }
                "/intl/gateway/web/v2/ogv/play/episodes" => {
                    assert_eq!(q["season_id"], "2001");
                    reply(200, json!({"code": 0, "data": {"sections": [{"episodes": [
                        {"episode_id": 3001, "title_display": "E1 - Ink Road", "limit": 0},
                        {"episode_id": 3002, "title_display": "E2 - Night Tide", "limit": 2},
                        {"episode_id": 3003, "title_display": "E3", "limit": 0},
                    ]}]}}))
                }
                "/intl/gateway/web/playurl" if away.load(std::sync::atomic::Ordering::SeqCst) => {
                    reply(200, json!({"code": 10004001, "message": "10004001", "data": null}))
                }
                "/intl/gateway/web/playurl" => match q["ep_id"].as_str() {
                    "3001" => play("v.m4s"),
                    "3003" => play("drm.m4s"),
                    _ => reply(200, json!({"code": 10004004, "data": null})),
                },
                "/intl/gateway/web/v2/subtitle" => {
                    assert_eq!(q["episode_id"], "3001");
                    reply(200, json!({"code": 0, "data": {"video_subtitle": [
                        {"lang_key": "en", "lang": "English", "srt": {"url": format!("{me}/s/en.json")}, "ass": null},
                        {"lang_key": "th", "lang": "Thai", "ass": {"url": format!("{me}/s/th.ass")}},
                    ]}}))
                }
                "/f/v.m4s" | "/f/a.m4s" => ranged(&served, req),
                "/f/drm.m4s" => ranged(&drm, req),
                other => Resp::html(404, &format!("no {other}")),
            }
        }));
        *here.lock().unwrap() = server.clone();
        *BASE.lock().unwrap() = Some(server.clone());
        let http = reqwest::Client::new();
        let found = rt
            .block_on(find(&http, &want(Some(12))))
            .unwrap()
            .expect("on Bilibili TV");
        let got: Vec<(u32, &str)> = found
            .episodes
            .iter()
            .map(|e| (e.episode, e.url.as_str()))
            .collect();
        // 2 is for Premium.
        assert_eq!(got, [(1, "3001"), (3, "3003")]);
        assert_eq!(found.episodes[0].site, StreamSite::BilibiliTv);
        let one = rt.block_on(find(&http, &want(Some(1)))).unwrap().unwrap();
        assert_eq!(one.episodes.len(), 1);

        let s = rt.block_on(stream(&http, "3001")).unwrap();
        assert!(
            s.master.starts_with("made://bilibili.tv/3001/"),
            "{}",
            s.master
        );
        assert_eq!(s.referer.as_deref(), Some(REFERER));
        let master = super::super::proxy::made(&s.master).unwrap();
        assert!(
            master.contains("RESOLUTION=854x480,CODECS=\"avc1.64001F,mp4a.40.2\""),
            "{master}"
        );
        let subs: Vec<(&str, bool)> = s
            .subtitles
            .iter()
            .map(|x| (x.language.as_str(), x.ass))
            .collect();
        assert_eq!(subs, [("en", false), ("th", true)]);
        // Played through the stream server: its parts byte ranges of the
        // files.
        let local = rt
            .block_on(super::super::proxy::serve(
                &http,
                &s.master,
                s.referer.as_deref(),
            ))
            .unwrap();
        let get = |url: String| {
            rt.block_on(async {
                let r = reqwest::get(url).await.unwrap();
                (r.status().as_u16(), r.bytes().await.unwrap().to_vec())
            })
        };
        let base = local.rsplit_once('/').unwrap().0.to_owned();
        let token = base.rsplit('/').next().unwrap().to_owned();
        let (status, text) = get(local.clone());
        assert_eq!(status, 200);
        let text = String::from_utf8(text).unwrap();
        assert!(text.contains(&format!("URI=\"/{token}/1.m3u8\"")), "{text}");
        assert!(text.contains(&format!("\n/{token}/2.m3u8\n")), "{text}");
        let (_, video) = get(format!("{base}/2.m3u8"));
        let video = String::from_utf8(video).unwrap();
        assert!(
            video.contains(&format!("#EXT-X-MAP:URI=\"/{token}/3.m4s\"\n")),
            "{video}"
        );
        assert!(
            video.contains(&format!("#EXTINF:2.000,\n/{token}/4.m4s\n")),
            "{video}"
        );
        assert!(!video.contains("BYTERANGE"), "{video}");
        assert_eq!(get(format!("{base}/3.m4s")), (200, clear[..init].to_vec()));
        let i = read_index(&clear).unwrap().unwrap();
        let first = i.parts[0].0.clone();
        assert_eq!(
            get(format!("{base}/4.m4s")),
            (
                200,
                clear[first.start as usize..first.end as usize].to_vec()
            )
        );
        let (_, audio) = get(format!("{base}/1.m3u8"));
        assert!(
            String::from_utf8(audio)
                .unwrap()
                .contains("#EXT-X-MAP:URI=")
        );

        let e = rt.block_on(stream(&http, "3003")).unwrap_err();
        assert!(format!("{e:#}").contains("with DRM"), "{e:#}");
        let e = rt.block_on(stream(&http, "3002")).unwrap_err();
        assert_eq!(e.to_string(), MEMBERS);
        assert!(rt.block_on(stream(&http, "../x")).is_err());
        // Where it isn't shown: not offered.
        abroad.store(true, std::sync::atomic::Ordering::SeqCst);
        assert!(rt.block_on(find(&http, &want(Some(12)))).unwrap().is_none());
        let e = rt.block_on(stream(&http, "3001")).unwrap_err();
        assert_eq!(e.to_string(), NOT_HERE);
    }

    /// Made with ffmpeg as DASH has it (a video file and an audio file,
    /// each indexed), read and made HLS here, and played through the
    /// stream server by ffmpeg.
    #[test]
    #[ignore = "needs ffmpeg"]
    fn ffmpeg_plays_it() {
        if std::process::Command::new("ffmpeg")
            .arg("-version")
            .output()
            .is_err()
        {
            eprintln!("skipping: no ffmpeg");
            return;
        }
        let _net = crate::mock_http::mocked();
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                *BASE.lock().unwrap() = None;
            }
        }
        let _reset = Reset;
        let dir = tempfile::tempdir().unwrap();
        for (name, input, codec) in [
            (
                "v.mp4",
                "testsrc2=s=320x240:r=24:d=8",
                [
                    "-c:v",
                    "libx264",
                    "-preset",
                    "ultrafast",
                    "-pix_fmt",
                    "yuv420p",
                    "-g",
                    "48",
                ]
                .as_slice(),
            ),
            (
                "a.mp4",
                "sine=f=440:d=8",
                ["-c:a", "aac", "-b:a", "96k"].as_slice(),
            ),
        ] {
            assert!(
                std::process::Command::new("ffmpeg")
                    .args(["-v", "error", "-y", "-f", "lavfi", "-i", input])
                    .args(codec)
                    .args([
                        "-movflags",
                        "dash+global_sidx",
                        "-frag_duration",
                        "2000000",
                        "-f",
                        "mp4"
                    ])
                    .arg(dir.path().join(name))
                    .status()
                    .unwrap()
                    .success()
            );
        }
        let video = std::fs::read(dir.path().join("v.mp4")).unwrap();
        let audio = std::fs::read(dir.path().join("a.mp4")).unwrap();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let here = Arc::new(Mutex::new(String::new()));
        let at = here.clone();
        let server = rt.block_on(mock(move |req| {
            let me = at.lock().unwrap().clone();
            match req.target.split('?').next().unwrap() {
                "/intl/gateway/web/playurl" => reply(200, json!({"code": 0, "data": {"playurl": {
                    "video": [{"video_resource": {"url": format!("{me}/v.mp4"), "width": 320, "height": 240, "codecs": "avc1.640014", "bandwidth": 300000}}],
                    "audio_resource": [{"url": format!("{me}/a.mp4"), "codecs": "mp4a.40.2", "bandwidth": 96000}],
                }}})),
                "/intl/gateway/web/v2/subtitle" => reply(200, json!({"code": 0, "data": {}})),
                "/v.mp4" => ranged(&video, req),
                "/a.mp4" => ranged(&audio, req),
                other => Resp::html(404, &format!("no {other}")),
            }
        }));
        *here.lock().unwrap() = server.clone();
        *BASE.lock().unwrap() = Some(server);
        let http = reqwest::Client::new();
        let s = rt.block_on(stream(&http, "1")).unwrap();
        let local = rt
            .block_on(super::super::proxy::serve(&http, &s.master, None))
            .unwrap();
        // ffmpeg is run apart, so the server (on its own thread) answers.
        let out = std::process::Command::new("ffmpeg")
            .args([
                "-v", "error", "-i", &local, "-map", "0:v", "-map", "0:a", "-f", "framecrc", "-",
            ])
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let frames = text.lines().filter(|l| l.starts_with("0,")).count();
        let samples = text.lines().filter(|l| l.starts_with("1,")).count();
        // 8 seconds at 24 frames a second, and its audio.
        assert!(frames >= 180, "{frames} frames");
        assert!(samples > 100, "{samples} audio frames");
    }

    /// Bilibili TV itself (BILIBILI_QUERY: a show's name as it lists it):
    /// its free episodes found and the first's stream made; where it isn't
    /// shown, none offered.
    #[test]
    #[ignore = "network"]
    fn live_bilibili_tv() {
        let _net = crate::mock_http::real();
        struct Real;
        impl Drop for Real {
            fn drop(&mut self) {
                REAL.store(false, std::sync::atomic::Ordering::SeqCst);
            }
        }
        REAL.store(true, std::sync::atomic::Ordering::SeqCst);
        let _real = Real;
        let Ok(query) = std::env::var("BILIBILI_QUERY") else {
            println!("BILIBILI_QUERY not set");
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
                println!("{SITE}: {} free episodes", f.episodes.len());
                match rt.block_on(stream(&http, &f.episodes[0].url)) {
                    Ok(s) => println!(
                        "its stream: {} subtitles\n{}",
                        s.subtitles.len(),
                        super::super::proxy::made(&s.master).unwrap_or_default()
                    ),
                    Err(e) => println!("its stream: {e:#}"),
                }
            }
            Ok(None) => println!("{SITE}: none free here"),
            Err(e) => println!("{SITE}: {e:#}"),
        }
    }
}
