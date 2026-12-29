//! The manga library: `manga-library.json` in the state folder, and a
//! folder each under the manga folder. Always on this device (never on
//! your servers).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::browse::Media;
use crate::library::Details;

/// A manga in the library.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MangaSeries {
    pub anilist_id: u64,
    pub english: Option<String>,
    pub romaji: Option<String>,
    /// Its chapters go here.
    pub folder: PathBuf,
    /// When it was added (Unix time).
    pub added: i64,
    pub cover: Option<String>,
    /// MANGA or ONE_SHOT.
    pub format: Option<String>,
    /// Where it's from ("JP", "KR": manhwa, "CN": manhua).
    pub country: Option<String>,
    pub year: Option<i32>,
    pub chapters: Option<u32>,
    pub volumes: Option<u32>,
    pub adult: bool,
    /// AniList's details, once fetched.
    pub details: Option<Details>,
    /// Its MangaDex ID, once found.
    pub mangadex: Option<String>,
    /// How far each chapter's read (by its number).
    pub read: BTreeMap<String, ReadMark>,
    /// Chapters (by key) and volumes ("v3") marked read (true) or not
    /// (false) by hand: over what's been read here and your lists.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub marks: BTreeMap<String, bool>,
    /// How it's read here, once chosen (else as its kind is: manhwa down
    /// the page, manga right to left).
    pub mode: Option<ReadMode>,
    pub rtl: Option<bool>,
}

/// How far a chapter's read.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReadMark {
    /// The page reached (from 0), of how many.
    pub page: u32,
    pub pages: u32,
    /// Read to its end.
    pub done: bool,
    /// When (Unix time).
    pub at: i64,
    /// A novel's: how far down its part (`page`) it was left, 0–1.
    #[serde(skip_serializing_if = "is_zero")]
    pub spot: f32,
}

fn is_zero(x: &f32) -> bool {
    *x == 0.0
}

/// How pages are shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReadMode {
    /// A page at a time.
    #[default]
    Single,
    /// Two side by side, as a printed book opens.
    Double,
    /// Down the page, one after another (webtoons).
    Vertical,
}

impl ReadMode {
    pub const ALL: [ReadMode; 3] = [ReadMode::Single, ReadMode::Double, ReadMode::Vertical];

    pub fn name(self) -> &'static str {
        match self {
            ReadMode::Single => "One page",
            ReadMode::Double => "Two pages",
            ReadMode::Vertical => "Down the page",
        }
    }
}

impl MangaSeries {
    pub fn title(&self) -> &str {
        self.english
            .as_deref()
            .or(self.romaji.as_deref())
            .unwrap_or("Untitled")
    }

    /// Whether it's 18+: marked as one, or one by AniList's genres.
    pub fn is_adult(&self) -> bool {
        self.adult || self.details.as_ref().is_some_and(Details::is_adult)
    }

    /// How many chapters it has, as far as anyone knows.
    pub fn chapter_count(&self) -> Option<u32> {
        self.chapters
            .or_else(|| self.details.as_ref().and_then(|d| d.chapters))
    }

    /// How it's read: as chosen, else manhwa and manhua down the page and
    /// left to right, manga a page at a time right to left.
    pub fn reading(&self) -> (ReadMode, bool) {
        let scrolls = matches!(self.country.as_deref(), Some("KR" | "CN" | "TW"));
        let mode = self.mode.unwrap_or(if scrolls {
            ReadMode::Vertical
        } else {
            ReadMode::Single
        });
        (mode, self.rtl.unwrap_or(!scrolls))
    }

    /// What it is: a manga, a manhwa, a manhua, a one-shot (from its format
    /// and where it's from).
    pub fn kind_name(&self) -> &'static str {
        kind_name(self.format.as_deref(), self.country.as_deref())
    }

    /// Manga, or a novel (its format says).
    pub fn kind(&self) -> crate::media::MediaKind {
        crate::media::MediaKind::of_anilist("MANGA", self.format.as_deref())
    }
}

/// What a manga is called by its format and where it's from.
pub fn kind_name(format: Option<&str>, country: Option<&str>) -> &'static str {
    match (format, country) {
        (Some("ONE_SHOT"), _) => "One-shot",
        (Some("DOUJINSHI"), _) => "Doujinshi",
        (Some("NOVEL"), Some("KR" | "CN" | "TW")) => "Web novel",
        (Some("NOVEL"), _) => "Light novel",
        (_, Some("KR")) => "Manhwa",
        (_, Some("CN" | "TW")) => "Manhua",
        _ => "Manga",
    }
}

#[derive(Default, Serialize, Deserialize)]
struct Saved {
    series: Vec<MangaSeries>,
}

pub struct MangaLibrary {
    path: PathBuf,
    pub series: Vec<MangaSeries>,
}

