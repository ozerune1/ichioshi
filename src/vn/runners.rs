//! What runs Windows games on Linux: Wine (the system's, or a portable build
//! of Kron4ek's) or Proton (Steam's, or a community build: GE's, CachyOS's),
//! found where Steam, Lutris, Heroic and Ichioshi keep them, or downloaded
//! from their releases on GitHub.
//!
//! Each game has one prefix, whatever runs it. Proton keeps its prefix in a
//! "pfx" folder of its own: the prefix gets a "pfx" link to itself (as
//! umu-launcher does), so Proton uses the same one. Proton's Windows user is
//! always "steamuser": a new prefix's user is that under Wine too, and an
//! older one's (Wine's, your Linux name) gets a "steamuser" link to it, so a
//! game's saves stay put when what runs it changes.

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;

use anyhow::{Context, Result, bail};

use super::gog::Progress;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Wine,
    Proton,
}

/// Where a runner came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// Downloaded by Ichioshi.
    Ichioshi,
    Steam,
    /// The system's (installed with its package manager).
    System,
    Lutris,
    Heroic,
}

impl Source {
    fn label(self) -> &'static str {
        match self {
            Source::Ichioshi => "Ichioshi",
            Source::Steam => "Steam",
            Source::System => "system",
            Source::Lutris => "Lutris",
            Source::Heroic => "Heroic",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Runner {
    pub kind: Kind,
    /// Its name ("GE-Proton11-15", "Wine 11.0").
    pub name: String,
    /// Wine's program, or Proton's folder (with its "proton" script).
    pub path: PathBuf,
    pub source: Source,
}

impl fmt::Display for Runner {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} · {}", self.name, self.source.label())
    }
}

/// Where runners are looked for.
pub struct Places {
    pub home: PathBuf,
    /// $PATH's folders (the system's Wine, umu-launcher).
    pub path: Vec<PathBuf>,
    /// Ichioshi's own (downloaded) runners' folder.
    pub own: PathBuf,
    /// Compatibility tools installed for all users (Proton-GE's and
    /// Proton-CachyOS's packages put them there).
    pub shared: Vec<PathBuf>,
}

impl Places {
    /// This computer's, Ichioshi's runners being in `own`.
    pub fn here(own: &Path) -> Self {
        Places {
            home: dirs::home_dir().unwrap_or_default(),
            path: std::env::var_os("PATH")
                .map(|p| std::env::split_paths(&p).collect())
                .unwrap_or_default(),
            own: own.to_owned(),
            shared: vec![
                "/usr/share/steam/compatibilitytools.d".into(),
                "/usr/local/share/steam/compatibilitytools.d".into(),
            ],
        }
    }

    /// A program in $PATH.
    pub fn program(&self, name: &str) -> Option<PathBuf> {
        self.path.iter().map(|d| d.join(name)).find(|p| p.is_file())
    }

    /// Steam's folders here (its native and Flatpak installs).
    fn steam_roots(&self) -> Vec<PathBuf> {
        let mut roots: Vec<PathBuf> = Vec::new();
        for r in [
            ".steam/root",
            ".steam/steam",
            ".local/share/Steam",
            ".var/app/com.valvesoftware.Steam/data/Steam",
            ".var/app/com.valvesoftware.Steam/.local/share/Steam",
        ] {
            let p = self.home.join(r);
            if p.is_dir() {
                let real = p.canonicalize().unwrap_or(p);
                if !roots.contains(&real) {
                    roots.push(real);
                }
            }
        }
        roots
    }

    /// Steam's folder, when Steam's installed (Proton is told where it is).
    pub fn steam_root(&self) -> Option<PathBuf> {
        self.steam_roots().into_iter().next()
    }
}

/// The Proton builds in `dir`'s folders (each with its "proton" script).
fn protons_in(dir: &Path, source: Source, only_named_proton: bool, out: &mut Vec<Runner>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let folder = e.path();
        let name = e.file_name().to_string_lossy().into_owned();
        if only_named_proton && !name.to_lowercase().contains("proton") {
            continue;
        }
        if folder.join("proton").is_file() {
            out.push(Runner {
                kind: Kind::Proton,
                name: display_name(&folder).unwrap_or(name),
                path: folder,
                source,
            });
        }
    }
}

/// The Wine builds in `dir`'s folders (each with its bin/wine).
fn wines_in(dir: &Path, source: Source, out: &mut Vec<Runner>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let wine = e.path().join("bin/wine");
        if wine.is_file() {
            out.push(Runner {
                kind: Kind::Wine,
                name: e.file_name().to_string_lossy().into_owned(),
                path: wine,
                source,
            });
        }
    }
}

/// A compatibility tool's name, as its compatibilitytool.vdf gives it.
fn display_name(folder: &Path) -> Option<String> {
    let vdf = std::fs::read_to_string(folder.join("compatibilitytool.vdf")).ok()?;
    vdf.lines()
        .find_map(|l| quoted_pair(l, "display_name"))
        .filter(|n| !n.is_empty())
}

