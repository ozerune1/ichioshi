//! Storage: what Ichioshi keeps here (on this computer, or the phone) to
//! watch, read or play offline, a row each: a series' episodes (or, when
//! the library's on your servers, its offline copies), a manga's or
//! novel's chapters and volumes, a visual novel's game and extras, a
//! series' remuxed copies. Biggest first, or what's gone untouched
//! longest, so what's been forgotten about is found and deleted.
//!
//! All of it, whichever library is shown: this computer's and your
//! servers' are kept apart (see [`App::other_library`]), and what the
//! other one has here is listed too, saying so; and offline copies of
//! what's been taken off your servers since, which neither knows of.
//!
//! Deleting here takes only the files: it stays in its library, with what
//! you've watched, read or played, and can be downloaded again (taking it
//! out of the library altogether is its page's). Not while it's playing,
//! open in the reader, or still downloading.
//!
//! With 18+ off, what's 18+ isn't listed: only how much it takes is said
//! (else nobody could tell where the space went).
//!
//! The folders are measured away from the UI thread (a phone's shared
//! storage is slow to walk): when the page opens, and after a deletion.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use super::vn_ui::VnAction;
use super::{App, DeleteTarget, Msg, Page, fmt_bytes};
use crate::library::{Library, Series};
use crate::media::MediaKind;

/// Something kept here, by what it is.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum Held {
    /// An anime series (its AniList ID): its episodes, or its offline
    /// copies.
    Anime(u64),
    /// One of the library that isn't shown now.
    Elsewhere(u64),
    /// A manga or novel (its AniList ID): its chapters and volumes.
    Book(u64),
    /// A visual novel (its VNDB number): its game, its extras.
    Vn(u32),
    /// A series' remuxed copies (their folder in the library's Remuxed).
    Remuxed(PathBuf),
    /// Offline copies of a series neither library has any more (their
    /// folder in the library's Offline).
    Copies(PathBuf),
}

impl Held {
    /// Whether it has a page to open.
    pub(super) fn has_page(&self) -> bool {
        !matches!(self, Held::Copies(_))
    }
}

/// Something kept here, measured: a row of the page.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Kept {
    pub(super) held: Held,
    pub(super) kind: MediaKind,
    pub(super) title: String,
    pub(super) cover: Option<String>,
    /// What deleting it frees: everything in its folders.
    pub(super) bytes: u64,
    /// What's there: "12 episodes", "3 offline copies from your servers",
    /// "40 chapters and 2 volumes", "its game and 2 extras", "4 remuxed
    /// episodes".
    pub(super) what: String,
    /// When it was last watched, read or played (just files: made),
    /// and added to its library (Unix time; 0: never, not known).
    pub(super) last: i64,
    pub(super) added: i64,
    /// Its folders (the first is the one shown).
    pub(super) dirs: Vec<PathBuf>,
    /// The episodes here, to play (an anime's).
    pub(super) episodes: Vec<u32>,
    /// The chapters and volumes here, to read (a manga's, a novel's).
    pub(super) books: Vec<crate::manga::files::LocalBook>,
    /// It's 18+.
    adult: bool,
}

/// What the page says it's for, on `here` ("this computer", "this
/// phone").
pub(super) fn about(here: &str) -> String {
    format!(
        "Everything Ichioshi stores on {here} to watch, read or play offline. Deleting something \
         here only removes its files. It stays in your library with your progress, and you can \
         download it again."
    )
}

impl Kept {
    /// What it is, as its row says: "Anime", "Novel", "Remuxed copies".
    pub(super) fn label(&self) -> &'static str {
        match (&self.held, self.kind) {
            (Held::Remuxed(_), _) => "Remuxed copies",
            (Held::Copies(_), _) => "Offline copies",
            (_, MediaKind::Anime) => "Anime",
            (_, MediaKind::Manga) => "Manga",
            (_, MediaKind::Novel) => "Novel",
            (_, MediaKind::VisualNovel) => "Visual novel",
        }
    }

    /// When it was last touched, for "untouched longest": watched (read,
    /// played), else added.
    fn touched(&self) -> i64 {
        if self.last > 0 { self.last } else { self.added }
    }

    /// When it was last watched (read, played), or added and never since:
    /// "Last watched 3 months ago", "Added 5 days ago, never read".
    pub(super) fn when(&self, now: i64) -> String {
        let verb = match (&self.held, self.kind) {
            (Held::Remuxed(_), _) => "Made",
            (Held::Copies(_), _) => "Saved",
            (_, MediaKind::Anime) => "watched",
            (_, MediaKind::VisualNovel) => "played",
            _ => "read",
        };
        match (&self.held, self.last, self.added) {
            (Held::Remuxed(_) | Held::Copies(_), 0, _) => String::new(),
            (Held::Remuxed(_) | Held::Copies(_), t, _) => format!("{verb} {}", ago(now, t)),
            (_, 0, 0) => format!("Never {verb}"),
            (_, 0, added) => format!("Added {}, never {verb}", ago(now, added)),
            (_, t, _) => format!("Last {verb} {}", ago(now, t)),
        }
    }
}

