//! A visual novel's saves synced through Google Drive
//! ([`crate::vn::drive_saves`]) around play, as GOG's are
//! ([`super::vn_saves`]): before the game starts (the newest saves here) and
//! after it closes (yours up). For the games no store syncs (JAST, itch.io,
//! MangaGamer, Johren, DLsite, Denpasoft, a file, and a GOG game whose saves
//! GOG isn't syncing), with the Google sign-in made for syncing accounts
//! (Settings › Other devices). Steam's games are left to Steam Cloud.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::vn::drive_saves::{self, DriveStore, Keep, Outcome, State};
use crate::vn::library::Installed;
use crate::vn::{ludusavi, saves};

use super::vn_ui::{VnAction, VnMsg};
use super::{App, Msg};

/// How often the manifest is looked in again for a game it didn't know.
const WEEK: i64 = 7 * 24 * 3600;

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// A game's syncing through Drive, as the app has it.
#[derive(Default)]
pub(super) struct DriveSync {
    pub(super) state: State,
    /// A sync under way.
    pub(super) busy: bool,
}

/// The app's games' syncing through Drive, by visual novel.
pub(super) type DriveSaves = HashMap<u32, DriveSync>;

/// What's asked of a game's syncing, from its page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DriveDo {
    /// Synced through Drive (again), or not.
    On,
    Off,
    Now,
    /// The first sync's question: keep Drive's saves, or this device's.
    Keep(Keep),
    /// Synced though its saves are big.
    Big,
    /// This device's saves that another device's replaced: their folder.
    ShowKept,
}

