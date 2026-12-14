//! A visual novel's saves kept in step through the user's own Google Drive,
//! for the games no store syncs: JAST's, itch.io's, MangaGamer's, Johren's,
//! DLsite's, Denpasoft's and games added from a file (and a GOG game whose
//! saves GOG isn't syncing). Steam's are left to Steam Cloud.
//!
//! Where a game keeps its saves: Ludusavi's manifest ([`super::ludusavi`]),
//! else what its engine is known to do ([`engine_paths`]). Each place is
//! stored by Ludusavi's name for its folder (`<base>`, `<winAppData>`…),
//! not by where it is on disk, so the same game's saves line up between
//! Windows, a Wine prefix and the phone's runtime ([`super::saves::own_spot`]).
//!
//! In Drive: the app data folder (the `drive.appdata` sign-in made for
//! syncing accounts, `crate::app::devices_ui`), a hidden folder only
//! Ichioshi sees. One Drive file per save file, named by its place
//! ("ichioshi/winAppData/Maker/Game/save01.dat") and marked with the game
//! (an app property, [`GAME`]), so one listing finds all of a game's.
//!
//! Syncing goes both ways. What changed on one side only (since the last
//! sync: here by time and size, in Drive by its MD5) goes to the other.
//! What changed on both is settled by which is newer, and when Drive's
//! wins, this device's copy is kept first (in `backups`), so nothing is
//! lost. The first sync on a device where both sides already have
//! different saves asks which to keep ([`Outcome::Ask`]). Nothing is
//! deleted on either side.

use std::collections::{BTreeSet, HashMap};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use anyhow::{Context, Result};
use md5::{Digest, Md5};
use serde::{Deserialize, Serialize};

use super::library::Installed;
use super::saves::{Spot, in_spot, mtime_of, spot_files};

/// The app property a save file is marked with: its game's key.
pub const GAME: &str = "ichioshiGame";
/// The app property naming the device that last wrote a file.
pub const DEVICE: &str = "ichioshiDevice";
/// Saves bigger than this (all of a game's) aren't synced unless asked:
/// some games keep screenshots or caches beside their saves.
pub const LIMIT: u64 = 100 << 20;

/// A game, the same on every device: its visual novel and where it's
/// from ("v1234/jast-abc", "v1234/gog-1207", "v1234/file"), a demo apart.
pub fn game_key(vn: u32, game: &Installed) -> String {
    let from = match (game.gog, &game.jast, &game.store) {
        (p, _, _) if p != 0 => format!("gog-{p}"),
        (_, Some(code), _) => format!("jast-{code}"),
        (_, None, Some(store)) => store.replace(':', "-"),
        _ => "file".to_owned(),
    };
    let demo = if game.demo { "-demo" } else { "" };
    format!("v{vn}/{from}{demo}")
}

/// Where a game's saves are by what its engine does, when the manifest
/// doesn't know it (Ludusavi's paths): Ren'Py's in its game folder (Ren'Py
/// keeps a copy there and loads the newest), KiriKiri's in `savedata`.
pub fn engine_paths(install: &Path) -> Vec<String> {
    if install.join("renpy").is_dir() && install.join("game").is_dir() {
        return vec!["<base>/game/saves".to_owned()];
    }
    let has = |name: &str| {
        std::fs::read_dir(install).is_ok_and(|mut d| {
            d.any(|e| e.is_ok_and(|e| e.file_name().to_string_lossy().eq_ignore_ascii_case(name)))
        })
    };
    if has("data.xp3") {
        return vec!["<base>/savedata".to_owned()];
    }
    Vec::new()
}

/// A file here as last synced: its MD5 (Drive's), and its time and size
/// here.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    pub md5: String,
    pub mtime: i64,
    pub size: u64,
}

