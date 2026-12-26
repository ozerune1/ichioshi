//! Downloads leave the Downloads list as soon as they're done, and a series
//! (or manga) leaving its library takes everything it has here with it:
//! its downloads stopped and deleted, its folder and offline copies too.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::{App, DeleteTarget, Msg};
use crate::library::Series;

/// A series' downloads, of every kind.
#[derive(Default)]
pub(super) struct Downloads {
    torrents: Vec<crate::engine::TorrentId>,
    debrid: Vec<u64>,
    usenet: Vec<u64>,
    streams: Vec<u64>,
    chapters: Vec<u64>,
}

impl Downloads {
    pub(super) fn len(&self) -> usize {
        self.torrents.len()
            + self.debrid.len()
            + self.usenet.len()
            + self.streams.len()
            + self.chapters.len()
    }
}

/// Whether a folder has anything in it.
fn has_files(dir: &Path) -> bool {
    std::fs::read_dir(dir).is_ok_and(|mut d| d.next().is_some())
}

impl App {
    /// Finished downloads off the Downloads list as soon as they're done
    /// (their files stay where they went): stream downloads and chapters,
    /// saved straight into their folders; torrents, debrid and Usenet
    /// downloads no library series takes in (those one does are moved in,
    /// then off).
    pub(super) fn clear_finished_downloads(&mut self) {
        let mut episodes = false;
        for v in self.streams.views() {
            if v.live.phase == crate::streams::Phase::Done {
                self.streams.remove(v.job.id, false);
                episodes = true;
            }
        }
        if episodes {
            self.pages.last_stats = None;
        }
        let mut manga = BTreeSet::new();
        for v in self.manga.jobs.views() {
            if v.live.phase == crate::manga::jobs::Phase::Done {
                self.manga.jobs.remove(v.job.id, false);
                manga.insert(v.job.anilist);
            }
        }
        // Read from their folders from now on.
        for id in manga {
            self.manga.rescan(id, true);
        }
        for v in self.debrid.manager.views() {
            if v.live.phase == crate::debrid::jobs::Phase::Done
                && self.library.series_for(&v.job.info_hash).is_none()
            {
                self.debrid.manager.remove(v.job.id, false);
            }
        }
        for v in self.usenet.manager.views() {
            if v.live.phase == crate::usenet::jobs::Phase::Done
                && self.library.series_for(&v.job.info_hash).is_none()
            {
                self.usenet.manager.remove(v.job.id, false);
            }
        }
        let Some(engine) = self.engine() else {
            return;
        };

        for (id, handle) in engine.torrents() {
            let stats = handle.stats();
            let hash = handle.info_hash().as_string().to_ascii_lowercase();
            if !stats.finished
                || matches!(
                    stats.state,
                    librqbit::TorrentStatsState::Initializing { .. }
                )
                || self.library.series_for(&hash).is_some()
                || self.in_book_folders(handle.output_folder())
                || !self.lib.clearing.insert(hash)
            {
                continue;
            }
            let engine = engine.clone();
            self.rt.spawn(async move {
                if let Err(e) = engine.remove(id, false).await {
                    tracing::warn!("taking a finished torrent off the list: {e:#}");
                }
            });
        }
    }

    /// Whether a folder may go with everything in it: a series' own, not a
    /// library's or the downloads' (nor any folder holding one).
    pub(super) fn deletable(&self, folder: &Path) -> bool {
        let roots = [
            self.library_dir(),
            self.download_dir(),
            self.book_root(crate::media::MediaKind::Manga),
            self.book_root(crate::media::MediaKind::Novel),
            self.book_root(crate::media::MediaKind::VisualNovel),
        ];
        folder.is_absolute()
            && folder.components().count() > 2
            && !roots.iter().any(|r| r.starts_with(folder))
    }

