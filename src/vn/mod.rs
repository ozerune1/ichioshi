//! Visual novels: what they are (VNDB), where you have them (Steam, GOG),
//! the library of them, and playing them (a GOG game downloaded and run by
//! Ichioshi itself; a Steam game through Steam).

pub mod gog;
pub mod library;
pub mod play;
pub mod steam;
pub mod vndb;

pub use library::VnLibrary;
