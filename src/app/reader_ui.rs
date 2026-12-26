//! Reading manga: a manga's chapters on MangaDex (in your languages'
//! subtitle language, else English), the chapter open (its pages, the page
//! you're on, how they're shown), where you are kept, and your lists told
//! when a chapter's read to its end. The desktop and the phone draw it.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::discover_ui::Loaded;
use super::manga_ui::MangaAction;
use super::{App, Msg, Page};
use crate::manga::pages::PageStore;
use crate::manga::{ReadMark, ReadMode};
use crate::mangadex::{Chapter, Title};
use crate::media::MediaKind;

/// How long a chapter list is kept before it's asked for again.
const CHAPTERS_FOR: Duration = Duration::from_secs(30 * 60);
/// How soon one that couldn't be had is tried again.
const RETRY_AFTER: Duration = Duration::from_secs(2 * 60);
/// How long read marks wait to be saved (page turns come quickly).
const SAVE_AFTER: Duration = Duration::from_secs(3);

/// A manga's chapters on MangaDex.
pub(super) struct ChapterList {
    /// MangaDex's manga; none when it hasn't got it (or hasn't linked it
    /// to AniList).
    pub(super) title: Option<Title>,
    /// One a number, in order.
    pub(super) chapters: Vec<Chapter>,
    /// Their language (MangaDex's code), and whether it's English for want
    /// of yours.
    pub(super) lang: String,
    pub(super) fallback: bool,
    /// Which volume each chapter's in, as MangaDex has it in any language.
    pub(super) volumes: Vec<(f64, String)>,
}

pub(super) struct ReaderState {
    pub(super) store: Arc<PageStore>,
    pub(super) chapters: HashMap<u64, (Loaded<ChapterList>, Instant)>,
    /// A manga's chapters on the other sites (Weeb Central, MangaPill).
    pub(super) online: HashMap<u64, (Loaded<Vec<Chapter>>, Instant)>,
    pub(super) reading: Option<Reading>,
    /// A novel's volume being read.
    pub(super) novel: Option<super::novel_reader_ui::NovelReading>,
    /// A chapter being got from a torrent, to open once it's here.
    pub(super) awaiting: Option<(u64, String)>,
    /// Read marks changed and not saved yet: since when.
    pub(super) dirty: Option<Instant>,
    seq: u64,
}

impl ReaderState {
    /// A manga's chapters: MangaDex's (when it's been asked), and those on
    /// disk it hasn't got (imported volumes, say).
    pub(super) fn contents_with(
        &self,
        id: u64,
        local: &[crate::manga::files::LocalBook],
    ) -> Vec<Chapter> {
        let mut out: Vec<Chapter> = self
            .list(id)
            .map(|l| l.chapters.clone())
            .unwrap_or_default();
        for b in local {
            if out.iter().any(|c| c.key() == b.key) {
                continue;
            }
            out.push(Chapter {
                id: format!("{}{}", super::manga_ui::LOCAL, b.key),
                number: b.number.clone(),
                volume: b.volume.clone(),
                // A volume's file says which release it is; a chapter's
                // only its number again.
                title: b.number.is_none().then(|| b.name.clone()),
                ..Default::default()
            });
        }
        out
    }

    pub(super) fn new(store: Arc<PageStore>) -> Self {
        Self {
            store,
            chapters: HashMap::new(),
            online: HashMap::new(),
            reading: None,
            novel: None,
            awaiting: None,
            dirty: None,
            seq: 0,
        }
    }

    /// A manga's chapters, once read.
    pub(super) fn list(&self, id: u64) -> Option<&ChapterList> {
        match self.chapters.get(&id) {
            Some((Loaded::Ready(l), _)) => Some(l),
            _ => None,
        }
    }

    /// A manga's chapters on the other sites, once read.
    pub(super) fn online_list(&self, id: u64) -> Option<&[Chapter]> {
        match self.online.get(&id) {
            Some((Loaded::Ready(l), _)) => Some(l),
            _ => None,
        }
    }
}

/// The chapter open.
pub(super) struct Reading {
    pub(super) id: u64,
    pub(super) title: String,
    pub(super) chapter: Chapter,
    /// What its pages are registered by (a MangaDex chapter's ID, or a
    /// saved one's).
    token: String,
    /// Read from a file here (not MangaDex).
    pub(super) saved: bool,
    /// Its page count, once MangaDex says where they are.
    pub(super) count: Loaded<usize>,
    /// The page shown (from 0); the count itself is past the end (what's
    /// next).
    pub(super) at: usize,
    pub(super) mode: ReadMode,
    pub(super) rtl: bool,
    /// What's said while its pages are coming (from a torrent, say).
    pub(super) note: Option<String>,
    seq: u64,
    /// Times a watch party moved it (its page): the view goes there.
    pub(super) moves: u64,
}

impl Reading {
    /// What its pages are registered by.
    pub(super) fn token(&self) -> &str {
        &self.token
    }

    /// Pages shown at once.
    pub(super) fn step(&self) -> usize {
        if self.mode == ReadMode::Double { 2 } else { 1 }
    }

    pub(super) fn pages(&self) -> Option<usize> {
        match self.count {
            Loaded::Ready(n) => Some(n),
            _ => None,
        }
    }

    /// Past the last page: what's next shown.
    pub(super) fn at_end(&self) -> bool {
        self.pages().is_some_and(|n| self.at >= n)
    }
}

#[derive(Clone, Debug)]
pub(super) enum ReaderAction {
    /// A manga's chapter (by its key), from where it was left.
    Open {
        id: u64,
        key: String,
    },
    /// A chapter the calendar has (the manga's own list may not be read
    /// yet).
    OpenChapter {
        id: u64,
        chapter: Box<Chapter>,
    },
    /// Pages on (or back), as many as are shown at once each.
    Turn(i32),
    /// To a page (from 0).
    Go(usize),
    Mode(ReadMode),
    /// Right to left, or left to right.
    Flip,
    Next,
    Prev,
    Close,
    /// Its pages asked for again.
    Retry,
    /// A manga's chapters asked for again.
    Refresh(u64),
    /// In a novel's volume.
    Novel(super::novel_reader_ui::NovelAction),
}

