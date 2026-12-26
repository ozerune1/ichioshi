//! A chapter's pages, as the reader asks for them (the desktop's, and the
//! phone's through its own address scheme): registered by the chapter, then
//! fetched a few at a time, kept in memory up to a limit, and asked for
//! again when MangaDex's page servers move.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};

/// How much the pages kept take (then the oldest go).
const KEEP_BYTES: usize = 150 * 1024 * 1024;
/// How long a page server's addresses are trusted.
const AT_HOME_FOR: Duration = Duration::from_secs(10 * 60);

/// Where a page is.
#[derive(Clone, Debug, PartialEq)]
pub enum PageSrc {
    /// A MangaDex chapter's page (its page server asked when needed).
    MangaDex { chapter: String, index: usize },
    /// Another site's page: its picture, and what to ask it from.
    Web { url: String, referer: String },
    /// An image file (chapters saved come next).
    #[allow(dead_code)]
    File(PathBuf),
    /// An image in a zip (a .cbz).
    #[allow(dead_code)]
    Zip { path: PathBuf, entry: String },
    /// A picture made here (a book's symbol, redrawn in the text's colour).
    Bytes(Arc<Vec<u8>>),
}

type Bytes = Arc<Vec<u8>>;
type Loading = Arc<tokio::sync::OnceCell<Result<Bytes, String>>>;

#[derive(Default)]
struct Inner {
    /// Each chapter's pages, by its token.
    chapters: HashMap<String, Vec<PageSrc>>,
    /// MangaDex chapters' page servers, and when they were asked.
    at_home: HashMap<String, (crate::mangadex::Pages, Instant)>,
    /// Pages kept, oldest first, and their bytes in all.
    kept: VecDeque<((String, usize), Bytes)>,
    bytes: usize,
    loading: HashMap<(String, usize), Loading>,
}

pub struct PageStore {
    http: reqwest::Client,
    inner: Mutex<Inner>,
    /// Pages fetched at once.
    slots: tokio::sync::Semaphore,
}

impl PageStore {
    pub fn new(http: reqwest::Client) -> Arc<Self> {
        Arc::new(Self {
            http,
            inner: Mutex::default(),
            slots: tokio::sync::Semaphore::new(3),
        })
    }

