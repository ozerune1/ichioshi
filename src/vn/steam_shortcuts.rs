//! Steam's non-Steam games: a visual novel's game added to Steam's library
//! (on a Steam Deck), started there through Ichioshi (`--play-vn <id>`:
//! its saves, runner and playtime as when it's played from Ichioshi), its
//! cover as its picture.
//!
//! Steam keeps them in `userdata/<account>/config/shortcuts.vdf`, Valve's
//! binary KeyValues, and reads it when it starts: one added while Steam's
//! running shows once Steam restarts. Each has an app id Steam makes from
//! its program and name (CRC-32, the top bit set), by which its pictures
//! are found in `config/grid` ("<id>p.jpg": the portrait one, the library's
//! cover). The account's is the one signed in last (`config/
//! loginusers.vdf`), else each account's here.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use super::steam::Vdf;

/// A non-Steam game, as Ichioshi adds one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shortcut {
    /// Its name in Steam's library.
    pub name: String,
    /// Its program and the folder it starts in (unquoted).
    pub exe: PathBuf,
    pub start_dir: PathBuf,
    pub launch_options: String,
}

impl Shortcut {
    /// Its program as Steam writes it: in quotes.
    fn exe_said(&self) -> String {
        format!("\"{}\"", self.exe.display())
    }

    fn start_dir_said(&self) -> String {
        format!("\"{}\"", self.start_dir.display())
    }

    /// The app id Steam gives it.
    pub fn app_id(&self) -> u32 {
        app_id(&self.exe_said(), &self.name)
    }
}

/// The launch options of a visual novel's shortcut: Ichioshi plays it.
pub fn play_options(vn: u32) -> String {
    format!("--play-vn {vn}")
}

/// The app id Steam makes for a non-Steam game: CRC-32 of its program (as
/// written, quotes and all) and its name, the top bit set.
pub fn app_id(exe: &str, name: &str) -> u32 {
    let mut h = crc32fast::Hasher::new();
    h.update(exe.as_bytes());
    h.update(name.as_bytes());
    h.finalize() | 0x8000_0000
}

// ── Binary KeyValues ────────────────────────────────────────────────────

/// A binary KeyValues value. Keys and strings are kept as their bytes, and
/// the kinds Ichioshi doesn't change as they were, so what Steam wrote is
/// written back as it was.
#[derive(Clone, Debug, PartialEq)]
enum Value {
    Map(Vec<(Vec<u8>, Value)>),
    Str(Vec<u8>),
    Int(u32),
    /// Another fixed-size kind (a float, a pointer, a color, 64 bits): its
    /// type byte and bytes.
    Raw(u8, Vec<u8>),
}

const MAP: u8 = 0x00;
const STR: u8 = 0x01;
const INT: u8 = 0x02;
const END: u8 = 0x08;

/// A map's entries, up to its end.
fn read_map(b: &[u8], at: &mut usize) -> Result<Vec<(Vec<u8>, Value)>> {
    let mut out = Vec::new();
    loop {
        let kind = *b.get(*at).context("it ends early")?;
        *at += 1;
        if kind == END {
            return Ok(out);
        }
        let key = read_str(b, at)?;
        let value = match kind {
            MAP => Value::Map(read_map(b, at)?),
            STR => Value::Str(read_str(b, at)?),
            INT => {
                let bytes = b.get(*at..*at + 4).context("it ends early")?;
                *at += 4;
                Value::Int(u32::from_le_bytes(bytes.try_into()?))
            }
            0x03 | 0x04 | 0x06 | 0x07 | 0x0a => {
                let n = if matches!(kind, 0x07 | 0x0a) { 8 } else { 4 };
                let bytes = b.get(*at..*at + n).context("it ends early")?;
                *at += n;
                Value::Raw(kind, bytes.to_vec())
            }
            other => bail!("a kind of value Ichioshi doesn't know ({other:#04x})"),
        };
        out.push((key, value));
    }
}

