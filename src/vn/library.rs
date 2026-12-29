//! The visual novel library: `vn-library.json` in the state folder, and a
//! folder each under the visual novels folder (where a GOG game Ichioshi
//! downloads is put).

use std::path::{Path, PathBuf};

use anyhow::Result;
use serde::{Deserialize, Serialize};

use super::vndb::{Release, Vn};

/// A visual novel in the library.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VnEntry {
    pub vn: Vn,
    /// Its files go here (a GOG game's, downloaded).
    pub folder: PathBuf,
    /// When it was added (Unix time).
    pub added: i64,
    /// Its releases, as last looked up (their stores).
    pub releases: Vec<Release>,
    /// The game, downloaded here and how it's started.
    pub installed: Option<Installed>,
    /// What runs its Windows game on Linux (Wine's program or Proton's
    /// folder); none: the one picked in Settings.
    pub runner: Option<PathBuf>,
    /// How the phone's runtime runs it (each not picked: Settings').
    pub phone: super::phone_runtime::Options,
    /// Windows' locale for it (each not picked: Settings').
    pub locale: super::windows_locale::Locale,
    /// Its GOG DLC you own but don't want (the rest come with it).
    pub dlc_off: Vec<u64>,
    /// Patches put in its game (from stores: "jast:79:503"), since it was
    /// downloaded (a Steam game's, on a computer: in Steam's folder).
    pub patches: Vec<String>,
    /// How long it's been played when Ichioshi started it (seconds; not a
    /// Steam game's, whose Steam counts), and when last (Unix time; 0:
    /// never).
    pub played: u64,
    pub last_played: i64,
}

impl VnEntry {
    /// Whether it's 18+, as far as it's known (not asked of VNDB yet: by
    /// its releases, as last looked up).
    pub fn is_adult(&self) -> bool {
        self.vn.is_adult()
            || self.vn.adults_only.is_none() && super::vndb::adults_only(&self.releases)
    }
}

/// A game downloaded (from GOG, Steam or JAST) into a visual novel's folder.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Installed {
    /// GOG's product (0: it's a Steam game).
    pub gog: u64,
    /// Steam's app, when it's from Steam (downloaded on the phone).
    pub steam: Option<u32>,
    /// The build's version ("1.0.4"), when GOG says.
    pub version: String,
    /// Whose it is: "windows", "linux" or "mac".
    pub os: String,
    /// Where its files are.
    pub dir: PathBuf,
    /// What starts it (relative to `dir`), its arguments, and where it runs
    /// from (relative to `dir`).
    pub exe: PathBuf,
    pub args: String,
    pub working_dir: PathBuf,
    /// How big it is, on disk.
    pub bytes: u64,
    /// Its saves synced with GOG by Ichioshi, though GOG doesn't sync them
    /// (see vn::saves).
    pub sync_anyway: bool,
    /// Its DLC downloaded with it (their GOG products).
    pub dlc: Vec<u64>,
    /// JAST's product, when it's from JAST (its code).
    pub jast: Option<String>,
    /// Where else it's from: another store's ("itch:123", "johren:x",
    /// "mangagamer:123", "dlsite:RJ01"), or "file" (a file you picked).
    pub store: Option<String>,
    /// It's the game's demo (a store's free one), not the game.
    pub demo: bool,
    /// What starts it (`exe`, with `args`) is its release's installer, not
    /// yet run (on the phone: run when it's first played, the game then
    /// found where it installed it).
    pub installer: bool,
    /// The copy protection its game carries that doesn't run under Wine
    /// ("SoftDenchi"), when its release shows one (see
    /// install::protection_in): empty, none.
    pub protection: String,
}

impl Installed {
    /// Why it can't be played here, when it can't: its game's copy
    /// protection doesn't run under Wine, as Windows games run here (and
    /// Ichioshi doesn't get past one).
    pub fn unplayable_here(&self) -> Option<String> {
        (!self.protection.is_empty() && crate::vn::play::under_wine(&self.os)).then(|| {
            format!(
                "this game uses {} (copy protection), which doesn't work in Wine, used to run \
                 Windows games {}. A release without it can be played",
                self.protection,
                if cfg!(target_os = "android") {
                    "on the phone"
                } else {
                    "here"
                },
            )
        })
    }

    /// The name of its Wine prefix (each game its own): Steam's app's,
    /// JAST's product's, GOG's product's.
    pub fn prefix_name(&self) -> String {
        match (&self.steam, &self.jast, &self.store) {
            (Some(app), _, _) => format!("steam-{app}"),
            (None, Some(code), _) => format!("jast-{code}"),
            // (A file's: its visual novel's folder's name.)
            (None, None, Some(s)) if s == "file" => format!(
                "file-{}",
                (self.dir.parent().and_then(|p| p.file_name()))
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default()
            ),
            (None, None, Some(s)) => s.replace(':', "-"),
            (None, None, None) => self.gog.to_string(),
        }
    }

    /// Where it's from, and a demo said as one ("Denpasoft (a demo)").
    pub fn source_said(&self) -> String {
        if self.demo {
            format!("{} (a demo)", self.source_name())
        } else {
            self.source_name().to_owned()
        }
    }

