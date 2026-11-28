//! Manga in the app: their library (apart from anime's), their pages
//! (AniList's details, your lists, what AniList's users recommend), and
//! adding and removing them.

use std::path::{Path, PathBuf};

use super::{App, Origin, Page};
use crate::browse::Media;
use crate::manga::{MangaLibrary, MangaSeries};
use crate::media::MediaKind;

pub(super) struct MangaState {
    pub(super) library: MangaLibrary,
}

impl MangaState {
    pub(super) fn load(state_dir: &Path) -> Self {
        Self {
            library: MangaLibrary::load(state_dir.join("manga-library.json")),
        }
    }
}

/// A manga's page.
#[derive(Clone, Debug)]
pub(super) struct MangaPage {
    /// As AniList listed it (or the library has it).
    pub(super) media: Media,
    pub(super) origin: Origin,
    /// The manga page it was opened from (a recommendation): Back goes
    /// there.
    pub(super) back: Option<Box<MangaPage>>,
}

#[derive(Clone, Debug)]
pub(super) enum MangaAction {
    /// A manga in the library: its page.
    OpenSaved(u64),
    /// One the manga page shown recommends: its page, Back coming back.
    Recommended(Box<Media>),
    /// The page's manga, into the library.
    Add,
    /// Out of the library.
    Remove(u64),
}

/// The manga folder's default: Documents/Manga (a phone says where).
pub(super) fn default_manga_dir() -> PathBuf {
    if cfg!(test) {
        return std::env::temp_dir().join("ichioshi-test-manga");
    }
    if let Some(dir) = std::env::var_os("ICHIOSHI_MANGA_DIR") {
        return PathBuf::from(dir);
    }
    dirs::document_dir()
        .or_else(|| dirs::home_dir().map(|h| h.join("Documents")))
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Manga")
}

/// A manga in the library, as AniList would list it.
pub(super) fn media_of(s: &MangaSeries) -> Media {
    let d = s.details.as_ref();
    Media {
        id: s.anilist_id,
        kind: MediaKind::Manga,
        id_mal: d.and_then(|d| d.id_mal),
        english: s.english.clone(),
        romaji: s.romaji.clone(),
        native: d.and_then(|d| d.native.clone()),
        cover: s.cover.clone().or(d.and_then(|d| d.cover.clone())),
        banner: d.and_then(|d| d.banner.clone()),
        format: s.format.clone().or(d.and_then(|d| d.format.clone())),
        chapters: s.chapter_count(),
        volumes: s.volumes.or(d.and_then(|d| d.volumes)),
        country: s.country.clone().or(d.and_then(|d| d.country.clone())),
        status: d.and_then(|d| d.status.clone()),
        year: s.year.or(d.and_then(|d| d.year)),
        score: d.and_then(|d| d.score),
        genres: d.map(|d| d.genres.clone()).unwrap_or_default(),
        adult: s.adult,
        ..Default::default()
    }
}

/// A manga's facts on its page: its score, what it is, how far it's got,
/// its chapters and volumes, its year.
pub(super) fn facts(m: &Media, d: Option<&crate::library::Details>) -> String {
    let mut facts = Vec::new();
    if let Some(score) = m.score.or(d.and_then(|d| d.score)) {
        facts.push(format!("★ {score}%"));
    }
    let format = m.format.clone().or(d.and_then(|d| d.format.clone()));
    let country = m.country.clone().or(d.and_then(|d| d.country.clone()));
    facts.push(crate::manga::library::kind_name(format.as_deref(), country.as_deref()).to_owned());
    if let Some(status) = m.status.clone().or(d.and_then(|d| d.status.clone())) {
        facts.push(
            match status.as_str() {
                "FINISHED" => "Finished",
                "RELEASING" => "Releasing",
                "NOT_YET_RELEASED" => "Not out yet",
                "CANCELLED" => "Cancelled",
                "HIATUS" => "On hiatus",
                other => other,
            }
            .to_owned(),
        );
    }
    let chapters = m.chapters.or(d.and_then(|d| d.chapters));
    let volumes = m.volumes.or(d.and_then(|d| d.volumes));
    match (chapters, volumes) {
        (Some(c), Some(v)) => facts.push(format!("{c} chapters in {v} volumes")),
        (Some(c), None) => facts.push(format!("{c} chapters")),
        (None, Some(v)) => facts.push(format!("{v} volumes")),
        (None, None) => {}
    }
    if let Some(year) = m.year.or(d.and_then(|d| d.year)) {
        facts.push(year.to_string());
    }
    facts.join("   ·   ")
}