/// A string, up to its NUL.
fn read_str(b: &[u8], at: &mut usize) -> Result<Vec<u8>> {
    let rest = b.get(*at..).context("it ends early")?;
    let n = rest.iter().position(|&c| c == 0).context("it ends early")?;
    *at += n + 1;
    Ok(rest[..n].to_vec())
}

fn write_map(out: &mut Vec<u8>, entries: &[(Vec<u8>, Value)]) {
    for (key, value) in entries {
        let kind = match value {
            Value::Map(_) => MAP,
            Value::Str(_) => STR,
            Value::Int(_) => INT,
            Value::Raw(k, _) => *k,
        };
        out.push(kind);
        out.extend_from_slice(key);
        out.push(0);
        match value {
            Value::Map(m) => write_map(out, m),
            Value::Str(s) => {
                out.extend_from_slice(s);
                out.push(0);
            }
            Value::Int(i) => out.extend_from_slice(&i.to_le_bytes()),
            Value::Raw(_, bytes) => out.extend_from_slice(bytes),
        }
    }
    out.push(END);
}

/// A shortcuts.vdf's list (empty: none yet).
fn read_file(bytes: &[u8]) -> Result<Vec<(Vec<u8>, Value)>> {
    if bytes.is_empty() {
        return Ok(vec![(b"shortcuts".to_vec(), Value::Map(Vec::new()))]);
    }
    let mut at = 0;
    let top = read_map(bytes, &mut at)?;
    Ok(top)
}

fn write_file(top: &[(Vec<u8>, Value)]) -> Vec<u8> {
    let mut out = Vec::new();
    write_map(&mut out, top);
    out
}

/// The list of shortcuts in a file's top (made if it has none).
fn list_of(top: &mut Vec<(Vec<u8>, Value)>) -> &mut Vec<(Vec<u8>, Value)> {
    let i = match top
        .iter()
        .position(|(k, v)| k.eq_ignore_ascii_case(b"shortcuts") && matches!(v, Value::Map(_)))
    {
        Some(i) => i,
        None => {
            top.push((b"shortcuts".to_vec(), Value::Map(Vec::new())));
            top.len() - 1
        }
    };
    match &mut top[i].1 {
        Value::Map(m) => m,
        _ => unreachable!(),
    }
}

/// A shortcut's string field (any case).
fn field<'a>(entry: &'a [(Vec<u8>, Value)], key: &str) -> Option<&'a [u8]> {
    entry.iter().find_map(|(k, v)| match v {
        Value::Str(s) if k.eq_ignore_ascii_case(key.as_bytes()) => Some(s.as_slice()),
        _ => None,
    })
}

fn app_id_of(entry: &[(Vec<u8>, Value)]) -> Option<u32> {
    entry.iter().find_map(|(k, v)| match v {
        Value::Int(i) if k.eq_ignore_ascii_case(b"appid") => Some(*i),
        _ => None,
    })
}

/// A shortcut as Steam writes one.
fn entry_of(s: &Shortcut) -> Vec<(Vec<u8>, Value)> {
    let text = |k: &str, v: &str| (k.as_bytes().to_vec(), Value::Str(v.as_bytes().to_vec()));
    let int = |k: &str, v: u32| (k.as_bytes().to_vec(), Value::Int(v));
    vec![
        int("appid", s.app_id()),
        text("AppName", &s.name),
        text("Exe", &s.exe_said()),
        text("StartDir", &s.start_dir_said()),
        text("icon", ""),
        text("ShortcutPath", ""),
        text("LaunchOptions", &s.launch_options),
        int("IsHidden", 0),
        int("AllowDesktopConfig", 1),
        int("AllowOverlay", 1),
        int("OpenVR", 0),
        int("Devkit", 0),
        text("DevkitGameID", ""),
        int("DevkitOverrideAppID", 0),
        int("LastPlayTime", 0),
        text("FlatpakAppID", ""),
        (b"tags".to_vec(), Value::Map(Vec::new())),
    ]
}

