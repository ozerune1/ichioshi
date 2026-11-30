//! How the phone's runtime runs a Windows game: the Proton build, the
//! graphics driver, DXVK, the screen's size, full screen and Windows'
//! language. Each is automatic unless picked: in Settings for all games, and
//! on a game's page for it (Settings' choice otherwise).

use serde::{Deserialize, Serialize};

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
    pub language: Option<Language>,
}

/// Windows' language (and code page) for a game.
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
    ("system", "The phone's own"),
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
    ("native", "The phone's own"),
    ("1080", "1080p"),
    ("720", "720p"),
];

pub const LANGUAGES: &[(Language, &str)] = &[
    (Language::English, "English"),
    (
        Language::Text,
        "English, with the visual novel's text encoding",
    ),
    (Language::Original, "The visual novel's own language"),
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
            language: self.language.or(base.language),
        }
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
        "driver" | "dxvk" => "by the phone's GPU",
        "resolution" => "the phone's own",
        "fullscreen" => "on",
        _ => "English",
    }
}

/// The locale Wine's given (see the phone's GameActivity): one name, or
/// LC_CTYPE's (Windows' code page) and LC_MESSAGES' (its language).
pub fn locale(language: Option<Language>, olang: Option<&str>) -> String {
    let english = wine_locale(Some("en"));
    match language.unwrap_or(Language::English) {
        Language::English => english.to_owned(),
        Language::Text => format!("LC_CTYPE={};LC_MESSAGES={english}", wine_locale(olang)),
        Language::Original => wine_locale(olang).to_owned(),
    }
}

/// The locale for a language ("en", "ja").
pub fn wine_locale(olang: Option<&str>) -> &'static str {
    match olang.unwrap_or("") {
        "ja" => "ja_JP.UTF-8",
        "ko" => "ko_KR.UTF-8",
        l if l.starts_with("zh-Hant") => "zh_TW.UTF-8",
        l if l.starts_with("zh") => "zh_CN.UTF-8",
        "ru" => "ru_RU.UTF-8",
        _ => "en_US.UTF-8",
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
            language: Some(Language::Text),
            ..Default::default()
        };
        let o = game.over(&settings);
        assert_eq!(o.proton.as_deref(), Some("proton-10.0-4"));
        assert_eq!(o.driver.as_deref(), Some("system"));
        assert_eq!(o.dxvk, None);
        assert_eq!(o.fullscreen, Some(false));
        assert_eq!(o.language, Some(Language::Text));
        assert_eq!(name_of(PROTONS, "proton-9.0"), "Proton 9.0");
        assert_eq!(name_of(DXVKS, "9.9"), "9.9");
    }

    #[test]
    fn windows_language() {
        // (Automatic: English, a Japanese game's too.)
        assert_eq!(locale(None, Some("ja")), "en_US.UTF-8");
        assert_eq!(
            locale(Some(Language::Text), Some("ja")),
            "LC_CTYPE=ja_JP.UTF-8;LC_MESSAGES=en_US.UTF-8"
        );
        assert_eq!(locale(Some(Language::Original), Some("ja")), "ja_JP.UTF-8");
        assert_eq!(
            locale(Some(Language::Original), Some("zh-Hant")),
            "zh_TW.UTF-8"
        );
        assert_eq!(locale(Some(Language::Original), None), "en_US.UTF-8");
    }
}
