//! The kinds of media the app is for: anime, and manga (novels and visual
//! novels to come). Library, Discover and Search show one kind at a time;
//! Downloads and Settings are everyone's.

use serde::{Deserialize, Serialize};

#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum MediaKind {
    #[default]
    Anime,
    Manga,
}

impl MediaKind {
    pub const ALL: [MediaKind; 2] = [MediaKind::Anime, MediaKind::Manga];

    /// "Anime", "Manga".
    pub fn name(self) -> &'static str {
        match self {
            MediaKind::Anime => "Anime",
            MediaKind::Manga => "Manga",
        }
    }

    /// Lowercase, for files and the phone's views ("anime").
    pub fn key(self) -> &'static str {
        match self {
            MediaKind::Anime => "anime",
            MediaKind::Manga => "manga",
        }
    }

    /// AniList's type: both are on AniList (as later kinds may not be).
    pub fn anilist_type(self) -> &'static str {
        match self {
            MediaKind::Anime => "ANIME",
            MediaKind::Manga => "MANGA",
        }
    }

    /// AniList's formats of its type that are another kind: its novels
    /// are novels, to have a kind of their own.
    pub fn not_formats(self) -> &'static [&'static str] {
        match self {
            MediaKind::Anime => &[],
            MediaKind::Manga => &["NOVEL"],
        }
    }

    /// What it comes in, for counts ("12 eps", "120 ch").
    pub fn unit_short(self) -> &'static str {
        match self {
            MediaKind::Anime => "eps",
            MediaKind::Manga => "ch",
        }
    }

    /// Whether it airs by season (with a calendar of what's airing).
    pub fn airs(self) -> bool {
        self == MediaKind::Anime
    }

    /// Its page on AniList.
    pub fn anilist_url(self, id: u64) -> String {
        format!("https://anilist.co/{}/{id}", self.key())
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
    }
}
