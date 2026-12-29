//! What the library that isn't shown has on this device, for the one that
//! is: an episode saved from Jellyfin plays from this computer's library
//! too, wherever it comes up (the calendar, its page, Continue watching,
//! the player's next one), and one downloaded here plays while your
//! servers' library is shown. Only what neither has is streamed.
//!
//! It's read now and then, off the UI thread. How far such an episode's
//! watched is kept in both libraries, where both know the anime (see
//! [`App::watch_both`]); one only the other knows plays as it does from the
//! Storage page (`kept_play`).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::kept_play::{called, files_of, numbered};
use super::servers_ui::library_file;
use super::storage_ui::Held;
use super::{App, Msg};
use crate::library::{Library, Series, Watch};
use crate::servers::LibraryMode;

/// How often it's read again, when nothing's known to have changed.
const EVERY: Duration = Duration::from_secs(30);

type Files = BTreeMap<u32, PathBuf>;

/// What the other library has here.
#[derive(Default)]
pub(super) struct Here {
    /// Its anime with episodes on this device (by AniList ID).
    series: HashMap<u64, (Series, Files)>,
    /// Offline copies of what neither library has any more (in a folder
    /// named after it).
    loose: Vec<(PathBuf, Files)>,
}

/// That, as last read.
#[derive(Default)]
pub(super) struct Others {
    here: Here,
    read: Option<Instant>,
    reading: bool,
}

/// Read what a library has here. `own`: folders of offline copies the
/// library shown knows of.
fn read(file: &Path, root: &Path, own: &HashSet<PathBuf>, busy: &HashSet<PathBuf>) -> Here {
    let library = file.is_file().then(|| Library::load(file.into(), root));
    let all = library.map(|l| l.series).unwrap_or_default();
    let mut known = own.clone();
    known.extend(all.iter().flat_map(copies_in));
    let series = (all.into_iter())
        .map(|s| {
            let files = files_of(&s, busy);
            (s.anilist_id, (s, files))
        })
        .filter(|(_, (_, files))| !files.is_empty())
        .collect();
    let loose = (std::fs::read_dir(root.join("Offline")).into_iter())
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|d| d.is_dir() && !known.contains(d))
        .map(|d| {
            let files = numbered(&d);
            (d, files)
        })
        .filter(|(_, files)| !files.is_empty())
        .collect();
    Here { series, loose }
}

/// The folders a series' offline copies are in.
fn copies_in(s: &Series) -> impl Iterator<Item = PathBuf> + '_ {
    (s.offline.values()).filter_map(|p| p.parent().map(Path::to_owned))
}

impl App {
    /// Something changed what the other library has here: read again.
    pub(super) fn others_changed(&mut self) {
        self.others.read = None;
    }

    /// Now and then: what the other library has here.
    pub(super) fn others_tick(&mut self) {
        let due = self.others.read.is_none_or(|t| t.elapsed() >= EVERY);
        if self.others.reading || !due {
            return;
        }
        self.others.read = Some(Instant::now());
        self.others.reading = true;
        let shown = self.servers.config.mode;
        let file = library_file(&self.state_dir, self.other_mode());
        let root = self.library_dir();
        let own = self.library.series.iter().flat_map(copies_in).collect();
        let busy = self.busy_files();
        self.spawn(async move {
            let read = tokio::task::spawn_blocking(move || read(&file, &root, &own, &busy));
            let here = read.await.unwrap_or_default();
            Msg::OthersRead { shown, here }
        });
    }

    pub(super) fn others_read(&mut self, shown: LibraryMode, here: Here) {
        self.others.reading = false;
        // (The other one's shown since.)
        if shown != self.servers.config.mode {
            self.others_changed();
            return;
        }
        self.others.here = here;
    }

    /// An anime's episodes the other library has on this device.
    pub(super) fn others_files(&self, id: u64) -> Option<&Files> {
        if let Some((_, files)) = self.others.here.series.get(&id) {
            return Some(files);
        }
        if self.others.here.loose.is_empty() {
            return None;
        }
        // Copies of what neither has any more: by its name.
        let names: Vec<String> = match self.library.find(id) {
            Some(s) => (s.english.iter().chain(&s.romaji).cloned())
                .chain([s.title().to_owned()])
                .collect(),
            None => {
                let a = self.shown_anime(id)?;
                (a.english.into_iter().chain(a.romaji))
                    .chain([a.title])
                    .collect()
            }
        };
        (self.others.here.loose.iter())
            .find(|(dir, _)| names.iter().any(|n| called(n, dir)))
            .map(|(_, files)| files)
    }