/// How the page lists them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Sort {
    #[default]
    Biggest,
    /// What's gone untouched longest first (never watched: by when it was
    /// added).
    Untouched,
}

impl Sort {
    pub(super) const ALL: [Sort; 2] = [Sort::Biggest, Sort::Untouched];

    pub(super) fn name(self) -> &'static str {
        match self {
            Sort::Biggest => "Largest first",
            Sort::Untouched => "Least recently used",
        }
    }
}

pub(super) struct StoragePage {
    /// What's kept here, once measured (none: being measured).
    pub(super) kept: Option<Vec<Kept>>,
    /// How much what's left out takes (18+ titles', with 18+ off).
    hidden: u64,
    /// Being measured again (after a deletion): what was there is shown
    /// meanwhile.
    pub(super) measuring: bool,
    pub(super) sort: Sort,
    /// One kind shown (none: all).
    pub(super) kind: Option<MediaKind>,
    /// What's free on the library's disk, when it can be told.
    pub(super) free: Option<u64>,
    /// The library that isn't shown now, as it was when this was measured.
    pub(super) other: Option<Library>,
    seq: u64,
}

impl StoragePage {
    /// What's shown: its kind's (or all), in its order.
    pub(super) fn shown(&self) -> Vec<&Kept> {
        let mut shown: Vec<&Kept> = (self.kept.iter().flatten())
            .filter(|k| self.kind.is_none_or(|kind| k.kind == kind))
            .collect();
        match self.sort {
            Sort::Biggest => shown.sort_by_key(|k| std::cmp::Reverse(k.bytes)),
            Sort::Untouched => shown.sort_by(|a, b| {
                (a.touched().cmp(&b.touched())).then_with(|| b.bytes.cmp(&a.bytes))
            }),
        }
        shown
    }

    /// The kinds there's something of, to pick from.
    pub(super) fn kinds(&self) -> Vec<MediaKind> {
        MediaKind::ALL
            .into_iter()
            .filter(|k| self.kept.iter().flatten().any(|x| x.kind == *k))
            .collect()
    }

    /// All of it: how much, and how many things.
    pub(super) fn total(&self) -> (u64, usize) {
        let kept = self.kept.as_deref().unwrap_or_default();
        (kept.iter().map(|k| k.bytes).sum(), kept.len())
    }

    /// "38.2 GiB kept here · 112.0 GiB free", or that it's being measured.
    pub(super) fn summary(&self) -> String {
        if self.kept.is_none() {
            return "Calculating storage…".into();
        }
        let (bytes, n) = self.total();
        let mut s = match n {
            0 if self.hidden > 0 => "Nothing to show".to_owned(),
            0 => "Nothing stored".to_owned(),
            1 => format!("{} used by 1 item", fmt_bytes(bytes)),
            n => format!("{} used by {n} items", fmt_bytes(bytes)),
        };
        if let Some(free) = self.free {
            s.push_str(&format!(" · {} free", fmt_bytes(free)));
        }
        s
    }

    /// The line saying how much 18+ titles take, when they aren't listed
    /// (`settings`: where Show 18+ is).
    pub(super) fn hidden_said(&self, settings: &str) -> Option<String> {
        (self.hidden > 0).then(|| {
            format!(
                "18+ titles use {} and are hidden. Turn on Show 18+ ({settings}) to see them.",
                fmt_bytes(self.hidden)
            )
        })
    }

    /// Nothing at all is stored here.
    pub(super) fn nothing(&self) -> bool {
        self.kept.as_ref().is_some_and(Vec::is_empty) && self.hidden == 0
    }
}