/// A game's syncing through Drive, kept between syncs.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    /// Turned off for this game.
    pub off: bool,
    /// Synced though its saves are over [`LIMIT`].
    pub big_ok: bool,
    /// The last sync found them over [`LIMIT`] (and didn't sync them).
    pub too_big: bool,
    /// Where it keeps its saves (Ludusavi's paths), and when that was last
    /// looked up.
    pub paths: Vec<String>,
    pub looked: i64,
    /// Each file synced (its name in Drive), as it was then.
    pub files: HashMap<String, Record>,
    /// When it was last synced (0: never on this device), and how that
    /// went ("" when well).
    pub synced: i64,
    pub error: String,
    /// Played since it was last synced (synced when Ichioshi next can).
    pub pending: bool,
    /// The first sync found different saves here and in Drive: how many
    /// files differ (it waits on which to keep).
    pub ask: Option<usize>,
    /// The last sync replaced files here with newer ones from another
    /// device: how many, and where this device's were kept.
    pub replaced: usize,
    pub kept: Option<PathBuf>,
}

impl State {
    pub fn load(path: &Path) -> Self {
        std::fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        crate::fsutil::write_private(path, serde_json::to_string_pretty(self)?.as_bytes())
    }
}

/// A save file in Drive.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Remote {
    pub id: String,
    /// Its name: where it goes ("ichioshi/base/savedata/a.dat").
    pub name: String,
    pub md5: String,
    /// When it last changed (seconds).
    pub time: i64,
}

/// Where a game's saves are kept: Drive ([`DriveStore`]), or a stand-in
/// in tests.
pub trait Store {
    /// The game's files.
    fn list(&self) -> impl Future<Output = Result<Vec<Remote>>> + Send;
    /// A file's contents.
    fn get(&self, id: &str) -> impl Future<Output = Result<Vec<u8>>> + Send;
    /// A file written: over `existing`, or a new one named `name`.
    fn put(
        &self,
        existing: Option<&str>,
        name: &str,
        bytes: Vec<u8>,
    ) -> impl Future<Output = Result<Remote>> + Send;
}

/// A game's saves in the app data folder of the user's Drive.
pub struct DriveStore {
    pub drive: std::sync::Arc<crate::gdrive::Drive>,
    /// The game's key ([`game_key`]).
    pub game: String,
    /// This device's name.
    pub device: String,
}

fn remote(f: crate::gdrive::SaveFile) -> Remote {
    Remote {
        time: chrono::DateTime::parse_from_rfc3339(f.modified.trim()).map_or(0, |t| t.timestamp()),
        id: f.id,
        name: f.name,
        md5: f.md5,
    }
}

impl Store for DriveStore {
    async fn list(&self) -> Result<Vec<Remote>> {
        let files = self.drive.app_files_with(GAME, &self.game).await?;
        Ok(files.into_iter().map(remote).collect())
    }

    async fn get(&self, id: &str) -> Result<Vec<u8>> {
        self.drive.read_app_file(id).await
    }

    async fn put(&self, existing: Option<&str>, name: &str, bytes: Vec<u8>) -> Result<Remote> {
        let props = [(GAME, self.game.as_str()), (DEVICE, self.device.as_str())];
        let f = self
            .drive
            .put_app_file(existing, name, &props, &bytes)
            .await?;
        Ok(remote(f))
    }
}

/// Which saves to keep, when the first sync finds both sides have
/// different ones.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keep {
    /// Drive's (this device's kept aside first).
    Drive,
    /// This device's (they go up over Drive's).
    Here,
}

/// What a sync did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Done {
    pub up: usize,
    pub down: usize,
    /// Files here replaced by another device's newer ones (kept aside).
    pub replaced: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Synced(Done),
    /// A first sync, with different saves on both sides: how many files
    /// differ. Nothing was changed; it waits on [`Keep`].
    Ask(usize),
}

/// The game's saves are bigger than [`LIMIT`] (their size).
#[derive(Debug)]
pub struct TooBig(pub u64);

impl std::fmt::Display for TooBig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "its saves come to {} MB, more than the {} MB synced by themselves",
            self.0 >> 20,
            LIMIT >> 20
        )
    }
}

impl std::error::Error for TooBig {}

/// A file here.
struct Local {
    path: PathBuf,
    mtime: i64,
    size: u64,
}

