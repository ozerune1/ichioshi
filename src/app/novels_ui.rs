//! Novels' volumes as torrents: which of a novel's search results are the
//! novel's (its e-books), not the manga's (pages) or audiobooks. A name
//! often doesn't say ("Ink Road [Publisher] [Ripper]"): then the torrent's
//! files do, read one at a time while the novel's page is open.

use std::collections::HashMap;

use super::{App, Msg, Page};
use crate::manga::volumes::{Holds, holds_by_files, holds_by_title};
use crate::media::MediaKind;
use crate::nyaa::NyaaItem;

/// How many of a search's torrents (most seeded first) get their files
/// read when their names don't say.
pub(super) const CHECK_MOST: usize = 20;

/// What's known of what torrents hold, by info hash.
#[derive(Default)]
pub(super) struct Checks {
    /// What each holds (none: its files didn't say, or couldn't be read).
    holds: HashMap<String, Option<Holds>>,
    /// The one being read.
    checking: Option<String>,
    /// A novel to save once its torrents are known.
    pub(super) save_after: Option<u64>,
}

/// What's known of what a torrent holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Told {
    Holds(Holds),
    /// Neither its name nor its files say.
    Unknown,
    /// Not yet: its files are still to be read.
    Pending,
}

/// What a novel's page shows of its search: its own torrents (by where
/// they are in the results), how many are still being checked, and how
/// many were left out.
pub(super) struct NovelVolumes<'a> {
    pub(super) own: Vec<(usize, &'a NyaaItem)>,
    pub(super) pending: usize,
    pub(super) manga: usize,
    pub(super) audio: usize,
}

impl App {
    /// What a torrent holds, as far as is known.
    pub(super) fn torrent_told(&self, item: &NyaaItem) -> Told {
        if let Some(h) = holds_by_title(&item.title, item.size) {
            return Told::Holds(h);
        }
        match self.checks.holds.get(&item.info_hash.to_ascii_lowercase()) {
            Some(Some(h)) => Told::Holds(*h),
            Some(None) => Told::Unknown,
            None => Told::Pending,
        }
    }