#[derive(Clone, Debug)]
pub(super) enum StorageAction {
    /// The page.
    Open,
    Sort(Sort),
    /// One kind shown, or all.
    Kind(Option<MediaKind>),
    /// Its page: a series', manga's, novel's or visual novel's (remuxed
    /// copies: the playlist, where they're listed).
    Show(Held),
    /// Its files deleted, asked first.
    AskDelete(Held),
    /// That, once asked.
    Delete(Held),
}

/// What measuring something takes: its folders, and how its things are
/// counted.
struct Plan {
    held: Held,
    kind: MediaKind,
    title: String,
    cover: Option<String>,
    last: i64,
    added: i64,
    dirs: Vec<PathBuf>,
    count: Count,
    /// Whose it is, after what's there (nothing: the library's shown).
    whose: &'static str,
    /// It's 18+.
    adult: bool,
}

enum Count {
    /// A series' episodes in its folder (as the library counts them).
    Episodes(Box<Series>),
    /// Offline copies of a series on your servers.
    Copies(BTreeMap<u32, PathBuf>),
    /// Chapters and volumes.
    Books,
    /// A visual novel's game (if it's downloaded) and extras.
    Game { installed: bool },
    /// The videos in its folder, by what one and several are called.
    Videos(&'static str, &'static str),
}

/// Each page's measuring its own (a newer one's wins).
static SEQ: AtomicU64 = AtomicU64::new(0);

/// "3 episodes", "1 episode".
fn count(n: usize, one: &str, many: &str) -> String {
    match n {
        1 => format!("1 {one}"),
        n => format!("{n} {many}"),
    }
}

/// How long ago a time was, from `now` (Unix times): "today",
/// "yesterday", "5 days ago", "3 weeks ago", "4 months ago", "2 years ago".
pub(super) fn ago(now: i64, t: i64) -> String {
    let days = (now - t).max(0) / 86_400;
    match days {
        0 => "today".into(),
        1 => "yesterday".into(),
        2..14 => format!("{days} days ago"),
        14..60 => format!("{} weeks ago", days / 7),
        60..365 => format!("{} months ago", days / 30),
        365..730 => "a year ago".into(),
        _ => format!("{} years ago", days / 365),
    }
}

/// What a folder holds, every folder down (links aren't followed): its
/// size, how many files, and when the newest was changed (Unix time).
fn walk(dir: &Path) -> (u64, usize, i64) {
    let mut out = (0, 0, 0);
    let Ok(entries) = std::fs::read_dir(dir) else {
        return out;
    };
    for e in entries.flatten() {
        let Ok(t) = e.file_type() else { continue };
        if t.is_dir() {
            let (b, n, m) = walk(&e.path());
            out = (out.0 + b, out.1 + n, out.2.max(m));
        } else if let Ok(meta) = e.metadata() {
            let modified = (meta.modified().ok())
                .and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_secs() as i64);
            out = (out.0 + meta.len(), out.1 + 1, out.2.max(modified));
        }
    }
    out
}