    /// Whether an episode's on this device in the other library, and the
    /// one shown can't play it itself.
    pub(super) fn others_have(&self, id: u64, episode: u32) -> bool {
        self.others_files(id)
            .is_some_and(|f| f.contains_key(&episode))
            && !self.has_itself(id, episode)
    }

    /// Where an episode that only the other library has comes from.
    pub(super) fn others_said(&self) -> &'static str {
        if self.servers_mode() {
            "In your local library"
        } else {
            "Saved from Jellyfin"
        }
    }

    /// How many episodes only it has here, as an anime's page says.
    pub(super) fn others_count(&self, n: usize) -> String {
        if self.servers_mode() {
            format!("{n} in your local library")
        } else {
            format!("{n} saved from Jellyfin")
        }
    }

    /// Whether the library shown can play an episode: it's here, or on
    /// Jellyfin.
    pub(super) fn has_itself(&self, id: u64, episode: u32) -> bool {
        if self.on_servers(id) {
            return self.offline_copy(id, episode).is_some() || self.on_jellyfin(id, episode);
        }
        (self.pages.stats.get(&id)).is_some_and(|s| s.episodes.contains_key(&episode))
    }

    fn on_jellyfin(&self, id: u64, episode: u32) -> bool {
        (self.library.find(id).and_then(|s| s.remote.as_ref()))
            .and_then(|r| r.episodes.get(&episode))
            .is_some_and(|e| e.jellyfin.is_some())
    }

    /// An anime's episodes on this device: the shown library's, and the
    /// other's.
    pub(super) fn all_here(&self, id: u64) -> BTreeSet<u32> {
        let mut here = self.on_disk(id);
        here.extend(self.others_files(id).into_iter().flat_map(|f| f.keys()));
        here
    }

    /// An anime as the other library has it, when it has episodes here.
    pub(super) fn others_series(&self, id: u64) -> Option<&Series> {
        self.others.here.series.get(&id).map(|(s, _)| s)
    }

    /// How far an episode's been watched: as the library shown says, else
    /// (it doesn't have the anime) the other.
    pub(super) fn watch_of(&self, id: u64, episode: u32) -> Option<&Watch> {
        (self.library.find(id))
            .or_else(|| self.others_series(id))?
            .watched
            .get(&episode)
    }

    /// An episode to play that the library shown hasn't got: the other
    /// library's file, if it has it. An anime only the other knows plays
    /// as from the Storage page; copies of one neither knows put it in
    /// this library, as streaming it does.
    pub(super) fn play_others(&mut self, id: u64, episode: u32) -> Option<PathBuf> {
        if self.on_servers(id) && self.on_jellyfin(id, episode) {
            return None;
        }
        let path = self.others_files(id)?.get(&episode)?.clone();
        if !path.is_file() {
            self.others_changed();
            return None;
        }
        if self.library.find(id).is_none() {
            if self.others.here.series.contains_key(&id) {
                self.play_aside(&Held::Elsewhere(id))?;
            } else if self.on_servers(id) || !self.add_to_library_to_watch(id) {
                return None;
            }
        }
        Some(path)
    }

    /// How far an episode's been watched, kept in the library it wasn't
    /// played from too, when that has the anime (`done`: to the end).
    pub(super) fn watch_both(&mut self, id: u64, episode: u32, watch: &Watch, done: bool) {
        let keep = |s: &mut Series| {
            s.watched.insert(episode, watch.clone());
            if done && s.marks.get(&episode) == Some(&false) {
                s.marks.remove(&episode);
            }
        };
        if let Some((s, _)) = self.others.here.series.get_mut(&id) {
            keep(s);
        }
        if self.played_aside(id) {
            if let Some(s) = self.library.find_mut(id) {
                keep(s);
                self.library.save_or_warn();
            }
        } else if self.others_have(id, episode) {
            let mut other = self.other_library();
            if let Some(s) = other.find_mut(id) {
                keep(s);
                other.save_or_warn();
            }
        }
    }
}
