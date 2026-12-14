//! Steam's controller layout for a visual novel added to its library (see
//! steam_shortcuts): Ichioshi's own, made for reading (see
//! `assets/steam/controller_neptune_ichioshi_vn.vdf`: the right trigger or
//! A to go on, the left trigger or B for the menu, the trackpad or left
//! stick as the mouse, X held to skip, L1 for the backlog), in place of
//! Steam's gamepad layout, which does nothing in most of them.
//!
//! Steam Input finds its layouts (templates) in
//! `controller_base/templates` under Steam's folder, and the one picked for
//! each game per account and kind of controller in
//! `steamapps/common/Steam Controller Configs/<account>/config/
//! configset_controller_neptune.vdf` (the Steam Deck's), a non-Steam game's
//! by its name in lower case. Steam reads it when it starts, as it does its
//! list of games. One the player picked for the game themselves is kept;
//! taken out of Steam, only Ichioshi's goes.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use super::steam::{Vdf, VdfValue};

/// Its file's name in Steam's templates.
pub const TEMPLATE: &str = "controller_neptune_ichioshi_vn.vdf";

/// The layout itself.
const LAYOUT: &str = include_str!("../../assets/steam/controller_neptune_ichioshi_vn.vdf");

/// Where a Steam account's things are, from its list of games
/// (`<Steam>/userdata/<account>/config/shortcuts.vdf`): Steam's folder and
/// the account. None: not a list in Steam's folder.
fn place_of(shortcuts: &Path) -> Option<(PathBuf, String)> {
    let config = shortcuts.parent()?;
    let account = config.parent()?;
    let userdata = account.parent()?;
    let name = account.file_name()?.to_str()?;
    let ok = config.file_name()? == "config"
        && userdata.file_name()? == "userdata"
        && name.parse::<u64>().is_ok();
    ok.then_some(())?;
    Some((userdata.parent()?.to_owned(), name.to_owned()))
}

/// The Steam Deck's layouts picked for an account's games.
fn configset(root: &Path, account: &str) -> PathBuf {
    root.join("steamapps/common/Steam Controller Configs")
        .join(account)
        .join("config/configset_controller_neptune.vdf")
}

/// A game's key there: a non-Steam game's name, in lower case.
fn key_of(name: &str) -> String {
    name.to_lowercase()
}

fn read(file: &Path) -> Result<(String, Vdf)> {
    let text = match std::fs::read_to_string(file) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e).with_context(|| format!("couldn't read {}", file.display())),
    };
    let v = Vdf::parse(&text);
    Ok((text, v))
}

/// `v` written to `file`, Steam's file as it was (`before`) kept beside it
/// (….vdf.ichioshi-backup).
fn write(file: &Path, before: &str, v: &Vdf) -> Result<()> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    if !before.is_empty() {
        std::fs::write(file.with_extension("vdf.ichioshi-backup"), before)
            .with_context(|| format!("couldn't keep a copy of {}", file.display()))?;
    }
    let tmp = file.with_extension("vdf.ichioshi-new");
    std::fs::write(&tmp, v.to_text())?;
    std::fs::rename(&tmp, file).with_context(|| format!("couldn't write {}", file.display()))
}

/// Ichioshi's layout picked for the non-Steam game `name` in the account
/// whose list of games is `shortcuts`, and put in Steam's templates. Not
/// when the player picked another for it (kept), or the list isn't in
/// Steam's folder. Whether it's picked.
pub fn set(shortcuts: &Path, name: &str) -> Result<bool> {
    let Some((root, account)) = place_of(shortcuts) else {
        return Ok(false);
    };
    let templates = root.join("controller_base/templates");
    let template = templates.join(TEMPLATE);
    if std::fs::read_to_string(&template).ok().as_deref() != Some(LAYOUT) {
        std::fs::create_dir_all(&templates)
            .and_then(|()| std::fs::write(&template, LAYOUT))
            .with_context(|| format!("couldn't write {}", template.display()))?;
    }
    let file = configset(&root, &account);
    let (before, mut v) = read(&file)?;
    let games = v.block_mut("controller_config");
    let key = key_of(name);
    if let Some(game) = games.block(&key) {
        if game.text("template") == Some(TEMPLATE) {
            return Ok(true);
        }
        return Ok(false);
    }
    let mut game = Vdf::default();
    game.put("template", VdfValue::Text(TEMPLATE.into()));
    games.put(&key, VdfValue::Block(game));
    write(&file, &before, &v)?;
    Ok(true)
}

/// Ichioshi's layout no longer picked for the non-Steam game `name` (taken
/// out of Steam's list): one the player picked is left. Whether it was
/// Ichioshi's.
pub fn unset(shortcuts: &Path, name: &str) -> Result<bool> {
    let Some((root, account)) = place_of(shortcuts) else {
        return Ok(false);
    };
    let file = configset(&root, &account);
    if !file.exists() {
        return Ok(false);
    }
    let (before, mut v) = read(&file)?;
    let games = v.block_mut("controller_config");
    let key = key_of(name);
    let ours = (games.block(&key)).is_some_and(|g| g.text("template") == Some(TEMPLATE));
    if !ours {
        return Ok(false);
    }
    games.take(&key);
    write(&file, &before, &v)?;
    Ok(true)
}