/// Measure something (away from the UI thread): none when nothing of it's
/// here.
fn measure(p: Plan) -> Option<Kept> {
    let (mut bytes, mut files, mut newest) = (0, 0, 0);
    for d in &p.dirs {
        let (b, n, m) = walk(d);
        bytes += b;
        files += n;
        newest = newest.max(m);
    }
    if files == 0 {
        return None;
    }
    let first = p.dirs.first().cloned().unwrap_or_default();
    let (mut here, mut books) = (Vec::new(), Vec::new());
    let what = match &p.count {
        Count::Episodes(s) => {
            let named: Vec<(String, u64)> = (s.video_files().iter())
                .filter_map(|f| {
                    let rel = f.strip_prefix(&s.folder).ok()?;
                    Some((rel.to_string_lossy().into_owned(), 0))
                })
                .collect();
            let refs: Vec<(&str, u64)> = named.iter().map(|(n, l)| (n.as_str(), *l)).collect();
            let its = crate::numbering::From::Its;
            let mut episodes: Vec<u32> = (s.numbering().episodes_of_files(&refs, its).into_iter())
                .flatten()
                .collect();
            episodes.sort_unstable();
            episodes.dedup();
            here = episodes;
            match (here.len(), named.len()) {
                (0, 0) => count(files, "file", "files"),
                (0, n) => count(n, "video", "videos"),
                (n, _) => count(n, "episode", "episodes"),
            }
        }
        Count::Copies(copies) => {
            here = (copies.iter())
                .filter(|(_, p)| p.is_file())
                .map(|(n, _)| *n)
                .collect();
            let n = here.len();
            if n == 0 {
                count(files, "file", "files")
            } else {
                count(n, "offline copy", "offline copies")
            }
        }
        Count::Books => {
            books = crate::manga::files::scan(&first);
            let volumes = books.iter().filter(|b| b.key.starts_with('v')).count();
            let chapters = books.len() - volumes;
            match (chapters, volumes) {
                (0, 0) => count(files, "file", "files"),
                (c, 0) => count(c, "chapter", "chapters"),
                (0, v) => count(v, "volume", "volumes"),
                (c, v) => format!(
                    "{} and {}",
                    count(c, "chapter", "chapters"),
                    count(v, "volume", "volumes")
                ),
            }
        }
        Count::Game { installed } => {
            let extras = std::fs::read_dir(first.join("Extras"))
                .map(|d| d.flatten().count())
                .unwrap_or(0);
            match (installed, extras) {
                (true, 0) => "game".to_owned(),
                (true, n) => format!("game and {}", count(n, "extra", "extras")),
                (false, 0) => count(files, "file", "files"),
                (false, n) => count(n, "extra", "extras"),
            }
        }
        Count::Videos(one, many) => {
            here = super::kept_play::numbered(&first).into_keys().collect();
            let n = (std::fs::read_dir(&first).into_iter().flatten().flatten())
                .filter(|e| crate::remux::is_video(&e.path()))
                .count();
            match n {
                0 => count(files, "file", "files"),
                n => count(n, one, many),
            }
        }
    };
    let what = what + p.whose;
    Some(Kept {
        last: match p.held {
            Held::Remuxed(_) | Held::Copies(_) => newest,
            _ => p.last,
        },
        held: p.held,
        kind: p.kind,
        title: p.title,
        cover: p.cover,
        bytes,
        what,
        added: p.added,
        dirs: p.dirs,
        episodes: here,
        books,
        adult: p.adult,
    })
}

/// Free space on the disk a folder's on (its nearest folder that's there),
/// where it can be told.
fn free_space(path: &Path) -> Option<u64> {
    let dir = path.ancestors().find(|p| p.is_dir())?;
    crate::fsutil::free_space(dir)
}

/// Everything in a folder deleted (the folder itself stays): what went,
/// and the first failure. Links are deleted, never followed.
fn empty_folder(dir: &Path) -> (Vec<PathBuf>, Option<String>) {
    let mut gone = Vec::new();
    let mut failed = None;
    let Ok(entries) = std::fs::read_dir(dir) else {
        return (gone, failed);
    };
    for e in entries.flatten() {
        let path = e.path();
        let result = match e.file_type() {
            Ok(t) if t.is_dir() => std::fs::remove_dir_all(&path),
            _ => std::fs::remove_file(&path),
        };
        match result {
            Ok(()) => gone.push(path),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => gone.push(path),
            Err(err) => {
                failed.get_or_insert(format!("couldn't delete {}: {err}", path.display()));
            }
        }
    }
    (gone, failed)
}

/// What was kept about a series' files goes with them; what you've
/// watched stays.
fn forget_files(s: &mut Series) {
    s.offline.retain(|_, p| p.exists());
    s.releases.clear();
    s.applied.clear();
}

impl App {
    pub(super) fn storage_action(&mut self, action: StorageAction) {
        match action {
            StorageAction::Open => self.open_storage(),
            StorageAction::Sort(sort) => {
                if let Page::Storage(sp) = &mut self.page {
                    sp.sort = sort;
                }
            }
            StorageAction::Kind(kind) => {
                if let Page::Storage(sp) = &mut self.page {
                    sp.kind = kind;
                }
            }
            StorageAction::Show(held) => match held {
                Held::Anime(id) => self.open_series(id),
                Held::Book(id) => {
                    self.manga_action(super::manga_ui::MangaAction::OpenSaved(id));
                }
                Held::Vn(id) => self.vn_action(VnAction::OpenSaved(id)),
                Held::Remuxed(_) => self.open_playlist(),
                Held::Elsewhere(id) => {
                    if let Some(s) = self.stored_series(&held).cloned() {
                        // (In the library shown too: as it is there.)
                        match self.library.find(id) {
                            Some(_) => self.open_series(id),
                            None => self.show_series(&s),
                        }
                    }
                }
                Held::Copies(_) => {}
            },
            StorageAction::AskDelete(held) => {
                if let Some(why) = self.storage_why_not(&held) {
                    self.set_error(why);
                    return;
                }
                match self.stored_title(&held) {
                    Some(title) => self.confirm_delete = Some((DeleteTarget::Stored(held), title)),
                    None => self.set_info("There are no files to delete"),
                }
            }
            StorageAction::Delete(held) => self.delete_stored(held),
        }
    }

