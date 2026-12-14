//! Where Ichioshi keeps the library on a phone: the shared storage's
//! Documents/Ichioshi, with a folder for each kind (Anime, Manga, Novels,
//! Visual novels) and Downloads for what's still downloading.
//!
//! A `.nomedia` file in Documents/Ichioshi keeps it all out of the
//! phone's gallery and media apps: Android's media store files what's
//! under it as plain files, never as photos or videos.
//!
//! Why there: Android lets an app make files of every kind in Documents
//! (and Download) without a permission; a folder of its own at the top of
//! the storage would need "All files access", given by hand in Settings.
//! The app's own storage (Android/data) is hidden too, but it's deleted
//! with the app, other apps and file managers can't open it, and getting
//! there from Download would mean copying the whole library, not moving it.
//!
//! Until 0.5.96 it was Download/Ichioshi, the anime folder called
//! "Library". The first start since moves it all across, and changes the
//! paths in Ichioshi's state (the library, downloads in progress, the
//! settings) to match. (Plain std, so its tests run on any computer.)

use std::path::{Path, PathBuf};

/// The folder in the shared storage, under Documents.
pub const ROOT: [&str; 2] = ["Documents", "Ichioshi"];
/// Where it was, under Download.
pub const OLD_ROOT: [&str; 2] = ["Download", "Ichioshi"];

/// The folders as they were named there, and as they are now.
pub const FOLDERS: [(&str, &str); 5] = [
    ("Library", "Anime"),
    ("Manga", "Manga"),
    ("Novels", "Novels"),
    ("Visual novels", "Visual novels"),
    ("Downloads", "Downloads"),
];

/// The file that keeps a folder (and all under it) out of the gallery.
pub const NO_MEDIA: &str = ".nomedia";

/// The library's folders, given where they are (the root).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folders {
    pub root: PathBuf,
    pub anime: PathBuf,
    pub manga: PathBuf,
    pub downloads: PathBuf,
}

impl Folders {
    /// The folders in Documents/Ichioshi.
    pub fn new(storage: &Path) -> Self {
        let root = join(storage, &ROOT);
        Self {
            anime: root.join("Anime"),
            manga: root.join("Manga"),
            downloads: root.join("Downloads"),
            root,
        }
    }

    /// The folders as they were, in Download/Ichioshi (until they're moved).
    pub fn old(storage: &Path) -> Self {
        let root = join(storage, &OLD_ROOT);
        Self {
            anime: root.join("Library"),
            manga: root.join("Manga"),
            downloads: root.join("Downloads"),
            root,
        }
    }
}

/// What the move did.
#[derive(Debug, PartialEq, Eq)]
pub enum Moved {
    /// Nothing there to move (a new phone, or moved before).
    Nothing,
    /// Moved, with this many of Ichioshi's state files changed to say so.
    Done { state_files: usize },
    /// Not moved: everything's left where it was (and it's tried again
    /// next time).
    Failed(String),
}

/// What [`prepare`] found and did.
#[derive(Debug)]
pub struct Prepared {
    /// The folders to use.
    pub folders: Folders,
    pub moved: Moved,
    /// The folder whose media store rows should be looked at again (the
    /// root, just made hidden, or with files just moved in): `None`, none.
    pub rescan: Option<PathBuf>,
}

/// The library's folders, from Download/Ichioshi moved into
/// Documents/Ichioshi first if they're still there, and the paths in the
/// state folder changed to match; the folder used hidden from the gallery
/// (`.nomedia`). All or nothing: if anything can't be moved (or the state
/// can't be written), what was moved goes back, the state is left as it
/// was, and the old folders are the ones used (hidden too). Nothing's ever
/// deleted but folders the move left empty.
pub fn prepare(storage: &Path, state_dir: &Path) -> Prepared {
    let old_root = join(storage, &OLD_ROOT);
    let root = join(storage, &ROOT);
    let root_was_there = root.exists();
    // Hidden before anything's moved in.
    let mut hidden_now = hide(&root);
    let moved = move_root(&old_root, &root, state_dir);
    let folders = match moved {
        Moved::Failed(_) => {
            // (What the attempt made, gone again.)
            if !root_was_there && only_no_media(&root) {
                let _ = std::fs::remove_file(root.join(NO_MEDIA));
                let _ = std::fs::remove_dir(&root);
            }
            Folders::old(storage)
        }
        _ => Folders::new(storage),
    };
    if !matches!(moved, Moved::Done { .. }) && folders.root != root {
        hidden_now = hide(&folders.root);
    }
    let rescan = (hidden_now || matches!(moved, Moved::Done { .. }))
        .then(|| folders.root.clone())
        .filter(|r| r.is_dir());
    Prepared {
        folders,
        moved,
        rescan,
    }
}

