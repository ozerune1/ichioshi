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
}

/// A game downloaded (from GOG or Steam) into a visual novel's folder.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Installed {
    /// GOG's product (0: it's from Steam).
    pub gog: u64,
    /// Steam's app (0: it's from GOG).
    pub steam: u32,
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
}

#[derive(Default, Serialize, Deserialize)]
struct Saved {
    #[serde(default)]
    series: Vec<VnEntry>,
    #[serde(default)]
    hidden: Vec<u32>,
}

impl Installed {
    /// The store it's from, said.
    pub fn store(&self) -> &'static str {
        if self.steam != 0 { "Steam" } else { "GOG" }
    }

    /// Its Wine prefix's folder's name (under the prefixes' folder).
    pub fn prefix_name(&self) -> String {
        if self.steam != 0 {
            format!("steam-{}", self.steam)
        } else {
            self.gog.to_string()
        }
    }
}

/// The visual novels kept.
#[derive(Default)]
pub struct VnLibrary {
    path: PathBuf,
    pub items: Vec<VnEntry>,
    /// Visual novels hidden from the library's lists (games you own but
    /// don't want to see; ones kept but put away): shown only under Hidden.
    pub hidden: Vec<u32>,
}

impl VnLibrary {
    pub fn load(path: PathBuf) -> Self {
        let saved: Saved = std::fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice::<Saved>(&b).ok())
            .unwrap_or_default();
        let (mut items, hidden) = (saved.series, saved.hidden);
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
            hidden,
        }
    }

    pub fn save(&self) -> Result<()> {
        let saved = serde_json::json!({ "series": self.items, "hidden": self.hidden });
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
        });
        self.items.last_mut().unwrap()
    }

    /// Whether it's hidden from the library's lists.
    pub fn is_hidden(&self, id: u32) -> bool {
        self.hidden.contains(&id)
    }

    /// Hidden from the library's lists, or shown again.
    pub fn set_hidden(&mut self, id: u32, hidden: bool) {
        self.hidden.retain(|h| *h != id);
        if hidden {
            self.hidden.push(id);
        }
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
        // Hidden (one not in the library too), and one shown again.
        lib.set_hidden(18, true);
        lib.set_hidden(99, true);
        lib.set_hidden(18, true);
        lib.set_hidden(99, false);
        lib.save().unwrap();
        let again = VnLibrary::load(path);
        assert_eq!(again.items.len(), 2);
        assert_eq!(again.find(17).unwrap().vn.title, "Lamp Street");
        assert_eq!(again.hidden, [18]);
        assert!(again.is_hidden(18) && !again.is_hidden(17));
    }
}
