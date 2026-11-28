//! Manga in the app: their library (apart from anime's), their pages
//! (AniList's details, your lists, what AniList's users recommend), and
//! adding and removing them.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::{App, Msg, Origin, Page, Waker};
use crate::browse::Media;
use crate::manga::files::LocalBook;
use crate::manga::jobs::Manager;
use crate::manga::{MangaLibrary, MangaSeries};
use crate::media::MediaKind;

/// How often the manga page's folder is looked in again.
const RESCAN: Duration = Duration::from_secs(4);

pub(super) struct MangaState {
    pub(super) library: MangaLibrary,
    /// Chapters being saved.
    pub(super) jobs: Arc<Manager>,
    /// What's in each manga's folder, and when it was looked in.
    local: HashMap<u64, (Vec<LocalBook>, Instant)>,
    /// Finished volume torrents being taken off the list.
    finishing: std::collections::HashSet<String>,
}

impl MangaState {
    pub(super) fn load(state_dir: &Path, rt: tokio::runtime::Handle, ctx: Waker) -> Self {
        Self {
            library: MangaLibrary::load(state_dir.join("manga-library.json")),
            jobs: Manager::load(state_dir, rt, move || ctx.request_repaint()),
            local: HashMap::new(),
            finishing: Default::default(),
        }
    }

    /// What's in a manga's folder (as last looked).
    pub(super) fn local(&self, id: u64) -> &[LocalBook] {
        self.local.get(&id).map_or(&[], |(b, _)| b.as_slice())
    }

    /// A chapter (or volume) of a manga on disk.
    pub(super) fn local_book(&self, id: u64, key: &str) -> Option<&LocalBook> {
        self.local(id).iter().find(|b| b.key == key)
    }

    /// Look in a manga's folder (now, or if it's a while since).
    pub(super) fn rescan(&mut self, id: u64, now: bool) {
        if !now
            && self
                .local
                .get(&id)
                .is_some_and(|(_, at)| at.elapsed() < RESCAN)
        {
            return;
        }
        let books = self
            .library
            .find(id)
            .map(|s| crate::manga::files::scan(&s.folder))
            .unwrap_or_default();
        self.local.insert(id, (books, Instant::now()));
    }
}

/// A manga's page.
#[derive(Clone, Debug)]
pub(super) struct MangaPage {
    /// As AniList listed it (or the library has it).
    pub(super) media: Media,
    pub(super) origin: Origin,
    /// The manga page it was opened from (a recommendation): Back goes
    /// there.
    pub(super) back: Option<Box<MangaPage>>,
    /// Its volumes on Nyaa.
    pub(super) volumes: VolumeSearch,
}

/// A manga's volumes as torrents (Nyaa's literature, Sukebei's manga for
/// 18+ ones), searched by its title.
#[derive(Clone, Debug, Default)]
pub(super) struct VolumeSearch {
    pub(super) query: String,
    pub(super) results: Vec<crate::nyaa::NyaaItem>,
    pub(super) loading: bool,
    pub(super) searched: bool,
    pub(super) error: Option<String>,
    seq: u64,
}

#[derive(Clone, Debug)]
pub(super) enum MangaAction {
    /// A manga in the library: its page.
    OpenSaved(u64),
    /// One the manga page shown recommends: its page, Back coming back.
    Recommended(Box<Media>),
    /// The page's manga, into the library.
    Add,
    /// Out of the library.
    Remove(u64),
    /// A chapter saved to read offline (by its key).
    Save {
        id: u64,
        key: String,
    },
    /// Every chapter not read or saved yet.
    SaveUnread(u64),
    JobPause(u64),
    JobResume(u64),
    JobRemove {
        job: u64,
        delete_files: bool,
    },
    /// Files to add to a manga's folder (.cbz, .zip): chosen (desktop).
    AddFiles(u64),
    /// The page's volume search, again (its query as typed).
    SearchVolumes,
    /// A volume torrent's files to choose from (by its place in the results).
    ChooseVolume(usize),
}

