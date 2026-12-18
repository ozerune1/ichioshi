//! 18+ anime from streaming sites, after the trackers: hstream.moe (its
//! video and audio joined into one file), ohentai.org (one MP4), and the
//! sites in [`crate::sites`] (hanime.tv, oppai.stream, hentaihaven.com,
//! hentaimama.io, hanime.red). A show's episodes are found on them by its
//! names, and each episode is a job that downloads into the show's folder
//! here, as "<Show> - 01.mp4".
//!
//! Only what the sites' own players do is done: a Cloudflare check or a
//! captcha isn't got past.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};

/// A streaming site, in the order they're used (after the trackers).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum StreamSite {
    Hstream,
    Ohentai,
    HanimeTv,
    OppaiStream,
    HentaiHaven,
    Hentaimama,
    HanimeRed,
    /// ReAnime's downloads: original release files (any anime, not 18+;
    /// not among [`StreamSite::ALL`], those searched for 18+ anime).
    ReAnime,
    /// Anime streaming sites with episodes to download (see `ddl`).
    AniPm,
    AniZone,
    /// Official services, streamed only (see `ddl`): free, with their ads.
    PlutoTv,
    Tubi,
    /// Japanese broadcast TV's catch-up (Japan only).
    TVer,
    /// d Anime Store's Niconico branch: its episodes free to a guest
    /// (mostly Japan only).
    Niconico,
    /// Bilibili TV (bilibili.tv, Bilibili's international service): its
    /// anime free to a guest, where it's shown.
    BilibiliTv,
    /// Official YouTube channels' uploads, played only in YouTube's own
    /// embedded player (see `ddl::youtube`).
    YouTube,
}

impl StreamSite {
    pub const ALL: [StreamSite; 7] = [
        StreamSite::Hstream,
        StreamSite::OppaiStream,
        StreamSite::HentaiHaven,
        StreamSite::HanimeTv,
        StreamSite::HanimeRed,
        StreamSite::Hentaimama,
        StreamSite::Ohentai,
    ];

    pub fn name(self) -> &'static str {
        match self {
            StreamSite::Hstream => "hstream.moe",
            StreamSite::Ohentai => "ohentai.org",
            StreamSite::HanimeTv => "hanime.tv",
            StreamSite::OppaiStream => "oppai.stream",
            StreamSite::HentaiHaven => "hentaihaven.com",
            StreamSite::Hentaimama => "hentaimama.io",
            StreamSite::HanimeRed => "hanime.red",
            StreamSite::ReAnime => "ReAnime",
            StreamSite::AniPm => "ani.pm",
            StreamSite::AniZone => "AniZone",
            StreamSite::PlutoTv => "Pluto TV",
            StreamSite::Tubi => "Tubi",
            StreamSite::TVer => "TVer",
            StreamSite::Niconico => "Niconico",
            StreamSite::BilibiliTv => "Bilibili TV",
            StreamSite::YouTube => "YouTube",
        }
    }

    /// An official service's (it has the rights to what it streams).
    pub fn official(self) -> bool {
        matches!(
            self,
            StreamSite::PlutoTv
                | StreamSite::Tubi
                | StreamSite::TVer
                | StreamSite::Niconico
                | StreamSite::BilibiliTv
                | StreamSite::YouTube
        )
    }

    /// Its ads are in what it streams (spliced in), so they play here
    /// (Tubi's are its own player's).
    pub fn ads_in_stream(self) -> bool {
        matches!(self, StreamSite::PlutoTv)
    }

    /// The resolution its clear streams go up to, where that's low
    /// (Tubi's: 480p; only Widevine's go higher. Niconico's: 720p at most
    /// for a guest, its higher ones being for its paying members. Bilibili
    /// TV's: 480p for a guest, more being for those signed in). Such a
    /// site's stream plays only if no other has a better one, official or
    /// not (as its playlist says).
    pub fn low_resolution(self) -> Option<u32> {
        match self {
            StreamSite::Tubi | StreamSite::BilibiliTv => Some(480),
            StreamSite::Niconico => Some(720),
            _ => None,
        }
    }

    /// Streamed, never downloaded (its terms allow only its own players).
    pub fn stream_only(self) -> bool {
        self.official()
    }

    /// Played only in the service's own player, in a web view (not
    /// Ichioshi's player).
    pub fn embedded(self) -> bool {
        matches!(self, StreamSite::YouTube)
    }

    /// Where an episode of it is seen (ReAnime's episodes are known by
    /// their file there: its list of them).
    pub fn page(self, episode: &StreamEpisode) -> String {
        match self {
            StreamSite::ReAnime => "https://reanime.cz/download".to_owned(),
            StreamSite::AniPm => "https://ani.pm/".to_owned(),
            StreamSite::PlutoTv => "https://pluto.tv/".to_owned(),
            StreamSite::Tubi => "https://tubitv.com/".to_owned(),
            StreamSite::TVer => format!("https://tver.jp/episodes/{}", episode.url),
            StreamSite::Niconico => format!("https://www.nicovideo.jp/watch/{}", episode.url),
            StreamSite::BilibiliTv => "https://www.bilibili.tv/".to_owned(),
            StreamSite::YouTube => format!("https://www.youtube.com/watch?v={}", episode.url),
            _ => episode.url.clone(),
        }
    }

    /// Among direct downloads, the better first (higher): original release
    /// files; then AniZone (the release's own subtitles, often a fansub's,
    /// its source said); then ani.pm (re-encoded; said to mark its video).
    pub fn direct_rank(self) -> u8 {
        match self {
            StreamSite::ReAnime => 3,
            StreamSite::AniZone => 2,
            StreamSite::AniPm => 1,
            _ => 0,
        }
    }

    /// Ties between releases of the same resolution go to the trackers,
    /// then the sites in [`StreamSite::ALL`]'s order (higher wins):
    /// separate subtitles and DASH first, a single MP4 with its subtitles
    /// burnt in last.
    pub fn preference(self) -> u8 {
        let at = Self::ALL.iter().position(|s| *s == self).unwrap_or(0);
        (Self::ALL.len() - at) as u8
    }
}

