//! Where games keep their saves, by Ludusavi's manifest (from PCGamingWiki):
//! for the games GOG doesn't sync, so Ichioshi can sync them itself.
//!
//! The manifest is YAML Ludusavi writes, a game to an entry, always laid out
//! the same: only what's needed of it is read here (an entry's ids, install
//! folders and save files), without a YAML library.

use std::path::Path;
use std::time::{Duration, SystemTime};

use anyhow::{Context, Result};

pub const URL: &str =
    "https://raw.githubusercontent.com/mtkennerly/ludusavi-manifest/master/data/manifest.yaml";
/// How old the copy kept may get before it's fetched again.
const KEEP: Duration = Duration::from_secs(7 * 24 * 3600);

/// The game looked for: by its GOG product, its Steam apps, then the name of
/// its install folder.
pub struct Wanted<'a> {
    pub gog: u64,
    pub steam: &'a [u32],
    pub folder: &'a str,
}

/// An entry, as much of it as is read.
#[derive(Debug, Default, PartialEq)]
struct Entry {
    name: String,
    gog: Vec<u64>,
    steam: Vec<u32>,
    folders: Vec<String>,
    /// Its files: the path, tags and the OSes it's for (none: all).
    files: Vec<(String, Vec<String>, Vec<String>)>,
}

impl Entry {
    /// Its Windows save files' paths.
    fn saves(&self) -> Vec<String> {
        self.files
            .iter()
            .filter(|(_, tags, os)| {
                tags.iter().any(|t| t == "save")
                    && (os.is_empty() || os.iter().any(|o| o == "windows"))
            })
            .map(|(p, _, _)| p.clone())
            .collect()
    }
}

/// A key, its quotes undone.
fn unquote(s: &str) -> String {
    let s = s.trim();
    if s.starts_with('"') {
        return serde_json::from_str(s).unwrap_or_else(|_| s.trim_matches('"').to_owned());
    }
    if let Some(inner) = s.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')) {
        return inner.replace("''", "'");
    }
    s.to_owned()
}

/// A line's key ("key:" or "key: value"): the key, and the value.
fn key_of(line: &str) -> Option<(String, &str)> {
    let t = line.trim();
    // (A quoted key can hold ": ".)
    let end = if t.starts_with('"') || t.starts_with('\'') {
        let q = t.as_bytes()[0];
        let mut i = 1;
        let b = t.as_bytes();
        while i < b.len() {
            if b[i] == b'\\' && q == b'"' {
                i += 2;
                continue;
            }
            if b[i] == q {
                if q == b'\'' && b.get(i + 1) == Some(&b'\'') {
                    i += 2;
                    continue;
                }
                break;
            }
            i += 1;
        }
        i + 1
    } else {
        t.find(':')?
    };
    let key = t.get(..end)?;
    let rest = t.get(end..)?.strip_prefix(':')?;
    Some((unquote(key), rest.trim()))
}