    /// The novel's page's torrents: its own, and what was left out.
    pub(super) fn novel_volumes<'a>(&self, results: &'a [NyaaItem]) -> NovelVolumes<'a> {
        let mut out = NovelVolumes {
            own: Vec::new(),
            pending: 0,
            manga: 0,
            audio: 0,
        };
        for (i, item) in results.iter().enumerate().take(CHECK_MOST) {
            match self.torrent_told(item) {
                Told::Holds(Holds::Novel) => out.own.push((i, item)),
                Told::Holds(Holds::Manga) => out.manga += 1,
                Told::Holds(Holds::Audio) => out.audio += 1,
                Told::Unknown => {}
                Told::Pending => out.pending += 1,
            }
        }
        // The best first (as "Save all" picks).
        let id = match &self.page {
            Page::Manga(mp) => mp.media.id,
            _ => 0,
        };
        out.own
            .sort_by_key(|(_, item)| std::cmp::Reverse(self.novel_rank_of(id, item)));
        out
    }

    /// Whether a manga's page (or library entry) is a novel's.
    fn novel_page(&self) -> Option<u64> {
        match &self.page {
            Page::Manga(mp) if self.book_kind(mp.media.id) == MediaKind::Novel => Some(mp.media.id),
            _ => None,
        }
    }

    /// The novel's torrents to read the files of, and those it found for
    /// saving: still to check.
    fn unchecked(&self, id: u64) -> Option<NyaaItem> {
        let page = match &self.page {
            Page::Manga(mp) if mp.media.id == id => mp.volumes.results.as_slice(),
            _ => &[],
        };
        let found = self.manga.found(id).unwrap_or_default();
        page.iter()
            .take(CHECK_MOST)
            .chain(found.iter().take(CHECK_MOST))
            .find(|i| self.torrent_told(i) == Told::Pending)
            .cloned()
    }

    /// Every tick: the next of the novel's torrents whose name doesn't say
    /// what it holds, its files read; a save asked for meanwhile, done
    /// once they're all known.
    pub(super) fn novels_tick(&mut self) {
        let ids: Vec<u64> = self
            .novel_page()
            .into_iter()
            .chain(self.checks.save_after)
            .collect();
        if self.checks.checking.is_none()
            && let Some(item) = ids.iter().find_map(|id| self.unchecked(*id))
        {
            let hash = item.info_hash.to_ascii_lowercase();
            self.checks.checking = Some(hash.clone());
            let http = self.http.clone();
            self.spawn(async move {
                let holds = match crate::nyaa::fetch_torrent(&http, item.torrent()).await {
                    Ok(bytes) => crate::engine::listing_from_bytes(bytes).ok().and_then(|l| {
                        holds_by_files(l.files.iter().map(|f| (f.path.as_str(), f.len)))
                    }),
                    Err(e) => {
                        tracing::info!("{}: {e:#}", item.title);
                        None
                    }
                };
                Msg::TorrentHolds { hash, holds }
            });
        }
        if let Some(id) = self.checks.save_after
            && self.checks.checking.is_none()
            && self.unchecked(id).is_none()
        {
            self.checks.save_after = None;
            self.save_all(id);
        }
    }

    pub(super) fn handle_torrent_holds(&mut self, hash: String, holds: Option<Holds>) {
        self.checks.holds.insert(hash.clone(), holds);
        if self.checks.checking.as_deref() == Some(&hash) {
            self.checks.checking = None;
        }
    }

    /// Whether a novel's torrents (those found for it) are still being
    /// checked: its save waits for them.
    pub(super) fn novel_checks_pending(&self, id: u64) -> bool {
        self.unchecked(id).is_some() || self.checks.checking.is_some()
    }

    /// A novel's best torrent of its volumes: the publisher's books (not a
    /// fan translation of the web novel), the most of them (the biggest),
    /// then the most seeded.
    pub(super) fn best_novel_torrent(&self, id: u64) -> Option<NyaaItem> {
        self.manga
            .found(id)?
            .iter()
            .filter(|i| self.torrent_told(i) == Told::Holds(Holds::Novel) && i.seeders > 0)
            .max_by_key(|i| self.novel_rank_of(id, i))
            .cloned()
    }

    /// How many volumes a novel has, as AniList counts them.
    pub(super) fn novel_volume_count(&self, id: u64) -> Option<u32> {
        let shown = match &self.page {
            Page::Manga(mp) if mp.media.id == id => mp.media.volumes,
            _ => None,
        };
        (self.manga.library.find(id).and_then(|s| s.volumes))
            .or_else(|| self.details(id).and_then(|d| d.volumes))
            .or(shown)
            .filter(|n| *n > 0)
    }

    /// Whether a novel comes in volumes of its own (AniList counts them,
    /// or a torrent of them was found): those, not a site's chapters, are
    /// what's saved of it.
    pub(super) fn official_volumes(&self, id: u64) -> bool {
        self.novel_volume_count(id).is_some()
            || self.manga.found(id).is_some_and(|f| {
                f.iter()
                    .any(|i| self.torrent_told(i) == Told::Holds(Holds::Novel))
            })
    }

    /// The torrent a novel's volumes come from (torrents on, and it
    /// seeded), and which volumes it holds: as its name says, else all
    /// AniList counts (neither: not known).
    pub(super) fn novel_torrent_volumes(
        &self,
        id: u64,
    ) -> Option<(NyaaItem, std::collections::BTreeSet<u32>)> {
        let item = self
            .best_novel_torrent(id)
            .filter(|_| self.settings.torrents)?;
        let mut volumes = crate::manga::volumes::coverage(&item.title).volumes;
        if volumes.is_empty()
            && let Some(n) = self.novel_volume_count(id)
        {
            volumes = (1..=n).collect();
        }
        Some((item, volumes))
    }

    /// A novel's volumes here make its chapters from Novel Phoenix of them
    /// needless: those saved are deleted, and a volume all of whose
    /// chapters were read is read.
    pub(super) fn supersede_web_chapters(&mut self, id: u64) {
        use crate::manga::webnovel;
        if self.book_kind(id) != MediaKind::Novel {
            return;
        }
        let Some(online) = self.reader.online_list(id) else {
            return;
        };
        let site = (online.iter())
            .find(|c| webnovel::is_chapter(&c.id))
            .map_or(webnovel::NAME, |c| webnovel::site_of(&c.id));
        let here = |v: u32| self.manga.local_book(id, &format!("v{v}")).is_some();
        // Each volume here: its chapters there, and whether they're read.
        let mut volumes: std::collections::BTreeMap<u32, (usize, bool)> = Default::default();
        for c in online.iter().filter(|c| webnovel::is_chapter(&c.id)) {
            let Some(v) = c.volume_number().filter(|v| here(*v)) else {
                continue;
            };
            let read = self.chapter_read(id, c, &[]);
            let e = volumes.entry(v).or_insert((0, true));
            e.0 += 1;
            e.1 &= read;
        }
        if volumes.is_empty() {
            return;
        }
        let gone: Vec<std::path::PathBuf> = (self.manga.local(id).iter())
            .filter(|b| {
                online.iter().any(|c| {
                    c.key() == b.key
                        && b.name
                            .ends_with(&format!(" [{}].epub", webnovel::site_of(&c.id)))
                        && c.volume_number().is_some_and(|v| volumes.contains_key(&v))
                })
            })
            .map(|b| b.path.clone())
            .collect();
        let read: Vec<u32> = (volumes.iter())
            .filter(|(_, (_, all_read))| *all_read)
            .map(|(v, _)| *v)
            .collect();
        let mut changed = false;
        if let Some(s) = self.manga.library.find_mut(id) {
            for v in read {
                let key = format!("v{v}");
                if !s.read.contains_key(&key) && !s.marks.contains_key(&key) {
                    s.marks.insert(key, true);
                    changed = true;
                }
            }
        }
        if changed {
            self.manga.library.save_or_warn();
        }
        if gone.is_empty() {
            return;
        }
        let removed = gone
            .iter()
            .filter(|p| std::fs::remove_file(p).is_ok())
            .count();
        self.manga.rescan(id, true);
        if removed > 0 {
            self.set_info(format!(
                "Removed {removed} chapter{} saved from {}, now replaced by volumes",
                if removed == 1 { "" } else { "s" },
                site
            ));
        }
    }

    /// How good a novel's torrent is: seeded, the work itself (its name
    /// alone, not a side story's), the publisher's (not the web novel's),
    /// the most of it (the biggest), then the most seeded.
    fn novel_rank_of(&self, id: u64, item: &NyaaItem) -> (bool, bool, bool, u64, u32) {
        static WEB: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
            regex::Regex::new(r"(?i)\bweb\s*novels?\b|\bWN\b").unwrap()
        });
        (
            item.seeders > 0,
            crate::manga::volumes::just_named(&item.title, &self.manga_names(id)),
            !WEB.is_match(&item.title),
            item.size,
            item.seeders,
        )
    }
}