/// A Steam library's other libraries (its libraryfolders.vdf's "path"s).
fn libraries(root: &Path) -> Vec<PathBuf> {
    let vdf =
        std::fs::read_to_string(root.join("steamapps/libraryfolders.vdf")).unwrap_or_default();
    vdf.lines()
        .filter_map(|l| quoted_pair(l, "path"))
        .map(PathBuf::from)
        .collect()
}

/// A VDF line's value, when its key is `key` (`"key"  "value"`).
fn quoted_pair(line: &str, key: &str) -> Option<String> {
    let mut parts = line.split('"').skip(1).step_by(2);
    if parts.next()? != key {
        return None;
    }
    parts.next().map(str::to_owned)
}

/// The system's Wine's version ("wine-11.0" → "11.0").
fn wine_version(wine: &Path) -> Option<String> {
    let out = std::process::Command::new(wine)
        .arg("--version")
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    let v = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    let v = v.strip_prefix("wine-").unwrap_or(&v).to_owned();
    (!v.is_empty()).then_some(v)
}

/// Whether umu-launcher is here (Proton then runs in Steam's runtime).
pub fn umu_here() -> bool {
    Places::here(Path::new("")).program("umu-run").is_some()
}

/// Every runner here: Ichioshi's, Steam's, the system's, Lutris's,
/// Heroic's (newest first within each).
pub fn find(p: &Places) -> Vec<Runner> {
    let mut groups: Vec<Vec<Runner>> = Vec::new();

    let mut own = Vec::new();
    protons_in(&p.own, Source::Ichioshi, false, &mut own);
    wines_in(&p.own, Source::Ichioshi, &mut own);
    groups.push(own);

    let mut steam = Vec::new();
    for root in p.steam_roots() {
        protons_in(
            &root.join("compatibilitytools.d"),
            Source::Steam,
            false,
            &mut steam,
        );
        let mut libs = vec![root.clone()];
        libs.extend(libraries(&root));
        for lib in libs {
            protons_in(
                &lib.join("steamapps/common"),
                Source::Steam,
                true,
                &mut steam,
            );
        }
    }
    for dir in &p.shared {
        protons_in(dir, Source::System, false, &mut steam);
    }
    groups.push(steam);

    let mut system = Vec::new();
    if let Some(wine) = p.program("wine").or_else(|| p.program("wine64")) {
        system.push(Runner {
            kind: Kind::Wine,
            name: wine_version(&wine).map_or("Wine".into(), |v| format!("Wine {v}")),
            path: wine,
            source: Source::System,
        });
    }
    groups.push(system);

    let mut lutris = Vec::new();
    let l = p.home.join(".local/share/lutris/runners");
    wines_in(&l.join("wine"), Source::Lutris, &mut lutris);
    protons_in(&l.join("proton"), Source::Lutris, false, &mut lutris);
    groups.push(lutris);

    let mut heroic = Vec::new();
    for h in [
        ".config/heroic/tools",
        ".var/app/com.heroicgameslauncher.hgl/config/heroic/tools",
    ] {
        let h = p.home.join(h);
        wines_in(&h.join("wine"), Source::Heroic, &mut heroic);
        protons_in(&h.join("proton"), Source::Heroic, false, &mut heroic);
    }
    groups.push(heroic);

    let mut all: Vec<Runner> = Vec::new();
    for mut g in groups {
        g.sort_by(|a, b| natural(&b.name, &a.name));
        for r in g {
            let real = r.path.canonicalize().unwrap_or_else(|_| r.path.clone());
            if !all
                .iter()
                .any(|o| o.path.canonicalize().unwrap_or_else(|_| o.path.clone()) == real)
            {
                all.push(r);
            }
        }
    }
    all
}

/// Names compared with their numbers as numbers ("Proton10-9" before
/// "Proton10-25").
fn natural(a: &str, b: &str) -> std::cmp::Ordering {
    fn parts(s: &str) -> Vec<Result<u64, String>> {
        let mut out = Vec::new();
        let mut cur = String::new();
        let mut digits = false;
        for c in s.chars() {
            if c.is_ascii_digit() != digits && !cur.is_empty() {
                out.push(if digits {
                    cur.parse().map_err(|_| cur.clone())
                } else {
                    Err(cur.to_lowercase())
                });
                cur.clear();
            }
            digits = c.is_ascii_digit();
            cur.push(c);
        }
        if !cur.is_empty() {
            out.push(if digits {
                cur.parse().map_err(|_| cur.clone())
            } else {
                Err(cur.to_lowercase())
            });
        }
        out
    }
    let (a, b) = (parts(a), parts(b));
    for (x, y) in a.iter().zip(&b) {
        let o = match (x, y) {
            (Ok(x), Ok(y)) => x.cmp(y),
            (Err(x), Err(y)) => x.cmp(y),
            (Ok(_), Err(_)) => std::cmp::Ordering::Less,
            (Err(_), Ok(_)) => std::cmp::Ordering::Greater,
        };
        if o.is_ne() {
            return o;
        }
    }
    a.len().cmp(&b.len())
}