impl App {
    pub(super) fn reader_action(&mut self, action: ReaderAction) {
        match action {
            ReaderAction::Open { id, key } => self.open_chapter(id, &key),
            ReaderAction::OpenChapter { id, chapter } => {
                let key = chapter.key();
                let known = self.chapters_of(id).into_iter().find(|c| c.key() == key);
                self.open_found(id, known.unwrap_or(*chapter));
            }
            ReaderAction::Turn(by) => {
                let Some(r) = &mut self.reader.reading else {
                    return;
                };
                let Some(n) = r.pages() else { return };
                let to = r.at as i64 + i64::from(by) * r.step() as i64;
                // Past the end, then on: the next chapter.
                if r.at >= n && by > 0 {
                    self.reader_action(ReaderAction::Next);
                    return;
                }
                r.at = to.clamp(0, n as i64) as usize;
                self.mark_read();
            }
            ReaderAction::Go(page) => {
                let Some(r) = &mut self.reader.reading else {
                    return;
                };
                if let Some(n) = r.pages() {
                    r.at = page.min(n);
                    self.mark_read();
                }
            }
            ReaderAction::Mode(mode) => {
                let Some(r) = &mut self.reader.reading else {
                    return;
                };
                r.mode = mode;
                let id = r.id;
                if let Some(s) = self.manga.library.find_mut(id) {
                    s.mode = Some(mode);
                    self.reader.dirty = Some(Instant::now());
                }
            }
            ReaderAction::Flip => {
                let Some(r) = &mut self.reader.reading else {
                    return;
                };
                r.rtl = !r.rtl;
                let (id, rtl) = (r.id, r.rtl);
                if let Some(s) = self.manga.library.find_mut(id) {
                    s.rtl = Some(rtl);
                    self.reader.dirty = Some(Instant::now());
                }
            }
            ReaderAction::Next | ReaderAction::Prev => {
                let Some(r) = &self.reader.reading else {
                    return;
                };
                let id = r.id;
                let key = r.chapter.key();
                let contents = self.shown_chapters(id);
                let Some(i) = contents.iter().position(|c| c.key() == key) else {
                    return;
                };
                let to = if matches!(action, ReaderAction::Next) {
                    contents.get(i + 1)
                } else {
                    i.checked_sub(1).and_then(|i| contents.get(i))
                };
                match to.map(Chapter::key) {
                    Some(k) => self.open_chapter(id, &k),
                    None if matches!(action, ReaderAction::Next) => {
                        self.set_info("There are no more chapters");
                    }
                    None => {}
                }
            }
            ReaderAction::Close => {
                self.reader.reading = None;
                self.reader.novel = None;
                self.save_read_marks();
            }
            ReaderAction::Novel(a) => self.novel_action(a),
            ReaderAction::Retry => {
                if let Some(r) = &self.reader.reading {
                    let (id, key) = (r.id, r.chapter.key());
                    self.open_chapter(id, &key);
                }
            }
            ReaderAction::Refresh(id) => {
                self.reader.chapters.remove(&id);
                self.reader.online.remove(&id);
            }
        }
    }

    /// Open a chapter: from the page it was left on (or its start), its
    /// pages asked for. Reading a manga adds it to the library, as
    /// downloading an anime does. One only another site has opens there.
    fn open_chapter(&mut self, id: u64, key: &str) {
        if let Some(chapter) = self.chapters_of(id).into_iter().find(|c| c.key() == key) {
            self.open_found(id, chapter);
        }
    }

    /// Open a chapter: in the volume saved here that holds it, else by
    /// itself.
    fn open_found(&mut self, id: u64, chapter: Chapter) {
        let key = &chapter.key();
        if self
            .reader
            .awaiting
            .as_ref()
            .is_some_and(|(m, k)| *m == id && k != key)
        {
            self.reader.awaiting = None;
        }
        // A chapter in a volume saved here: read in the volume, from where
        // it starts when the volume's pages say.
        if self.manga.local_book(id, key).is_none()
            && chapter.number.is_some()
            && let Some(v) = chapter.volume_number()
            && self.manga.local_book(id, &format!("v{v}")).is_some()
        {
            let start = self.start_in_volume(id, &chapter);
            // Not known where in the volume it starts: read from where it's
            // to be had by itself (online), if it is.
            let elsewhere = !chapter.id.starts_with(super::manga_ui::LOCAL)
                && !chapter.id.starts_with(crate::mangadex::TORRENT)
                && chapter.external.is_none();
            if start.is_none() && elsewhere {
                return self.open_chapter_itself(id, chapter);
            }
            let volume = format!("v{v}");
            self.open_chapter(id, &volume);
            if let Some(at) = start
                && let Some(r) = &mut self.reader.reading
                && r.id == id
                && r.chapter.key() == volume
            {
                r.at = at;
                self.mark_read();
            }
            return;
        }
        self.open_chapter_itself(id, chapter);
    }

