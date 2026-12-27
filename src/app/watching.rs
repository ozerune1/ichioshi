//! Watching a series: its episodes on disk, which one is next, and how a
//! play request looks (the GUI's player plays it).

use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;

use crate::library::Series;

#[derive(Debug, Clone)]
pub(super) enum PlayerAction {
    Play {
        id: u64,
        episode: u32,
    },
    /// One from what's kept here (a row of the Storage page): its file,
    /// whichever library it's from.
    Kept {
        held: super::storage_ui::Held,
        episode: u32,
    },
    /// One of an anime's trailers (by its video), from its page.
    Trailer {
        id: u64,
        video: String,
    },
}

/// "1:23", "1:02:03".
pub(super) fn clock(secs: f64) -> String {
    let s = secs.max(0.0) as u64;
    let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// A series' episodes on disk, by number (files still downloading left out).
pub(super) fn episode_files(series: &Series, busy: &HashSet<PathBuf>) -> BTreeMap<u32, PathBuf> {
    every_episode_file(series, busy)
        .into_iter()
        .filter_map(|(n, files)| Some((n, files.into_iter().next()?)))
        .collect()
}

/// Every file of each episode on disk, by number, in order (two releases
/// of one: both; the first is the one that plays).
pub(super) fn every_episode_file(
    series: &Series,
    busy: &HashSet<PathBuf>,
) -> BTreeMap<u32, Vec<PathBuf>> {
    let mut out: BTreeMap<u32, Vec<PathBuf>> = BTreeMap::new();
    let files: Vec<(PathBuf, String, u64)> = series
        .video_files()
        .into_iter()
        .filter(|p| !busy.contains(p))
        .map(|p| {
            let name = p
                .strip_prefix(&series.folder)
                .unwrap_or(&p)
                .to_string_lossy()
                .into_owned();
            let len = std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
            (p, name, len)
        })
        .collect();
    let named: Vec<(&str, u64)> = files.iter().map(|(_, n, l)| (n.as_str(), *l)).collect();
    let eps = series
        .numbering()
        .episodes_of_files(&named, crate::numbering::From::Its);
    for ((path, _, _), ep) in files.into_iter().zip(eps) {
        if let Some(ep) = ep {
            out.entry(ep).or_default().push(path);
        }
    }
    out
}

/// The episode to watch next (of those on disk, in order): the first not
/// seen after the last one seen; else the first not seen; else the first
/// of all, once everything's been seen. What's been seen is what you
/// marked by hand; else what your list says (`listed`, its episodes
/// watched) when the anime's on one, else what was watched here.
pub(super) fn up_next(
    series: &Series,
    mut on_disk: impl Iterator<Item = u32> + Clone,
    listed: Option<u32>,
) -> Option<u32> {
    let seen = |e: u32| match series.marks.get(&e) {
        Some(m) => *m,
        None => match listed {
            Some(progress) => e <= progress,
            None => series.watched.get(&e).is_some_and(|w| w.done),
        },
    };
    let known = [
        listed.unwrap_or(0),
        series.marks.keys().max().copied().unwrap_or(0),
        series.watched.keys().max().copied().unwrap_or(0),
    ]
    .into_iter()
    .max()
    .unwrap_or(0);
    let last = (1..=known).rev().find(|e| seen(*e));
    on_disk
        .clone()
        .find(|e| last.is_none_or(|l| *e > l) && !seen(*e))
        .or_else(|| on_disk.clone().find(|e| !seen(*e)))
        .or_else(|| on_disk.next())
}

impl super::App {
    /// How far an episode was watched (`done`: to the end, near enough):
    /// kept in the library, and told to Jellyfin and your lists.
    pub(super) fn save_watch(
        &mut self,
        id: u64,
        episode: u32,
        position: f64,
        duration: f64,
        done: bool,
    ) {
        // (A trailer's isn't kept.)
        if episode == super::TRAILER {
            return;
        }
        let before = (self.played_series(id))
            .and_then(|s| s.watched.get(&episode))
            .is_some_and(|w| w.done);
        let watch = crate::library::Watch {
            position,
            duration,
            done: done || before,
            at: chrono::Utc::now().timestamp(),
        };
        let there = self.change_played(id, |series| {
            series.watched.insert(episode, watch.clone());
            // Watched to the end after all: no longer marked not watched.
            if done && series.marks.get(&episode) == Some(&false) {
                series.marks.remove(&episode);
            }
        });
        if !there {
            return;
        }
        // (From the other library's file: Jellyfin's told if it's Jellyfin's
        // copy, and it's not the library shown's to delete.)
        let others = self.others_have(id, episode);
        if others || self.played_aside(id) {
            self.watch_both(id, episode, &watch, done);
        }
        if self.on_servers(id) || self.played_aside(id) || others {
            self.report_watched(id, episode, position, done || before);
        }
        if done && !before {
            self.sync_watched(id, episode);
        }
        // Watched to its end (this time): deleted once the player's done
        // with it, if you've said so. (Not one played from the Storage
        // page, or the other library's.)
        if done && !self.played_aside(id) && !others {
            self.finished(super::deleting::Finished::Episode(id, episode));
        }
    }

    /// Whether an episode's been seen: as you marked it by hand; else
    /// watched here to the end, or within your lists' episodes watched.
    pub(super) fn episode_seen(&self, id: u64, episode: u32) -> bool {
        // (As the other library says, for one only that has.)
        let series = self.library.find(id).or_else(|| self.others_series(id));
        if let Some(m) = series.and_then(|s| s.marks.get(&episode)) {
            return *m;
        }
        series
            .and_then(|s| s.watched.get(&episode))
            .is_some_and(|w| w.done)
            || self.listed_reaches(id, episode)
    }

    /// Mark an episode watched or not, by hand (its series into the
    /// library first, from its page, as a download puts it). Watched:
    /// your lists' progress goes up to it (never down); Jellyfin's told.
    pub(super) fn mark_watched(&mut self, id: u64, episode: u32, watched: bool) {
        if self.library.find(id).is_none() {
            let super::Page::Anime(ap) = &self.page else {
                return;
            };
            if ap.anime.anilist_id != id {
                return;
            }
            let new = super::new_series(&ap.anime);
            let root = self.library_dir();
            self.library.add(&new, &root);
        }
        let Some(series) = self.library.find_mut(id) else {
            return;
        };
        series.marks.insert(episode, watched);
        let position = series.watched.get(&episode).map_or(0.0, |w| w.position);
        self.library.save_or_warn();
        self.pages.last_stats = None;
        if self.on_servers(id) {
            self.report_watched(id, episode, if watched { position } else { 0.0 }, watched);
        }
        if watched {
            self.sync_watched(id, episode);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::Watch;

    /// A series with `done` seen to the end here.
    fn seen(done: &[u32]) -> Series {
        let mut s: Series =
            serde_json::from_value(serde_json::json!({"anilist_id": 1, "folder": "/x"})).unwrap();
        for &n in done {
            s.watched.insert(
                n,
                Watch {
                    position: 1400.0,
                    duration: 1420.0,
                    done: true,
                    at: 0,
                },
            );
        }
        s
    }

    /// What plays next: after the last episode seen here, or, when the
    /// anime's on one of your lists, after its episodes watched there.
    #[test]
    fn up_next_follows_your_list() {
        let disk = || [1, 2, 3, 4, 5].into_iter();
        // Seen here: after the last one; the first again once all are.
        assert_eq!(up_next(&seen(&[]), disk(), None), Some(1));
        assert_eq!(up_next(&seen(&[1, 2]), disk(), None), Some(3));
        assert_eq!(up_next(&seen(&[1, 2, 3, 4, 5]), disk(), None), Some(1));
        // The list says 3 (watched somewhere else): the 4th, though none
        // were seen here.
        assert_eq!(up_next(&seen(&[]), disk(), Some(3)), Some(4));
        // Rewatching: all seen here before, the list back at 2.
        assert_eq!(up_next(&seen(&[1, 2, 3, 4, 5]), disk(), Some(2)), Some(3));
        // The list says none yet.
        assert_eq!(up_next(&seen(&[1, 2]), disk(), Some(0)), Some(1));
        // Watched to the last on disk: the first again.
        assert_eq!(up_next(&seen(&[]), disk(), Some(5)), Some(1));
        // The next one there is, past a gap.
        assert_eq!(up_next(&seen(&[]), [1, 2, 6].into_iter(), Some(3)), Some(6));
        assert_eq!(up_next(&seen(&[]), std::iter::empty(), Some(3)), None);
    }

    /// Marked by hand: over what's been seen here and what the list says.
    #[test]
    fn up_next_goes_by_your_marks() {
        let disk = || [1, 2, 3, 4, 5].into_iter();
        let marked = |done: &[u32], marks: &[(u32, bool)]| {
            let mut s = seen(done);
            s.marks.extend(marks.iter().copied());
            s
        };
        // Marked watched without playing them: the 3rd next.
        assert_eq!(
            up_next(&marked(&[], &[(1, true), (2, true)]), disk(), None),
            Some(3)
        );
        // The list says 4, but you marked the 3rd not watched: the 5th
        // comes after the last one seen; with that one marked too, the 3rd.
        assert_eq!(
            up_next(&marked(&[], &[(3, false)]), disk(), Some(4)),
            Some(5)
        );
        assert_eq!(
            up_next(&marked(&[], &[(3, false), (5, true)]), disk(), Some(4)),
            Some(3)
        );
        // Watched here, then marked not: it comes up again.
        assert_eq!(
            up_next(&marked(&[1, 2], &[(2, false)]), disk(), None),
            Some(2)
        );
        // How many count as seen here.
        assert_eq!(marked(&[1, 2], &[(2, false), (4, true)]).seen_here(), 2);
    }
}