/// The visual novels Ichioshi added to `file`'s shortcuts (their launch
/// options say so), each with its app id.
pub fn vns(file: &Path) -> Vec<(u32, u32)> {
    let Ok(bytes) = std::fs::read(file) else {
        return Vec::new();
    };
    let Ok(mut top) = read_file(&bytes) else {
        return Vec::new();
    };
    (list_of(&mut top).iter())
        .filter_map(|(_, v)| {
            let Value::Map(e) = v else { return None };
            let options = std::str::from_utf8(field(e, "LaunchOptions")?).ok()?;
            let vn = options.trim().strip_prefix("--play-vn ")?.parse().ok()?;
            Some((vn, app_id_of(e)?))
        })
        .collect()
}

/// `s` put in `file`'s shortcuts: in place of the one with its launch
/// options (Ichioshi's for the same game, added before), else after the
/// others. Steam's file as it was is kept beside it
/// (shortcuts.vdf.ichioshi-backup); one Ichioshi can't read isn't touched.
/// Its app id.
pub fn add(file: &Path, s: &Shortcut) -> Result<u32> {
    let bytes = match std::fs::read(file) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(e).with_context(|| format!("couldn't read {}", file.display())),
    };
    let mut top = read_file(&bytes)
        .with_context(|| format!("couldn't read Steam's list of games ({})", file.display()))?;
    let list = list_of(&mut top);
    let entry = Value::Map(entry_of(s));
    let same = list.iter().position(|(_, v)| match v {
        Value::Map(e) => field(e, "LaunchOptions") == Some(s.launch_options.as_bytes()),
        _ => false,
    });
    match same {
        Some(i) => list[i].1 = entry,
        None => {
            let next = (list.iter())
                .filter_map(|(k, _)| std::str::from_utf8(k).ok()?.parse::<u32>().ok())
                .max()
                .map_or(0, |n| n + 1);
            list.push((next.to_string().into_bytes(), entry));
        }
    }
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    if !bytes.is_empty() {
        let backup = file.with_extension("vdf.ichioshi-backup");
        std::fs::write(&backup, &bytes)
            .with_context(|| format!("couldn't keep a copy of {}", file.display()))?;
    }
    let tmp = file.with_extension("vdf.ichioshi-new");
    std::fs::write(&tmp, write_file(&top))?;
    std::fs::rename(&tmp, file).with_context(|| format!("couldn't write {}", file.display()))?;
    Ok(s.app_id())
}

/// A game's cover as its picture in Steam's library (`grid/<id>p.jpg`, or
/// .png as the picture is), beside `file`.
pub fn put_cover(file: &Path, app_id: u32, picture: &[u8]) -> Result<PathBuf> {
    let ext = if picture.starts_with(b"\x89PNG") {
        "png"
    } else if picture.starts_with(&[0xff, 0xd8]) {
        "jpg"
    } else {
        bail!("its cover isn't a JPEG or PNG picture");
    };
    let grid = file.parent().context("no folder")?.join("grid");
    std::fs::create_dir_all(&grid)?;
    for other in ["png", "jpg"] {
        let _ = std::fs::remove_file(grid.join(format!("{app_id}p.{other}")));
    }
    let to = grid.join(format!("{app_id}p.{ext}"));
    std::fs::write(&to, picture)?;
    Ok(to)
}

// ── Where ───────────────────────────────────────────────────────────────

/// The shortcuts files of the Steam accounts under these Steam folders
/// (steam::roots): under each, the account signed in last's; with none
/// said, each account's.
pub fn files_under(roots: &[PathBuf]) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    let mut seen: Vec<PathBuf> = Vec::new();
    for root in roots {
        // (~/.steam/steam is often ~/.local/share/Steam, linked.)
        let Ok(real) = root.canonicalize() else {
            continue;
        };
        if seen.contains(&real) {
            continue;
        }
        seen.push(real);
        let users = root.join("userdata");
        let accounts: Vec<String> = match last_account(root) {
            Some(a) if users.join(&a).is_dir() => vec![a],
            _ => (std::fs::read_dir(&users).into_iter().flatten().flatten())
                .filter_map(|e| e.file_name().to_str().map(str::to_owned))
                .filter(|n| n.parse::<u64>().is_ok_and(|n| n != 0))
                .collect(),
        };
        for a in accounts {
            out.push(users.join(a).join("config").join("shortcuts.vdf"));
        }
    }
    out
}