impl MangaLibrary {
    /// Load from `path`; a missing or unreadable file is an empty library.
    pub fn load(path: PathBuf) -> Self {
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        let series = if text.trim().is_empty() {
            Vec::new()
        } else {
            match serde_json::from_str::<Saved>(&text) {
                Ok(saved) => saved.series,
                Err(e) => {
                    tracing::warn!("ignoring unreadable {}: {e}", path.display());
                    Vec::new()
                }
            }
        };
        Self { path, series }
    }

    fn save(&self) -> Result<()> {
        crate::fsutil::write_private(
            &self.path,
            &serde_json::to_vec_pretty(&Saved {
                series: self.series.clone(),
            })?,
        )
    }

    pub fn save_or_warn(&self) {
        if let Err(e) = self.save() {
            tracing::warn!("couldn't save {}: {e:#}", self.path.display());
        }
    }

    pub fn find(&self, anilist_id: u64) -> Option<&MangaSeries> {
        self.series.iter().find(|s| s.anilist_id == anilist_id)
    }

    pub fn find_mut(&mut self, anilist_id: u64) -> Option<&mut MangaSeries> {
        self.series.iter_mut().find(|s| s.anilist_id == anilist_id)
    }

    /// Add a manga as AniList lists it (or fill in what wasn't known about
    /// one that's there), with a folder under `root`; and save.
    pub fn add(&mut self, m: &Media, root: &Path) -> &mut MangaSeries {
        if let Some(i) = self.series.iter().position(|s| s.anilist_id == m.id) {
            let s = &mut self.series[i];
            s.cover = s.cover.take().or(m.cover.clone());
            s.format = s.format.take().or(m.format.clone());
            s.country = s.country.take().or(m.country.clone());
            s.year = s.year.or(m.year);
            s.chapters = m.chapters.or(s.chapters);
            s.volumes = m.volumes.or(s.volumes);
            s.adult |= m.adult;
            self.save_or_warn();
            return &mut self.series[i];
        }
        let title = m
            .english
            .as_deref()
            .or(m.romaji.as_deref())
            .unwrap_or("Untitled");
        let folder = crate::library::series_folder(root, title, m.year, m.id, |p| {
            self.series.iter().any(|s| s.folder == p)
        });
        self.series.push(MangaSeries {
            anilist_id: m.id,
            english: m.english.clone(),
            romaji: m.romaji.clone(),
            folder,
            added: chrono::Utc::now().timestamp(),
            cover: m.cover.clone(),
            format: m.format.clone(),
            country: m.country.clone(),
            year: m.year,
            chapters: m.chapters,
            volumes: m.volumes,
            adult: m.adult,
            ..Default::default()
        });
        self.save_or_warn();
        self.series.last_mut().expect("just pushed")
    }

    /// Take a manga out (its folder stays unless the caller deletes it).
    pub fn remove(&mut self, anilist_id: u64) -> Option<MangaSeries> {
        let i = self
            .series
            .iter()
            .position(|s| s.anilist_id == anilist_id)?;
        let s = self.series.remove(i);
        self.save_or_warn();
        Some(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::MediaKind;

    fn manga(id: u64, title: &str) -> Media {
        Media {
            id,
            kind: MediaKind::Manga,
            english: Some(title.into()),
            format: Some("MANGA".into()),
            country: Some("KR".into()),
            chapters: Some(120),
            year: Some(2019),
            ..Default::default()
        }
    }

    #[test]
    fn adds_saves_and_names_folders() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("manga-library.json");
        let root = dir.path().join("Manga");
        let mut lib = MangaLibrary::load(file.clone());
        assert!(lib.series.is_empty());
        let folder = lib.add(&manga(1, "Ink Road: Again?"), &root).folder.clone();
        // Named so phones and Windows can make it.
        let name = folder.file_name().unwrap().to_str().unwrap().to_owned();
        if crate::fsutil::NAMES_NEED_CARE {
            assert_eq!(name, "Ink Road - Again_");
        } else {
            assert_eq!(name, "Ink Road: Again?");
        }
        // Another of the same name: its year.
        let other = lib.add(&manga(2, "Ink Road: Again?"), &root).folder.clone();
        assert!(other.ends_with(format!("{name} (2019)")));
        // Added again: one, filled in.
        let mut more = manga(1, "Ink Road: Again?");
        more.volumes = Some(14);
        lib.add(&more, &root);
        assert_eq!(lib.series.len(), 2);

        let back = MangaLibrary::load(file);
        let s = back.find(1).unwrap();
        assert_eq!(
            (s.chapters, s.volumes, s.kind_name()),
            (Some(120), Some(14), "Manhwa")
        );
        assert_eq!(s.title(), "Ink Road: Again?");

        let mut lib = back;
        assert!(lib.remove(2).is_some());
        assert!(lib.find(2).is_none());
    }

    #[test]
    fn names_what_manga_are() {
        assert_eq!(kind_name(Some("MANGA"), Some("JP")), "Manga");
        assert_eq!(kind_name(Some("MANGA"), Some("CN")), "Manhua");
        assert_eq!(kind_name(Some("ONE_SHOT"), Some("KR")), "One-shot");
        assert_eq!(kind_name(None, None), "Manga");
    }
}