/// The layout picked for the non-Steam game `name`, if any: its template's
/// file name (Ichioshi's: TEMPLATE).
#[cfg(test)]
pub fn picked(shortcuts: &Path, name: &str) -> Option<String> {
    let (root, account) = place_of(shortcuts)?;
    let (_, v) = read(&configset(&root, &account)).ok()?;
    let games = v.block("controller_config")?;
    let game = games.block(&key_of(name))?;
    game.text("template").map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The layout as Steam reads it: its keys, each control's group in use
    /// and the clicks a visual novel needs.
    #[test]
    fn ichioshis_layout_reads() {
        let v = Vdf::parse(LAYOUT);
        let m = v.block("controller_mappings").unwrap();
        assert_eq!(m.text("controller_type"), Some("controller_neptune"));
        assert_eq!(m.text("version"), Some("3"));
        let groups: Vec<&Vdf> = (m.blocks())
            .filter(|(k, _)| *k == "group")
            .map(|g| g.1)
            .collect();
        let ids: Vec<&str> = groups.iter().filter_map(|g| g.text("id")).collect();
        let preset = m.block("preset").unwrap();
        let sources = preset.block("group_source_bindings").unwrap();
        for (id, said) in sources.texts() {
            assert!(ids.contains(&id), "group {id}");
            assert!(said.ends_with(" active"), "{said}");
        }
        assert_eq!(sources.texts().count(), ids.len());
        let all = LAYOUT;
        for b in [
            "mouse_button LEFT",
            "mouse_button RIGHT",
            "key_press LEFT_CONTROL",
        ] {
            assert!(all.contains(b), "{b}");
        }
        assert_eq!(LAYOUT.matches('{').count(), LAYOUT.matches('}').count());
    }

    /// Picked for a game added (the template put in Steam's folder too),
    /// once; one the player picked kept; taken out, only Ichioshi's goes,
    /// the others in the file left as they were.
    #[test]
    fn picked_for_a_game_in_steam() {
        let dir = tempfile::tempdir().unwrap();
        let steam = dir.path().join("Steam");
        let shortcuts = steam.join("userdata/1002/config/shortcuts.vdf");
        let set_file = configset(&steam, "1002");
        std::fs::create_dir_all(set_file.parent().unwrap()).unwrap();
        std::fs::write(
            &set_file,
            "\"controller_config\"\n{\n\t\"night tide\"\n\t{\n\t\t\"workshop\"\t\t\"123\"\n\t}\n\
             \t\"440\"\n\t{\n\t\t\"autosave\"\t\t\"1\"\n\t}\n}\n",
        )
        .unwrap();
        assert!(set(&shortcuts, "Lamp Street").unwrap());
        assert_eq!(picked(&shortcuts, "Lamp Street").as_deref(), Some(TEMPLATE));
        let template = steam.join("controller_base/templates").join(TEMPLATE);
        assert_eq!(std::fs::read_to_string(&template).unwrap(), LAYOUT);
        assert!(set_file.with_extension("vdf.ichioshi-backup").exists());
        // (Again: nothing changes.)
        let once = std::fs::read_to_string(&set_file).unwrap();
        assert!(set(&shortcuts, "Lamp Street").unwrap());
        assert_eq!(std::fs::read_to_string(&set_file).unwrap(), once);
        // The player's own pick kept, and not taken out.
        assert!(!set(&shortcuts, "Night Tide").unwrap());
        assert_eq!(picked(&shortcuts, "Night Tide"), None);
        assert!(!unset(&shortcuts, "Night Tide").unwrap());
        let v = Vdf::parse(&std::fs::read_to_string(&set_file).unwrap());
        let games = v.block("controller_config").unwrap();
        assert_eq!(
            games.block("night tide").unwrap().text("workshop"),
            Some("123")
        );
        // Taken out: only Ichioshi's.
        assert!(unset(&shortcuts, "Lamp Street").unwrap());
        assert_eq!(picked(&shortcuts, "Lamp Street"), None);
        let v = Vdf::parse(&std::fs::read_to_string(&set_file).unwrap());
        let games = v.block("controller_config").unwrap();
        assert!(games.block("night tide").is_some());
        assert_eq!(games.block("440").unwrap().text("autosave"), Some("1"));
        assert!(!unset(&shortcuts, "Lamp Street").unwrap());
    }

    /// No file of picks yet: made. A list not in Steam's folder: nothing
    /// done.
    #[test]
    fn picked_with_none_yet_or_nowhere() {
        let dir = tempfile::tempdir().unwrap();
        let steam = dir.path().join("Steam");
        let shortcuts = steam.join("userdata/1002/config/shortcuts.vdf");
        assert!(set(&shortcuts, "Lamp Street").unwrap());
        let text = std::fs::read_to_string(configset(&steam, "1002")).unwrap();
        assert_eq!(
            text,
            format!(
                "\"controller_config\"\n{{\n\t\"lamp street\"\n\t{{\n\t\t\"template\"\t\t\"{TEMPLATE}\"\n\t}}\n}}\n"
            )
        );
        let elsewhere = dir.path().join("config/shortcuts.vdf");
        assert!(!set(&elsewhere, "Lamp Street").unwrap());
        assert!(!unset(&elsewhere, "Lamp Street").unwrap());
        assert!(!dir.path().join("controller_base").exists());
    }
}