/// What a chapter only on disk is known by (its ID starts so).
pub(super) use crate::mangadex::LOCAL;

/// The manga folder's default: Documents/Manga (a phone says where).
pub(super) fn default_manga_dir() -> PathBuf {
    if cfg!(test) {
        return std::env::temp_dir().join("ichioshi-test-manga");
    }
    if let Some(dir) = std::env::var_os("ICHIOSHI_MANGA_DIR") {
        return PathBuf::from(dir);
    }
    dirs::document_dir()
        .or_else(|| dirs::home_dir().map(|h| h.join("Documents")))
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Manga")
}

/// A manga in the library, as AniList would list it.
pub(super) fn media_of(s: &MangaSeries) -> Media {
    let d = s.details.as_ref();
    Media {
        id: s.anilist_id,
        kind: MediaKind::Manga,
        id_mal: d.and_then(|d| d.id_mal),
        english: s.english.clone(),
        romaji: s.romaji.clone(),
        native: d.and_then(|d| d.native.clone()),
        cover: s.cover.clone().or(d.and_then(|d| d.cover.clone())),
        banner: d.and_then(|d| d.banner.clone()),
        format: s.format.clone().or(d.and_then(|d| d.format.clone())),
        chapters: s.chapter_count(),
        volumes: s.volumes.or(d.and_then(|d| d.volumes)),
        country: s.country.clone().or(d.and_then(|d| d.country.clone())),
        status: d.and_then(|d| d.status.clone()),
        year: s.year.or(d.and_then(|d| d.year)),
        score: d.and_then(|d| d.score),
        genres: d.map(|d| d.genres.clone()).unwrap_or_default(),
        adult: s.adult,
        ..Default::default()
    }
}

/// A manga's facts on its page: its score, what it is, how far it's got,
/// its chapters and volumes, its year.
pub(super) fn facts(m: &Media, d: Option<&crate::library::Details>) -> String {
    let mut facts = Vec::new();
    if let Some(score) = m.score.or(d.and_then(|d| d.score)) {
        facts.push(format!("★ {score}%"));
    }
    let format = m.format.clone().or(d.and_then(|d| d.format.clone()));
    let country = m.country.clone().or(d.and_then(|d| d.country.clone()));
    facts.push(crate::manga::library::kind_name(format.as_deref(), country.as_deref()).to_owned());
    if let Some(status) = m.status.clone().or(d.and_then(|d| d.status.clone())) {
        facts.push(
            match status.as_str() {
                "FINISHED" => "Finished",
                "RELEASING" => "Releasing",
                "NOT_YET_RELEASED" => "Not out yet",
                "CANCELLED" => "Cancelled",
                "HIATUS" => "On hiatus",
                other => other,
            }
            .to_owned(),
        );
    }
    let chapters = m.chapters.or(d.and_then(|d| d.chapters));
    let volumes = m.volumes.or(d.and_then(|d| d.volumes));
    match (chapters, volumes) {
        (Some(c), Some(v)) => facts.push(format!("{c} chapters in {v} volumes")),
        (Some(c), None) => facts.push(format!("{c} chapters")),
        (None, Some(v)) => facts.push(format!("{v} volumes")),
        (None, None) => {}
    }
    if let Some(year) = m.year.or(d.and_then(|d| d.year)) {
        facts.push(year.to_string());
    }
    facts.join("   ·   ")
}