/// A volume torrent's row on a manga's (or novel's) page.
pub(super) struct VolumeRow<'a> {
    /// Where it is in the search's results.
    pub(super) index: usize,
    pub(super) item: &'a NyaaItem,
    /// What it has, its size, seeders.
    pub(super) facts: String,
}

impl App {
    /// The page's volume torrents to show, and what to say of them: a
    /// manga's as they came; a novel's, only its own (its e-books), and
    /// how many were left out or are still being checked.
    pub(super) fn volume_rows<'a>(
        &self,
        mp: &'a super::manga_ui::MangaPage,
    ) -> (Vec<VolumeRow<'a>>, Option<String>) {
        let novel = self.book_kind(mp.media.id) == MediaKind::Novel;
        let facts = |item: &NyaaItem| {
            let mut has = crate::manga::volumes::coverage(&item.title);
            let mut facts = Vec::new();
            if novel {
                // (A novel's are whole books: "Vol 01-20" isn't chapters.)
                has.novel = false;
                has.chapters = None;
                static WEB: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
                    regex::Regex::new(r"(?i)\bweb\s*novels?\b|\bWN\b").unwrap()
                });
                if WEB.is_match(&item.title) {
                    facts.push("the web novel".to_owned());
                }
            }
            let has = has.describe();
            if !has.is_empty() {
                facts.insert(0, has);
            }
            facts.push(crate::app::fmt_bytes(item.size));
            facts.push(crate::app::counted(item.seeders, "seeder"));
            if item.trusted {
                facts.push("trusted".into());
            }
            facts.join(" · ")
        };
        let results = &mp.volumes.results;
        if !novel {
            let rows = (results.iter().enumerate().take(15))
                .map(|(index, item)| VolumeRow {
                    index,
                    item,
                    facts: facts(item),
                })
                .collect();
            return (rows, None);
        }
        let v = self.novel_volumes(results);
        let rows: Vec<VolumeRow<'a>> = (v.own.iter().take(15))
            .map(|(index, item)| VolumeRow {
                index: *index,
                item,
                facts: facts(item),
            })
            .collect();
        let mut said = Vec::new();
        if v.pending > 0 {
            said.push(format!("Checking the contents of {} more…", v.pending));
        } else if rows.is_empty() && mp.volumes.searched && !mp.volumes.loading {
            said.push(format!(
                "No torrents of the novel on Nyaa for “{}”.",
                mp.volumes.query
            ));
        }
        let mut out = Vec::new();
        if v.manga > 0 {
            out.push(format!("{} for the manga", v.manga));
        }
        if v.audio > 0 {
            out.push(format!(
                "{} audiobook{}",
                v.audio,
                if v.audio == 1 { "" } else { "s" }
            ));
        }
        if !out.is_empty() {
            said.push(format!("Skipped: {}.", out.join(", ")));
        }
        (rows, (!said.is_empty()).then(|| said.join(" ")))
    }

    /// What searching books says: the field's hint, and what it finds.
    pub(super) fn book_search_words(&self) -> (&'static str, &'static str) {
        if self.kind() == MediaKind::Novel {
            (
                "Search light novels and web novels",
                "Light novels and web novels from AniList.",
            )
        } else {
            (
                "Search manga, manhwa and manhua",
                "Manga, manhwa and manhua from AniList.",
            )
        }
    }

    /// What a book's list is called: a novel's, its saved volumes (with
    /// its chapters online too, both).
    pub(super) fn book_list_title(&self, id: u64) -> &'static str {
        if self.book_kind(id) != MediaKind::Novel {
            return "Chapters";
        }
        let web = self.reader.online_list(id).is_some_and(|l| !l.is_empty());
        match (web, self.manga.local(id).is_empty()) {
            (true, true) => "Chapters",
            (true, false) => "Volumes and chapters",
            (false, _) => "Saved volumes",
        }
    }

    /// What a novel's page says of its chapters online: being looked for
    /// (where), how many there are and where (in which language, when it's
    /// not yours), or why not (an error).
    pub(super) fn web_chapters_note(&self, id: u64) -> Option<(String, bool)> {
        use super::discover_ui::Loaded;
        use crate::manga::webnovel;
        if self.book_kind(id) != MediaKind::Novel {
            return None;
        }
        let sites = webnovel::sites(
            self.novel_japanese(id),
            self.reads_japanese(),
            self.novel_public_domain(id),
        );
        match self.reader.online.get(&id).map(|(l, _)| l) {
            Some(Loaded::Loading) => Some((format!("Checking {}…", sites.join(" and ")), false)),
            Some(Loaded::Failed(e)) => {
                Some((format!("Couldn't load {}: {e}", sites.join(" or ")), true))
            }
            Some(Loaded::Ready(l)) if !l.is_empty() => {
                let site = webnovel::site_of(&l[0].id);
                let lang = webnovel::lang_of(&l[0].id);
                let theirs = if lang == self.reading_language() {
                    String::new()
                } else {
                    format!(" (in {})", crate::mangadex::language_name(lang))
                };
                let n = l.len();
                let s = if n == 1 { "" } else { "s" };
                Some((format!("{n} chapter{s} on {site}{theirs}"), false))
            }
            _ => None,
        }
    }

    /// The language you read in ("en", "ja"): your subtitles'.
    pub(super) fn reading_language(&self) -> &'static str {
        crate::mangadex::language(self.settings.prefs.subtitles.as_deref().unwrap_or("eng"))
    }

    /// Whether you read Japanese (a Japanese novel's own site first).
    pub(super) fn reads_japanese(&self) -> bool {
        self.reading_language() == "ja"
    }

    /// Whether a novel's Japanese (its web novel might be on Kakuyomu):
    /// from Japan, as AniList says; not said, a name of it in kana.
    pub(super) fn novel_japanese(&self, id: u64) -> bool {
        let shown = match &self.page {
            Page::Manga(mp) if mp.media.id == id => mp.media.country.clone(),
            _ => None,
        };
        let country = shown
            .or_else(|| self.manga.library.find(id).and_then(|s| s.country.clone()))
            .or_else(|| self.details(id).and_then(|d| d.country.clone()));
        match country {
            Some(c) => c == "JP",
            None => self
                .manga_names(id)
                .iter()
                .any(|n| n.chars().any(|c| ('\u{3040}'..='\u{30ff}').contains(&c))),
        }
    }

    /// Whether a novel's old enough to be in the public domain (by the
    /// year it started), so Standard Ebooks and Project Gutenberg may have
    /// its book.
    pub(super) fn novel_public_domain(&self, id: u64) -> bool {
        let shown = match &self.page {
            Page::Manga(mp) if mp.media.id == id => mp.media.year,
            _ => None,
        };
        let year = shown
            .or_else(|| self.manga.library.find(id).and_then(|s| s.year))
            .or_else(|| self.details(id).and_then(|d| d.year));
        crate::manga::gutenberg::public_domain(year)
    }

    /// Where a book's saved files go, and what may be put there.
    pub(super) fn folder_hint(&self, id: u64, folder: &std::path::Path) -> String {
        if self.book_kind(id) == MediaKind::Novel {
            format!(
                "Saved {} go to {}. Use “Add files…” to add e-books you already have.",
                if self.reader.online_list(id).is_some_and(|l| !l.is_empty()) {
                    "volumes and chapters"
                } else {
                    "volumes"
                },
                folder.display()
            )
        } else {
            format!(
                "Saved chapters go to {}. Use “Add files…” to add .cbz or .zip files you already \
                 have.",
                folder.display()
            )
        }
    }
}