    fn inner(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A chapter's pages, under `token`.
    pub fn register(&self, token: &str, pages: Vec<PageSrc>) {
        self.inner().chapters.insert(token.to_owned(), pages);
    }

    /// A chapter to read online (MangaDex's, or another site's): where its
    /// pages are asked now, and registered under its ID. How many pages it
    /// has.
    pub async fn prepare(&self, chapter: &str) -> Result<usize> {
        if super::online::Site::of(chapter).is_none() {
            return self.prepare_mangadex(chapter).await;
        }
        let (urls, referer) = super::online::pages(&self.http, chapter).await?;
        let n = urls.len();
        self.register(
            chapter,
            urls.into_iter()
                .map(|url| PageSrc::Web {
                    url,
                    referer: referer.clone(),
                })
                .collect(),
        );
        Ok(n)
    }

    /// A MangaDex chapter: where its pages are asked now, and registered
    /// under its ID. How many pages it has.
    pub async fn prepare_mangadex(&self, chapter: &str) -> Result<usize> {
        let pages = self.at_home(chapter, false).await?;
        let n = pages.files.len();
        self.register(
            chapter,
            (0..n)
                .map(|index| PageSrc::MangaDex {
                    chapter: chapter.to_owned(),
                    index,
                })
                .collect(),
        );
        Ok(n)
    }

    #[cfg(test)]
    pub fn count(&self, token: &str) -> Option<usize> {
        self.inner().chapters.get(token).map(Vec::len)
    }

    /// Page `n` (from 0) of a chapter registered, fetched once however
    /// many ask.
    pub async fn get(&self, token: &str, n: usize) -> Result<Bytes> {
        let key = (token.to_owned(), n);
        let cell = {
            let mut inner = self.inner();
            if let Some(i) = inner.kept.iter().position(|(k, _)| *k == key) {
                // Kept: now the newest.
                let item = inner.kept.remove(i).expect("found");
                let bytes = item.1.clone();
                inner.kept.push_back(item);
                return Ok(bytes);
            }
            inner.loading.entry(key.clone()).or_default().clone()
        };
        let result = cell
            .get_or_init(|| async {
                let src = self
                    .inner()
                    .chapters
                    .get(token)
                    .and_then(|p| p.get(n).cloned());
                let Some(src) = src else {
                    return Err("no such page".to_owned());
                };
                let _slot = self.slots.acquire().await;
                self.fetch(&src)
                    .await
                    .map(Arc::new)
                    .map_err(|e| format!("{e:#}"))
            })
            .await
            .clone();
        let mut inner = self.inner();
        inner.loading.remove(&key);
        let bytes = result.map_err(anyhow::Error::msg)?;
        if !inner.kept.iter().any(|(k, _)| *k == key) {
            inner.bytes += bytes.len();
            inner.kept.push_back((key, bytes.clone()));
            while inner.bytes > KEEP_BYTES && inner.kept.len() > 1 {
                if let Some((_, old)) = inner.kept.pop_front() {
                    inner.bytes -= old.len();
                }
            }
        }
        Ok(bytes)
    }

    async fn fetch(&self, src: &PageSrc) -> Result<Vec<u8>> {
        match src {
            PageSrc::File(path) => tokio::fs::read(path)
                .await
                .with_context(|| format!("couldn't read {}", path.display())),
            PageSrc::Zip { path, entry } => {
                let (path, entry) = (path.clone(), entry.clone());
                tokio::task::spawn_blocking(move || read_zip_entry(&path, &entry)).await?
            }
            PageSrc::Bytes(b) => Ok(b.as_ref().clone()),
            PageSrc::Web { url, referer } => super::online::picture(&self.http, url, referer).await,
            PageSrc::MangaDex { chapter, index } => {
                // The page server may have moved: asked again once.
                for fresh in [false, true] {
                    let pages = self.at_home(chapter, fresh).await?;
                    let Some(url) = pages.urls().get(*index).cloned() else {
                        bail!("MangaDex has no page {}", index + 1);
                    };
                    match self.download(&url).await {
                        Ok(bytes) => return Ok(bytes),
                        Err(e) if !fresh => tracing::debug!("page {url}: {e:#}; asking again"),
                        Err(e) => return Err(e),
                    }
                }
                unreachable!("returned in the loop")
            }
        }
    }

    async fn download(&self, url: &str) -> Result<Vec<u8>> {
        let resp = self
            .http
            .get(url)
            .timeout(Duration::from_secs(60))
            .send()
            .await
            .context("couldn't reach MangaDex's page server")?;
        let status = resp.status();
        if !status.is_success() {
            bail!("MangaDex's page server returned HTTP {status}");
        }
        let bytes = resp.bytes().await.context("the page didn't load")?;
        if mime(&bytes).is_none() {
            bail!("the page isn't an image");
        }
        Ok(bytes.to_vec())
    }

    async fn at_home(&self, chapter: &str, fresh: bool) -> Result<crate::mangadex::Pages> {
        if !fresh
            && let Some((p, at)) = self.inner().at_home.get(chapter)
            && at.elapsed() < AT_HOME_FOR
        {
            return Ok(p.clone());
        }
        let p = crate::mangadex::pages(&self.http, chapter).await?;
        self.inner()
            .at_home
            .insert(chapter.to_owned(), (p.clone(), Instant::now()));
        Ok(p)
    }
}

/// An image in a zip.
pub fn read_zip_entry(path: &std::path::Path, entry: &str) -> Result<Vec<u8>> {
    use std::io::Read;
    let file =
        std::fs::File::open(path).with_context(|| format!("couldn't open {}", path.display()))?;
    let mut zip = zip::ZipArchive::new(file).context("not a zip (.cbz) the app can read")?;
    let mut f = zip
        .by_name(entry)
        .with_context(|| format!("{entry} isn't in {}", path.display()))?;
    let mut out = Vec::with_capacity(f.size() as usize);
    f.read_to_end(&mut out).with_context(|| {
        format!("couldn't read {entry} (it may use an unsupported compression)")
    })?;
    Ok(out)
}

/// What kind of image some bytes are (by how they start).
pub fn mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        Some("image/png")
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("image/jpeg")
    } else if bytes.len() > 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else if bytes.starts_with(b"GIF8") {
        Some("image/gif")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock_http::{Resp, mock};
    use std::sync::atomic::{AtomicUsize, Ordering};

    const PNG: &[u8] = &[0x89, b'P', b'N', b'G', 13, 10, 26, 10, 0, 0, 0, 0];

    #[test]
    fn fetches_once_keeps_and_follows_moved_servers() {
        let _net = crate::mock_http::mocked();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let hits = Arc::new(AtomicUsize::new(0));
        let at_home = Arc::new(AtomicUsize::new(0));
        let (h, a) = (hits.clone(), at_home.clone());
        let server = rt.block_on(mock(move |req| {
            let path = req.target.split('?').next().unwrap().to_owned();
            if path.starts_with("/at-home/server/") {
                // The first server stops working; the second works.
                let n = a.fetch_add(1, Ordering::SeqCst);
                let host = req.headers["host"].clone();
                return crate::mock_http::reply(
                    200,
                    serde_json::json!({"result": "ok",
                    "baseUrl": format!("http://{host}/node{n}"),
                    "chapter": {"hash": "h", "data": ["1.png", "2.png"], "dataSaver": []}}),
                );
            }
            h.fetch_add(1, Ordering::SeqCst);
            if path.starts_with("/node0/") {
                return Resp::binary(404, b"gone".to_vec());
            }
            Resp::binary(200, PNG.to_vec())
        }));
        *crate::mangadex::BASE.lock().unwrap() = Some(server);
        let store = PageStore::new(reqwest::Client::new());
        rt.block_on(async {
            assert_eq!(store.prepare_mangadex("ch1").await.unwrap(), 2);
            // Asked twice at once: fetched once.
            let (a, b) = tokio::join!(store.get("ch1", 0), store.get("ch1", 0));
            assert_eq!(*a.unwrap(), PNG);
            assert_eq!(*b.unwrap(), PNG);
            assert_eq!(
                at_home.load(Ordering::SeqCst),
                2,
                "asked again when it moved"
            );
            let fetched = hits.load(Ordering::SeqCst);
            assert_eq!(fetched, 2, "the moved server once, the new one once");
            // Kept: not fetched again.
            store.get("ch1", 0).await.unwrap();
            assert_eq!(hits.load(Ordering::SeqCst), fetched);
            assert!(store.get("ch1", 9).await.is_err());
            assert!(store.get("nope", 0).await.is_err());
        });
        *crate::mangadex::BASE.lock().unwrap() = None;
    }

    #[test]
    fn reads_pages_from_files_and_zips() {
        let dir = tempfile::tempdir().unwrap();
        let cbz = dir.path().join("Ch. 1.cbz");
        {
            let mut z = zip::ZipWriter::new(std::fs::File::create(&cbz).unwrap());
            z.start_file("001.png", zip::write::SimpleFileOptions::default())
                .unwrap();
            std::io::Write::write_all(&mut z, PNG).unwrap();
            z.finish().unwrap();
        }
        let loose = dir.path().join("002.png");
        std::fs::write(&loose, PNG).unwrap();
        let store = PageStore::new(reqwest::Client::new());
        store.register(
            "local",
            vec![
                PageSrc::Zip {
                    path: cbz,
                    entry: "001.png".into(),
                },
                PageSrc::File(loose),
            ],
        );
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            assert_eq!(*store.get("local", 0).await.unwrap(), PNG);
            assert_eq!(*store.get("local", 1).await.unwrap(), PNG);
        });
        assert_eq!(store.count("local"), Some(2));
        assert_eq!(mime(PNG), Some("image/png"));
        assert_eq!(mime(b"<html>"), None);
    }
}
