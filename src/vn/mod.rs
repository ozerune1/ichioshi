//! Visual novels: what they are (VNDB), where you have them (Steam, GOG),
//! the library of them, and playing them (a GOG or Steam game downloaded
//! and run by Ichioshi itself; a Steam game through Steam too), and a GOG
//! game's saves kept in step with GOG's cloud storage.

pub mod gog;
pub mod keyvalues;
pub mod library;
pub mod locale_remulator;
pub mod ludusavi;
pub mod phone_runtime;
pub mod play;
pub mod protobuf;
pub mod runners;
pub mod saves;
pub mod steam;
pub mod steam_cm;
pub mod steam_depot;
#[cfg(test)]
pub(crate) mod steam_fake;
pub mod vndb;
pub mod windows_locale;

pub use library::VnLibrary;