    /// A series' downloads: by its info hashes, or writing into its folder.
    pub(super) fn downloads_for(
        &self,
        folder: Option<&Path>,
        hashes: &BTreeSet<String>,
    ) -> Downloads {
        let mine = |f: &Path| folder.is_some_and(|d| crate::fsutil::within(f, d));
        let hashed = |h: &str| hashes.contains(&h.to_ascii_lowercase());
        let mut d = Downloads::default();
        if let Some(engine) = self.engine() {
            d.torrents = engine
                .torrents()
                .into_iter()
                .filter(|(_, h)| hashed(&h.info_hash().as_string()) || mine(h.output_folder()))
                .map(|(id, _)| id)
                .collect();
        }
        d.debrid = (self.debrid.manager.views().into_iter())
            .filter(|v| hashed(&v.job.info_hash) || mine(&v.job.output_folder))
            .map(|v| v.job.id)
            .collect();
        d.usenet = (self.usenet.manager.views().into_iter())
            .filter(|v| hashed(&v.job.info_hash) || mine(&v.job.output_folder))
            .map(|v| v.job.id)
            .collect();
        d.streams = (self.streams.views().into_iter())
            .filter(|v| mine(&v.job.folder))
            .map(|v| v.job.id)
            .collect();
        d.chapters = (self.manga.jobs.views().into_iter())
            .filter(|v| mine(&v.job.folder))
            .map(|v| v.job.id)
            .collect();
        d
    }

    /// An anime series' folder here: its own, or, when it's on your
    /// servers, its offline copies'. (Those are the servers' library's
    /// alone: a series in this computer's of the same name leaves them be.)
    pub(super) fn series_dirs(&self, s: &Series) -> Vec<PathBuf> {
        let dir = match s.remote {
            Some(_) => self.offline_dir(s.title()),
            None => s.folder.clone(),
        };
        Some(dir)
            .filter(|d| self.deletable(d))
            .into_iter()
            .collect()
    }

    /// An anime series' downloads.
    pub(super) fn series_downloads(&self, s: &Series) -> Downloads {
        let folder = Some(s.folder.as_path()).filter(|d| s.remote.is_none() && self.deletable(d));
        self.downloads_for(folder, &s.downloads)
    }

    /// What an anime series has here: its folder (its own, or its offline
    /// copies'), its downloads.
    fn series_here(&self, id: u64) -> Option<(Vec<PathBuf>, Downloads)> {
        let s = self.library.find(id)?;
        Some((self.series_dirs(s), self.series_downloads(s)))
    }

    /// What a manga has here: its folder, its downloads.
    fn manga_here(&self, id: u64) -> Option<(Vec<PathBuf>, Downloads)> {
        let s = self.manga.library.find(id)?;
        let dirs: Vec<PathBuf> = Some(s.folder.clone())
            .filter(|d| self.deletable(d))
            .into_iter()
            .collect();
        Some((
            dirs.clone(),
            self.downloads_for(dirs.first().map(PathBuf::as_path), &BTreeSet::new()),
        ))
    }

    /// Remove a series (or manga): straight away when it has nothing here;
    /// asked first when its files would go.
    pub(super) fn ask_remove(&mut self, target: DeleteTarget) {
        let (here, title) = match target {
            DeleteTarget::Series(id) => (
                self.series_here(id),
                self.library.find(id).map(|s| s.title().to_owned()),
            ),
            DeleteTarget::Manga(id) => (
                self.manga_here(id),
                self.manga.library.find(id).map(|s| s.title().to_owned()),
            ),
            _ => return,
        };
        let (Some((dirs, downloads)), Some(title)) = (here, title) else {
            return;
        };
        // Saves under way that aren't downloads yet.
        let coming = match target {
            DeleteTarget::Series(id) => self.offline.jobs.iter().any(|j| j.anilist == id),
            DeleteTarget::Manga(id) => self.manga_torrents_coming(id),
            _ => false,
        };
        if downloads.len() > 0 || coming || dirs.iter().any(|d| has_files(d)) {
            self.confirm_delete = Some((target, title));
        } else {
            match target {
                DeleteTarget::Series(id) => self.remove_series(id),
                DeleteTarget::Manga(id) => {
                    self.manga_action(super::manga_ui::MangaAction::Remove(id));
                }
                _ => {}
            }
        }
    }

