//! How the phone's runtime runs a Windows game: the Proton build, the
//! graphics driver, DXVK, the screen's size and full screen (Windows'
//! locale: see windows_locale). Each is automatic unless picked: in Settings
//! for all games, and on a game's page for it (Settings' choice otherwise).

use serde::{Deserialize, Serialize};

use super::windows_locale::Locale;

/// What's picked (none: automatic, or Settings' choice for a game).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    /// GameNative's Proton build (one of [`PROTONS`]).
    pub proton: Option<String>,
    /// The graphics driver (one of [`DRIVERS`]; "system": the phone's own).
    pub driver: Option<String>,
    /// DXVK's version (one of [`DXVKS`]).
    pub dxvk: Option<String>,
    /// Wine's desktop's size (one of [`RESOLUTIONS`]).
    pub resolution: Option<String>,
    /// A game opening in a window sent Alt+Enter (full screen).
    pub fullscreen: Option<bool>,
    /// 0.5.28's "Windows' language": read, and moved into the locale (see
    /// take_old_language).
    #[serde(skip_serializing)]
    pub language: Option<Language>,
}

/// 0.5.28's "Windows' language" for a game.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    /// English (the language GOG's files are in).
    English,
    /// English, with the code page of the visual novel's own language (a
    /// Japanese game's text that comes out garbled otherwise).
    Text,
    /// The visual novel's own language.
    Original,
}

pub const PROTONS: &[(&str, &str)] = &[
    ("proton-11.0-3", "Proton 11.0-3"),
    ("proton-11.0-2", "Proton 11.0-2"),
    ("proton-11.0-1", "Proton 11.0-1"),
    ("proton-10.0-4", "Proton 10.0-4"),
    ("proton-9.0", "Proton 9.0"),
];

pub const DRIVERS: &[(&str, &str)] = &[
    ("system", "System driver"),
    ("Turnip Gen8 V30", "Turnip Gen8 V30"),
    ("Turnip Adreno Driver T26 (@Mr_Purple_666)", "Turnip T26"),
    ("Rutabaga-26.10.10", "Turnip Rutabaga 26.10.10"),
    ("Turnip v26.2.0 R4", "Turnip v26.2.0 R4"),
    ("Turnip v26.1.0 A12 Fix", "Turnip v26.1.0 A12 Fix"),
];

pub const DXVKS: &[(&str, &str)] = &[
    ("async-1.10.3", "DXVK 1.10.3 (async)"),
    ("1.10.3", "DXVK 1.10.3"),
    ("1.11.1-sarek", "DXVK 1.11.1 (Sarek)"),
    ("2.4.1", "DXVK 2.4.1"),
    ("2.4.1-gplasync", "DXVK 2.4.1 (GPL async)"),
    ("2.6.1-gplasync", "DXVK 2.6.1 (GPL async)"),
    ("2.7.1", "DXVK 2.7.1"),
];

pub const RESOLUTIONS: &[(&str, &str)] = &[
    ("native", "The phone's resolution"),
    ("1080", "1080p"),
    ("720", "720p"),
];

impl Options {
    /// These, each one not picked taken from `base` (a game's, over
    /// Settings').
    pub fn over(&self, base: &Options) -> Options {
        Options {
            proton: self.proton.clone().or_else(|| base.proton.clone()),
            driver: self.driver.clone().or_else(|| base.driver.clone()),
            dxvk: self.dxvk.clone().or_else(|| base.dxvk.clone()),
            resolution: self.resolution.clone().or_else(|| base.resolution.clone()),
            fullscreen: self.fullscreen.or(base.fullscreen),
            language: None,
        }
    }

    /// 0.5.28's language picked, as a locale (and gone from here).
    pub fn take_old_language(&mut self) -> Option<Locale> {
        let (system, display) = match self.language.take()? {
            Language::English => ("en", "en"),
            Language::Text => ("vn", "en"),
            Language::Original => ("vn", "vn"),
        };
        Some(Locale {
            system: Some(system.into()),
            display: Some(display.into()),
        })
    }
}

/// A list's name for a choice ("proton-9.0" → "Proton 9.0").
pub fn name_of(list: &[(&str, &str)], id: &str) -> String {
    list.iter()
        .find(|(i, _)| *i == id)
        .map_or(id.to_owned(), |(_, n)| (*n).to_owned())
}

/// What a choice not picked is: its default's name.
pub fn automatic_name(what: &str) -> &'static str {
    match what {
        "proton" => "Proton 11.0-3",
        "driver" | "dxvk" => "based on the phone's GPU",
        "resolution" => "the phone's resolution",
        "fullscreen" => "on",
        _ => "English",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_games_picks_over_settings_over_automatic() {
        let settings = Options {
            proton: Some("proton-9.0".into()),
            driver: Some("system".into()),
            fullscreen: Some(false),
            ..Default::default()
        };
        let game = Options {
            proton: Some("proton-10.0-4".into()),
            ..Default::default()
        };
        let o = game.over(&settings);
        assert_eq!(o.proton.as_deref(), Some("proton-10.0-4"));
        assert_eq!(o.driver.as_deref(), Some("system"));
        assert_eq!(o.dxvk, None);
        assert_eq!(o.fullscreen, Some(false));
        assert_eq!(name_of(PROTONS, "proton-9.0"), "Proton 9.0");
        assert_eq!(name_of(DXVKS, "9.9"), "9.9");
    }

    /// 0.5.28's language, kept as a locale; not written again.
    #[test]
    fn the_old_language_moved() {
        let mut o: Options =
            serde_json::from_str(r#"{"proton":"proton-9.0","language":"text"}"#).unwrap();
        assert_eq!(
            o.take_old_language(),
            Some(Locale {
                system: Some("vn".into()),
                display: Some("en".into())
            })
        );
        assert_eq!(o.take_old_language(), None);
        assert!(!serde_json::to_string(&o).unwrap().contains("language"));
    }
}
