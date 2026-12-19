//! Deleting one episode, chapter or volume here: by hand (asked first), or
//! by itself once it's been watched or read to its end, when you've turned
//! that on (Settings, Library; it's off unless you do). Never while the
//! player or the reader has it open, nor during a watch party (its host
//! may be sharing the episode with the others). What you've watched or
//! read is kept: only the file goes, and it can be downloaded or saved
//! again.

use std::path::{Path, PathBuf};

use super::watching::every_episode_file;
use super::{App, DeleteTarget};
use crate::manga::files::LocalBook;

/// Something watched or read to its end: deleted once nothing has it open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Finished {
    /// An anime's episode (its AniList ID, its number).
    Episode(u64, u32),
    /// A manga's (or novel's) chapter or volume, by its key ("12", "v3").
    Book(u64, String),
}

impl Finished {
    fn of(target: &DeleteTarget) -> Option<Self> {
        match target {
            DeleteTarget::Episode(id, n) => Some(Self::Episode(*id, *n)),
            DeleteTarget::Book(id, key) => Some(Self::Book(*id, key.clone())),
            _ => None,
        }
    }
}

/// What deleting one takes: its files (with the subtitle files beside an
/// episode's), and what it's called ("episode 3 of Lamp Street").
struct Doomed {
    what: String,
    paths: Vec<PathBuf>,
}

/// A chapter or volume, as it's said: "chapter 12", "volume 3".
fn book_name(b: &LocalBook) -> String {
    match (&b.number, &b.volume) {
        (Some(n), _) => format!("chapter {n}"),
        (None, Some(v)) => format!("volume {v}"),
        (None, None) => format!("“{}”", b.name),
    }
}

/// How big a file is, or everything in a folder.
fn size_of(path: &Path) -> u64 {
    if !path.is_dir() {
        return std::fs::metadata(path).map_or(0, |m| m.len());
    }
    std::fs::read_dir(path)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| size_of(&e.path()))
        .sum()
}

/// The folders a deletion left empty, from the file's up to `top` (not
/// `top` itself: the series' folder stays).
fn remove_empty_dirs(file: &Path, top: &Path) {
    let mut dir = file.parent();
    while let Some(d) = dir {
        if d == top || !d.starts_with(top) || std::fs::remove_dir(d).is_err() {
            break;
        }
        dir = d.parent();
    }
}