    /// Open a chapter by itself (not in a volume holding it).
    pub(super) fn open_chapter_itself(&mut self, id: u64, chapter: Chapter) {
        let key = chapter.key();
        let key = key.as_str();
        // A web novel's chapter not saved here: its text, made an EPUB of
        // its own, read as a volume is.
        if crate::manga::webnovel::is_chapter(&chapter.id)
            && self.manga.local_book(id, key).is_none()
        {
            self.read_web_chapter(id, chapter);
            return;
        }
        // A novel's e-book: read here (an EPUB), else in an e-book app.
        if let Some(b) = self.manga.local_book(id, key)
            && crate::manga::volumes::is_book_file(&b.name)
        {
            if b.name.to_ascii_lowercase().ends_with(".epub") {
                let path = b.path.clone();
                self.open_novel(id, key, &path);
            } else {
                let folder = b.path.parent().map(|p| p.display().to_string());
                self.set_info(format!(
                    "Ichioshi reads EPUBs. Open {} in another app (it's in {})",
                    b.name,
                    folder.unwrap_or_default()
                ));
            }
            return;
        }
        // Saved here: read from its file (no network wanted).
        let saved = self
            .manga
            .local_book(id, key)
            .map(|b| crate::manga::files::pages_of(&b.path).map_err(|e| format!("{e:#}")));
        if saved.is_none()
            && let Some(url) = &chapter.external
        {
            self.ctx.open_url(url);
            return;
        }
        // Only a torrent has it: from there, opened once it's here.
        if saved.is_none() && chapter.id.starts_with(crate::mangadex::TORRENT) {
            self.get_from_torrent(id, chapter);
            return;
        }
        if self.manga.library.find(id).is_none()
            && matches!(&self.page, Page::Manga(mp) if mp.media.id == id)
        {
            self.manga_action(MangaAction::Add);
        }
        self.save_read_marks();
        let series = self.manga.library.find(id);
        let (mode, rtl) = series.map_or((ReadMode::Single, true), |s| s.reading());
        // A WEBTOON episode's one long strip: read down the page (unless
        // you've chosen otherwise for it).
        let (mode, rtl) = match crate::manga::online::Site::of(&chapter.id) {
            Some(crate::manga::online::Site::Webtoon)
                if series.is_none_or(|s| s.mode.is_none()) =>
            {
                (ReadMode::Vertical, false)
            }
            _ => (mode, rtl),
        };
        let at = series
            .and_then(|s| s.read.get(key))
            .filter(|m| !m.done)
            .map_or(0, |m| m.page as usize);
        let title = series.map(|s| s.title().to_owned()).unwrap_or_default();
        self.reader.seq += 1;
        let seq = self.reader.seq;
        if let Some(pages) = saved {
            let token: String = format!("saved-{id}-{key}")
                .chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() || c == '-' || c == '.' {
                        c
                    } else {
                        '_'
                    }
                })
                .collect();
            let count = match pages {
                Ok(p) if p.is_empty() => Loaded::Failed("it has no pages".into()),
                Ok(p) => {
                    let n = p.len();
                    self.reader.store.register(&token, p);
                    Loaded::Ready(n)
                }
                Err(e) => Loaded::Failed(e),
            };
            let ready = matches!(count, Loaded::Ready(_));
            self.reader.reading = Some(Reading {
                id,
                title,
                chapter,
                token,
                saved: true,
                count,
                at,
                mode,
                rtl,
                note: None,
                seq,
                moves: 0,
            });
            if ready {
                self.mark_read();
            }
            return;
        }
        let token = chapter.id.clone();
        let note = crate::manga::online::Site::of(&token)
            .map(|s| format!("Loading pages from {}…", s.name()));
        self.reader.reading = Some(Reading {
            id,
            title,
            chapter,
            token: token.clone(),
            saved: false,
            count: Loaded::Loading,
            at,
            mode,
            rtl,
            note,
            seq,
            moves: 0,
        });
        let store = self.reader.store.clone();
        self.spawn(async move {
            let result = store.prepare(&token).await.map_err(|e| format!("{e:#}"));
            Msg::ChapterReady { seq, result }
        });
    }

    /// Where a web novel's chapter read here (not saved) is kept a while
    /// (one from a site other than Novel Phoenix named so: its number's
    /// another chapter there).
    fn web_chapter_file(&self, id: u64, chapter: &Chapter) -> std::path::PathBuf {
        let key = chapter.key();
        let site = crate::manga::webnovel::site_of(&chapter.id);
        let name = if site == crate::manga::webnovel::NAME {
            format!("{key}.epub")
        } else {
            format!("{key} [{site}].epub")
        };
        self.state_dir
            .join("web-chapters")
            .join(id.to_string())
            .join(name)
    }

    /// A web novel's chapter: got (its text) and opened, unless something
    /// else is opened meanwhile.
    fn read_web_chapter(&mut self, id: u64, chapter: Chapter) {
        if self.manga.library.find(id).is_none()
            && matches!(&self.page, Page::Manga(mp) if mp.media.id == id)
        {
            self.manga_action(MangaAction::Add);
        }
        self.save_read_marks();
        let key = chapter.key();
        let path = self.web_chapter_file(id, &chapter);
        self.reader.seq += 1;
        if path.exists() {
            self.open_novel(id, &key, &path);
            return;
        }
        let seq = self.reader.seq;
        let series = self
            .manga
            .library
            .find(id)
            .map(|s| s.title().to_owned())
            .unwrap_or_default();
        self.set_info(format!(
            "Loading chapter {key} from {}…",
            crate::manga::webnovel::site_of(&chapter.id)
        ));
        let http = self.http.clone();
        self.spawn(async move {
            use crate::manga::webnovel;
            let result = async {
                let text = webnovel::chapter_text(&http, &chapter.id).await?;
                let book =
                    webnovel::epub(&series, &webnovel::title_of(&chapter), &chapter.id, &text)?;
                if let Some(dir) = path.parent() {
                    tokio::fs::create_dir_all(dir).await?;
                }
                tokio::fs::write(&path, book).await?;
                anyhow::Ok(path)
            }
            .await
            .map_err(|e| format!("{e:#}"));
            Msg::WebChapter {
                id,
                key,
                seq,
                result,
            }
        });
    }

    pub(super) fn handle_web_chapter(
        &mut self,
        id: u64,
        key: String,
        seq: u64,
        result: Result<std::path::PathBuf, String>,
    ) {
        // (Something else opened meanwhile: not this.)
        if self.reader.seq != seq {
            return;
        }
        match result {
            Ok(path) => {
                self.status = None;
                self.open_novel(id, &key, &path);
            }
            Err(e) => self.set_error(format!("Couldn't load chapter {key}: {e}")),
        }
    }

    pub(super) fn handle_chapter_ready(&mut self, seq: u64, result: Result<usize, String>) {
        let Some(r) = &mut self.reader.reading else {
            return;
        };
        if r.seq != seq {
            return;
        }
        match result {
            Ok(n) => {
                r.count = Loaded::Ready(n);
                r.at = r.at.min(n.saturating_sub(1));
                self.mark_read();
            }
            Err(e) => r.count = Loaded::Failed(e),
        }
    }

    /// Where the chapter open is, kept; read to its end, your lists told.
    fn mark_read(&mut self) {
        let Some(r) = &self.reader.reading else {
            return;
        };
        let Some(n) = r.pages() else { return };
        let (id, key, whole) = (r.id, r.chapter.key(), r.chapter.whole());
        let volume = r
            .chapter
            .volume
            .as_deref()
            .filter(|_| r.chapter.number.is_none())
            .and_then(|v| v.parse::<f64>().ok())
            .map(|v| v.floor() as u32);
        let page = r.at.min(n.saturating_sub(1)) as u32;
        let done_now = r.at + r.step() >= n;
        let Some(s) = self.manga.library.find_mut(id) else {
            return;
        };
        // Read to its end after all: no longer marked not read.
        if done_now && s.marks.get(&key) == Some(&false) {
            s.marks.remove(&key);
        }
        let mark = s.read.entry(key.clone()).or_insert_with(ReadMark::default);
        let newly = done_now && !mark.done;
        *mark = ReadMark {
            page,
            pages: n as u32,
            done: mark.done || done_now,
            at: chrono::Utc::now().timestamp(),
            spot: 0.0,
        };
        self.reader.dirty = Some(Instant::now());
        // Read to its end (this time): deleted once it's closed, if you've
        // said so.
        if done_now {
            self.finished(super::deleting::Finished::Book(id, key));
        }
        if newly && let Some(chapter) = whole {
            self.sync_watched(id, chapter);
        }
        // A whole volume read: your lists' volumes (when lists are synced).
        if newly
            && let Some(v) = volume
            && self.tracking.config.sync_watched
            && self.tracking.any()
            && !self.tracking.pending_of(MediaKind::Manga, id)
        {
            self.change_list_entry(id, crate::tracking::Change::Volumes(v));
        }
    }

    pub(super) fn save_read_marks(&mut self) {
        if self.reader.dirty.take().is_some() {
            self.manga.library.save_or_warn();
        }
    }

    /// Every tick: the manga page's chapters asked for, read marks saved
    /// a moment after they change.
    pub(super) fn reader_tick(&mut self) {
        // A watch party reading together: your place, or the host's.
        self.party_reading();
        if self
            .reader
            .dirty
            .is_some_and(|at| at.elapsed() >= SAVE_AFTER)
        {
            self.save_read_marks();
        }
        self.request_chapters();
        // The other sites' too: the page's manga's, and the one being read.
        let wanted: Vec<u64> = [
            match &self.page {
                Page::Manga(mp) => Some(mp.media.id),
                _ => None,
            },
            self.reader.reading.as_ref().map(|r| r.id),
        ]
        .into_iter()
        .flatten()
        .collect();
        for id in wanted {
            self.request_online(id);
        }
    }

    /// A manga's chapters on the other sites (an 18+ one's on nhentai,
    /// when 18+ is on), found by its names; asked again now and then.
    fn request_online(&mut self, id: u64) {
        // An nhentai gallery is its own one book.
        if let Some(gallery) = crate::manga::online::nhentai_gallery_of(id) {
            self.reader.online.entry(id).or_insert_with(|| {
                let book = Chapter {
                    id: format!("nh:{gallery}"),
                    number: Some("1".into()),
                    lang: "en".into(),
                    group: Some("nhentai · whole book".into()),
                    ..Default::default()
                };
                (Loaded::Ready(vec![book]), Instant::now())
            });
            return;
        }
        let fresh = match self.reader.online.get(&id) {
            Some((Loaded::Loading, _)) => true,
            Some((Loaded::Ready(_), at)) => at.elapsed() < CHAPTERS_FOR,
            Some((Loaded::Failed(_), at)) => at.elapsed() < RETRY_AFTER,
            None => false,
        };
        let adult = match &self.page {
            Page::Manga(mp) if mp.media.id == id => mp.media.adult,
            _ => self.manga.library.find(id).is_some_and(|s| s.adult),
        };
        let novel = self.book_kind(id) == MediaKind::Novel;
        // (A web novel's chapters: none 18+ there.)
        if fresh || (adult && !self.adult_on()) || (novel && adult) {
            return;
        }
        let language =
            crate::manga::online::nhentai_language(self.settings.prefs.subtitles.as_deref());
        let total = self.chapter_count(id);
        // Its English and romaji titles first.
        let mut names: Vec<String> = match &self.page {
            Page::Manga(mp) if mp.media.id == id => {
                [mp.media.english.clone(), mp.media.romaji.clone()]
                    .into_iter()
                    .flatten()
                    .collect()
            }
            _ => Vec::new(),
        };
        for n in self.manga_names(id) {
            if !names.contains(&n) {
                names.push(n);
            }
        }
        names.retain(|n| !n.trim().is_empty());
        if names.is_empty() {
            return;
        }
        // You read Japanese: a manga's on the Japanese publishers' sites
        // too, found by its Japanese name (its details, which have it,
        // waited for if they're coming).
        let reads_japanese = !novel && self.reads_japanese();
        if reads_japanese
            && !names.iter().any(|n| crate::manga::kakuyomu::japanese(n))
            && self.pages.details_loading.contains(&id)
        {
            return;
        }
        let sites = crate::manga::online::sites(reads_japanese);
        // A Japanese novel's on Kakuyomu too, found by its Japanese name:
        // its details (which have it) waited for, if they're coming.
        let japanese = novel && self.novel_japanese(id);
        if japanese
            && !names.iter().any(|n| crate::manga::kakuyomu::japanese(n))
            && self.pages.details_loading.contains(&id)
        {
            return;
        }
        let japanese_first = self.reads_japanese();
        let public_domain = novel && self.novel_public_domain(id);
        // (A site's own 18+ series: only with the 18+ setting on.)
        let adult_on = self.adult_on();
        let http = self.http.clone();
        self.reader
            .online
            .insert(id, (Loaded::Loading, Instant::now()));
        self.spawn(async move {
            // A novel: its chapters on Novel Phoenix (a web novel's, or one
            // translated chapter by chapter), or a Japanese one's on
            // Kakuyomu (its own, in Japanese); an old one's book on Standard
            // Ebooks or Project Gutenberg.
            if novel {
                let result = crate::manga::webnovel::look(
                    &http,
                    &names,
                    total,
                    japanese,
                    japanese_first,
                    public_domain,
                )
                .await
                .map_err(|e: anyhow::Error| format!("{e:#}"));
                return Msg::OnlineChapters { id, result };
            }
            if adult {
                let result =
                    crate::manga::online::nhentai_galleries(&http, &names, language, total)
                        .await
                        .map_err(|e| format!("{e:#}"));
                return Msg::OnlineChapters { id, result };
            }
            let mut all = Vec::new();
            let mut failed = Vec::new();
            // The sites asked at once (each spaced on its own), what they
            // have kept in their order.
            let asked: Vec<_> = (sites.iter().copied())
                .map(|site| {
                    let (http, names) = (http.clone(), names.clone());
                    tokio::spawn(async move {
                        match crate::manga::online::find(&http, site, Some(id), &names, adult_on)
                            .await?
                        {
                            Some(series) => crate::manga::online::chapters(&http, &series).await,
                            None => Ok(Vec::new()),
                        }
                    })
                })
                .collect();
            for (site, task) in sites.iter().copied().zip(asked) {
                let found = task
                    .await
                    .unwrap_or_else(|e| Err(anyhow::anyhow!("the search stopped: {e}")));
                match found {
                    Ok(list) => all.extend(list),
                    Err(e) => {
                        tracing::info!("{}: {e:#}", site.name());
                        failed.push(format!("{e:#}"));
                    }
                }
            }
            let result = if all.is_empty() && failed.len() == sites.len() {
                Err(failed.join("; "))
            } else {
                Ok(all)
            };
            Msg::OnlineChapters { id, result }
        });
    }

    pub(super) fn handle_online_chapters(&mut self, id: u64, result: Result<Vec<Chapter>, String>) {
        let loaded = match result {
            Ok(list) => Loaded::Ready(list),
            Err(e) => Loaded::Failed(e),
        };
        self.reader.online.insert(id, (loaded, Instant::now()));
        self.supersede_web_chapters(id);
    }

    fn request_chapters(&mut self) {
        // The page's manga's; else those of the one being read (opened from
        // elsewhere: the calendar, Storage), to go on to its next chapter.
        let (id, names) = match (&self.page, &self.reader.reading) {
            (Page::Manga(mp), _) => {
                let m = &mp.media;
                (
                    m.id,
                    vec![m.english.clone(), m.romaji.clone(), m.native.clone()],
                )
            }
            (_, Some(r)) if self.manga.library.find(r.id).is_some() => {
                let names = self.manga_names(r.id);
                (r.id, names.into_iter().map(Some).collect())
            }
            _ => return,
        };
        // An nhentai gallery's not on MangaDex, nor's a novel.
        if crate::manga::online::nhentai_gallery_of(id).is_some()
            || self.book_kind(id) == MediaKind::Novel
        {
            self.reader.chapters.entry(id).or_insert_with(|| {
                let none = ChapterList {
                    title: None,
                    chapters: Vec::new(),
                    lang: "en".into(),
                    fallback: false,
                    volumes: Vec::new(),
                };
                (Loaded::Ready(none), Instant::now())
            });
            return;
        }
        let fresh = match self.reader.chapters.get(&id) {
            Some((Loaded::Loading, _)) => true,
            Some((Loaded::Ready(_), at)) => at.elapsed() < CHAPTERS_FOR,
            Some((Loaded::Failed(_), at)) => at.elapsed() < RETRY_AFTER,
            None => false,
        };
        if fresh {
            return;
        }
        let details = self.details(id);
        let mut titles: Vec<String> = names.into_iter().flatten().collect();
        titles.extend(details.and_then(|d| d.native.clone()));
        titles.extend(details.map(|d| d.synonyms.clone()).unwrap_or_default());
        let mut once = std::collections::HashSet::new();
        titles.retain(|t| once.insert(t.clone()));
        let known = self.manga.library.find(id).and_then(|s| s.mangadex.clone());
        let lang =
            crate::mangadex::language(self.settings.prefs.subtitles.as_deref().unwrap_or("eng"));
        let adult = self.adult_on();
        let http = self.http.clone();
        self.reader
            .chapters
            .insert(id, (Loaded::Loading, Instant::now()));
        self.spawn(async move {
            let result = async {
                let title = match known {
                    Some(md) => Some(Title {
                        id: md,
                        title: String::new(),
                    }),
                    None => {
                        let titles: Vec<&str> = titles.iter().map(String::as_str).collect();
                        crate::mangadex::find(&http, &titles, id, adult).await?
                    }
                };
                let Some(title) = title else {
                    return anyhow::Ok(ChapterList {
                        title: None,
                        chapters: Vec::new(),
                        lang: lang.to_owned(),
                        fallback: false,
                        volumes: Vec::new(),
                    });
                };
                let mut chapters = crate::mangadex::feed(&http, &title.id, lang, adult).await?;
                let mut used = lang;
                if chapters.is_empty() && lang != "en" {
                    chapters = crate::mangadex::feed(&http, &title.id, "en", adult).await?;
                    used = "en";
                }
                // Which volume each is in, from any language's (if it
                // answers).
                let volumes = crate::mangadex::volumes(&http, &title.id)
                    .await
                    .unwrap_or_else(|e| {
                        tracing::info!("MangaDex's volumes: {e:#}");
                        Vec::new()
                    });
                Ok(ChapterList {
                    title: Some(title),
                    chapters: crate::mangadex::pick(chapters),
                    lang: used.to_owned(),
                    fallback: used != lang,
                    volumes,
                })
            }
            .await
            .map_err(|e| format!("{e:#}"));
            Msg::Chapters {
                id,
                result: Box::new(result),
            }
        });
    }

    pub(super) fn handle_chapters(&mut self, id: u64, result: Result<ChapterList, String>) {
        let loaded = match result {
            Ok(list) => {
                if let (Some(t), Some(s)) = (&list.title, self.manga.library.find_mut(id))
                    && s.mangadex.as_deref() != Some(t.id.as_str())
                {
                    s.mangadex = Some(t.id.clone());
                    self.manga.library.save_or_warn();
                }
                Loaded::Ready(list)
            }
            Err(e) => Loaded::Failed(e),
        };
        self.reader.chapters.insert(id, (loaded, Instant::now()));
    }

    /// A manga's chapters, in order: MangaDex's, those only saved here,
    /// and those only a torrent of it has (or MangaDex only links to).
    pub(super) fn chapters_of(&self, id: u64) -> Vec<Chapter> {
        self.contents(id).0
    }

    /// What the chapter list says of torrents: how many chapters come
    /// from them ("72 from torrents"), and those nowhere to be had (not on
    /// MangaDex, here, or in any of its torrents, once they've been looked
    /// for).
    pub(super) fn torrent_notes(&self, id: u64) -> (Option<String>, Option<String>) {
        // A novel: its volumes coming, if they are.
        if self.book_kind(id) == MediaKind::Novel {
            let coming = !self.coming_wants(id).is_empty();
            return (
                coming.then(|| "the volumes are downloading (see Downloads)".to_owned()),
                None,
            );
        }
        let (all, missing) = self.contents(id);
        let mut from: Vec<String> = Vec::new();
        for site in crate::manga::online::all_sites() {
            let n = (all.iter())
                .filter(|c| crate::manga::online::Site::of(&c.id) == Some(site))
                .count();
            if n > 0 {
                from.push(format!("{n} from {}", site.name()));
            }
        }
        let n = all
            .iter()
            .filter(|c| c.id.starts_with(crate::mangadex::TORRENT))
            .count();
        if n > 0 {
            from.push(format!("{n} from torrents"));
        }
        let from = (!from.is_empty()).then(|| from.join(" · "));
        let nowhere = (!missing.is_empty()).then(|| {
            format!(
                "Not found on any site or in any torrent: {}",
                chapter_ranges(&missing)
            )
        });
        (from, nowhere)
    }

    /// A manga's chapters in order, and those missing everywhere.
    fn contents(&self, id: u64) -> (Vec<Chapter>, Vec<f64>) {
        let local = self.manga.local(id);
        let mut all = self.reader.contents_with(id, local);
        // A novel: its volumes here, and its chapters online (a web
        // novel's: one saved here shown as the site's, its file still read);
        // none to count missing (its torrents are whole books).
        if self.book_kind(id) == MediaKind::Novel {
            let saved = |v: u32| self.manga.local_book(id, &format!("v{v}")).is_some();
            // Its volumes from its torrent (preferred to a site's chapters):
            // those not here, to be got from it. (Which it holds not known:
            // none listed, nor the site's hidden.)
            let torrent = self.novel_torrent_volumes(id);
            let in_torrent = |v: u32| torrent.as_ref().is_some_and(|(_, vs)| vs.contains(&v));
            if let Some((item, volumes)) = &torrent {
                let what = crate::manga::volumes::coverage(&item.title).describe();
                for &v in volumes.iter().filter(|v| !saved(**v)) {
                    all.push(Chapter {
                        id: format!("{}v{v}", crate::mangadex::TORRENT),
                        volume: Some(v.to_string()),
                        group: Some(if what.is_empty() {
                            "Torrent".to_owned()
                        } else {
                            format!("Torrent · {what}")
                        }),
                        ..Default::default()
                    });
                }
            }
            if let Some(online) = self.reader.online_list(id).filter(|l| !l.is_empty()) {
                for c in online {
                    match all.iter().position(|x| x.key() == c.key()) {
                        Some(i) => all[i] = c.clone(),
                        None => all.push(c.clone()),
                    }
                }
                // A site's chapters of a volume here, or in its torrent:
                // the volume's (not listed apart).
                all.retain(|c| {
                    c.number.is_none()
                        || !crate::manga::webnovel::is_chapter(&c.id)
                        || !c.volume_number().is_some_and(|v| saved(v) || in_torrent(v))
                });
            }
            if torrent.is_some() || self.reader.online_list(id).is_some_and(|l| !l.is_empty()) {
                // Its volumes first, then its chapters in order.
                let order = |c: &Chapter| -> (bool, f64) {
                    let n = |s: Option<&str>| s.and_then(|n| n.parse::<f64>().ok());
                    match n(c.number.as_deref()) {
                        Some(n) => (true, n),
                        None => (false, n(c.volume.as_deref()).unwrap_or(f64::MAX)),
                    }
                };
                all.sort_by(|a, b| {
                    let (a, b) = (order(a), order(b));
                    a.0.cmp(&b.0).then(a.1.total_cmp(&b.1))
                });
            }
            return (all, Vec::new());
        }
        let number = |c: &Chapter| c.number.as_deref().and_then(|n| n.parse::<f64>().ok());
        // Chapters only a volume here knows of (its pages say): read in it.
        for b in local.iter().filter(|b| b.number.is_none()) {
            for (n, _) in &b.starts {
                if !all.iter().any(|c| number(c) == Some(*n)) {
                    let key = chapter_ranges(&[*n]).replace("chapter ", "");
                    all.push(Chapter {
                        id: format!("{}{key}", super::manga_ui::LOCAL),
                        number: Some(key),
                        volume: b.volume.clone(),
                        ..Default::default()
                    });
                }
            }
        }
        // The other sites' chapters: each number from where it's best (in
        // your language first, then an official translation; MangaDex's in
        // your language before another language from elsewhere), those
        // MangaDex hasn't got added.
        if let Some(online) = self.reader.online_list(id) {
            use crate::manga::online::rank;
            // (MangaDex's list is in your language; English without one.)
            let yours = self
                .reader
                .list(id)
                .map_or_else(|| "en".to_owned(), |l| l.lang.clone());
            let best = best_online(online, &yours);
            let local_only = |x: &Chapter| x.id.starts_with(super::manga_ui::LOCAL);
            for c in best {
                let n = number(c);
                let at = (all.iter()).position(|x| number(x) == n && !local_only(x));
                match at {
                    Some(i) => {
                        let was = &all[i];
                        if was.external.is_some() || (c.lang == yours && rank(c) > rank(was)) {
                            let mut c = c.clone();
                            c.title = c.title.or(was.title.clone());
                            c.volume = c.volume.or(was.volume.clone());
                            all[i] = c;
                        }
                    }
                    // One saved here from it (or elsewhere): shown as the
                    // site's (its file still read), not by its file's name.
                    None => match (all.iter()).position(|x| number(x) == n && local_only(x)) {
                        Some(i) => {
                            let mut c = c.clone();
                            c.volume = c.volume.or(all[i].volume.clone());
                            all[i] = c;
                        }
                        None => all.push(c.clone()),
                    },
                }
            }
        }
        // One holding several chapters (a book of 1-3) stands for them.
        let spans: Vec<(f64, f64)> = (all.iter())
            .filter(|c| c.to.is_some())
            .filter_map(Chapter::span)
            .collect();
        all.retain(|c| {
            c.id.starts_with(super::manga_ui::LOCAL)
                || c.to.is_some()
                || number(c).is_none_or(|n| !spans.iter().any(|(a, b)| n > *a && n <= *b))
        });
        let mut missing = Vec::new();
        if let Some(items) = self.manga.found(id).filter(|_| self.settings.torrents) {
            // Every chapter up to the last anyone counts: those MangaDex
            // and this computer haven't got (or MangaDex only links to)
            // from the best torrent that has each.
            let had: Vec<(f64, f64)> = all
                .iter()
                .filter(|c| c.external.is_none())
                .filter_map(Chapter::span)
                .collect();
            let readable = |n: f64| had.iter().any(|(a, b)| n >= *a && n <= *b);
            let top = [
                self.chapter_count(id).map(f64::from),
                had.iter().map(|(_, b)| *b).reduce(f64::max),
                items
                    .iter()
                    .map(|i| crate::manga::volumes::coverage(&i.title))
                    .filter(|c| !c.novel)
                    .filter_map(|c| c.chapters.map(|(_, b)| b))
                    .reduce(f64::max),
            ]
            .into_iter()
            .flatten()
            .fold(0.0_f64, f64::max)
            .min(5000.0);
            let mut want: Vec<f64> = (1..=top.floor() as u32)
                .map(f64::from)
                .filter(|n| !readable(*n))
                .collect();
            want.extend(
                all.iter()
                    .filter(|c| c.external.is_some())
                    .filter_map(number),
            );
            want.sort_by(f64::total_cmp);
            want.dedup();
            let (picks, left) = crate::manga::volumes::plan_chapters(items, &want);
            for p in &picks {
                let crate::manga::volumes::Want::Chapters(list) = &p.want else {
                    continue;
                };
                for &n in list {
                    let (title, volume) = match all.iter().position(|c| number(c) == Some(n)) {
                        Some(i) => {
                            let c = all.remove(i);
                            (c.title, c.volume)
                        }
                        None => (None, None),
                    };
                    let key = if n.fract() == 0.0 {
                        format!("{n:.0}")
                    } else {
                        format!("{n}")
                    };
                    all.push(Chapter {
                        id: format!("{}{key}", crate::mangadex::TORRENT),
                        number: Some(key),
                        volume,
                        title,
                        group: Some(format!("Torrent · {}", p.coverage.describe())),
                        ..Default::default()
                    });
                }
            }
            missing = left
                .into_iter()
                .filter(|n| !all.iter().any(|c| number(c) == Some(*n)))
                .collect();
        }
        // Chapters in no volume: the one here whose pages say they're in
        // it, else their neighbours' when both are in the same one.
        let held: Vec<(String, (f64, f64))> = local
            .iter()
            .filter(|b| b.number.is_none())
            .filter_map(|b| Some((b.volume.clone()?, b.chapters?)))
            .collect();
        let mut known: Vec<(f64, String)> = all
            .iter()
            .filter_map(|c| Some((number(c)?, c.volume.clone()?)))
            .collect();
        known.sort_by(|a, b| a.0.total_cmp(&b.0));
        // Which volume each is in, as MangaDex has it in any language.
        let told: &[(f64, String)] = self
            .reader
            .list(id)
            .map(|l| l.volumes.as_slice())
            .unwrap_or_default();
        for c in all.iter_mut().filter(|c| c.volume.is_none()) {
            let Some(n) = number(c) else { continue };
            if let Some((v, _)) = held.iter().find(|(_, (a, b))| n >= *a && n <= *b) {
                c.volume = Some(v.clone());
                continue;
            }
            if let Some((_, v)) = told.iter().find(|(x, _)| *x == n) {
                c.volume = Some(v.clone());
                continue;
            }
            let before = known.iter().rev().find(|(x, _)| *x < n);
            let after = known.iter().find(|(x, _)| *x > n);
            if let (Some((_, a)), Some((_, b))) = (before, after)
                && a == b
            {
                c.volume = Some(a.clone());
            }
        }
        // A volume here says which chapters it holds.
        for i in 0..all.len() {
            let c = &all[i];
            if c.number.is_some() || !c.id.starts_with(super::manga_ui::LOCAL) {
                continue;
            }
            let Some(v) = c.volume.clone() else { continue };
            let range = held
                .iter()
                .find(|(w, _)| *w == v)
                .map(|(_, r)| *r)
                .or_else(|| {
                    let inside: Vec<f64> = (all.iter())
                        .filter(|x| x.volume.as_deref() == Some(v.as_str()))
                        .filter_map(number)
                        .collect();
                    Some((
                        inside.iter().copied().reduce(f64::min)?,
                        inside.iter().copied().reduce(f64::max)?,
                    ))
                });
            if let Some((a, b)) = range {
                let one = |n: f64| chapter_ranges(&[n]).replace("chapter ", "");
                all[i].group = Some(if a == b {
                    format!("Chapter {}", one(a))
                } else {
                    format!("Chapters {}–{}", one(a), one(b))
                });
            }
        }
        sort_contents(&mut all, local);
        (all, missing)
    }

    /// A manga's chapters as listed: a volume saved here with the chapters
    /// it holds under it (shown when it's opened out), the rest as they are.
    pub(super) fn listed_chapters(&self, id: u64) -> Vec<Listed> {
        let all = self.chapters_of(id);
        let mut out = Vec::new();
        for c in self.shown_chapters(id) {
            let volume = (c.number.is_none() && c.id.starts_with(super::manga_ui::LOCAL))
                .then(|| c.volume_number())
                .flatten();
            let Some(v) = volume else {
                out.push(Listed {
                    chapter: c,
                    kind: ListedKind::Plain,
                });
                continue;
            };
            let inside: Vec<Chapter> = (all.iter())
                .filter(|x| x.number.is_some() && x.volume_number() == Some(v))
                .cloned()
                .collect();
            let open = self.manga.volume_open(id, &c.key());
            out.push(Listed {
                chapter: c,
                kind: ListedKind::Volume {
                    open,
                    holds: inside.len(),
                },
            });
            if open {
                out.extend(inside.into_iter().map(|chapter| Listed {
                    chapter,
                    kind: ListedKind::InVolume,
                }));
            }
        }
        out
    }

    /// Whether a chapter in a volume saved here has been read there: the
    /// volume read, or read past where the next chapter starts.
    pub(super) fn read_in_volume(&self, id: u64, c: &Chapter) -> bool {
        let Some(v) = c.volume_number() else {
            return false;
        };
        let key = format!("v{v}");
        let Some(mark) = self.read_mark(id, &key) else {
            return false;
        };
        if mark.done {
            return true;
        }
        let (Some(n), Some(book)) = (
            c.number.as_deref().and_then(|n| n.parse::<f64>().ok()),
            self.manga.local_book(id, &key),
        ) else {
            return false;
        };
        book.starts
            .iter()
            .filter(|(x, _)| *x > n)
            .map(|(_, at)| *at)
            .min()
            .is_some_and(|next| mark.page as usize >= next)
    }

    /// Where a chapter starts in its volume saved here (its first page),
    /// when the volume's pages say.
    fn start_in_volume(&self, id: u64, c: &Chapter) -> Option<usize> {
        let v = c.volume_number()?;
        let n = c.number.as_deref()?.parse::<f64>().ok()?;
        let book = self.manga.local_book(id, &format!("v{v}"))?;
        book.starts.iter().find(|(x, _)| *x == n).map(|(_, i)| *i)
    }

    /// A manga's chapters as listed (and read on through): those a volume
    /// saved here holds are in its row.
    pub(super) fn shown_chapters(&self, id: u64) -> Vec<Chapter> {
        self.chapters_of(id)
            .into_iter()
            .filter(|c| !self.in_saved_volume(id, c))
            .collect()
    }

    /// A chapter only a torrent has: got from it (that chapter's file
    /// alone), the reader waiting, and opened once it's here.
    fn get_from_torrent(&mut self, id: u64, chapter: Chapter) {
        let key = chapter.key();
        let series = self.manga.library.find(id);
        let (mode, rtl) = series.map_or((ReadMode::Single, true), |s| s.reading());
        let title = series.map(|s| s.title().to_owned()).unwrap_or_default();
        let coming = self.coming_wants(id).iter().any(|w| w.covers(&chapter));
        let count = match self.download_ready() {
            Err(why) if !coming => Loaded::Failed(format!(
                "This is only available as a torrent, \
                                                           and {why}"
            )),
            _ => Loaded::Loading,
        };
        let waiting = matches!(count, Loaded::Loading);
        self.reader.seq += 1;
        self.reader.reading = Some(Reading {
            id,
            title,
            chapter,
            token: String::new(),
            saved: false,
            count,
            at: 0,
            mode,
            rtl,
            note: Some("Downloading from a torrent. It'll open when it's ready…".into()),
            seq: self.reader.seq,
            moves: 0,
        });
        if !waiting {
            return;
        }
        self.reader.awaiting = Some((id, key.clone()));
        if !coming {
            self.save_chapter(id, key);
        }
    }

    /// The chapter being got from a torrent: opened once it's here (its
    /// folder looked in now and then); told when it can't be had.
    pub(super) fn awaiting_tick(&mut self) {
        let Some((id, key)) = self.reader.awaiting.clone() else {
            return;
        };
        let still = self
            .reader
            .reading
            .as_ref()
            .is_some_and(|r| r.id == id && r.chapter.key() == key);
        if !still {
            self.reader.awaiting = None;
            return;
        }
        self.manga.rescan(id, false);
        if self.manga.local_book(id, &key).is_some() {
            self.reader.awaiting = None;
            self.open_chapter(id, &key);
        }
    }

    /// A manga's torrent couldn't be had: the chapter waiting on it says so.
    pub(super) fn torrent_failed(&mut self, id: u64, why: &str) {
        if self.reader.awaiting.as_ref().is_some_and(|(m, _)| *m == id)
            && let Some(r) = &mut self.reader.reading
            && r.id == id
            && matches!(r.count, Loaded::Loading)
        {
            r.count = Loaded::Failed(format!("Couldn't get it from the torrent: {why}"));
            self.reader.awaiting = None;
        }
    }

    /// Whether a chapter is in a volume saved here (read as the volume).
    pub(super) fn in_saved_volume(&self, id: u64, c: &Chapter) -> bool {
        c.number.is_some()
            && c.volume_number()
                .is_some_and(|v| self.manga.local_book(id, &format!("v{v}")).is_some())
    }

    /// The chapter (or volume) to carry on with: one left part-read (the
    /// latest), else the first readable one after the last read (here, or
    /// as your list counts them). Chapters in a volume saved here are read
    /// as the volume.
    pub(super) fn next_to_read(&self, id: u64) -> Option<Chapter> {
        self.next_of(id, |_| true)
    }

    /// The same, of those saved here that Ichioshi can read.
    pub(super) fn next_saved(&self, id: u64) -> Option<Chapter> {
        self.next_of(id, |c| {
            self.manga.local_book(id, &c.key()).is_some_and(|b| {
                !crate::manga::volumes::is_book_file(&b.name)
                    || b.name.to_ascii_lowercase().ends_with(".epub")
            })
        })
    }

    /// The chapter (or volume) to carry on with, of those `among`.
    fn next_of(&self, id: u64, among: impl Fn(&Chapter) -> bool) -> Option<Chapter> {
        let all = self.chapters_of(id);
        let series = self.manga.library.find(id);
        if let Some((key, _)) = series.and_then(|s| {
            s.read
                .iter()
                .filter(|(_, m)| !m.done && m.page > 0)
                .max_by_key(|(_, m)| m.at)
        }) && let Some(c) = all.iter().find(|c| c.key() == *key && among(c))
        {
            return Some(c.clone());
        }
        let units: Vec<&Chapter> = all
            .iter()
            .filter(|c| !self.in_saved_volume(id, c))
            .collect();
        let readable =
            |c: &Chapter| c.external.is_none() || self.manga.local_book(id, &c.key()).is_some();
        let readable = |c: &Chapter| readable(c) && among(c);
        let after = units
            .iter()
            .rposition(|c| self.chapter_done(id, c, &all))
            .map_or(0, |i| i + 1);
        units[after.min(units.len())..]
            .iter()
            .find(|c| readable(c) && !self.chapter_done(id, c, &all))
            .or_else(|| units.iter().find(|c| readable(c)))
            .map(|c| (*c).clone())
    }

    /// A chapter's read mark, if it's been opened.
    pub(super) fn read_mark(&self, id: u64, key: &str) -> Option<&ReadMark> {
        self.manga.library.find(id)?.read.get(key)
    }
}