/// `.nomedia` put in `dir` (made if need be) if it isn't there: whether it
/// was put there now.
fn hide(dir: &Path) -> bool {
    let file = dir.join(NO_MEDIA);
    if file.exists() {
        return false;
    }
    std::fs::create_dir_all(dir).is_ok() && std::fs::write(&file, b"").is_ok()
}

/// Whether `dir` holds `.nomedia` and nothing else.
fn only_no_media(dir: &Path) -> bool {
    std::fs::read_dir(dir).is_ok_and(|entries| {
        entries
            .flatten()
            .all(|e| e.file_name() == std::ffi::OsStr::new(NO_MEDIA))
    })
}

fn join(base: &Path, parts: &[&str]) -> PathBuf {
    parts.iter().fold(base.to_owned(), |p, part| p.join(part))
}

/// One step taken, to undo if a later one fails.
enum Step {
    Renamed { from: PathBuf, to: PathBuf },
    MadeDir(PathBuf),
}

fn undo(steps: Vec<Step>) {
    for step in steps.into_iter().rev() {
        match step {
            Step::Renamed { from, to } => {
                let _ = std::fs::rename(&to, &from);
            }
            Step::MadeDir(dir) => {
                let _ = std::fs::remove_dir(&dir);
            }
        }
    }
}

fn move_root(old_root: &Path, root: &Path, state_dir: &Path) -> Moved {
    let pending: Vec<(PathBuf, PathBuf)> = FOLDERS
        .iter()
        .map(|(was, is)| (old_root.join(was), root.join(is)))
        .filter(|(from, _)| from.exists())
        .collect();
    if pending.is_empty() {
        // Left empty (by an earlier move): gone.
        remove_old_root(old_root);
        return Moved::Nothing;
    }
    // The state as it'll be, read before anything moves.
    let state = match rewritten_state(state_dir, old_root, root) {
        Ok(s) => s,
        Err(e) => return Moved::Failed(format!("reading Ichioshi's state: {e}")),
    };
    let mut steps = Vec::new();
    for (from, to) in &pending {
        if let Err(e) = move_tree(from, to, &mut steps) {
            undo(steps);
            return Moved::Failed(format!("moving {}: {e}", from.display()));
        }
    }
    let mut written: Vec<(PathBuf, String)> = Vec::new();
    for (file, before, after) in &state {
        if let Err(e) = write_atomically(file, after) {
            for (file, before) in written {
                let _ = write_atomically(&file, &before);
            }
            undo(steps);
            return Moved::Failed(format!("writing {}: {e}", file.display()));
        }
        written.push((file.clone(), before.clone()));
    }
    // What the move left: empty folders (never a file).
    for (from, _) in &pending {
        remove_empty_dirs(from);
    }
    remove_old_root(old_root);
    Moved::Done {
        state_files: state.len(),
    }
}

/// The old folder removed if nothing's left in it (but a `.nomedia` a
/// failed move left).
fn remove_old_root(old_root: &Path) {
    if only_no_media(old_root) {
        let _ = std::fs::remove_file(old_root.join(NO_MEDIA));
    }
    let _ = std::fs::remove_dir(old_root);
}

/// `from` moved to `to`: in one rename when it can, else (Android may say
/// no to a folder, or `to` is already there) what's in it one by one.
/// A file already at `to` stops the move: nothing's replaced.
fn move_tree(from: &Path, to: &Path, steps: &mut Vec<Step>) -> std::io::Result<()> {
    let is_dir = std::fs::symlink_metadata(from)?.is_dir();
    if std::fs::symlink_metadata(to).is_err() {
        if let Some(parent) = to.parent() {
            make_dirs(parent, steps)?;
        }
        match std::fs::rename(from, to) {
            Ok(()) => {
                steps.push(Step::Renamed {
                    from: from.to_owned(),
                    to: to.to_owned(),
                });
                return Ok(());
            }
            Err(e) if !is_dir => return Err(e),
            Err(_) => {
                std::fs::create_dir(to)?;
                steps.push(Step::MadeDir(to.to_owned()));
            }
        }
    } else if !is_dir || !to.is_dir() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            format!("{} is already there", to.display()),
        ));
    }
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        move_tree(&entry.path(), &to.join(entry.file_name()), steps)?;
    }
    Ok(())
}