fn md5_hex(bytes: &[u8]) -> String {
    Md5::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// A file's MD5 here (none if it can't be read).
fn md5_of(path: &Path) -> Option<String> {
    std::fs::read(path).ok().map(|b| md5_hex(&b))
}

/// `bytes` written to `path`, with the time `time` (seconds): its time and
/// size here, after.
fn write_file(path: &Path, bytes: &[u8], time: i64) -> Result<(i64, u64)> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut part = path.as_os_str().to_owned();
    part.push(".ichioshi-part");
    let part = PathBuf::from(part);
    std::fs::write(&part, bytes).with_context(|| format!("writing {}", path.display()))?;
    if time > 0 {
        std::fs::File::options()
            .write(true)
            .open(&part)?
            .set_modified(UNIX_EPOCH + Duration::from_secs(time as u64))?;
    }
    std::fs::rename(&part, path)?;
    let meta = std::fs::metadata(path)?;
    Ok((mtime_of(&meta), meta.len()))
}

/// The folder this device's replaced saves go in, for a sync at `now`.
fn kept_dir(backups: &Path, now: i64) -> PathBuf {
    let at = chrono::DateTime::from_timestamp(now, 0)
        .unwrap_or_default()
        .format("%Y-%m-%d %H-%M-%S")
        .to_string();
    backups.join(at)
}