/// A row of a manga's chapter list.
pub(super) struct Listed {
    pub(super) chapter: Chapter,
    pub(super) kind: ListedKind,
}

pub(super) enum ListedKind {
    /// A chapter (or a volume nothing's known to be in).
    Plain,
    /// A volume saved here, and how many of its chapters are known; open:
    /// they're listed under it.
    Volume { open: bool, holds: usize },
    /// A chapter of the volume above.
    InVolume,
}

/// "chapter 7", "chapters 95–99 and 120".
fn chapter_ranges(numbers: &[f64]) -> String {
    let mut runs: Vec<(f64, f64)> = Vec::new();
    for &n in numbers {
        match runs.last_mut() {
            Some((_, b)) if n == *b + 1.0 => *b = n,
            _ => runs.push((n, n)),
        }
    }
    let one = |n: f64| {
        if n.fract() == 0.0 {
            format!("{n:.0}")
        } else {
            format!("{n}")
        }
    };
    let parts: Vec<String> = runs
        .iter()
        .map(|&(a, b)| {
            if a == b {
                one(a)
            } else {
                format!("{}–{}", one(a), one(b))
            }
        })
        .collect();
    let word = if numbers.len() == 1 {
        "chapter"
    } else {
        "chapters"
    };
    match parts.split_last() {
        Some((last, rest)) if !rest.is_empty() => {
            format!("{word} {} and {last}", rest.join(", "))
        }
        _ => format!("{word} {}", parts.join("")),
    }
}