impl App {
    pub(super) fn manga_action(&mut self, action: MangaAction) {
        match action {
            MangaAction::OpenSaved(id) => {
                if let Some(s) = self.manga.library.find(id) {
                    let media = media_of(s);
                    self.open_manga(media, Origin::Library);
                }
            }
            MangaAction::Recommended(media) => {
                let back = match std::mem::replace(&mut self.page, Page::Home) {
                    Page::Manga(mp) => Some(Box::new(mp)),
                    other => {
                        self.page = other;
                        None
                    }
                };
                let origin = back.as_ref().map_or(Origin::Discover, |b| b.origin);
                self.page = Page::Manga(MangaPage {
                    media: *media,
                    origin,
                    back,
                    volumes: VolumeSearch::default(),
                });
            }
            MangaAction::Add => {
                let Page::Manga(mp) = &self.page else { return };
                let mut media = mp.media.clone();
                // What AniList's details add (chapters it didn't list).
                if let Some(d) = self.details(media.id) {
                    media.chapters = media.chapters.or(d.chapters);
                    media.volumes = media.volumes.or(d.volumes);
                    media.country = media.country.or(d.country.clone());
                }
                let root = self.settings.manga_dir.clone();
                let details = self.pages.details.remove(&media.id);
                let s = self.manga.library.add(&media, &root);
                if s.details.is_none() {
                    s.details = details;
                }
                let title = s.title().to_owned();
                self.manga.library.save_or_warn();
                self.set_info(format!("{title} is in your manga library"));
            }
            MangaAction::Save { id, key } => {
                let chapter = self
                    .reader
                    .contents(id)
                    .into_iter()
                    .find(|c| c.key() == key);
                if let Some(c) = chapter {
                    self.save_chapters(id, vec![c]);
                }
            }
            MangaAction::SaveUnread(id) => {
                let s = self.manga.library.find(id);
                let unread: Vec<crate::mangadex::Chapter> = self
                    .reader
                    .contents(id)
                    .into_iter()
                    .filter(|c| c.external.is_none() && !c.id.starts_with(LOCAL))
                    .filter(|c| self.manga.local_book(id, &c.key()).is_none())
                    .filter(|c| !s.is_some_and(|s| s.read.get(&c.key()).is_some_and(|m| m.done)))
                    .collect();
                let n = unread.len();
                self.save_chapters(id, unread);
                self.set_info(format!("Saving {n} chapters"));
            }
            MangaAction::JobPause(job) => self.manga.jobs.pause(job),
            MangaAction::JobResume(job) => self.manga.jobs.resume(job),
            MangaAction::JobRemove { job, delete_files } => {
                self.manga.jobs.remove(job, delete_files)
            }
            MangaAction::SearchVolumes => self.search_volumes(),
            MangaAction::ChooseVolume(i) => {
                let Page::Manga(mp) = &self.page else { return };
                let Some(item) = mp.volumes.results.get(i).cloned() else {
                    return;
                };
                if !self.usenet.active()
                    && let Err(why) = self.download_ready()
                {
                    self.set_error(why);
                    return;
                }
                if self.manga.library.find(mp.media.id).is_none() {
                    self.manga_action(MangaAction::Add);
                }
                self.fetch_listing(item.torrent(), Some(item.info_hash.clone()), item.title);
            }
            MangaAction::AddFiles(id) => {
                let Some(folder) = self.manga.library.find(id).map(|s| s.folder.clone()) else {
                    return;
                };
                let start = dirs::download_dir().unwrap_or_else(|| folder.clone());
                self.spawn(async move {
                    let paths = crate::pick::files(
                        "Add chapters or volumes",
                        ("Comic books", &["cbz", "zip"]),
                        &start,
                    )
                    .await;
                    Msg::MangaFilesPicked { id, paths }
                });
            }
            MangaAction::Remove(id) => {
                if let Some(s) = self.manga.library.remove(id) {
                    // Its details stay for its page.
                    if let Some(d) = s.details.clone() {
                        self.pages.details.insert(id, d);
                    }
                    self.set_info(format!("{} is out of your manga library", s.title()));
                }
            }
        }
    }

    /// A manga's page (where it was opened from, for Back).
    pub(super) fn open_manga(&mut self, media: Media, origin: Origin) {
        self.cancel_listing();
        // The library's copy knows more (its details).
        let media = match self.manga.library.find(media.id) {
            Some(s) => Media {
                score: media.score.or(s.details.as_ref().and_then(|d| d.score)),
                ..media_of(s)
            },
            None => media,
        };
        self.page = Page::Manga(MangaPage {
            media,
            origin,
            back: None,
            volumes: VolumeSearch::default(),
        });
    }