/// The game's saves (in `spots`) synced with `store`, both ways (see the
/// module's notes). `keep` answers the first sync's question, if it was
/// asked; `backups` is where this device's files replaced by newer ones
/// are kept; `now` is the time (seconds).
pub async fn sync<S: Store>(
    store: &S,
    spots: &[Spot],
    state: &mut State,
    keep: Option<Keep>,
    backups: &Path,
    now: i64,
) -> Result<Outcome> {
    // Here: each spot's files, by their names in Drive.
    let mut here: HashMap<String, Local> = HashMap::new();
    for spot in spots {
        for (rel, path) in spot_files(spot) {
            let Ok(meta) = std::fs::metadata(&path) else {
                continue;
            };
            // (A half-written download of ours.)
            if rel.ends_with(".ichioshi-part") {
                continue;
            }
            here.insert(
                format!("{}/{rel}", spot.cloud),
                Local {
                    path,
                    mtime: mtime_of(&meta),
                    size: meta.len(),
                },
            );
        }
    }
    let total: u64 = here.values().map(|l| l.size).sum();
    if total > LIMIT && !state.big_ok {
        return Err(TooBig(total).into());
    }

    // There: Drive's, of these spots (where each goes here). Should a name
    // be there twice, the newest.
    let mut there: HashMap<String, (Remote, PathBuf)> = HashMap::new();
    for file in store.list().await? {
        let spot = spots.iter().find(|s| {
            file.name
                .strip_prefix(&s.cloud)
                .and_then(|r| r.strip_prefix('/'))
                .is_some_and(|rel| !rel.is_empty() && in_spot(s, rel))
        });
        let Some(spot) = spot else {
            continue;
        };
        let rel = &file.name[spot.cloud.len() + 1..];
        // (Never outside its folder.)
        if rel
            .split('/')
            .any(|p| p == ".." || p == "." || p.is_empty() || p.contains('\\'))
        {
            continue;
        }
        let mut path = spot.dir.clone();
        path.extend(rel.split('/'));
        match there.get(&file.name) {
            Some((had, _)) if had.time >= file.time => {}
            _ => {
                there.insert(file.name.clone(), (file, path));
            }
        }
    }

    let names: BTreeSet<String> = here.keys().chain(there.keys()).cloned().collect();
    let first = state.synced == 0 && state.files.is_empty();

    // A first sync: are there files both sides have, but different?
    let mut sums: HashMap<String, Option<String>> = HashMap::new();
    if first {
        let mut differ = 0;
        for name in &names {
            if let (Some(l), Some((c, _))) = (here.get(name), there.get(name)) {
                let sum = md5_of(&l.path);
                if sum.as_deref() != Some(c.md5.as_str()) {
                    differ += 1;
                }
                sums.insert(name.clone(), sum);
            }
        }
        if differ > 0 && keep.is_none() {
            state.ask = Some(differ);
            return Ok(Outcome::Ask(differ));
        }
    }
    state.ask = None;

    let kept = kept_dir(backups, now);
    let mut done = Done::default();
    for name in names {
        let record = state.files.get(&name);
        let local = here.get(&name);
        let cloud = there.get(&name);
        let local_changed =
            local.is_some_and(|l| record.is_none_or(|r| r.mtime != l.mtime || r.size != l.size));
        let cloud_changed = cloud.is_some_and(|(c, _)| record.is_none_or(|r| r.md5 != c.md5));
        // Up (true) or down (false), and whether this device's copy is
        // kept aside first.
        let (up, keep_aside) = match (local, cloud) {
            (Some(_), None) => (true, false),
            (None, Some(_)) => (false, false),
            (Some(l), Some((c, _))) => match (local_changed, cloud_changed) {
                (false, false) => continue,
                (true, false) => (true, false),
                (false, true) => (false, false),
                (true, true) => {
                    let sum = match sums.remove(&name) {
                        Some(s) => s,
                        None => md5_of(&l.path),
                    };
                    if sum.as_deref() == Some(c.md5.as_str()) {
                        // The same on both sides already.
                        state.files.insert(
                            name,
                            Record {
                                md5: c.md5.clone(),
                                mtime: l.mtime,
                                size: l.size,
                            },
                        );
                        continue;
                    }
                    let up = match (first, keep) {
                        (true, Some(Keep::Here)) => true,
                        (true, _) => false,
                        // Changed on both sides: the newer.
                        _ => l.mtime > c.time,
                    };
                    (up, !up)
                }
            },
            (None, None) => continue,
        };
        if up {
            let l = local.expect("here");
            let bytes =
                std::fs::read(&l.path).with_context(|| format!("reading {}", l.path.display()))?;
            let sent_md5 = md5_hex(&bytes);
            let existing = cloud.map(|(c, _)| c.id.as_str());
            let put = store.put(existing, &name, bytes).await?;
            state.files.insert(
                name,
                Record {
                    md5: if put.md5.is_empty() {
                        sent_md5
                    } else {
                        put.md5
                    },
                    mtime: l.mtime,
                    size: l.size,
                },
            );
            done.up += 1;
        } else {
            let (c, path) = cloud.expect("there");
            if keep_aside && let Some(l) = local {
                let to = kept.join(name.split('/').collect::<PathBuf>());
                if let Some(dir) = to.parent() {
                    std::fs::create_dir_all(dir)?;
                }
                std::fs::copy(&l.path, &to)
                    .with_context(|| format!("keeping {} aside", l.path.display()))?;
                done.replaced += 1;
            }
            let bytes = store.get(&c.id).await?;
            let (mtime, size) = write_file(path, &bytes, c.time)?;
            state.files.insert(
                name,
                Record {
                    md5: c.md5.clone(),
                    mtime,
                    size,
                },
            );
            done.down += 1;
        }
    }
    if done.replaced > 0 {
        state.replaced = done.replaced;
        state.kept = Some(kept);
    }
    state.synced = now;
    state.error.clear();
    Ok(Outcome::Synced(done))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// Drive, in memory.
    #[derive(Default)]
    struct Fake {
        files: Mutex<Vec<(Remote, Vec<u8>)>>,
        clock: Mutex<i64>,
    }

    impl Fake {
        fn add(&self, name: &str, bytes: &[u8], time: i64) {
            let mut files = self.files.lock().unwrap();
            let id = format!("id{}", files.len());
            files.push((
                Remote {
                    id,
                    name: name.into(),
                    md5: md5_hex(bytes),
                    time,
                },
                bytes.to_vec(),
            ));
        }

        fn read(&self, name: &str) -> Option<Vec<u8>> {
            let files = self.files.lock().unwrap();
            files
                .iter()
                .find(|(r, _)| r.name == name)
                .map(|(_, b)| b.clone())
        }
    }

    impl Store for Fake {
        async fn list(&self) -> Result<Vec<Remote>> {
            Ok(self
                .files
                .lock()
                .unwrap()
                .iter()
                .map(|(r, _)| r.clone())
                .collect())
        }

        async fn get(&self, id: &str) -> Result<Vec<u8>> {
            let files = self.files.lock().unwrap();
            Ok(files.iter().find(|(r, _)| r.id == id).unwrap().1.clone())
        }

        async fn put(&self, existing: Option<&str>, name: &str, bytes: Vec<u8>) -> Result<Remote> {
            let time = {
                let mut c = self.clock.lock().unwrap();
                *c += 1;
                2_000_000_000 + *c
            };
            let mut files = self.files.lock().unwrap();
            let md5 = md5_hex(&bytes);
            if let Some(id) = existing {
                let f = files.iter_mut().find(|(r, _)| r.id == id).unwrap();
                f.0.md5 = md5;
                f.0.time = time;
                f.1 = bytes;
                return Ok(f.0.clone());
            }
            let r = Remote {
                id: format!("id{}", files.len()),
                name: name.into(),
                md5,
                time,
            };
            files.push((r.clone(), bytes));
            Ok(r)
        }
    }

    fn spot(dir: &Path) -> Vec<Spot> {
        vec![Spot {
            cloud: "ichioshi/base".into(),
            dir: dir.to_owned(),
            pattern: Some("savedata".into()),
        }]
    }

    fn write(path: &Path, text: &str, time: i64) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
        std::fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(UNIX_EPOCH + Duration::from_secs(time as u64))
            .unwrap();
    }

    fn read(path: &Path) -> String {
        std::fs::read_to_string(path).unwrap()
    }

    #[test]
    fn a_games_key_is_where_its_from() {
        let mut g = Installed {
            jast: Some("abc".into()),
            ..Default::default()
        };
        assert_eq!(game_key(12, &g), "v12/jast-abc");
        g.jast = None;
        g.store = Some("itch:99".into());
        g.demo = true;
        assert_eq!(game_key(12, &g), "v12/itch-99-demo");
        g.store = Some("file".into());
        g.demo = false;
        assert_eq!(game_key(12, &g), "v12/file");
        g.gog = 1207;
        assert_eq!(game_key(12, &g), "v12/gog-1207");
    }

    #[test]
    fn engines_by_their_files() {
        let dir = tempfile::tempdir().unwrap();
        assert!(engine_paths(dir.path()).is_empty());
        std::fs::write(dir.path().join("Data.xp3"), "").unwrap();
        assert_eq!(engine_paths(dir.path()), vec!["<base>/savedata"]);
        std::fs::create_dir_all(dir.path().join("renpy")).unwrap();
        std::fs::create_dir_all(dir.path().join("game")).unwrap();
        assert_eq!(engine_paths(dir.path()), vec!["<base>/game/saves"]);
    }

    #[tokio::test]
    async fn saves_go_up_then_down_to_another_device() {
        let drive = Fake::default();
        let (a, b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let backups = a.path().join("kept");
        write(
            &a.path().join("savedata/slot1.sav"),
            "chapter 3",
            1_700_000_000,
        );
        let mut sa = State::default();
        let out = sync(&drive, &spot(a.path()), &mut sa, None, &backups, 100)
            .await
            .unwrap();
        assert_eq!(
            out,
            Outcome::Synced(Done {
                up: 1,
                down: 0,
                replaced: 0
            })
        );
        assert_eq!(
            drive.read("ichioshi/base/savedata/slot1.sav").unwrap(),
            b"chapter 3"
        );

        // The other device has none yet: they come down, nothing asked.
        let mut sb = State::default();
        let out = sync(&drive, &spot(b.path()), &mut sb, None, &backups, 100)
            .await
            .unwrap();
        assert_eq!(
            out,
            Outcome::Synced(Done {
                up: 0,
                down: 1,
                replaced: 0
            })
        );
        assert_eq!(read(&b.path().join("savedata/slot1.sav")), "chapter 3");

        // Synced again with nothing changed: nothing moves.
        let out = sync(&drive, &spot(b.path()), &mut sb, None, &backups, 200)
            .await
            .unwrap();
        assert_eq!(out, Outcome::Synced(Done::default()));

        // Played on b: up; then a gets it.
        write(
            &b.path().join("savedata/slot1.sav"),
            "chapter 4",
            1_800_000_000,
        );
        write(
            &b.path().join("savedata/slot2.sav"),
            "route B",
            1_800_000_000,
        );
        let out = sync(&drive, &spot(b.path()), &mut sb, None, &backups, 300)
            .await
            .unwrap();
        assert_eq!(
            out,
            Outcome::Synced(Done {
                up: 2,
                down: 0,
                replaced: 0
            })
        );
        let out = sync(&drive, &spot(a.path()), &mut sa, None, &backups, 300)
            .await
            .unwrap();
        assert_eq!(
            out,
            Outcome::Synced(Done {
                up: 0,
                down: 2,
                replaced: 0
            })
        );
        assert_eq!(read(&a.path().join("savedata/slot1.sav")), "chapter 4");
        assert_eq!(read(&a.path().join("savedata/slot2.sav")), "route B");
        assert!(!backups.exists());
    }

    #[tokio::test]
    async fn changed_on_both_the_newer_wins_and_the_other_is_kept() {
        let drive = Fake::default();
        let (a, b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let backups = b.path().join("kept");
        let save = |d: &Path| d.join("savedata/system.dat");
        write(&save(a.path()), "flags 1", 1_700_000_000);
        let (mut sa, mut sb) = (State::default(), State::default());
        sync(&drive, &spot(a.path()), &mut sa, None, &backups, 1)
            .await
            .unwrap();
        sync(&drive, &spot(b.path()), &mut sb, None, &backups, 1)
            .await
            .unwrap();

        // Both play before syncing; a's goes up first (Drive's time: later
        // than b's file).
        write(&save(a.path()), "flags a", 1_900_000_000);
        write(&save(b.path()), "flags b", 1_900_000_001);
        sync(&drive, &spot(a.path()), &mut sa, None, &backups, 2)
            .await
            .unwrap();
        let out = sync(
            &drive,
            &spot(b.path()),
            &mut sb,
            None,
            &backups,
            1_950_000_000,
        )
        .await
        .unwrap();
        assert_eq!(
            out,
            Outcome::Synced(Done {
                up: 0,
                down: 1,
                replaced: 1
            })
        );
        assert_eq!(read(&save(b.path())), "flags a");
        let kept = sb.kept.clone().unwrap();
        assert!(kept.starts_with(&backups));
        assert_eq!(
            read(&kept.join("ichioshi/base/savedata/system.dat")),
            "flags b"
        );
        assert_eq!(sb.replaced, 1);

        // b newer than Drive's: b's goes up.
        write(&save(b.path()), "flags b2", 2_100_000_000);
        write(&save(a.path()), "flags a2", 1_990_000_000);
        let out = sync(&drive, &spot(b.path()), &mut sb, None, &backups, 3)
            .await
            .unwrap();
        assert_eq!(
            out,
            Outcome::Synced(Done {
                up: 1,
                down: 0,
                replaced: 0
            })
        );
        let out = sync(&drive, &spot(a.path()), &mut sa, None, &backups, 4)
            .await
            .unwrap();
        // (Drive's copy, written by the stand-in, is "newer" than a's.)
        assert_eq!(
            out,
            Outcome::Synced(Done {
                up: 0,
                down: 1,
                replaced: 1
            })
        );
        assert_eq!(read(&save(a.path())), "flags b2");
    }

    #[tokio::test]
    async fn a_first_sync_with_different_saves_asks() {
        let drive = Fake::default();
        let dir = tempfile::tempdir().unwrap();
        let backups = dir.path().join("kept");
        drive.add(
            "ichioshi/base/savedata/slot1.sav",
            b"from drive",
            1_800_000_000,
        );
        drive.add("ichioshi/base/savedata/same.sav", b"same", 1_800_000_000);
        drive.add("ichioshi/base/savedata/only-drive.sav", b"d", 1_800_000_000);
        write(
            &dir.path().join("savedata/slot1.sav"),
            "from here",
            1_900_000_000,
        );
        write(&dir.path().join("savedata/same.sav"), "same", 1_700_000_000);
        write(
            &dir.path().join("savedata/only-here.sav"),
            "h",
            1_700_000_000,
        );

        let mut s = State::default();
        let out = sync(&drive, &spot(dir.path()), &mut s, None, &backups, 1)
            .await
            .unwrap();
        assert_eq!(out, Outcome::Ask(1));
        assert_eq!(s.ask, Some(1));
        // Nothing changed meanwhile.
        assert_eq!(read(&dir.path().join("savedata/slot1.sav")), "from here");
        assert!(drive.read("ichioshi/base/savedata/only-here.sav").is_none());

        // Drive's kept: this device's set aside, the rest merged.
        let out = sync(
            &drive,
            &spot(dir.path()),
            &mut s,
            Some(Keep::Drive),
            &backups,
            1_950_000_000,
        )
        .await
        .unwrap();
        assert_eq!(
            out,
            Outcome::Synced(Done {
                up: 1,
                down: 2,
                replaced: 1
            })
        );
        assert_eq!(s.ask, None);
        assert_eq!(read(&dir.path().join("savedata/slot1.sav")), "from drive");
        assert_eq!(read(&dir.path().join("savedata/only-drive.sav")), "d");
        assert_eq!(
            drive.read("ichioshi/base/savedata/only-here.sav").unwrap(),
            b"h"
        );
        assert_eq!(
            read(&s.kept.unwrap().join("ichioshi/base/savedata/slot1.sav")),
            "from here"
        );
    }

    #[tokio::test]
    async fn a_first_sync_can_keep_this_devices() {
        let drive = Fake::default();
        let dir = tempfile::tempdir().unwrap();
        drive.add(
            "ichioshi/base/savedata/slot1.sav",
            b"from drive",
            1_900_000_000,
        );
        write(
            &dir.path().join("savedata/slot1.sav"),
            "from here",
            1_700_000_000,
        );
        let mut s = State::default();
        let out = sync(
            &drive,
            &spot(dir.path()),
            &mut s,
            Some(Keep::Here),
            dir.path(),
            1,
        )
        .await
        .unwrap();
        assert_eq!(
            out,
            Outcome::Synced(Done {
                up: 1,
                down: 0,
                replaced: 0
            })
        );
        assert_eq!(
            drive.read("ichioshi/base/savedata/slot1.sav").unwrap(),
            b"from here"
        );
    }

    #[tokio::test]
    async fn nothing_outside_a_spot_or_its_folder() {
        let drive = Fake::default();
        let dir = tempfile::tempdir().unwrap();
        drive.add("ichioshi/base/savedata/../../evil.dll", b"x", 1);
        drive.add("ichioshi/base/other/x.sav", b"x", 1);
        drive.add("ichioshi/winAppData/x.sav", b"x", 1);
        let mut s = State::default();
        let out = sync(&drive, &spot(dir.path()), &mut s, None, dir.path(), 1)
            .await
            .unwrap();
        assert_eq!(out, Outcome::Synced(Done::default()));
        assert!(!dir.path().join("evil.dll").exists());
        assert!(!dir.path().join("other").exists());
    }

    #[tokio::test]
    async fn too_big_isnt_synced_unless_asked() {
        let drive = Fake::default();
        let dir = tempfile::tempdir().unwrap();
        let big = dir.path().join("savedata/shots.bin");
        std::fs::create_dir_all(big.parent().unwrap()).unwrap();
        std::fs::File::create(&big)
            .unwrap()
            .set_len(LIMIT + 1)
            .unwrap();
        let mut s = State::default();
        let e = sync(&drive, &spot(dir.path()), &mut s, None, dir.path(), 1)
            .await
            .unwrap_err();
        assert!(e.downcast_ref::<TooBig>().is_some());
        assert!(drive.read("ichioshi/base/savedata/shots.bin").is_none());
    }
}
