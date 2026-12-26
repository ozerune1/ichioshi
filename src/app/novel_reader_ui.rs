//! Reading a novel's volume here (an EPUB): a part of it at a time, as the
//! app draws it (its text, and its pictures); where you were kept (the
//! part, and how far down it), and the volume read once you're through it.
//! A web novel's chapter is read the same way (made an EPUB of its own),
//! through it on to the next chapter.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use super::App;
use crate::manga::ReadMark;
use crate::manga::epub::{self, Block, Book};
use crate::manga::pages::PageSrc;
use crate::media::MediaKind;

/// A volume being read.
pub(super) struct NovelReading {
    pub(super) id: u64,
    /// The volume's key ("v3").
    pub(super) key: String,
    /// "Ink Road · Volume 3".
    pub(super) title: String,
    pub(super) book: Arc<Book>,
    /// The part shown (its section's first).
    pub(super) part: usize,
    /// Its section: the parts read at once (a chapter, its illustrations).
    pub(super) section: std::ops::Range<usize>,
    pub(super) blocks: Vec<Block>,
    /// How far down it you are, 0–1.
    pub(super) spot: f32,
    /// Where to put it (once it's drawn: opened, or another part).
    pub(super) snap: Option<f32>,
    /// Its contents shown, to go to a part.
    pub(super) contents: bool,
    /// What its pictures are served by (the phone's "pages" addresses:
    /// `{token}~{n}`), and which, by entry.
    pub(super) token: String,
    pub(super) pictures: Vec<String>,
    /// Their bytes (the desktop draws them from these).
    pub(super) bytes: HashMap<String, Arc<Vec<u8>>>,
    pub(super) error: Option<String>,
    /// Times a watch party moved it: the phone's view goes there.
    pub(super) moves: u64,
    /// A web novel's chapter (not a volume): the chapters before and after
    /// it (their keys), to go on to.
    pub(super) chapter: Option<(Option<String>, Option<String>)>,
}

impl NovelReading {
    /// Whether there's anything to go back to (a part before, or the
    /// chapter before).
    pub(super) fn has_prev(&self) -> bool {
        self.section.start > 0 || matches!(&self.chapter, Some((Some(_), _)))
    }

    /// What the part shown is called.
    pub(super) fn part_title(&self) -> String {
        self.book.part_title(self.part)
    }

    /// A picture's number among the part's (for its address).
    pub(super) fn picture(&self, entry: &str) -> Option<usize> {
        self.pictures.iter().position(|p| p == entry)
    }

    pub(super) fn last(&self) -> bool {
        self.section.end >= self.book.parts.len()
    }

    /// Which section it is, of how many (from 1).
    pub(super) fn place(&self) -> (usize, usize) {
        let sections = self.book.sections();
        let at = sections.iter().position(|s| s.start == self.section.start);
        (at.map_or(1, |i| i + 1), sections.len())
    }

    /// At its last part with nothing after it (a chapter has the next).
    pub(super) fn ends_here(&self) -> bool {
        self.last() && !matches!(&self.chapter, Some((_, Some(_))))
    }

    /// What going on says: "Finish the volume" at its end; the next part's
    /// name, when it has one of its own (a picture in this chapter
    /// hasn't); else "Next".
    pub(super) fn next_label(&self) -> String {
        if self.last() {
            return match &self.chapter {
                Some((_, Some(_))) => "Next chapter".to_owned(),
                Some((_, None)) => "Finish the chapter".to_owned(),
                None => "Finish the volume".to_owned(),
            };
        }
        match &self.book.parts[self.section.end].title {
            Some(t) => format!("Next: {t}"),
            None => "Next".to_owned(),
        }
    }
}

/// What's done in the novel reader.
#[derive(Clone, Debug)]
pub(super) enum NovelAction {
    /// To a part (from its contents).
    Part(usize),
    Next,
    Prev,
    /// How far down the part you've scrolled (0–1).
    Spot(f32),
    /// Its contents shown or hidden.
    Contents,
    /// The text bigger (or smaller).
    Font(i8),
}

/// Text sizes there are.
const SMALLEST: f32 = 12.0;
const BIGGEST: f32 = 32.0;

/// The colour a book's symbols are redrawn in: the reader's text's.
const SYMBOL_INK: [u8; 3] = [0xe9, 0xec, 0xf3];

/// Through a part once this far down it.
const THROUGH: f32 = 0.97;