/// Delete files (and folders of pictures): those deleted, and the first
/// failure. Already gone is deleted.
fn delete_paths(paths: &[PathBuf], top: &Path) -> (Vec<PathBuf>, Option<String>) {
    let mut gone = Vec::new();
    let mut failed = None;
    for p in paths {
        // (Only ever inside the series' own folder.)
        if !crate::fsutil::within(p, top) || p == top {
            continue;
        }
        let result = if p.is_dir() {
            std::fs::remove_dir_all(p)
        } else {
            std::fs::remove_file(p)
        };
        match result {
            Ok(()) => gone.push(p.clone()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => gone.push(p.clone()),
            Err(e) => {
                failed.get_or_insert(format!("couldn't delete {}: {e}", p.display()));
            }
        }
        remove_empty_dirs(p, top);
    }
    (gone, failed)
}

impl App {
    /// Something watched or read to its end: kept to delete once nothing
    /// has it open, if you've said so.
    pub(super) fn finished(&mut self, f: Finished) {
        if self.settings.delete_finished && !self.to_delete.contains(&f) {
            self.to_delete.push(f);
        }
    }

    /// A series kept on your servers (its episodes here are offline
    /// copies).
    fn remote_series(&self, id: u64) -> bool {
        self.library.find(id).is_some_and(|s| s.remote.is_some())
    }

    /// Whether it's open: the episode in the player, the chapter or volume
    /// in the reader.
    fn open_now(&self, f: &Finished) -> bool {
        match f {
            Finished::Episode(id, n) => self.playing == Some((*id, *n)),
            Finished::Book(id, key) => {
                (self.reader.reading.as_ref())
                    .is_some_and(|r| r.id == *id && r.chapter.key() == *key)
                    || (self.reader.novel.as_ref()).is_some_and(|r| r.id == *id && r.key == *key)
            }
        }
    }

    /// Every duty pass: what's been finished deleted, once nothing has it
    /// open (`closing`: the app's closing, so nothing has).
    pub(super) fn delete_finished(&mut self, closing: bool) {
        if self.to_delete.is_empty() {
            return;
        }
        // Turned off meanwhile: nothing goes.
        if !self.settings.delete_finished {
            self.to_delete.clear();
            return;
        }
        // In a watch party, its host may be sharing the episode with the
        // others (and you may all watch it again): after the party.
        if self.party.role.is_some() {
            return;
        }
        let (open, now): (Vec<Finished>, Vec<Finished>) = std::mem::take(&mut self.to_delete)
            .into_iter()
            .partition(|f| !closing && self.open_now(f));
        self.to_delete = open;
        let mut said = Vec::new();
        for f in now {
            let result = match &f {
                Finished::Episode(id, n) => self.delete_episode(*id, *n),
                Finished::Book(id, key) => self.delete_book(*id, key),
            };
            match result {
                Ok(Some(what)) => said.push(what),
                Ok(None) => {}
                Err(e) => {
                    tracing::warn!("deleting what's finished: {e}");
                    self.set_error(capitalized(&e));
                }
            }
        }
        match said.as_slice() {
            [] => {}
            [one] => self.set_info(format!("Deleted {one}: you've finished it")),
            many => self.set_info(format!("Deleted what you've finished: {}", many.join(", "))),
        }
    }

    /// An episode's files in the library (the first plays; another release
    /// of it too), with the subtitle files beside them. None: not in the
    /// library, or none here.
    fn episode_doomed(&self, id: u64, episode: u32) -> Option<Doomed> {
        let s = self.library.find(id)?;
        let what = if s.one_episode() {
            s.title().to_owned()
        } else {
            format!("episode {episode} of {}", s.title())
        };
        // On your servers: its offline copy (the server keeps its own).
        if s.remote.is_some() {
            let copy = self.offline_copy(id, episode)?;
            return Some(Doomed {
                what,
                paths: vec![copy.clone()],
            });
        }
        let busy = self.busy_files();
        let mut files = every_episode_file(s, &busy)
            .remove(&episode)
            .unwrap_or_default();
        // (Else the file its row shows, as the library's last count found.)
        if files.is_empty() {
            files.extend(
                (self.pages.stats.get(&id))
                    .and_then(|st| st.episodes.get(&episode))
                    .map(|(rel, _)| s.folder.join(rel))
                    .filter(|p| p.is_file() && !busy.contains(p)),
            );
        }
        files.retain(|f| crate::fsutil::within(f, &s.folder));
        if files.is_empty() {
            return None;
        }
        let mut paths = Vec::new();
        for f in files {
            let sidecars = crate::library::sidecars(&f);
            paths.push(f);
            paths.extend(sidecars);
        }
        Some(Doomed { what, paths })
    }

    /// A chapter's or volume's books here (the same one twice: saved, and
    /// in a torrent; both). None: not in the library, or not saved here.
    fn book_doomed(&self, id: u64, key: &str) -> Option<Doomed> {
        let s = self.manga.library.find(id)?;
        let books: Vec<LocalBook> = crate::manga::files::scan_every(&s.folder)
            .into_iter()
            .filter(|b| b.key == key && crate::fsutil::within(&b.path, &s.folder))
            .collect();
        let first = books.first()?;
        Some(Doomed {
            what: format!("{} of {}", book_name(first), s.title()),
            paths: books.into_iter().map(|b| b.path).collect(),
        })
    }

    /// Delete an episode here: its files in the library, or (on your
    /// servers) its offline copy. What went ("episode 3 of Lamp Street");
    /// none: nothing was here.
    pub(super) fn delete_episode(
        &mut self,
        id: u64,
        episode: u32,
    ) -> Result<Option<String>, String> {
        let Some(doomed) = self.episode_doomed(id, episode) else {
            return Ok(None);
        };
        if self.remote_series(id) {
            self.remove_offline_copy(id, episode);
            return Ok(Some(doomed.what));
        }
        let Some(folder) = self.library.find(id).map(|s| s.folder.clone()) else {
            return Ok(None);
        };
        let (gone, failed) = delete_paths(&doomed.paths, &folder);
        // What was kept about the files (their releases, default tracks)
        // goes with them; what you've watched stays.
        if let Some(s) = self.library.find_mut(id) {
            for p in &gone {
                if let Ok(rel) = p.strip_prefix(&folder) {
                    let rel = rel.to_string_lossy();
                    s.releases.remove(rel.as_ref());
                    s.applied.remove(rel.as_ref());
                }
            }
            self.library.save_or_warn();
        }
        self.playlist.forget(&gone);
        self.pages.last_stats = None;
        match failed {
            Some(e) => Err(format!("{}: {e}", doomed.what)),
            None => Ok(Some(doomed.what)),
        }
    }

    /// Delete a chapter or volume saved here (a manga's or a novel's). What
    /// went ("volume 3 of Ink Road"); none: it wasn't saved here.
    pub(super) fn delete_book(&mut self, id: u64, key: &str) -> Result<Option<String>, String> {
        let Some(doomed) = self.book_doomed(id, key) else {
            return Ok(None);
        };
        // A torrent still writing it: not yet.
        let busy = self.busy_files();
        if doomed
            .paths
            .iter()
            .any(|p| busy.iter().any(|f| f.starts_with(p)))
        {
            return Err(format!("{} is still downloading", doomed.what));
        }
        let Some(folder) = self.manga.library.find(id).map(|s| s.folder.clone()) else {
            return Ok(None);
        };
        let (_, failed) = delete_paths(&doomed.paths, &folder);
        self.manga.rescan(id, true);
        match failed {
            Some(e) => Err(format!("{}: {e}", doomed.what)),
            None => Ok(Some(doomed.what)),
        }
    }

    /// Delete an episode, chapter or volume: asked first.
    pub(super) fn ask_delete_one(&mut self, target: DeleteTarget) {
        let doomed = match &target {
            DeleteTarget::Episode(id, n) => self.episode_doomed(*id, *n),
            DeleteTarget::Book(id, key) => self.book_doomed(*id, key),
            _ => return,
        };
        match doomed {
            Some(d) => self.confirm_delete = Some((target, d.what)),
            None => self.set_info("There's nothing of it here to delete"),
        }
    }

    /// The question before deleting an episode, chapter or volume: its
    /// title, and what goes.
    pub(super) fn delete_one_question(&self, target: &DeleteTarget) -> Option<(String, String)> {
        let (doomed, kept) = match target {
            DeleteTarget::Episode(id, n) => (
                self.episode_doomed(*id, *n)?,
                if self.remote_series(*id) {
                    "Your server keeps its own, and what you've watched is kept."
                } else {
                    "What you've watched is kept, and it can be downloaded again."
                },
            ),
            DeleteTarget::Book(id, key) => (
                self.book_doomed(*id, key)?,
                "What you've read is kept, and it can be saved again.",
            ),
            // Everything something has here (the Storage page's).
            DeleteTarget::Stored(held) => return self.stored_question(held),
            _ => return None,
        };
        let names: Vec<String> = doomed
            .paths
            .iter()
            .map(|p| format!("“{}”", p.file_name().unwrap_or_default().to_string_lossy()))
            .collect();
        let bytes: u64 = doomed.paths.iter().map(|p| size_of(p)).sum();
        let files = match names.as_slice() {
            [one] => one.clone(),
            [] => "its files".to_owned(),
            many => format!("its {} files ({})", many.len(), many.join(", ")),
        };
        let note = format!(
            "This deletes {files}, {}. {kept} It can't be undone.",
            super::fmt_bytes(bytes)
        );
        let title = match target {
            DeleteTarget::Episode(id, _) if self.remote_series(*id) => {
                format!("Delete the offline copy of {}?", doomed.what)
            }
            _ => format!("Delete {}?", doomed.what),
        };
        Some((title, note))
    }

    /// Delete an episode, chapter or volume (asked already): not while
    /// it's open.
    pub(super) fn delete_one(&mut self, target: DeleteTarget) {
        self.confirm_delete = None;
        let Some(f) = Finished::of(&target) else {
            return;
        };
        if self.open_now(&f) {
            self.set_error(match f {
                Finished::Episode(..) => "It's playing: close the player first",
                Finished::Book(..) => "It's open in the reader: close it first",
            });
            return;
        }
        self.to_delete.retain(|g| *g != f);
        let result = match &f {
            Finished::Episode(id, n) => self.delete_episode(*id, *n),
            Finished::Book(id, key) => self.delete_book(*id, key),
        };
        match result {
            Ok(Some(what)) => self.set_info(format!("Deleted {what}")),
            Ok(None) => self.set_info("There's nothing of it here to delete"),
            Err(e) => self.set_error(capitalized(&e)),
        }
    }
}

/// "Episode 3 …" from "episode 3 …".
fn capitalized(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(first) => first.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}