    /// Open the page, and measure what's kept here (open already: measured
    /// again).
    pub(super) fn open_storage(&mut self) {
        if matches!(self.page, Page::Storage(_)) {
            self.measure_storage();
            return;
        }
        self.cancel_listing();
        self.page = Page::Storage(StoragePage {
            kept: None,
            hidden: 0,
            measuring: false,
            sort: Sort::default(),
            kind: None,
            free: None,
            other: None,
            seq: 0,
        });
        self.measure_storage();
    }

    /// Measure what's kept here again (the page shows what it had
    /// meanwhile).
    pub(super) fn measure_storage(&mut self) {
        if !matches!(self.page, Page::Storage(_)) {
            return;
        }
        let other = self.other_library();
        let plans = self.storage_plans(&other);
        let library = self.library_dir();
        let Page::Storage(sp) = &mut self.page else {
            return;
        };
        sp.other = Some(other);
        let seq = SEQ.fetch_add(1, Ordering::Relaxed) + 1;
        sp.seq = seq;
        sp.measuring = true;
        self.spawn(async move {
            let measured = tokio::task::spawn_blocking(move || {
                let kept: Vec<Kept> = plans.into_iter().filter_map(measure).collect();
                (kept, free_space(&library))
            })
            .await;
            let (kept, free) = measured.unwrap_or_default();
            Msg::StorageMeasured { seq, kept, free }
        });
    }

    pub(super) fn storage_measured(&mut self, seq: u64, kept: Vec<Kept>, free: Option<u64>) {
        let adult = self.adult_on();
        if let Page::Storage(sp) = &mut self.page
            && sp.seq == seq
        {
            // (What there is to read, known without looking again.)
            for k in &kept {
                if let Held::Book(id) = k.held {
                    self.manga.know_local(id, k.books.clone());
                }
            }
            let (kept, hidden): (Vec<Kept>, Vec<Kept>) =
                kept.into_iter().partition(|k| adult || !k.adult);
            sp.hidden = hidden.iter().map(|k| k.bytes).sum();
            sp.kept = Some(kept);
            sp.free = free;
            sp.measuring = false;
            // (A kind no longer kept here: all of them.)
            if sp.kind.is_some_and(|k| !sp.kinds().contains(&k)) {
                sp.kind = None;
            }
        }
    }

    /// The anime series a row's of, if it's (still) in its library.
    fn stored_series(&self, held: &Held) -> Option<&Series> {
        match (held, &self.page) {
            (Held::Anime(id), _) => self.library.find(*id),
            (Held::Elsewhere(id), Page::Storage(sp)) => sp.other.as_ref()?.find(*id),
            _ => None,
        }
    }

    /// An anime series' folders here: its own, or, when it's on your
    /// servers, its offline copies' (wherever they were saved).
    fn anime_dirs(&self, s: &Series) -> Vec<PathBuf> {
        let mut dirs = self.series_dirs(s);
        let offline = self.library_dir().join("Offline");
        for copy in s.offline.values() {
            if let Some(d) = copy.parent()
                && crate::fsutil::within(d, &offline)
                && d != offline
                && self.deletable(d)
                && !dirs.iter().any(|x| x == d)
            {
                dirs.push(d.to_owned());
            }
        }
        dirs
    }

    /// A manga's (novel's) folder here.
    fn book_dirs(&self, id: u64) -> Vec<PathBuf> {
        (self.manga.library.find(id).map(|s| s.folder.clone()))
            .filter(|d| self.deletable(d))
            .into_iter()
            .collect()
    }

    /// A visual novel's folder here.
    fn vn_dirs(&self, id: u32) -> Vec<PathBuf> {
        let root = self.vn_root();
        (self.vn.library.find(id).map(|e| e.folder.clone()))
            .filter(|d| d.starts_with(&root) && self.deletable(d))
            .into_iter()
            .collect()
    }

