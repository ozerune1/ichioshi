//! Playing and reading straight from what's kept here (the Storage page):
//! what a row's button starts, and an anime played from its files alone.
//!
//! What's kept isn't only the shown library's: the other library's
//! episodes and offline copies, and remuxed copies, are too (see
//! `storage_ui`). Those play from their files here, whichever library is
//! shown ([`Aside`]), and how far they're watched is kept in the library
//! they're from.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::reader_ui::ReaderAction;
use super::storage_ui::{Held, Kept};
use super::vn_ui::VnAction;
use super::watching::{PlayerAction, episode_files, up_next};
use super::{Action, App, Page};
use crate::library::{Series, Watch};
use crate::servers::LibraryMode;

/// An anime played from its files here, not as the library shown has it.
pub(super) struct Aside {
    of: Held,
    /// It, as its library has it (one no library has: just its name, and
    /// no ID).
    series: Series,
    /// Its episodes here.
    files: BTreeMap<u32, PathBuf>,
    /// The library it's from (none: neither has it, so how far it's
    /// watched is known only while it's played).
    keep: Option<LibraryMode>,
}

/// The videos in a folder as a series' episodes: by the numbers in their
/// names; without any, in order.
pub(super) fn numbered(dir: &Path) -> BTreeMap<u32, PathBuf> {
    let s = Series::of_folder(dir, None);
    let files = episode_files(&s, &Default::default());
    if !files.is_empty() {
        return files;
    }
    (1..).zip(s.video_files()).collect()
}

/// A series' episodes here: its offline copies when it's on your servers,
/// else the files in its folder.
pub(super) fn files_of(
    s: &Series,
    busy: &std::collections::HashSet<PathBuf>,
) -> BTreeMap<u32, PathBuf> {
    if s.remote.is_some() {
        (s.offline.iter())
            .filter(|(_, p)| p.is_file())
            .map(|(n, p)| (*n, p.clone()))
            .collect()
    } else {
        episode_files(s, busy)
    }
}

/// Whether a folder of its remuxed (or offline) copies is a series': it's
/// named after it.
fn named_after(s: &Series, dir: &Path) -> bool {
    let names = [Some(s.title()), s.english.as_deref(), s.romaji.as_deref()];
    (names.into_iter().flatten()).any(|t| called(t, dir))
}

/// Whether a folder's the one for an anime of this name.
pub(super) fn called(title: &str, dir: &Path) -> bool {
    dir.file_name().is_some_and(|name| {
        *crate::remux::sanitize_filename(title.trim()) == *name.to_string_lossy()
    })
}

impl App {
    /// Whether a folder of remuxed (or offline) copies is of an 18+ series
    /// of either library (`other`: the one that isn't shown).
    pub(super) fn adult_folder(&self, other: &crate::library::Library, dir: &Path) -> bool {
        (self.library.series.iter().chain(&other.series))
            .any(|s| s.is_adult() && named_after(s, dir))
    }

    /// The other library's mode.
    pub(super) fn other_mode(&self) -> LibraryMode {
        match self.servers.config.mode {
            LibraryMode::Local => LibraryMode::Servers,
            LibraryMode::Servers => LibraryMode::Local,
        }
    }

    /// The other library's series, as the Storage page last read them.
    fn stored_others(&self) -> &[Series] {
        match &self.page {
            Page::Storage(sp) => sp.other.as_ref().map_or(&[], |l| &l.series),
            _ => &[],
        }
    }

    /// The series a row's of, as its library (or what's playing) has it:
    /// what's been watched of it.
    fn kept_series(&self, held: &Held) -> Option<&Series> {
        let of = match held {
            Held::Anime(id) => self.library.find(*id),
            Held::Elsewhere(id) => (self.stored_others().iter()).find(|s| s.anilist_id == *id),
            Held::Remuxed(dir) | Held::Copies(dir) => (self.library.series.iter())
                .chain(self.stored_others())
                .find(|s| named_after(s, dir)),
            Held::Book(_) | Held::Vn(_) => None,
        };
        of.or_else(|| {
            let a = self.aside.as_ref().filter(|a| a.of == *held)?;
            Some(&a.series)
        })
    }

    /// What a row's button starts, and what it says: the next episode of
    /// those here ("▶ Play episode 3"), the chapter or volume to read next
    /// of those here, a visual novel's game. None: nothing here to start.
    pub(super) fn kept_start(&self, k: &Kept) -> Option<(String, Action)> {
        match &k.held {
            Held::Book(id) => {
                let c = self.next_saved(*id)?;
                let key = c.key();
                let going = self
                    .read_mark(*id, &key)
                    .is_some_and(|m| !m.done && m.page > 0);
                let label = match going {
                    true => format!("▶ Continue {}", c.label()),
                    false => format!("▶ Read {}", c.label()),
                };
                Some((label, Action::Reader(ReaderAction::Open { id: *id, key })))
            }
            Held::Vn(id) => {
                let game = self.vn.library.find(*id)?.installed.as_ref()?;
                (game.unplayable_here().is_none())
                    .then(|| ("▶ Play".to_owned(), Action::Vn(VnAction::Play(*id))))
            }
            held => {
                let series = self.kept_series(held);
                // (The shown library's own: as it counts them, those still
                // downloading left out.)
                let counted = match held {
                    Held::Anime(id) if series.is_some_and(|s| s.remote.is_none()) => {
                        Some(self.on_disk(*id))
                    }
                    _ => None,
                };
                let here: Vec<u32> = match counted {
                    Some(on_disk) => on_disk.into_iter().collect(),
                    None => k.episodes.clone(),
                };
                let next = match series {
                    Some(s) => up_next(s, here.iter().copied(), self.list_progress(s.anilist_id))?,
                    None => *here.first()?,
                };
                let resume = series
                    .and_then(|s| s.watched.get(&next))
                    .and_then(Watch::resume_at)
                    .is_some();
                let verb = if resume { "▶ Resume" } else { "▶ Play" };
                // (A film, or a lone file, has no episode to name.)
                let one = series.map_or(here == [1], Series::one_episode);
                let label = match one {
                    true => verb.to_owned(),
                    false => format!("{verb} episode {next}"),
                };
                let play = match held {
                    Held::Anime(id) => PlayerAction::Play {
                        id: *id,
                        episode: next,
                    },
                    _ => PlayerAction::Kept {
                        held: held.clone(),
                        episode: next,
                    },
                };
                Some((label, Action::Player(play)))
            }
        }
    }

