//! Windows' locale for a game, in the two parts Wine lets one set: the
//! system locale (from LC_CTYPE: the code page older, non-Unicode programs'
//! text is in, a Japanese game's needing Japan's, and the system's and
//! user's locale with it: a game reading those often starts in their
//! language) and the display language (from LC_MESSAGES: Windows' own, its
//! UI language, alone). As this computer's Wine 11.22 has it (asked as a
//! game asks: GetACP, GetUserDefaultLocaleName, GetUserDefaultUILanguage).
//! Each is picked in Settings for all games, and on a game's page for it.

use serde::{Deserialize, Serialize};

/// What's picked (none: the default, or Settings' choice for a game).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Locale {
    /// The system locale (one of [`LOCALES`]).
    pub system: Option<String>,
    /// The display language (one of [`LOCALES`]).
    pub display: Option<String>,
}

/// The languages to pick ("vn": the visual novel's own).
pub const LOCALES: &[(&str, &str)] = &[
    ("en", "English"),
    ("ja", "Japanese"),
    ("zh-Hans", "Chinese (Simplified)"),
    ("zh-Hant", "Chinese (Traditional)"),
    ("ko", "Korean"),
    ("ru", "Russian"),
    ("vn", "The visual novel's own language"),
];

impl Locale {
    /// These, each one not picked taken from `base` (a game's, over
    /// Settings').
    pub fn over(&self, base: &Locale) -> Locale {
        Locale {
            system: self.system.clone().or_else(|| base.system.clone()),
            display: self.display.clone().or_else(|| base.display.clone()),
        }
    }
}

/// The POSIX locale for a pick ("ja" → "ja_JP.UTF-8"; "vn": the visual
/// novel's language's, `olang`).
pub fn posix(pick: &str, olang: Option<&str>) -> &'static str {
    let lang = if pick == "vn" {
        olang.unwrap_or("en")
    } else {
        pick
    };
    match lang {
        "ja" => "ja_JP.UTF-8",
        "ko" => "ko_KR.UTF-8",
        l if l.starts_with("zh-Hant") => "zh_TW.UTF-8",
        l if l.starts_with("zh") => "zh_CN.UTF-8",
        "ru" => "ru_RU.UTF-8",
        _ => "en_US.UTF-8",
    }
}

/// The phone's locale for Wine (see its GameActivity): one name, or
/// LC_CTYPE's and LC_MESSAGES' ("LC_CTYPE=ja_JP.UTF-8;LC_MESSAGES=en_US.UTF-8").
/// Each not picked: English.
pub fn phone(l: &Locale, olang: Option<&str>) -> String {
    let system = posix(l.system.as_deref().unwrap_or("en"), olang);
    let display = posix(l.display.as_deref().unwrap_or("en"), olang);
    if system == display {
        system.to_owned()
    } else {
        format!("LC_CTYPE={system};LC_MESSAGES={display}")
    }
}

/// The variables Wine's given on a computer: only what's picked (the rest
/// as the system has it).
pub fn variables(l: &Locale, olang: Option<&str>) -> Vec<(&'static str, &'static str)> {
    let mut v = Vec::new();
    if let Some(s) = &l.system {
        v.push(("LC_CTYPE", posix(s, olang)));
    }
    if let Some(d) = &l.display {
        v.push(("LC_MESSAGES", posix(d, olang)));
    }
    v
}

/// The POSIX locales this computer has (`locale -a`'s; Wine can use only
/// those), as compared ("ja_jp.utf8").
pub fn installed() -> Vec<String> {
    std::process::Command::new("locale")
        .arg("-a")
        .output()
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .map(norm)
                .collect()
        })
        .unwrap_or_default()
}

/// Whether `posix` ("ja_JP.UTF-8") is among `installed` (none known: yes).
pub fn has(installed: &[String], posix: &str) -> bool {
    installed.is_empty() || installed.contains(&norm(posix))
}

fn norm(s: &str) -> String {
    s.trim().to_lowercase().replace("utf-8", "utf8")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_games_picks_over_settings() {
        let settings = Locale {
            system: Some("ja".into()),
            display: None,
        };
        let game = Locale {
            system: None,
            display: Some("vn".into()),
        };
        let l = game.over(&settings);
        assert_eq!(l.system.as_deref(), Some("ja"));
        assert_eq!(l.display.as_deref(), Some("vn"));
    }

    #[test]
    fn the_phones_and_a_computers_locale() {
        // (The phone: English, unless picked.)
        assert_eq!(phone(&Locale::default(), Some("ja")), "en_US.UTF-8");
        let japanese_text = Locale {
            system: Some("vn".into()),
            display: None,
        };
        assert_eq!(
            phone(&japanese_text, Some("ja")),
            "LC_CTYPE=ja_JP.UTF-8;LC_MESSAGES=en_US.UTF-8"
        );
        let all = Locale {
            system: Some("zh-Hant".into()),
            display: Some("zh-Hant".into()),
        };
        assert_eq!(phone(&all, None), "zh_TW.UTF-8");
        // (A computer: only what's picked.)
        assert!(variables(&Locale::default(), Some("ja")).is_empty());
        assert_eq!(
            variables(&japanese_text, Some("ja")),
            [("LC_CTYPE", "ja_JP.UTF-8")]
        );
        assert_eq!(
            variables(
                &Locale {
                    system: Some("ko".into()),
                    display: Some("en".into())
                },
                None
            ),
            [("LC_CTYPE", "ko_KR.UTF-8"), ("LC_MESSAGES", "en_US.UTF-8")]
        );
        // ("vn" for one in English: English.)
        assert_eq!(posix("vn", None), "en_US.UTF-8");
        // (This computer's, as `locale -a` lists them.)
        let here = vec![norm("C.utf8"), norm("ja_JP.utf8")];
        assert!(has(&here, "ja_JP.UTF-8"));
        assert!(!has(&here, "ko_KR.UTF-8"));
        assert!(has(&[], "ko_KR.UTF-8"));
    }
}