    /// What there is to measure: everything in the libraries (`other`:
    /// the one that isn't shown), offline copies neither knows of, and the
    /// remuxed copies.
    fn storage_plans(&self, other: &Library) -> Vec<Plan> {
        let mut plans: Vec<Plan> = Vec::new();
        let shown = self.library.series.iter().map(|s| (s, true));
        for (s, shown) in shown.chain(other.series.iter().map(|s| (s, false))) {
            let mut dirs = self.anime_dirs(s);
            // (18+ series are in both libraries: listed once.)
            dirs.retain(|d| !plans.iter().any(|p| p.dirs.contains(d)));
            let last = s.watched.values().map(|w| w.at).max().unwrap_or(0);
            let cover = (s.cover.clone()).or(s.details.as_ref().and_then(|d| d.cover.clone()));
            plans.push(Plan {
                held: match shown {
                    true => Held::Anime(s.anilist_id),
                    false => Held::Elsewhere(s.anilist_id),
                },
                kind: MediaKind::Anime,
                title: s.title().to_owned(),
                cover,
                last,
                added: s.added,
                dirs,
                count: if s.remote.is_some() {
                    Count::Copies(s.offline.clone())
                } else {
                    Count::Episodes(Box::new(s.clone()))
                },
                whose: match (shown, s.remote.is_some()) {
                    (true, _) => "",
                    (false, true) => " from your servers",
                    (false, false) => " in your local library",
                },
                adult: s.is_adult(),
            });
        }
        // Offline copies of what's in neither library now (taken off your
        // servers since). Not in a series' own folder, though it's called
        // "Offline".
        let offline = self.library_dir().join("Offline");
        for e in std::fs::read_dir(&offline).into_iter().flatten().flatten() {
            let dir = e.path();
            let known = |d: &PathBuf| crate::fsutil::within(&dir, d);
            if e.file_type().is_ok_and(|t| t.is_dir())
                && self.deletable(&dir)
                && !plans.iter().any(|p| p.dirs.iter().any(known))
            {
                plans.push(Plan {
                    held: Held::Copies(dir.clone()),
                    kind: MediaKind::Anime,
                    title: e.file_name().to_string_lossy().into_owned(),
                    cover: None,
                    last: 0,
                    added: 0,
                    adult: self.adult_folder(other, &dir),
                    dirs: vec![dir],
                    count: Count::Videos("offline copy", "offline copies"),
                    whose: "",
                });
            }
        }
        for s in &self.manga.library.series {
            let last = s.read.values().map(|r| r.at).max().unwrap_or(0);
            let cover = (s.cover.clone()).or(s.details.as_ref().and_then(|d| d.cover.clone()));
            plans.push(Plan {
                held: Held::Book(s.anilist_id),
                kind: s.kind(),
                title: s.title().to_owned(),
                cover,
                last,
                added: s.added,
                dirs: self.book_dirs(s.anilist_id),
                count: Count::Books,
                whose: "",
                adult: s.is_adult(),
            });
        }
        for e in &self.vn.library.items {
            let cover = (e.vn.cover_safe() || self.adult_on())
                .then(|| e.vn.cover.clone())
                .flatten();
            plans.push(Plan {
                held: Held::Vn(e.vn.id),
                kind: MediaKind::VisualNovel,
                title: e.vn.title.clone(),
                cover,
                last: e.last_played,
                added: e.added,
                dirs: self.vn_dirs(e.vn.id),
                count: Count::Game {
                    installed: e.installed.is_some(),
                },
                whose: "",
                adult: e.is_adult(),
            });
        }
        for r in super::playlist_page::scan_remuxes(&self.remux_root()) {
            plans.push(Plan {
                held: Held::Remuxed(r.dir.clone()),
                kind: MediaKind::Anime,
                title: r.name,
                cover: None,
                last: 0,
                added: 0,
                adult: self.adult_folder(other, &r.dir),
                dirs: vec![r.dir],
                count: Count::Videos("remuxed episode", "remuxed episodes"),
                whose: "",
            });
        }
        plans.retain(|p| !p.dirs.is_empty());
        plans
    }

    /// What it's called, if it's (still) in its library.
    pub(super) fn stored_title(&self, held: &Held) -> Option<String> {
        match held {
            Held::Anime(_) | Held::Elsewhere(_) => {
                self.stored_series(held).map(|s| s.title().to_owned())
            }
            Held::Book(id) => self.manga.library.find(*id).map(|s| s.title().to_owned()),
            Held::Vn(id) => self.vn.library.find(*id).map(|e| e.vn.title.clone()),
            Held::Remuxed(dir) | Held::Copies(dir) => (dir.is_dir())
                .then(|| dir.file_name().map(|n| n.to_string_lossy().into_owned()))
                .flatten(),
        }
    }