/// What runs a game when none's been picked: the system's Wine, else the
/// newest Proton found.
pub fn automatic(found: &[Runner]) -> Option<&Runner> {
    found
        .iter()
        .find(|r| r.kind == Kind::Wine && r.source == Source::System)
        .or_else(|| found.iter().find(|r| r.kind == Kind::Proton))
        .or_else(|| found.first())
}

/// The Windows user a prefix has: its users folder's (Public and links
/// aside), else Proton's, "steamuser" (a new prefix's, under Wine too).
pub fn prefix_user(prefix: &Path) -> String {
    std::fs::read_dir(prefix.join("drive_c/users"))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| !n.eq_ignore_ascii_case("public"))
        .min_by_key(|n| n != "steamuser")
        .unwrap_or_else(|| "steamuser".into())
}

/// A prefix made ready for Proton: its "pfx" a link to itself, and, when
/// its user isn't Proton's, "steamuser" a link to that user's folder.
/// A prefix made ready for Wine: Proton makes Windows' own files (in
/// drive_c\\windows and Program Files) links to its build's; once that build's gone, they
/// point nowhere, and Wine can neither load them nor write its own over
/// them. Those are removed, and Wine told to set the prefix up again (it
/// puts its own back). Links to a build still here work, and are kept.
fn ready_for_wine(prefix: &Path) {
    fn broken_links(dir: &Path, out: &mut Vec<PathBuf>) {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let Ok(t) = e.file_type() else { continue };
            if t.is_dir() {
                broken_links(&e.path(), out);
            } else if t.is_symlink() && std::fs::metadata(e.path()).is_err() {
                out.push(e.path());
            }
        }
    }
    let mut broken = Vec::new();
    broken_links(&prefix.join("drive_c"), &mut broken);
    if broken.is_empty() {
        return;
    }
    tracing::info!(
        "{}: {} links to a build no longer here removed",
        prefix.display(),
        broken.len()
    );
    for l in &broken {
        let _ = std::fs::remove_file(l);
    }
    let _ = std::fs::remove_file(prefix.join(".update-timestamp"));
}

fn ready_for_proton(prefix: &Path) -> Result<()> {
    std::fs::create_dir_all(prefix)?;
    let pfx = prefix.join("pfx");
    if std::fs::symlink_metadata(&pfx).is_err() {
        symlink(Path::new("."), &pfx).context("the prefix's pfx link")?;
    }
    let user = prefix_user(prefix);
    let steamuser = prefix.join("drive_c/users/steamuser");
    if user != "steamuser" && std::fs::symlink_metadata(&steamuser).is_err() {
        symlink(Path::new(&user), &steamuser).context("the prefix's steamuser link")?;
    }
    Ok(())
}

#[cfg(unix)]
fn symlink(to: &Path, at: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(to, at)
}

#[cfg(not(unix))]
fn symlink(_: &Path, _: &Path) -> std::io::Result<()> {
    Err(std::io::Error::other("no links here"))
}

/// The command starting `exe` (with `args`) with `runner`, in `prefix`.
pub fn command(
    runner: &Runner,
    places: &Places,
    exe: &Path,
    prefix: &Path,
) -> Result<std::process::Command> {
    std::fs::create_dir_all(prefix)?;
    match runner.kind {
        Kind::Wine => {
            if !runner.path.is_file() {
                bail!("{} isn't there any more", runner.name);
            }
            ready_for_wine(prefix);
            let mut c = std::process::Command::new(&runner.path);
            c.env("WINEPREFIX", prefix)
                // (Its Windows user: the prefix's, Proton's for a new one.)
                .env("USER", prefix_user(prefix))
                // (No "Wine wants to install Mono/Gecko" questions.)
                .env("WINEDLLOVERRIDES", "mscoree,mshtml=")
                .arg(exe);
            Ok(c)
        }
        Kind::Proton => {
            if !runner.path.join("proton").is_file() {
                bail!("{} isn't there any more", runner.name);
            }
            ready_for_proton(prefix)?;
            // In Steam's runtime when umu-launcher's here (as Heroic and
            // Lutris run Proton); else Proton by itself.
            if let Some(umu) = places.program("umu-run") {
                let mut c = std::process::Command::new(umu);
                c.env("WINEPREFIX", prefix)
                    .env("PROTONPATH", &runner.path)
                    .env("GAMEID", "umu-0")
                    .env("STORE", "gog")
                    .arg(exe);
                return Ok(c);
            }
            let mut c = std::process::Command::new(runner.path.join("proton"));
            c.env("STEAM_COMPAT_DATA_PATH", prefix)
                .env(
                    "STEAM_COMPAT_CLIENT_INSTALL_PATH",
                    places.steam_root().unwrap_or_else(|| prefix.to_owned()),
                )
                .arg("waitforexitandrun")
                .arg(exe);
            Ok(c)
        }
    }
}