    /// Play from a row's files, from here on: the ID its episodes are
    /// played by. None (and said): they're gone.
    pub(super) fn play_aside(&mut self, held: &Held) -> Option<u64> {
        let other = self.other_library();
        let shown = self.servers.config.mode;
        let find = |like: &dyn Fn(&Series) -> bool| {
            let here = self.library.series.iter().map(|s| (s, shown));
            here.chain(other.series.iter().map(|s| (s, self.other_mode())))
                .find(|(s, _)| like(s))
                .map(|(s, mode)| (s.clone(), Some(mode)))
        };
        let busy = self.busy_files();
        let (series, keep, files) = match held {
            Held::Elsewhere(id) => {
                let s = other.find(*id)?.clone();
                let files = files_of(&s, &busy);
                (s, Some(self.other_mode()), files)
            }
            Held::Remuxed(dir) | Held::Copies(dir) => {
                let files = numbered(dir);
                let (s, keep) = find(&|s| named_after(s, dir)).unwrap_or_else(|| {
                    let mut s = Series::of_folder(dir, (files.len() == 1).then_some(1));
                    // (How far it was watched, played again.)
                    if let Some(a) = self.aside.as_ref().filter(|a| a.of == *held) {
                        s.watched = a.series.watched.clone();
                    }
                    (s, None)
                });
                (s, keep, files)
            }
            _ => return None,
        };
        if files.is_empty() {
            self.set_error("These files are no longer here");
            self.measure_storage();
            return None;
        }
        let id = series.anilist_id;
        // (A party knows what it's watching by its AniList ID.)
        if id == 0 && matches!(self.party.role, Some(super::party_ui::Role::Host(_))) {
            self.set_error(
                "Ichioshi doesn't know which anime this is, so it can't be played in a watch party",
            );
            return None;
        }
        self.aside = Some(Aside {
            of: held.clone(),
            series,
            files,
            keep,
        });
        Some(id)
    }

    /// What's playing is played from this row's files (an anime played as
    /// the library shown has it is that library's row's).
    pub(super) fn playing_kept(&self, held: &Held) -> bool {
        let Some((id, _)) = self.playing else {
            return false;
        };
        match self.aside_of(id) {
            Some(a) => a.of == *held,
            None => *held == Held::Anime(id),
        }
    }

    fn aside_of(&self, id: u64) -> Option<&Aside> {
        (self.aside.as_ref()).filter(|a| a.series.anilist_id == id)
    }

    /// The series that's played by this ID: from its files here, else the
    /// library's.
    pub(super) fn played_series(&self, id: u64) -> Option<&Series> {
        match self.aside_of(id) {
            Some(a) => Some(&a.series),
            None => self.library.find(id),
        }
    }

    /// Whether it's played from its files here (then only those play).
    pub(super) fn played_aside(&self, id: u64) -> bool {
        self.aside_of(id).is_some()
    }

    /// The episodes it's played from, when it's from its files here.
    pub(super) fn aside_files(&self, id: u64) -> Option<&BTreeMap<u32, PathBuf>> {
        self.aside_of(id).map(|a| &a.files)
    }

    /// An episode's file, when it's played from its files here (one that's
    /// gone since: said).
    pub(super) fn aside_file(&mut self, id: u64, episode: u32) -> Option<PathBuf> {
        let file = self.aside_files(id)?.get(&episode).cloned();
        let there = file.filter(|p| p.is_file());
        if there.is_none() {
            self.set_error(format!("Episode {episode} is no longer here"));
        }
        there
    }

    /// Change what's kept about the series that's played by this ID, in
    /// the library it's from. Whether it's in one (or is played aside).
    pub(super) fn change_played(&mut self, id: u64, change: impl Fn(&mut Series)) -> bool {
        let keep = match self.aside.as_mut() {
            Some(a) if a.series.anilist_id == id => {
                change(&mut a.series);
                a.keep
            }
            _ => Some(self.servers.config.mode),
        };
        let Some(mode) = keep else {
            return true;
        };
        if mode == self.servers.config.mode {
            let Some(s) = self.library.find_mut(id) else {
                return false;
            };
            change(s);
            self.library.save_or_warn();
            return true;
        }
        // (Read again: a copy may have been saved to it since.)
        let mut other = self.other_library();
        if let Some(s) = other.find_mut(id) {
            change(s);
            other.save_or_warn();
        }
        if let Page::Storage(sp) = &mut self.page
            && let Some(s) = sp.other.as_mut().and_then(|l| l.find_mut(id))
        {
            change(s);
        }
        true
    }
}
