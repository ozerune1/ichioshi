//! ReAnime's downloads (reanime.cz): the original release files of recent
//! episodes (official web releases, known groups' encodes) it keeps, each
//! known by its AniList ID and episode: the best quality there is, without
//! burned-in subtitles or watermarks, over plain HTTP. Asked politely, as
//! its own pages ask it; a file is prepared on its servers, then fetched by
//! a link it gives.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use serde_json::Value;

use crate::net::Throttle;

static API: Throttle = Throttle::new(Duration::from_millis(400));

/// A stand-in for the site, for tests.
#[cfg_attr(not(test), allow(dead_code))]
pub static BASE: Mutex<Option<String>> = Mutex::new(None);

/// How long the list of what it has is kept.
const KEEP: Duration = Duration::from_secs(30 * 60);
/// How many of its pages are read at most (25 files a page).
const MOST_PAGES: u32 = 60;

fn base() -> String {
    #[cfg(test)]
    {
        if let Some(b) = BASE.lock().unwrap().clone() {
            return b;
        }
        return "http://127.0.0.1:9".to_owned();
    }
    #[allow(unreachable_code)]
    "https://reanime.cz".to_owned()
}

const AGENT: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) \
                     Chrome/140.0 Safari/537.36";

/// One of its files: an episode of a show.
#[derive(Clone, Debug, PartialEq)]
pub struct File {
    /// What it's known by there.
    pub id: String,
    pub anilist: u64,
    pub episode: u32,
    /// The release's file name ("[Group] Show - 02 [1080p WEB-DL].mkv").
    pub title: String,
    pub size: u64,
    /// The server that keeps it, and what it's known by there.
    pub server: Option<String>,
    pub key: String,
}

/// A file's extension, as its name says (an .mkv keeps its subtitles;
/// one that doesn't say is one).
pub fn extension(name: &str) -> &str {
    match name.rsplit_once('.') {
        Some((_, ext)) if matches!(ext, "mkv" | "mp4") => ext,
        _ => "mkv",
    }
}

async fn get(http: &reqwest::Client, method: reqwest::Method, path: &str) -> Result<Value> {
    API.wait().await;
    let resp = http
        .request(method, format!("{}{path}", base()))
        .header(reqwest::header::USER_AGENT, AGENT)
        .header(reqwest::header::REFERER, format!("{}/", base()))
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .context("couldn't reach ReAnime")?;
    let status = resp.status();
    let text = resp.text().await.context("ReAnime didn't respond")?;
    if text.contains("Just a moment...") {
        bail!("ReAnime asks for a browser check");
    }
    let body: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    if !status.is_success() {
        let why = body["error"].as_str().unwrap_or("no reason given");
        bail!("ReAnime refused the request ({status}): {why}");
    }
    Ok(body)
}