/// `dir` and the folders above it made, each noted to undo.
fn make_dirs(dir: &Path, steps: &mut Vec<Step>) -> std::io::Result<()> {
    if dir.is_dir() {
        return Ok(());
    }
    if let Some(parent) = dir.parent() {
        make_dirs(parent, steps)?;
    }
    std::fs::create_dir(dir)?;
    steps.push(Step::MadeDir(dir.to_owned()));
    Ok(())
}

/// Empty folders removed, from the bottom up (a folder still holding a
/// file stays, with the folders above it).
fn remove_empty_dirs(dir: &Path) {
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                remove_empty_dirs(&entry.path());
            }
        }
    }
    let _ = std::fs::remove_dir(dir);
}

/// Folders in the state folder never looked in: big, and holding no paths
/// of the library's (caches, the games' runtime and Wine prefixes).
const NOT_STATE: [&str; 11] = [
    "cache",
    "images",
    "tools",
    "update",
    "runtime",
    "imagefs",
    "wine-prefixes",
    "locale-remulator",
    "gamescope",
    "reshade",
    "profiles",
];

/// The state files (JSON, RON) that name the old folders: each with what
/// it holds now and what it will.
fn rewritten_state(
    state_dir: &Path,
    old_root: &Path,
    root: &Path,
) -> std::io::Result<Vec<(PathBuf, String, String)>> {
    let mut files = Vec::new();
    state_files(state_dir, 0, &mut files);
    let mut out = Vec::new();
    for file in files {
        let Ok(text) = std::fs::read_to_string(&file) else {
            continue;
        };
        let after = rewrite_paths(&text, old_root, root);
        if after != text {
            out.push((file, text, after));
        }
    }
    Ok(out)
}

fn state_files(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    const DEEPEST: usize = 3;
    const BIGGEST: u64 = 64 << 20;
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            let name = entry.file_name();
            if depth < DEEPEST && !NOT_STATE.iter().any(|n| name == *n) {
                state_files(&path, depth + 1, out);
            }
        } else if kind.is_file()
            && path.extension().is_some_and(|e| e == "json" || e == "ron")
            && entry.metadata().is_ok_and(|m| m.len() <= BIGGEST)
        {
            out.push(path);
        }
    }
}

/// Paths in `text` under the old folders made the new ones' (the anime
/// folder's new name too): a path is the old one followed by `/`, a quote
/// or the end. As JSON (or RON) writes them, and as Android's own JSON
/// does (`\/`).
pub fn rewrite_paths(text: &str, old_root: &Path, root: &Path) -> String {
    let (old_root, root) = (old_root.to_string_lossy(), root.to_string_lossy());
    let mut text = text.to_owned();
    for escaped in [false, true] {
        let spell = |s: &str| {
            if escaped {
                s.replace('/', "\\/")
            } else {
                s.to_owned()
            }
        };
        let sep = spell("/");
        for (was, is) in FOLDERS {
            text = replace_path(
                &text,
                &spell(&format!("{old_root}/{was}")),
                &spell(&format!("{root}/{is}")),
                &sep,
            );
        }
        text = replace_path(&text, &spell(&old_root), &spell(&root), &sep);
    }
    text
}

/// `from` replaced by `to` where it's a whole path (or a path's start).
fn replace_path(text: &str, from: &str, to: &str, sep: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find(from) {
        let after = &rest[i + from.len()..];
        let whole = after.is_empty()
            || after.starts_with(sep)
            || after.starts_with('"')
            || after.starts_with('\'');
        out.push_str(&rest[..i]);
        out.push_str(if whole { to } else { from });
        rest = after;
    }
    out.push_str(rest);
    out
}

