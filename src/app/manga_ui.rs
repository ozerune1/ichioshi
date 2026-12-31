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
/// How long a manga's torrents found are kept before they're looked for
/// again (when the search failed: tried again sooner).
const FOUND_FOR: Duration = Duration::from_secs(6 * 60 * 60);
const RETRY_LOOK: Duration = Duration::from_secs(5 * 60);

pub(super) struct MangaState {
    pub(super) library: MangaLibrary,
    /// Chapters being saved.
    pub(super) jobs: Arc<Manager>,
    /// What's in each manga's folder, and when it was looked in.
    local: HashMap<u64, (Vec<LocalBook>, Instant)>,
    /// Volumes a torrent is still writing: not there to read yet.
    writing: std::collections::HashSet<PathBuf>,
    /// Finished volume torrents being taken off the list.
    finishing: std::collections::HashSet<String>,
    /// Volume torrents to take files from, in turn; the one being read
    /// (by its listing's number).
    torrents: std::collections::VecDeque<AutoTorrent>,
    fetching: Option<(u64, AutoTorrent)>,
    /// A save asked for while the manga's torrents were being searched:
    /// done once they're in (a chapter's key, or all unread).
    save_after_search: Option<(u64, SaveWhat)>,
    /// What torrents are getting for each manga (its AniList ID, the
    /// torrent's info hash, what of it), until they're done.
    coming: Vec<(u64, String, crate::manga::volumes::Want)>,
    /// Manga whose chapters are saved once their volumes coming are here.
    /// (And whether read ones are saved too.)
    after_volumes: std::collections::BTreeMap<u64, bool>,
    /// Volumes opened out in their manga's list (its ID, the volume's key).
    open_volumes: std::collections::HashSet<(u64, String)>,
    /// Each manga's own torrents, as last looked for (none: the search
    /// failed), and when.
    found: HashMap<u64, (Option<Vec<crate::nyaa::NyaaItem>>, Instant)>,
    /// A search for a manga's torrents under way (not its page's), and
    /// when the last began.
    looking: Option<u64>,
    last_look: Option<Instant>,
}

/// A torrent to take a manga's files from, by itself.
#[derive(Clone, Debug)]
pub(super) struct AutoTorrent {
    anilist: u64,
    item: crate::nyaa::NyaaItem,
    /// What of it: its volumes, its chapters, or both (one download of
    /// it, however many picked it).
    wants: Vec<crate::manga::volumes::Want>,
    folder: PathBuf,
    /// MangaDex's chapters it stands for: saved from there if it can't be
    /// had.
    fallback: Vec<crate::mangadex::Chapter>,
}

/// What saving a manga takes: torrents first (most complete, best made),
/// MangaDex for what none has.
pub(super) struct SavePlan {
    torrents: Vec<(crate::manga::volumes::Pick, Vec<crate::mangadex::Chapter>)>,
    mangadex: Vec<crate::mangadex::Chapter>,
    /// The chapters wait for the volumes coming (nobody says which they
    /// hold; their pages will).
    later: bool,
}

impl MangaState {
    pub(super) fn load(state_dir: &Path, rt: tokio::runtime::Handle, ctx: Waker) -> Self {
        Self {
            library: MangaLibrary::load(state_dir.join("manga-library.json")),
            jobs: Manager::load(state_dir, rt, move || ctx.request_repaint()),
            local: HashMap::new(),
            writing: Default::default(),
            finishing: Default::default(),
            torrents: Default::default(),
            fetching: None,
            save_after_search: None,
            coming: Vec::new(),
            after_volumes: Default::default(),
            open_volumes: Default::default(),
            found: HashMap::new(),
            looking: None,
            last_look: None,
        }
    }

    /// Whether a volume's opened out in its manga's list.
    pub(super) fn volume_open(&self, id: u64, key: &str) -> bool {
        self.open_volumes.contains(&(id, key.to_owned()))
    }

    /// A manga's own torrents, once they've been looked for.
    pub(super) fn found(&self, id: u64) -> Option<&[crate::nyaa::NyaaItem]> {
        self.found.get(&id).and_then(|(f, _)| f.as_deref())
    }

    /// What's in a manga's folder (as last looked).
    pub(super) fn local(&self, id: u64) -> &[LocalBook] {
        self.local.get(&id).map_or(&[], |(b, _)| b.as_slice())
    }

    /// A chapter (or volume) of a manga on disk.
    pub(super) fn local_book(&self, id: u64, key: &str) -> Option<&LocalBook> {
        self.local(id).iter().find(|b| b.key == key)
    }

    /// What's in a manga's folder, looked at elsewhere (the Storage page
    /// measures it).
    pub(super) fn know_local(&mut self, id: u64, mut books: Vec<LocalBook>) {
        // (Not those a torrent is still writing.)
        books.retain(|b| !self.writing.iter().any(|f| f.starts_with(&b.path)));
        self.local.insert(id, (books, Instant::now()));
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
        self.know_local(id, books);
    }
}

/// What a series' "Add files…" takes.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Importable {
    /// The picker's title.
    pub(crate) title: &'static str,
    /// What they are ("E-books").
    pub(crate) name: &'static str,
    pub(crate) extensions: &'static [&'static str],
    /// Their media types (for the phone's picker).
    pub(crate) mimes: &'static [&'static str],
}

