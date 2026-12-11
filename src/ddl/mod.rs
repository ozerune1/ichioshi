//! Direct downloads from anime streaming sites (not torrents): a show found
//! there (by its AniList ID, or its names), its episodes listed, and an
//! episode's stream (HLS) and subtitle files fetched: the video at the best
//! resolution there is, the original audio, and each language's best
//! subtitles beside it (a fansub's ASS before the service's, ASS before
//! plain text). Asked as their own pages ask; a site that asks for a
//! browser check is left be.
//!
//! Official services (Pluto TV, Tubi, TVer, Niconico, Bilibili TV) are
//! streamed the same way, but only streamed: never downloaded, ads in the
//! stream left in, nothing with DRM.
//! Official YouTube channels' episodes play only in YouTube's own
//! embedded player (see `youtube`).

pub mod anipm;
pub mod anizone;
pub mod bilibili;
pub(crate) mod ja;
pub mod niconico;
pub mod pluto;
pub mod proxy;
pub mod tubi;
pub mod tver;
pub mod youtube;

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use anyhow::{Context, Result, bail};

use crate::sites::web::Session;
use crate::streams::{StreamEpisode, StreamSite};

/// A subtitle file an episode has.
#[derive(Clone, Debug, PartialEq)]
pub struct Sub {
    /// As the site says ("en", "eng", "es-419").
    pub language: String,
    /// "English [Group]", "English (CC)".
    pub label: String,
    pub url: String,
    /// ASS (styled, typeset), not WebVTT.
    pub ass: bool,
}

/// An episode's stream: its master playlist, what to send it with, and its
/// subtitle files.
#[derive(Clone, Debug, PartialEq)]
pub struct Stream {
    pub master: String,
    pub referer: Option<String>,
    pub subtitles: Vec<Sub>,
    /// Its audio's language (ISO 639-2), where the site says it (none:
    /// the original's, Japanese).
    pub language: Option<String>,
}

/// A show on a site: its episodes (each with what resolves it), and the
/// best resolution it has, when known.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub episodes: Vec<StreamEpisode>,
    pub resolution: Option<u32>,
}

/// The browser these sites are asked as (their own pages').
pub(crate) const AGENT: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like \
                                Gecko) Chrome/140.0 Safari/537.36";

/// A page's or an API's text; a browser check is said so (and not got past).
pub(crate) async fn text(
    http: &reqwest::Client,
    url: &str,
    referer: Option<&str>,
    site: &str,
) -> Result<(reqwest::StatusCode, String)> {
    let mut req = http
        .get(url)
        .header(reqwest::header::USER_AGENT, AGENT)
        .timeout(std::time::Duration::from_secs(30));
    if let Some(r) = referer {
        req = req.header(reqwest::header::REFERER, r);
    }
    let resp = req
        .send()
        .await
        .with_context(|| format!("couldn't reach {site}"))?;
    let status = resp.status();
    let challenged = resp.headers().contains_key("cf-mitigated");
    let body = resp.text().await.unwrap_or_default();
    if challenged || body.contains("Just a moment...") || body.contains("challenges.cloudflare.com")
    {
        bail!("{site} asks for a browser check");
    }
    Ok((status, body))
}

/// A stream's best resolution, as its master playlist says (none if it
/// can't be read). One its site set a cookie for is asked with it.
pub(crate) async fn resolution(
    http: &reqwest::Client,
    s: &Stream,
    site: &'static str,
) -> Option<u32> {
    let master = url::Url::parse(&s.master).ok()?;
    // A playlist made here (see `proxy::make`), or one its site gives only
    // with the cookie it set for the stream (see `proxy::cookie_for`).
    let text = if let Some(text) = proxy::made(&s.master) {
        Some(text)
    } else if let Some((_, cookie)) = proxy::cookie_for(&s.master) {
        let mut req = http
            .get(master.clone())
            .header(reqwest::header::USER_AGENT, AGENT)
            .header(reqwest::header::COOKIE, cookie)
            .timeout(std::time::Duration::from_secs(30));
        if let Some(r) = &s.referer {
            req = req.header(reqwest::header::REFERER, r);
        }
        Some(req.send().await.ok()?.text().await.ok()?)
    } else {
        None
    };
    if let Some(text) = text {
        return match crate::hls::m3u8::parse(&text, &master).ok()? {
            crate::hls::m3u8::Playlist::Master(m) => m
                .best_variant(None)?
                .resolution
                .map(|(w, h)| crate::ohentai::resolution(w, h)),
            crate::hls::m3u8::Playlist::Media(_) => None,
        };
    }
    let session = Session::new(http, site);
    crate::hls::resolution(&session, &master, s.referer.as_deref())
        .await
        .inspect_err(|e| tracing::info!("{site}: {e:#}"))
        .ok()
        .flatten()
}

/// How good a subtitle file is, for its language: full ASS from a fansub
/// first; then the service's ASS; then plain text; a closed-caption, SDH,
/// signs-only or dubtitle track after any full one.
fn sub_rank(s: &Sub) -> (bool, bool, bool) {
    let l = s.label.to_ascii_lowercase();
    let partial = ["(cc)", "sdh", "signs", "forced", "dubtitle", "songs only"]
        .iter()
        .any(|w| l.contains(w));
    // "[Group]": a fansub's (not Crunchyroll's or Netflix's own).
    let fansub = l.contains('[')
        && !["[cr", "[nf", "crunchyroll", "netflix", "amazon", "[amzn"]
            .iter()
            .any(|w| l.contains(w));
    (!partial, s.ass, fansub)
}