impl App {
    pub(super) fn manga_action(&mut self, action: MangaAction) {
        match action {
            MangaAction::OpenSaved(id) => {
                if let Some(s) = self.manga.library.find(id) {
                    let media = media_of(s);
                    self.open_manga(media, Origin::Library);
                }
            }
            MangaAction::Recommended(media) => {
                let back = match std::mem::replace(&mut self.page, Page::Home) {
                    Page::Manga(mp) => Some(Box::new(mp)),
                    other => {
                        self.page = other;
                        None
                    }
                };
                let origin = back.as_ref().map_or(Origin::Discover, |b| b.origin);
                self.page = Page::Manga(MangaPage {
                    media: *media,
                    origin,
                    back,
                });
            }
            MangaAction::Add => {
                let Page::Manga(mp) = &self.page else { return };
                let mut media = mp.media.clone();
                // What AniList's details add (chapters it didn't list).
                if let Some(d) = self.details(media.id) {
                    media.chapters = media.chapters.or(d.chapters);
                    media.volumes = media.volumes.or(d.volumes);
                    media.country = media.country.or(d.country.clone());
                }
                let root = self.settings.manga_dir.clone();
                let details = self.pages.details.remove(&media.id);
                let s = self.manga.library.add(&media, &root);
                if s.details.is_none() {
                    s.details = details;
                }
                let title = s.title().to_owned();
                self.manga.library.save_or_warn();
                self.set_info(format!("{title} is in your manga library"));
            }
            MangaAction::Remove(id) => {
                if let Some(s) = self.manga.library.remove(id) {
                    // Its details stay for its page.
                    if let Some(d) = s.details.clone() {
                        self.pages.details.insert(id, d);
                    }
                    self.set_info(format!("{} is out of your manga library", s.title()));
                }
            }
        }
    }

    /// A manga's page (where it was opened from, for Back).
    pub(super) fn open_manga(&mut self, media: Media, origin: Origin) {
        self.cancel_listing();
        // The library's copy knows more (its details).
        let media = match self.manga.library.find(media.id) {
            Some(s) => Media {
                score: media.score.or(s.details.as_ref().and_then(|d| d.score)),
                ..media_of(s)
            },
            None => media,
        };
        self.page = Page::Manga(MangaPage {
            media,
            origin,
            back: None,
        });
    }

    /// Back from a manga's page: the manga it was opened from, else where.
    pub(super) fn manga_back(&mut self) {
        let Page::Manga(mp) = std::mem::replace(&mut self.page, Page::Home) else {
            return;
        };
        self.page = match (mp.back, mp.origin) {
            (Some(b), _) => Page::Manga(*b),
            (None, Origin::Discover | Origin::Calendar) => Page::Discover,
            (None, Origin::Results) => Page::Results,
            (None, Origin::Library) => Page::Home,
        };
    }

    /// Whether an AniList ID is a manga's (in the manga library, or its
    /// page open).
    pub(super) fn manga_known(&self, id: u64) -> bool {
        self.manga.library.find(id).is_some()
            || matches!(&self.page, Page::Manga(mp) if mp.media.id == id)
    }

    /// How many chapters a manga has, if anyone knows.
    pub(super) fn chapter_count(&self, id: u64) -> Option<u32> {
        let shown = match &self.page {
            Page::Manga(mp) if mp.media.id == id => mp.media.chapters,
            _ => None,
        };
        self.manga
            .library
            .find(id)
            .and_then(MangaSeries::chapter_count)
            .or_else(|| self.pages.details.get(&id).and_then(|d| d.chapters))
            .or(shown)
    }

    /// Whether manga lists are wanted: manga shown, or some in the library.
    pub(super) fn wants_manga_lists(&self) -> bool {
        self.kind() == MediaKind::Manga || !self.manga.library.series.is_empty()
    }
}