/// A manga's chapters and volumes in reading order: chapters by number, a
/// volume before the first chapter it holds (one nothing's known of after
/// the chapters of the volume before), a oneshot first.
fn sort_contents(all: &mut [Chapter], local: &[crate::manga::files::LocalBook]) {
    use std::collections::BTreeMap;
    let number = |c: &Chapter| c.number.as_deref().and_then(|n| n.parse::<f64>().ok());
    let mut starts: BTreeMap<u32, f64> = BTreeMap::new();
    let mut ends: BTreeMap<u32, f64> = BTreeMap::new();
    let mut note = |v: u32, a: f64, b: f64| {
        let s = starts.entry(v).or_insert(a);
        *s = s.min(a);
        let e = ends.entry(v).or_insert(b);
        *e = e.max(b);
    };
    for c in all.iter() {
        if let (Some(n), Some(v)) = (number(c), c.volume_number()) {
            note(v, n, n);
        }
    }
    for b in local.iter().filter(|b| b.number.is_none()) {
        if let (Some(v), Some((a, z))) = (
            b.volume.as_deref().and_then(|v| v.parse::<f64>().ok()),
            b.chapters,
        ) {
            note(v.floor() as u32, a, z);
        }
    }
    let key = |c: &Chapter| -> (f64, u8, f64) {
        match (number(c), c.volume_number()) {
            (Some(n), _) => (n, 1, 0.0),
            (None, Some(v)) if c.id.starts_with(crate::mangadex::LOCAL) => {
                let v_at = f64::from(v);
                if let Some(s) = starts.get(&v) {
                    (*s, 0, v_at)
                } else if let Some((_, e)) = ends.range(..v).next_back() {
                    (*e, 2, v_at)
                } else {
                    (f64::NEG_INFINITY, 0, v_at)
                }
            }
            _ => (-1.0, 1, 0.0),
        }
    };
    all.sort_by(|a, b| {
        let (x, y) = (key(a), key(b));
        x.0.total_cmp(&y.0)
            .then(x.1.cmp(&y.1))
            .then(x.2.total_cmp(&y.2))
    });
}