fn write_atomically(path: &Path, text: &str) -> std::io::Result<()> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".moving");
    let tmp = PathBuf::from(tmp);
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "ichioshi-phone-storage-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    /// A phone as 0.5.96 left it: the library and its state.
    fn old_phone(name: &str) -> (PathBuf, PathBuf, PathBuf) {
        let base = temp(name);
        let storage = base.join("storage");
        let state = base.join("state");
        let old = storage.join("Download/Ichioshi");
        write(&old.join("Library/Lamp Street/Lamp Street - 01.mkv"), "ep1");
        write(&old.join("Library/Remuxed/Night Tide/02.mkv"), "ep2");
        write(&old.join("Manga/Ink Road/Ch. 1.cbz"), "ch1");
        write(&old.join("Visual novels/Paper Moon/game.exe"), "game");
        write(&old.join("Downloads/partial.mkv.part"), "part");
        std::fs::create_dir_all(old.join("Novels")).unwrap();
        let o = old.display();
        write(
            &state.join("settings.json"),
            &format!(
                "{{\"download_dir\":\"{o}/Downloads\",\"library_dir\":\"{o}/Library\",\"manga_dir\":\"{o}/Manga\"}}"
            ),
        );
        write(
            &state.join("library.json"),
            &format!("{{\"folder\":\"{o}/Library/Lamp Street\",\"key\":\"folder:{o}/Library\"}}"),
        );
        write(
            &state.join("session/session.json"),
            &format!("{{\"output_folder\":\"{o}/Downloads\"}}"),
        );
        write(
            &state.join("wine-prefixes/a/user.json"),
            &format!("{{\"x\":\"{o}/Library\"}}"),
        );
        (base, storage, state)
    }

    #[test]
    fn the_library_moves_to_documents() {
        let (base, storage, state) = old_phone("moves");
        let p = prepare(&storage, &state);
        assert_eq!(p.moved, Moved::Done { state_files: 3 });
        assert_eq!(p.folders, Folders::new(&storage));
        let new = storage.join("Documents/Ichioshi");
        assert_eq!(p.rescan.as_deref(), Some(new.as_path()));
        assert!(new.join(".nomedia").is_file(), "hidden from the gallery");
        let read = |p: &str| std::fs::read_to_string(new.join(p)).unwrap();
        assert_eq!(read("Anime/Lamp Street/Lamp Street - 01.mkv"), "ep1");
        assert_eq!(read("Anime/Remuxed/Night Tide/02.mkv"), "ep2");
        assert_eq!(read("Manga/Ink Road/Ch. 1.cbz"), "ch1");
        assert_eq!(read("Visual novels/Paper Moon/game.exe"), "game");
        assert_eq!(read("Downloads/partial.mkv.part"), "part");
        assert!(new.join("Novels").is_dir());
        assert!(!storage.join("Download/Ichioshi").exists());
        assert!(storage.join("Download").is_dir(), "Download itself stays");
        let n = new.display();
        assert_eq!(
            std::fs::read_to_string(state.join("settings.json")).unwrap(),
            format!(
                "{{\"download_dir\":\"{n}/Downloads\",\"library_dir\":\"{n}/Anime\",\"manga_dir\":\"{n}/Manga\"}}"
            )
        );
        assert_eq!(
            std::fs::read_to_string(state.join("library.json")).unwrap(),
            format!("{{\"folder\":\"{n}/Anime/Lamp Street\",\"key\":\"folder:{n}/Anime\"}}")
        );
        assert_eq!(
            std::fs::read_to_string(state.join("session/session.json")).unwrap(),
            format!("{{\"output_folder\":\"{n}/Downloads\"}}")
        );
        // (Never looked in.)
        assert!(
            std::fs::read_to_string(state.join("wine-prefixes/a/user.json"))
                .unwrap()
                .contains("Download/Ichioshi")
        );
        // Once moved, it stays put.
        let again = prepare(&storage, &state);
        assert_eq!(again.moved, Moved::Nothing);
        assert_eq!(again.rescan, None);
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn a_new_phone_starts_in_documents() {
        let base = temp("new");
        let storage = base.join("storage");
        let Prepared {
            folders,
            moved,
            rescan,
        } = prepare(&storage, &base.join("state"));
        assert_eq!(moved, Moved::Nothing);
        let root = storage.join("Documents/Ichioshi");
        assert!(root.join(".nomedia").is_file(), "hidden from the start");
        assert_eq!(rescan, Some(root));
        assert_eq!(folders.anime, storage.join("Documents/Ichioshi/Anime"));
        assert_eq!(folders.manga, storage.join("Documents/Ichioshi/Manga"));
        assert_eq!(
            folders.downloads,
            storage.join("Documents/Ichioshi/Downloads")
        );
        std::fs::remove_dir_all(&base).unwrap();
    }

    /// A file already where one would go: nothing moves, nothing's lost,
    /// and the old folders stay in use.
    #[test]
    fn a_clash_leaves_everything_as_it_was() {
        let (base, storage, state) = old_phone("clash");
        write(
            &storage.join("Documents/Ichioshi/Manga/Ink Road/Ch. 1.cbz"),
            "someone else's",
        );
        let settings_before = std::fs::read_to_string(state.join("settings.json")).unwrap();
        let Prepared {
            folders,
            moved,
            rescan,
        } = prepare(&storage, &state);
        assert!(matches!(moved, Moved::Failed(_)), "{moved:?}");
        assert_eq!(folders, Folders::old(&storage));
        let old = storage.join("Download/Ichioshi");
        // Where it stays, hidden all the same.
        assert!(old.join(".nomedia").is_file());
        assert_eq!(rescan, Some(old.clone()));
        let read = |p: &Path| std::fs::read_to_string(p).unwrap();
        assert_eq!(
            read(&old.join("Library/Lamp Street/Lamp Street - 01.mkv")),
            "ep1"
        );
        assert_eq!(read(&old.join("Manga/Ink Road/Ch. 1.cbz")), "ch1");
        assert_eq!(read(&old.join("Downloads/partial.mkv.part")), "part");
        assert!(old.join("Novels").is_dir());
        assert_eq!(
            read(&storage.join("Documents/Ichioshi/Manga/Ink Road/Ch. 1.cbz")),
            "someone else's"
        );
        assert!(!storage.join("Documents/Ichioshi/Anime").exists());
        assert_eq!(read(&state.join("settings.json")), settings_before);
        std::fs::remove_dir_all(&base).unwrap();
    }

    /// Moved once the clash is gone, the old folder (and its `.nomedia`)
    /// with it.
    #[test]
    fn tried_again_next_start() {
        let (base, storage, state) = old_phone("again");
        let clash = storage.join("Documents/Ichioshi/Manga/Ink Road/Ch. 1.cbz");
        write(&clash, "someone else's");
        assert!(matches!(prepare(&storage, &state).moved, Moved::Failed(_)));
        std::fs::remove_file(&clash).unwrap();
        assert!(matches!(
            prepare(&storage, &state).moved,
            Moved::Done { .. }
        ));
        assert!(!storage.join("Download/Ichioshi").exists());
        std::fs::remove_dir_all(&base).unwrap();
    }

    /// A file where the new folder would go: nothing moves.
    #[test]
    fn a_file_in_the_way_stops_the_move() {
        let (base, storage, state) = old_phone("file");
        write(&storage.join("Documents/Ichioshi"), "not a folder");
        let p = prepare(&storage, &state);
        assert!(matches!(p.moved, Moved::Failed(_)), "{:?}", p.moved);
        assert_eq!(p.folders, Folders::old(&storage));
        assert_eq!(
            std::fs::read_to_string(storage.join("Documents/Ichioshi")).unwrap(),
            "not a folder"
        );
        assert!(
            storage
                .join("Download/Ichioshi/Library/Lamp Street")
                .is_dir()
        );
        std::fs::remove_dir_all(&base).unwrap();
    }

    /// Something already in Documents/Ichioshi's folders: what's moved goes
    /// in beside it.
    #[test]
    fn folders_already_there_are_merged() {
        let (base, storage, state) = old_phone("merge");
        write(
            &storage.join("Documents/Ichioshi/Manga/Other/Ch. 9.cbz"),
            "ch9",
        );
        let moved = prepare(&storage, &state).moved;
        assert!(matches!(moved, Moved::Done { .. }), "{moved:?}");
        let new = storage.join("Documents/Ichioshi/Manga");
        assert!(new.join("Other/Ch. 9.cbz").is_file());
        assert!(new.join("Ink Road/Ch. 1.cbz").is_file());
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn only_whole_paths_change() {
        let old = Path::new("/s/Download/Ichioshi");
        let new = Path::new("/s/Documents/Ichioshi");
        let text = r#"["/s/Download/Ichioshi/Library", "/s/Download/Ichioshi/Library2/x", "/s/Download/Ichioshi", "/s/Download/Ichioshi/Manga/a", "\/s\/Download\/Ichioshi\/Library\/b", "/s/Download/IchioshiX"]"#;
        assert_eq!(
            rewrite_paths(text, old, new),
            r#"["/s/Documents/Ichioshi/Anime", "/s/Documents/Ichioshi/Library2/x", "/s/Documents/Ichioshi", "/s/Documents/Ichioshi/Manga/a", "\/s\/Documents\/Ichioshi\/Anime\/b", "/s/Download/IchioshiX"]"#
        );
    }
}
