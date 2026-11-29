//! Starting a game Ichioshi downloaded: on Windows, itself; on Linux and
//! macOS, its own build itself, or a Windows build through Wine (each game
//! its own Wine prefix). On Android, the phone's own runtime starts it
//! (Wine, an x86 emulator and graphics drivers it downloads; see mobile).

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use super::library::Installed;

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

/// Wine, when it's installed (on Linux and macOS).
pub fn wine() -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .flat_map(|d| ["wine", "wine64"].map(|n| d.join(n)))
        .find(|p| p.is_file())
}

/// Whether a build for `os` can be started here (a Windows one elsewhere
/// needs Wine).
pub fn playable_here(os: &str) -> bool {
    match (os_here(), os) {
        (here, os) if here == os => true,
        ("linux" | "osx", "windows") => cfg!(target_os = "android") || wine().is_some(),
        _ => false,
    }
}

/// How a game starts here: the command (not yet run).
pub fn command(game: &Installed, prefixes: &Path) -> Result<std::process::Command> {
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
        let wine = wine().context(
            "Windows games need Wine here: install it (your system's package manager has it)",
        )?;
        let prefix = prefixes.join(game.gog.to_string());
        std::fs::create_dir_all(&prefix)?;
        let mut c = std::process::Command::new(wine);
        c.env("WINEPREFIX", &prefix)
            // (No "Wine wants to install Mono/Gecko" questions.)
            .env("WINEDLLOVERRIDES", "mscoree,mshtml=")
            .arg(&exe);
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
    Ok(cmd)
}

/// Start a game; it runs on its own.
pub fn start(game: &Installed, prefixes: &Path) -> Result<()> {
    let mut child = command(game, prefixes)?
        .spawn()
        .context("couldn't start it")?;
    std::thread::spawn(move || child.wait());
    Ok(())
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
        let status = command(&g, dir.path()).unwrap().status().unwrap();
        assert!(status.success());
        assert_eq!(
            std::fs::read_to_string(game.join("started"))
                .unwrap()
                .trim(),
            "hi"
        );
        assert!(builds_wanted().contains(&"windows"));
    }
}
