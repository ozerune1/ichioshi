//! 18+ covers, uncensored (see [`crate::covers`]): looked up in the
//! background for the 18+ titles there are (on the page, in the lists
//! fetched, in the library), a few at a time, and kept in `covers.json`.
//! Only with 18+ on; without it, AniList's covers are all there are.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use super::discover_ui::Loaded;
use super::{App, Msg, Page};
use crate::browse::Media;
use crate::covers::{Found, Key, Swaps, Title};

/// How long a cover's kept before it's looked up again, and how long
/// there's taken to be none (a new show's comes later), in seconds.
const KEEP: i64 = 60 * 86400;
const KEEP_NONE: i64 = 7 * 86400;
/// After a site couldn't be asked.
const RETRY: Duration = Duration::from_secs(600);
/// Looked up together: anime (all in one list), and manga (each asked for).
const ANIME: usize = 50;
const BOOKS: usize = 4;

/// What was found for a title.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Kept {
    #[serde(flatten)]
    key: Key,
    /// None: it's nowhere.
    cover: Option<String>,
    /// When (Unix time).
    at: i64,
}

impl Kept {
    fn fresh(&self, now: i64) -> bool {
        let keep = if self.cover.is_some() {
            KEEP
        } else {
            KEEP_NONE
        };
        now - self.at < keep
    }
}

#[derive(Default)]
pub(super) struct Covers {
    file: PathBuf,
    kept: HashMap<Key, Kept>,
    /// The covers found, to draw.
    swaps: Swaps,
    /// Being looked up: anime's, manga's.
    looking: [bool; 2],
    /// A site couldn't be asked: not before then.
    later: [Option<Instant>; 2],
    /// Titles that couldn't be asked about, and when that was.
    failed: HashMap<Key, Instant>,
    /// Tests look nothing up, unless they're about this.
    #[cfg(test)]
    pub(super) on: bool,
}

impl Covers {
    pub(super) fn load(state_dir: &Path) -> Self {
        let file = state_dir.join("covers.json");
        let kept: Vec<Kept> = std::fs::read(&file)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        let mut covers = Covers {
            file,
            kept: kept.into_iter().map(|k| (k.key, k)).collect(),
            ..Default::default()
        };
        covers.found();
        covers
    }

    /// A cover as if it had been found.
    #[cfg(test)]
    pub(super) fn put(&mut self, key: Key, cover: &str) {
        let (cover, at) = (Some(cover.to_owned()), chrono::Utc::now().timestamp());
        self.kept.insert(key, Kept { key, cover, at });
        self.found();
    }

    /// What's found changed.
    fn found(&mut self) {
        self.swaps = Swaps::new(
            (self.kept.values())
                .filter_map(|k| Some((k.key, k.cover.clone()?)))
                .collect(),
        );
    }

    fn save(&self) {
        let kept: Vec<&Kept> = self.kept.values().collect();
        let saved = serde_json::to_vec(&kept)
            .map_err(anyhow::Error::from)
            .and_then(|json| crate::fsutil::write_private(&self.file, &json));
        if let Err(e) = saved {
            tracing::warn!("couldn't save {}: {e:#}", self.file.display());
        }
    }

    /// Whether a title's still to be looked up.
    fn wants(&self, key: Key, now: i64) -> bool {
        !self.kept.get(&key).is_some_and(|k| k.fresh(now))
            && !self.failed.get(&key).is_some_and(|t| t.elapsed() < RETRY)
    }
}

/// The titles to look up, each once, in the order they're added.
struct Wanted<'a> {
    covers: &'a Covers,
    now: i64,
    book: bool,
    most: usize,
    seen: HashSet<u64>,
    titles: Vec<Title>,
}