    /// What removing a series (or manga) takes with it, for the question.
    pub(super) fn removal_note(&self, target: &DeleteTarget, name: &str) -> String {
        let (here, library) = match target {
            DeleteTarget::Series(id) => (self.series_here(*id), "your library"),
            DeleteTarget::Manga(id) => (self.manga_here(*id), "your manga library"),
            DeleteTarget::Vn(id) => (
                self.vn
                    .library
                    .find(*id)
                    .map(|e| (vec![e.folder.clone()], Downloads::default())),
                "your visual novel library",
            ),
            _ => (None, ""),
        };
        let Some((dirs, downloads)) = here else {
            return String::new();
        };
        let mut what = Vec::new();
        match downloads.len() {
            0 => {}
            1 => what.push("stops its download".to_owned()),
            n => what.push(format!("stops its {n} downloads")),
        }
        let folders: Vec<String> = dirs
            .iter()
            .filter(|d| has_files(d))
            .map(|d| d.display().to_string())
            .collect();
        if !folders.is_empty() {
            what.push(format!(
                "deletes {} with everything in {}",
                folders.join(" and "),
                if folders.len() == 1 { "it" } else { "them" }
            ));
        }
        let what = match what.len() {
            0 => String::new(),
            _ => format!(", {}", what.join(" and ")),
        };
        format!("This takes “{name}” out of {library}{what}. It can't be undone.")
    }

    /// A series' (or manga's) downloads stopped and their files deleted,
    /// then its folders; once more a moment later, for anything a download
    /// wrote as it stopped (or Windows had open).
    pub(super) fn delete_everything(
        &mut self,
        d: Downloads,
        dirs: Vec<PathBuf>,
        files: Vec<PathBuf>,
    ) -> Result<(), String> {
        for id in d.debrid {
            self.debrid.manager.remove(id, true);
        }
        for id in d.usenet {
            self.usenet.manager.remove(id, true);
        }
        for id in d.streams {
            self.streams.remove(id, true);
        }
        for id in d.chapters {
            self.manga.jobs.remove(id, true);
        }
        for f in &files {
            let _ = std::fs::remove_file(f);
        }
        let mut failed = None;
        for dir in dirs.iter().filter(|d| d.exists()) {
            if let Err(e) = std::fs::remove_dir_all(dir) {
                failed.get_or_insert(format!("couldn't delete {}: {e}", dir.display()));
            }
        }
        let engine = self.engine();
        let torrents = d.torrents;
        self.spawn(async move {
            if let Some(engine) = engine {
                for id in torrents {
                    if let Err(e) = engine.remove(id, true).await {
                        tracing::warn!("deleting a removed series' torrent: {e:#}");
                    }
                }
            }
            tokio::time::sleep(Duration::from_secs(2)).await;
            Msg::Sweep(dirs)
        });
        failed.map_or(Ok(()), Err)
    }

    /// The folders of series removed a moment ago: anything left in them
    /// goes, unless a series has come back to one since.
    pub(super) fn sweep(&mut self, dirs: Vec<PathBuf>) {
        for dir in dirs {
            let taken = (self.library.series.iter().map(|s| &s.folder))
                .chain(self.manga.library.series.iter().map(|s| &s.folder))
                .any(|f| f.starts_with(&dir) || dir.starts_with(f));
            if !taken && dir.exists() && self.deletable(&dir) {
                let _ = std::fs::remove_dir_all(&dir);
            }
        }
    }

    /// Says what removing a series did.
    pub(super) fn say_removed(
        &mut self,
        title: &str,
        library: &str,
        stopped: usize,
        result: Result<(), String>,
    ) {
        let stopped = match stopped {
            0 => String::new(),
            1 => ", and its download stopped".to_owned(),
            n => format!(", and its {n} downloads stopped"),
        };
        match result {
            Ok(()) => self.set_info(format!(
                "Removed {title} from {library}: its files are deleted{stopped}"
            )),
            Err(e) => self.set_error(format!("Removed {title} from {library}, but {e}")),
        }
    }
}