/// Each language's best subtitles (ISO 639-2, as the files beside a video
/// are named).
pub fn best_subtitles(subs: &[Sub]) -> Vec<(String, Sub)> {
    let mut out: Vec<(String, Sub)> = Vec::new();
    for s in subs {
        let lang = crate::remux::normalize_language(&s.language);
        if lang == "und" {
            continue;
        }
        match out.iter_mut().find(|(l, _)| *l == lang) {
            Some((_, best)) if sub_rank(s) > sub_rank(best) => *best = s.clone(),
            Some(_) => {}
            None => out.push((lang, s.clone())),
        }
    }
    out
}

/// Whether a playlist's keys are DRM's (FairPlay, Widevine, PlayReady),
/// not plain AES-128.
pub(crate) fn drm(playlist: &str) -> bool {
    playlist.lines().any(|l| {
        let l = l.trim();
        if !(l.starts_with("#EXT-X-KEY") || l.starts_with("#EXT-X-SESSION-KEY")) {
            return false;
        }
        let u = l.to_ascii_lowercase();
        u.contains("method=sample-aes")
            || u.contains("method=iso-23001-7")
            || u.contains("com.apple.streamingkeydelivery")
            || u.contains("com.widevine")
            || u.contains("edef8ba9-79d6-4ace-a3c8-27dcd51d21ed")
            || u.contains("playready")
            || u.contains("9a04f079-9840-4286-ab92-e65be0885f95")
    })
}

/// What resolves an episode on its site, and its stream.
pub async fn stream(http: &reqwest::Client, ep: &StreamEpisode) -> Result<Stream> {
    match ep.site {
        StreamSite::AniPm => anipm::stream(http, &ep.url, ep.episode).await,
        StreamSite::AniZone => anizone::stream(http, &ep.url).await,
        StreamSite::PlutoTv => pluto::stream(http, &ep.url).await,
        StreamSite::Tubi => tubi::stream(http, &ep.url).await,
        StreamSite::TVer => tver::stream(http, &ep.url).await,
        StreamSite::Niconico => niconico::stream(http, &ep.url).await,
        StreamSite::BilibiliTv => bilibili::stream(http, &ep.url).await,
        StreamSite::YouTube => bail!("YouTube's videos play only in its own player"),
        other => bail!("{} isn't a direct-download site", other.name()),
    }
}

/// Download an episode: its video into `<stem>.mp4` (or `.ts`), its best
/// subtitles beside it as `<stem>.<language>.ass`.
pub async fn download(
    http: &reqwest::Client,
    ep: &StreamEpisode,
    stem: &Path,
    cancel: &AtomicBool,
    progress: impl FnMut(u64, Option<u64>) + Send,
) -> Result<PathBuf> {
    if ep.site.stream_only() {
        bail!("{} is streamed, not downloaded", ep.site.name());
    }
    let s = stream(http, ep).await?;
    let session = Session::new(http, ep.site.name());
    let master = url::Url::parse(&s.master).context("the stream's address isn't one")?;
    let file = crate::hls::download_with(
        &session,
        &master,
        s.referer.as_deref(),
        crate::hls::AudioPick::Original,
        stem,
        cancel,
        progress,
    )
    .await?;
    if let Err(e) = write_subtitles(http, &s, &file).await {
        tracing::warn!("{}: subtitles: {e:#}", ep.site.name());
    }
    Ok(file)
}

/// A subtitle file's text, as ASS (WebVTT made ASS); none if it can't be
/// had.
async fn subtitle_ass(http: &reqwest::Client, s: &Stream, sub: &Sub) -> Option<String> {
    let mut req = http
        .get(&sub.url)
        .header(reqwest::header::USER_AGENT, AGENT)
        .timeout(std::time::Duration::from_secs(60));
    if let Some(r) = &s.referer {
        req = req.header(reqwest::header::REFERER, r);
    }
    let resp = match req.send().await {
        Ok(r) if r.status().is_success() => r,
        Ok(r) => {
            tracing::info!("{}: HTTP {}", sub.label, r.status());
            return None;
        }
        Err(e) => {
            tracing::info!("{}: {e:#}", sub.label);
            return None;
        }
    };
    let body = resp.text().await.unwrap_or_default();
    let ass = if sub.ass {
        body
    } else {
        let cues = json_cues(&body).unwrap_or_else(|| crate::hls::vtt::cues(&body, 0.0));
        if cues.is_empty() {
            return None;
        }
        crate::hls::vtt::ass(&cues)
    };
    (!ass.trim().is_empty()).then_some(ass)
}

