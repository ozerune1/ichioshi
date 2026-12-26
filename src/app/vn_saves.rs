//! A GOG game's saves synced with GOG ([`crate::vn::saves`]) around play:
//! before it starts (the newest saves here) and after it closes (yours up).
//! Games GOG syncs are synced whenever syncing's on (it is, unless you turn
//! it off); for a game GOG doesn't, you can turn Ichioshi's own syncing on
//! (its saves found by Ludusavi's manifest).

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::vn::library::Installed;
use crate::vn::{ludusavi, saves};

use super::vn_ui::{GogAccount, VnAction, VnMsg, fresh};
use super::{App, Msg};

/// How often GOG's settings for a game, and the manifest for one it has
/// none for, are asked again.
const WEEK: i64 = 7 * 24 * 3600;

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// A game's saves syncing, as the app has it.
#[derive(Default)]
pub(super) struct SaveSync {
    pub(super) state: saves::State,
    /// A sync (or a check) under way.
    pub(super) busy: bool,
}

/// What's asked of a job: GOG's settings for the game only (its page was
/// opened), or a sync (and then the game started).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Job {
    Check,
    Sync { then_play: bool },
}

impl App {
    fn saves_file(&self, product: u64) -> PathBuf {
        self.state_dir
            .join("vn-saves")
            .join(format!("{product}.json"))
    }

    /// The game's syncing (read from its file the first time).
    pub(super) fn save_sync(&mut self, id: u32, product: u64) -> &mut SaveSync {
        let path = self.saves_file(product);
        self.vn.saves.entry(id).or_insert_with(|| SaveSync {
            state: saves::State::load(&path),
            busy: false,
        })
    }

    /// The game, if its saves can be synced: a Windows game from GOG, with
    /// GOG signed in.
    pub(super) fn syncable(&self, id: u32) -> Option<(Installed, GogAccount)> {
        let game = self.vn.library.find(id)?.installed.clone()?;
        let account = self.vn.accounts.gog.clone()?;
        (game.gog != 0 && game.os == "windows").then_some((game, account))
    }

    /// Where the game's Windows folders are here: Windows' own; on the
    /// phone, its prefix in the runtime; elsewhere, its Wine prefix.
    pub(super) fn places(&self, game: &Installed) -> saves::Places {
        if cfg!(target_os = "windows") {
            return saves::Places::windows(&game.dir);
        }
        if cfg!(target_os = "android") {
            // (The runtime's: its container for the game, by its prefix's
            // name; see the phone's GameActivity.)
            let drive_c = self
                .state_dir
                .join("imagefs/home")
                .join(format!("xuser-ichioshi-{}", game.prefix_name()))
                .join(".wine/drive_c");
            return saves::Places::wine(&drive_c, "xuser", &game.dir);
        }
        // (Its user: the one it has, else Proton's, a new prefix's under
        // Wine too; see runners.)
        let prefix = self
            .state_dir
            .join("wine-prefixes")
            .join(game.prefix_name());
        let user = crate::vn::runners::prefix_user(&prefix);
        saves::Places::wine(&prefix.join("drive_c"), &user, &game.dir)
    }

    /// Whether you want the game's saves synced: syncing's on, and GOG
    /// syncs it (or it's not known yet whether it does), or you turned
    /// Ichioshi's own syncing on for it.
    pub(super) fn wants_sync(&mut self, id: u32, game: &Installed, account: &GogAccount) -> bool {
        if account.no_save_sync {
            return false;
        }
        let sync = self.save_sync(id, game.gog);
        sync.state.asked == 0 || sync.state.gog.is_some() || game.sync_anyway
    }

    /// Whether GOG syncs the game's saves, as far as is known here (its
    /// syncing as read so far: [`Self::wants_sync`] reads it first).
    pub(super) fn gog_syncs(&self, id: u32, game: &Installed, account: &GogAccount) -> bool {
        if account.no_save_sync {
            return false;
        }
        let s = self.vn.saves.get(&id).map(|s| &s.state);
        s.is_none_or(|s| s.asked == 0 || s.gog.is_some()) || game.sync_anyway
    }

    /// The game started, its saves synced first when they're to be.
    pub(super) fn play_with_saves(&mut self, id: u32) {
        match self.syncable(id) {
            Some((game, account)) if self.wants_sync(id, &game, &account) => {
                self.run_saves(id, Job::Sync { then_play: true });
            }
            _ if self.drive_wanted(id) => self.run_drive_saves(id, true, None),
            _ => self.start_game(id),
        }
    }