    /// Where it's from, said ("GOG", "a file").
    pub fn source_name(&self) -> &'static str {
        if self.steam.is_some() {
            return "Steam";
        }
        if self.jast.is_some() {
            return "JAST";
        }
        match self.store.as_deref().and_then(|s| s.split(':').next()) {
            Some("itch") => "itch.io",
            Some("johren") => "Johren",
            Some("mangagamer") => "MangaGamer",
            Some("dlsite") => "DLsite",
            Some("denpasoft") => "Denpasoft",
            Some("kagura") => "Kagura Games",
            Some("sekai") => "Sekai Project",
            Some("nutaku") => "Nutaku",
            Some("kimochi") => "Kimochi Gaming",
            Some("ryuugames") => "Ryuugames",
            Some("file") => "a file",
            Some(_) => "a store",
            None => "GOG",
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
struct Saved {
    #[serde(default)]
    series: Vec<VnEntry>,
    /// Which way its titles were read (TITLES: English titles first).
    #[serde(default)]
    titles: u32,
}

/// How titles are read now: 1, English first (VNDB's titles).
pub const TITLES: u32 = 1;

/// The visual novels kept.
#[derive(Default)]
pub struct VnLibrary {
    path: PathBuf,
    pub items: Vec<VnEntry>,
    /// Its visual novels' titles read as they are now (TITLES); not yet:
    /// read again from VNDB, once.
    pub titles_current: bool,
}

impl VnLibrary {
    pub fn load(path: PathBuf) -> Self {
        let saved = std::fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice::<Saved>(&b).ok());
        let titles_current = saved.as_ref().is_none_or(|s| s.titles >= TITLES);
        let mut items: Vec<VnEntry> = saved.map(|s| s.series).unwrap_or_default();
        // (0.5.28's language for a game: its locale now.)
        for e in &mut items {
            if let Some(l) = e.phone.take_old_language()
                && e.locale == Default::default()
            {
                e.locale = l;
            }
        }
        Self {
            path,
            items,
            titles_current,
        }
    }

    pub fn save(&self) -> Result<()> {
        let titles = if self.titles_current { TITLES } else { 0 };
        let saved = serde_json::json!({ "series": self.items, "titles": titles });
        crate::fsutil::write_private(&self.path, serde_json::to_string_pretty(&saved)?.as_bytes())
    }

    pub fn find(&self, id: u32) -> Option<&VnEntry> {
        self.items.iter().find(|e| e.vn.id == id)
    }

    pub fn find_mut(&mut self, id: u32) -> Option<&mut VnEntry> {
        self.items.iter_mut().find(|e| e.vn.id == id)
    }

    /// Add a visual novel, its folder under `root` (one not taken).
    pub fn add(&mut self, vn: &Vn, releases: Vec<Release>, root: &Path) -> &mut VnEntry {
        if let Some(i) = self.items.iter().position(|e| e.vn.id == vn.id) {
            return &mut self.items[i];
        }
        let year = vn.year().and_then(|y| y.parse().ok());
        let folders: Vec<PathBuf> = self.items.iter().map(|e| e.folder.clone()).collect();
        let folder = crate::library::series_folder(root, &vn.title, year, vn.id as u64, |p| {
            folders.iter().any(|f| f == p)
        });
        self.items.push(VnEntry {
            vn: vn.clone(),
            folder,
            added: chrono::Utc::now().timestamp(),
            releases,
            installed: None,
            runner: None,
            phone: Default::default(),
            locale: Default::default(),
            dlc_off: Vec::new(),
            patches: Vec::new(),
            played: 0,
            last_played: 0,
        });
        self.items.last_mut().unwrap()
    }

    pub fn remove(&mut self, id: u32) -> Option<VnEntry> {
        let i = self.items.iter().position(|e| e.vn.id == id)?;
        Some(self.items.remove(i))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_visual_novels() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vn-library.json");
        let mut lib = VnLibrary::load(path.clone());
        let vn = Vn {
            id: 17,
            title: "Lamp Street".into(),
            released: Some("2012-03-01".into()),
            ..Default::default()
        };
        let releases = vec![
            Release {
                steam: Some(5),
                gog: Some("lamp_street".into()),
                ..Default::default()
            },
            Release {
                steam: Some(5),
                ..Default::default()
            },
        ];
        let root = dir.path().join("Visual novels");
        let e = lib.add(&vn, releases, &root);
        assert_eq!(e.folder, root.join("Lamp Street"));
        assert_eq!(e.releases[0].gog.as_deref(), Some("lamp_street"));
        // The same title again: its year tells them apart.
        let other = Vn {
            id: 18,
            ..vn.clone()
        };
        assert_eq!(
            lib.add(&other, vec![], &root).folder,
            root.join("Lamp Street (2012)")
        );
        lib.save().unwrap();
        let again = VnLibrary::load(path);
        assert_eq!(again.items.len(), 2);
        assert_eq!(again.find(17).unwrap().vn.title, "Lamp Street");
    }
}
