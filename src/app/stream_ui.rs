//! Anime episodes played without saving them: from the direct-download
//! sites (AniZone's, then ani.pm's) and the official services (Pluto TV, Tubi,
//! TVer, Niconico, Bilibili TV, YouTube's channels: first, unless the player's settings say last),
//! through the stream server here (see `crate::ddl::proxy`), with each
//! language's best subtitles beside it. YouTube's play in its own player
//! (a web view), never in a watch party. So does an anime's trailer
//! (AniList's, a YouTube video), from its page.

use std::future::Future;

use super::{App, Page};
use crate::ddl::Playable;

impl App {
    /// Whether an episode can be streamed from the sites: not one on your
    /// servers (they stream it themselves), nor 18+ (none of these sites
    /// has those), and it's out.
    pub(super) fn streamable(&self, id: u64, episode: u32) -> bool {
        if episode == 0 || self.on_servers(id) || self.is_adult(id) {
            return false;
        }
        let details = self.details(id);
        let last = details
            .and_then(|d| d.episodes)
            .or_else(|| self.library.find(id).and_then(|s| s.episodes))
            .filter(|n| *n > 0);
        last.is_none_or(|n| episode <= n)
            && details
                .and_then(crate::library::Details::aired)
                .is_none_or(|aired| episode <= aired)
    }

    /// What the sites know a show by: its names, year, kind and episodes.
    fn stream_wanted(&self, id: u64) -> Option<crate::ddl::anizone::Wanted> {
        let page = match &self.page {
            Page::Anime(ap) if ap.anime.anilist_id == id => Some(&ap.anime),
            _ => None,
        };
        let series = self.library.find(id);
        let details = self.details(id);
        let mut names: Vec<String> = [
            series.and_then(|s| s.english.clone()),
            series.and_then(|s| s.romaji.clone()),
            page.and_then(|a| a.english.clone()),
            page.and_then(|a| a.romaji.clone()),
        ]
        .into_iter()
        .flatten()
        .collect();
        names.extend(details.map(|d| d.synonyms.clone()).unwrap_or_default());
        // Its Japanese name last (Japan's services know it by that; the
        // others search the ones before it first).
        names.extend(details.and_then(|d| d.native.clone()));
        names.dedup();
        let title = series
            .map(|s| s.title().to_owned())
            .or_else(|| page.map(|a| a.title.clone()))?;
        Some(crate::ddl::anizone::Wanted {
            names,
            year: series.and_then(|s| s.year).or(page.and_then(|a| a.year)),
            format: series
                .and_then(|s| s.format.clone())
                .or_else(|| page.and_then(|a| a.format.clone())),
            episodes: details
                .and_then(|d| d.episodes)
                .or_else(|| series.and_then(|s| s.episodes)),
            title,
        })
    }

    /// An episode's stream, to be got (its subtitles in a folder of their
    /// own); none if it can't be streamed. In a watch party, not one that
    /// plays only in its site's own player (it can't follow the party).
    pub(super) fn playable_task(
        &self,
        id: u64,
        episode: u32,
    ) -> Option<impl Future<Output = Result<Playable, String>> + Send + 'static> {
        if !self.streamable(id, episode) {
            return None;
        }
        let want = self.stream_wanted(id)?;
        let http = self.http.clone();
        let official_first = self.settings.player.official_first;
        let embedded = self.party.role.is_none();
        let dir = self
            .state_dir
            .join("stream-subtitles")
            .join(format!("{id}-{episode}"));
        Some(async move {
            crate::ddl::playable(&http, id, &want, episode, &dir, official_first, embedded)
                .await
                .map_err(|e| format!("{e:#}"))
        })
    }

    /// A show streamed from its page: into the library first (its watch
    /// progress is kept there), as a download puts it. Whether it's there.
    pub(super) fn add_to_library_to_watch(&mut self, id: u64) -> bool {
        if self.library.find(id).is_some() {
            return true;
        }
        let Page::Anime(ap) = &self.page else {
            return false;
        };
        if ap.anime.anilist_id != id {
            return false;
        }
        let new = super::new_series(&ap.anime);
        let root = self.library_dir();
        self.library.add(&new, &root);
        self.library.find(id).is_some()
    }

    /// The episode after (or before) `episode` that can be played: on disk,
    /// or streamed (one the sites have, as last found).
    pub(super) fn stream_neighbour(&self, id: u64, episode: u32, forward: bool) -> Option<u32> {
        let known = crate::ddl::episodes_known(id)?;
        let to = if forward {
            episode.checked_add(1)?
        } else {
            episode.checked_sub(1)?
        };
        (to >= 1 && to <= known && self.streamable(id, to)).then_some(to)
    }

    /// An anime's trailer, as AniList links it, and the anime's title.
    pub(super) fn trailer(&self, id: u64) -> Option<(crate::library::Trailer, String)> {
        let trailer = self.details(id)?.trailer.clone()?;
        let title = match (self.library.find(id), &self.page) {
            (Some(s), _) => s.title().to_owned(),
            (None, Page::Anime(ap)) if ap.anime.anilist_id == id => ap.anime.title.clone(),
            _ => "Anime".to_owned(),
        };
        Some((trailer, title))
    }

    /// YouTube's own player's page for a video, served here (as an
    /// episode from YouTube's channels is): its address, to be got.
    pub(super) fn youtube_player_task(
        &self,
        video: &str,
        title: &str,
    ) -> impl Future<Output = Result<String, String>> + Send + 'static {
        let http = self.http.clone();
        let page = crate::ddl::youtube::player_page(video, title);
        async move {
            let served = match page {
                Ok(html) => crate::ddl::proxy::serve_page(&http, html).await,
                Err(e) => Err(e),
            };
            served.map_err(|e| format!("{e:#}"))
        }
    }
}