/// Its files from a page of its list.
fn files_of(body: &Value) -> Vec<File> {
    body["downloads"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|d| d["status"] == "COMPLETED")
        .filter_map(|d| {
            let id = d["download_id"]
                .as_str()
                .map(str::to_owned)
                .or_else(|| d["download_id"].as_u64().map(|n| n.to_string()))?;
            Some(File {
                server: d["tus_server_id"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .map(|s| {
                        if s.starts_with("http") {
                            s.trim_end_matches('/').to_owned()
                        } else {
                            format!("https://{}", s.trim_end_matches('/'))
                        }
                    }),
                key: d["download_url"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .map_or_else(|| id.clone(), str::to_owned),
                id,
                anilist: d["anilist_id"].as_u64()?,
                episode: d["episode_number"].as_u64()? as u32,
                title: d["title"].as_str()?.to_owned(),
                size: d["size"].as_u64().unwrap_or(0),
            })
        })
        .collect()
}

/// Everything it has (kept a while).
pub async fn catalogue(http: &reqwest::Client) -> Result<Vec<File>> {
    static KEPT: Mutex<Option<(String, Instant, Vec<File>)>> = Mutex::new(None);
    if let Some((at, when, files)) = KEPT.lock().unwrap().clone()
        && at == base()
        && when.elapsed() < KEEP
    {
        return Ok(files);
    }
    let mut out = Vec::new();
    let mut page = 1;
    loop {
        let body = get(
            http,
            reqwest::Method::GET,
            &format!("/api/v1/downloads?q=&sort=&order=desc&page={page}&limit=25"),
        )
        .await?;
        out.extend(files_of(&body));
        let pages = body["total_pages"].as_u64().unwrap_or(1) as u32;
        if page >= pages || page >= MOST_PAGES {
            break;
        }
        page += 1;
    }
    *KEPT.lock().unwrap() = Some((base(), Instant::now(), out.clone()));
    Ok(out)
}

/// A show's files (by its AniList ID).
pub async fn files_for(http: &reqwest::Client, anilist: u64) -> Result<Vec<File>> {
    Ok(catalogue(http)
        .await?
        .into_iter()
        .filter(|f| f.anilist == anilist)
        .collect())
}

/// Whether the server that keeps a file is up (asked as ReAnime's own
/// pages ask, for a file's cache; kept a few minutes a server).
pub async fn reachable(http: &reqwest::Client, file: &File) -> Result<()> {
    static KNOWN: Mutex<Vec<(String, Instant, bool)>> = Mutex::new(Vec::new());
    let Some(server) = &file.server else {
        return Ok(());
    };
    let down = || anyhow::anyhow!("ReAnime's file server is down right now");
    {
        let mut known = KNOWN.lock().unwrap();
        known.retain(|(_, at, _)| at.elapsed() < Duration::from_secs(5 * 60));
        if let Some((_, _, up)) = known.iter().find(|(s, _, _)| s == server) {
            return if *up { Ok(()) } else { Err(down()) };
        }
    }
    let up = http
        .get(format!("{server}/api/files/{}/cache-status", file.key))
        .header(reqwest::header::USER_AGENT, AGENT)
        .header(reqwest::header::REFERER, format!("{}/", base()))
        .timeout(Duration::from_secs(20))
        .send()
        .await
        .is_ok_and(|r| !r.status().is_server_error());
    KNOWN
        .lock()
        .unwrap()
        .push((server.clone(), Instant::now(), up));
    if up { Ok(()) } else { Err(down()) }
}

/// Where to download a file from: prepared on its servers first (a moment,
/// for one not ready), then the link it gives.
pub async fn link(
    http: &reqwest::Client,
    id: &str,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<String> {
    for _ in 0..60 {
        if cancel.load(std::sync::atomic::Ordering::Relaxed) {
            bail!("stopped");
        }
        let body = get(
            http,
            reqwest::Method::POST,
            &format!("/api/v1/downloads/{id}/prepare"),
        )
        .await?;
        match body["status"].as_str() {
            Some("READY") => break,
            Some("PREPARING") | Some("PENDING") | Some("QUEUED") => {
                tokio::time::sleep(if cfg!(test) {
                    Duration::from_millis(50)
                } else {
                    Duration::from_secs(5)
                })
                .await;
            }
            Some(other) => bail!("ReAnime couldn't prepare it ({other})"),
            None => break,
        }
    }
    let body = get(
        http,
        reqwest::Method::GET,
        &format!("/api/v1/downloads/{id}/link"),
    )
    .await?;
    body["download_url"]
        .as_str()
        .map(str::to_owned)
        .context("ReAnime gave no download link")
}

/// How big a file is: as its server says, else as ReAnime's list does.
pub async fn size_of(http: &reqwest::Client, url: &str, id: &str) -> Result<u64> {
    let told = http
        .head(url)
        .header(reqwest::header::USER_AGENT, AGENT)
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .ok()
        .filter(|r| r.status().is_success())
        // (Its header: `content_length()` is the body's, none for HEAD.)
        .and_then(|r| {
            r.headers()
                .get(reqwest::header::CONTENT_LENGTH)?
                .to_str()
                .ok()?
                .parse::<u64>()
                .ok()
        })
        .filter(|n| *n > 0);
    if let Some(n) = told {
        return Ok(n);
    }
    catalogue(http)
        .await?
        .into_iter()
        .find(|f| f.id == id)
        .map(|f| f.size)
        .filter(|n| *n > 0)
        .context("ReAnime didn't report the file size")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_its_list() {
        let body = json!({"success": true, "page": 1, "total_pages": 1, "downloads": [
            {"download_id": "a1", "anilist_id": 501, "episode_number": 2, "status": "COMPLETED",
             "title": "[Group] Ink Road - 02 [1080p WEB-DL].mkv", "size": 1_400_000_000u64},
            {"download_id": "a2", "anilist_id": 501, "episode_number": 3, "status": "DOWNLOADING",
             "title": "[Group] Ink Road - 03 [1080p WEB-DL].mkv", "size": 0},
        ]});
        let files = files_of(&body);
        assert_eq!(files.len(), 1, "only those it has whole");
        assert_eq!((files[0].anilist, files[0].episode), (501, 2));
        assert_eq!(
            (files[0].server.as_deref(), files[0].key.as_str()),
            (None, "a1")
        );
        let kept = files_of(&json!({"downloads": [
            {"download_id": "b1", "anilist_id": 501, "episode_number": 4, "status": "COMPLETED",
             "title": "x.mkv", "tus_server_id": "files.example.org", "download_url": "k9"}]}));
        assert_eq!(
            (kept[0].server.as_deref(), kept[0].key.as_str()),
            (Some("https://files.example.org"), "k9")
        );
        assert_eq!(extension(&files[0].title), "mkv");
        assert_eq!(extension("Ink.Road.S01E02.1080p.WEB-DL.mp4"), "mp4");
        assert_eq!(
            extension("Ink.Road.S01E02.1080p.WEB-DL"),
            "mkv",
            "none said: mkv"
        );
    }

    /// The real list: its files known by show and episode, kept on servers
    /// it says (what's in them isn't fetched, nor any file readied).
    #[test]
    #[ignore = "network"]
    fn live_catalogue() {
        let _net = crate::mock_http::real();
        *BASE.lock().unwrap() = Some("https://reanime.cz".into());
        let rt = tokio::runtime::Runtime::new().unwrap();
        let http = reqwest::Client::new();
        let files = rt.block_on(catalogue(&http)).unwrap();
        *BASE.lock().unwrap() = None;
        assert!(files.len() > 25, "more than a page: {}", files.len());
        assert!(files.iter().all(|f| f.anilist > 0 && f.size > 0));
        let parsed = files
            .iter()
            .filter(|f| crate::title::parse(&f.title).resolution.is_some())
            .count();
        assert!(parsed * 2 > files.len(), "most say their resolution");
        let up = rt.block_on(reachable(&http, &files[0]));
        eprintln!("{} files; its file server: {up:?}", files.len());
    }
}
