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
}

pub(super) struct ReaderState {
    pub(super) store: Arc<PageStore>,
    pub(super) chapters: HashMap<u64, (Loaded<ChapterList>, Instant)>,
    pub(super) reading: Option<Reading>,
    /// Read marks changed and not saved yet: since when.
    dirty: Option<Instant>,
    seq: u64,
}

impl ReaderState {
    /// A manga's chapters: MangaDex's (when it's been asked), and those on
    /// disk it hasn't got (imported volumes, say); in order.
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
                title: Some(b.name.clone()),
                ..Default::default()
            });
        }
        // By volume (each before its chapters), then number.
        out.sort_by(|a, b| {
            let (x, y) = (a.position(), b.position());
            x.0.total_cmp(&y.0).then(x.1.total_cmp(&y.1))
        });
        out
    }

    pub(super) fn new(store: Arc<PageStore>) -> Self {
        Self {
            store,
            chapters: HashMap::new(),
            reading: None,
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
    seq: u64,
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
}

impl App {
    pub(super) fn reader_action(&mut self, action: ReaderAction) {
        match action {
            ReaderAction::Open { id, key } => self.open_chapter(id, &key),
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
                let contents = self.reader.contents_with(id, self.manga.local(id));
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
                        self.set_info("That's the last chapter there is");
                    }
                    None => {}
                }
            }
            ReaderAction::Close => {
                self.reader.reading = None;
                self.save_read_marks();
            }
            ReaderAction::Retry => {
                if let Some(r) = &self.reader.reading {
                    let (id, key) = (r.id, r.chapter.key());
                    self.open_chapter(id, &key);
                }
            }
            ReaderAction::Refresh(id) => {
                self.reader.chapters.remove(&id);
            }
        }
    }

    /// Open a chapter: from the page it was left on (or its start), its
    /// pages asked for. Reading a manga adds it to the library, as
    /// downloading an anime does. One only another site has opens there.
    fn open_chapter(&mut self, id: u64, key: &str) {
        let Some(chapter) = self
            .reader
            .contents_with(id, self.manga.local(id))
            .into_iter()
            .find(|c| c.key() == key)
        else {
            return;
        };
        // A chapter in a volume saved here: read in the volume.
        if self.manga.local_book(id, key).is_none()
            && let Some(v) = chapter.volume_number()
            && self.manga.local_book(id, &format!("v{v}")).is_some()
        {
            self.open_chapter(id, &format!("v{v}"));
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
        if self.manga.library.find(id).is_none()
            && matches!(&self.page, Page::Manga(mp) if mp.media.id == id)
        {
            self.manga_action(MangaAction::Add);
        }
        self.save_read_marks();
        let series = self.manga.library.find(id);
        let (mode, rtl) = series.map_or((ReadMode::Single, true), |s| s.reading());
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
                seq,
            });
            if ready {
                self.mark_read();
            }
            return;
        }
        let token = chapter.id.clone();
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
            seq,
        });
        let store = self.reader.store.clone();
        self.spawn(async move {
            let result = store
                .prepare_mangadex(&token)
                .await
                .map_err(|e| format!("{e:#}"));
            Msg::ChapterReady { seq, result }
        });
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
        let mark = s.read.entry(key).or_insert_with(ReadMark::default);
        let newly = done_now && !mark.done;
        *mark = ReadMark {
            page,
            pages: n as u32,
            done: mark.done || done_now,
            at: chrono::Utc::now().timestamp(),
        };
        self.reader.dirty = Some(Instant::now());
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

    fn save_read_marks(&mut self) {
        if self.reader.dirty.take().is_some() {
            self.manga.library.save_or_warn();
        }
    }

    /// Every tick: the manga page's chapters asked for, read marks saved
    /// a moment after they change.
    pub(super) fn reader_tick(&mut self) {
        if self
            .reader
            .dirty
            .is_some_and(|at| at.elapsed() >= SAVE_AFTER)
        {
            self.save_read_marks();
        }
        self.request_chapters();
    }

    fn request_chapters(&mut self) {
        let Page::Manga(mp) = &self.page else { return };
        let id = mp.media.id;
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
        let mut titles: Vec<String> = [
            mp.media.english.clone(),
            mp.media.romaji.clone(),
            mp.media
                .native
                .clone()
                .or(details.and_then(|d| d.native.clone())),
        ]
        .into_iter()
        .flatten()
        .collect();
        titles.extend(details.map(|d| d.synonyms.clone()).unwrap_or_default());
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
                    });
                };
                let mut chapters = crate::mangadex::feed(&http, &title.id, lang, adult).await?;
                let mut used = lang;
                if chapters.is_empty() && lang != "en" {
                    chapters = crate::mangadex::feed(&http, &title.id, "en", adult).await?;
                    used = "en";
                }
                Ok(ChapterList {
                    title: Some(title),
                    chapters: crate::mangadex::pick(chapters),
                    lang: used.to_owned(),
                    fallback: used != lang,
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

    /// A manga's chapters: MangaDex's, and those only saved here.
    pub(super) fn chapters_of(&self, id: u64) -> Vec<Chapter> {
        self.reader.contents_with(id, self.manga.local(id))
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
        let all = self.chapters_of(id);
        let series = self.manga.library.find(id);
        if let Some((key, _)) = series.and_then(|s| {
            s.read
                .iter()
                .filter(|(_, m)| !m.done && m.page > 0)
                .max_by_key(|(_, m)| m.at)
        }) && let Some(c) = all.iter().find(|c| c.key() == *key)
        {
            return Some(c.clone());
        }
        let units: Vec<&Chapter> = all
            .iter()
            .filter(|c| !self.in_saved_volume(id, c))
            .collect();
        let readable =
            |c: &Chapter| c.external.is_none() || self.manga.local_book(id, &c.key()).is_some();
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

#[cfg(test)]
mod tests {
    use crate::manga::ReadMode;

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
            seq: 0,
        };
        assert_eq!(r.step(), 1);
        r.mode = ReadMode::Double;
        assert_eq!(r.step(), 2);
        r.at = 10;
        assert!(r.at_end());
    }
}