    /// The game closed: its saves synced.
    pub(super) fn game_closed(&mut self, id: u32) {
        if let Some((game, account)) = self.syncable(id)
            && self.wants_sync(id, &game, &account)
        {
            self.run_saves(id, Job::Sync { then_play: false });
        } else if self.drive_wanted(id) {
            self.run_drive_saves(id, false, None);
        }
    }

    /// Its page opened: whether GOG syncs it, found out (once a week).
    pub(super) fn check_saves(&mut self, id: u32) {
        self.load_save_states(id);
        let Some((game, _)) = self.syncable(id) else {
            return;
        };
        let sync = self.save_sync(id, game.gog);
        if sync.busy || now() - sync.state.asked < WEEK {
            return;
        }
        self.run_saves(id, Job::Check);
    }

    /// Games played but not synced after (the app was closed meanwhile):
    /// synced now.
    pub(super) fn sync_pending_saves(&mut self) {
        let ids: Vec<u32> = self
            .vn
            .library
            .items
            .iter()
            .filter(|e| e.installed.as_ref().is_some_and(|g| g.gog != 0))
            .map(|e| e.vn.id)
            .collect();
        for id in ids {
            let Some((game, _)) = self.syncable(id) else {
                continue;
            };
            if self.save_sync(id, game.gog).state.pending {
                self.game_closed(id);
            }
        }
    }

    fn run_saves(&mut self, id: u32, job: Job) {
        let Some((game, account)) = self.syncable(id) else {
            if job == (Job::Sync { then_play: true }) {
                self.start_game(id);
            }
            return;
        };
        let places = self.places(&game);
        let cache = self.state_dir.join("cache");
        let steam = self.vn.steam_apps(id);
        let folder = game
            .dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let sync = self.save_sync(id, game.gog);
        if sync.busy {
            // (One at a time; a game to start starts anyway.)
            if job == (Job::Sync { then_play: true }) {
                self.start_game(id);
            }
            return;
        }
        sync.busy = true;
        let mut state = sync.state.clone();
        if job != Job::Check {
            self.set_info("Syncing saves with GOG…");
        }
        let http = self.http.clone();
        let product = game.gog;
        let anyway = game.sync_anyway;
        self.spawn(async move {
            let urls = saves::Urls::default();
            let mut tokens = None;
            let result = async {
                let at = now();
                if state.client.is_none() {
                    state.client = Some(saves::client(&http, &urls, product).await?);
                }
                let client = state.client.clone().unwrap_or_default();
                if at - state.asked >= WEEK {
                    state.gog = saves::gog_folders(&http, &urls, &client).await?;
                    state.asked = at;
                }
                let Job::Sync { .. } = job else {
                    return anyhow::Ok(None);
                };
                let spots: Vec<saves::Spot> = if let Some(folders) = &state.gog {
                    folders
                        .iter()
                        .filter_map(|(name, at)| saves::gog_spot(name, at, &places))
                        .collect()
                } else if anyway {
                    if state.paths.is_empty() && at - state.looked >= WEEK {
                        let manifest = ludusavi::manifest(&http, &cache).await?;
                        let wanted = ludusavi::Wanted {
                            gog: product,
                            steam: &steam,
                            folder: &folder,
                        };
                        state.paths = ludusavi::find(&manifest, &wanted)
                            .map(|(_, paths)| paths)
                            .unwrap_or_default();
                        state.looked = at;
                    }
                    if state.paths.is_empty() {
                        anyhow::bail!("Ichioshi doesn't know where this game stores its saves");
                    }
                    state
                        .paths
                        .iter()
                        .filter_map(|p| saves::own_spot(p, &places))
                        .collect()
                } else {
                    return Ok(None);
                };
                let (t, refreshed) = fresh(&http, account.tokens).await?;
                if refreshed {
                    tokens = Some(t.clone());
                }
                let (access, user) = saves::token(&http, &urls, &t.refresh, &client).await?;
                let done =
                    saves::sync(&http, &urls, &access, &user, &client, &spots, &mut state).await?;
                Ok(Some(done))
            }
            .await
            .map_err(|e| format!("{e:#}"));
            Msg::Vn(VnMsg::Saves {
                id,
                job,
                tokens,
                state: Box::new(state),
                result,
            })
        });
    }

