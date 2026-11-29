//! ani.pm: episodes by the show's AniList ID; an episode's stream through
//! its player (settlar.io): HLS up to 1080p, the original audio, subtitles
//! apart (a fansub's ASS where it has one, Crunchyroll's, plain WebVTT).
//! Its "playback bootstrap" lists what episodes there are; a "session" for
//! one gives the player's token, the token the stream and its subtitles.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use serde_json::Value;

use super::{Found, Stream, Sub, text};
use crate::streams::{StreamEpisode, StreamSite};

/// Stand-ins for the site and its player, for tests.
#[cfg_attr(not(test), allow(dead_code))]
pub static BASES: Mutex<Option<(String, String)>> = Mutex::new(None);

fn bases() -> (String, String) {
    #[cfg(test)]
    {
        if let Some(b) = BASES.lock().unwrap().clone() {
            return b;
        }
        return ("http://127.0.0.1:9".into(), "http://127.0.0.1:9".into());
    }
    #[allow(unreachable_code)]
    ("https://ani.pm".into(), "https://embed.settlar.io".into())
}

const SITE: &str = "ani.pm";

async fn json(http: &reqwest::Client, url: &str, referer: &str) -> Result<Option<Value>> {
    let (status, body) = text(http, url, Some(referer), SITE).await?;
    if status == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    if !status.is_success() {
        bail!("{SITE} answered {status}");
    }
    Ok(Some(
        serde_json::from_str(&body).context("ani.pm's answer isn't JSON")?,
    ))
}

/// An episode's "playback bootstrap": the show's episodes, and what's
/// asked for the episode's player.
async fn bootstrap(http: &reqwest::Client, anilist: &str, episode: u32) -> Result<Option<Value>> {
    let (site, _) = bases();
    json(
        http,
        &format!("{site}/api/anime/playback-bootstrap/anilist/{anilist}?ep={episode}&lang=sub"),
        &format!("{site}/"),
    )
    .await
}

/// The show's episodes there (with subtitles: the original audio), and the
/// best resolution (its first episode's), kept a while.
pub async fn find(http: &reqwest::Client, anilist: u64, title: &str) -> Result<Option<Found>> {
    static KEPT: Mutex<Vec<(u64, Instant, Option<Found>)>> = Mutex::new(Vec::new());
    {
        let mut kept = KEPT.lock().unwrap();
        kept.retain(|(_, at, _)| at.elapsed() < Duration::from_secs(30 * 60));
        if let Some((_, _, f)) = kept.iter().find(|(id, _, _)| *id == anilist) {
            return Ok(f.clone());
        }
    }
    let found = find_now(http, anilist, title).await?;
    KEPT.lock()
        .unwrap()
        .push((anilist, Instant::now(), found.clone()));
    Ok(found)
}