    /// Back from a manga's page: the manga it was opened from, else where.
    pub(super) fn manga_back(&mut self) {
        let Page::Manga(mp) = std::mem::replace(&mut self.page, Page::Home) else {
            return;
        };
        self.page = match (mp.back, mp.origin) {
            (Some(b), _) => Page::Manga(*b),
            (None, Origin::Discover | Origin::Calendar) => Page::Discover,
            (None, Origin::Results) => Page::Results,
            (None, Origin::Library) => Page::Home,
        };
    }

    /// Whether an AniList ID is a manga's (in the manga library, or its
    /// page open).
    pub(super) fn manga_known(&self, id: u64) -> bool {
        self.manga.library.find(id).is_some()
            || matches!(&self.page, Page::Manga(mp) if mp.media.id == id)
    }

    /// How many chapters a manga has, if anyone knows.
    pub(super) fn chapter_count(&self, id: u64) -> Option<u32> {
        let shown = match &self.page {
            Page::Manga(mp) if mp.media.id == id => mp.media.chapters,
            _ => None,
        };
        self.manga
            .library
            .find(id)
            .and_then(MangaSeries::chapter_count)
            .or_else(|| self.pages.details.get(&id).and_then(|d| d.chapters))
            .or(shown)
    }

    /// Chapters into the save queue (the manga into the library first).
    fn save_chapters(&mut self, id: u64, chapters: Vec<crate::mangadex::Chapter>) {
        if self.manga.library.find(id).is_none()
            && matches!(&self.page, Page::Manga(mp) if mp.media.id == id)
        {
            self.manga_action(MangaAction::Add);
        }
        let Some(s) = self.manga.library.find(id) else {
            return;
        };
        let (title, folder, rtl) = (s.title().to_owned(), s.folder.clone(), s.reading().1);
        for c in chapters {
            if c.external.is_none() && !c.id.starts_with(LOCAL) {
                self.manga.jobs.add(id, &title, c, folder.clone(), rtl);
            }
        }
    }

    /// Files chosen for a manga's folder: copied in (.cbz and .zip as
    /// they are; a name already there isn't copied over).
    pub(super) fn import_manga_files(&mut self, id: u64, paths: Vec<PathBuf>) {
        let Some(folder) = self.manga.library.find(id).map(|s| s.folder.clone()) else {
            return;
        };
        if paths.is_empty() {
            return;
        }
        let mut added = 0;
        let mut failed = Vec::new();
        for p in paths {
            let Some(name) = p.file_name() else { continue };
            let name = crate::engine::sanitize_folder_name(&name.to_string_lossy());
            let to = folder.join(&name);
            if to.exists() {
                continue;
            }
            match std::fs::create_dir_all(&folder).and_then(|()| std::fs::copy(&p, &to)) {
                Ok(_) => added += 1,
                Err(e) => failed.push(format!("{name}: {e}")),
            }
        }
        self.manga.rescan(id, true);
        if failed.is_empty() {
            self.set_info(format!("Added {added} to {}", folder.display()));
        } else {
            self.set_error(format!("Couldn't add {}", failed.join("; ")));
        }
    }

    /// Search for the manga page's volumes (by its title, the first time).
    fn search_volumes(&mut self) {
        let Page::Manga(mp) = &mut self.page else {
            return;
        };
        if mp.volumes.query.trim().is_empty() {
            mp.volumes.query = mp
                .media
                .english
                .clone()
                .or(mp.media.romaji.clone())
                .unwrap_or_default();
        }
        let query = mp.volumes.query.trim().to_owned();
        if query.is_empty() {
            return;
        }
        // 18+ manga are on Sukebei.
        let site = if mp.media.adult {
            crate::nyaa::Site::Sukebei
        } else {
            crate::nyaa::Site::Nyaa
        };
        mp.volumes.seq += 1;
        mp.volumes.loading = true;
        mp.volumes.searched = true;
        mp.volumes.error = None;
        let seq = mp.volumes.seq;
        let client = self.http.clone();
        self.spawn(async move {
            let result =
                crate::nyaa::search_in(&client, site, crate::nyaa::literature(site), &query)
                    .await
                    .map_err(|e| format!("{e:#}"));
            Msg::Volumes { seq, result }
        });
    }