/// A runner to download.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub family: Family,
    /// Its file's name, without the archive's extension (its folder's).
    pub name: String,
    pub url: String,
    pub size: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    ProtonGe,
    ProtonCachyos,
    /// Kron4ek's builds: vanilla, Staging, Staging with TkG's patches.
    Wine,
}

impl fmt::Display for Release {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({} MB)", self.name, self.size.div_ceil(1_000_000))
    }
}

const GITHUB: &str = "https://api.github.com/repos";

/// A GitHub address, at the stand-in in tests.
fn local(url: &str) -> String {
    #[cfg(test)]
    if let Some(b) = BASE.lock().unwrap().clone() {
        return url.replacen("https://", &format!("{b}/"), 1);
    }
    url.to_owned()
}

#[cfg(test)]
static BASE: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// This computer's CPU, as the builds name it.
fn arch() -> &'static str {
    if cfg!(target_arch = "aarch64") {
        "aarch64"
    } else {
        "x86_64"
    }
}

/// Whether the CPU runs x86-64-v3 code (CachyOS's faster builds).
fn x86_64_v3() -> bool {
    let info = std::fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
    let flags = info.lines().find(|l| l.starts_with("flags")).unwrap_or("");
    ["avx2", "bmi1", "bmi2", "fma", "f16c", "movbe", "abm"]
        .iter()
        .all(|f| flags.split_whitespace().any(|x| x == *f))
}

/// The downloads in a family's GitHub releases (its newest `keep`).
pub fn from_github(
    family: Family,
    releases: &serde_json::Value,
    arch: &str,
    v3: bool,
    keep: usize,
) -> Vec<Release> {
    let mut out = Vec::new();
    for rel in releases.as_array().into_iter().flatten() {
        if rel["prerelease"].as_bool() == Some(true) || rel["draft"].as_bool() == Some(true) {
            continue;
        }
        let tag = rel["tag_name"].as_str().unwrap_or("");
        let assets: Vec<(&str, &str, u64)> = (rel["assets"].as_array().into_iter().flatten())
            .filter_map(|a| {
                Some((
                    a["name"].as_str()?,
                    a["browser_download_url"].as_str()?,
                    a["size"].as_u64().unwrap_or(0),
                ))
            })
            .collect();
        let pick = |wanted: &[String]| -> Vec<(&str, &str, u64)> {
            wanted
                .iter()
                .filter_map(|w| assets.iter().find(|(n, _, _)| n == w).copied())
                .collect()
        };
        let found: Vec<(&str, &str, u64)> = match family {
            Family::ProtonGe => {
                let a = if arch == "aarch64" {
                    "aarch64"
                } else {
                    "x86_64"
                };
                let mut f = pick(&[format!("{tag}-{a}.tar.gz")]);
                if f.is_empty() && arch == "x86_64" {
                    f = pick(&[format!("{tag}.tar.gz")]);
                }
                f
            }
            Family::ProtonCachyos => {
                let ends: Vec<&str> = match arch {
                    "aarch64" => vec!["-arm64.tar.xz"],
                    _ if v3 => vec!["-x86_64_v3.tar.xz", "-x86_64.tar.xz"],
                    _ => vec!["-x86_64.tar.xz"],
                };
                ends.iter()
                    .find_map(|e| {
                        assets
                            .iter()
                            .find(|(n, _, _)| n.ends_with(e) && !n.contains("llvm"))
                            .copied()
                    })
                    .into_iter()
                    .collect()
            }
            Family::Wine => {
                if arch != "x86_64" || tag.starts_with("proton") {
                    continue;
                }
                // (wow64: 32-bit games without 32-bit system libraries.)
                pick(&[
                    format!("wine-{tag}-amd64-wow64.tar.xz"),
                    format!("wine-{tag}-staging-amd64-wow64.tar.xz"),
                    format!("wine-{tag}-staging-tkg-amd64-wow64.tar.xz"),
                ])
            }
        };
        if found.is_empty() {
            continue;
        }
        for (name, url, size) in found {
            let stem = name.trim_end_matches(".tar.gz").trim_end_matches(".tar.xz");
            // (GE's by its release, as Steam and the other launchers name it.)
            let name = if family == Family::ProtonGe {
                tag
            } else {
                stem
            };
            out.push(Release {
                family,
                name: name.to_owned(),
                url: url.to_owned(),
                size,
            });
        }
        if out.iter().filter(|r| r.family == family).count()
            >= keep * if family == Family::Wine { 3 } else { 1 }
        {
            break;
        }
    }
    out
}

