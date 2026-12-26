//! Windows' locale for a game on Windows itself: Locale Remulator (InWILL's,
//! LGPL-3.0, for 32- and 64-bit programs) starts the game with its own code
//! page and locale (the game alone; Windows stays as it is), as Locale
//! Emulator does for old Japanese games. Downloaded the first time a game
//! needs it.
//!
//! Its LRProc.exe ("LRProc.exe GUID Path Args") starts the game with its
//! hook (LRHookx64.dll, or x32 for a 32-bit game) and the profile of that
//! GUID in LRConfig.xml beside it, and exits: the game's own program is what
//! shows when it closes. Its hook answers GetACP and the like from the
//! profile's code page, and every locale and UI language question
//! (GetUserDefaultLCID, GetUserDefaultUILanguage, ...) from its LCID: the
//! system locale picked is the code page (and the LCID, with no display
//! language picked), the display language the LCID.

use std::io::Read;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use super::windows_locale::Locale;

pub const RELEASE: &str = "https://github.com/InWILL/Locale_Remulator/releases/download/v1.6.0/Locale_Remulator.1.6.0.zip";
/// What's kept of the release (its launcher, hooks, settings library and
/// license).
const FILES: &[&str] = &[
    "LRProc.exe",
    "LRHookx64.dll",
    "LRHookx32.dll",
    "LRSubMenus.dll",
    "LICENSE",
];

/// A profile: the code page, the LCID and the time zone's bias (minutes
/// east of UTC).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Profile {
    pub code_page: u32,
    pub lcid: u32,
    pub bias: i32,
}

/// A language's code page and LCID ("ja": 932, 0x0411; "vn": the visual
/// novel's own language's).
fn windows_ids(pick: &str, olang: Option<&str>) -> (u32, u32) {
    let lang = if pick == "vn" {
        olang.unwrap_or("en")
    } else {
        pick
    };
    match lang {
        "ja" => (932, 0x0411),
        "ko" => (949, 0x0412),
        l if l.starts_with("zh-Hant") => (950, 0x0404),
        l if l.starts_with("zh") => (936, 0x0804),
        "ru" => (1251, 0x0419),
        _ => (1252, 0x0409),
    }
}

/// The profile a game runs with (none: nothing picked, Windows' own), with
/// `here` this PC's code page and LCID and `bias` its time zone's.
pub fn profile(l: &Locale, olang: Option<&str>, here: (u32, u32), bias: i32) -> Option<Profile> {
    if l.system.is_none() && l.display.is_none() {
        return None;
    }
    let system = l.system.as_deref().map(|s| windows_ids(s, olang));
    let display = l.display.as_deref().map(|d| windows_ids(d, olang));
    Some(Profile {
        code_page: system.map_or(here.0, |s| s.0),
        lcid: display.or(system).map_or(here.1, |d| d.1),
        bias,
    })
}

impl Profile {
    /// Its GUID (as LRProc reads it: 36 characters), from what it is.
    pub fn guid(&self) -> String {
        format!(
            "1c410000-0000-4000-8000-{:04x}{:04x}{:04x}",
            self.code_page,
            self.lcid,
            (self.bias + 0x8000) as u16
        )
    }

    /// LRConfig.xml with it (Locale Remulator's settings).
    pub fn config(&self) -> String {
        format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<LRConfig>\n  <Profiles Type=\"exe\">\n    \
             <Profile Name=\"Ichioshi\" Guid=\"{guid}\">\n      <Location>Ichioshi</Location>\n      \
             <CodePage>{cp}</CodePage>\n      <LCID>{lcid}</LCID>\n      <TimeZone>Local</TimeZone>\n      \
             <Bias>{bias}</Bias>\n      <RunAsAdmin>false</RunAsAdmin>\n      <HookIME>false</HookIME>\n      \
             <HookLCID>true</HookLCID>\n    </Profile>\n  </Profiles>\n</LRConfig>\n",
            guid = self.guid(),
            cp = self.code_page,
            lcid = self.lcid,
            bias = self.bias,
        )
    }
}

/// Whether it's in `dir`.
pub fn installed(dir: &Path) -> bool {
    FILES.iter().all(|f| dir.join(f).is_file())
}

