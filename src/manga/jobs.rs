//! Saving manga chapters from MangaDex to read offline: each a .cbz in its
//! manga's folder ("<Manga> - Ch. 012 [Group].cbz", with a ComicInfo.xml).
//! The jobs are kept (manga-jobs.json) and carry on after a restart; two
//! go at once, paused, carried on or removed as the Downloads page says.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};

use crate::mangadex::Chapter;

/// A chapter to save.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Job {
    pub id: u64,
    /// The manga's AniList ID, and its title.
    pub anilist: u64,
    pub series: String,
    pub chapter: Chapter,
    /// The manga's folder.
    pub folder: PathBuf,
    /// Read right to left (said in its ComicInfo).
    #[serde(default)]
    pub rtl: bool,
    pub paused: bool,
    /// The finished .cbz.
    #[serde(default)]
    pub file: Option<PathBuf>,
}

impl Job {
    pub fn file_name(&self) -> String {
        let name = super::files::chapter_file(
            &self.series,
            self.chapter.number.as_deref(),
            self.chapter.group.as_deref(),
        );
        // A web novel's chapter: an EPUB.
        if super::webnovel::is_chapter(&self.chapter.id) {
            return format!("{}.epub", name.trim_end_matches(".cbz"));
        }
        name
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Phase {
    Queued,
    /// Asking MangaDex where the pages are.
    Starting,
    Downloading,
    Done,
    Paused,
    Failed(String),
}

#[derive(Clone, Debug)]
pub struct Live {
    pub phase: Phase,
    /// Pages fetched, of how many.
    pub done: usize,
    pub total: usize,
    /// Why it's waiting to be tried again, and when (none: it isn't).
    pub note: Option<String>,
}

impl Live {
    pub fn active(&self) -> bool {
        matches!(
            self.phase,
            Phase::Queued | Phase::Starting | Phase::Downloading
        )
    }

    pub fn fraction(&self) -> f32 {
        match self.phase {
            Phase::Done => 1.0,
            _ if self.total == 0 => 0.0,
            _ => self.done as f32 / self.total as f32,
        }
    }
}

#[derive(Clone, Debug)]
pub struct View {
    pub job: Job,
    pub live: Live,
}

struct Entry {
    job: Job,
    live: Arc<Mutex<Live>>,
    cancel: Arc<AtomicBool>,
}

/// Chapters saved at once.
const AT_ONCE: usize = 2;

pub struct Manager {
    file: PathBuf,
    http: reqwest::Client,
    rt: tokio::runtime::Handle,
    entries: Mutex<Vec<Entry>>,
    next_id: AtomicU64,
    slots: Arc<tokio::sync::Semaphore>,
    notify: Box<dyn Fn() + Send + Sync>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Manager {
    /// The jobs kept in `<state_dir>/manga-jobs.json`, unfinished ones
    /// carried on.
    pub fn load(
        state_dir: &Path,
        rt: tokio::runtime::Handle,
        notify: impl Fn() + Send + Sync + 'static,
    ) -> Arc<Self> {
        let http = reqwest::Client::builder()
            .user_agent(concat!("ichioshi/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(30))
            .read_timeout(Duration::from_secs(60))
            .build()
            .expect("failed to build the HTTP client");
        let file = state_dir.join("manga-jobs.json");
        let jobs: Vec<Job> = std::fs::read_to_string(&file)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        let next_id = jobs.iter().map(|j| j.id + 1).max().unwrap_or(1);
        let entries = jobs
            .into_iter()
            .map(|job| {
                let phase = if job.file.as_ref().is_some_and(|f| f.exists()) {
                    Phase::Done
                } else if job.paused {
                    Phase::Paused
                } else {
                    Phase::Queued
                };
                Entry {
                    job,
                    live: Arc::new(Mutex::new(Live {
                        phase,
                        done: 0,
                        total: 0,
                        note: None,
                    })),
                    cancel: Arc::default(),
                }
            })
            .collect();
        let m = Arc::new(Self {
            file,
            http,
            rt,
            entries: Mutex::new(entries),
            next_id: AtomicU64::new(next_id),
            slots: Arc::new(tokio::sync::Semaphore::new(AT_ONCE)),
            notify: Box::new(notify),
        });
        let queued: Vec<u64> = lock(&m.entries)
            .iter()
            .filter(|e| lock(&e.live).phase == Phase::Queued)
            .map(|e| e.job.id)
            .collect();
        for id in queued {
            m.start(id);
        }
        m
    }

    fn save(&self, entries: &[Entry]) {
        let jobs: Vec<&Job> = entries.iter().map(|e| &e.job).collect();
        match serde_json::to_vec_pretty(&jobs) {
            Ok(json) => {
                if let Err(e) = crate::fsutil::write_private(&self.file, &json) {
                    tracing::warn!("could not save {}: {e:#}", self.file.display());
                }
            }
            Err(e) => tracing::warn!("could not save the manga downloads: {e}"),
        }
    }

    /// Save a chapter into `folder` (the manga's); one already there (or
    /// being saved) isn't added again (a failed one's tried again).
    pub fn add(
        self: &Arc<Self>,
        anilist: u64,
        series: &str,
        chapter: Chapter,
        folder: PathBuf,
        rtl: bool,
    ) -> u64 {
        let id = {
            let mut entries = lock(&self.entries);
            if let Some(e) = entries
                .iter()
                .find(|e| e.job.anilist == anilist && e.job.chapter.id == chapter.id)
            {
                let id = e.job.id;
                let failed = matches!(lock(&e.live).phase, Phase::Failed(_));
                drop(entries);
                if failed {
                    self.resume(id);
                }
                return id;
            }
            let id = self.next_id.fetch_add(1, Ordering::Relaxed);
            entries.push(Entry {
                job: Job {
                    id,
                    anilist,
                    series: series.to_owned(),
                    chapter,
                    folder,
                    rtl,
                    paused: false,
                    file: None,
                },
                live: Arc::new(Mutex::new(Live {
                    phase: Phase::Queued,
                    done: 0,
                    total: 0,
                    note: None,
                })),
                cancel: Arc::default(),
            });
            self.save(&entries);
            id
        };
        self.start(id);
        (self.notify)();
        id
    }

    pub fn views(&self) -> Vec<View> {
        lock(&self.entries)
            .iter()
            .map(|e| View {
                job: e.job.clone(),
                live: lock(&e.live).clone(),
            })
            .collect()
    }

    pub fn pause(&self, id: u64) {
        let mut entries = lock(&self.entries);
        if let Some(e) = entries.iter_mut().find(|e| e.job.id == id) {
            if lock(&e.live).phase == Phase::Done {
                return;
            }
            e.job.paused = true;
            e.cancel.store(true, Ordering::Relaxed);
            lock(&e.live).phase = Phase::Paused;
        }
        self.save(&entries);
        drop(entries);
        (self.notify)();
    }

    pub fn resume(self: &Arc<Self>, id: u64) {
        {
            let mut entries = lock(&self.entries);
            let Some(e) = entries.iter_mut().find(|e| e.job.id == id) else {
                return;
            };
            if lock(&e.live).active() {
                return;
            }
            e.job.paused = false;
            e.cancel = Arc::default();
            lock(&e.live).phase = Phase::Queued;
            self.save(&entries);
        }
        self.start(id);
    }

    /// Stop and forget a job; its .cbz stays unless `delete_files`.
    pub fn remove(&self, id: u64, delete_files: bool) {
        let mut entries = lock(&self.entries);
        let Some(i) = entries.iter().position(|e| e.job.id == id) else {
            return;
        };
        let e = entries.remove(i);
        e.cancel.store(true, Ordering::Relaxed);
        let path = e.job.folder.join(e.job.file_name());
        let _ = std::fs::remove_file(super::files::part_path(&path));
        if delete_files && let Some(f) = &e.job.file {
            let _ = std::fs::remove_file(f);
        }
        self.save(&entries);
        drop(entries);
        (self.notify)();
    }

    /// Stop everything (the app is closing); unfinished jobs carry on next
    /// time.
    pub fn stop(&self) {
        for e in lock(&self.entries).iter() {
            e.cancel.store(true, Ordering::Relaxed);
        }
    }

    fn entry(&self, id: u64) -> Option<(Job, Arc<Mutex<Live>>, Arc<AtomicBool>)> {
        lock(&self.entries)
            .iter()
            .find(|e| e.job.id == id)
            .map(|e| (e.job.clone(), e.live.clone(), e.cancel.clone()))
    }

    fn start(self: &Arc<Self>, id: u64) {
        let Some((_, live, cancel)) = self.entry(id) else {
            return;
        };
        let me = self.clone();
        self.rt.spawn(async move {
            let Ok(_slot) = me.slots.clone().acquire_owned().await else {
                return;
            };
            if cancel.load(Ordering::Relaxed) {
                return;
            }
            // Tried again by itself: while the connection's what fails
            // (see crate::net::Retries: for as long as it gets further),
            // else (the site's answer) twice more.
            let mut retries = crate::net::Retries::downloads();
            let mut furthest = lock(&live).done;
            let mut refused = 0u32;
            let result = loop {
                match me.run(id, &live, &cancel).await {
                    Ok(file) => break Ok(file),
                    Err(e) if cancel.load(Ordering::Relaxed) => break Err(e),
                    Err(e) => {
                        let wait = if crate::net::passing(&e) {
                            let done = lock(&live).done;
                            let wait = retries.after(done > furthest);
                            furthest = furthest.max(done);
                            wait
                        } else {
                            refused += 1;
                            (refused < 3).then(|| Duration::from_secs(5 * u64::from(refused)))
                        };
                        let Some(wait) = wait else { break Err(e) };
                        let again = crate::net::said_wait(wait);
                        tracing::warn!("saving chapter {id}: {e:#}; trying again {again}");
                        lock(&live).note =
                            Some(format!("{}. Trying again {again}", crate::net::brief(&e)));
                        (me.notify)();
                        crate::net::wait_unless(wait, &cancel).await;
                        lock(&live).note = None;
                        if cancel.load(Ordering::Relaxed) {
                            break Err(e);
                        }
                    }
                }
            };
            if cancel.load(Ordering::Relaxed) {
                return;
            }
            match result {
                Ok(file) => {
                    let mut entries = lock(&me.entries);
                    if let Some(e) = entries.iter_mut().find(|e| e.job.id == id) {
                        e.job.file = Some(file);
                    }
                    me.save(&entries);
                    drop(entries);
                    lock(&live).phase = Phase::Done;
                }
                Err(e) => lock(&live).phase = Phase::Failed(format!("{e:#}")),
            }
            (me.notify)();
        });
    }

    async fn run(&self, id: u64, live: &Mutex<Live>, cancel: &AtomicBool) -> Result<PathBuf> {
        let (job, _, _) = self.entry(id).ok_or_else(|| anyhow!("removed"))?;
        let set = |phase: Phase, done: usize, total: usize| {
            let mut l = lock(live);
            l.phase = phase;
            l.done = done;
            l.total = total;
            drop(l);
            (self.notify)();
        };
        set(Phase::Starting, 0, 0);
        if job.chapter.external.is_some() {
            bail!("this chapter is only on the publisher's site");
        }
        // A web novel's chapter: its text, as an EPUB.
        if super::webnovel::is_chapter(&job.chapter.id) {
            set(Phase::Downloading, 0, 1);
            let text = super::webnovel::chapter_text(&self.http, &job.chapter.id).await?;
            let title = super::webnovel::title_of(&job.chapter);
            let bytes = super::webnovel::epub(&job.series, &title, &job.chapter.id, &text)?;
            let path = job.folder.join(job.file_name());
            let part = super::files::part_path(&path);
            tokio::fs::create_dir_all(&job.folder)
                .await
                .with_context(|| format!("couldn't make {}", job.folder.display()))?;
            tokio::fs::write(&part, bytes)
                .await
                .with_context(|| format!("couldn't write {}", part.display()))?;
            tokio::fs::rename(&part, &path)
                .await
                .with_context(|| format!("couldn't name it {}", path.display()))?;
            set(Phase::Downloading, 1, 1);
            return Ok(path);
        }
        if let Some(site) = super::online::Site::of(&job.chapter.id) {
            let (urls, referer) = super::online::pages(&self.http, &job.chapter.id).await?;
            let total = urls.len();
            let mut pages: Vec<(Vec<u8>, &str)> = Vec::with_capacity(total);
            for (i, url) in urls.iter().enumerate() {
                if cancel.load(Ordering::Relaxed) {
                    bail!("stopped");
                }
                set(Phase::Downloading, i, total);
                let bytes = super::online::picture(&self.http, url, &referer)
                    .await
                    .with_context(|| format!("page {} from {}", i + 1, site.name()))?;
                pages.push((bytes.clone(), extension(&bytes)));
            }
            set(Phase::Downloading, total, total);
            return self
                .write(&job, pages, super::online::Site::web(&job.chapter.id))
                .await;
        }
        let mut at_home = crate::mangadex::pages(&self.http, &job.chapter.id).await?;
        let total = at_home.files.len();
        let mut pages: Vec<(Vec<u8>, &str)> = Vec::with_capacity(total);
        for i in 0..total {
            if cancel.load(Ordering::Relaxed) {
                bail!("stopped");
            }
            set(Phase::Downloading, i, total);
            // A page server that stops working: MangaDex is asked again.
            let bytes = match self.page(&at_home.urls()[i]).await {
                Ok(b) => b,
                Err(e) => {
                    tracing::debug!("page {}: {e:#}; asking MangaDex again", i + 1);
                    at_home = crate::mangadex::pages(&self.http, &job.chapter.id).await?;
                    self.page(&at_home.urls()[i]).await?
                }
            };
            let ext = extension(&bytes);
            pages.push((bytes, ext));
        }
        set(Phase::Downloading, total, total);
        let web = format!("https://mangadex.org/chapter/{}", job.chapter.id);
        self.write(&job, pages, Some(web)).await
    }

    /// A chapter's pages into its .cbz (with what it is).
    async fn write(
        &self,
        job: &Job,
        pages: Vec<(Vec<u8>, &'static str)>,
        web: Option<String>,
    ) -> Result<PathBuf> {
        let path = job.folder.join(job.file_name());
        let info = super::files::ComicInfo {
            series: job.series.clone(),
            number: job.chapter.number.clone(),
            volume: job.chapter.volume.clone(),
            title: job.chapter.title.clone(),
            group: job.chapter.group.clone(),
            web,
            lang: Some(job.chapter.lang.clone()).filter(|l| !l.is_empty()),
            rtl: job.rtl,
        };
        let out = path.clone();
        tokio::task::spawn_blocking(move || super::files::write_cbz(&out, &pages, &info))
            .await
            .context("saving was stopped")??;
        Ok(path)
    }

    async fn page(&self, url: &str) -> Result<Vec<u8>> {
        let resp = self
            .http
            .get(url)
            .send()
            .await
            .context("couldn't reach MangaDex's page server")?;
        let status = resp.status();
        if !status.is_success() {
            bail!("MangaDex's page server returned HTTP {status}");
        }
        let bytes = resp.bytes().await.context("the page didn't load")?;
        if super::pages::mime(&bytes).is_none() {
            bail!("a page wasn't a picture");
        }
        Ok(bytes.to_vec())
    }
}

/// A picture's file extension, by what it is.
fn extension(bytes: &[u8]) -> &'static str {
    match super::pages::mime(bytes) {
        Some("image/png") => "png",
        Some("image/webp") => "webp",
        Some("image/gif") => "gif",
        _ => "jpg",
    }
}

/// Where a chapter's saved from ("MangaDex", "Weeb Central").
/// What a chapter's card says of where saving it is at (`dot` between
/// what it says).
pub fn detail(v: &View, dot: &str) -> String {
    let site = source(&v.job.chapter);
    // (A web novel's chapter is its text: no pages to count.)
    let text = super::webnovel::is_chapter(&v.job.chapter.id);
    let pages = (!text).then(|| format!("{} of {} pages", v.live.done, v.live.total));
    let with = |s: String| match &pages {
        Some(p) => format!("{p}{dot}{s}"),
        None => s,
    };
    // (Waiting to be tried again by itself: why, and when.)
    if let (Some(note), true) = (&v.live.note, v.live.active()) {
        return with(note.clone());
    }
    match &v.live.phase {
        Phase::Queued => "Waiting for earlier chapters".to_owned(),
        Phase::Starting if text => format!("Loading the text from {site}…"),
        Phase::Starting => format!("Loading the page list from {site}…"),
        Phase::Downloading => with(format!("Saving from {site}")),
        Phase::Done => format!("Saved · from {site}"),
        Phase::Paused => with("Paused".to_owned()),
        Phase::Failed(_) => pages.unwrap_or_default(),
    }
}

pub fn source(chapter: &Chapter) -> &'static str {
    if super::webnovel::is_chapter(&chapter.id) {
        return super::webnovel::site_of(&chapter.id);
    }
    super::online::Site::of(&chapter.id).map_or("MangaDex", |s| s.name())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock_http::{Resp, mock, reply};
    use serde_json::json;

    const PNG: &[u8] = &[0x89, b'P', b'N', b'G', 13, 10, 26, 10];

    #[test]
    fn saves_a_chapter_as_cbz_and_keeps_it() {
        let _net = crate::mock_http::mocked();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let server = rt.block_on(mock(move |req| {
            let path = req.target.split('?').next().unwrap().to_owned();
            if path.starts_with("/at-home/server/") {
                let host = req.headers["host"].clone();
                return reply(200, json!({"result": "ok", "baseUrl": format!("http://{host}/node"),
                    "chapter": {"hash": "h", "data": ["1.png", "2.png", "3.png"], "dataSaver": []}}));
            }
            Resp::binary(200, PNG.to_vec())
        }));
        *crate::mangadex::BASE.lock().unwrap() = Some(server);
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("Manga").join("Ink Road");
        let m = Manager::load(dir.path(), rt.handle().clone(), || {});
        let chapter = Chapter {
            id: "c12".into(),
            number: Some("12".into()),
            group: Some("Ink Scans".into()),
            lang: "en".into(),
            ..Default::default()
        };
        let id = m.add(30001, "Ink Road", chapter.clone(), folder.clone(), true);
        assert_eq!(
            m.add(30001, "Ink Road", chapter, folder.clone(), true),
            id,
            "once"
        );
        let done = |m: &Manager| m.views()[0].live.phase == Phase::Done;
        for _ in 0..200 {
            if done(&m) {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(done(&m), "{:?}", m.views()[0].live.phase);
        let file = m.views()[0].job.file.clone().unwrap();
        assert_eq!(file, folder.join("Ink Road - Ch. 012 [Ink Scans].cbz"));
        let (pages, info) = super::super::files::read_pages(&file).unwrap();
        assert_eq!(pages.len(), 3);
        let info = info.unwrap();
        assert_eq!((info.number.as_deref(), info.rtl), (Some("12"), true));

        // Kept, and done, next time.
        let again = Manager::load(dir.path(), rt.handle().clone(), || {});
        assert_eq!(again.views()[0].live.phase, Phase::Done);
        again.remove(id, true);
        assert!(!file.exists() && again.views().is_empty());
        *crate::mangadex::BASE.lock().unwrap() = None;
    }
}