/// The runners to download: Proton-GE's, Proton-CachyOS's and Kron4ek's
/// Wine's newest releases.
pub async fn releases(http: &reqwest::Client) -> Result<Vec<Release>> {
    let (arch, v3) = (arch(), x86_64_v3());
    let mut out = Vec::new();
    for (family, repo, keep) in [
        (Family::ProtonGe, "GloriousEggroll/proton-ge-custom", 8),
        (Family::ProtonCachyos, "CachyOS/proton-cachyos", 4),
        (Family::Wine, "Kron4ek/Wine-Builds", 3),
    ] {
        let url = local(&format!("{GITHUB}/{repo}/releases?per_page=30"));
        let json: serde_json::Value = http
            .get(&url)
            .header("Accept", "application/vnd.github+json")
            .header("User-Agent", "Ichioshi")
            .send()
            .await
            .with_context(|| format!("{repo}'s releases"))?
            .error_for_status()
            .with_context(|| format!("{repo}'s releases"))?
            .json()
            .await?;
        out.extend(from_github(family, &json, arch, v3, keep));
    }
    Ok(out)
}

/// `release` downloaded and unpacked into `own` (its folder replacing one
/// of the same name), with its progress kept in `progress` (cancelled
/// there).
pub async fn install(
    http: &reqwest::Client,
    release: &Release,
    own: &Path,
    progress: Arc<Progress>,
) -> Result<Runner> {
    use tokio::io::AsyncWriteExt;
    let part = own.join(".downloading");
    tokio::fs::create_dir_all(&part).await?;
    let ext = if release.url.ends_with(".tar.gz") {
        "tar.gz"
    } else {
        "tar.xz"
    };
    let file = part.join(format!("{}.{ext}", release.name));
    let mut resp = http
        .get(local(&release.url))
        .header("User-Agent", "Ichioshi")
        .send()
        .await?
        .error_for_status()
        .with_context(|| format!("downloading {}", release.name))?;
    progress.total.store(
        resp.content_length().unwrap_or(release.size),
        Ordering::Relaxed,
    );
    progress.done.store(0, Ordering::Relaxed);
    let mut out = tokio::fs::File::create(&file).await?;
    while let Some(chunk) = resp.chunk().await? {
        if progress.cancel.load(Ordering::Relaxed) {
            drop(out);
            let _ = tokio::fs::remove_file(&file).await;
            bail!("cancelled");
        }
        out.write_all(&chunk).await?;
        progress
            .done
            .fetch_add(chunk.len() as u64, Ordering::Relaxed);
    }
    out.flush().await?;
    drop(out);

    let own = own.to_owned();
    let name = release.name.clone();
    tokio::task::spawn_blocking(move || unpack(&file, &own, &name)).await?
}

/// An archive unpacked into `own`: its one folder, renamed to `name`.
fn unpack(file: &Path, own: &Path, name: &str) -> Result<Runner> {
    let tmp = own.join(format!(".unpacking-{name}"));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp)?;
    let status = std::process::Command::new("tar")
        .arg("-xf")
        .arg(file)
        .arg("-C")
        .arg(&tmp)
        .status()
        .context("unpacking it needs tar")?;
    let _ = std::fs::remove_file(file);
    if !status.success() {
        let _ = std::fs::remove_dir_all(&tmp);
        bail!("couldn't unpack {name} (tar: {status})");
    }
    let top: Vec<PathBuf> = std::fs::read_dir(&tmp)?
        .flatten()
        .map(|e| e.path())
        .collect();
    let inner = match top.as_slice() {
        [one] if one.is_dir() => one.clone(),
        _ => tmp.clone(),
    };
    let dest = own.join(name);
    let _ = std::fs::remove_dir_all(&dest);
    std::fs::rename(&inner, &dest)?;
    let _ = std::fs::remove_dir_all(&tmp);
    let mut found = Vec::new();
    protons_in(own, Source::Ichioshi, false, &mut found);
    wines_in(own, Source::Ichioshi, &mut found);
    found
        .into_iter()
        .find(|r| r.path.starts_with(&dest))
        .with_context(|| format!("{name} has neither Proton's script nor Wine in it"))
}

