//! An 18+ episode its site couldn't give (its video server gone, say):
//! looked for on the other sites, in their order, and downloaded from the
//! first that has it. A job tries each site once.

use std::collections::HashSet;

use super::{App, Msg};
use crate::streams::{Phase, StreamEpisode, StreamSite};

#[derive(Default)]
pub(super) struct Elsewhere {
    /// Jobs whose episode is being looked for elsewhere.
    looking: HashSet<u64>,
    /// Jobs no other site has the episode of.
    nowhere: HashSet<u64>,
}

/// The sites to look on for an episode `site` failed at, best first:
/// the other 18+ sites it hasn't been tried at.
pub(super) fn other_sites(site: StreamSite, tried: &[StreamSite]) -> Vec<StreamSite> {
    if !StreamSite::ALL.contains(&site) {
        return Vec::new();
    }
    StreamSite::ALL
        .into_iter()
        .filter(|s| *s != site && !tried.contains(s))
        .collect()
}

impl App {
    /// Every tick: failed 18+ downloads looked for on the other sites.
    pub(super) fn elsewhere_tick(&mut self) {
        let failed: Vec<_> = self
            .streams
            .views()
            .into_iter()
            .filter(|v| matches!(v.live.phase, Phase::Failed(_)))
            .filter(|v| {
                !self.elsewhere.looking.contains(&v.job.id)
                    && !self.elsewhere.nowhere.contains(&v.job.id)
            })
            .collect();
        for v in failed {
            let id = v.job.id;
            let sites = other_sites(v.job.episode.site, &v.job.tried);
            if sites.is_empty() {
                self.elsewhere.nowhere.insert(id);
                continue;
            }
            // Its names: as the job says, and as its series in the library.
            let mut names = vec![v.job.series.clone()];
            if let Some(s) = self
                .library
                .series
                .iter()
                .find(|s| s.folder == v.job.folder)
            {
                names.extend(s.english.clone());
                names.extend(s.romaji.clone());
            }
            names.dedup();
            self.elsewhere.looking.insert(id);
            let episode = v.job.episode.episode;
            let http = self.http.clone();
            self.spawn(async move {
                for site in sites {
                    match crate::streams::find(&http, site, &names).await {
                        Ok(Some(found)) => {
                            if let Some(ep) =
                                found.episodes.into_iter().find(|e| e.episode == episode)
                            {
                                return Msg::FoundElsewhere {
                                    id,
                                    found: Some(ep),
                                };
                            }
                        }
                        Ok(None) => {}
                        Err(e) => tracing::info!("{}: {e:#}", site.name()),
                    }
                }
                Msg::FoundElsewhere { id, found: None }
            });
        }
    }

    pub(super) fn handle_found_elsewhere(&mut self, id: u64, found: Option<StreamEpisode>) {
        self.elsewhere.looking.remove(&id);
        let Some(v) = self.streams.views().into_iter().find(|v| v.job.id == id) else {
            return;
        };
        match found {
            Some(ep) => {
                self.set_info(format!(
                    "{} {:02}: {} couldn't provide it, so it's downloading from {} instead",
                    v.job.series,
                    v.job.episode.episode,
                    v.job.episode.site.name(),
                    ep.site.name()
                ));
                self.streams.switch(id, ep);
            }
            None => {
                self.elsewhere.nowhere.insert(id);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looks_on_the_other_sites_once_each() {
        let first = StreamSite::ALL[0];
        let others = other_sites(first, &[]);
        assert_eq!(others.len(), StreamSite::ALL.len() - 1);
        assert!(!others.contains(&first));
        // Tried before: not again.
        let again = other_sites(others[0], &[first]);
        assert!(!again.contains(&first) && !again.contains(&others[0]));
        // Not an 18+ site's: none.
        assert!(other_sites(StreamSite::ReAnime, &[]).is_empty());
    }
}