/// The other sites' chapters, one for each number: the best of those
/// with it (in your language, `yours`, first; then an official
/// translation), in their order.
fn best_online<'a>(online: &'a [Chapter], yours: &str) -> Vec<&'a Chapter> {
    use crate::manga::online::rank;
    let number = |c: &Chapter| c.number.as_deref().and_then(|n| n.parse::<f64>().ok());
    let better = |c: &Chapter| (c.lang == yours, rank(c));
    let mut best: Vec<&Chapter> = Vec::new();
    for c in online {
        match best.iter_mut().find(|b| number(b) == number(c)) {
            Some(b) if better(c) > better(b) => *b = c,
            Some(_) => {}
            None => best.push(c),
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use crate::manga::ReadMode;
    use crate::mangadex::Chapter;

    /// A chapter on an English publisher's site and on a Japanese one's:
    /// the English for one who reads English, the Japanese for one who
    /// reads Japanese; one only in Japanese is there for both.
    #[test]
    fn online_chapters_in_your_language_first() {
        let c = |id: &str, n: &str, lang: &str| Chapter {
            id: id.into(),
            number: Some(n.into()),
            lang: lang.into(),
            ..Default::default()
        };
        let online = [
            c("mplus:1", "1", "en"),
            c("wc:2", "2", "en"),
            c("gv-sjp:a", "1", "ja"),
            c("gv-sjp:b", "2", "ja"),
            c("gv-sjp:c", "3", "ja"),
        ];
        let ids = |yours| -> Vec<&str> {
            super::best_online(&online, yours)
                .into_iter()
                .map(|c| c.id.as_str())
                .collect()
        };
        assert_eq!(ids("en"), ["mplus:1", "wc:2", "gv-sjp:c"]);
        assert_eq!(ids("ja"), ["gv-sjp:a", "gv-sjp:b", "gv-sjp:c"]);
    }

    #[test]
    fn steps_by_how_pages_are_shown() {
        let mut r = super::Reading {
            id: 1,
            title: String::new(),
            chapter: Default::default(),
            token: String::new(),
            saved: false,
            count: super::Loaded::Ready(10),
            at: 0,
            mode: ReadMode::Single,
            rtl: true,
            note: None,
            seq: 0,
            moves: 0,
        };
        assert_eq!(r.step(), 1);
        r.mode = ReadMode::Double;
        assert_eq!(r.step(), 2);
        r.at = 10;
        assert!(r.at_end());
    }

    /// Reading order: chapters by number, a volume before the first one it
    /// holds (as its pages say, or as MangaDex says), a volume nothing's
    /// known of after the volume before it.
    #[test]
    fn orders_chapters_and_volumes() {
        use crate::manga::files::LocalBook;
        use crate::mangadex::{Chapter, LOCAL, TORRENT};
        let ch = |n: &str, v: Option<&str>, id: &str| Chapter {
            id: id.into(),
            number: Some(n.into()),
            volume: v.map(Into::into),
            ..Default::default()
        };
        let vol = |v: &str| Chapter {
            id: format!("{LOCAL}v{v}"),
            volume: Some(v.into()),
            ..Default::default()
        };
        let book = |v: &str, chapters| LocalBook {
            path: Default::default(),
            key: format!("v{v}"),
            number: None,
            volume: Some(v.into()),
            name: String::new(),
            chapters,
            starts: Vec::new(),
        };
        let mut all = vec![
            ch("5", None, "c5"),
            vol("3"),
            ch("3", None, &format!("{TORRENT}3")),
            vol("2"),
            ch("2", Some("1"), "c2"),
            ch("1", Some("1"), "c1"),
            vol("1"),
            ch("2.5", Some("1"), "c2.5"),
        ];
        let local = [
            book("1", None),
            book("2", Some((3.0, 4.0))),
            book("3", None),
        ];
        super::sort_contents(&mut all, &local);
        let keys: Vec<String> = all.iter().map(Chapter::key).collect();
        assert_eq!(keys, ["v1", "1", "2", "2.5", "v2", "3", "v3", "5"]);
        assert_eq!(
            super::chapter_ranges(&[95.0, 96.0, 97.0, 120.0, 130.5]),
            "chapters 95–97, 120 and 130.5"
        );
        assert_eq!(super::chapter_ranges(&[7.0]), "chapter 7");
    }
}