/// An episode's page on a streaming site.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StreamEpisode {
    pub site: StreamSite,
    pub episode: u32,
    pub url: String,
    pub title: String,
}

/// A site's episodes of one show, and the best resolution it has.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub site: StreamSite,
    pub episodes: Vec<StreamEpisode>,
    pub resolution: Option<u32>,
}

/// The show's episodes on a site (`None`: it isn't there).
pub async fn find(
    client: &reqwest::Client,
    site: StreamSite,
    names: &[String],
) -> Result<Option<Found>> {
    let (episodes, mut resolution) = match site {
        // Found by their AniList IDs, not names (see `fallback`).
        StreamSite::ReAnime
        | StreamSite::AniPm
        | StreamSite::AniZone
        | StreamSite::PlutoTv
        | StreamSite::Tubi
        | StreamSite::TVer
        | StreamSite::Niconico
        | StreamSite::BilibiliTv
        | StreamSite::YouTube => {
            return Ok(None);
        }
        StreamSite::HanimeTv
        | StreamSite::OppaiStream
        | StreamSite::HentaiHaven
        | StreamSite::Hentaimama
        | StreamSite::HanimeRed => {
            let eps: Vec<StreamEpisode> = crate::sites::episodes(client, site, names)
                .await?
                .into_iter()
                .map(|e| StreamEpisode {
                    site,
                    episode: e.episode,
                    url: e.url,
                    title: e.title,
                })
                .collect();
            (eps, None)
        }
        StreamSite::Ohentai => {
            let eps = crate::ohentai::episodes(client, names).await?;
            let res = eps.iter().filter_map(|e| e.resolution).max();
            let eps: Vec<StreamEpisode> = eps
                .into_iter()
                .map(|e| StreamEpisode {
                    site,
                    episode: e.episode,
                    url: e.url,
                    title: e.title,
                })
                .collect();
            (eps, res)
        }
        StreamSite::Hstream => {
            let eps = crate::hstream::episodes(client, names).await?;
            let res = eps.iter().filter_map(|e| e.resolution).max();
            let eps: Vec<StreamEpisode> = eps
                .into_iter()
                .map(|e| StreamEpisode {
                    site,
                    episode: e.episode,
                    url: e.url,
                    title: e.title,
                })
                .collect();
            (eps, res)
        }
    };
    if episodes.is_empty() {
        return Ok(None);
    }
    // ohentai only says its resolution in the file: read the first one's.
    if resolution.is_none()
        && site == StreamSite::Ohentai
        && let Ok(v) = crate::ohentai::video(client, &episodes[0].url).await
    {
        resolution = v.resolution;
    }
    // The others' players say: ask the first episode's. One that can't be
    // read (the site changed, say) has nothing to download: not offered.
    if resolution.is_none() && !matches!(site, StreamSite::Ohentai | StreamSite::Hstream) {
        match crate::sites::resolution(client, site, &episodes[0].url).await {
            Ok(r) => resolution = r,
            Err(e) => {
                tracing::warn!("{}: its player can't be read: {e:#}", site.name());
                return Ok(None);
            }
        }
    }
    Ok(Some(Found {
        site,
        episodes,
        resolution,
    }))
}