/// A downloaded runner deleted (only Ichioshi's own).
pub fn remove(runner: &Runner, own: &Path) -> Result<()> {
    if runner.source != Source::Ichioshi {
        bail!("only versions Ichioshi downloaded can be deleted here");
    }
    let folder = match runner.kind {
        Kind::Proton => runner.path.clone(),
        // (…/<name>/bin/wine)
        Kind::Wine => runner
            .path
            .parent()
            .and_then(Path::parent)
            .map(Path::to_owned)
            .unwrap_or_default(),
    };
    if folder.parent() != Some(own) {
        bail!("{} isn't in Ichioshi's folder", runner.name);
    }
    std::fs::remove_dir_all(&folder)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn touch(p: &Path) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, "").unwrap();
    }

    fn places(home: &Path) -> Places {
        Places {
            home: home.to_owned(),
            path: vec![home.join("bin")],
            own: home.join("own"),
            shared: vec![home.join("usr-share-compat")],
        }
    }

    #[test]
    fn runners_found_where_launchers_keep_them() {
        let dir = tempfile::tempdir().unwrap();
        let h = dir.path();
        touch(&h.join("own/GE-Proton11-15/proton"));
        touch(&h.join("own/wine-11.23-staging-amd64-wow64/bin/wine"));
        touch(&h.join(".local/share/Steam/steamapps/common/Proton 9.0/proton"));
        touch(&h.join(".local/share/Steam/steamapps/common/Some Game/game.exe"));
        touch(&h.join(".local/share/Steam/compatibilitytools.d/GE-Proton10-9/proton"));
        touch(&h.join(".local/share/Steam/compatibilitytools.d/GE-Proton10-25/proton"));
        std::fs::write(
            h.join(".local/share/Steam/compatibilitytools.d/GE-Proton10-25/compatibilitytool.vdf"),
            "\"compatibilitytools\"\n{\n  \"compat_tools\"\n  {\n    \"GE-Proton10-25\"\n    {\n      \"display_name\" \"GE-Proton 10-25\"\n    }\n  }\n}\n",
        )
        .unwrap();
        // (Another Steam library, listed by the first.)
        touch(&h.join("games/steamapps/common/Proton - Experimental/proton"));
        std::fs::write(
            h.join(".local/share/Steam/steamapps/libraryfolders.vdf"),
            format!(
                "\"libraryfolders\"\n{{\n \"1\"\n {{\n  \"path\"  \"{}\"\n }}\n}}\n",
                h.join("games").display()
            ),
        )
        .unwrap();
        touch(&h.join("usr-share-compat/proton-cachyos/proton"));
        touch(&h.join(".local/share/lutris/runners/wine/wine-ge-8-26-x86_64/bin/wine"));
        touch(&h.join(".config/heroic/tools/proton/GE-Proton9-20/proton"));
        let wine = h.join("bin/wine");
        std::fs::create_dir_all(h.join("bin")).unwrap();
        std::fs::write(&wine, "#!/bin/sh\necho wine-11.0\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&wine, std::fs::Permissions::from_mode(0o755)).unwrap();
        }

        let found = find(&places(h));
        let names: Vec<String> = found.iter().map(|r| r.to_string()).collect();
        assert_eq!(
            names,
            [
                "wine-11.23-staging-amd64-wow64 · Ichioshi",
                "GE-Proton11-15 · Ichioshi",
                "proton-cachyos · system",
                "Proton - Experimental · Steam",
                "Proton 9.0 · Steam",
                "GE-Proton 10-25 · Steam",
                "GE-Proton10-9 · Steam",
                "Wine 11.0 · system",
                "wine-ge-8-26-x86_64 · Lutris",
                "GE-Proton9-20 · Heroic",
            ]
        );
        assert_eq!(found[1].kind, Kind::Proton);
        assert_eq!(found[1].path, h.join("own/GE-Proton11-15"));
        assert_eq!(
            found[0].path,
            h.join("own/wine-11.23-staging-amd64-wow64/bin/wine")
        );
        // (None picked: the system's Wine.)
        assert_eq!(automatic(&found).unwrap().name, "Wine 11.0");
        let protons: Vec<Runner> = found
            .iter()
            .filter(|r| r.kind == Kind::Proton)
            .cloned()
            .collect();
        assert_eq!(automatic(&protons).unwrap().name, "GE-Proton11-15");
    }

    /// A prefix a Proton build no longer here made: its links to that
    /// build, pointing nowhere, removed before Wine runs it (and Wine told to
    /// set it up again); links to a build still here, and files, kept.
    #[cfg(unix)]
    #[test]
    fn a_prefix_from_a_proton_gone_ready_for_wine() {
        let dir = tempfile::tempdir().unwrap();
        let h = dir.path();
        let p = places(h);
        touch(&h.join("bin/wine"));
        let wine = Runner {
            kind: Kind::Wine,
            name: "Wine".into(),
            path: h.join("bin/wine"),
            source: Source::System,
        };
        let prefix = h.join("prefixes/1207");
        let sys = prefix.join("drive_c/windows/system32");
        std::fs::create_dir_all(sys.join("drivers")).unwrap();
        touch(&h.join("proton-here/ws2_32.dll"));
        std::os::unix::fs::symlink(h.join("proton-gone/actxprxy.dll"), sys.join("actxprxy.dll"))
            .unwrap();
        std::os::unix::fs::symlink(
            h.join("proton-gone/mountmgr.sys"),
            sys.join("drivers/mountmgr.sys"),
        )
        .unwrap();
        std::os::unix::fs::symlink(h.join("proton-here/ws2_32.dll"), sys.join("ws2_32.dll"))
            .unwrap();
        touch(&sys.join("game-own.dll"));
        let ie = prefix.join("drive_c/Program Files/Internet Explorer");
        std::fs::create_dir_all(&ie).unwrap();
        std::os::unix::fs::symlink(h.join("proton-gone/iexplore.exe"), ie.join("iexplore.exe"))
            .unwrap();
        touch(&prefix.join(".update-timestamp"));
        command(&wine, &p, Path::new("A.exe"), &prefix).unwrap();
        assert!(std::fs::symlink_metadata(sys.join("actxprxy.dll")).is_err());
        assert!(std::fs::symlink_metadata(sys.join("drivers/mountmgr.sys")).is_err());
        assert!(std::fs::symlink_metadata(ie.join("iexplore.exe")).is_err());
        assert!(sys.join("ws2_32.dll").is_file());
        assert!(sys.join("game-own.dll").is_file());
        assert!(!prefix.join(".update-timestamp").exists());
        // (Nothing broken: left as it is.)
        touch(&prefix.join(".update-timestamp"));
        command(&wine, &p, Path::new("A.exe"), &prefix).unwrap();
        assert!(prefix.join(".update-timestamp").exists());
    }

    #[test]
    fn numbers_sorted_as_numbers() {
        let mut v = vec![
            "GE-Proton10-9",
            "GE-Proton10-25",
            "GE-Proton9-27",
            "GE-Proton11-1",
        ];
        v.sort_by(|a, b| natural(b, a));
        assert_eq!(
            v,
            [
                "GE-Proton11-1",
                "GE-Proton10-25",
                "GE-Proton10-9",
                "GE-Proton9-27"
            ]
        );
    }

    fn asset(name: &str) -> serde_json::Value {
        serde_json::json!({"name": name, "browser_download_url": format!("https://github.com/x/{name}"), "size": 600_000_000})
    }

    #[test]
    fn releases_picked_for_this_computer() {
        let ge = serde_json::json!([
            {"tag_name": "GE-Proton11-15", "prerelease": false, "assets": [asset("GE-Proton11-15-aarch64.tar.gz"), asset("GE-Proton11-15-x86_64.sha512sum"), asset("GE-Proton11-15-x86_64.tar.gz")]},
            {"tag_name": "GE-Proton9-20", "prerelease": false, "assets": [asset("GE-Proton9-20.sha512sum"), asset("GE-Proton9-20.tar.gz")]},
        ]);
        let r = from_github(Family::ProtonGe, &ge, "x86_64", false, 8);
        assert_eq!(
            r.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(),
            ["GE-Proton11-15", "GE-Proton9-20"]
        );
        assert_eq!(
            r[0].url,
            "https://github.com/x/GE-Proton11-15-x86_64.tar.gz"
        );
        assert_eq!(r[0].to_string(), "GE-Proton11-15 (600 MB)");
        assert_eq!(
            from_github(Family::ProtonGe, &ge, "aarch64", false, 8)[0].url,
            "https://github.com/x/GE-Proton11-15-aarch64.tar.gz"
        );

        let cachy = serde_json::json!([
            {"tag_name": "proton-11.0-1-nightly", "prerelease": true, "assets": [asset("proton-x86_64.tar.xz")]},
            {"tag_name": "cachyos-11.0-20261015-slr", "prerelease": false, "assets": [
                asset("proton-cachyos-11.0-20261015-slr-arm64.tar.xz"),
                asset("proton-cachyos-11.0-20261015-slr-x86_64-llvm.tar.xz"),
                asset("proton-cachyos-11.0-20261015-slr-x86_64.tar.xz"),
                asset("proton-cachyos-11.0-20261015-slr-x86_64_v3.tar.xz"),
            ]},
        ]);
        let plain = from_github(Family::ProtonCachyos, &cachy, "x86_64", false, 4);
        assert_eq!(plain.len(), 1);
        assert_eq!(plain[0].name, "proton-cachyos-11.0-20261015-slr-x86_64");
        assert_eq!(
            from_github(Family::ProtonCachyos, &cachy, "x86_64", true, 4)[0].name,
            "proton-cachyos-11.0-20261015-slr-x86_64_v3"
        );

        let wine = serde_json::json!([
            {"tag_name": "11.23", "prerelease": false, "assets": [
                asset("wine-11.23-amd64-wow64.tar.xz"), asset("wine-11.23-amd64.tar.xz"),
                asset("wine-11.23-staging-amd64-wow64.tar.xz"), asset("wine-11.23-staging-tkg-amd64-wow64.tar.xz"),
                asset("wine-11.23-x86.tar.xz"),
            ]},
            {"tag_name": "proton-11.0-3", "prerelease": false, "assets": [asset("wine-proton-11.0-3-amd64-wow64.tar.xz")]},
        ]);
        let w = from_github(Family::Wine, &wine, "x86_64", false, 3);
        assert_eq!(
            w.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(),
            [
                "wine-11.23-amd64-wow64",
                "wine-11.23-staging-amd64-wow64",
                "wine-11.23-staging-tkg-amd64-wow64"
            ]
        );
        assert!(from_github(Family::Wine, &wine, "aarch64", false, 3).is_empty());
    }

    #[test]
    fn a_prefix_shared_by_wine_and_proton() {
        let dir = tempfile::tempdir().unwrap();
        let h = dir.path();
        let p = places(h);
        touch(&h.join("bin/wine"));
        let wine = Runner {
            kind: Kind::Wine,
            name: "Wine".into(),
            path: h.join("bin/wine"),
            source: Source::System,
        };
        touch(&h.join("own/GE-Proton11-15/proton"));
        let proton = Runner {
            kind: Kind::Proton,
            name: "GE".into(),
            path: h.join("own/GE-Proton11-15"),
            source: Source::Ichioshi,
        };
        let env = |c: &std::process::Command, k: &str| {
            c.get_envs()
                .find(|(n, _)| *n == k)
                .and_then(|(_, v)| v)
                .map(|v| v.to_string_lossy().into_owned())
        };

        // A new prefix: Proton's user under Wine too.
        let new = h.join("prefixes/1207");
        let c = command(&wine, &p, Path::new("/games/a/A.exe"), &new).unwrap();
        assert_eq!(env(&c, "USER").as_deref(), Some("steamuser"));
        assert_eq!(
            env(&c, "WINEPREFIX").as_deref(),
            Some(new.to_str().unwrap())
        );
        assert_eq!(c.get_args().collect::<Vec<_>>(), ["/games/a/A.exe"]);

        // An older one made by Wine as you: you under Wine; under Proton,
        // "steamuser" a link to your folder, and "pfx" one to itself.
        let old = h.join("prefixes/2000");
        std::fs::create_dir_all(old.join("drive_c/users/Public")).unwrap();
        std::fs::create_dir_all(old.join("drive_c/users/you/AppData")).unwrap();
        let c = command(&wine, &p, Path::new("A.exe"), &old).unwrap();
        assert_eq!(env(&c, "USER").as_deref(), Some("you"));
        let c = command(&proton, &p, Path::new("/games/a/A.exe"), &old).unwrap();
        assert_eq!(c.get_program(), h.join("own/GE-Proton11-15/proton"));
        assert_eq!(
            c.get_args().collect::<Vec<_>>(),
            ["waitforexitandrun", "/games/a/A.exe"]
        );
        assert_eq!(
            env(&c, "STEAM_COMPAT_DATA_PATH").as_deref(),
            Some(old.to_str().unwrap())
        );
        assert!(env(&c, "STEAM_COMPAT_CLIENT_INSTALL_PATH").is_some());
        assert_eq!(
            old.join("pfx/drive_c").canonicalize().unwrap(),
            old.join("drive_c").canonicalize().unwrap()
        );
        assert!(old.join("drive_c/users/steamuser/AppData").is_dir());
        // (Still yours under Wine afterwards.)
        assert_eq!(prefix_user(&old), "you");

        // With umu-launcher: Proton in Steam's runtime.
        touch(&h.join("bin/umu-run"));
        let c = command(&proton, &p, Path::new("A.exe"), &new).unwrap();
        assert_eq!(c.get_program(), h.join("bin/umu-run"));
        assert_eq!(
            env(&c, "PROTONPATH").as_deref(),
            Some(h.join("own/GE-Proton11-15").to_str().unwrap())
        );
        assert_eq!(
            env(&c, "WINEPREFIX").as_deref(),
            Some(new.to_str().unwrap())
        );
    }

    #[test]
    fn a_release_downloaded_and_unpacked() {
        let _net = crate::mock_http::mocked();
        let dir = tempfile::tempdir().unwrap();
        // A small Proton-like archive (its one folder, its "proton" script).
        let src = dir.path().join("src/GE-Proton11-15");
        touch(&src.join("proton"));
        touch(&src.join("files/bin/wine"));
        let archive = dir.path().join("a.tar.gz");
        let ok = std::process::Command::new("tar")
            .arg("-czf")
            .arg(&archive)
            .arg("-C")
            .arg(dir.path().join("src"))
            .arg("GE-Proton11-15")
            .status()
            .unwrap();
        assert!(ok.success());
        let bytes = std::fs::read(&archive).unwrap();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let base = rt.block_on(crate::mock_http::mock(move |r| {
            assert_eq!(r.target, "/github.com/x/GE-Proton11-15-x86_64.tar.gz");
            crate::mock_http::Resp::binary(200, bytes.clone())
        }));
        *BASE.lock().unwrap() = Some(base);
        let own = dir.path().join("own");
        let release = Release {
            family: Family::ProtonGe,
            name: "GE-Proton11-15-x86_64".into(),
            url: "https://github.com/x/GE-Proton11-15-x86_64.tar.gz".into(),
            size: 10,
        };
        let progress = Arc::new(Progress::default());
        let http = reqwest::Client::new();
        let got = rt.block_on(install(&http, &release, &own, progress.clone()));
        *BASE.lock().unwrap() = None;
        let got = got.unwrap();
        assert_eq!(got.kind, Kind::Proton);
        assert_eq!(got.path, own.join("GE-Proton11-15-x86_64"));
        assert!(own.join("GE-Proton11-15-x86_64/files/bin/wine").is_file());
        assert!(progress.done.load(Ordering::Relaxed) > 0);
        // (Nothing left over.)
        let left: Vec<String> = std::fs::read_dir(&own)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n != ".downloading")
            .collect();
        assert_eq!(left, ["GE-Proton11-15-x86_64"]);
        remove(&got, &own).unwrap();
        assert!(!own.join("GE-Proton11-15-x86_64").exists());
    }
}