/// Its release downloaded and unpacked into `dir`.
pub async fn install(http: &reqwest::Client, dir: &Path) -> Result<()> {
    let bytes = http
        .get(local(RELEASE))
        .header("User-Agent", "Ichioshi")
        .send()
        .await?
        .error_for_status()
        .context("downloading Locale Remulator")?
        .bytes()
        .await?;
    let dir = dir.to_owned();
    tokio::task::spawn_blocking(move || unpack(&bytes, &dir)).await?
}

fn unpack(zip: &[u8], dir: &Path) -> Result<()> {
    let mut archive =
        zip::ZipArchive::new(std::io::Cursor::new(zip)).context("Locale Remulator's release")?;
    std::fs::create_dir_all(dir)?;
    for i in 0..archive.len() {
        let mut f = archive.by_index(i)?;
        let Some(name) = f
            .enclosed_name()
            .and_then(|p| p.file_name().map(PathBuf::from))
        else {
            continue;
        };
        if !FILES.iter().any(|w| Path::new(w) == name) {
            continue;
        }
        let mut data = Vec::new();
        f.read_to_end(&mut data)?;
        std::fs::write(dir.join(&name), data)?;
    }
    if !installed(dir) {
        bail!("the Locale Remulator release is missing files it needs");
    }
    Ok(())
}

/// The command starting `exe` (with `args`) through it, `profile` written
/// for it first.
pub fn command(
    dir: &Path,
    profile: &Profile,
    exe: &Path,
    args: &[String],
) -> Result<std::process::Command> {
    std::fs::write(dir.join("LRConfig.xml"), profile.config())
        .context("Locale Remulator's settings")?;
    let mut c = std::process::Command::new(dir.join("LRProc.exe"));
    c.arg(profile.guid()).arg(exe).args(args);
    Ok(c)
}

/// What of Microsoft's Visual C++ runtime it needs this PC hasn't (its
/// launcher and hooks are built with it): "64-bit", "32-bit".
pub fn runtime_missing(windows: &Path) -> Vec<&'static str> {
    let mut missing = Vec::new();
    if !windows.join("System32/vcruntime140.dll").is_file() {
        missing.push("64-bit");
    }
    if !windows.join("SysWOW64/vcruntime140.dll").is_file() {
        missing.push("32-bit");
    }
    missing
}

/// Where to get what `runtime_missing` says.
pub const RUNTIME_64: &str = "https://aka.ms/vs/17/release/vc_redist.x64.exe";
pub const RUNTIME_32: &str = "https://aka.ms/vs/17/release/vc_redist.x86.exe";

/// This PC's code page and LCID.
#[cfg(windows)]
pub fn here() -> (u32, u32) {
    unsafe extern "system" {
        fn GetACP() -> u32;
        fn GetUserDefaultLCID() -> u32;
    }
    // SAFETY: both take nothing and only answer.
    unsafe { (GetACP(), GetUserDefaultLCID()) }
}

#[cfg(not(windows))]
pub fn here() -> (u32, u32) {
    (1252, 0x0409)
}

/// This PC's time zone's bias now (minutes east of UTC).
pub fn bias_here() -> i32 {
    use chrono::Offset;
    chrono::Local::now().offset().fix().local_minus_utc() / 60
}

/// Whether a program of this name (its file's, "Game.exe") is running.
#[cfg(windows)]
pub fn running(name: &str) -> bool {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let Ok(out) = std::process::Command::new("tasklist")
        .args(["/FO", "CSV", "/NH", "/FI"])
        .arg(format!("IMAGENAME eq {name}"))
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    else {
        return false;
    };
    listed(&String::from_utf8_lossy(&out.stdout), name)
}

#[cfg(not(windows))]
pub fn running(_: &str) -> bool {
    false
}

/// Whether tasklist's CSV lists `name` ("\"Game.exe\",\"1234\",...").
#[cfg_attr(not(windows), allow(dead_code))]
fn listed(csv: &str, name: &str) -> bool {
    csv.lines().any(|l| {
        l.trim_start_matches('"')
            .split('"')
            .next()
            .is_some_and(|n| n.eq_ignore_ascii_case(name))
    })
}