    /// Why its files can't be deleted now: it's playing, open in the
    /// reader, or still downloading.
    pub(super) fn storage_why_not(&self, held: &Held) -> Option<String> {
        const DOWNLOADING: &str = "This is still downloading. Let it finish, or remove it on the \
                                   Downloads page first";
        if self.playing_kept(held) {
            return Some("This is playing. Close the player first".into());
        }
        match held {
            Held::Anime(id) | Held::Elsewhere(id) => {
                let s = self.stored_series(held)?;
                // (Offline copies are your servers' library's.)
                let coming = if s.remote.is_some() {
                    self.saving_offline(|j| j.anilist == *id)
                } else {
                    self.series_downloads(s).len() > 0
                };
                coming.then(|| DOWNLOADING.into())
            }
            Held::Copies(dir) => self
                .saving_offline(|j| self.offline_dir(&j.title) == *dir)
                .then(|| DOWNLOADING.into()),
            Held::Book(id) => {
                let open = (self.reader.reading.as_ref()).is_some_and(|r| r.id == *id)
                    || (self.reader.novel.as_ref()).is_some_and(|r| r.id == *id);
                if open {
                    return Some("This is open in the reader. Close it first".into());
                }
                let folder = self.book_dirs(*id).into_iter().next();
                let downloads = self
                    .downloads_for(folder.as_deref(), &Default::default())
                    .len();
                (downloads > 0 || self.manga_torrents_coming(*id)).then(|| DOWNLOADING.into())
            }
            Held::Vn(id) => (self.vn.downloads.contains_key(id)
                || self.vn.steam_downloads.contains(id))
            .then(|| DOWNLOADING.into()),
            Held::Remuxed(_) => None,
        }
    }

    /// What deleting it is asked as: "Delete what Lamp Street has here?",
    /// and what goes and what stays.
    pub(super) fn stored_question(&self, held: &Held) -> Option<(String, String)> {
        let title = self.stored_title(held)?;
        let bytes = match &self.page {
            Page::Storage(sp) => (sp.kept.iter().flatten())
                .find(|k| k.held == *held)
                .map(|k| (k.bytes, k.what.clone())),
            _ => None,
        };
        let what = match &bytes {
            Some((b, what)) => format!("{what}, {}", fmt_bytes(*b)),
            None => "its files".into(),
        };
        let note = match held {
            Held::Anime(_) | Held::Elsewhere(_)
                if (self.stored_series(held)).is_some_and(|s| s.remote.is_some()) =>
            {
                format!(
                    "This deletes the offline copies on this device ({what}). The copies on your \
                     server and your watch progress are kept. This can't be undone."
                )
            }
            Held::Copies(_) => format!(
                "This deletes the offline copies on this device ({what}). This series is no longer \
                 in your library, so you can't save them again from here. This can't be undone."
            ),
            Held::Anime(_) | Held::Elsewhere(_) => format!(
                "This deletes everything in its folder ({what}). It stays in your library with \
                 your watch progress, and you can download it again. This can't be undone."
            ),
            Held::Book(_) => format!(
                "This deletes everything in its folder ({what}). It stays in your library with \
                 your reading progress, and you can save it again. This can't be undone."
            ),
            Held::Vn(_) => format!(
                "This deletes everything in its folder ({what}). It stays in your library with \
                 your play time. Any saves the game keeps in its folder are deleted too. This can't \
                 be undone."
            ),
            Held::Remuxed(dir) => format!(
                "This deletes the remuxed copies in {} ({what}). The episodes in your library are \
                 kept. This can't be undone.",
                dir.display()
            ),
        };
        let question = match held {
            Held::Remuxed(_) => format!("Delete the remuxed copies of {title}?"),
            _ => format!("Delete {title}'s files?"),
        };
        Some((question, note))
    }