impl Wanted<'_> {
    fn add(
        &mut self,
        id: u64,
        names: [Option<&String>; 3],
        year: Option<i32>,
        mangadex: Option<&String>,
    ) {
        let key = Key {
            book: self.book,
            id,
        };
        // (An nhentai gallery isn't AniList's, nor is its cover.)
        if self.titles.len() >= self.most
            || crate::manga::online::nhentai_gallery_of(id).is_some()
            || !self.covers.wants(key, self.now)
            || !self.seen.insert(id)
        {
            return;
        }
        self.titles.push(Title {
            key,
            names: names.into_iter().flatten().cloned().collect(),
            year,
            mangadex: mangadex.cloned(),
        });
    }

    fn media<'m>(&mut self, all: impl IntoIterator<Item = &'m Media>) {
        for m in all {
            if m.adult && m.kind.is_book() == self.book {
                let names = [m.english.as_ref(), m.romaji.as_ref(), m.native.as_ref()];
                self.add(m.id, names, m.year, None);
            }
        }
    }
}

impl App {
    /// What to draw in place of AniList's covers: nothing with 18+ off.
    pub(super) fn cover_swaps(&self) -> Swaps {
        if self.adult_on() {
            self.covers.swaps.clone()
        } else {
            Swaps::default()
        }
    }

    /// Every tick: the covers still to be looked up, a few at a time.
    pub(super) fn covers_tick(&mut self) {
        #[cfg(test)]
        if !self.covers.on {
            return;
        }
        if !self.adult_on() {
            return;
        }
        for book in [false, true] {
            let kind = usize::from(book);
            if self.covers.looking[kind]
                || self.covers.later[kind].is_some_and(|t| Instant::now() < t)
            {
                continue;
            }
            let titles = self.covers_wanted(book);
            if titles.is_empty() {
                continue;
            }
            self.covers.looking[kind] = true;
            let http = self.http.clone();
            self.spawn(async move {
                let found = if book {
                    crate::covers::books(&http, &titles).await
                } else {
                    crate::covers::anime(&http, &titles).await
                };
                Msg::Covers { book, found }
            });
        }
    }

    /// The 18+ anime (or manga and novels) whose covers are to be looked
    /// up: the page's first, then the lists', then the library's.
    fn covers_wanted(&self, book: bool) -> Vec<Title> {
        let mut w = Wanted {
            covers: &self.covers,
            now: chrono::Utc::now().timestamp(),
            book,
            most: if book { BOOKS } else { ANIME },
            seen: HashSet::new(),
            titles: Vec::new(),
        };
        let on_page = match &self.page {
            Page::Anime(ap) => {
                let a = &ap.anime;
                let d = self.details(a.anilist_id);
                if !book && (a.adult || d.is_some_and(|d| d.is_adult())) {
                    let native = d.and_then(|d| d.native.as_ref());
                    let names = [a.english.as_ref(), a.romaji.as_ref(), native];
                    w.add(a.anilist_id, names, a.year, None);
                }
                d
            }
            Page::Manga(mp) => {
                w.media([&mp.media]);
                self.details(mp.media.id)
            }
            _ => None,
        };
        w.media(on_page.into_iter().flat_map(|d| &d.recommendations));
        if !book {
            for a in self.results.iter().filter(|a| a.adult) {
                let names = [a.english.as_ref(), a.romaji.as_ref(), None];
                w.add(a.anilist_id, names, a.year, None);
            }
        }
        w.media(&self.media_results);
        for (list, _) in self.discover.cache.values() {
            if let Loaded::Ready(list) = list {
                w.media(&list.items);
            }
        }
        for (week, _) in self.calendar.weeks.values() {
            if let Loaded::Ready(week) = week {
                w.media(week.iter().map(|a| &a.media));
            }
        }
        w.media(self.party.room.titles());
        if book {
            for s in self.manga.library.series.iter().filter(|s| s.is_adult()) {
                let native = s.details.as_ref().and_then(|d| d.native.as_ref());
                let names = [s.english.as_ref(), s.romaji.as_ref(), native];
                w.add(s.anilist_id, names, s.year, s.mangadex.as_ref());
            }
        } else {
            for s in self.library.series.iter().filter(|s| s.is_adult()) {
                let d = s.details.as_ref();
                let names = [
                    s.english.as_ref(),
                    s.romaji.as_ref(),
                    d.and_then(|d| d.native.as_ref()),
                ];
                w.add(s.anilist_id, names, s.year.or(d.and_then(|d| d.year)), None);
            }
        }
        w.titles
    }