/// Subtitles written as a JSON list of cues (Bilibili TV's: `body`, each
/// with `from` and `to` in seconds and its `content`).
fn json_cues(text: &str) -> Option<Vec<crate::hls::vtt::Cue>> {
    let v: serde_json::Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()?;
    let cues: Vec<crate::hls::vtt::Cue> = (v["body"].as_array()?.iter())
        .filter_map(|c| {
            let (start, end) = (c["from"].as_f64()?, c["to"].as_f64()?);
            // Its lines as ASS's (plain text: no override braces).
            let text = (c["content"].as_str()?.lines())
                .map(|l| l.trim().replace('{', "(").replace('}', ")"))
                .filter(|l| !l.is_empty())
                .collect::<Vec<_>>()
                .join("\\N");
            (end > start && !text.is_empty()).then_some(crate::hls::vtt::Cue { start, end, text })
        })
        .collect();
    (!cues.is_empty()).then_some(cues)
}

/// The stream's best subtitles beside the video (in place of any the
/// playlist had for those languages): ASS as it is, WebVTT made ASS.
async fn write_subtitles(http: &reqwest::Client, s: &Stream, video: &Path) -> Result<()> {
    let Some(stem) = video.file_stem().map(|x| x.to_string_lossy().into_owned()) else {
        return Ok(());
    };
    let dir = video.parent().unwrap_or(Path::new("."));
    let had = crate::sidecar::find(video);
    for (lang, sub) in best_subtitles(&s.subtitles) {
        let Some(ass) = subtitle_ass(http, s, &sub).await else {
            continue;
        };
        // The playlist's own for this language goes.
        for (l, path) in &had {
            if *l == lang {
                let _ = tokio::fs::remove_file(path).await;
            }
        }
        let path = dir.join(format!("{stem}.{lang}.ass"));
        tokio::fs::write(&path, ass)
            .await
            .with_context(|| format!("couldn't write {}", path.display()))?;
    }
    Ok(())
}

/// An episode played without saving it: the address the player plays
/// (this computer's stream server), its subtitle files (each language's
/// best, as ASS: `<dir>/episode.<language>.ass`), the site it's from, and
/// its audio's language (ISO 639-2). From a site that plays it only in
/// its own player ([`StreamSite::embedded`]): the address is that
/// player's page (shown in a web view; where it starts: `?start=`
/// seconds), and `page` the site's own page for it.
#[derive(Clone, Debug)]
pub struct Playable {
    pub url: String,
    pub subs: Vec<(String, PathBuf)>,
    pub site: StreamSite,
    pub audio: String,
    pub page: Option<String>,
}

impl Playable {
    /// What the app says as it starts: where it's from ("Streaming from
    /// Pluto TV, free with its ads (English audio)").
    pub fn note(&self) -> String {
        if self.site.embedded() {
            return format!(
                "Playing in {}'s own player, free with its ads",
                self.site.name()
            );
        }
        let mut note = format!("Streaming from {}", self.site.name());
        if self.site.ads_in_stream() {
            note.push_str(", free with its ads");
        } else if self.site.official() {
            note.push_str(", free");
        }
        if self.audio != "jpn" && self.audio != "und" {
            note.push_str(&format!(
                " ({} audio)",
                crate::remux::language_name(&self.audio)
            ));
        }
        note
    }
}

/// Where a show's episodes are on the sites (by AniList ID): AniZone's,
/// then ani.pm's, then the official services' (Pluto TV's, Tubi's,
/// TVer's, Niconico's, Bilibili TV's, YouTube's); kept a while.
type Kept = Vec<(u64, std::time::Instant, Vec<StreamEpisode>)>;
static FOUND: std::sync::Mutex<Kept> = std::sync::Mutex::new(Vec::new());

/// A show's episodes on the sites (AniZone's, then ani.pm's, then Pluto
/// TV's, then Tubi's, then TVer's (in Japan), then Niconico's (mostly in
/// Japan), then Bilibili TV's (where it's shown), then the YouTube
/// channels', where you are as Pluto's session says: see `youtube`).
pub async fn episodes(
    http: &reqwest::Client,
    anilist: u64,
    want: &anizone::Wanted,
) -> Result<Vec<StreamEpisode>> {
    {
        let kept = FOUND.lock().unwrap();
        if let Some((_, _, eps)) = kept
            .iter()
            .find(|(a, at, _)| *a == anilist && at.elapsed().as_secs() < 1800)
        {
            return Ok(eps.clone());
        }
    }
    let official = async {
        let found = pluto::find(http, want).await;
        if !youtube::available() || want.format.as_deref() == Some("MOVIE") {
            return (found, Ok(None));
        }
        let country = pluto::country(http).await;
        (found, youtube::find(http, want, country.as_deref()).await)
    };
    let (zone, pm, (pluto, youtube), tubi, tver, niconico, bilibili) = tokio::join!(
        anizone::find(http, want),
        anipm::find(http, anilist, &want.title),
        official,
        tubi::find(http, want),
        tver::find(http, want),
        niconico::find(http, want),
        bilibili::find(http, want)
    );
    let mut out = Vec::new();
    let mut failed = Vec::new();
    for found in [zone, pm, pluto, tubi, tver, niconico, bilibili, youtube] {
        match found {
            Ok(Some(f)) => out.extend(f.episodes),
            Ok(None) => {}
            Err(e) => failed.push(format!("{e:#}")),
        }
    }
    if out.is_empty() && !failed.is_empty() {
        bail!("{}", failed.join("; "));
    }
    let mut kept = FOUND.lock().unwrap();
    kept.retain(|(a, _, _)| *a != anilist);
    kept.push((anilist, std::time::Instant::now(), out.clone()));
    Ok(out)
}

