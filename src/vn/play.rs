//! Starting a game Ichioshi downloaded: on Windows, itself; on Linux and
//! macOS, its own build itself, or a Windows build through Wine or Proton
//! (see runners; each game its own prefix). On Android, the phone's own
//! runtime starts it (Wine, an x86 emulator and graphics drivers it
//! downloads; see mobile).

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use super::library::Installed;
use super::locale_remulator;
use super::runners::{self, Places, Runner};
use super::windows_locale::{self, Locale};

/// What a game starts with besides itself.
pub struct Ways<'a> {
    /// Where Windows games' prefixes go (on Linux and macOS).
    pub prefixes: &'a Path,
    /// What runs a Windows game there (Wine or Proton, found in `places`).
    pub runner: Option<&'a Runner>,
    pub places: &'a Places,
    /// Windows' locale picked for it (see windows_locale; none: the
    /// system's own), and its visual novel's language.
    pub locale: &'a Locale,
    pub olang: Option<&'a str>,
    /// Locale Remulator's folder (on Windows: see locale_remulator).
    pub remulator: &'a Path,
}

/// A game's command (not yet run), and, when what it runs hands the game
/// off and exits (Locale Remulator), the game's program's name: what to
/// wait for after it, to know when the game's closed.
pub struct Start {
    pub command: std::process::Command,
    pub then_wait_for: Option<String>,
}

/// The OS here, as GOG calls it.
pub fn os_here() -> &'static str {
    if cfg!(target_os = "windows") {
        "windows"
    } else if cfg!(target_os = "macos") {
        "osx"
    } else if cfg!(target_os = "android") {
        // (The runtime runs Windows games.)
        "windows"
    } else {
        "linux"
    }
}

/// Whether a game for `os` ("windows") runs under Wine here: a Windows
/// game on the phone (its runtime is Wine's), on Linux or on a Mac.
pub fn under_wine(os: &str) -> bool {
    os == "windows" && (cfg!(target_os = "android") || !cfg!(windows))
}

/// The builds that can be played here, the best first.
pub fn builds_wanted() -> &'static [&'static str] {
    match os_here() {
        "linux" => &["linux", "windows"],
        "osx" => &["osx", "windows"],
        _ => &["windows"],
    }
}

/// How a game starts here. A Windows build elsewhere runs with the runner
/// (Wine's or Proton's locale variables set as picked); on Windows, with a
/// locale picked, through Locale Remulator (installed already: see
/// locale_remulator).
pub fn command(game: &Installed, ways: &Ways) -> Result<Start> {
    let exe = game.dir.join(&game.exe);
    if !exe.is_file() {
        bail!("some of its files are missing ({})", game.exe.display());
    }
    let working = game.dir.join(&game.working_dir);
    let working = if working.is_dir() {
        working
    } else {
        exe.parent().unwrap_or(&game.dir).to_owned()
    };
    let args: Vec<String> = split_args(&game.args);
    let remulated = (game.os == "windows" && os_here() == "windows")
        .then(|| {
            locale_remulator::profile(
                ways.locale,
                ways.olang,
                locale_remulator::here(),
                locale_remulator::bias_here(),
            )
        })
        .flatten();
    if let Some(profile) = remulated {
        if !locale_remulator::installed(ways.remulator) {
            bail!("Locale Remulator (for the locale you chose) isn't installed yet");
        }
        let windows =
            std::env::var_os("SystemRoot").map_or_else(|| "C:\\Windows".into(), PathBuf::from);
        let missing = locale_remulator::runtime_missing(&windows);
        if !missing.is_empty() {
            bail!(
                "the locale you chose uses Locale Remulator, which needs Microsoft's Visual C++ \
                 runtime ({}). Install it ({}), then play again",
                missing.join(" and "),
                missing
                    .iter()
                    .map(|m| if *m == "64-bit" {
                        locale_remulator::RUNTIME_64
                    } else {
                        locale_remulator::RUNTIME_32
                    })
                    .collect::<Vec<_>>()
                    .join(" and ")
            );
        }
        let mut c = locale_remulator::command(ways.remulator, &profile, &exe, &args)?;
        c.current_dir(working);
        return Ok(Start {
            command: c,
            then_wait_for: exe.file_name().map(|n| n.to_string_lossy().into_owned()),
        });
    }
    let mut cmd = if game.os == "windows" && os_here() != "windows" {
        let runner = ways.runner.context(
            "Windows games need Wine or Proton. Install Wine with your package manager, or \
             download a version in Settings › Player",
        )?;
        let mut c = runners::command(
            runner,
            ways.places,
            &exe,
            &ways.prefixes.join(game.prefix_name()),
        )?;
        let locale = windows_locale::variables(ways.locale, ways.olang);
        if !locale.is_empty() {
            // (LC_ALL, if set, would be over them.)
            c.env_remove("LC_ALL");
            c.envs(locale.iter().copied());
        }
        c
    } else if exe.extension().is_some_and(|e| e == "sh") {
        let mut c = std::process::Command::new("sh");
        c.arg(&exe);
        c
    } else if cfg!(target_os = "macos") && exe.extension().is_some_and(|e| e == "app") {
        let mut c = std::process::Command::new("open");
        c.arg("-W").arg(&exe);
        c
    } else {
        std::process::Command::new(&exe)
    };
    cmd.args(args).current_dir(working);
    Ok(Start {
        command: cmd,
        then_wait_for: None,
    })
}