/// Once the launcher's gone: the game, started, waited for to close (it's
/// looked for for `appear`; checked every `every`).
pub fn wait_for(
    name: &str,
    appear: std::time::Duration,
    every: std::time::Duration,
    is_running: impl Fn(&str) -> bool,
) {
    let start = std::time::Instant::now();
    while !is_running(name) {
        if start.elapsed() > appear {
            return;
        }
        std::thread::sleep(every);
    }
    while is_running(name) {
        std::thread::sleep(every);
    }
}

/// GitHub's address, at the stand-in in tests.
fn local(url: &str) -> String {
    #[cfg(test)]
    if let Some(b) = BASE.lock().unwrap().clone() {
        return url.replacen("https://", &format!("{b}/"), 1);
    }
    url.to_owned()
}

#[cfg(test)]
static BASE: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

#[cfg(test)]
mod tests {
    use super::*;

    fn pick(system: Option<&str>, display: Option<&str>) -> Locale {
        Locale {
            system: system.map(Into::into),
            display: display.map(Into::into),
        }
    }

    #[test]
    fn profiles_as_picked() {
        let here = (1252, 0x0409);
        assert_eq!(profile(&pick(None, None), Some("ja"), here, 60), None);
        // Japanese system locale: Japan's code page and locale.
        let ja = profile(&pick(Some("vn"), None), Some("ja"), here, 60).unwrap();
        assert_eq!((ja.code_page, ja.lcid, ja.bias), (932, 0x0411, 60));
        // Japan's code page, the game in English (what Wine can't do).
        let mixed = profile(&pick(Some("ja"), Some("en")), None, here, -300).unwrap();
        assert_eq!((mixed.code_page, mixed.lcid), (932, 0x0409));
        // Only a display language: this PC's code page.
        let ko = profile(&pick(None, Some("ko")), None, (936, 0x0804), 0).unwrap();
        assert_eq!((ko.code_page, ko.lcid), (936, 0x0412));
        assert_eq!(ja.guid().len(), 36);
        assert_ne!(ja.guid(), mixed.guid());
        assert_eq!(mixed.guid(), "1c410000-0000-4000-8000-03a404097ed4");
        let xml = mixed.config();
        assert!(xml.contains(&format!("Guid=\"{}\"", mixed.guid())));
        assert!(xml.contains("<CodePage>932</CodePage>"));
        assert!(xml.contains("<LCID>1033</LCID>"));
        assert!(xml.contains("<Bias>-300</Bias>"));
    }

    #[test]
    fn its_command_and_the_game_waited_for() {
        let dir = tempfile::tempdir().unwrap();
        let p = profile(&pick(Some("ja"), None), None, (1252, 0x0409), 540).unwrap();
        let c = command(
            dir.path(),
            &p,
            Path::new(r"D:\Games\Lamp\Lamp.exe"),
            &["-w".into()],
        )
        .unwrap();
        assert_eq!(c.get_program(), dir.path().join("LRProc.exe"));
        let args: Vec<_> = c
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(args, [p.guid().as_str(), r"D:\Games\Lamp\Lamp.exe", "-w"]);
        assert_eq!(
            std::fs::read_to_string(dir.path().join("LRConfig.xml")).unwrap(),
            p.config()
        );

        assert!(listed(
            "\"Lamp.exe\",\"4242\",\"Console\",\"1\",\"80,000 K\"\r\n",
            "lamp.exe"
        ));
        assert!(!listed(
            "INFO: No tasks are running which match the specified criteria.\r\n",
            "Lamp.exe"
        ));
        // It shows, runs a while, and closes; one that never shows isn't
        // waited for long.
        let seen = std::cell::Cell::new(0);
        let started = std::time::Instant::now();
        let ms = std::time::Duration::from_millis;
        wait_for("Lamp.exe", ms(500), ms(5), |_| {
            seen.set(seen.get() + 1);
            (3..8).contains(&seen.get())
        });
        assert_eq!(seen.get(), 8);
        let started_none = std::time::Instant::now();
        wait_for("Gone.exe", ms(50), ms(5), |_| false);
        assert!(started_none.elapsed() < ms(400));
        assert!(started.elapsed() < std::time::Duration::from_secs(2));

        let windows = dir.path().join("Windows");
        std::fs::create_dir_all(windows.join("System32")).unwrap();
        std::fs::write(windows.join("System32/vcruntime140.dll"), "").unwrap();
        assert_eq!(runtime_missing(&windows), ["32-bit"]);
    }