fn indent(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

/// An entry's text, read.
fn parse(text: &str) -> Entry {
    let mut lines = text.lines();
    let mut e = Entry {
        name: lines
            .next()
            .and_then(key_of)
            .map(|(k, _)| k)
            .unwrap_or_default(),
        ..Default::default()
    };
    let mut section = String::new();
    let mut sub = String::new();
    let mut file: Option<usize> = None;
    let mut list = String::new();
    for line in lines {
        if line.trim().is_empty() || line.trim_start().starts_with('#') {
            continue;
        }
        let depth = indent(line);
        let t = line.trim();
        match depth {
            2 => {
                if let Some((k, _)) = key_of(t) {
                    section = k;
                    sub.clear();
                    file = None;
                }
            }
            4 => {
                let Some((k, v)) = key_of(t) else {
                    continue;
                };
                match section.as_str() {
                    "files" => {
                        e.files.push((k, Vec::new(), Vec::new()));
                        file = Some(e.files.len() - 1);
                    }
                    "installDir" => e.folders.push(k),
                    "gog" if k == "id" => e.gog.extend(v.parse::<u64>().ok()),
                    "steam" if k == "id" => e.steam.extend(v.parse::<u32>().ok()),
                    "id" => sub = k,
                    _ => {}
                }
            }
            6 => {
                if section == "files" {
                    if let Some((k, _)) = key_of(t) {
                        list = k;
                    }
                } else if section == "id" && (sub == "gogExtra" || sub == "steamExtra") {
                    let v = t.trim_start_matches("- ").trim();
                    if sub == "gogExtra" {
                        e.gog.extend(v.parse::<u64>().ok());
                    } else {
                        e.steam.extend(v.parse::<u32>().ok());
                    }
                }
            }
            _ if depth >= 8 && section == "files" => {
                let Some(f) = file.and_then(|i| e.files.get_mut(i)) else {
                    continue;
                };
                let item = t.trim_start_matches("- ").trim();
                match list.as_str() {
                    "tags" => f.1.push(item.to_owned()),
                    "when" => {
                        if let Some((k, v)) = key_of(item)
                            && k == "os"
                        {
                            f.2.push(v.to_owned());
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
    e
}

/// The manifest's entries' texts (each begins at a line not indented).
fn entries(manifest: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start: Option<usize> = None;
    let mut at = 0;
    for line in manifest.split_inclusive('\n') {
        let first = line.as_bytes().first().copied().unwrap_or(b'\n');
        if !matches!(first, b' ' | b'\n' | b'\r' | b'#') && !line.starts_with("---") {
            if let Some(s) = start {
                out.push(&manifest[s..at]);
            }
            start = Some(at);
        }
        at += line.len();
    }
    if let Some(s) = start {
        out.push(&manifest[s..]);
    }
    out
}

/// The game's Windows save paths ("<base>/savedata"), and its name in the
/// manifest: by its GOG product, else a Steam app, else its install folder.
pub fn find(manifest: &str, wanted: &Wanted) -> Option<(String, Vec<String>)> {
    let all = entries(manifest);
    let gog = format!(" {}", wanted.gog);
    let mut by_steam = None;
    let mut by_folder = None;
    for text in &all {
        // (Most entries aren't it: their text is looked at before they're read.)
        // (GOG's products are big numbers: a stray "1" in an entry isn't one.)
        let maybe_gog = wanted.gog >= 1000 && text.contains(&gog);
        let maybe_steam = wanted.steam.iter().any(|s| text.contains(&format!(" {s}")));
        let maybe_folder = !wanted.folder.is_empty() && text.contains(wanted.folder);
        if !(maybe_gog || maybe_steam || maybe_folder) {
            continue;
        }
        let e = parse(text);
        if e.saves().is_empty() {
            continue;
        }
        if maybe_gog && e.gog.contains(&wanted.gog) {
            return Some((e.name.clone(), e.saves()));
        }
        if by_steam.is_none() && wanted.steam.iter().any(|s| e.steam.contains(s)) {
            by_steam = Some((e.name.clone(), e.saves()));
        }
        if by_folder.is_none()
            && e.folders
                .iter()
                .any(|f| f.eq_ignore_ascii_case(wanted.folder))
        {
            by_folder = Some((e.name.clone(), e.saves()));
        }
    }
    by_steam.or(by_folder)
}

/// The manifest, from the copy in `cache` (fetched when it's missing or a
/// week old).
pub async fn manifest(http: &reqwest::Client, cache: &Path) -> Result<String> {
    let path = cache.join("ludusavi-manifest.yaml");
    let fresh = std::fs::metadata(&path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| SystemTime::now().duration_since(t).ok())
        .is_some_and(|age| age < KEEP);
    if !fresh {
        let got = async {
            let text = http
                .get(URL)
                .send()
                .await?
                .error_for_status()?
                .text()
                .await?;
            anyhow::Ok(text)
        }
        .await;
        match got {
            Ok(text) => {
                std::fs::create_dir_all(cache)?;
                std::fs::write(&path, &text)?;
                return Ok(text);
            }
            // (An old copy will do.)
            Err(e) if path.is_file() => eprintln!("the save-location manifest: {e:#}"),
            Err(e) => return Err(e).context("the save-location manifest (Ludusavi's)"),
        }
    }
    std::fs::read_to_string(&path).context("the save-location manifest")
}

#[cfg(test)]
mod tests {
    use super::*;

    const MANIFEST: &str = r#"---
"A Game: Remade":
  cloud:
    steam: true
  files:
    "<base>/savedata":
      tags:
        - save
      when:
        - os: windows
    "<base>/config.ini":
      tags:
        - config
    <home>/.local/share/agame:
      tags:
        - save
      when:
        - os: linux
  installDir:
    AGAME: {}
  steam:
    id: 1234567
Another Game:
  files:
    "<winAppData>/Maker/Another/<storeUserId>/*.sav":
      tags:
        - save
      when:
        - os: windows
          store: steam
  gog:
    id: 1111111111
  id:
    gogExtra:
      - 2222222222
  installDir:
    Another Game: {}
No Saves Known:
  gog:
    id: 3333333333
  installDir:
    Nothing: {}
"#;

    #[test]
    fn a_games_saves_by_gog_steam_or_folder() {
        let by_gog = find(
            MANIFEST,
            &Wanted {
                gog: 1111111111,
                steam: &[],
                folder: "",
            },
        )
        .unwrap();
        assert_eq!(by_gog.0, "Another Game");
        assert_eq!(by_gog.1, ["<winAppData>/Maker/Another/<storeUserId>/*.sav"]);
        assert_eq!(
            find(
                MANIFEST,
                &Wanted {
                    gog: 2222222222,
                    steam: &[],
                    folder: ""
                }
            )
            .unwrap()
            .0,
            "Another Game"
        );
        // (The game a GOG product isn't listed for: by its Steam app.)
        let by_steam = find(
            MANIFEST,
            &Wanted {
                gog: 999,
                steam: &[1234567],
                folder: "",
            },
        )
        .unwrap();
        assert_eq!(
            by_steam,
            ("A Game: Remade".into(), vec!["<base>/savedata".into()])
        );
        assert_eq!(
            find(
                MANIFEST,
                &Wanted {
                    gog: 999,
                    steam: &[],
                    folder: "agame"
                }
            )
            .unwrap()
            .0,
            "A Game: Remade"
        );
        assert_eq!(
            find(
                MANIFEST,
                &Wanted {
                    gog: 3333333333,
                    steam: &[],
                    folder: ""
                }
            ),
            None
        );
        assert_eq!(
            find(
                MANIFEST,
                &Wanted {
                    gog: 5,
                    steam: &[],
                    folder: "Elsewhere"
                }
            ),
            None
        );
    }

    /// The real manifest (ICHIOSHI_LUDUSAVI_FILE: a copy of it), a game in
    /// it found by its Steam app (ICHIOSHI_LUDUSAVI_STEAM) and by its
    /// install folder (ICHIOSHI_LUDUSAVI_FOLDER), and how long that takes.
    #[test]
    #[ignore = "needs a copy of the manifest"]
    fn the_real_manifest() {
        let (Some(path), Ok(steam), Ok(folder)) = (
            std::env::var_os("ICHIOSHI_LUDUSAVI_FILE"),
            std::env::var("ICHIOSHI_LUDUSAVI_STEAM"),
            std::env::var("ICHIOSHI_LUDUSAVI_FOLDER"),
        ) else {
            return;
        };
        let text = std::fs::read_to_string(path).unwrap();
        let steam: u32 = steam.parse().unwrap();
        let started = std::time::Instant::now();
        let by_steam = find(
            &text,
            &Wanted {
                gog: 0,
                steam: &[steam],
                folder: "",
            },
        )
        .unwrap();
        let by_folder = find(
            &text,
            &Wanted {
                gog: 0,
                steam: &[],
                folder: &folder,
            },
        )
        .unwrap();
        eprintln!(
            "by Steam: {by_steam:?}; by folder: {by_folder:?}; in {:?}",
            started.elapsed()
        );
        assert_eq!(by_steam.1, by_folder.1);
    }
}
