//! Manga: their own library (a file, and a folder each under the manga
//! folder), kept apart from anime's, which Sonarr, Jellyfin and the player
//! are built around.

pub mod epub;
pub mod files;
pub mod gutenberg;
pub mod jobs;
pub mod kakuyomu;
pub mod library;
pub mod online;
pub mod pages;
pub mod standard_ebooks;
pub mod volumes;
pub mod webnovel;

pub use library::{MangaLibrary, MangaSeries, ReadMark, ReadMode};
