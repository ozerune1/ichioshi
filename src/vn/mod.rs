//! Visual novels: what they are (VNDB), where you have them (Steam, GOG),
//! the library of them, and playing them (a GOG game downloaded and run by
//! Ichioshi itself; a Steam game through Steam; on a Steam Deck, one
//! Ichioshi downloaded added to Steam's library too), and a GOG game's
//! saves kept in step with GOG's cloud storage.

pub mod drive_saves;
pub mod filehosts;
pub mod free_sites;
pub mod gog;
pub mod install;
pub mod itch;
pub mod jast;
pub mod library;
pub mod locale_remulator;
pub mod ludusavi;
pub mod patchmoe;
pub mod phone_runtime;
pub mod play;
pub mod prices;
pub mod runners;
pub mod saves;
pub mod shop;
pub mod steam;
pub mod steam_layout;
pub mod steam_shortcuts;
pub mod vndb;
pub mod windows_locale;

pub use library::VnLibrary;