impl App {
    /// Open a volume's EPUB where it was left (from its start once read).
    pub(super) fn open_novel(&mut self, id: u64, key: &str, path: &Path) {
        let book = match epub::open(path) {
            Ok(b) => b,
            Err(e) => {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                self.set_error(format!("Couldn't open {name}: {e:#}"));
                return;
            }
        };
        let (part, spot) = match self.read_mark(id, key) {
            Some(m) if !m.done => (m.page as usize, m.spot),
            _ => (0, 0.0),
        };
        let series = self
            .manga
            .library
            .find(id)
            .map(|s| s.title().to_owned())
            .unwrap_or_default();
        let volume = self
            .manga
            .local_book(id, key)
            .and_then(|b| b.volume.clone())
            .map(|v| format!("Volume {v}"))
            .or_else(|| book.title.clone())
            .unwrap_or_default();
        let title = [series, volume]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" · ");
        let part = part.min(book.parts.len().saturating_sub(1));
        // A chapter (its key a number), not a volume: the ones either side.
        let chapter = key.parse::<f64>().is_ok().then(|| {
            let shown = self.shown_chapters(id);
            let at = shown.iter().position(|c| c.key() == key);
            let near = |i: Option<usize>| i.and_then(|i| shown.get(i)).map(|c| c.key());
            (
                near(at.and_then(|i| i.checked_sub(1))),
                near(at.map(|i| i + 1)),
            )
        });
        self.reader.reading = None;
        self.reader.novel = Some(NovelReading {
            id,
            key: key.to_owned(),
            title,
            book: Arc::new(book),
            part,
            blocks: Vec::new(),
            spot,
            section: 0..0,
            snap: None,
            contents: false,
            token: String::new(),
            pictures: Vec::new(),
            bytes: HashMap::new(),
            error: None,
            chapter,
            moves: 0,
        });
        self.show_part(part, spot);
    }

    /// A part drawn: its blocks read, its pictures served, where you were
    /// in it.
    pub(super) fn show_part(&mut self, part: usize, spot: f32) {
        let store = self.reader.store.clone();
        let Some(r) = &mut self.reader.novel else {
            return;
        };
        if part >= r.book.parts.len() {
            return;
        }
        // Its section's parts, one after another.
        let section = r.book.section_of(part);
        let path = r.book.path.clone();
        r.blocks = Vec::new();
        r.error = None;
        for p in &r.book.parts[section.clone()] {
            match epub::blocks(&path, &p.entry) {
                Ok(b) => r.blocks.extend(b),
                Err(e) => r.error = Some(format!("{e:#}")),
            }
        }
        let part = section.start;
        r.section = section;
        // Its pictures: illustrations, and symbols in its lines (redrawn in
        // the text's colour).
        let mut pictures: Vec<String> = Vec::new();
        for b in &r.blocks {
            let found: Vec<&String> = match b {
                Block::Image(e) => vec![e],
                Block::Para(s) | Block::Heading(_, s) | Block::Quote(s) => {
                    s.iter().filter_map(|x| x.image.as_ref()).collect()
                }
                Block::Rule => Vec::new(),
            };
            for e in found {
                if !pictures.contains(e) {
                    pictures.push(e.clone());
                }
            }
        }
        r.bytes = pictures
            .iter()
            .filter_map(|e| {
                let raw = epub::entry_bytes(&path, e).ok()?;
                let bytes = if epub::is_symbol(&r.blocks, e) {
                    epub::glyph(&raw, SYMBOL_INK).unwrap_or(raw)
                } else {
                    raw
                };
                Some((e.clone(), Arc::new(bytes)))
            })
            .collect();
        r.token = format!("novel-{}-{}-{part}", r.id, r.key);
        store.register(
            &r.token,
            pictures
                .iter()
                .map(|entry| match r.bytes.get(entry) {
                    Some(b) if epub::is_symbol(&r.blocks, entry) => PageSrc::Bytes(b.clone()),
                    _ => PageSrc::Zip {
                        path: path.clone(),
                        entry: entry.clone(),
                    },
                })
                .collect(),
        );
        r.pictures = pictures;
        r.part = part;
        r.spot = spot;
        r.snap = Some(spot);
        r.contents = false;
        self.keep_novel_place(false);
    }

    /// Where you are, kept (read marks saved a moment later); the volume
    /// read once you're through it: your lists' volumes go up to it.
    fn keep_novel_place(&mut self, through: bool) {
        let Some(r) = &self.reader.novel else {
            return;
        };
        let (id, key, part, parts, spot) =
            (r.id, r.key.clone(), r.part, r.book.parts.len(), r.spot);
        let number = (r.chapter.is_some())
            .then(|| key.parse::<f64>().ok())
            .flatten()
            .filter(|n| *n >= 1.0)
            .map(|n| n.floor() as u32);
        // A chapter of a volume (its title says): your lists' volumes once
        // the volume's last is read, not chapters by the site's count.
        let (chapter, through_volume) = match &r.chapter {
            Some((_, next)) => {
                let mut all = self.chapters_of(id);
                all.extend(
                    self.reader
                        .online_list(id)
                        .unwrap_or_default()
                        .iter()
                        .cloned(),
                );
                let volume_of = |k: &str| {
                    (all.iter())
                        .filter(|c| c.key() == k)
                        .find_map(crate::mangadex::Chapter::volume_number)
                };
                match volume_of(&key) {
                    Some(v) => (
                        None,
                        (next.as_deref().and_then(volume_of) != Some(v)).then_some(v),
                    ),
                    None => (number, None),
                }
            }
            None => (None, None),
        };
        let volume = self
            .manga
            .local_book(id, &key)
            .and_then(|b| b.volume.as_deref()?.parse::<f64>().ok())
            .map(|v| v.floor() as u32)
            .or(through_volume);
        let Some(s) = self.manga.library.find_mut(id) else {
            return;
        };
        if through && s.marks.get(&key) == Some(&false) {
            s.marks.remove(&key);
        }
        let mark = s.read.entry(key.clone()).or_insert_with(ReadMark::default);
        let newly = through && !mark.done;
        *mark = ReadMark {
            page: part as u32,
            pages: parts as u32,
            done: mark.done || through,
            at: chrono::Utc::now().timestamp(),
            spot,
        };
        self.reader.dirty = Some(Instant::now());
        // Read to its end (this time): deleted once it's closed, if you've
        // said so.
        if through {
            self.finished(super::deleting::Finished::Book(id, key));
        }
        // A chapter read: your lists' chapters up to it.
        if newly && let Some(n) = chapter {
            self.sync_watched(id, n);
            return;
        }
        if newly
            && let Some(v) = volume
            && self.tracking.config.sync_watched
            && self.tracking.any()
            && self.may_list(id)
            && !self.tracking.pending_of(MediaKind::Manga, id)
        {
            self.change_list_entry(id, crate::tracking::Change::Volumes(v));
        }
    }

    pub(super) fn novel_action(&mut self, action: NovelAction) {
        let Some(r) = &mut self.reader.novel else {
            return;
        };
        match action {
            NovelAction::Part(i) => {
                if i < r.book.parts.len() {
                    self.show_part(i, 0.0);
                }
            }
            NovelAction::Next if r.last() => {
                // The end: read (a chapter: on to the next one).
                r.spot = 1.0;
                let (id, chapter) = (r.id, r.chapter.clone());
                self.keep_novel_place(true);
                self.save_read_marks();
                match chapter {
                    Some((_, Some(next))) => {
                        self.reader_action(super::reader_ui::ReaderAction::Open { id, key: next })
                    }
                    Some((_, None)) => {
                        self.reader.novel = None;
                        self.set_info("Chapter finished. There are no more chapters");
                    }
                    None => {
                        self.reader.novel = None;
                        self.set_info("Volume finished");
                    }
                }
            }
            NovelAction::Next => {
                let next = r.section.end;
                self.show_part(next, 0.0);
            }
            NovelAction::Prev => {
                if r.section.start > 0 {
                    let prev = r.book.section_of(r.section.start - 1).start;
                    self.show_part(prev, 0.0);
                } else if let Some((Some(before), _)) = r.chapter.clone() {
                    let id = r.id;
                    self.reader_action(super::reader_ui::ReaderAction::Open { id, key: before });
                }
            }
            NovelAction::Spot(y) => {
                r.spot = y.clamp(0.0, 1.0);
                let through = r.last() && r.spot >= THROUGH;
                self.keep_novel_place(through);
            }
            NovelAction::Contents => r.contents = !r.contents,
            NovelAction::Font(by) => {
                let size = self.settings.novel_font + 2.0 * f32::from(by);
                self.settings.novel_font = size.clamp(SMALLEST, BIGGEST);
                if let Some(r) = &mut self.reader.novel {
                    r.snap = Some(r.spot);
                }
            }
        }
    }

    /// The novel's text size.
    pub(super) fn novel_font(&self) -> f32 {
        self.settings.novel_font.clamp(SMALLEST, BIGGEST)
    }
}