    /// Delete what it has here (asked already): it stays in its library.
    fn delete_stored(&mut self, held: Held) {
        self.confirm_delete = None;
        if let Some(why) = self.storage_why_not(&held) {
            self.set_error(why);
            return;
        }
        let Some(title) = self.stored_title(&held) else {
            self.set_info("There are no files to delete");
            return;
        };
        let freed = match &self.page {
            Page::Storage(sp) => (sp.kept.iter().flatten())
                .find(|k| k.held == held)
                .map(|k| k.bytes),
            _ => None,
        };
        let dirs = match &held {
            Held::Anime(_) | Held::Elsewhere(_) => (self.stored_series(&held))
                .map(|s| self.anime_dirs(s))
                .unwrap_or_default(),
            Held::Copies(dir) => vec![dir.clone()],
            Held::Book(id) => self.book_dirs(*id),
            Held::Vn(id) => self.vn_dirs(*id),
            Held::Remuxed(dir) => {
                self.delete_remux(dir);
                self.measure_storage();
                return;
            }
        };
        // (Its game's own goings: its entry, its non-Steam game.)
        if let Held::Vn(id) = held {
            self.vn_action(VnAction::Uninstall(id));
        }
        let mut gone = Vec::new();
        let mut failed = None;
        for d in &dirs {
            let (g, f) = empty_folder(d);
            gone.extend(g);
            failed = failed.or(f);
        }
        match &held {
            Held::Anime(id) => {
                let id = *id;
                if let Some(s) = self.library.find_mut(id) {
                    forget_files(s);
                }
                self.library.save_or_warn();
                self.to_delete
                    .retain(|f| !matches!(f, super::deleting::Finished::Episode(i, _) if *i == id));
                self.pages.last_stats = None;
            }
            Held::Elsewhere(id) => {
                // (Read again: a copy may have been saved since.)
                let mut other = self.other_library();
                if let Some(s) = other.find_mut(*id) {
                    forget_files(s);
                    other.save_or_warn();
                }
            }
            Held::Book(id) => {
                let id = *id;
                self.to_delete
                    .retain(|f| !matches!(f, super::deleting::Finished::Book(i, _) if *i == id));
                self.manga.rescan(id, true);
            }
            // (Its folder's no series': gone too, if it's empty now.)
            Held::Copies(dir) => {
                let _ = std::fs::remove_dir(dir);
            }
            Held::Vn(_) | Held::Remuxed(_) => {}
        }
        self.others_changed();
        // Nothing in the playlist is left pointing at what went.
        let lost: Vec<PathBuf> = (self.playlist.items.iter())
            .map(|i| i.path.clone())
            .filter(|p| dirs.iter().any(|d| p.starts_with(d)) && !p.exists())
            .collect();
        self.playlist.forget(&lost);
        match failed {
            Some(e) => self.set_error(format!("Deleted some of {title}'s files, but {e}")),
            None => {
                let freed = freed.map_or(String::new(), |b| format!(" ({})", fmt_bytes(b)));
                let stays = match &held {
                    Held::Copies(_) => "",
                    _ => ". It's still in your library",
                };
                self.set_info(format!("Deleted {title}'s files{freed}{stays}"));
            }
        }
        tracing::info!("storage: deleted {} things of {title}", gone.len());
        self.measure_storage();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn how_long_ago() {
        let now = 1_000_000_000;
        let day = 86_400;
        assert_eq!(ago(now, now - 60), "today");
        assert_eq!(ago(now, now - day - 5), "yesterday");
        assert_eq!(ago(now, now - 5 * day), "5 days ago");
        assert_eq!(ago(now, now - 21 * day), "3 weeks ago");
        assert_eq!(ago(now, now - 125 * day), "4 months ago");
        assert_eq!(ago(now, now - 400 * day), "a year ago");
        assert_eq!(ago(now, now - 800 * day), "2 years ago");
        // (A clock that's moved back: today.)
        assert_eq!(ago(now, now + day), "today");
    }

    /// A folder's size is everything in it, every folder down.
    #[test]
    fn a_folder_measured_and_emptied() {
        let dir = tempfile::tempdir().unwrap();
        let top = dir.path().join("Night Tide");
        std::fs::create_dir_all(top.join("Season 1/Subs")).unwrap();
        std::fs::write(top.join("Night Tide - 01.mkv"), vec![0; 1000]).unwrap();
        std::fs::write(top.join("Season 1/Night Tide - 02.mkv"), vec![0; 2000]).unwrap();
        std::fs::write(top.join("Season 1/Subs/02.ass"), vec![0; 30]).unwrap();
        let (bytes, files, newest) = walk(&top);
        assert_eq!((bytes, files), (3030, 3));
        assert!(newest > 0);
        let (gone, failed) = empty_folder(&top);
        assert_eq!((gone.len(), failed), (2, None));
        assert!(top.is_dir(), "the folder itself stays");
        assert_eq!(walk(&top), (0, 0, 0));
    }
}
