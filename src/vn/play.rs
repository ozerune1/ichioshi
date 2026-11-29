//! Starting a game Ichioshi downloaded: on Windows, itself; on Linux and
//! macOS, its own build itself, or a Windows build through Wine or Proton
//! (see runners; each game its own prefix). On Android, the phone's own
//! runtime starts it (Wine, an x86 emulator and graphics drivers it
//! downloads; see mobile).

use std::path::Path;

use anyhow::{Context, Result, bail};

use super::library::Installed;
use super::runners::{self, Places, Runner};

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

/// The builds that can be played here, the best first.
pub fn builds_wanted() -> &'static [&'static str] {
    match os_here() {
        "linux" => &["linux", "windows"],
        "osx" => &["osx", "windows"],
        _ => &["windows"],
    }
}

/// How a game starts here: the command (not yet run). A Windows build
/// elsewhere runs with `runner` (Wine or Proton, found in `places`).
pub fn command(
    game: &Installed,
    prefixes: &Path,
    runner: Option<&Runner>,
    places: &Places,
) -> Result<std::process::Command> {
    let exe = game.dir.join(&game.exe);
    if !exe.is_file() {
        bail!(
            "its files aren't all there ({} is missing)",
            game.exe.display()
        );
    }
    let working = game.dir.join(&game.working_dir);
    let working = if working.is_dir() {
        working
    } else {
        exe.parent().unwrap_or(&game.dir).to_owned()
    };
    let args: Vec<String> = split_args(&game.args);
    let mut cmd = if game.os == "windows" && os_here() != "windows" {
        let runner = runner.context(
            "Windows games need Wine or Proton here: install Wine (your system's package \
             manager has it), or download a version in Settings › Player",
        )?;
        runners::command(runner, places, &exe, &prefixes.join(game.gog.to_string()))?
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
    Ok(cmd)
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
        let status = command(&g, dir.path(), None, &places)
            .unwrap()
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
        let err = command(&g, &prefixes, None, &places).unwrap_err();
        assert!(format!("{err:#}").contains("Wine or Proton"), "{err:#}");

        let wine = dir.path().join("wine");
        std::fs::write(
            &wine,
            "#!/bin/sh\necho \"$WINEPREFIX $USER $1 $2\" > \"$WINEPREFIX/said\"\n",
        )
        .unwrap();
        std::fs::set_permissions(&wine, std::fs::Permissions::from_mode(0o755)).unwrap();
        let runner = Runner {
            kind: runners::Kind::Wine,
            name: "Wine".into(),
            path: wine,
            source: runners::Source::System,
        };
        let status = command(&g, &prefixes, Some(&runner), &places)
            .unwrap()
            .status()
            .unwrap();
        assert!(status.success());
        let prefix = prefixes.join("1207");
        assert_eq!(
            std::fs::read_to_string(prefix.join("said")).unwrap().trim(),
            format!(
                "{} steamuser {} -w",
                prefix.display(),
                game.join("Lamp.exe").display()
            )
        );
    }
}