    /// A sync (or check) done: kept, said, and the game started if it was
    /// waiting on it.
    pub(super) fn saves_done(
        &mut self,
        id: u32,
        job: Job,
        mut state: saves::State,
        result: Result<Option<saves::Done>, String>,
    ) {
        let Some(product) = self
            .vn
            .library
            .find(id)
            .and_then(|e| e.installed.as_ref())
            .map(|g| g.gog)
        else {
            self.vn.saves.remove(&id);
            return;
        };
        let synced = matches!(result, Ok(Some(_)));
        match &result {
            Ok(Some(done)) => {
                if let Job::Sync { then_play: false } = job {
                    state.pending = false;
                }
                if done.up + done.down > 0 {
                    self.set_info(format!(
                        "Saves synced with GOG ({} up, {} down)",
                        done.up, done.down
                    ));
                } else if job != Job::Check {
                    self.set_info("Saves synced with GOG");
                }
            }
            Ok(None) => {}
            Err(e) => {
                state.error = e.clone();
                if job != Job::Check {
                    self.set_error(format!("Couldn't sync saves with GOG: {e}"));
                }
            }
        }
        // Played next: synced after it closes (or when Ichioshi next can).
        if job == (Job::Sync { then_play: true }) && (synced || result.is_err()) {
            state.pending = true;
        }
        if let Err(e) = state.save(&self.saves_file(product)) {
            tracing::warn!("couldn't save the saves' syncing: {e:#}");
        }
        self.vn.saves.insert(id, SaveSync { state, busy: false });
        if job == (Job::Sync { then_play: true }) {
            self.start_game(id);
        }
    }

    /// The line a game's page says of its saves, and a button (its label
    /// and what it does): none for games that aren't GOG's.
    pub(super) fn saves_line(&self, id: u32) -> Option<(String, Option<(&'static str, VnAction)>)> {
        let (game, account) = self.syncable(id)?;
        if account.no_save_sync {
            return Some(("GOG save syncing is off (in GOG's settings)".into(), None));
        }
        let empty = SaveSync::default();
        let sync = self.vn.saves.get(&id).unwrap_or(&empty);
        let s = &sync.state;
        let when = if s.synced > 0 {
            format!(" · {}", ago(now() - s.synced))
        } else {
            String::new()
        };
        let error = if s.error.is_empty() {
            String::new()
        } else {
            format!(" · Couldn't sync: {}", s.error)
        };
        if sync.busy {
            return Some(("Syncing saves with GOG…".into(), None));
        }
        if s.asked == 0 {
            return Some((
                "Saves will sync with GOG if it supports this game".into(),
                None,
            ));
        }
        if s.gog.is_some() {
            return Some((format!("Saves synced with GOG{when}{error}"), None));
        }
        if !game.sync_anyway {
            return Some((
                "GOG doesn't sync this game's saves, but Ichioshi can, using GOG's storage".into(),
                Some(("Sync saves", VnAction::SyncAnyway(id, true))),
            ));
        }
        Some((
            format!("Saves synced with GOG by Ichioshi{when}{error}"),
            Some(("Stop syncing saves", VnAction::SyncAnyway(id, false))),
        ))
    }

    /// Ichioshi's own syncing for a game GOG doesn't sync: on or off (on:
    /// synced now).
    pub(super) fn sync_anyway(&mut self, id: u32, on: bool) {
        let Some(e) = self.vn.library.items.iter_mut().find(|e| e.vn.id == id) else {
            return;
        };
        let Some(game) = e.installed.as_mut() else {
            return;
        };
        game.sync_anyway = on;
        self.vn.save_library();
        if on {
            self.run_saves(id, Job::Sync { then_play: false });
        }
    }

    /// Syncing saves with GOG, on or off for all games.
    pub(super) fn sync_saves_setting(&mut self, on: bool) {
        if let Some(g) = self.vn.accounts.gog.as_mut() {
            g.no_save_sync = !on;
        }
        self.vn.save_accounts();
    }
}

/// How long ago ("just now", "5 minutes ago", "3 days ago").
fn ago(secs: i64) -> String {
    match secs {
        ..60 => "just now".into(),
        60..3600 => format!("{} min ago", secs / 60),
        3600..86400 => format!("{} h ago", secs / 3600),
        _ => format!("{} ago", crate::app::counted(secs / 86400, "day")),
    }
}

/// The app's games' syncing, by visual novel.
pub(super) type Saves = HashMap<u32, SaveSync>;