/// One episode to download.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Job {
    pub id: u64,
    pub episode: StreamEpisode,
    /// The show's title, for the file's name and the card.
    pub series: String,
    /// The show's folder in the library.
    pub folder: PathBuf,
    pub paused: bool,
    /// The finished file.
    #[serde(default)]
    pub file: Option<PathBuf>,
    /// Sites it failed at before (it's from another now).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tried: Vec<StreamSite>,
}

impl Job {
    /// "<Show> - 01", the file's name without its extension (fit for any
    /// system's file names: "Show: Part" is "Show - Part").
    pub fn stem(&self) -> String {
        let series: String = crate::remux::sanitize_filename(&self.series)
            .replace(": ", " - ")
            .chars()
            .map(|c| if "<>:\"/\\|?*".contains(c) { '_' } else { c })
            .collect();
        format!("{series} - {:02}", self.episode.episode)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Phase {
    /// Waiting for a free slot.
    Queued,
    /// Reading the episode's page.
    Starting,
    Downloading,
    Done,
    Paused,
    Failed(String),
}

#[derive(Clone, Debug)]
pub struct Live {
    pub phase: Phase,
    pub done: u64,
    /// The whole size, when the site says (an estimate for hstream.moe).
    pub total: Option<u64>,
    /// Bytes a second.
    pub speed: f64,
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

    pub fn fraction(&self) -> Option<f32> {
        match self.phase {
            Phase::Done => Some(1.0),
            _ => self
                .total
                .filter(|t| *t > 0)
                .map(|t| (self.done as f64 / t as f64).clamp(0.0, 1.0) as f32),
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

/// How many episodes download at once.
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

impl Manager {
    /// Load the jobs saved in `<state_dir>/streams.json` and carry on with
    /// the unfinished ones.
    pub fn load(
        state_dir: &Path,
        rt: tokio::runtime::Handle,
        notify: impl Fn() + Send + Sync + 'static,
    ) -> Arc<Self> {
        let http = reqwest::Client::builder()
            .user_agent(concat!("ichioshi/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(30))
            .read_timeout(Duration::from_secs(90))
            .build()
            .expect("failed to build the HTTP client");
        Self::load_with(state_dir, rt, notify, http)
    }

    fn load_with(
        state_dir: &Path,
        rt: tokio::runtime::Handle,
        notify: impl Fn() + Send + Sync + 'static,
        http: reqwest::Client,
    ) -> Arc<Self> {
        let file = state_dir.join("streams.json");
        let mut jobs: Vec<Job> = std::fs::read_to_string(&file)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        // Folders named as this system's files can't be (see
        // `Library::fix_folder_names`, which renames them on disk).
        if crate::fsutil::NAMES_NEED_CARE {
            for job in &mut jobs {
                job.folder = portable_folder(&job.folder);
            }
        }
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
                        total: None,
                        speed: 0.0,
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
        let queued: Vec<u64> = m
            .entries
            .lock()
            .unwrap()
            .iter()
            .filter(|e| e.live.lock().unwrap().phase == Phase::Queued)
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
                if let Some(dir) = self.file.parent() {
                    let _ = std::fs::create_dir_all(dir);
                }
                if let Err(e) = crate::fsutil::write_private(&self.file, &json) {
                    tracing::warn!("could not save {}: {e:#}", self.file.display());
                }
            }
            Err(e) => tracing::warn!("could not save the stream downloads: {e}"),
        }
    }

    /// Download an episode into `folder` (the show's), as
    /// "<series> - 01". The same episode isn't added twice.
    pub fn add(self: &Arc<Self>, episode: StreamEpisode, series: &str, folder: PathBuf) -> u64 {
        let id = {
            let mut entries = self.entries.lock().unwrap();
            if let Some(e) = entries
                .iter()
                .find(|e| e.job.episode.url == episode.url && e.job.folder == folder)
            {
                let id = e.job.id;
                let failed = matches!(e.live.lock().unwrap().phase, Phase::Failed(_));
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
                    episode,
                    series: series.to_owned(),
                    folder,
                    paused: false,
                    file: None,
                    tried: Vec::new(),
                },
                live: Arc::new(Mutex::new(Live {
                    phase: Phase::Queued,
                    done: 0,
                    total: None,
                    speed: 0.0,
                    note: None,
                })),
                cancel: Arc::default(),
            });
            self.save(&entries);
            id
        };
        self.start(id);
        id
    }

    pub fn views(&self) -> Vec<View> {
        self.entries
            .lock()
            .unwrap()
            .iter()
            .map(|e| View {
                job: e.job.clone(),
                live: e.live.lock().unwrap().clone(),
            })
            .collect()
    }

    pub fn pause(&self, id: u64) {
        let mut entries = self.entries.lock().unwrap();
        if let Some(e) = entries.iter_mut().find(|e| e.job.id == id) {
            if e.live.lock().unwrap().phase == Phase::Done {
                return;
            }
            e.job.paused = true;
            e.cancel.store(true, Ordering::Relaxed);
            e.live.lock().unwrap().phase = Phase::Paused;
        }
        self.save(&entries);
        drop(entries);
        (self.notify)();
    }

    /// Carry on with a paused (or failed) job.
    pub fn resume(self: &Arc<Self>, id: u64) {
        {
            let mut entries = self.entries.lock().unwrap();
            let Some(e) = entries.iter_mut().find(|e| e.job.id == id) else {
                return;
            };
            if e.live.lock().unwrap().active() {
                return;
            }
            e.job.paused = false;
            e.cancel = Arc::default();
            e.live.lock().unwrap().phase = Phase::Queued;
            self.save(&entries);
        }
        self.start(id);
    }

    /// A failed job's episode from another site: what it got of the one
    /// before goes, and it starts again.
    pub fn switch(self: &Arc<Self>, id: u64, episode: StreamEpisode) {
        {
            let mut entries = self.entries.lock().unwrap();
            let Some(e) = entries.iter_mut().find(|e| e.job.id == id) else {
                return;
            };
            if e.live.lock().unwrap().active() {
                return;
            }
            for f in self.files_of(&e.job) {
                if f.extension().is_some_and(|x| x == "part") {
                    let _ = std::fs::remove_file(&f);
                }
            }
            let was = e.job.episode.site;
            if !e.job.tried.contains(&was) {
                e.job.tried.push(was);
            }
            e.job.episode = episode;
            e.job.paused = false;
            e.cancel = Arc::default();
            *e.live.lock().unwrap() = Live {
                phase: Phase::Queued,
                done: 0,
                total: None,
                speed: 0.0,
                note: None,
            };
            self.save(&entries);
        }
        self.start(id);
    }

    /// Stop and forget a job. What of it was downloaded goes; its
    /// finished file stays, unless `delete_files`.
    pub fn remove(&self, id: u64, delete_files: bool) {
        let mut entries = self.entries.lock().unwrap();
        let Some(i) = entries.iter().position(|e| e.job.id == id) else {
            return;
        };
        let e = entries.remove(i);
        e.cancel.store(true, Ordering::Relaxed);
        for f in self.files_of(&e.job) {
            if delete_files || f.extension().is_some_and(|x| x == "part") {
                let _ = std::fs::remove_file(f);
            }
        }
        self.save(&entries);
        drop(entries);
        (self.notify)();
    }

    /// Stop everything (the app is closing); unfinished jobs carry on next time.
    pub fn stop(&self) {
        for e in self.entries.lock().unwrap().iter() {
            e.cancel.store(true, Ordering::Relaxed);
        }
    }

    /// A job's files on disk: the finished one, or partial ones.
    fn files_of(&self, job: &Job) -> Vec<PathBuf> {
        let stem = job.stem();
        let mut out: Vec<PathBuf> = job.file.iter().cloned().collect();
        if let Ok(dir) = std::fs::read_dir(&job.folder) {
            for f in dir.flatten() {
                let name = f.file_name().to_string_lossy().into_owned();
                if name.starts_with(&stem) && name.ends_with(".part") {
                    out.push(f.path());
                }
            }
        }
        out
    }

    fn entry(&self, id: u64) -> Option<(Job, Arc<Mutex<Live>>, Arc<AtomicBool>)> {
        self.entries
            .lock()
            .unwrap()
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
            let mut furthest = live.lock().unwrap().done;
            let mut refused = 0u32;
            let result = loop {
                match me.run(id, &live, &cancel).await {
                    Ok(file) => break Ok(file),
                    Err(e) if cancel.load(Ordering::Relaxed) => break Err(e),
                    Err(e) => {
                        let wait = if crate::net::passing(&e) {
                            let done = live.lock().unwrap().done;
                            let wait = retries.after(done > furthest);
                            furthest = furthest.max(done);
                            wait
                        } else {
                            refused += 1;
                            (refused < 3).then(|| {
                                if cfg!(test) {
                                    Duration::from_millis(50)
                                } else {
                                    Duration::from_secs(5 * u64::from(refused))
                                }
                            })
                        };
                        let Some(wait) = wait else { break Err(e) };
                        let again = crate::net::said_wait(wait);
                        tracing::warn!("stream download {id}: {e:#}; trying again {again}");
                        {
                            let mut l = live.lock().unwrap();
                            l.speed = 0.0;
                            l.note =
                                Some(format!("{}; trying again {again}", crate::net::brief(&e)));
                        }
                        (me.notify)();
                        crate::net::wait_unless(wait, &cancel).await;
                        live.lock().unwrap().note = None;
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
                    let mut entries = me.entries.lock().unwrap();
                    if let Some(e) = entries.iter_mut().find(|e| e.job.id == id) {
                        e.job.file = Some(file);
                    }
                    me.save(&entries);
                    drop(entries);
                    live.lock().unwrap().phase = Phase::Done;
                }
                Err(e) => live.lock().unwrap().phase = Phase::Failed(plainer(&format!("{e:#}"))),
            }
            (me.notify)();
        });
    }

    async fn run(&self, id: u64, live: &Mutex<Live>, cancel: &AtomicBool) -> Result<PathBuf> {
        let (job, _, _) = self.entry(id).ok_or_else(|| anyhow!("removed"))?;
        let set = |phase: Phase| {
            live.lock().unwrap().phase = phase;
            (self.notify)();
        };
        set(Phase::Starting);
        tokio::fs::create_dir_all(&job.folder)
            .await
            .with_context(|| format!("could not make {}", job.folder.display()))?;
        let stem = job.stem();
        let progress = |done: u64, total: Option<u64>, speed: f64| {
            let mut l = live.lock().unwrap();
            l.phase = Phase::Downloading;
            l.done = done;
            l.total = total.or(l.total);
            l.speed = speed;
            drop(l);
            (self.notify)();
        };
        match job.episode.site {
            StreamSite::PlutoTv
            | StreamSite::Tubi
            | StreamSite::TVer
            | StreamSite::Niconico
            | StreamSite::BilibiliTv
            | StreamSite::YouTube => {
                bail!("{} is streamed, not downloaded", job.episode.site.name())
            }
            StreamSite::AniPm | StreamSite::AniZone => {
                let started = std::time::Instant::now();
                crate::ddl::download(
                    &self.http,
                    &job.episode,
                    &job.folder.join(&stem),
                    cancel,
                    |done, total| {
                        let secs = started.elapsed().as_secs_f64().max(0.5);
                        progress(done, total, done as f64 / secs)
                    },
                )
                .await
            }
            StreamSite::ReAnime => {
                // The release's own file (its subtitles in it), under the
                // episode's name.
                let url = crate::reanime::link(&self.http, &job.episode.url, cancel).await?;
                let ext = crate::reanime::extension(&job.episode.title);
                let dest = job.folder.join(format!("{stem}.{ext}"));
                let len = crate::reanime::size_of(&self.http, &url, &job.episode.url).await?;
                crate::debrid::jobs::fetch(&self.http, &url, &dest, len, cancel, |have, speed| {
                    progress(have, Some(len), speed)
                })
                .await?;
                Ok(dest)
            }
            StreamSite::Ohentai => {
                let v = crate::ohentai::video(&self.http, &job.episode.url).await?;
                let len = v
                    .len
                    .ok_or_else(|| anyhow!("ohentai.org didn't say how big the video is"))?;
                let dest = job.folder.join(format!("{stem}.mp4"));
                let http = reqwest::Client::builder()
                    .user_agent(concat!("ichioshi/", env!("CARGO_PKG_VERSION")))
                    .default_headers(reqwest::header::HeaderMap::from_iter([(
                        reqwest::header::REFERER,
                        reqwest::header::HeaderValue::from_str(&v.referer).unwrap_or(
                            reqwest::header::HeaderValue::from_static(crate::ohentai::REFERER),
                        ),
                    )]))
                    .connect_timeout(Duration::from_secs(30))
                    .read_timeout(Duration::from_secs(90))
                    .build()?;
                crate::debrid::jobs::fetch(&http, &v.url, &dest, len, cancel, |have, speed| {
                    progress(have, Some(len), speed)
                })
                .await?;
                if let Some(subs) = &v.subtitles {
                    let ext = if subs.ends_with(".vtt") { "vtt" } else { "srt" };
                    match self.http.get(subs).send().await {
                        Ok(r) if r.status().is_success() => {
                            if let Ok(bytes) = r.bytes().await {
                                let _ = tokio::fs::write(
                                    job.folder.join(format!("{stem}.en.{ext}")),
                                    bytes,
                                )
                                .await;
                            }
                        }
                        _ => {}
                    }
                }
                Ok(dest)
            }
            StreamSite::HanimeTv
            | StreamSite::OppaiStream
            | StreamSite::HentaiHaven
            | StreamSite::Hentaimama
            | StreamSite::HanimeRed => {
                let started = std::time::Instant::now();
                crate::sites::download(
                    &self.http,
                    job.episode.site,
                    &job.episode.url,
                    &job.folder.join(&stem),
                    cancel,
                    |done, total| {
                        let secs = started.elapsed().as_secs_f64().max(0.5);
                        progress(done, total, done as f64 / secs)
                    },
                )
                .await
            }
            StreamSite::Hstream => {
                let dest = job
                    .folder
                    .join(format!("{stem}.{}", crate::hstream::EXTENSION));
                let started = std::time::Instant::now();
                let file = crate::hstream::download(
                    &self.http,
                    &job.episode.url,
                    &dest,
                    cancel,
                    |done, total| {
                        let secs = started.elapsed().as_secs_f64().max(0.5);
                        progress(done, total, done as f64 / secs)
                    },
                )
                .await?;
                Ok(file)
            }
        }
        .map_err(|e: anyhow::Error| {
            if cancel.load(Ordering::Relaxed) {
                anyhow!("cancelled")
            } else {
                e
            }
        })
        .and_then(|file: PathBuf| {
            if file.exists() {
                Ok(file)
            } else {
                bail!("{} wasn't written", file.display())
            }
        })
    }
}

/// `folder` with its own name made portable (its parents are the
/// library's, which you chose).
fn portable_folder(folder: &Path) -> PathBuf {
    match folder.file_name().and_then(|n| n.to_str()) {
        Some(name) => {
            let fixed = crate::fsutil::portable_name(name);
            if fixed.is_empty() || fixed == name {
                folder.to_owned()
            } else {
                folder.with_file_name(fixed)
            }
        }
        None => folder.to_owned(),
    }
}

/// A failure said plainly: a host whose name no longer resolves is gone,
/// not "failed to lookup address information".
fn plainer(e: &str) -> String {
    let gone = [
        "No address associated with hostname",
        "Name or service not known",
        "nodename nor servname",
    ]
    .iter()
    .any(|m| e.contains(m));
    if !gone {
        return e.to_owned();
    }
    let host = e
        .split("://")
        .nth(1)
        .and_then(|rest| rest.split(['/', ':', ')', ' ']).next())
        .filter(|h| !h.is_empty());
    match host {
        Some(h) => format!("its video server ({h}) doesn't exist any more: the site can't give it"),
        None => format!("a server it needs doesn't exist any more ({e})"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jobs_folders_named_portably() {
        assert_eq!(
            portable_folder(Path::new("/lib/Who Came Home!?")),
            Path::new("/lib/Who Came Home!_")
        );
        assert_eq!(
            portable_folder(Path::new("/lib/Plain")),
            Path::new("/lib/Plain")
        );
    }

    #[test]
    fn names_files_like_remuxes_and_ranks_sites() {
        let job = Job {
            id: 1,
            episode: StreamEpisode {
                site: StreamSite::Ohentai,
                episode: 3,
                url: "https://ohentai.org/detail.php?vid=NDYx".into(),
                title: "Kuroinu - Episode 3".into(),
            },
            series: "Kuroinu: Kedakaki Seijo".into(),
            folder: PathBuf::from("/lib/Kuroinu"),
            paused: false,
            file: None,
            tried: Vec::new(),
        };
        let stem = job.stem();
        assert!(stem.ends_with(" - 03"), "{stem}");
        assert!(!stem.contains(':'));
        assert_eq!(
            crate::title::episode_of_file(&format!("{stem}.mp4")),
            Some(3)
        );
        assert!(StreamSite::Hstream.preference() > StreamSite::Ohentai.preference());
        assert!(StreamSite::OppaiStream.preference() > StreamSite::Hentaimama.preference());
        let mut prefs: Vec<u8> = StreamSite::ALL.iter().map(|s| s.preference()).collect();
        prefs.dedup();
        assert_eq!(prefs.len(), StreamSite::ALL.len());
        assert!(StreamSite::ALL.iter().all(|s| s.preference() > 0));
    }

    /// A ReAnime episode: readied there, then its file fetched by the link
    /// it gives, kept as the release made it (an .mkv) under the episode's
    /// name.
    #[test]
    fn downloads_reanime_files() {
        let _net = crate::mock_http::mocked();
        use crate::mock_http::{Resp, mock, reply};
        use serde_json::json;
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                *crate::reanime::BASE.lock().unwrap() = None;
            }
        }
        let rt = tokio::runtime::Runtime::new().unwrap();
        let prepared = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let asks = prepared.clone();
        let server = rt.block_on(mock(move |req| {
            let path = req.target.split('?').next().unwrap();
            match (req.method.as_str(), path) {
                ("POST", "/api/v1/downloads/d2/prepare") => {
                    // Ready the second time it's asked.
                    let n = asks.fetch_add(1, Ordering::Relaxed);
                    reply(200, json!({"status": if n == 0 { "PREPARING" } else { "READY" }}))
                }
                ("GET", "/api/v1/downloads/d2/link") => reply(
                    200,
                    json!({"download_url": format!("{}/files/d2", crate::reanime::BASE.lock().unwrap().clone().unwrap())}),
                ),
                (_, "/files/d2") => Resp::binary(200, b"matroska episode".to_vec()),
                other => panic!("unexpected {other:?}"),
            }
        }));
        *crate::reanime::BASE.lock().unwrap() = Some(server);
        let _reset = Reset;
        let state = tempfile::tempdir().unwrap();
        let lib = tempfile::tempdir().unwrap();
        let folder = lib.path().join("Ink Road");
        let manager = Manager::load_with(
            state.path(),
            rt.handle().clone(),
            || {},
            reqwest::Client::new(),
        );
        manager.add(
            StreamEpisode {
                site: StreamSite::ReAnime,
                episode: 2,
                url: "d2".into(),
                title: "Ink.Road.S01E02.1080p.CR.WEB-DL.AAC2.0.H.264-VARYG.mkv".into(),
            },
            "Ink Road",
            folder.clone(),
        );
        let file = folder.join("Ink Road - 02.mkv");
        let started = std::time::Instant::now();
        while !file.exists() {
            assert!(
                started.elapsed() < Duration::from_secs(30),
                "it never came: {:?}",
                manager
                    .views()
                    .iter()
                    .map(|v| format!("{v:?}"))
                    .collect::<Vec<_>>()
            );
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(std::fs::read(&file).unwrap(), b"matroska episode");
        assert!(prepared.load(Ordering::Relaxed) >= 2, "readied first");
    }

    /// A host whose name is gone, said so; other failures as they were.
    #[test]
    fn says_a_gone_server_plainly() {
        let e = "couldn't reach the site (https://video.example.top/x/c_000.jpg): error sending \
                 request for url (https://video.example.top/x/c_000.jpg): client error \
                 (Connect): dns error: failed to lookup address information: No address \
                 associated with hostname";
        assert_eq!(
            plainer(e),
            "its video server (video.example.top) doesn't exist any more: the site can't give it"
        );
        assert_eq!(plainer("HTTP 500"), "HTTP 500");
    }

    /// A failed job switched to another source: what it had goes, it
    /// starts again from there, and it remembers where it failed.
    #[test]
    fn switches_a_failed_job_to_another_source() {
        let _net = crate::mock_http::mocked();
        use crate::mock_http::{Resp, mock, reply};
        use serde_json::json;
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                *crate::reanime::BASE.lock().unwrap() = None;
            }
        }
        let rt = tokio::runtime::Runtime::new().unwrap();
        let server = rt.block_on(mock(|req| {
            let path = req.target.split('?').next().unwrap();
            match (req.method.as_str(), path) {
                ("POST", "/api/v1/downloads/gone/prepare") => {
                    reply(503, json!({"error": "TUS server is unreachable"}))
                }
                ("POST", "/api/v1/downloads/here/prepare") => {
                    reply(200, json!({"status": "READY"}))
                }
                ("GET", "/api/v1/downloads/here/link") => reply(
                    200,
                    json!({"download_url": format!("{}/files/here",
                        crate::reanime::BASE.lock().unwrap().clone().unwrap())}),
                ),
                (_, "/files/here") => Resp::binary(200, b"the episode".to_vec()),
                other => panic!("unexpected {other:?}"),
            }
        }));
        *crate::reanime::BASE.lock().unwrap() = Some(server);
        let _reset = Reset;
        let state = tempfile::tempdir().unwrap();
        let lib = tempfile::tempdir().unwrap();
        let folder = lib.path().join("Ink Road");
        let manager = Manager::load_with(
            state.path(),
            rt.handle().clone(),
            || {},
            reqwest::Client::new(),
        );
        let ep = |url: &str| StreamEpisode {
            site: StreamSite::ReAnime,
            episode: 4,
            url: url.into(),
            title: "Ink.Road.S01E04.mkv".into(),
        };
        let id = manager.add(ep("gone"), "Ink Road", folder.clone());
        let started = std::time::Instant::now();
        while !matches!(manager.views()[0].live.phase, Phase::Failed(_)) {
            assert!(
                started.elapsed() < Duration::from_secs(60),
                "it never failed"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("Ink Road - 04.mkv.part"), b"half").unwrap();

        manager.switch(id, ep("here"));
        let file = folder.join("Ink Road - 04.mkv");
        let started = std::time::Instant::now();
        while !file.exists() {
            assert!(started.elapsed() < Duration::from_secs(30), "it never came");
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(std::fs::read(&file).unwrap(), b"the episode");
        let job = &manager.views()[0].job;
        assert_eq!(
            (job.episode.url.as_str(), job.tried.as_slice()),
            ("here", &[StreamSite::ReAnime][..])
        );
    }
}