    pub(super) fn handle_covers(&mut self, book: bool, found: Vec<Found>) {
        let covers = &mut self.covers;
        let kind = usize::from(book);
        covers.looking[kind] = false;
        // (Not one could be asked about: the site's down, or not let
        // through here. The others wait too.)
        covers.later[kind] =
            (found.iter().all(|(_, r)| r.is_err())).then(|| Instant::now() + RETRY);
        let at = chrono::Utc::now().timestamp();
        let mut changed = false;
        for (key, result) in found {
            match result {
                Ok(cover) => {
                    covers.failed.remove(&key);
                    covers.kept.insert(key, Kept { key, cover, at });
                    changed = true;
                }
                // (One known from before stays.)
                Err(_) => {
                    covers.failed.insert(key, Instant::now());
                }
            }
        }
        if changed {
            covers.found();
            covers.save();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use serde_json::json;

    use super::*;
    use crate::app::Waker;
    use crate::media::MediaKind;
    use crate::mock_http::{Resp, mock, reply};

    const HANIME: &str = "https://hanime.tv";
    const HANIME_DB: &str = "https://guest.freeanimehentai.net/api/v11/search_hvs";

    /// The sites asked, at a mock until dropped.
    struct Sites;

    impl Sites {
        fn at(server: &str) -> Self {
            drop(Sites);
            let mut bases = crate::sites::web::BASES.lock().unwrap();
            bases.push((HANIME, server.to_owned()));
            bases.push((HANIME_DB, format!("{server}/db")));
            *crate::mangadex::BASE.lock().unwrap() = Some(format!("{server}/md"));
            Sites
        }
    }

    impl Drop for Sites {
        fn drop(&mut self) {
            crate::sites::web::BASES
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .retain(|(real, _)| ![HANIME, HANIME_DB].contains(real));
            *(crate::mangadex::BASE.lock()).unwrap_or_else(std::sync::PoisonError::into_inner) =
                None;
        }
    }

    fn of_anilist(kind: &str, id: u64) -> String {
        format!("https://s4.anilist.co/file/anilistcdn/media/{kind}/cover/large/bx{id}-AbC.jpg")
    }

    fn create(rt: &tokio::runtime::Runtime, state: &Path) -> App {
        let waker = Waker::new(|| {}, |_| {});
        let mut app = App::create(rt.handle().clone(), state.to_owned(), waker);
        app.covers.on = true;
        app
    }

    /// Runs what's due until nothing's being looked up.
    fn settle(app: &mut App) {
        for _ in 0..500 {
            app.handle_messages();
            app.covers_tick();
            if app.covers.looking == [false, false] {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("still looking: {:?}", app.covers.looking);
    }

    /// 18+ titles' covers are found (an anime's, a manga's), drawn in place
    /// of AniList's with 18+ on, and kept; what isn't 18+ isn't asked
    /// about, nor is anything with 18+ off.
    #[test]
    fn adult_covers_are_uncensored() {
        let _net = crate::mock_http::mocked();
        let dir = tempfile::tempdir().unwrap();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let asked: Arc<Mutex<Vec<String>>> = Arc::default();
        let me: Arc<std::sync::OnceLock<String>> = Arc::default();
        let (log, at) = (asked.clone(), me.clone());
        let server = rt.block_on(mock(move |req| {
            log.lock().unwrap().push(req.target.clone());
            // (As MangaDex's pictures' server does.)
            if req.method == "HEAD" {
                return Resp::html(405, "");
            }
            let at = at.get().unwrap();
            let image = || Resp {
                status: 200,
                headers: vec![("Content-Type".into(), "image/png".into())],
                body: Vec::new(),
            };
            match req.target.split('?').next().unwrap() {
                "/db" => {
                    let video = |name: &str, file: &str| {
                        json!({"name": name, "slug": file, "search_titles": name,
                            "cover_url": format!("{at}/img/{file}.png")})
                    };
                    reply(200, json!([video("Plum Lantern 1", "plum"), video("Lamp Street 1", "lamp"),
                        video("Night Tide 1", "gone")]))
                }
                "/img/plum.png" | "/img/lamp.png" | "/md/covers/md-1/road.jpg.512.jpg" => image(),
                "/md/manga" => reply(200, json!({"result": "ok", "data": [{"id": "md-1",
                    "attributes": {"links": {"al": "30312"}}, "relationships": [
                        {"type": "cover_art", "attributes": {"volume": "1", "fileName": "road.jpg"}}]}]})),
                _ => reply(404, json!({"result": "error", "errors": [{"title": "Not found"}]})),
            }
        }));
        me.set(server.clone()).unwrap();
        let _sites = Sites::at(&server);

        let state = dir.path().join("state");
        let mut app = create(&rt, &state);
        // (Night Tide's is listed, but isn't there.)
        for (id, title, adult) in [
            (990_311, "Lamp Street", false),
            (990_312, "Plum Lantern", true),
            (990_313, "Night Tide", true),
        ] {
            let new = crate::library::NewSeries {
                anilist_id: id,
                english: Some(title.into()),
                cover: Some(of_anilist("anime", id)),
                adult,
                ..Default::default()
            };
            app.library.add(&new, &dir.path().join("Anime"));
        }
        for (id, title, adult) in [(30_311, "Ink Road", false), (30_312, "Silk Road", true)] {
            let media = Media {
                id,
                kind: MediaKind::Manga,
                english: Some(title.into()),
                cover: Some(of_anilist("manga", id)),
                adult,
                ..Default::default()
            };
            app.manga.library.add(&media, &dir.path().join("Manga"));
        }

        // 18+ off: nothing's asked, or changed.
        settle(&mut app);
        assert_eq!(asked.lock().unwrap().len(), 0);

        app.settings.adult = true;
        settle(&mut app);
        let plum = format!("{server}/img/plum.png");
        let road = format!("{server}/md/covers/md-1/road.jpg.512.jpg");
        let check = |app: &App, on: bool| {
            let swaps = app.cover_swaps();
            for (kind, id, full) in [
                ("anime", 990_311, None),
                ("anime", 990_312, Some(&plum)),
                ("anime", 990_313, None),
                ("manga", 30_311, None),
                ("manga", 30_312, Some(&road)),
            ] {
                let own = of_anilist(kind, id);
                let want = full.filter(|_| on).unwrap_or(&own);
                assert_eq!(swaps.of(&own), want, "{kind} {id}, 18+ {on}");
            }
        };
        check(&app, true);
        let titles = asked.lock().unwrap().join(" ");
        assert!(
            !titles.contains("lamp") && !titles.contains("Ink"),
            "{titles}"
        );
        // The library keeps AniList's.
        let kept = app.library.find(990_312).unwrap().cover.clone();
        assert_eq!(kept, Some(of_anilist("anime", 990_312)));

        app.settings.adult = false;
        check(&app, false);

        // Kept for the next time the app's opened: not asked again.
        drop(app);
        asked.lock().unwrap().clear();
        let mut app = create(&rt, &state);
        app.settings.adult = true;
        check(&app, true);
        settle(&mut app);
        assert_eq!(asked.lock().unwrap().len(), 0);
    }

    /// A site that can't be reached: AniList's covers stay, and it's left
    /// alone for a while.
    #[test]
    fn a_site_thats_down_is_asked_later() {
        let _net = crate::mock_http::mocked();
        let dir = tempfile::tempdir().unwrap();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let asked: Arc<Mutex<usize>> = Arc::default();
        let log = asked.clone();
        let server = rt.block_on(mock(move |_| {
            *log.lock().unwrap() += 1;
            Resp::html(500, "down")
        }));
        let _sites = Sites::at(&server);
        let mut app = create(&rt, &dir.path().join("state"));
        app.settings.adult = true;
        let new = crate::library::NewSeries {
            anilist_id: 990_312,
            english: Some("Plum Lantern".into()),
            cover: Some(of_anilist("anime", 990_312)),
            adult: true,
            ..Default::default()
        };
        app.library.add(&new, &dir.path().join("Anime"));
        settle(&mut app);
        let own = of_anilist("anime", 990_312);
        assert_eq!(app.cover_swaps().of(&own), own);
        let times = *asked.lock().unwrap();
        assert!(times > 0);
        settle(&mut app);
        assert_eq!(*asked.lock().unwrap(), times);
        assert!(app.covers.kept.is_empty(), "not taken to have none");
    }
}