/// The last episode the sites have of a show, as last found.
pub fn episodes_known(anilist: u64) -> Option<u32> {
    let kept = FOUND.lock().unwrap();
    let (_, _, eps) = kept.iter().find(|(a, _, _)| *a == anilist)?;
    eps.iter().map(|e| e.episode).max()
}

/// An episode to play without saving it: from the best site that has it
/// (the next if one can't give it; the official services first, or
/// last; of those, one played in its own player last, and only if
/// `embedded`: not in a watch party), through this computer's stream
/// server, its subtitles in `dir`. Quality comes before being official: a
/// site whose clear streams are low resolution (Tubi's, 480p) plays only
/// if no site after it has a better one.
pub async fn playable(
    http: &reqwest::Client,
    anilist: u64,
    want: &anizone::Wanted,
    episode: u32,
    dir: &Path,
    official_first: bool,
    embedded: bool,
) -> Result<Playable> {
    let all = episodes(http, anilist, want).await?;
    let mut these: Vec<&StreamEpisode> = all.iter().filter(|e| e.episode == episode).collect();
    these.sort_by_key(|e| (e.site.official() != official_first, e.site.embedded()));
    let mut failed = Vec::new();
    // A low-resolution site's stream, kept until a better one is found
    // after it (its resolution as its playlist says).
    let mut low: Option<(&StreamEpisode, Stream, u32)> = None;
    for ep in these {
        if ep.site.embedded() {
            if !embedded {
                failed.push(format!(
                    "{}: its own player can't be part of a watch party",
                    ep.site.name()
                ));
                continue;
            }
            // (Its resolution isn't known: taken to be better.)
            let title = format!("{} – Episode {episode}", want.title);
            let html = youtube::player_page(&ep.url, &title)?;
            return Ok(Playable {
                url: proxy::serve_page(http, html).await?,
                subs: Vec::new(),
                site: ep.site,
                audio: "und".to_owned(),
                page: Some(ep.site.page(ep)),
            });
        }
        let s = match stream(http, ep).await {
            Ok(s) => s,
            Err(e) => {
                failed.push(format!("{}: {e:#}", ep.site.name()));
                continue;
            }
        };
        if let Some(cap) = ep.site.low_resolution() {
            if low.is_none() {
                let height = resolution(http, &s, ep.site.name()).await.unwrap_or(cap);
                low = Some((ep, s, height));
            }
            continue;
        }
        if let Some((_, _, height)) = &low
            && resolution(http, &s, ep.site.name())
                .await
                .is_some_and(|h| h <= *height)
        {
            // No better: the low one (it came first) unless one after is.
            continue;
        }
        return served(http, ep, &s, dir).await;
    }
    if let Some((ep, s, _)) = low {
        return served(http, ep, &s, dir).await;
    }
    if failed.is_empty() {
        bail!("no direct-download site has episode {episode}");
    }
    bail!("{}", failed.join("; "))
}