    /// For real, under this computer's Wine (as on Windows, its launcher
    /// and hook run there): its release downloaded and unpacked, and a
    /// program started through it with Japan's code page and English's
    /// locale. ICHIOSHI_LR_PROBE: a 32-bit Windows program writing what
    /// GetACP and GetUserDefaultLCID say into probe-out.txt where it runs;
    /// ICHIOSHI_LR_DIR: where it all goes.
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "downloads Locale Remulator and runs it under Wine"]
    fn for_real_under_wine() {
        let (Ok(probe), Ok(dir)) = (
            std::env::var("ICHIOSHI_LR_PROBE"),
            std::env::var("ICHIOSHI_LR_DIR"),
        ) else {
            return;
        };
        let _net = crate::mock_http::real();
        let dir = PathBuf::from(dir);
        let lr = dir.join("locale-remulator");
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(install(&reqwest::Client::new(), &lr)).unwrap();
        assert!(installed(&lr));
        let p = profile(&pick(Some("ja"), Some("en")), None, (1252, 0x0409), 60).unwrap();
        let game = dir.join("game");
        std::fs::create_dir_all(&game).unwrap();
        let exe = game.join("probe.exe");
        std::fs::copy(&probe, &exe).unwrap();
        let _ = std::fs::remove_file(game.join("probe-out.txt"));
        let c = command(
            &lr,
            &p,
            Path::new(&format!("Z:{}", exe.display()).replace('/', "\\")),
            &[],
        )
        .unwrap();
        // (On Windows LRProc.exe runs itself; here, Wine runs it.)
        let status = std::process::Command::new("wine")
            .arg(c.get_program())
            .args(c.get_args())
            .current_dir(&game)
            .env("WINEPREFIX", dir.join("prefix"))
            .env("LANG", "en_US.UTF-8")
            .status()
            .unwrap();
        assert!(status.success());
        let out = game.join("probe-out.txt");
        let start = std::time::Instant::now();
        while !out.is_file() && start.elapsed().as_secs() < 30 {
            std::thread::sleep(std::time::Duration::from_millis(250));
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
        let said = std::fs::read_to_string(&out).unwrap_or_default();
        let _ = std::process::Command::new("wineserver")
            .arg("-k")
            .env("WINEPREFIX", dir.join("prefix"))
            .status();
        eprintln!("through Locale Remulator: {said}");
        assert!(said.starts_with("ACP=932 "), "{said}");
        assert!(said.contains("userLCID=0409"), "{said}");
    }

    #[test]
    fn its_release_downloaded_and_unpacked() {
        let _net = crate::mock_http::mocked();
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for f in FILES.iter().chain(&["LREditor.exe", "README.md"]) {
            zip.start_file(
                format!("Locale_Remulator.1.6.0/{f}"),
                zip::write::SimpleFileOptions::default(),
            )
            .unwrap();
            std::io::Write::write_all(&mut zip, f.as_bytes()).unwrap();
        }
        let bytes = zip.finish().unwrap().into_inner();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let base = rt.block_on(crate::mock_http::mock(move |r| {
            assert!(
                r.target.ends_with("/Locale_Remulator.1.6.0.zip"),
                "{}",
                r.target
            );
            crate::mock_http::Resp::binary(200, bytes.clone())
        }));
        *BASE.lock().unwrap() = Some(base);
        let dir = tempfile::tempdir().unwrap();
        let lr = dir.path().join("locale-remulator");
        let got = rt.block_on(install(&reqwest::Client::new(), &lr));
        *BASE.lock().unwrap() = None;
        got.unwrap();
        assert!(installed(&lr));
        assert!(!lr.join("LREditor.exe").exists());
        assert_eq!(
            std::fs::read_to_string(lr.join("LRProc.exe")).unwrap(),
            "LRProc.exe"
        );
    }
}