impl App {
    /// A game's file name, from its key ("v12/jast-abc": "v12_jast-abc").
    fn drive_saves_name(key: &str) -> String {
        key.chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' {
                    c
                } else {
                    '_'
                }
            })
            .collect()
    }

    fn drive_saves_file(&self, key: &str) -> PathBuf {
        self.state_dir
            .join("vn-drive-saves")
            .join(format!("{}.json", Self::drive_saves_name(key)))
    }

    /// Where this device's saves replaced by another's are kept.
    fn drive_saves_kept(&self, key: &str) -> PathBuf {
        self.state_dir
            .join("vn-drive-saves/kept")
            .join(Self::drive_saves_name(key))
    }

    /// The game and its key, if its saves are Drive's to sync: a Windows
    /// game, not Steam's, not one GOG syncs (as far as is known: see
    /// [`Self::load_save_states`]).
    fn drive_game(&self, id: u32) -> Option<(Installed, String)> {
        let game = self.vn.library.find(id)?.installed.clone()?;
        if game.os != "windows" || game.steam.is_some() {
            return None;
        }
        if let Some((g, account)) = self.syncable(id)
            && self.gog_syncs(id, &g, &account)
        {
            return None;
        }
        let key = drive_saves::game_key(id, &game);
        Some((game, key))
    }

    /// The game's syncing, with GOG and through Drive, read from their
    /// files (if they weren't yet).
    pub(super) fn load_save_states(&mut self, id: u32) {
        let gog = self
            .vn
            .library
            .find(id)
            .and_then(|e| e.installed.as_ref())
            .map_or(0, |g| g.gog);
        if gog != 0 {
            self.save_sync(id, gog);
        }
        if let Some((_, key)) = self.drive_game(id) {
            self.drive_sync(id, &key);
        }
    }

    /// The game's syncing (read from its file the first time).
    fn drive_sync(&mut self, id: u32, key: &str) -> &mut DriveSync {
        let path = self.drive_saves_file(key);
        self.vn.drive_saves.entry(id).or_insert_with(|| DriveSync {
            state: State::load(&path),
            busy: false,
        })
    }

    /// Whether the game's saves go through Drive now: signed in to Google
    /// for syncing, syncing saves on, and not turned off for the game.
    pub(super) fn drive_wanted(&mut self, id: u32) -> bool {
        if !self.devices.sync.signed_in() || self.devices.sync.config.saves_off {
            return false;
        }
        self.load_save_states(id);
        let Some((_, key)) = self.drive_game(id) else {
            return false;
        };
        !self.drive_sync(id, &key).state.off
    }

    /// Played but not synced since (the app closed meanwhile): synced now.
    pub(super) fn sync_pending_drive_saves(&mut self) {
        let ids: Vec<u32> = self
            .vn
            .library
            .items
            .iter()
            .filter(|e| e.installed.is_some())
            .map(|e| e.vn.id)
            .collect();
        for id in ids {
            if !self.drive_wanted(id) {
                continue;
            }
            let Some((_, key)) = self.drive_game(id) else {
                continue;
            };
            if self.drive_sync(id, &key).state.pending {
                self.run_drive_saves(id, false, None);
            }
        }
    }

    /// The game's saves synced through Drive (then the game started, if
    /// `then_play`); `keep` answers the first sync's question.
    pub(super) fn run_drive_saves(&mut self, id: u32, then_play: bool, keep: Option<Keep>) {
        self.load_save_states(id);
        let drive = self.devices.sync.drive();
        let (Some(drive), Some((game, key))) = (drive, self.drive_game(id)) else {
            if then_play {
                self.start_game(id);
            }
            return;
        };
        let places = self.places(&game);
        let cache = self.state_dir.join("cache");
        let backups = self.drive_saves_kept(&key);
        let steam = self.vn.steam_apps(id);
        let folder = game
            .dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let sync = self.drive_sync(id, &key);
        if sync.busy {
            // (One at a time; a game to start starts anyway.)
            if then_play {
                self.start_game(id);
            }
            return;
        }
        sync.busy = true;
        let mut state = sync.state.clone();
        self.set_info("Syncing saves with Google Drive…");
        let http = self.http.clone();
        let device = super::devices_ui::device_name();
        let install = game.dir.clone();
        let product = game.gog;
        self.spawn(async move {
            let result = async {
                let at = now();
                if state.paths.is_empty() && at - state.looked >= WEEK {
                    let wanted = ludusavi::Wanted {
                        gog: product,
                        steam: &steam,
                        folder: &folder,
                    };
                    // (Without the manifest, what the engine does; the
                    // manifest's asked again next time.)
                    match ludusavi::manifest(&http, &cache).await {
                        Ok(manifest) => {
                            state.paths = ludusavi::find(&manifest, &wanted)
                                .map(|(_, paths)| paths)
                                .unwrap_or_default();
                            state.looked = at;
                        }
                        Err(e) => tracing::warn!("couldn't get Ludusavi's manifest: {e:#}"),
                    }
                }
                let paths = if state.paths.is_empty() {
                    drive_saves::engine_paths(&install)
                } else {
                    state.paths.clone()
                };
                let spots: Vec<saves::Spot> = paths
                    .iter()
                    .filter_map(|p| saves::own_spot(p, &places))
                    .collect();
                if spots.is_empty() {
                    anyhow::bail!("Ichioshi doesn't know where this game stores its saves");
                }
                let store = DriveStore {
                    drive,
                    game: key,
                    device,
                };
                drive_saves::sync(&store, &spots, &mut state, keep, &backups, at).await
            }
            .await;
            let result = result.map_err(|e| {
                state.too_big = e.downcast_ref::<drive_saves::TooBig>().is_some();
                format!("{e:#}")
            });
            Msg::Vn(VnMsg::DriveSaves {
                id,
                then_play,
                state: Box::new(state),
                result,
            })
        });
    }

    /// A sync done: kept, said, and the game started if it was waiting on
    /// it.
    pub(super) fn drive_saves_done(
        &mut self,
        id: u32,
        then_play: bool,
        mut state: State,
        result: Result<Outcome, String>,
    ) {
        let Some((_, key)) = self.drive_game(id) else {
            self.vn.drive_saves.remove(&id);
            if then_play {
                self.start_game(id);
            }
            return;
        };
        match &result {
            Ok(Outcome::Synced(done)) => {
                state.too_big = false;
                if !then_play {
                    state.pending = false;
                }
                if done.replaced > 0 {
                    self.set_info(format!(
                        "Newer saves from your other device replaced {} on this one. The old \
                         ones are backed up (see the game's page)",
                        crate::app::counted(done.replaced, "file")
                    ));
                } else if done.up + done.down > 0 {
                    self.set_info(format!(
                        "Saves synced with Google Drive ({} up, {} down)",
                        done.up, done.down
                    ));
                } else {
                    self.set_info("Saves synced with Google Drive");
                }
            }
            Ok(Outcome::Ask(n)) => {
                self.set_info(format!(
                    "This device and Google Drive have different saves for this game ({n} {}). \
                     Choose which to keep on the game's page. Nothing was changed.",
                    if *n == 1 { "file" } else { "files" }
                ));
            }
            Err(e) => {
                state.error = e.clone();
                self.set_error(format!("Couldn't sync saves with Google Drive: {e}"));
            }
        }
        // Played next: synced after it closes (or when Ichioshi next can).
        if then_play {
            state.pending = true;
        }
        if let Err(e) = state.save(&self.drive_saves_file(&key)) {
            tracing::warn!("couldn't save the saves' syncing: {e:#}");
        }
        self.vn
            .drive_saves
            .insert(id, DriveSync { state, busy: false });
        if then_play {
            self.start_game(id);
        }
    }

    /// What's asked from the game's page.
    pub(super) fn drive_saves_action(&mut self, id: u32, what: DriveDo) {
        self.load_save_states(id);
        let Some((_, key)) = self.drive_game(id) else {
            return;
        };
        let path = self.drive_saves_file(&key);
        let kept = self.drive_saves_kept(&key);
        let sync = self.drive_sync(id, &key);
        match what {
            DriveDo::On | DriveDo::Off => {
                sync.state.off = what == DriveDo::Off;
                let off = sync.state.off;
                if let Err(e) = sync.state.save(&path) {
                    tracing::warn!("couldn't save the saves' syncing: {e:#}");
                }
                if !off {
                    self.run_drive_saves(id, false, None);
                }
            }
            DriveDo::Now => self.run_drive_saves(id, false, None),
            DriveDo::Keep(keep) => self.run_drive_saves(id, false, Some(keep)),
            DriveDo::Big => {
                sync.state.big_ok = true;
                self.run_drive_saves(id, false, None);
            }
            DriveDo::ShowKept => {
                let dir = sync.state.kept.clone().unwrap_or(kept);
                if let Err(e) = super::open_folder(&dir) {
                    self.set_error(format!("Couldn't open the folder: {e}"));
                }
            }
        }
    }

    /// The line a game's page says of its saves in Drive, and its buttons
    /// (label, action): none for a game whose saves aren't Drive's to
    /// sync.
    pub(super) fn drive_saves_line(
        &self,
        id: u32,
    ) -> Option<(String, Vec<(&'static str, VnAction)>)> {
        let (game, _) = self.drive_game(id)?;
        let sync = &self.devices.sync;
        if !sync.signed_in() {
            // (A GOG game has GOG's line already.)
            return (game.gog == 0).then(|| {
                (
                    "Saves stay on this device. To sync them between your devices, sign in to \
                     Google in Settings › Other devices"
                        .to_owned(),
                    Vec::new(),
                )
            });
        }
        if sync.config.saves_off {
            return Some((
                "Google Drive save syncing is off (Settings › Other devices)".to_owned(),
                Vec::new(),
            ));
        }
        let d = |w| VnAction::DriveSaves(id, w);
        let empty = DriveSync::default();
        let s = self.vn.drive_saves.get(&id).unwrap_or(&empty);
        let st = &s.state;
        if st.off {
            return Some((
                "Google Drive save syncing is off for this game".to_owned(),
                vec![("Sync saves", d(DriveDo::On))],
            ));
        }
        if s.busy {
            return Some(("Syncing saves with Google Drive…".to_owned(), Vec::new()));
        }
        if let Some(n) = st.ask {
            return Some((
                format!(
                    "This device and Google Drive have different saves for this game ({n} {}). \
                     Which do you want to keep? If you keep the Google Drive saves, this \
                     device's saves are backed up first.",
                    if n == 1 { "file" } else { "files" }
                ),
                vec![
                    ("Keep Google Drive saves", d(DriveDo::Keep(Keep::Drive))),
                    ("Keep this device's saves", d(DriveDo::Keep(Keep::Here))),
                ],
            ));
        }
        if st.too_big && !st.big_ok {
            return Some((
                format!("Saves not synced with Google Drive: {}", st.error),
                vec![
                    ("Sync anyway", d(DriveDo::Big)),
                    ("Stop syncing saves", d(DriveDo::Off)),
                ],
            ));
        }
        let mut said = if st.synced > 0 {
            format!(
                "Saves synced with Google Drive · {}",
                ago(now() - st.synced)
            )
        } else {
            "Saves sync with Google Drive before the game starts and after it closes".to_owned()
        };
        if !st.error.is_empty() {
            said.push_str(&format!(" · Couldn't sync: {}", st.error));
        }
        let mut buttons = vec![
            ("Sync now", d(DriveDo::Now)),
            ("Stop syncing saves", d(DriveDo::Off)),
        ];
        if st.replaced > 0 && st.kept.is_some() {
            said.push_str(&format!(
                " · Newer saves from another device replaced {} on this one (the old ones are \
                 backed up in Ichioshi's folder)",
                crate::app::counted(st.replaced, "file")
            ));
            if !cfg!(target_os = "android") {
                buttons.push(("Show backed-up saves", d(DriveDo::ShowKept)));
            }
        }
        Some((said, buttons))
    }
}

/// How long ago ("just now", "5 min ago", "3 days ago").
fn ago(secs: i64) -> String {
    match secs {
        ..60 => "just now".into(),
        60..3600 => format!("{} min ago", secs / 60),
        3600..86400 => format!("{} h ago", secs / 3600),
        _ => format!("{} ago", crate::app::counted(secs / 86400, "day")),
    }
}