impl Importable {
    /// Whether a file of this name is one.
    pub(crate) fn takes(&self, name: &str) -> bool {
        let lower = name.to_ascii_lowercase();
        self.extensions
            .iter()
            .any(|x| lower.ends_with(&format!(".{x}")))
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

/// What a chapter's (or volume's) mark by hand is kept by: a volume's
/// number ("v3", wherever its row is from), else its key.
pub(super) fn mark_key(c: &crate::mangadex::Chapter) -> String {
    match (&c.number, c.volume_number()) {
        (None, Some(v)) => format!("v{v}"),
        _ => c.key(),
    }
}

/// What's saved: one chapter (by its key), every one not read, or every
/// one not saved yet.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum SaveWhat {
    One(String),
    Unread,
    All,
}

#[derive(Clone, Debug)]
pub(super) enum MangaAction {
    /// A manga in the library: its page.
    OpenSaved(u64),
    /// One the manga page shown recommends: its page, Back coming back.
    Recommended(Box<Media>),
    /// The page's manga, into the library.
    Add,
    /// Out of the library, with its files and downloads.
    Remove(u64),
    /// A volume's chapters shown under it, or not.
    ToggleVolume {
        id: u64,
        key: String,
    },
    /// That, asked first if it has files or downloads here.
    AskRemove(u64),
    /// A chapter or volume saved here (by its key) deleted, asked first:
    /// what's been read of it is kept.
    AskDelete {
        id: u64,
        key: String,
    },
    /// That, once asked.
    Delete {
        id: u64,
        key: String,
    },
    /// A chapter saved to read offline (by its key).
    Save {
        id: u64,
        key: String,
    },
    /// These, from the site each is on (the calendar's).
    SaveChapters {
        id: u64,
        chapters: Vec<crate::mangadex::Chapter>,
    },
    /// Every chapter not read or saved yet.
    SaveUnread(u64),
    /// Every chapter not saved yet, read or not.
    SaveAll(u64),
    /// A chapter or volume (by its key) marked read or not, by hand.
    MarkRead {
        id: u64,
        key: String,
        read: bool,
    },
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

impl App {
    /// Where a kind's books go: novels beside manga (Documents/Novels).
    pub(super) fn book_root(&self, kind: MediaKind) -> PathBuf {
        match kind {
            MediaKind::Novel => self
                .settings
                .manga_dir
                .parent()
                .map_or_else(|| PathBuf::from("Novels"), |p| p.join("Novels")),
            MediaKind::VisualNovel => self.settings.manga_dir.parent().map_or_else(
                || PathBuf::from("Visual novels"),
                |p| p.join("Visual novels"),
            ),
            MediaKind::Manga | MediaKind::Anime => self.settings.manga_dir.clone(),
        }
    }

    /// Whether a book's a manga or a novel (its page says, or the
    /// library).
    pub(super) fn book_kind(&self, id: u64) -> MediaKind {
        match &self.page {
            Page::Manga(mp) if mp.media.id == id => mp.media.kind,
            _ => self
                .manga
                .library
                .find(id)
                .map_or(MediaKind::Manga, |s| s.kind()),
        }
    }

    /// The manga and novels folders.
    pub(super) fn book_roots(&self) -> [PathBuf; 2] {
        [
            self.book_root(MediaKind::Manga),
            self.book_root(MediaKind::Novel),
        ]
    }

