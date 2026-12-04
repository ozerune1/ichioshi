//! The kinds of media the app is for: anime, manga, novels (light novels,
//! web novels) and visual novels. Library, Discover and Search show one
//! kind at a time; Downloads and Settings are everyone's. Novels are
//! AniList's manga of the novel format: on the same lists, kept in the
//! same library as manga (each kind its own view of it). Visual novels are
//! VNDB's, not AniList's: their own library, list and pages.

use serde::{Deserialize, Serialize};

#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum MediaKind {
    #[default]
    Anime,
    Manga,
    Novel,
    #[serde(rename = "vn")]
    VisualNovel,
}

impl MediaKind {
    pub const ALL: [MediaKind; 4] = [
        MediaKind::Anime,
        MediaKind::Manga,
        MediaKind::Novel,
        MediaKind::VisualNovel,
    ];

    /// "Anime", "Manga", "Novels".
    pub fn name(self) -> &'static str {
        match self {
            MediaKind::Anime => "Anime",
            MediaKind::Manga => "Manga",
            MediaKind::Novel => "Novels",
            MediaKind::VisualNovel => "Visual novels",
        }
    }

    /// As the sidebar's switch says it ("VNs").
    pub fn short_name(self) -> &'static str {
        match self {
            MediaKind::VisualNovel => "VNs",
            k => k.name(),
        }
    }

    /// Lowercase, for files and the phone's views ("anime").
    pub fn key(self) -> &'static str {
        match self {
            MediaKind::Anime => "anime",
            MediaKind::Manga => "manga",
            MediaKind::Novel => "novel",
            MediaKind::VisualNovel => "vn",
        }
    }

    /// Read rather than watched (manga and novels: chapters, volumes, the
    /// manga library and reader).
    pub fn is_book(self) -> bool {
        matches!(self, MediaKind::Manga | MediaKind::Novel)
    }

    /// The kind whose lists (AniList's, MyAnimeList's) it's on: novels are
    /// on the manga lists.
    pub fn lists(self) -> MediaKind {
        match self {
            MediaKind::Novel => MediaKind::Manga,
            k => k,
        }
    }

    /// The kind an AniList entry of a type and format is.
    pub fn of_anilist(kind: &str, format: Option<&str>) -> MediaKind {
        match (kind, format) {
            ("MANGA", Some("NOVEL")) => MediaKind::Novel,
            ("MANGA", _) => MediaKind::Manga,
            _ => MediaKind::Anime,
        }
    }

    /// AniList's type (visual novels aren't on AniList: never asked).
    pub fn anilist_type(self) -> &'static str {
        match self {
            MediaKind::Anime => "ANIME",
            MediaKind::Manga | MediaKind::Novel | MediaKind::VisualNovel => "MANGA",
        }
    }

    /// AniList's formats of its type that are another kind: its novels
    /// are novels, a kind of their own.
    pub fn not_formats(self) -> &'static [&'static str] {
        match self {
            MediaKind::Anime | MediaKind::Novel | MediaKind::VisualNovel => &[],
            MediaKind::Manga => &["NOVEL"],
        }
    }

    /// AniList's formats of its type that are this kind, when only some
    /// are (novels: its novel format).
    pub fn only_formats(self) -> &'static [&'static str] {
        match self {
            MediaKind::Novel => &["NOVEL"],
            _ => &[],
        }
    }

    /// What it comes in, for counts ("12 eps", "120 ch").
    pub fn unit_short(self) -> &'static str {
        match self {
            MediaKind::Anime => "eps",
            MediaKind::Manga | MediaKind::Novel => "ch",
            MediaKind::VisualNovel => "h",
        }
    }

    /// Whether it airs by season.
    pub fn airs(self) -> bool {
        self == MediaKind::Anime
    }

    /// Whether its library has a calendar, a week of what comes out:
    /// anime's episodes airing (AniList's schedule), manga's chapters put
    /// up (MangaDex's), visual novels' releases (VNDB's). Novels have none:
    /// nothing the app reads dates their chapters or volumes (Novel
    /// Phoenix says only "3 days ago").
    pub fn has_calendar(self) -> bool {
        matches!(
            self,
            MediaKind::Anime | MediaKind::Manga | MediaKind::VisualNovel
        )
    }

    /// Its page on AniList (a novel's is among its manga).
    pub fn anilist_url(self, id: u64) -> String {
        format!("https://anilist.co/{}/{id}", self.lists().key())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_read_and_write_by_name() {
        assert_eq!(
            serde_json::to_string(&MediaKind::Manga).unwrap(),
            "\"manga\""
        );
        let k: MediaKind = serde_json::from_str("\"anime\"").unwrap();
        assert_eq!(k, MediaKind::Anime);
        assert_eq!(
            MediaKind::Manga.anilist_url(30013),
            "https://anilist.co/manga/30013"
        );
        assert_eq!(MediaKind::Manga.not_formats(), ["NOVEL"]);
        // Novels: AniList's manga of the novel format, on the manga lists.
        assert_eq!(MediaKind::Novel.anilist_type(), "MANGA");
        assert_eq!(MediaKind::Novel.only_formats(), ["NOVEL"]);
        assert_eq!(MediaKind::Novel.lists(), MediaKind::Manga);
        assert_eq!(
            MediaKind::Novel.anilist_url(7),
            "https://anilist.co/manga/7"
        );
        assert_eq!(
            MediaKind::of_anilist("MANGA", Some("NOVEL")),
            MediaKind::Novel
        );
        assert!(MediaKind::Novel.is_book() && !MediaKind::Anime.is_book());
        // Visual novels: VNDB's.
        assert!(!MediaKind::VisualNovel.is_book());
        assert_eq!(
            serde_json::to_string(&MediaKind::VisualNovel).unwrap(),
            "\"vn\""
        );
        assert_eq!(MediaKind::VisualNovel.short_name(), "VNs");
        // Calendars: all but novels' (nothing dates their chapters).
        assert!(MediaKind::Anime.has_calendar() && MediaKind::Manga.has_calendar());
        assert!(MediaKind::VisualNovel.has_calendar() && !MediaKind::Novel.has_calendar());
    }
}