/// A task's arguments, as GOG writes them ("-w \"a b\"").
fn split_args(args: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut any = false;
    for c in args.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                any = true;
            }
            c if c.is_whitespace() && !quoted => {
                if any || !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
                any = false;
            }
            c => cur.push(c),
        }
    }
    if any || !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// How much a folder holds.
pub fn size_of(dir: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    entries
        .flatten()
        .map(|e| match e.file_type() {
            Ok(t) if t.is_dir() => size_of(&e.path()),
            Ok(_) => e.metadata().map(|m| m.len()).unwrap_or(0),
            Err(_) => 0,
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ways<'a>(
        prefixes: &'a Path,
        runner: Option<&'a Runner>,
        places: &'a Places,
        locale: &'a Locale,
    ) -> Ways<'a> {
        Ways {
            prefixes,
            runner,
            places,
            locale,
            olang: None,
            remulator: Path::new("/nonexistent"),
        }
    }

    #[test]
    fn splits_a_games_arguments() {
        assert_eq!(split_args(r#"-w "a b" -x"#), ["-w", "a b", "-x"]);
        assert!(split_args("").is_empty());
        assert_eq!(split_args(r#""""#), [""]);
    }

    #[cfg(unix)]
    #[test]
    fn starts_a_native_game() {
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path().join("game");
        std::fs::create_dir_all(&game).unwrap();
        std::fs::write(game.join("start.sh"), "echo \"$1\" > started\n").unwrap();
        let g = Installed {
            gog: 1,
            os: os_here().to_owned(),
            dir: game.clone(),
            exe: "start.sh".into(),
            args: "hi".into(),
            ..Default::default()
        };
        let places = Places::here(dir.path());
        let none = Locale::default();
        let status = command(&g, &ways(dir.path(), None, &places, &none))
            .unwrap()
            .command
            .status()
            .unwrap();
        assert!(status.success());
        assert_eq!(
            std::fs::read_to_string(game.join("started"))
                .unwrap()
                .trim(),
            "hi"
        );
        assert!(builds_wanted().contains(&"windows"));
    }

    /// A real Windows game started as Play starts it, with a real runner
    /// here: ICHIOSHI_REAL_GAME (its folder), ICHIOSHI_REAL_EXE (its
    /// program, in it), ICHIOSHI_REAL_RUNNER (part of a runner's name, as
    /// Settings lists it), ICHIOSHI_REAL_PREFIXES (where its prefix goes).
    /// It's left running for ICHIOSHI_REAL_SECONDS (30), then stopped; what
    /// it said is in the prefixes' folder (said.log).
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "starts a real game with a real Wine or Proton"]
    fn a_real_game_with_a_real_runner() {
        let var = |k: &str| std::env::var(k).ok();
        let (Some(dir), Some(exe), Some(which), Some(prefixes)) = (
            var("ICHIOSHI_REAL_GAME"),
            var("ICHIOSHI_REAL_EXE"),
            var("ICHIOSHI_REAL_RUNNER"),
            var("ICHIOSHI_REAL_PREFIXES"),
        ) else {
            return;
        };
        let prefixes = std::path::PathBuf::from(prefixes);
        std::fs::create_dir_all(&prefixes).unwrap();
        let places = Places::here(&prefixes.join("own"));
        let found = runners::find(&places);
        for r in &found {
            eprintln!("found: {r} ({:?}) {}", r.kind, r.path.display());
        }
        let runner = found
            .iter()
            .find(|r| r.to_string().contains(&which))
            .unwrap_or_else(|| panic!("no runner like {which}"));
        eprintln!("running with {runner}");
        let g = Installed {
            gog: 1,
            os: "windows".into(),
            dir: dir.into(),
            exe: exe.clone().into(),
            ..Default::default()
        };
        let none = Locale::default();
        let mut c = command(&g, &ways(&prefixes, Some(runner), &places, &none))
            .unwrap()
            .command;
        eprintln!(
            "program: {:?} {:?}",
            c.get_program(),
            c.get_args().collect::<Vec<_>>()
        );
        for (k, v) in c.get_envs() {
            eprintln!("  {k:?}={v:?}");
        }
        let log = std::fs::File::create(prefixes.join("said.log")).unwrap();
        c.stdout(log.try_clone().unwrap()).stderr(log);
        let started = std::time::Instant::now();
        let mut child = c.spawn().unwrap();
        let seconds: u64 = var("ICHIOSHI_REAL_SECONDS")
            .and_then(|s| s.parse().ok())
            .unwrap_or(30);
        let mut ended = None;
        while started.elapsed().as_secs() < seconds {
            if let Some(status) = child.try_wait().unwrap() {
                ended = Some(status);
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(500));
        }
        // The game's own process, by its program's name.
        let name = std::path::Path::new(&exe)
            .file_name()
            .unwrap()
            .to_string_lossy()
            .to_lowercase();
        let running: Vec<String> = std::fs::read_dir("/proc")
            .unwrap()
            .flatten()
            .filter_map(|e| std::fs::read(e.path().join("cmdline")).ok())
            .map(|b| String::from_utf8_lossy(&b).replace('\0', " "))
            .filter(|c| {
                c.to_lowercase().contains(&name) && !c.contains("cargo") && !c.contains("ichioshi-")
            })
            .collect();
        eprintln!(
            "after {:?}: launcher ended {ended:?}; the game's processes: {running:#?}",
            started.elapsed()
        );
        if let Ok(out) = std::process::Command::new("hyprctl")
            .args(["clients"])
            .output()
        {
            let text = String::from_utf8_lossy(&out.stdout);
            for block in text.split("\n\n").filter(|b| {
                b.to_lowercase()
                    .contains(&name.trim_end_matches(".exe").to_lowercase())
            }) {
                eprintln!(
                    "window: {}",
                    block
                        .lines()
                        .filter(|l| l.contains("title:")
                            || l.contains("class:")
                            || l.contains("size:")
                            || l.contains("Window "))
                        .collect::<Vec<_>>()
                        .join(" | ")
                );
            }
        }
        if let Some(shot) = var("ICHIOSHI_REAL_SHOT") {
            let _ = std::process::Command::new("grim").arg(shot).status();
        }
        // Stopped: Wine's server for the prefix, and the launcher.
        let prefix = prefixes.join("1");
        let server = match runner.kind {
            runners::Kind::Wine => runner.path.with_file_name("wineserver"),
            runners::Kind::Proton => runner.path.join("files/bin/wineserver"),
        };
        let _ = std::process::Command::new(&server)
            .arg("-k")
            .env("WINEPREFIX", &prefix)
            .status();
        let _ = child.kill();
        let _ = child.wait();
        assert!(
            !running.is_empty(),
            "the game didn't start: see {}",
            prefixes.join("said.log").display()
        );
    }

    /// Windows' locale picked, for real, with this computer's Wine, as a
    /// game asks Windows for it: ICHIOSHI_LOCALE_PROBE, a Windows program
    /// saying its code page, locales and UI language (GetACP,
    /// GetUserDefaultLocaleName, ...); ICHIOSHI_REAL_PREFIXES, where its
    /// prefix goes.
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "runs this computer's Wine"]
    fn windows_locale_for_real() {
        let (Ok(probe), Ok(prefixes)) = (
            std::env::var("ICHIOSHI_LOCALE_PROBE"),
            std::env::var("ICHIOSHI_REAL_PREFIXES"),
        ) else {
            return;
        };
        let probe = std::path::PathBuf::from(probe);
        let prefixes = std::path::PathBuf::from(prefixes);
        let places = Places::here(&prefixes.join("own"));
        let found = runners::find(&places);
        let wine = (found.iter())
            .find(|r| r.kind == runners::Kind::Wine && r.source == runners::Source::System)
            .expect("the system's Wine");
        let said = |locale: &Locale, olang: Option<&str>| -> String {
            let g = Installed {
                gog: 1,
                os: "windows".into(),
                dir: probe.parent().unwrap().into(),
                exe: probe.file_name().unwrap().into(),
                ..Default::default()
            };
            let ways = Ways {
                olang,
                ..ways(&prefixes, Some(wine), &places, locale)
            };
            let out = command(&g, &ways)
                .unwrap()
                .command
                .env("LANG", "en_US.UTF-8")
                .output()
                .unwrap();
            String::from_utf8_lossy(&out.stdout).trim().to_owned()
        };
        let pick = |system: Option<&str>, display: Option<&str>| Locale {
            system: system.map(Into::into),
            display: display.map(Into::into),
        };
        let own = said(&pick(None, None), Some("ja"));
        let system = said(&pick(Some("vn"), None), Some("ja"));
        let display = said(&pick(None, Some("ja")), None);
        eprintln!(
            "the system's own: {own}\nsystem locale the visual novel's (Japanese): {system}\ndisplay language Japanese: {display}"
        );
        let _ = std::process::Command::new(wine.path.with_file_name("wineserver"))
            .arg("-k")
            .env("WINEPREFIX", prefixes.join("1"))
            .status();
        assert!(own.starts_with("ACP=1252 user=en-US"), "{own}");
        assert!(
            system.starts_with("ACP=932 user=ja-JP system=ja-JP"),
            "{system}"
        );
        assert!(system.contains("UIlang=0409"), "{system}");
        assert!(display.starts_with("ACP=1252 user=en-US"), "{display}");
        assert!(display.contains("UIlang=0411"), "{display}");
    }

    /// A Windows game on Linux: with nothing to run it, said; with Wine (a
    /// stand-in that says how it was started), in the game's prefix as
    /// Proton's user.
    #[cfg(target_os = "linux")]
    #[test]
    fn starts_a_windows_game_with_the_runner() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path().join("game");
        std::fs::create_dir_all(&game).unwrap();
        std::fs::write(game.join("Lamp.exe"), "").unwrap();
        let g = Installed {
            gog: 1207,
            os: "windows".into(),
            dir: game.clone(),
            exe: "Lamp.exe".into(),
            args: "-w".into(),
            ..Default::default()
        };
        let places = Places::here(&dir.path().join("own"));
        let prefixes = dir.path().join("prefixes");
        let none = Locale::default();
        let err = command(&g, &ways(&prefixes, None, &places, &none))
            .err()
            .unwrap();
        assert!(format!("{err:#}").contains("Wine or Proton"), "{err:#}");

        let wine = dir.path().join("wine");
        std::fs::write(
            &wine,
            "#!/bin/sh\necho \"$WINEPREFIX $USER $1 $2 $LC_CTYPE\" > \"$WINEPREFIX/said\"\n",
        )
        .unwrap();
        std::fs::set_permissions(&wine, std::fs::Permissions::from_mode(0o755)).unwrap();
        let runner = Runner {
            kind: runners::Kind::Wine,
            name: "Wine".into(),
            path: wine,
            source: runners::Source::System,
        };
        // (Japan's code page picked for it.)
        let japanese = Locale {
            system: Some("ja".into()),
            display: None,
        };
        // (Busy for a moment, if another test starts a program just as the
        // script's written: it has the file open too, until it's started.)
        let status = loop {
            let mut start =
                command(&g, &ways(&prefixes, Some(&runner), &places, &japanese)).unwrap();
            match start.command.status() {
                Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy => {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                status => break status.unwrap(),
            }
        };
        assert!(status.success());
        let prefix = prefixes.join("1207");
        assert_eq!(
            std::fs::read_to_string(prefix.join("said")).unwrap().trim(),
            format!(
                "{} steamuser {} -w ja_JP.UTF-8",
                prefix.display(),
                game.join("Lamp.exe").display()
            )
        );
    }
}
