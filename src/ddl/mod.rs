//! Direct downloads from anime streaming sites (not torrents): a show found
//! there (by its AniList ID, or its names), its episodes listed, and an
//! episode's stream (HLS) and subtitle files fetched: the video at the best
//! resolution there is, the original audio, and each language's best
//! subtitles beside it (a fansub's ASS before the service's, ASS before
//! plain text). Asked as their own pages ask; a site that asks for a
//! browser check is left be.

pub mod anipm;
pub mod anizone;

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
/// can't be read).
pub(crate) async fn resolution(
    http: &reqwest::Client,
    s: &Stream,
    site: &'static str,
) -> Option<u32> {
    let session = Session::new(http, site);
    let master = url::Url::parse(&s.master).ok()?;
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

/// What resolves an episode on its site, and its stream.
pub async fn stream(http: &reqwest::Client, ep: &StreamEpisode) -> Result<Stream> {
    match ep.site {
        StreamSite::AniPm => anipm::stream(http, &ep.url, ep.episode).await,
        StreamSite::AniZone => anizone::stream(http, &ep.url).await,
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

/// The stream's best subtitles beside the video (in place of any the
/// playlist had for those languages): ASS as it is, WebVTT made ASS.
async fn write_subtitles(http: &reqwest::Client, s: &Stream, video: &Path) -> Result<()> {
    let Some(stem) = video.file_stem().map(|x| x.to_string_lossy().into_owned()) else {
        return Ok(());
    };
    let dir = video.parent().unwrap_or(Path::new("."));
    let had = crate::sidecar::find(video);
    for (lang, sub) in best_subtitles(&s.subtitles) {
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
                continue;
            }
            Err(e) => {
                tracing::info!("{}: {e:#}", sub.label);
                continue;
            }
        };
        let body = resp.text().await.unwrap_or_default();
        let ass = if sub.ass {
            body
        } else {
            let cues = crate::hls::vtt::cues(&body, 0.0);
            if cues.is_empty() {
                continue;
            }
            crate::hls::vtt::ass(&cues)
        };
        if ass.trim().is_empty() {
            continue;
        }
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
        }
    }
}
