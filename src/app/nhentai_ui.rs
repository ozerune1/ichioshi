//! nhentai's catalogue, for 18+ manga: Discover (and Search) switched to it
//! instead of AniList. Its galleries are browsed by how popular they are or
//! how new, in a language, by your words (its search's own: tags,
//! "artist:name", "-word"); one opens as a manga's page, to read, save or
//! keep in the library (never on your lists).

use std::collections::HashMap;
use std::time::{Duration, Instant};

use super::discover_ui::{Loaded, More, Paged};
use super::{App, Msg, Page};
use crate::browse::Media;
use crate::manga::online::NhSort;
use crate::media::MediaKind;

/// How long a page of galleries is kept.
const KEEP: Duration = Duration::from_secs(15 * 60);

/// What's asked of nhentai.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub(super) struct NhAsk {
    pub(super) sort: NhSort,
    /// Its language tag ("english"); none: any.
    pub(super) language: Option<String>,
    /// Your words.
    pub(super) words: String,
}

#[derive(Default)]
pub(super) struct NhDiscover {
    /// Manga's Discover shows nhentai's (18+ on) instead of AniList's.
    pub(super) on: bool,
    pub(super) ask: NhAsk,
    /// What's typed in its search box.
    pub(super) typed: String,
    /// Each ask's galleries (the pages so far), and when.
    pub(super) cache: HashMap<NhAsk, (Loaded<Paged<Media>>, Instant)>,
    /// Whether its language has been set from yours yet.
    languaged: bool,
}

/// The languages nhentai's galleries are in (its tags), and what they're
/// called.
pub(super) const NH_LANGUAGES: [(&str, Option<&str>); 4] = [
    ("English", Some("english")),
    ("Japanese", Some("japanese")),
    ("Chinese", Some("chinese")),
    ("Any language", None),
];

impl App {
    /// Whether Discover (and Search) show nhentai's galleries.
    pub(super) fn nhentai_shown(&self) -> bool {
        self.kind() == MediaKind::Manga && self.adult_on() && self.discover.nh.on
    }

    /// Discover (and Search) switched to nhentai, or back to AniList; its
    /// language yours the first time.
    pub(super) fn set_nhentai(&mut self, on: bool) {
        let nh = &mut self.discover.nh;
        nh.on = on;
        if on && !nh.languaged {
            nh.languaged = true;
            nh.ask.language = Some(
                crate::manga::online::nhentai_language(self.settings.prefs.subtitles.as_deref())
                    .to_owned(),
            );
        }
    }

    /// Searching nhentai (from Search): Discover shows what it finds.
    pub(super) fn search_nhentai(&mut self, words: String) {
        self.discover.nh.typed = words.clone();
        self.discover.nh.ask.words = words;
        self.page = Page::Discover;
    }

    /// The galleries shown, if they're not here (or are old).
    pub(super) fn request_nhentai(&mut self) {
        let ask = self.discover.nh.ask.clone();
        let fresh = |(loaded, at): &(Loaded<Paged<Media>>, Instant)| match loaded {
            Loaded::Loading => true,
            Loaded::Ready(_) => at.elapsed() < KEEP,
            Loaded::Failed(_) => at.elapsed() < Duration::from_secs(60),
        };
        if self.discover.nh.cache.get(&ask).is_some_and(fresh) {
            return;
        }
        self.discover
            .nh
            .cache
            .insert(ask.clone(), (Loaded::Loading, Instant::now()));
        self.fetch_nhentai(ask, 1);
    }

    /// The next page of the galleries shown, as you scroll to their end.
    pub(super) fn nhentai_more(&mut self) {
        let ask = self.discover.nh.ask.clone();
        let Some((Loaded::Ready(shelf), _)) = self.discover.nh.cache.get_mut(&ask) else {
            return;
        };
        let Some(page) = shelf.wanted() else {
            return;
        };
        shelf.more = More::Loading;
        self.fetch_nhentai(ask, page);
    }

    fn fetch_nhentai(&mut self, ask: NhAsk, page: u32) {
        let http = self.http.clone();
        self.spawn(async move {
            let query = crate::manga::online::nhentai_query(&ask.words, ask.language.as_deref());
            let result = crate::manga::online::nhentai_browse(&http, &query, ask.sort, page)
                .await
                .map_err(|e| format!("{e:#}"));
            Msg::NhDiscovered { ask, page, result }
        });
    }

    pub(super) fn handle_nh_discovered(
        &mut self,
        ask: NhAsk,
        page: u32,
        result: Result<(Vec<Media>, bool), String>,
    ) {
        if page > 1 {
            let Some((Loaded::Ready(shelf), _)) = self.discover.nh.cache.get_mut(&ask) else {
                return;
            };
            match result {
                Ok((items, more)) => shelf.add(page, items, more, |m| m.id),
                Err(e) if shelf.next == Some(page) => shelf.more = More::Failed(e),
                Err(_) => {}
            }
            return;
        }
        let loaded = match result {
            Ok((items, more)) => Loaded::Ready(Paged::first(items, more)),
            Err(e) => Loaded::Failed(e),
        };
        self.discover.nh.cache.insert(ask, (loaded, Instant::now()));
    }

    /// A gallery's page's details: from nhentai, not AniList.
    pub(super) fn request_nhentai_details(&mut self, id: u64, gallery: u64) {
        self.pages.details_loading.insert(id);
        let http = self.http.clone();
        self.spawn(async move {
            let result = crate::manga::online::nhentai_details(&http, gallery)
                .await
                .map(|(_, d)| Box::new(d))
                .map_err(|e| format!("{e:#}"));
            Msg::Details { id, result }
        });
    }
}
