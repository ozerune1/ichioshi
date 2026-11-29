//! AniSkip's marks of where episodes' openings and endings are (see
//! `crate::aniskip`), asked for an episode as it's played whose file
//! doesn't say.

use std::collections::{HashMap, HashSet};

use super::{App, Msg};
use crate::aniskip::Skip;

#[derive(Default)]
pub(super) struct SkipMarks {
    got: HashMap<(u64, u32), Vec<Skip>>,
    asked: HashSet<(u64, u32)>,
}

impl App {
    /// AniSkip asked for an episode's marks (once; by its MyAnimeList ID).
    pub(super) fn want_skip_marks(&mut self, id: u64, episode: u32) {
        let Some(mal) = self.mal_id(id) else {
            return;
        };
        if !self.skips.asked.insert((id, episode)) {
            return;
        }
        let http = self.http.clone();
        self.spawn(async move {
            let marks = crate::aniskip::times(&http, mal, episode)
                .await
                .unwrap_or_else(|e| {
                    tracing::info!("AniSkip: {e:#}");
                    Vec::new()
                });
            Msg::SkipMarks { id, episode, marks }
        });
    }

    /// An episode's marks, once AniSkip's said.
    pub(super) fn skip_marks(&self, id: u64, episode: u32) -> Option<&[Skip]> {
        self.skips.got.get(&(id, episode)).map(Vec::as_slice)
    }

    pub(super) fn handle_skip_marks(&mut self, id: u64, episode: u32, marks: Vec<Skip>) {
        self.skips.got.insert((id, episode), marks);
    }
}