/// An episode's stream, through this computer's stream server, its best
/// subtitles in `dir`.
async fn served(
    http: &reqwest::Client,
    ep: &StreamEpisode,
    s: &Stream,
    dir: &Path,
) -> Result<Playable> {
    let url = proxy::serve(http, &s.master, s.referer.as_deref()).await?;
    let _ = tokio::fs::remove_dir_all(dir).await;
    tokio::fs::create_dir_all(dir)
        .await
        .with_context(|| format!("couldn't make {}", dir.display()))?;
    let mut subs = Vec::new();
    for (lang, sub) in best_subtitles(&s.subtitles) {
        if let Some(ass) = subtitle_ass(http, s, &sub).await {
            let path = dir.join(format!("episode.{lang}.ass"));
            if tokio::fs::write(&path, ass).await.is_ok() {
                subs.push((lang, path));
            }
        }
    }
    Ok(Playable {
        url,
        subs,
        site: ep.site,
        audio: s.language.clone().unwrap_or_else(|| "jpn".to_owned()),
        page: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_each_languages_best_subtitles() {
        let sub = |language: &str, label: &str, ass: bool| Sub {
            language: language.into(),
            label: label.into(),
            url: format!("https://x/{label}"),
            ass,
        };
        let best = best_subtitles(&[
            sub("en", "English", false),
            sub("en", "English [CR - Group]", true),
            sub("en", "English [Fansub]", true),
            sub("en", "English (CC)", true),
            sub("es-419", "Spanish (Latin America)", false),
            sub("es", "Spanish (European)", true),
            sub("", "Unknown", true),
        ]);
        let got: Vec<(&str, &str)> = best
            .iter()
            .map(|(l, s)| (l.as_str(), s.label.as_str()))
            .collect();
        assert_eq!(
            got,
            [("eng", "English [Fansub]"), ("spa", "Spanish (European)")]
        );
    }

    #[test]
    fn reads_json_subtitles() {
        let cues = json_cues(
            r#"{"font_size":0.4,"body":[{"from":1.5,"to":3.0,"content":"Lamps on\n{the} street"},{"from":4.0,"to":4.0,"content":"x"},{"from":5.0,"to":6.0,"content":" "}]}"#,
        )
        .unwrap();
        assert_eq!(
            cues,
            [crate::hls::vtt::Cue {
                start: 1.5,
                end: 3.0,
                text: "Lamps on\\N(the) street".into()
            }]
        );
        assert!(json_cues("WEBVTT\n\n00:01.000 --> 00:02.000\nhi").is_none());
        assert!(json_cues("{\"body\": []}").is_none());
    }

    #[test]
    fn tells_drm_from_plain_aes() {
        assert!(!drm(
            "#EXTM3U\n#EXT-X-KEY:METHOD=AES-128,URI=\"k.key\",IV=0x01\n#EXTINF:5,\na.ts\n#EXT-X-KEY:METHOD=NONE\n"
        ));
        assert!(drm(
            "#EXTM3U\n#EXT-X-KEY:METHOD=SAMPLE-AES,URI=\"skd://x\",KEYFORMAT=\"com.apple.streamingkeydelivery\"\n"
        ));
        assert!(drm(
            "#EXTM3U\n#EXT-X-KEY:METHOD=SAMPLE-AES-CTR,URI=\"data:x\",KEYFORMAT=\"urn:uuid:edef8ba9-79d6-4ace-a3c8-27dcd51d21ed\"\n"
        ));
        assert!(drm(
            "#EXTM3U\n#EXT-X-SESSION-KEY:METHOD=SAMPLE-AES,KEYFORMAT=\"com.microsoft.playready\"\n"
        ));
    }

    /// An episode both AniZone and Pluto TV have: Pluto's first (the
    /// official service), or last when the player's settings say so; its
    /// note says where it's from and that it has its ads. Pluto's is never
    /// downloaded.
    /// Quality before being official: Tubi's 480p plays only if nothing
    /// after it is better, even with the official services first. A
    /// better stream from AniZone wins; one no better (as good, or worse)
    /// doesn't, and Tubi's plays.
    #[test]
    fn tubis_low_resolution_never_wins_over_a_better_stream() {
        let _net = crate::mock_http::mocked();
        use crate::mock_http::{Resp, mock, reply};
        use serde_json::json;
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                *anizone::BASE.lock().unwrap() = None;
                *tubi::BASE.lock().unwrap() = None;
                *anipm::BASES.lock().unwrap() = None;
            }
        }
        let _reset = Reset;
        let rt = tokio::runtime::Runtime::new().unwrap();
        let here = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
        let at = here.clone();
        // AniZone's stream's resolution, as its playlist says.
        let anizone_res = std::sync::Arc::new(std::sync::Mutex::new("1920x1080".to_owned()));
        let res = anizone_res.clone();
        let server = rt.block_on(mock(move |req| {
            let me = at.lock().unwrap().clone();
            let path = req.target.split('?').next().unwrap();
            let q = req.query();
            match path {
                // AniZone.
                "/anime" => Resp::html(
                    200,
                    "<div x-data=\"{ items: JSON.parse('[{\\u0022slug\\u0022:\\u0022lamp1\\u0022,\\u0022main_title\\u0022:\\u0022Lamp Street\\u0022,\\u0022type\\u0022:\\u0022TV Series\\u0022,\\u0022start_year\\u0022:2031,\\u0022episode_count\\u0022:2}]') }\">",
                ),
                "/anime/lamp1/1" | "/anime/lamp1/2" => Resp::html(
                    200,
                    &format!(
                        "<div x-data=\"vidstackPlayer(JSON.parse('{{\\u0022src\\u0022:\\u0022{me}/az/master.m3u8\\u0022}}'))\">"
                    ),
                ),
                "/az/master.m3u8" => Resp::html(
                    200,
                    &format!(
                        "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=900000,RESOLUTION={}\nv.m3u8\n",
                        res.lock().unwrap()
                    ),
                ),
                // Tubi.
                "/device/anonymous/signing_key" => {
                    reply(200, json!({"id": "k", "key": "c2VjcmV0"}))
                }
                "/device/anonymous/token" => {
                    reply(200, json!({"access_token": "tok-t", "expires_in": 3600}))
                }
                "/api/v3/search" => reply(
                    200,
                    json!({
                        "containers": [{"items": ["0700"]}],
                        "contents": {"0700": {"id": "0700", "type": "s", "title": "Lamp Street", "year": 2031, "tags": ["Anime"]}}
                    }),
                ),
                "/api/v3/series/700/episodes" => {
                    reply(200, json!({"episodes_by_season": [{"season": 1}]}))
                }
                "/api/v3/content" if q["content_id"] == "700" => reply(
                    200,
                    json!({"children": [{"children": [
                        {"id": "7001", "episode_number": 1},
                        {"id": "7002", "episode_number": 2},
                    ]}]}),
                ),
                "/api/v3/content" => reply(
                    200,
                    json!({"video_resources": [{"type": "hlsv3", "resolution": "VIDEO_RESOLUTION_480P", "manifest": {"url": format!("{me}/tubi/{}.m3u8", q["content_id"])}}]}),
                ),
                "/tubi/7002.m3u8" => Resp::html(
                    200,
                    "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=900000,RESOLUTION=854x480\nv.m3u8\n",
                ),
                other => Resp::html(404, &format!("no {other}")),
            }
        }));
        *here.lock().unwrap() = server.clone();
        *anizone::BASE.lock().unwrap() = Some(server.clone());
        *tubi::BASE.lock().unwrap() = Some(server.clone());
        // (ani.pm: not there; Pluto TV: not reached.)
        *anipm::BASES.lock().unwrap() = Some((server.clone(), server.clone()));
        let http = reqwest::Client::new();
        let want = anizone::Wanted {
            names: vec!["Lamp Street".into()],
            year: Some(2031),
            format: Some("TV".into()),
            episodes: Some(2),
            title: "Lamp Street".into(),
        };
        let dir = tempfile::tempdir().unwrap();
        let play = |anilist: u64, first: bool| {
            rt.block_on(playable(&http, anilist, &want, 2, dir.path(), first, true))
                .unwrap()
        };
        // Both there; the official services first: AniZone's 1080p wins.
        let all = rt.block_on(episodes(&http, 990_101, &want)).unwrap();
        assert!(all.iter().any(|e| e.site == StreamSite::Tubi));
        assert!(all.iter().any(|e| e.site == StreamSite::AniZone));
        assert_eq!(play(990_101, true).site, StreamSite::AniZone);
        assert_eq!(play(990_101, false).site, StreamSite::AniZone);
        // AniZone's no better (as good, then worse): Tubi's, which is
        // official, with its note.
        *anizone_res.lock().unwrap() = "854x480".into();
        let p = play(990_101, true);
        assert_eq!(p.site, StreamSite::Tubi);
        assert_eq!(p.note(), "Streaming from Tubi, free");
        *anizone_res.lock().unwrap() = "640x360".into();
        assert_eq!(play(990_101, true).site, StreamSite::Tubi);
    }

    #[test]
    fn official_services_first_or_last_and_never_downloaded() {
        let _net = crate::mock_http::mocked();
        use crate::mock_http::{Resp, mock, reply};
        use serde_json::json;
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                *anizone::BASE.lock().unwrap() = None;
                *pluto::BASE.lock().unwrap() = None;
                *anipm::BASES.lock().unwrap() = None;
            }
        }
        let _reset = Reset;
        let rt = tokio::runtime::Runtime::new().unwrap();
        let here = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
        let at = here.clone();
        let server = rt.block_on(mock(move |req| {
            let me = at.lock().unwrap().clone();
            let path = req.target.split('?').next().unwrap();
            let master = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=900000,RESOLUTION=1280x720\nv.m3u8\n";
            match path {
                // AniZone.
                "/anime" => Resp::html(
                    200,
                    "<div x-data=\"{ items: JSON.parse('[{\\u0022slug\\u0022:\\u0022lamp1\\u0022,\\u0022main_title\\u0022:\\u0022Lamp Street\\u0022,\\u0022type\\u0022:\\u0022TV Series\\u0022,\\u0022start_year\\u0022:2031,\\u0022episode_count\\u0022:2}]') }\">",
                ),
                "/anime/lamp1/1" | "/anime/lamp1/2" => Resp::html(
                    200,
                    &format!(
                        "<div x-data=\"vidstackPlayer(JSON.parse('{{\\u0022src\\u0022:\\u0022{me}/az/master.m3u8\\u0022}}'))\">"
                    ),
                ),
                "/az/master.m3u8" => Resp::html(200, master),
                // Pluto TV.
                "/v4/start" => reply(
                    200,
                    json!({
                        "servers": {"vod": me, "search": me, "stitcher": me},
                        "stitcherParams": "sid=s-1",
                        "sessionToken": "tok-9",
                    }),
                ),
                "/v1/search" => reply(
                    200,
                    json!({"data": [{"id": "lamp", "name": "Lamp Street", "type": "series"}]}),
                ),
                "/v4/vod/series/lamp/seasons" => reply(
                    200,
                    json!({"genre": "Anime", "seasons": [{"number": 1, "episodes": [
                        {"number": 1, "season": 1, "slug": "a-2031-1-1", "stitched": {"path": "/stitch/hls/episode/p1/master.m3u8"}},
                        {"number": 2, "season": 1, "slug": "b-2031-1-2", "stitched": {"path": "/stitch/hls/episode/p2/master.m3u8"}},
                    ]}]}),
                ),
                "/v2/stitch/hls/episode/p2/master.m3u8" => Resp::html(
                    200,
                    "#EXTM3U\n#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",LANGUAGE=\"en\",NAME=\"English\",DEFAULT=YES,URI=\"a.m3u8\"\n\
                     #EXT-X-STREAM-INF:BANDWIDTH=900000,AUDIO=\"a\"\nv.m3u8\n",
                ),
                other => Resp::html(404, &format!("no {other}")),
            }
        }));
        *here.lock().unwrap() = server.clone();
        *anizone::BASE.lock().unwrap() = Some(server.clone());
        *pluto::BASE.lock().unwrap() = Some(server.clone());
        // (ani.pm: not there.)
        *anipm::BASES.lock().unwrap() = Some((server.clone(), server.clone()));
        let http = reqwest::Client::new();
        let want = anizone::Wanted {
            names: vec!["Lamp Street".into()],
            year: Some(2031),
            format: Some("TV".into()),
            episodes: Some(2),
            title: "Lamp Street".into(),
        };
        let dir = tempfile::tempdir().unwrap();
        let play = |first: bool| {
            rt.block_on(playable(&http, 990_031, &want, 2, dir.path(), first, true))
                .unwrap()
        };
        let p = play(true);
        assert_eq!(p.site, StreamSite::PlutoTv);
        assert!(p.url.starts_with("http://127.0.0.1:"));
        assert_eq!(p.audio, "eng");
        assert_eq!(
            p.note(),
            "Streaming from Pluto TV, free with its ads (English audio)"
        );
        let p = play(false);
        assert_eq!(p.site, StreamSite::AniZone);
        assert_eq!(
            (p.audio.as_str(), p.note().as_str()),
            ("jpn", "Streaming from AniZone")
        );
        // Pluto's: streamed only.
        let all = rt.block_on(episodes(&http, 990_031, &want)).unwrap();
        let pluto = all
            .iter()
            .find(|e| e.site == StreamSite::PlutoTv)
            .expect("Pluto's too");
        let cancel = AtomicBool::new(false);
        let e = rt
            .block_on(download(
                &http,
                pluto,
                &dir.path().join("x"),
                &cancel,
                |_, _| {},
            ))
            .unwrap_err();
        assert!(
            format!("{e:#}").contains("streamed, not downloaded"),
            "{e:#}"
        );
    }

    /// An episode only an official YouTube channel has (where you are as
    /// Pluto TV's session says): its player's page, served here, YouTube's
    /// own page beside it; not in a watch party; never downloaded.
    #[test]
    fn youtube_plays_in_its_own_player_never_in_a_party() {
        let _net = crate::mock_http::mocked();
        use crate::mock_http::{Resp, mock, reply};
        use serde_json::json;
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                *anizone::BASE.lock().unwrap() = None;
                *pluto::BASE.lock().unwrap() = None;
                *anipm::BASES.lock().unwrap() = None;
                *youtube::BASE.lock().unwrap() = None;
                youtube::forget_playlists();
            }
        }
        let _reset = Reset;
        let rt = tokio::runtime::Runtime::new().unwrap();
        let here = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
        let at = here.clone();
        let statuses = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let asked = statuses.clone();
        let server = rt.block_on(mock(move |req| {
            let me = at.lock().unwrap().clone();
            let path = req.target.split('?').next().unwrap();
            let q = req.query();
            match path {
                // AniZone and Pluto TV: not there.
                "/anime" => Resp::html(200, "<div x-data=\"{ items: JSON.parse('[]') }\">"),
                "/v4/start" => reply(
                    200,
                    json!({
                        "servers": {"vod": me, "search": me, "stitcher": me},
                        "stitcherParams": "sid=s-1",
                        "sessionToken": "tok-9",
                        "session": {"countryCode": "GB"},
                    }),
                ),
                "/v1/search" => reply(200, json!({"data": []})),
                // YouTube's Data API.
                "/playlists" => match q["channelId"].as_str() {
                    "UCGbshtvS9t-8CW11W7TooQg" => reply(
                        200,
                        json!({"items": [
                            {"id": "PLnight", "snippet": {"title": "[2031 Oct] Night Tide [English Sub]"}},
                        ]}),
                    ),
                    _ => reply(200, json!({"items": []})),
                },
                "/playlistItems" => reply(
                    200,
                    json!({"items": [
                        {"snippet": {"title": "《Night Tide》 - Episode 01 [English Sub]", "resourceId": {"videoId": "ccccccccc01"}}},
                    ]}),
                ),
                "/videos" => {
                    asked.lock().unwrap().push(q["id"].clone());
                    reply(
                        200,
                        json!({"items": [{"id": "ccccccccc01",
                            "status": {"embeddable": true, "privacyStatus": "public"},
                            "contentDetails": {"regionRestriction": {"allowed": ["GB", "IE"]}}}]}),
                    )
                }
                other => Resp::html(404, &format!("no {other}")),
            }
        }));
        *here.lock().unwrap() = server.clone();
        *anizone::BASE.lock().unwrap() = Some(server.clone());
        *pluto::BASE.lock().unwrap() = Some(server.clone());
        *anipm::BASES.lock().unwrap() = Some((server.clone(), server.clone()));
        *youtube::BASE.lock().unwrap() = Some(server.clone());
        youtube::forget_playlists();
        let http = reqwest::Client::new();
        let want = anizone::Wanted {
            names: vec!["Night Tide".into()],
            year: Some(2031),
            format: Some("TV".into()),
            episodes: Some(12),
            title: "Night Tide".into(),
        };
        let dir = tempfile::tempdir().unwrap();
        let p = rt
            .block_on(playable(&http, 990_032, &want, 1, dir.path(), true, true))
            .unwrap();
        assert_eq!(p.site, StreamSite::YouTube);
        assert!(p.url.ends_with("/player.html"), "{}", p.url);
        assert_eq!(
            p.page.as_deref(),
            Some("https://www.youtube.com/watch?v=ccccccccc01")
        );
        assert!(p.subs.is_empty());
        assert_eq!(
            p.note(),
            "Playing in YouTube's own player, free with its ads"
        );
        let page = rt.block_on(async {
            reqwest::get(format!("{}?start=60", p.url))
                .await
                .unwrap()
                .text()
                .await
                .unwrap()
        });
        assert!(page.contains("var video = \"ccccccccc01\";"), "{page}");
        assert!(page.contains("<title>Night Tide – Episode 1</title>"));
        // (Its status asked once: it plays only in GB and IE, where
        // Pluto TV's session says you are.)
        assert_eq!(*statuses.lock().unwrap(), ["ccccccccc01"]);
        // In a watch party: not YouTube's.
        let e = rt
            .block_on(playable(&http, 990_032, &want, 1, dir.path(), true, false))
            .unwrap_err();
        assert!(format!("{e:#}").contains("watch party"), "{e:#}");
        // Never downloaded.
        let all = rt.block_on(episodes(&http, 990_032, &want)).unwrap();
        let yt = all
            .iter()
            .find(|e| e.site == StreamSite::YouTube)
            .expect("YouTube's");
        let cancel = AtomicBool::new(false);
        let e = rt
            .block_on(download(
                &http,
                yt,
                &dir.path().join("x"),
                &cancel,
                |_, _| {},
            ))
            .unwrap_err();
        assert!(
            format!("{e:#}").contains("streamed, not downloaded"),
            "{e:#}"
        );
    }

    /// The real sites: a show found, its episodes listed, an episode's
    /// stream and subtitles resolved (its playlists read, no video).
    #[test]
    #[ignore = "network"]
    fn live_sites() {
        let _net = crate::mock_http::real();
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                *anipm::BASES.lock().unwrap() = None;
                *anizone::BASE.lock().unwrap() = None;
            }
        }
        *anipm::BASES.lock().unwrap() =
            Some(("https://ani.pm".into(), "https://embed.settlar.io".into()));
        *anizone::BASE.lock().unwrap() = Some("https://anizone.to".into());
        let _reset = Reset;
        let rt = tokio::runtime::Runtime::new().unwrap();
        let http = reqwest::Client::new();
        // (The live tests' show: AniList 154587, 28 episodes, 2023.)
        let pm = rt
            .block_on(anipm::find(&http, 154587, "Test"))
            .unwrap()
            .expect("on ani.pm");
        println!(
            "ani.pm: {} episodes, {:?}p",
            pm.episodes.len(),
            pm.resolution
        );
        assert!(pm.episodes.len() >= 28 && pm.resolution >= Some(720));
        // Its names as AniList has them.
        let media = rt
            .block_on(crate::browse::by_ids(&http, &[154587]))
            .unwrap()
            .pop()
            .expect("on AniList");
        let want = anizone::Wanted {
            names: media.english.iter().chain(&media.romaji).cloned().collect(),
            year: media.year,
            format: media.format.clone(),
            episodes: media.episodes,
            title: "Test".into(),
        };
        let az = rt
            .block_on(anizone::find(&http, &want))
            .unwrap()
            .expect("on AniZone");
        println!(
            "AniZone: {} episodes, {:?}p",
            az.episodes.len(),
            az.resolution
        );
        assert_eq!(az.episodes.len(), 28);
        assert!(az.resolution >= Some(720));
        for ep in [&pm.episodes[0], &az.episodes[0]] {
            let s = rt.block_on(stream(&http, ep)).unwrap();
            let session = Session::new(&http, ep.site.name());
            let master = url::Url::parse(&s.master).unwrap();
            let res = rt
                .block_on(crate::hls::resolution(
                    &session,
                    &master,
                    s.referer.as_deref(),
                ))
                .unwrap();
            let best = best_subtitles(&s.subtitles);
            println!(
                "{}: {:?}p; English: {:?}",
                ep.site.name(),
                res,
                best.iter().find(|(l, _)| l == "eng").map(|(_, s)| &s.label)
            );
            assert!(res >= Some(720));
            assert!(best.iter().any(|(l, _)| l == "eng"), "English subtitles");
            // Through the stream server: one choice, its addresses its own
            // (playlists only read; no video).
            let local = rt
                .block_on(proxy::serve(&http, &s.master, s.referer.as_deref()))
                .unwrap();
            let get = |u: &str| {
                rt.block_on(async { reqwest::get(u).await.unwrap().text().await.unwrap() })
            };
            let master = get(&local);
            let root = local.split('/').take(3).collect::<Vec<_>>().join("/");
            let lists: Vec<&str> = master
                .lines()
                .filter(|l| !l.starts_with('#') && !l.is_empty())
                .collect();
            assert_eq!(lists.len(), 1, "{master}");
            assert!(master.matches("TYPE=AUDIO").count() <= 1, "{master}");
            assert!(!master.contains("SUBTITLES"), "{master}");
            let media = get(&format!("{root}{}", lists[0]));
            let segments: Vec<&str> = media
                .lines()
                .filter(|l| !l.starts_with('#') && !l.is_empty())
                .collect();
            println!(
                "{}: through here, {} segments{}",
                ep.site.name(),
                segments.len(),
                if master.contains("TYPE=AUDIO") {
                    ", the audio apart"
                } else {
                    ""
                }
            );
            assert!(
                segments.len() > 10 && segments.iter().all(|l| l.starts_with('/')),
                "{media}"
            );
        }
    }
}
