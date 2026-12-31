//! Playing from the Downloads page: an episode that's all here plays from
//! its download's card, whatever's still coming.

use std::path::{Path, PathBuf};

use super::watching::PlayerAction;
use super::{Action, App};
use crate::library::Watch;

/// A file a download is getting, as its card lists it.
pub(super) struct CardFile {
    /// How far along it is (0–1).
    pub(super) fraction: f32,
    pub(super) name: String,
    /// Where it goes.
    pub(super) path: PathBuf,
}

impl CardFile {
    pub(super) fn new(fraction: f32, name: String, folder: &Path) -> Self {
        let path = folder.join(&name);
        Self {
            fraction,
            name,
            path,
        }
    }

    /// The files a torrent is getting.
    pub(super) fn of_torrent(handle: &crate::engine::TorrentHandle) -> Vec<Self> {
        (crate::engine::getting(handle).into_iter())
            .map(|f| Self::new(f.fraction(), f.path, handle.output_folder()))
            .collect()
    }
}

/// What of a download can be played now.
#[derive(Default)]
pub(super) struct Playable {
    /// The first of its episodes not seen yet: what its button says, and
    /// playing it.
    pub(super) next: Option<(String, Action)>,
    /// Each of its files, in order: playing it, if it's an episode that's
    /// here.
    pub(super) files: Vec<Option<Action>>,
}

impl App {
    /// The episode a file is in the library (as the last count found it).
    fn episode_at(&self, path: &Path) -> Option<(u64, u32)> {
        let mut of = self.library.series.iter().filter(|s| s.remote.is_none());
        of.find_map(|s| {
            let rel = path.strip_prefix(&s.folder).ok()?;
            let episodes = &self.pages.stats.get(&s.anilist_id)?.episodes;
            (episodes.iter())
                .find(|(_, (file, _))| Path::new(file) == rel)
                .map(|(n, _)| (s.anilist_id, *n))
        })
    }

    /// What of a download's files can be played now.
    pub(super) fn playable(&self, files: &[CardFile]) -> Playable {
        let here: Vec<Option<(u64, u32)>> = (files.iter())
            .map(|f| {
                (f.fraction >= 1.0)
                    .then(|| self.episode_at(&f.path))
                    .flatten()
            })
            .collect();
        let play = |(id, episode)| Action::Player(PlayerAction::Play { id, episode });
        let next = (here.iter().flatten())
            .filter(|(id, n)| !self.episode_seen(*id, *n))
            .min_by_key(|(_, n)| *n)
            .map(|&(id, n)| {
                let resume = (self.watch_of(id, n)).and_then(Watch::resume_at).is_some();
                let verb = if resume { "▶ Resume" } else { "▶ Play" };
                let one = self.library.find(id).is_some_and(|s| s.one_episode());
                let label = if one {
                    verb.to_owned()
                } else {
                    format!("{verb} episode {n}")
                };
                (label, play((id, n)))
            });
        Playable {
            next,
            files: here.into_iter().map(|e| e.map(play)).collect(),
        }
    }
}