    pub(super) fn handle_volumes(
        &mut self,
        seq: u64,
        result: Result<Vec<crate::nyaa::NyaaItem>, String>,
    ) {
        let Page::Manga(mp) = &mut self.page else {
            return;
        };
        if mp.volumes.seq != seq {
            return;
        }
        mp.volumes.loading = false;
        match result {
            Ok(items) => mp.volumes.results = items,
            Err(e) => mp.volumes.error = Some(e),
        }
    }

    /// A volume torrent's files, to choose: its pages' files ticked (.cbz,
    /// .zip and pictures; all of them when there are none), into the
    /// manga's folder.
    pub(super) fn choose_manga_files(
        &mut self,
        listing: crate::engine::Listing,
        subtitle: String,
        nzbs: Vec<crate::usenet::indexers::NzbLink>,
    ) {
        let Page::Manga(mp) = std::mem::replace(&mut self.page, Page::Home) else {
            return;
        };
        let folder = self
            .manga
            .library
            .find(mp.media.id)
            .map(|s| s.folder.clone());
        let manga_file = |p: &str| {
            let lower = p.to_ascii_lowercase();
            lower.ends_with(".cbz") || lower.ends_with(".zip") || crate::manga::files::is_image(p)
        };
        let mut page = super::FilesPage::new(listing, None, subtitle);
        let wanted: Vec<bool> = page.rows.iter().map(|r| manga_file(&r.label)).collect();
        if wanted.iter().any(|w| *w) {
            page.checked = wanted;
        }
        page.nzbs = nzbs;
        page.folder = folder;
        page.manga = Some(Box::new(mp));
        self.page = Page::Files(page);
    }

    /// Every tick: the manga page's folder looked in now and then (and as
    /// chapters finish saving); its volumes searched for once.
    pub(super) fn manga_tick(&mut self) {
        self.tidy_manga_torrents();
        if let Page::Manga(mp) = &self.page
            && !mp.volumes.searched
        {
            self.search_volumes();
        }
        let Page::Manga(mp) = &self.page else { return };
        let id = mp.media.id;
        if self.manga.library.find(id).is_none() {
            return;
        }
        let saved = self
            .manga
            .jobs
            .views()
            .iter()
            .filter(|v| v.job.anilist == id && v.live.phase == crate::manga::jobs::Phase::Done)
            .count();
        let known = self.manga.local(id).len();
        self.manga.rescan(id, saved > known);
    }

    /// Volume torrents finished in a manga's folder: off the list (their
    /// files stay where they are, read from there; never seeded).
    fn tidy_manga_torrents(&mut self) {
        let Some(engine) = self.engine() else { return };
        let root = self.settings.manga_dir.clone();
        for (id, handle) in engine.torrents() {
            let stats = handle.stats();
            if !stats.finished
                || matches!(
                    stats.state,
                    librqbit::TorrentStatsState::Initializing { .. }
                )
                || !handle.output_folder().starts_with(&root)
            {
                continue;
            }
            let hash = handle.info_hash().as_string();
            if !self.manga.finishing.insert(hash) {
                continue;
            }
            let (engine, ctx) = (engine.clone(), self.ctx.clone());
            self.rt.spawn(async move {
                if let Err(e) = engine.remove(id, false).await {
                    tracing::warn!("taking a finished volume torrent off the list: {e:#}");
                }
                ctx.request_repaint();
            });
            if let Page::Manga(mp) = &self.page {
                let id = mp.media.id;
                self.manga.rescan(id, true);
            }
        }
    }

    /// Whether manga lists are wanted: manga shown, or some in the library.
    pub(super) fn wants_manga_lists(&self) -> bool {
        self.kind() == MediaKind::Manga || !self.manga.library.series.is_empty()
    }
}