async fn find_now(http: &reqwest::Client, anilist: u64, title: &str) -> Result<Option<Found>> {
    let id = anilist.to_string();
    let Some(b) = bootstrap(http, &id, 1).await? else {
        return Ok(None);
    };
    let packages: HashMap<String, Value> = b["anipmPackages"]["episodes"]
        .as_object()
        .map(|m| m.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
        .unwrap_or_default();
    let mut numbers: Vec<u32> = packages
        .iter()
        .filter(|(_, v)| v["sub"] == true)
        .filter_map(|(k, _)| k.parse().ok())
        .collect();
    numbers.sort_unstable();
    if numbers.is_empty() {
        return Ok(None);
    }
    let episodes = numbers
        .into_iter()
        .map(|n| StreamEpisode {
            site: StreamSite::AniPm,
            episode: n,
            url: id.clone(),
            title: format!("{title} - {n:02}"),
        })
        .collect();
    // Its best resolution: the first episode's master playlist says.
    let resolution = match stream(http, &id, 1).await {
        Ok(s) => {
            let session = crate::sites::web::Session::new(http, SITE);
            match url::Url::parse(&s.master) {
                Ok(u) => crate::hls::resolution(&session, &u, s.referer.as_deref())
                    .await
                    .ok()
                    .flatten(),
                Err(_) => None,
            }
        }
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

/// An episode's stream: its player's session, then the stream and its
/// subtitles.
pub async fn stream(http: &reqwest::Client, anilist: &str, episode: u32) -> Result<Stream> {
    let (site, embed) = bases();
    let b = bootstrap(http, anilist, episode)
        .await?
        .context("ani.pm hasn't the show any more")?;
    let selection = b["settlarSelection"]
        .as_str()
        .context("ani.pm has no player for the episode")?;
    let url = format!(
        "{site}/api/anime/settlar/session?selection={}&provider=anipm&ep={episode}&channel=sub",
        urlencoding(selection)
    );
    let session = json(http, &url, &format!("{site}/"))
        .await?
        .context("ani.pm's player has no session for it")?;
    let player = session["embedUrl"]
        .as_str()
        .context("ani.pm gave no player")?;
    let token = url::Url::parse(player)
        .ok()
        .and_then(|u| {
            u.query_pairs()
                .find(|(k, _)| k == "t")
                .map(|(_, v)| v.into_owned())
        })
        .context("ani.pm's player has no token")?;
    let v = json(
        http,
        &format!("{embed}/api/embed/session?t={}", urlencoding(&token)),
        player,
    )
    .await?
    .context("the player has no stream for it")?;
    let master = v["source"]
        .as_str()
        .context("the player gave no stream")?
        .to_owned();
    let subtitles = v["subtitles"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|s| {
            let language = s["srclang"].as_str().unwrap_or("").to_owned();
            let label = s["label"].as_str().unwrap_or("").to_owned();
            // Its ASS, where it has one; else its WebVTT.
            match s["assUrl"].as_str().filter(|u| !u.is_empty()) {
                Some(url) => Some(Sub {
                    language,
                    label,
                    url: url.to_owned(),
                    ass: true,
                }),
                None => Some(Sub {
                    language,
                    label,
                    url: s["url"].as_str()?.to_owned(),
                    ass: false,
                }),
            }
        })
        .collect();
    Ok(Stream {
        master,
        referer: Some(format!("{embed}/")),
        subtitles,
    })
}

/// A query value, percent-encoded.
fn urlencoding(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock_http::{Resp, mock, reply};
    use serde_json::json;

    /// A 2-second HLS stream (MPEG-TS), made by ffmpeg into `dir`; None
    /// without it.
    pub(crate) fn sample_hls(dir: &std::path::Path) -> Option<()> {
        let ok = std::process::Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=320x240:rate=25",
            ])
            .args(["-f", "lavfi", "-i", "sine=frequency=440", "-t", "2"])
            .args([
                "-c:v", "libx264", "-pix_fmt", "yuv420p", "-g", "25", "-c:a", "aac",
            ])
            .args(["-f", "hls", "-hls_time", "1", "-hls_playlist_type", "vod"])
            .arg(dir.join("v.m3u8"))
            .status()
            .ok()?
            .success();
        ok.then_some(())
    }

    /// The show by its AniList ID: its episodes with subtitles; one
    /// downloaded through the player's session: its video, and English's
    /// best subtitles (the fansub's ASS, not the plain WebVTT) beside it.
    #[test]
    fn finds_and_downloads_an_episode() {
        let _net = crate::mock_http::mocked();
        let media = tempfile::tempdir().unwrap();
        if sample_hls(media.path()).is_none() {
            eprintln!("skipping: no ffmpeg");
            return;
        }
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                *BASES.lock().unwrap() = None;
            }
        }
        let rt = tokio::runtime::Runtime::new().unwrap();
        let dir = media.path().to_owned();
        let base = std::sync::Arc::new(Mutex::new(String::new()));
        let base_in = base.clone();
        let server = rt.block_on(mock(move |req| {
            let b = base_in.lock().unwrap().clone();
            let path = req.target.split('?').next().unwrap();
            match path {
                "/api/anime/playback-bootstrap/anilist/9001" => reply(200, json!({
                    "settlarSelection": "sel-1",
                    "anipmPackages": {"episodes": {
                        "1": {"sub": true}, "2": {"sub": true}, "3": {"sub": false}}}})),
                "/api/anime/settlar/session" => {
                    assert_eq!(req.query()["selection"], "sel-1");
                    reply(200, json!({"embedUrl": format!("{b}/embed/v1?t=tok-1")}))
                }
                "/api/embed/session" => {
                    assert_eq!(req.query()["t"], "tok-1");
                    reply(200, json!({"source": format!("{b}/hls/master.m3u8"), "subtitles": [
                        {"srclang": "en", "label": "English", "url": format!("{b}/subs/en.vtt")},
                        {"srclang": "en", "label": "English [Fansub]", "url": format!("{b}/subs/en2.vtt"),
                         "assUrl": format!("{b}/subs/fan.ass")}]}))
                }
                "/hls/master.m3u8" => Resp::html(
                    200,
                    "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=500000,RESOLUTION=320x240\nv.m3u8\n",
                ),
                "/subs/fan.ass" => Resp::html(200, "[Script Info]\nTitle: the fansub's\n"),
                p if p.starts_with("/hls/") => {
                    Resp::binary(200, std::fs::read(dir.join(&p[5..])).expect("a sample file"))
                }
                other => panic!("unexpected {other}"),
            }
        }));
        *base.lock().unwrap() = server.clone();
        *BASES.lock().unwrap() = Some((server.clone(), server));
        let _reset = Reset;
        let http = reqwest::Client::new();
        let found = rt
            .block_on(find(&http, 9001, "Ink Road"))
            .unwrap()
            .expect("there");
        let eps: Vec<(u32, &str)> = (found.episodes.iter())
            .map(|e| (e.episode, e.title.as_str()))
            .collect();
        assert_eq!(
            eps,
            [(1, "Ink Road - 01"), (2, "Ink Road - 02")],
            "those with subtitles"
        );
        assert_eq!(found.resolution, Some(240));

        let out = tempfile::tempdir().unwrap();
        let stem = out.path().join("Ink Road - 01");
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let file = rt
            .block_on(crate::ddl::download(
                &http,
                &found.episodes[0],
                &stem,
                &cancel,
                |_, _| {},
            ))
            .unwrap();
        assert!(file.exists() && std::fs::metadata(&file).unwrap().len() > 1000);
        let subs = std::fs::read_to_string(out.path().join("Ink Road - 01.eng.ass")).unwrap();
        assert!(subs.contains("the fansub's"), "{subs}");
    }
}