    /// Whether a download's going into the manga or novels folders.
    pub(super) fn in_book_folders(&self, path: &Path) -> bool {
        self.book_roots().iter().any(|r| path.starts_with(r))
    }
}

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
        kind: MediaKind::of_anilist("MANGA", s.format.as_deref()),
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
                "CANCELLED" => "Canceled",
                "HIATUS" => "On hiatus",
                other => other,
            }
            .to_owned(),
        );
    }
    let chapters = m.chapters.or(d.and_then(|d| d.chapters));
    let volumes = m.volumes.or(d.and_then(|d| d.volumes));
    match (chapters, volumes) {
        (Some(c), Some(v)) => facts.push(format!(
            "{} in {}",
            crate::app::counted(c, "chapter"),
            crate::app::counted(v, "volume")
        )),
        (Some(c), None) => facts.push(crate::app::counted(c, "chapter")),
        (None, Some(v)) => facts.push(crate::app::counted(v, "volume")),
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
                let root = self.book_root(media.kind);
                let details = self.pages.details.remove(&media.id);
                let s = self.manga.library.add(&media, &root);
                if s.details.is_none() {
                    s.details = details;
                }
                let title = s.title().to_owned();
                self.manga.library.save_or_warn();
                self.set_info(format!("{title} is in your manga library"));
            }
            MangaAction::Save { id, key } => self.save(id, SaveWhat::One(key)),
            MangaAction::SaveChapters { id, chapters } => self.save_chapters(id, chapters),
            MangaAction::SaveUnread(id) => self.save(id, SaveWhat::Unread),
            MangaAction::SaveAll(id) => self.save(id, SaveWhat::All),
            MangaAction::MarkRead { id, key, read } => self.mark_chapter(id, &key, read),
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
                let takes = self.importable(id);
                self.spawn(async move {
                    let paths =
                        crate::pick::files(takes.title, (takes.name, takes.extensions), &start)
                            .await;
                    Msg::MangaFilesPicked { id, paths }
                });
            }
            MangaAction::AskRemove(id) => self.ask_remove(super::DeleteTarget::Manga(id)),
            MangaAction::AskDelete { id, key } => {
                self.ask_delete_one(super::DeleteTarget::Book(id, key))
            }
            MangaAction::Delete { id, key } => self.delete_one(super::DeleteTarget::Book(id, key)),
            MangaAction::ToggleVolume { id, key } => {
                if !self.manga.open_volumes.remove(&(id, key.clone())) {
                    self.manga.open_volumes.insert((id, key));
                }
            }
            MangaAction::Remove(id) => {
                self.confirm_delete = None;
                let Some(s) = self.manga.library.find(id) else {
                    return;
                };
                let (title, folder) = (s.title().to_owned(), s.folder.clone());
                let folder = self.deletable(&folder).then_some(folder);
                let downloads = self.downloads_for(folder.as_deref(), &Default::default());
                // What torrents were to get for it: not any more.
                self.manga.torrents.retain(|t| t.anilist != id);
                self.manga.coming.retain(|(m, _, _)| *m != id);
                if self
                    .manga
                    .save_after_search
                    .as_ref()
                    .is_some_and(|(m, _)| *m == id)
                {
                    self.manga.save_after_search = None;
                }
                self.manga.local.remove(&id);
                let Some(s) = self.manga.library.remove(id) else {
                    return;
                };
                let stopped = downloads.len();
                let result =
                    self.delete_everything(downloads, folder.into_iter().collect(), Vec::new());
                self.say_removed(&title, "your manga library", stopped, result);
                // Its details stay for its page.
                if let Some(d) = s.details {
                    self.pages.details.insert(id, d);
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
            (None, Origin::Discover) => Page::Discover,
            (None, Origin::Calendar) => Page::Calendar,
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

    /// Save one chapter (by its key).
    pub(super) fn save_chapter(&mut self, id: u64, key: String) {
        self.save(id, SaveWhat::One(key));
    }

    /// Save a chapter (or every one not read, or not saved): from torrents
    /// first, the rest from MangaDex. Asked while the manga's torrents are
    /// still being searched for, it's done once they're in.
    fn save(&mut self, id: u64, what: SaveWhat) {
        self.save_planned(id, what, true);
    }

    /// Save everything of it not here yet.
    pub(super) fn save_all(&mut self, id: u64) {
        self.save(id, SaveWhat::All);
    }

    /// [`Self::save`]; `later_ok`: chapters may wait for the volumes coming.
    fn save_planned(&mut self, id: u64, what: SaveWhat, later_ok: bool) {
        if let Page::Manga(mp) = &self.page
            && mp.media.id == id
            && (mp.volumes.loading || !mp.volumes.searched)
        {
            self.manga.save_after_search = Some((id, what));
            self.set_info("Looking for torrents first…");
            return;
        }
        // A novel: once what its torrents hold is known (their files read).
        if self.book_kind(id) == MediaKind::Novel && self.novel_checks_pending(id) {
            self.checks.save_after = Some(id);
            self.set_info("Checking which torrents are for the novel…");
            return;
        }
        let one = match &what {
            SaveWhat::One(k) => match self.chapters_of(id).into_iter().find(|c| c.key() == *k) {
                Some(c) => Some(c),
                None => return,
            },
            SaveWhat::Unread | SaveWhat::All => None,
        };
        let read_too = what == SaveWhat::All;
        // Torrents that can't be downloaded now: nothing to wait for, the
        // sites instead.
        let blocked = (!self.usenet.active())
            .then(|| self.download_ready().err())
            .flatten();
        let mut plan = self.plan_saving(id, one.as_ref(), later_ok && blocked.is_none(), read_too);
        if !plan.torrents.is_empty()
            && let Some(why) = blocked
        {
            for (_, fallback) in plan.torrents.drain(..) {
                plan.mangadex.extend(fallback);
            }
            self.set_info(format!("Saving from websites instead: {why}"));
        }
        if self.manga.library.find(id).is_none()
            && matches!(&self.page, Page::Manga(mp) if mp.media.id == id)
        {
            self.manga_action(MangaAction::Add);
        }
        let Some(folder) = self.manga.library.find(id).map(|s| s.folder.clone()) else {
            return;
        };
        // Chapters waiting for MangaDex that a torrent has now: not from
        // MangaDex after all.
        let covered: std::collections::HashSet<String> = plan
            .torrents
            .iter()
            .flat_map(|(_, f)| f.iter().map(|c| c.id.clone()))
            .collect();
        // Waiting for the volumes: none of its chapters yet (they may be
        // in them).
        if plan.later {
            let all = self.manga.after_volumes.entry(id).or_insert(false);
            *all |= read_too;
        }
        // Those a volume saved here holds aren't wanted either.
        let held: std::collections::HashSet<String> = (self.chapters_of(id).iter())
            .filter(|c| self.in_saved_volume(id, c))
            .map(|c| c.key())
            .collect();
        for v in self.manga.jobs.views() {
            if v.job.anilist == id
                && v.live.phase == crate::manga::jobs::Phase::Queued
                && (plan.later
                    || covered.contains(&v.job.chapter.id)
                    || held.contains(&v.job.chapter.key()))
            {
                self.manga.jobs.remove(v.job.id, false);
            }
        }
        let mut said = Vec::new();
        if !plan.torrents.is_empty() {
            let what: Vec<String> = plan
                .torrents
                .iter()
                .map(|(p, _)| match &p.want {
                    crate::manga::volumes::Want::Volumes(v) => match (v.first(), v.last()) {
                        (Some(a), Some(b)) if a == b => format!("volume {a}"),
                        (Some(a), Some(b)) => format!("volumes {a}–{b}"),
                        _ => "volumes".into(),
                    },
                    crate::manga::volumes::Want::Chapters(c) => {
                        crate::app::counted(c.len(), "chapter")
                    }
                    crate::manga::volumes::Want::Books => "books".into(),
                })
                .collect();
            // (One torrent picked for its volumes and its chapters is one.)
            let mut hashes: Vec<String> = (plan.torrents.iter())
                .map(|(p, _)| p.item.info_hash.to_ascii_lowercase())
                .collect();
            hashes.sort();
            hashes.dedup();
            let n = hashes.len();
            said.push(format!(
                "{} from {n} torrent{}",
                what.join(", "),
                if n == 1 { "" } else { "s" }
            ));
        }
        for (pick, fallback) in plan.torrents {
            let hash = pick.item.info_hash.to_ascii_lowercase();
            self.manga
                .coming
                .push((id, hash.clone(), pick.want.clone()));
            // A torrent picked twice (its volumes, and its chapters after
            // them; or saved again while it waits): one download of both.
            match (self.manga.torrents.iter_mut())
                .find(|t| t.item.info_hash.eq_ignore_ascii_case(&hash))
            {
                Some(t) => {
                    t.wants.push(pick.want);
                    t.fallback.extend(fallback);
                }
                None => self.manga.torrents.push_back(AutoTorrent {
                    anilist: id,
                    item: pick.item,
                    wants: vec![pick.want],
                    folder: folder.clone(),
                    fallback,
                }),
            }
        }
        // By where each comes from.
        let mut sources: Vec<(&str, usize)> = Vec::new();
        for c in &plan.mangadex {
            let s = crate::manga::jobs::source(c);
            match sources.iter_mut().find(|(x, _)| *x == s) {
                Some((_, n)) => *n += 1,
                None => sources.push((s, 1)),
            }
        }
        for (s, n) in sources {
            said.push(format!(
                "{n} chapter{} from {s}",
                if n == 1 { "" } else { "s" }
            ));
        }
        self.save_chapters(id, plan.mangadex);
        if plan.later {
            said.push("any later chapters will follow".into());
            self.set_info(format!("Saving {}", said.join("; ")));
            return;
        }
        if said.is_empty() && self.book_kind(id) == MediaKind::Novel {
            let site = match (self.chapters_of(id).iter())
                .find(|c| crate::manga::webnovel::is_chapter(&c.id))
            {
                Some(c) => format!(
                    ". Chapters on {} can be saved one at a time.",
                    crate::manga::webnovel::site_of(&c.id)
                ),
                None => String::new(),
            };
            self.set_info(if self.settings.torrents {
                format!(
                    "No torrents found with this novel's volumes (Nyaa only has the manga, or \
                     nobody is seeding){site}"
                )
            } else {
                format!("Novel volumes come from torrents, and torrents are off in Settings{site}")
            });
        } else if said.is_empty() {
            self.set_info("Nothing to save. Everything is already saved or read");
        } else {
            self.set_info(format!("Saving {}", said.join(" and ")));
        }
    }

    /// What saving takes: `one` chapter, or every one not read (and every
    /// volume not here or read).
    fn plan_saving(
        &self,
        id: u64,
        one: Option<&crate::mangadex::Chapter>,
        later_ok: bool,
        read_too: bool,
    ) -> SavePlan {
        use crate::manga::volumes::Pick;
        use crate::mangadex::Chapter;
        use std::collections::BTreeSet;
        // A novel: its best torrent's books, all of them (they're small);
        // a web novel (no volumes of its own), its chapters online.
        if self.book_kind(id) == MediaKind::Novel {
            let web = |c: &&Chapter| crate::manga::webnovel::is_chapter(&c.id);
            let unsaved = |c: &&Chapter| self.manga.local_book(id, &c.key()).is_none();
            if let Some(one) = one.filter(web) {
                return SavePlan {
                    torrents: Vec::new(),
                    mangadex: vec![one.clone()],
                    later: false,
                };
            }
            let best = self
                .best_novel_torrent(id)
                .filter(|_| self.settings.torrents);
            if best.is_none() && !self.official_volumes(id) {
                let chapters: Vec<Chapter> = (self.chapters_of(id).iter())
                    .filter(web)
                    .filter(unsaved)
                    .filter(|c| read_too || !self.chapter_read(id, c, &[]))
                    .cloned()
                    .collect();
                return SavePlan {
                    torrents: Vec::new(),
                    mangadex: chapters,
                    later: false,
                };
            }
            let torrents = best
                .map(|item| Pick {
                    coverage: crate::manga::volumes::coverage(&item.title),
                    item,
                    want: crate::manga::volumes::Want::Books,
                })
                .into_iter()
                .map(|p| (p, Vec::new()))
                .collect();
            return SavePlan {
                torrents,
                mangadex: Vec::new(),
                later: false,
            };
        }
        let chapters = self.chapters_of(id);
        // Its own torrents.
        let details = self.details(id);
        // (No torrents wanted: none.)
        let items = if self.settings.torrents {
            self.manga.found(id).unwrap_or_default()
        } else {
            &[]
        };
        // What torrents are getting already isn't asked for again.
        let coming = self.coming_wants(id);
        let saved = |key: &str| self.manga.local_book(id, key).is_some();
        let in_saved_volume =
            |c: &Chapter| c.volume_number().is_some_and(|v| saved(&format!("v{v}")));
        let wanted: Vec<Chapter> = match one {
            Some(c) => vec![c.clone()],
            None => chapters
                .iter()
                .filter(|c| read_too || !self.chapter_done(id, c, &chapters))
                .cloned()
                .collect(),
        }
        .into_iter()
        .filter(|c| {
            !c.id.starts_with(LOCAL)
                && !saved(&c.key())
                && !in_saved_volume(c)
                && !coming.iter().any(|w| w.covers(c))
        })
        .collect();
        // The volumes wanted: the chapter's; or every one not here or read.
        let need_v: BTreeSet<u32> = match one {
            Some(c) => c.volume_number().into_iter().collect(),
            None => {
                let from_torrents = items
                    .iter()
                    .map(|i| crate::manga::volumes::coverage(&i.title))
                    .filter(|c| !c.novel)
                    .filter_map(|c| c.volumes.last().copied())
                    .max();
                let total = [
                    self.details(id).and_then(|d| d.volumes),
                    chapters.iter().filter_map(Chapter::volume_number).max(),
                    from_torrents,
                ]
                .into_iter()
                .flatten()
                .max()
                .unwrap_or(0);
                // (Not those torrents are getting already.)
                let coming_v = |v: u32| {
                    coming.iter().any(|w| {
                        matches!(w, crate::manga::volumes::Want::Volumes(set) if set.contains(&v))
                    })
                };
                (1..=total)
                    .filter(|v| {
                        !saved(&format!("v{v}"))
                            && (read_too || !self.volume_read(id, *v, &chapters))
                            && !coming_v(*v)
                    })
                    .collect()
            }
        };
        // Volumes first.
        let (mut picks, left_v) = crate::manga::volumes::plan_volumes(items, &need_v);
        // Which chapters they hold, if anyone says (MangaDex, or a torrent
        // "as v01-13"): else the chapters wait until they're here.
        let told = |v: u32| {
            chapters
                .iter()
                .any(|c| c.number.is_some() && c.volume_number() == Some(v))
                || items
                    .iter()
                    .map(|i| crate::manga::volumes::coverage(&i.title))
                    .any(|c| c.held && c.chapters.is_some() && c.volumes.contains(&v))
        };
        let untold = picks.iter().any(|p| match &p.want {
            crate::manga::volumes::Want::Volumes(v) => v.iter().any(|v| !told(*v)),
            crate::manga::volumes::Want::Chapters(_) | crate::manga::volumes::Want::Books => false,
        });
        if one.is_none() && later_ok && untold {
            let torrents = picks.into_iter().map(|p| (p, Vec::new())).collect();
            return SavePlan {
                torrents,
                mangadex: Vec::new(),
                later: true,
            };
        }
        // Then chapters past them (and past what's here or read): from
        // torrents of chapters (a complete batch), as far as anyone counts.
        let number = |c: &Chapter| c.number.as_deref().and_then(|n| n.parse::<f64>().ok());
        let have_v: BTreeSet<u32> = need_v
            .difference(&left_v)
            .copied()
            .chain(
                chapters
                    .iter()
                    .filter(|c| c.number.is_none())
                    .filter_map(Chapter::volume_number)
                    .filter(|v| saved(&format!("v{v}"))),
            )
            .collect();
        let need_c: Vec<f64> = match one {
            Some(c) if c.volume_number().is_some_and(|v| have_v.contains(&v)) => Vec::new(),
            Some(c) => number(c).into_iter().collect(),
            None => {
                // Chapters the volumes coming hold, when their torrents say
                // ("001-130 as v01-13"; not "v01-07,066-120": those come
                // after them).
                let mut last = picks
                    .iter()
                    .filter(|p| p.coverage.held)
                    .filter_map(|p| p.coverage.chapters.map(|(_, b)| b))
                    .fold(0.0_f64, f64::max);
                for c in &chapters {
                    if let Some(n) = number(c)
                        && (c.volume_number().is_some_and(|v| have_v.contains(&v))
                            || saved(&c.key())
                            || self.chapter_done(id, c, &chapters))
                    {
                        last = last.max(n);
                    }
                }
                // A torrent saying which chapters the volumes coming hold
                // ("001-130 as v01-13").
                for c in items
                    .iter()
                    .map(|i| crate::manga::volumes::coverage(&i.title))
                {
                    if let Some((_, b)) = c.chapters
                        && c.held
                        && !c.novel
                        && !c.volumes.is_empty()
                        && c.volumes.iter().all(|v| have_v.contains(v))
                    {
                        last = last.max(b);
                    }
                }
                let total = [
                    details.and_then(|d| d.chapters).map(f64::from),
                    chapters.iter().filter_map(number).reduce(f64::max),
                    items
                        .iter()
                        .map(|i| crate::manga::volumes::coverage(&i.title))
                        .filter(|c| !c.novel)
                        .filter_map(|c| c.chapters.map(|(_, b)| b))
                        .reduce(f64::max),
                ]
                .into_iter()
                .flatten()
                .fold(0.0_f64, f64::max);
                let mut need: Vec<f64> = ((last.floor() as u32 + 1)..=(total.floor() as u32))
                    .map(f64::from)
                    .collect();
                need.extend(wanted.iter().filter_map(number).filter(|n| *n > last));
                need.retain(|n| {
                    let key = if n.fract() == 0.0 {
                        format!("{n:.0}")
                    } else {
                        format!("{n}")
                    };
                    let probe = Chapter {
                        number: Some(key.clone()),
                        ..Default::default()
                    };
                    !saved(&key) && !coming.iter().any(|w| w.covers(&probe))
                });
                need.sort_by(f64::total_cmp);
                need.dedup();
                need
            }
        };
        let (chapter_picks, _) = crate::manga::volumes::plan_chapters(items, &need_c);
        picks.extend(chapter_picks);
        let covered = |c: &Chapter, p: &Pick| p.want.covers(c);
        let torrents: Vec<(Pick, Vec<Chapter>)> = picks
            .into_iter()
            .map(|p| {
                let f: Vec<Chapter> = wanted
                    .iter()
                    .filter(|c| c.external.is_none() && covered(c, &p))
                    .cloned()
                    .collect();
                (p, f)
            })
            .collect();
        // MangaDex for the rest it has.
        let mangadex = wanted
            .into_iter()
            .filter(|c| c.external.is_none())
            .filter(|c| !torrents.iter().any(|(p, _)| covered(c, p)))
            .collect();
        SavePlan {
            torrents,
            mangadex,
            later: false,
        }
    }

    /// Whether anything of a manga has been read (then "Save unread" saves
    /// less than "Save all").
    pub(super) fn anything_read(&self, id: u64) -> bool {
        let chapters = self.chapters_of(id);
        self.manga
            .library
            .find(id)
            .is_some_and(|s| s.read.values().any(|m| m.done))
            || chapters.iter().any(|c| self.chapter_done(id, c, &chapters))
    }

    /// How a chapter (or volume) was marked read or not by hand: its own
    /// mark, else (a chapter) its volume's.
    pub(super) fn chapter_mark(&self, id: u64, c: &crate::mangadex::Chapter) -> Option<bool> {
        let marks = &self.manga.library.find(id)?.marks;
        if let Some(m) = marks.get(&mark_key(c)) {
            return Some(*m);
        }
        let v = c.volume_number().filter(|_| c.number.is_some())?;
        marks.get(&format!("v{v}")).copied()
    }

    /// Whether a chapter's row shows it read: as you marked it; else read
    /// here (or in its volume, past it), or within your lists' chapters.
    pub(super) fn chapter_read(
        &self,
        id: u64,
        c: &crate::mangadex::Chapter,
        all: &[crate::mangadex::Chapter],
    ) -> bool {
        if let Some(m) = self.chapter_mark(id, c) {
            return m;
        }
        self.chapter_done(id, c, all)
            || (self.read_mark(id, &c.key()).is_none() && self.read_in_volume(id, c))
    }

    /// Mark a chapter or volume (by its key) read or not, by hand (the
    /// manga into the library first, from its page, as reading puts it).
    /// Read: your lists' chapters (or volumes) go up to it, never down.
    pub(super) fn mark_chapter(&mut self, id: u64, key: &str, read: bool) {
        let Some(c) = self.chapters_of(id).into_iter().find(|c| c.key() == key) else {
            return;
        };
        if self.manga.library.find(id).is_none()
            && matches!(&self.page, Page::Manga(mp) if mp.media.id == id)
        {
            self.manga_action(MangaAction::Add);
        }
        let Some(s) = self.manga.library.find_mut(id) else {
            return;
        };
        s.marks.insert(mark_key(&c), read);
        self.manga.library.save_or_warn();
        if !read {
            return;
        }
        match (c.number.as_ref(), c.volume_number()) {
            (None, Some(v)) => {
                self.sync_volumes(id, v);
            }
            _ => {
                if let Some(n) = c.whole() {
                    self.sync_watched(id, n);
                }
            }
        }
    }

    /// Whether a chapter (or volume) has been read: marked so by hand, or
    /// marked read here, in a volume read here, or within your list's
    /// chapters read.
    pub(super) fn chapter_done(
        &self,
        id: u64,
        c: &crate::mangadex::Chapter,
        all: &[crate::mangadex::Chapter],
    ) -> bool {
        if let Some(m) = self.chapter_mark(id, c) {
            return m;
        }
        let mark_done = |key: &str| self.read_mark(id, key).is_some_and(|m| m.done);
        if mark_done(&c.key()) {
            return true;
        }
        if c.number.is_none()
            && let Some(v) = c.volume_number()
        {
            return self.volume_read(id, v, all);
        }
        if c.volume_number()
            .is_some_and(|v| mark_done(&format!("v{v}")))
        {
            return true;
        }
        let listed = self
            .tracking
            .shown_of(MediaKind::Manga, id)
            .map_or(0.0, |e| f64::from(e.progress));
        c.number
            .as_deref()
            .and_then(|n| n.parse::<f64>().ok())
            .is_some_and(|n| n >= 1.0 && n <= listed)
    }

    /// Whether a volume's been read: read here, or every chapter known to
    /// be in it read (none known: one in a later volume read).
    fn volume_read(&self, id: u64, v: u32, all: &[crate::mangadex::Chapter]) -> bool {
        if let Some(m) = (self.manga.library.find(id)).and_then(|s| s.marks.get(&format!("v{v}"))) {
            return *m;
        }
        if self.read_mark(id, &format!("v{v}")).is_some_and(|m| m.done) {
            return true;
        }
        let chapter_done =
            |c: &crate::mangadex::Chapter| c.number.is_some() && self.chapter_done(id, c, &[]);
        let mut in_it = all
            .iter()
            .filter(|c| c.number.is_some() && c.volume_number() == Some(v))
            .peekable();
        if in_it.peek().is_some() {
            return in_it.all(chapter_done);
        }
        all.iter()
            .any(|c| c.volume_number().is_some_and(|w| w > v) && chapter_done(c))
    }

    /// The next volume torrent read (one at a time), its files taken by
    /// themselves; one whose reading was overtaken (files chosen by hand)
    /// goes back in the queue.
    fn next_torrent(&mut self) {
        match &self.manga.fetching {
            Some((seq, _)) if *seq != self.listing_seq => {
                let (_, t) = self.manga.fetching.take().expect("matched");
                self.manga.torrents.push_front(t);
            }
            Some(_) => {}
            None if !self.loading_listing => {
                if let Some(t) = self.manga.torrents.pop_front() {
                    self.fetch_listing(
                        t.item.torrent(),
                        Some(t.item.info_hash.clone()),
                        t.item.title.clone(),
                    );
                    self.manga.fetching = Some((self.listing_seq, t));
                }
            }
            None => {}
        }
    }

    /// A torrent read by itself: its listing (number `seq`) taken, if it's
    /// the one: the files wanted downloaded; none, or no torrent, and its
    /// chapters come from MangaDex.
    pub(super) fn take_auto_listing(
        &mut self,
        seq: u64,
        result: &Result<crate::engine::Listing, String>,
        nzbs: &[crate::usenet::indexers::NzbLink],
    ) -> bool {
        if !self.manga.fetching.as_ref().is_some_and(|(s, _)| *s == seq) {
            return false;
        }
        let (_, t) = self.manga.fetching.take().expect("checked");
        // Its manga's gone from the library since: nothing to get.
        if self.manga.library.find(t.anilist).is_none() {
            return true;
        }
        let gone = |m: &mut MangaState| {
            let hash = t.item.info_hash.to_ascii_lowercase();
            m.coming.retain(|(_, h, _)| *h != hash);
        };
        let wanted = |path: &str| {
            t.wants
                .iter()
                .any(|w| crate::manga::volumes::wanted(path, w))
        };
        if !matches!(result, Ok(l) if l.files.iter().any(|f| wanted(&f.path))) {
            gone(&mut self.manga);
        }
        match result {
            Ok(listing) => {
                let mut files: Vec<usize> = listing
                    .files
                    .iter()
                    .filter(|f| wanted(&f.path))
                    .map(|f| f.index)
                    .collect();
                // Already downloading some of it: those too (a torrent's
                // files chosen anew replace those it had).
                if !files.is_empty() {
                    files.extend(self.chosen_already(listing));
                    files.sort_unstable();
                    files.dedup();
                }
                if files.is_empty() && t.fallback.is_empty() {
                    self.set_info(format!(
                        "{} doesn't include the expected volumes",
                        t.item.title
                    ));
                    self.torrent_failed(t.anilist, "it doesn't include the expected volumes");
                } else if files.is_empty() {
                    self.set_info(format!(
                        "{} doesn't have the files it lists, so saving from MangaDex instead",
                        t.item.title
                    ));
                    self.torrent_failed(t.anilist, "it doesn't have the files it lists");
                    self.save_chapters(t.anilist, t.fallback);
                } else {
                    self.download_files(listing, files, nzbs.to_vec(), t.folder.clone());
                }
            }
            Err(e) if t.fallback.is_empty() => {
                self.set_error(format!("{e} ({})", t.item.title));
                self.torrent_failed(t.anilist, e);
            }
            Err(e) => {
                self.set_error(format!(
                    "{e} ({}), so saving from MangaDex instead",
                    t.item.title
                ));
                self.torrent_failed(t.anilist, e);
                self.save_chapters(t.anilist, t.fallback);
            }
        }
        true
    }

    /// The files of a torrent already being downloaded (here, through the
    /// debrid service or from Usenet); all of them, when it's all of it.
    fn chosen_already(&self, listing: &crate::engine::Listing) -> Vec<usize> {
        if let Some(e) = &listing.existing {
            return match &e.only_files {
                Some(f) => f.clone(),
                None => listing.files.iter().map(|f| f.index).collect(),
            };
        }
        let hash = crate::engine::info_hash_of(&listing.torrent_bytes).unwrap_or_default();
        let debrid = (self.debrid.manager.views().into_iter())
            .find(|v| v.job.info_hash.eq_ignore_ascii_case(&hash))
            .map(|v| (v.job.files.iter().filter(|f| f.wanted).map(|f| f.index)).collect());
        let usenet = || {
            (self.usenet.manager.views().into_iter())
                .find(|v| v.job.info_hash.eq_ignore_ascii_case(&hash))
                .map(|v| (v.job.files.iter().filter(|f| f.wanted).map(|f| f.index)).collect())
        };
        debrid.or_else(usenet).unwrap_or_default()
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
            if c.external.is_none()
                && !c.id.starts_with(LOCAL)
                && !c.id.starts_with(crate::mangadex::TORRENT)
            {
                self.manga.jobs.add(id, &title, c, folder.clone(), rtl);
            }
        }
    }

    /// What "Add files…" takes for a series: e-books for a novel, comic
    /// archives for manga.
    pub(super) fn importable(&self, id: u64) -> Importable {
        if self.book_kind(id) == MediaKind::Novel {
            Importable {
                title: "Add volumes",
                name: "E-books",
                extensions: &["epub", "pdf", "azw3", "azw", "mobi", "kepub", "fb2"],
                mimes: &[
                    "application/epub+zip",
                    "application/pdf",
                    "application/x-mobipocket-ebook",
                    "application/vnd.amazon.ebook",
                    "application/x-fictionbook+xml",
                ],
            }
        } else {
            Importable {
                title: "Add chapters or volumes",
                name: "Comic books",
                extensions: &["cbz", "zip"],
                mimes: &[
                    "application/vnd.comicbook+zip",
                    "application/x-cbz",
                    "application/zip",
                ],
            }
        }
    }

    /// Files chosen for a series' folder: copied in, those of the kinds it
    /// takes (a name already there isn't copied over).
    pub(super) fn import_manga_files(&mut self, id: u64, paths: Vec<PathBuf>) {
        let Some(folder) = self.manga.library.find(id).map(|s| s.folder.clone()) else {
            return;
        };
        if paths.is_empty() {
            return;
        }
        let takes = self.importable(id);
        let mut added = 0;
        let mut failed = Vec::new();
        let mut other = Vec::new();
        for p in paths {
            let Some(name) = p.file_name() else { continue };
            let name = crate::engine::sanitize_folder_name(&name.to_string_lossy());
            if !takes.takes(&name) {
                other.push(name);
                continue;
            }
            let to = folder.join(&name);
            if to.exists() {
                continue;
            }
            match std::fs::create_dir_all(&folder).and_then(|()| std::fs::copy(&p, &to)) {
                Ok(_) => added += 1,
                Err(e) => failed.push(format!("{name}: {e}")),
            }
        }
        self.files_added(id, added, failed, other);
    }

    /// Files put in a series' folder (here, or by the phone's own picker):
    /// looked at again, and said.
    pub(super) fn files_added(
        &mut self,
        id: u64,
        added: usize,
        failed: Vec<String>,
        other: Vec<String>,
    ) {
        let Some(s) = self.manga.library.find(id) else {
            return;
        };
        let folder = s.folder.display().to_string();
        let takes = self.importable(id);
        self.manga.rescan(id, true);
        if !failed.is_empty() {
            self.set_error(format!("Couldn't add {}", failed.join("; ")));
        } else if !other.is_empty() {
            self.set_error(format!(
                "Skipped {} (not {}: {})",
                other.join(", "),
                takes.name.to_lowercase(),
                takes.extensions.join(", ")
            ));
        } else if added == 0 {
            self.set_info("These are already in the folder.".to_owned());
        } else {
            self.set_info(format!("Added {added} to {folder}"));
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
        let id = mp.media.id;
        match result {
            Ok(items) => mp.volumes.results = items,
            Err(e) => mp.volumes.error = Some(e),
        }
        if let Page::Manga(mp) = &self.page
            && mp.volumes.error.is_none()
        {
            let items = mp.volumes.results.clone();
            self.found_torrents(id, Ok(items));
        }
        // A save asked for meanwhile.
        if let Some((saving, what)) = self.manga.save_after_search.take() {
            if saving == id {
                self.save(id, what);
            } else {
                self.manga.save_after_search = Some((saving, what));
            }
        }
    }

    /// A volume torrent's files, to choose: its pages' files ticked (.cbz,
    /// .zip and pictures; a novel's, its e-books; all of them when there
    /// are none), into the manga's folder.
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
        // A novel's e-books; a manga's pages.
        let novel = self.book_kind(mp.media.id) == MediaKind::Novel;
        let manga_file = |p: &str| {
            let lower = p.to_ascii_lowercase();
            if novel {
                return crate::manga::volumes::is_book_file(&lower);
            }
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
        self.next_torrent();
        // Volumes in (or not to be had): the chapters past them now.
        let ready: Vec<u64> = (self.manga.after_volumes.keys().copied())
            .filter(|id| !self.manga_torrents_coming(*id) && self.coming_wants(*id).is_empty())
            .collect();
        for id in ready {
            let all = self.manga.after_volumes.remove(&id).unwrap_or(false);
            self.manga.rescan(id, true);
            let what = if all { SaveWhat::All } else { SaveWhat::Unread };
            self.save_planned(id, what, false);
        }
        self.look_for_torrents();
        self.awaiting_tick();
        if let Page::Manga(mp) = &self.page
            && !mp.volumes.searched
            && crate::manga::online::nhentai_gallery_of(mp.media.id).is_none()
        {
            self.search_volumes();
        }
        let Page::Manga(mp) = &self.page else { return };
        let id = mp.media.id;
        if self.manga.library.find(id).is_none() {
            return;
        }
        // Files put in its folder (chapters saved are rescanned as they're
        // done).
        self.manga.rescan(id, false);
        self.supersede_web_chapters(id);
    }

    /// Volume torrents finished in a manga's folder: off the list (their
    /// files stay where they are, read from there; never seeded).
    fn tidy_manga_torrents(&mut self) {
        let Some(engine) = self.engine() else { return };
        // A volume that's all here is read, though the rest of its torrent
        // is still coming.
        let writing: std::collections::HashSet<PathBuf> = (engine.torrents().into_iter())
            .filter(|(_, h)| self.in_book_folders(h.output_folder()) && !h.stats().finished)
            .flat_map(|(_, h)| {
                let folder = h.output_folder().to_owned();
                (crate::engine::getting(&h).into_iter())
                    .filter(|f| !f.done())
                    .map(move |f| folder.join(&f.path))
            })
            .collect();
        let before = std::mem::replace(&mut self.manga.writing, writing);
        let done = before.difference(&self.manga.writing);
        let changed: std::collections::BTreeSet<u64> = done
            .filter_map(|f| {
                (self.manga.library.series.iter())
                    .find(|s| crate::fsutil::within(f, &s.folder))
                    .map(|s| s.anilist_id)
            })
            .collect();
        for id in changed {
            self.manga.rescan(id, true);
        }
        for (id, handle) in engine.torrents() {
            let stats = handle.stats();
            if !stats.finished
                || matches!(
                    stats.state,
                    librqbit::TorrentStatsState::Initializing { .. }
                )
                || !self.in_book_folders(handle.output_folder())
            {
                continue;
            }
            let hash = handle.info_hash().as_string();
            self.manga
                .coming
                .retain(|(_, h, _)| !h.eq_ignore_ascii_case(&hash));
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
            let owner = (self.manga.library.series.iter())
                .find(|s| crate::fsutil::within(handle.output_folder(), &s.folder))
                .map(|s| s.anilist_id);
            if let Some(id) = owner {
                self.manga.rescan(id, true);
            }
        }
    }

    /// The names a manga goes by (its torrents have one in theirs).
    pub(super) fn manga_names(&self, id: u64) -> Vec<String> {
        let mut names = Vec::new();
        if let Some(s) = self.manga.library.find(id) {
            names.extend(s.english.clone());
            names.extend(s.romaji.clone());
        }
        if let Some(d) = self.details(id) {
            names.extend(d.synonyms.iter().cloned());
            names.extend(d.native.clone());
        }
        if let Page::Manga(mp) = &self.page
            && mp.media.id == id
        {
            names.extend(mp.media.english.clone());
            names.extend(mp.media.romaji.clone());
            names.extend(mp.media.native.clone());
            names.push(mp.volumes.query.clone());
        }
        names
    }

    /// A manga's torrents found: its own kept (others a search finds with
    /// a word or two the same left out).
    pub(super) fn found_torrents(
        &mut self,
        id: u64,
        result: Result<Vec<crate::nyaa::NyaaItem>, String>,
    ) {
        if self.manga.looking == Some(id) {
            self.manga.looking = None;
        }
        let names = self.manga_names(id);
        let own = result.ok().map(|items| {
            items
                .into_iter()
                .filter(|i| crate::manga::volumes::relevant(&i.title, &names))
                .collect()
        });
        let at = if own.is_some() {
            Instant::now()
        } else {
            Instant::now()
                .checked_sub(FOUND_FOR - RETRY_LOOK)
                .unwrap_or_else(Instant::now)
        };
        self.manga.found.insert(id, (own, at));
    }

    /// Now and then, the torrents of a manga in the library (the one being
    /// read first) looked for, so its chapters only torrents have are
    /// there to read away from its page too.
    fn look_for_torrents(&mut self) {
        if self.manga.looking.is_some()
            || self
                .manga
                .last_look
                .is_some_and(|t| t.elapsed() < Duration::from_secs(3))
            || (!self.kind().is_book() && self.reader.reading.is_none())
        {
            return;
        }
        let stale = |id: &u64| {
            self.manga
                .found
                .get(id)
                .is_none_or(|(_, at)| at.elapsed() > FOUND_FOR)
        };
        let on_page = |id: &u64| matches!(&self.page, Page::Manga(mp) if mp.media.id == *id);
        let next = (self.reader.reading.as_ref().map(|r| r.id).into_iter())
            .chain(self.manga.library.series.iter().map(|s| s.anilist_id))
            .find(|id| {
                self.manga.library.find(*id).is_some()
                    && stale(id)
                    && !on_page(id)
                    && crate::manga::online::nhentai_gallery_of(*id).is_none()
            });
        let Some(id) = next else { return };
        let Some(s) = self.manga.library.find(id) else {
            return;
        };
        let query = s.english.clone().or(s.romaji.clone()).unwrap_or_default();
        if query.trim().is_empty() {
            return;
        }
        let site = if s.adult {
            crate::nyaa::Site::Sukebei
        } else {
            crate::nyaa::Site::Nyaa
        };
        self.manga.looking = Some(id);
        self.manga.last_look = Some(Instant::now());
        let client = self.http.clone();
        self.spawn(async move {
            let result =
                crate::nyaa::search_in(&client, site, crate::nyaa::literature(site), &query)
                    .await
                    .map_err(|e| format!("{e:#}"));
            Msg::MangaTorrents { id, result }
        });
    }

    /// Whether a manga's torrents are queued or being read (not
    /// downloading yet).
    pub(super) fn manga_torrents_coming(&self, id: u64) -> bool {
        self.manga
            .torrents
            .iter()
            .chain(self.manga.fetching.iter().map(|(_, t)| t))
            .any(|t| t.anilist == id)
    }

    /// What torrents are still getting for a manga (queued, being read,
    /// or downloading).
    pub(super) fn coming_wants(&self, id: u64) -> Vec<&crate::manga::volumes::Want> {
        let engine: Vec<String> = self
            .engine()
            .map(|e| {
                e.torrents()
                    .iter()
                    .filter(|(_, h)| !h.stats().finished)
                    .map(|(_, h)| h.info_hash().as_string().to_ascii_lowercase())
                    .collect()
            })
            .unwrap_or_default();
        let queued = |h: &str| {
            self.manga
                .torrents
                .iter()
                .chain(self.manga.fetching.iter().map(|(_, t)| t))
                .any(|t| t.item.info_hash.eq_ignore_ascii_case(h))
        };
        self.manga
            .coming
            .iter()
            .filter(|(m, h, _)| *m == id && (queued(h) || engine.contains(h)))
            .map(|(_, _, w)| w)
            .collect()
    }

    /// Whether manga lists are wanted: manga shown, or some in the library.
    pub(super) fn wants_manga_lists(&self) -> bool {
        self.kind().is_book() || !self.manga.library.series.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A volume a torrent is still writing isn't there to read (an e-book's
    /// name is all that says it's one); it is once it's all here, though
    /// the rest of the torrent goes on.
    #[test]
    fn volumes_still_being_written_wait() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let mut state =
            MangaState::load(dir.path(), rt.handle().clone(), Waker::new(|| {}, |_| {}));
        let novel = Media {
            id: 990_401,
            kind: MediaKind::Novel,
            english: Some("Ink Road".into()),
            ..Default::default()
        };
        let folder = state
            .library
            .add(&novel, &dir.path().join("Novels"))
            .folder
            .clone();
        std::fs::create_dir_all(&folder).unwrap();
        let volume = |n: u32| folder.join(format!("Ink Road v0{n}.epub"));
        std::fs::write(volume(1), b"all of it").unwrap();
        std::fs::write(volume(2), b"some of").unwrap();
        let keys = |s: &MangaState| -> Vec<String> {
            s.local(novel.id).iter().map(|b| b.key.clone()).collect()
        };
        state.writing.insert(volume(2));
        state.rescan(novel.id, true);
        assert_eq!(keys(&state), ["v1"]);
        state.writing.clear();
        state.rescan(novel.id, true);
        assert_eq!(keys(&state), ["v1", "v2"]);
    }
}