/// The account signed in to Steam last (its folder's name: a SteamID's low
/// half), as `config/loginusers.vdf` says.
fn last_account(root: &Path) -> Option<String> {
    let text = std::fs::read_to_string(root.join("config/loginusers.vdf")).ok()?;
    let v = Vdf::parse(&text);
    let users = v.block("users")?;
    let mut fallback = None;
    for (id, user) in users.blocks() {
        let Ok(id) = id.parse::<u64>() else { continue };
        let account = (id & 0xffff_ffff).to_string();
        if user.text("MostRecent") == Some("1") {
            return Some(account);
        }
        fallback.get_or_insert(account);
    }
    fallback
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lamp() -> Shortcut {
        Shortcut {
            name: "Lamp Street".into(),
            exe: "/home/deck/.local/bin/ichioshi".into(),
            start_dir: "/home/deck/.local/bin".into(),
            launch_options: play_options(17),
        }
    }

    /// Steam's own list as it writes it: one non-Steam game, with a float
    /// and a 64-bit value Ichioshi doesn't change.
    fn steams_file() -> Vec<u8> {
        let mut b = Vec::new();
        b.extend(b"\x00shortcuts\x00");
        b.extend(b"\x000\x00");
        b.extend(b"\x02appid\x00");
        b.extend(0x9234_5678u32.to_le_bytes());
        b.extend(b"\x01AppName\x00Night Tide\x00");
        b.extend(b"\x01Exe\x00\"/usr/bin/night-tide\"\x00");
        b.extend(b"\x01LaunchOptions\x00\x00");
        b.extend(b"\x03Scale\x00");
        b.extend(1.5f32.to_le_bytes());
        b.extend(b"\x07Big\x00");
        b.extend(7u64.to_le_bytes());
        b.extend(b"\x00tags\x00\x010\x00favorite\x00\x08");
        b.extend(b"\x08");
        b.extend(b"\x08");
        b.extend(b"\x08");
        b
    }

    /// Steam's app id for a shortcut: as Steam ROM Manager and the like
    /// make it (the CRC-32 of the quoted program and the name, top bit
    /// set).
    #[test]
    fn its_app_id() {
        let mut h = crc32fast::Hasher::new();
        h.update(b"\"/home/deck/.local/bin/ichioshi\"Lamp Street");
        assert_eq!(lamp().app_id(), h.finalize() | 0x8000_0000);
        assert!(lamp().app_id() >= 0x8000_0000);
        assert_ne!(
            lamp().app_id(),
            Shortcut {
                name: "Night Tide".into(),
                ..lamp()
            }
            .app_id()
        );
    }

    /// Steam's file read and written back byte for byte.
    #[test]
    fn steams_file_kept_as_it_is() {
        let b = steams_file();
        let top = read_file(&b).unwrap();
        assert_eq!(write_file(&top), b);
        // (Something Ichioshi can't read: an error, not a guess.)
        assert!(read_file(&b[..b.len() - 3]).is_err());
        assert!(read_file(b"\x00shortcuts\x00\x05wide\x00").is_err());
    }

    /// A game added after Steam's own, once: added again, it's put in its
    /// own place; found by its launch options; Steam's file kept beside.
    #[test]
    fn a_game_added_to_steams_list() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("config/shortcuts.vdf");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, steams_file()).unwrap();
        let id = add(&file, &lamp()).unwrap();
        assert_eq!(id, lamp().app_id());
        assert_eq!(vns(&file), [(17, id)]);
        assert_eq!(
            std::fs::read(file.with_extension("vdf.ichioshi-backup")).unwrap(),
            steams_file()
        );
        let mut top = read_file(&std::fs::read(&file).unwrap()).unwrap();
        let list = list_of(&mut top).clone();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].0, b"0");
        assert_eq!(list[1].0, b"1");
        let Value::Map(e) = &list[1].1 else { panic!() };
        assert_eq!(field(e, "AppName"), Some(&b"Lamp Street"[..]));
        assert_eq!(
            field(e, "Exe"),
            Some(&b"\"/home/deck/.local/bin/ichioshi\""[..])
        );
        assert_eq!(
            field(e, "StartDir"),
            Some(&b"\"/home/deck/.local/bin\""[..])
        );
        assert_eq!(field(e, "LaunchOptions"), Some(&b"--play-vn 17"[..]));
        assert_eq!(app_id_of(e), Some(id));
        // Steam's own game: as it was.
        let mut steams = read_file(&steams_file()).unwrap();
        assert_eq!(list[0], list_of(&mut steams)[0]);
        // Added again (its name changed): in its own place.
        let renamed = Shortcut {
            name: "Lamp Street Remastered".into(),
            ..lamp()
        };
        let id2 = add(&file, &renamed).unwrap();
        assert_ne!(id2, id);
        let mut top = read_file(&std::fs::read(&file).unwrap()).unwrap();
        assert_eq!(list_of(&mut top).len(), 2);
        assert_eq!(vns(&file), [(17, id2)]);
    }

    /// No list yet: one made; a list Ichioshi can't read: left alone.
    #[test]
    fn no_list_yet_or_one_unread() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("userdata/5/config/shortcuts.vdf");
        add(&file, &lamp()).unwrap();
        assert_eq!(vns(&file), [(17, lamp().app_id())]);
        assert!(!file.with_extension("vdf.ichioshi-backup").exists());
        let odd = b"\x00shortcuts\x00\x05wide\x00".to_vec();
        std::fs::write(&file, &odd).unwrap();
        assert!(add(&file, &lamp()).is_err());
        assert_eq!(std::fs::read(&file).unwrap(), odd);
    }

    /// The cover as the library's picture, by what kind of picture it is.
    #[test]
    fn its_cover_in_steams_library() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("config/shortcuts.vdf");
        let jpg = put_cover(&file, 2_200_000_001, b"\xff\xd8\xff\xe0jpeg").unwrap();
        assert_eq!(jpg, dir.path().join("config/grid/2200000001p.jpg"));
        let png = put_cover(&file, 2_200_000_001, b"\x89PNG\r\n").unwrap();
        assert_eq!(png.file_name().unwrap(), "2200000001p.png");
        assert!(!jpg.exists());
        assert!(put_cover(&file, 1, b"<html>").is_err());
    }

    /// The account signed in last, else each account here; a Steam folder
    /// linked to another, once.
    #[test]
    fn whose_list() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Steam");
        for a in ["0", "1001", "1002"] {
            std::fs::create_dir_all(root.join("userdata").join(a)).unwrap();
        }
        let mut files = files_under(std::slice::from_ref(&root));
        files.sort();
        assert_eq!(
            files,
            [
                root.join("userdata/1001/config/shortcuts.vdf"),
                root.join("userdata/1002/config/shortcuts.vdf")
            ]
        );
        std::fs::create_dir_all(root.join("config")).unwrap();
        let low = 76_561_197_960_266_730u64 & 0xffff_ffff;
        assert_eq!(low, 1002);
        std::fs::write(
            root.join("config/loginusers.vdf"),
            r#""users" { "76561197960266729" { "AccountName" "a" "MostRecent" "0" }
                "76561197960266730" { "AccountName" "b" "MostRecent" "1" } }"#,
        )
        .unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&root, dir.path().join("linked")).unwrap();
        let roots = [root.clone(), dir.path().join("linked")];
        assert_eq!(
            files_under(&roots),
            [root.join("userdata/1002/config/shortcuts.vdf")]
        );
    }
}
