//! Visual novels: Discover and Search (VNDB's), a visual novel's page
//! (VNDB's details; where you have it, on Steam or GOG), the library of
//! them, your VNDB list (with a token from VNDB), and the game itself: a
//! GOG game downloaded and started by Ichioshi (its own runtime on the
//! phone), a Steam game installed and started through Steam.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use super::discover_ui::{Loaded, More, Paged};
use super::{App, DeleteTarget, Msg, Origin, Page};
use crate::media::MediaKind;
use crate::vn::library::Installed;
use crate::vn::vndb::{self, Ask, Label, ListEntry, Release, Sort, Vn};
use crate::vn::{
    VnLibrary, gog, locale_remulator, phone_runtime, play, runners, steam, steam_cm, steam_depot,
    windows_locale,
};

/// How long a page of visual novels is kept.
const KEEP: Duration = Duration::from_secs(15 * 60);
/// How often your VNDB list, and what you own, are read again.
const LIST_EVERY: Duration = Duration::from_secs(10 * 60);
const STORES_EVERY: Duration = Duration::from_secs(30 * 60);

/// The languages to look for visual novels in (VNDB's codes).
pub(super) const LANGUAGES: [(&str, Option<&str>); 7] = [
    ("Any language", None),
    ("English", Some("en")),
    ("Japanese", Some("ja")),
    ("Chinese", Some("zh-Hans")),
    ("Korean", Some("ko")),
    ("Spanish", Some("es")),
    ("Russian", Some("ru")),
];

/// What a Steam game downloaded into Ichioshi can't do.
pub(super) const STEAM_NOTE: &str = "A game that needs Steam itself running (Steam's DRM, or \
     Steamworks it can't start without) won't start this way: play it through Steam.";

/// What Steam Guard asks for, said.
pub(super) fn guard_said(g: &steam_cm::Guard) -> String {
    let mut ways = Vec::new();
    if g.app_code {
        ways.push("type the code Steam's app shows (Steam Guard)".to_owned());
    }
    if let Some(domain) = &g.email_code {
        ways.push(if domain.is_empty() {
            "type the code Steam emailed you".to_owned()
        } else {
            format!("type the code Steam emailed you (at …@{domain})")
        });
    }
    if g.app_approval {
        ways.push("approve the sign-in in Steam's app".to_owned());
    }
    if g.email_approval {
        ways.push("follow the link Steam emailed you".to_owned());
    }
    if ways.is_empty() {
        return "Waiting for Steam…".into();
    }
    let mut said = format!("Steam Guard: {}", ways.join(", or "));
    said.push('.');
    said
}

/// What signing in to Steam with your password is for, said.
pub(super) const STEAM_LOGIN_SAID: &str = "To download Steam's games into Ichioshi and play them \
     here: sign in with your account name and password. They go to Steam alone; Ichioshi keeps \
     the sign-in Steam gives back, never your password.";

/// A visual novel's details, and its releases.
pub(super) type Details = (Vn, Vec<Release>);

/// Your accounts: VNDB's (your list), Steam's and GOG's (what you own).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Accounts {
    pub(super) vndb: Option<VndbAccount>,
    pub(super) steam: Option<SteamAccount>,
    pub(super) gog: Option<GogAccount>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct VndbAccount {
    pub(super) token: String,
    pub(super) user: String,
    pub(super) name: String,
    pub(super) can_write: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct SteamAccount {
    pub(super) id: u64,
    pub(super) name: String,
    /// A Web API key of yours (for when your profile's games are private).
    pub(super) key: Option<String>,
    /// Signed in with your password too: what Steam gave back (its games
    /// are downloaded with it, and your games read from your licenses).
    pub(super) login: Option<steam_cm::Login>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct GogAccount {
    pub(super) tokens: gog::Tokens,
    pub(super) name: String,
    /// Games' saves not synced with GOG (they are unless turned off).
    pub(super) no_save_sync: bool,
}

/// Your settings for visual novels' games.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct VnSettings {
    /// What runs Windows games on Linux (Wine's program or Proton's
    /// folder); none: automatic (the system's Wine, else the newest Proton).
    pub(super) runner: Option<PathBuf>,
    /// How the phone's runtime runs Windows games (a game's own picks
    /// over these).
    pub(super) phone: phone_runtime::Options,
    /// Windows' locale for games (a game's own picks over these; not
    /// picked: English on the phone, the system's own on a computer).
    pub(super) locale: windows_locale::Locale,
}

/// A Wine or Proton build being downloaded.
pub(super) struct RunnerDownload {
    pub(super) release: runners::Release,
    pub(super) progress: Arc<gog::Progress>,
}

/// Which visual novels the library shows. Each but Hidden leaves out the
/// ones hidden.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum VnFilter {
    /// Your active library: the ones you've added (or downloaded), not
    /// your list's or your games' that you haven't.
    #[default]
    Active,
    /// Those, and your VNDB list's and your games'.
    All,
    Label(Label),
    /// Those whose game you own (on Steam or GOG).
    Owned,
    /// Those whose game you own on Steam.
    Steam,
    /// Those whose game you own on GOG.
    Gog,
    /// The ones hidden.
    Hidden,
}

/// A game being downloaded.
pub(super) struct Download {
    pub(super) progress: Arc<gog::Progress>,
    /// What it's doing ("Asking GOG…", "Downloading").
    pub(super) what: String,
    /// Where from ("GOG", "Steam").
    pub(super) store: &'static str,
}

impl Download {
    /// What it's doing, said (how far it's got, once it's downloading).
    pub(super) fn said(&self) -> String {
        let total = self.progress.total.load(Ordering::Relaxed);
        let done = self.progress.done.load(Ordering::Relaxed);
        if total == 0 {
            self.what.clone()
        } else {
            format!(
                "Downloading from {} · {} of {}",
                self.store,
                super::fmt_bytes(done),
                super::fmt_bytes(total)
            )
        }
    }
}

/// A game for the phone's runtime to start.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(super) struct Launch {
    pub(super) title: String,
    pub(super) dir: PathBuf,
    pub(super) exe: PathBuf,
    pub(super) args: String,
    pub(super) working_dir: PathBuf,
    /// Where its Wine prefix is.
    pub(super) prefix: PathBuf,
    /// The locale it runs in (see phone_runtime::locale).
    pub(super) locale: String,
    /// What runs it (see phone_runtime; empty: automatic).
    pub(super) proton: String,
    pub(super) driver: String,
    pub(super) dxvk: String,
    pub(super) resolution: String,
    /// Alt+Enter sent when it opens in a window.
    pub(super) fullscreen: bool,
}

#[derive(Default)]
pub(super) struct VnState {
    pub(super) ask: Ask,
    /// What's typed in Discover's search box.
    pub(super) typed: String,
    pub(super) cache: HashMap<Ask, (Loaded<Paged<Vn>>, Instant)>,
    pub(super) library: VnLibrary,
    /// Visual novels' details (and their releases).
    pub(super) details: HashMap<u32, (Loaded<Details>, Instant)>,
    path: PathBuf,
    pub(super) accounts: Accounts,
    /// Your VNDB list.
    pub(super) list: HashMap<u32, ListEntry>,
    /// Visual novels on your list, or of games you own, that aren't in the
    /// library: as VNDB has them.
    pub(super) known: HashMap<u32, Vn>,
    known_asked: HashSet<u32>,
    list_at: Option<Instant>,
    list_loading: bool,
    pub(super) list_error: Option<String>,
    /// List changes on their way to VNDB.
    pub(super) saving: HashSet<u32>,
    pub(super) steam_owned: HashSet<u32>,
    pub(super) gog_owned: Vec<gog::Owned>,
    /// The visual novels of games you own on Steam, and on GOG (as VNDB
    /// links them).
    pub(super) steam_vns: HashSet<u32>,
    pub(super) gog_vns: HashSet<u32>,
    stores_at: Option<Instant>,
    stores_loading: bool,
    pub(super) store_error: Option<String>,
    pub(super) steam_installed: HashSet<u32>,
    steam_scanned: Option<Instant>,
    /// Signing in to Steam (cancelled by setting it).
    pub(super) signing_in_steam: Option<Arc<AtomicBool>>,
    /// Signing in to Steam with your password (Steam Guard's code typed
    /// into it).
    pub(super) steam_login: Option<Arc<steam_cm::SignIn>>,
    pub(super) typed_steam_account: String,
    pub(super) typed_steam_password: String,
    pub(super) typed_steam_code: String,
    pub(super) signing_in_vndb: bool,
    pub(super) signing_in_gog: bool,
    pub(super) typed_token: String,
    pub(super) typed_gog: String,
    pub(super) typed_steam_key: String,
    pub(super) downloads: HashMap<u32, Download>,
    pub(super) filter: VnFilter,
    /// What went wrong with a visual novel's game (by visual novel).
    pub(super) errors: HashMap<u32, String>,
    /// A game for the phone's runtime to start (the phone takes it).
    pub(super) launch: Option<Launch>,
    /// Games' saves syncing with GOG (by visual novel).
    pub(super) saves: super::vn_saves::Saves,
    /// The game the phone's runtime is playing (its saves synced when it
    /// closes).
    pub(super) playing: Option<u32>,
    /// Games played but not synced since, looked for (once, at start).
    pending_looked: bool,
    pub(super) settings: VnSettings,
    settings_path: PathBuf,
    /// The Wine and Proton builds here (looked for while Settings shows).
    pub(super) runners: Vec<runners::Runner>,
    runners_at: Option<Instant>,
    /// Wine and Proton builds to download (their GitHub releases).
    pub(super) runner_releases: Option<Loaded<Vec<runners::Release>>>,
    pub(super) runner_pick: Option<runners::Release>,
    pub(super) runner_download: Option<RunnerDownload>,
    pub(super) runner_error: Option<String>,
    /// The POSIX locales this computer has (Wine can use only those).
    pub(super) locales_here: Vec<String>,
    /// Games' DLC on GOG (by the game's product), and all you own there,
    /// DLC included.
    pub(super) dlcs: HashMap<u64, (Loaded<Vec<gog::Dlc>>, Instant)>,
    pub(super) gog_owned_ids: HashSet<u64>,
}

/// A game's DLC, as its page shows it.
pub(super) struct DlcRow {
    pub(super) dlc: gog::Dlc,
    pub(super) owned: bool,
    /// Wanted (with the game, or in it).
    pub(super) on: bool,
    /// In the game's folder (none: the game isn't downloaded).
    pub(super) installed: Option<bool>,
}

impl VnState {
    pub(super) fn load(state_dir: &Path) -> Self {
        let path = state_dir.join("vn-accounts.json");
        let accounts = std::fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        let settings_path = state_dir.join("vn-settings.json");
        let mut settings: VnSettings = std::fs::read(&settings_path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        // (0.5.28's language: the locale now.)
        if let Some(l) = settings.phone.take_old_language()
            && settings.locale == Default::default()
        {
            settings.locale = l;
        }
        VnState {
            library: VnLibrary::load(state_dir.join("vn-library.json")),
            path,
            accounts,
            settings,
            settings_path,
            ask: Ask {
                language: Some("en".into()),
                ..Default::default()
            },
            ..Default::default()
        }
    }

    pub(super) fn save_accounts(&self) {
        match serde_json::to_vec_pretty(&self.accounts) {
            Ok(json) => {
                if let Err(e) = crate::fsutil::write_private(&self.path, &json) {
                    tracing::warn!("couldn't save {}: {e:#}", self.path.display());
                }
            }
            Err(e) => tracing::warn!("couldn't save the accounts: {e}"),
        }
    }

    pub(super) fn save_settings(&self) {
        match serde_json::to_vec_pretty(&self.settings) {
            Ok(json) => {
                if let Err(e) = std::fs::write(&self.settings_path, json) {
                    tracing::warn!("couldn't save {}: {e}", self.settings_path.display());
                }
            }
            Err(e) => tracing::warn!("couldn't save the visual novel settings: {e}"),
        }
    }

    /// What runs a visual novel's Windows game: the one picked for it, if
    /// it's still here, else Settings' one.
    pub(super) fn runner_for(&self, id: u32) -> Option<&runners::Runner> {
        (self.library.find(id).and_then(|e| e.runner.as_ref()))
            .and_then(|p| self.runners.iter().find(|r| &r.path == p))
            .or_else(|| self.runner())
    }

    /// What runs Windows games: the one picked in Settings, if it's still
    /// here, else the automatic one.
    pub(super) fn runner(&self) -> Option<&runners::Runner> {
        (self.settings.runner.as_ref())
            .and_then(|p| self.runners.iter().find(|r| &r.path == p))
            .or_else(|| runners::automatic(&self.runners))
    }

    pub(super) fn save_library(&self) {
        if let Err(e) = self.library.save() {
            tracing::warn!("couldn't save the visual novel library: {e:#}");
        }
    }

    /// A visual novel as known: the library's, its details', your list's.
    pub(super) fn vn(&self, id: u32) -> Option<&Vn> {
        (self.library.find(id).map(|e| &e.vn))
            .or_else(|| match self.details.get(&id) {
                Some((Loaded::Ready((v, _)), _)) => Some(v),
                _ => None,
            })
            .or_else(|| self.known.get(&id))
    }

    /// A visual novel's releases, as known.
    pub(super) fn releases(&self, id: u32) -> &[Release] {
        match self.details.get(&id) {
            Some((Loaded::Ready((_, r)), _)) => r,
            _ => self
                .library
                .find(id)
                .map(|e| e.releases.as_slice())
                .unwrap_or_default(),
        }
    }

    /// Its GOG product you own (none: not owned there).
    pub(super) fn gog_owned_product(&self, id: u32) -> Option<u64> {
        let releases = self.releases(id);
        for r in releases {
            if let Some(o) = self
                .gog_owned
                .iter()
                .find(|o| Some(o.id) == r.gog_id || r.gog.as_deref().is_some_and(|s| s == o.slug))
            {
                return Some(o.id);
            }
        }
        None
    }

    /// Its GOG store page.
    pub(super) fn gog_store(&self, id: u32) -> Option<String> {
        self.releases(id)
            .iter()
            .find_map(|r| r.gog.as_ref())
            .map(|s| format!("https://www.gog.com/en/game/{s}"))
    }

    /// Its Steam apps: the one you own first.
    pub(super) fn steam_apps(&self, id: u32) -> Vec<u32> {
        let mut apps: Vec<u32> = self.releases(id).iter().filter_map(|r| r.steam).collect();
        apps.sort_unstable();
        apps.dedup();
        apps.sort_by_key(|a| !self.steam_owned.contains(a));
        apps
    }

    /// Whether you own its game (on Steam or GOG).
    pub(super) fn owned(&self, id: u32) -> bool {
        self.owned_on_steam(id) || self.owned_on_gog(id)
    }

    /// Whether you own its game on Steam.
    pub(super) fn owned_on_steam(&self, id: u32) -> bool {
        self.steam_vns.contains(&id)
            || self
                .steam_apps(id)
                .iter()
                .any(|a| self.steam_owned.contains(a))
    }

    /// Whether you own its game on GOG.
    pub(super) fn owned_on_gog(&self, id: u32) -> bool {
        self.gog_vns.contains(&id) || self.gog_owned_product(id).is_some()
    }

    /// The library's filters to pick from, and their names: Active and All;
    /// your VNDB list's labels; what you own (on each store signed in, and
    /// on either with both); the ones hidden, if any are.
    pub(super) fn filters(&self) -> Vec<(VnFilter, &'static str)> {
        let mut out = vec![(VnFilter::Active, "Active"), (VnFilter::All, "All")];
        if self.accounts.vndb.is_some() {
            out.extend(
                Label::ALL
                    .into_iter()
                    .map(|l| (VnFilter::Label(l), l.name())),
            );
        }
        let (steam, gog) = (self.accounts.steam.is_some(), self.accounts.gog.is_some());
        if steam && gog {
            out.push((VnFilter::Owned, "Owned"));
        }
        if steam {
            out.push((VnFilter::Steam, "Owned on Steam"));
        }
        if gog {
            out.push((VnFilter::Gog, "Owned on GOG"));
        }
        if !self.library.hidden.is_empty() || self.filter == VnFilter::Hidden {
            out.push((VnFilter::Hidden, "Hidden"));
        }
        out
    }

    /// What the library says when its filter shows none.
    pub(super) fn none_shown(&self, more: &str) -> String {
        match self.filter {
            VnFilter::Active | VnFilter::All
                if self.library.items.is_empty()
                    && self.accounts.vndb.is_none()
                    && !self.stores_signed_in() =>
            {
                format!(
                    "Nothing here yet: add visual novels from Discover, or sign in to VNDB, \
                     Steam or GOG ({more}) to see yours."
                )
            }
            VnFilter::Active if self.library.items.is_empty() => {
                "Nothing in your active library yet: add a visual novel to it from its page \
                 (All shows your list's and your games')."
                    .into()
            }
            VnFilter::Active => "All of your active library is hidden.".into(),
            VnFilter::All => "Nothing here yet.".into(),
            VnFilter::Hidden => "None hidden.".into(),
            _ => "None of these.".into(),
        }
    }

    /// Whether any store's signed in.
    pub(super) fn stores_signed_in(&self) -> bool {
        self.accounts.steam.is_some() || self.accounts.gog.is_some()
    }

    /// Visual novels on your list, or of games you own, that aren't in the
    /// library.
    fn outside(&self) -> impl Iterator<Item = &u32> {
        (self.list.keys())
            .chain(self.steam_vns.iter())
            .chain(self.gog_vns.iter())
            .filter(|id| self.library.find(**id).is_none())
    }

    /// The visual novels the library page shows, as its filter says: the
    /// library's, then (but for Active) your list's and your games' that
    /// aren't in it; the hidden ones only under Hidden.
    pub(super) fn shown(&self) -> Vec<(u32, &Vn)> {
        let mut out: Vec<(u32, &Vn)> = self
            .library
            .items
            .iter()
            .map(|e| (e.vn.id, &e.vn))
            .collect();
        if self.filter != VnFilter::Active {
            let mut extra: Vec<(u32, &Vn)> = self
                .outside()
                .filter_map(|id| self.known.get(id).map(|v| (*id, v)))
                .collect();
            extra.sort_by(|a, b| a.1.title.cmp(&b.1.title).then(a.0.cmp(&b.0)));
            extra.dedup_by_key(|e| e.0);
            out.extend(extra);
        }
        out.retain(|(id, _)| {
            let hidden = self.library.is_hidden(*id);
            match self.filter {
                VnFilter::Hidden => hidden,
                _ if hidden => false,
                VnFilter::Active | VnFilter::All => true,
                VnFilter::Label(l) => self.list.get(id).and_then(|e| e.label) == Some(l),
                VnFilter::Owned => self.owned(*id),
                VnFilter::Steam => self.owned_on_steam(*id),
                VnFilter::Gog => self.owned_on_gog(*id),
            }
        });
        out
    }
}

/// A visual novel's page.
pub(super) struct VnPage {
    pub(super) vn: Vn,
    pub(super) origin: Origin,
}

#[derive(Clone, Debug)]
pub(super) enum VnAction {
    Open(Box<Vn>, Origin),
    /// One in the library (or on your list): its page.
    OpenSaved(u32),
    /// The page's visual novel into the library.
    Add,
    Remove(u32),
    AskRemove(u32),
    /// Hidden from the library's lists (or shown again).
    Hide(u32, bool),
    /// On your VNDB list with this label (none: off it).
    SetLabel(u32, Option<Label>),
    /// Your vote (10 to 100; 0: none).
    Vote(u32, u8),
    /// Discover's search box's words asked.
    Search,
    SetSort(Sort),
    SetLanguage(Option<String>),
    More,
    Retry,
    SetFilter(VnFilter),
    VndbSignIn,
    VndbSignOut,
    SteamSignIn,
    SteamCancel,
    SteamSignOut,
    SteamSetKey,
    /// Signed in with your account name and password (to download
    /// Steam's games here); Steam Guard's code sent; cancelled; the
    /// password's sign-in forgotten.
    SteamLogIn,
    SteamCode,
    SteamLogInCancel,
    SteamLogOut,
    /// The game downloaded from Steam (into its folder).
    SteamDownload(u32),
    GogOpenSignIn,
    GogSignIn,
    GogSignOut,
    RefreshStores,
    /// The game downloaded from GOG (into its folder).
    Download(u32),
    CancelDownload(u32),
    Play(u32),
    /// Its files deleted (it stays in the library).
    Uninstall(u32),
    OpenFolder(u32),
    /// Steam: install it, or start it.
    SteamInstall(u32),
    SteamPlay(u32),
    /// A game GOG doesn't sync: its saves synced by Ichioshi (or not).
    SyncAnyway(u32, bool),
    /// Games' saves synced with GOG (or not).
    SyncSaves(bool),
    /// What runs Windows games (Wine's program or Proton's folder; none:
    /// automatic).
    SetRunner(Option<PathBuf>),
    /// What runs a visual novel's Windows game (none: Settings' choice).
    SetGameRunner(u32, Option<PathBuf>),
    /// Windows' system locale and display language: Settings' (none) or a
    /// visual novel's game's (each none: the default, or Settings').
    SetLocale(Option<u32>, windows_locale::Locale),
    /// A visual novel's game's DLC (its product) wanted or not: downloaded
    /// into it, or taken out, when it's downloaded.
    SetDlc(u32, u64, bool),
    /// The Wine and Proton builds to download, asked of GitHub.
    FindRunners,
    PickRunner(runners::Release),
    /// The picked one downloaded (and then used).
    GetRunner,
    CancelRunner,
    /// One Ichioshi downloaded, deleted.
    DeleteRunner(PathBuf),
}

pub(super) enum VnMsg {
    Found {
        ask: Ask,
        page: u32,
        result: Result<(Vec<Vn>, bool), String>,
    },
    Details {
        id: u32,
        result: Result<(Vn, Vec<Release>), String>,
    },
    Known(Result<Vec<Vn>, String>),
    VndbSignedIn(Result<VndbAccount, String>),
    List(Result<Vec<(u32, ListEntry)>, String>),
    Saved {
        id: u32,
        entry: Option<ListEntry>,
        result: Result<(), String>,
    },
    SteamSignedIn(Result<(u64, String), String>),
    /// Signed in with your password: what Steam gave back, and your
    /// profile's name.
    SteamLoggedIn(Result<(steam_cm::Login, String), String>),
    GogSignedIn(Result<GogAccount, String>),
    Owned {
        steam: Option<Result<Vec<u32>, String>>,
        gog: Option<Result<Vec<gog::Owned>, String>>,
        /// New GOG tokens (refreshed on the way).
        tokens: Option<gog::Tokens>,
        /// The visual novels of your games on Steam, and on GOG.
        vns: (Vec<u32>, Vec<u32>),
    },
    Downloaded {
        id: u32,
        tokens: Option<gog::Tokens>,
        result: Result<Installed, String>,
    },
    /// A game's saves synced with GOG (or GOG's settings for them asked).
    Saves {
        id: u32,
        job: super::vn_saves::Job,
        tokens: Option<gog::Tokens>,
        state: Box<crate::vn::saves::State>,
        result: Result<Option<crate::vn::saves::Done>, String>,
    },
    /// A game (started on a computer) closed.
    Closed(u32),
    RunnerReleases(Result<Vec<runners::Release>, String>),
    /// A game's DLC on GOG, and all you own there.
    Dlcs {
        product: u64,
        tokens: Option<gog::Tokens>,
        result: Result<(Vec<gog::Dlc>, HashSet<u64>), String>,
    },
    /// A DLC put in or taken out of a downloaded game (its size now).
    DlcChanged {
        id: u32,
        dlc: u64,
        on: bool,
        tokens: Option<gog::Tokens>,
        result: Result<u64, String>,
    },
    /// Locale Remulator got (on Windows, for a game's locale), to start it.
    RemulatorReady {
        id: u32,
        result: Result<(), String>,
    },
    RunnerGot(Result<runners::Runner, String>),
}

/// GOG's tokens, refreshed when they're old.
pub(super) async fn fresh(
    http: &reqwest::Client,
    t: gog::Tokens,
) -> anyhow::Result<(gog::Tokens, bool)> {
    if !t.stale() {
        return Ok((t, false));
    }
    Ok((gog::refresh(http, &t.refresh).await?, true))
}

impl App {
    /// What's asked of VNDB for Discover (18+ ones only with 18+ on).
    pub(super) fn vn_ask(&self) -> Ask {
        Ask {
            adult: self.adult_on(),
            ..self.vn.ask.clone()
        }
    }

    /// A visual novel's patches (VNDB's patch releases: translations, 18+
    /// restorations, fixes), each said in a line, with its links: 18+ ones
    /// only with 18+ on; Discover's language's first, then the newest.
    pub(super) fn vn_patches(&self, id: u32) -> Vec<(String, Vec<(String, String)>)> {
        let mine = self.vn.ask.language.clone().unwrap_or_else(|| "en".into());
        let mut patches: Vec<&Release> = (self.vn.releases(id).iter())
            .filter(|r| r.patch)
            .filter(|r| self.adult_on() || r.minage.is_none_or(|m| m < 18))
            .collect();
        patches.sort_by(|a, b| {
            let mine_first = |r: &Release| {
                !r.languages
                    .iter()
                    .any(|l| l.split('-').next() == Some(&mine))
            };
            mine_first(a)
                .cmp(&mine_first(b))
                .then_with(|| b.released.cmp(&a.released))
        });
        let language = |code: &str| {
            (LANGUAGES.iter())
                .find(|(_, c)| {
                    *c == Some(code)
                        || c.is_some_and(|c| c.split('-').next() == code.split('-').next())
                })
                .map_or(code.to_owned(), |(n, _)| (*n).to_owned())
        };
        patches
            .into_iter()
            .map(|r| {
                let mut said: Vec<String> = vec![
                    r.languages
                        .iter()
                        .map(|l| language(l))
                        .collect::<Vec<_>>()
                        .join(", "),
                ];
                said.push(if r.official {
                    "official".into()
                } else {
                    "fan-made".into()
                });
                if let Some(d) = r.released.as_deref().filter(|d| *d != "TBA") {
                    said.push(d.to_owned());
                } else {
                    said.push("not out yet".into());
                }
                if r.minage.is_some_and(|m| m >= 18) {
                    said.push("18+".into());
                }
                let mut links = r.links.clone();
                links.push(("VNDB".into(), format!("https://vndb.org/r{}", r.id)));
                (format!("{} · {}", said.join(" · "), r.title), links)
            })
            .collect()
    }

    /// How many of a visual novel's patches are left out of vn_patches for
    /// being 18+ (with 18+ off): said, not hidden silently.
    pub(super) fn vn_patches_18(&self, id: u32) -> usize {
        if self.adult_on() {
            return 0;
        }
        (self.vn.releases(id).iter())
            .filter(|r| r.patch && r.minage.is_some_and(|m| m >= 18))
            .count()
    }

    /// The line saying patches are left out for being 18+ (`settings`:
    /// where Show 18+ is), if any are.
    pub(super) fn vn_patches_18_said(&self, id: u32, settings: &str) -> Option<String> {
        match self.vn_patches_18(id) {
            0 => None,
            1 => Some(format!(
                "1 patch is 18+: turn on Show 18+ ({settings}) to see it."
            )),
            n => Some(format!(
                "{n} patches are 18+: turn on Show 18+ ({settings}) to see them."
            )),
        }
    }

    /// Whether visual novels are shown.
    pub(super) fn vns_shown(&self) -> bool {
        self.kind() == MediaKind::VisualNovel
    }

    /// The visual novels folder (beside the manga and novels ones).
    pub(super) fn vn_root(&self) -> PathBuf {
        self.book_root(MediaKind::VisualNovel)
    }

    /// Searching VNDB (from Search): Discover shows what it finds.
    pub(super) fn search_vn(&mut self, words: String) {
        self.vn.typed = words.clone();
        self.vn.ask.words = words;
        self.page = Page::Discover;
    }

    /// What's due for visual novels: Discover's, a page's details, your
    /// list and what you own.
    pub(super) fn vn_tick(&mut self) {
        // Games played but not synced since (Ichioshi closed meanwhile).
        if !self.vn.pending_looked {
            self.vn.pending_looked = true;
            self.sync_pending_saves();
        }
        // The Wine and Proton builds here, while Settings or a game's page
        // shows them (whichever kind of media is picked).
        if matches!(self.page, Page::Settings | Page::Vn(_))
            && !cfg!(any(target_os = "android", target_os = "windows"))
        {
            self.look_for_runners(false);
        }
        if !self.vns_shown() && !matches!(self.page, Page::Vn(_)) {
            return;
        }
        if matches!(self.page, Page::Discover | Page::Results) {
            self.request_vns();
        }
        if let Page::Vn(p) = &self.page {
            let id = p.vn.id;
            self.request_vn_details(id);
            self.request_dlcs(id);
        }
        self.request_vn_list();
        self.request_owned();
        self.request_known();
        if !cfg!(target_os = "android")
            && self
                .vn
                .steam_scanned
                .is_none_or(|t| t.elapsed() > Duration::from_secs(30))
        {
            self.vn.steam_scanned = Some(Instant::now());
            self.vn.steam_installed = steam::installed();
        }
    }

    fn request_vns(&mut self) {
        let ask = self.vn_ask();
        let fresh = |(loaded, at): &(Loaded<Paged<Vn>>, Instant)| match loaded {
            Loaded::Loading => true,
            Loaded::Ready(_) => at.elapsed() < KEEP,
            Loaded::Failed(_) => at.elapsed() < Duration::from_secs(60),
        };
        if self.vn.cache.get(&ask).is_some_and(fresh) {
            return;
        }
        self.vn
            .cache
            .insert(ask.clone(), (Loaded::Loading, Instant::now()));
        self.fetch_vns(ask, 1);
    }

    /// The next page of Discover's visual novels.
    pub(super) fn vn_more(&mut self) {
        let ask = self.vn_ask();
        let Some((Loaded::Ready(shelf), _)) = self.vn.cache.get_mut(&ask) else {
            return;
        };
        let Some(page) = shelf.wanted() else {
            return;
        };
        shelf.more = More::Loading;
        self.fetch_vns(ask, page);
    }

    fn fetch_vns(&mut self, ask: Ask, page: u32) {
        let http = self.http.clone();
        self.spawn(async move {
            let result = vndb::find(&http, &ask, page)
                .await
                .map_err(|e| format!("{e:#}"));
            Msg::Vn(VnMsg::Found { ask, page, result })
        });
    }

    fn request_vn_details(&mut self, id: u32) {
        let fresh = |(loaded, at): &(Loaded<Details>, Instant)| match loaded {
            Loaded::Loading => true,
            Loaded::Ready(_) => at.elapsed() < Duration::from_secs(3600),
            Loaded::Failed(_) => at.elapsed() < Duration::from_secs(60),
        };
        if self.vn.details.get(&id).is_some_and(fresh) {
            return;
        }
        self.vn
            .details
            .insert(id, (Loaded::Loading, Instant::now()));
        let http = self.http.clone();
        self.spawn(async move {
            let result = vndb::details(&http, id).await.map_err(|e| format!("{e:#}"));
            Msg::Vn(VnMsg::Details { id, result })
        });
    }

    fn request_vn_list(&mut self) {
        let Some(a) = self.vn.accounts.vndb.clone() else {
            return;
        };
        if self.vn.list_loading || self.vn.list_at.is_some_and(|t| t.elapsed() < LIST_EVERY) {
            return;
        }
        self.vn.list_loading = true;
        self.vn.list_at = Some(Instant::now());
        let http = self.http.clone();
        self.spawn(async move {
            let result = vndb::list(&http, &a.token, &a.user)
                .await
                .map_err(|e| format!("{e:#}"));
            Msg::Vn(VnMsg::List(result))
        });
    }

    fn request_owned(&mut self) {
        if !self.vn.stores_signed_in()
            || self.vn.stores_loading
            || self
                .vn
                .stores_at
                .is_some_and(|t| t.elapsed() < STORES_EVERY)
        {
            return;
        }
        self.vn.stores_loading = true;
        self.vn.stores_at = Some(Instant::now());
        let http = self.http.clone();
        let steam = self.vn.accounts.steam.clone();
        let gog = self.vn.accounts.gog.clone();
        self.spawn(async move {
            // Signed in with your password: your licenses' games (your
            // profile's list, if that fails); else your profile's.
            let steam = match steam {
                Some(s) => Some(
                    match &s.login {
                        Some(login) => match steam_cm::owned_apps(&http, login).await {
                            Ok(apps) => Ok(apps),
                            Err(e) => steam::owned(&http, s.id, s.key.as_deref())
                                .await
                                .map_err(|_| e),
                        },
                        None => steam::owned(&http, s.id, s.key.as_deref()).await,
                    }
                    .map_err(|e| format!("{e:#}")),
                ),
                None => None,
            };
            let mut tokens = None;
            let gog = match gog {
                Some(g) => Some(
                    async {
                        let (t, refreshed) = fresh(&http, g.tokens).await?;
                        if refreshed {
                            tokens = Some(t.clone());
                        }
                        gog::owned(&http, &t.access).await
                    }
                    .await
                    .map_err(|e| format!("{e:#}")),
                ),
                None => None,
            };
            let apps: Vec<u32> = steam
                .iter()
                .flat_map(|r| r.iter().flatten().copied())
                .collect();
            let slugs: Vec<String> = (gog.iter())
                .flat_map(|r| r.iter().flatten().map(|o| o.slug.clone()))
                .filter(|s| !s.is_empty())
                .collect();
            let steam_vns = vndb::of_games(&http, &apps, &[]).await.unwrap_or_default();
            let gog_vns = vndb::of_games(&http, &[], &slugs).await.unwrap_or_default();
            let vns = (steam_vns, gog_vns);
            Msg::Vn(VnMsg::Owned {
                steam,
                gog,
                tokens,
                vns,
            })
        });
    }

    /// VNDB's details of visual novels shown that aren't in the library
    /// (your list's, your games').
    fn request_known(&mut self) {
        let wanted: Vec<u32> = (self.vn.outside())
            .filter(|id| !self.vn.known.contains_key(id) && !self.vn.known_asked.contains(id))
            .copied()
            .collect();
        if wanted.is_empty() {
            return;
        }
        self.vn.known_asked.extend(&wanted);
        let http = self.http.clone();
        self.spawn(async move {
            let result = vndb::by_ids(&http, &wanted)
                .await
                .map_err(|e| format!("{e:#}"));
            Msg::Vn(VnMsg::Known(result))
        });
    }

    pub(super) fn handle_vn_msg(&mut self, msg: VnMsg) {
        match msg {
            VnMsg::Found { ask, page, result } => {
                if page > 1 {
                    let Some((Loaded::Ready(shelf), _)) = self.vn.cache.get_mut(&ask) else {
                        return;
                    };
                    match result {
                        Ok((items, more)) => shelf.add(page, items, more, |v| v.id as u64),
                        Err(e) if shelf.next == Some(page) => shelf.more = More::Failed(e),
                        Err(_) => {}
                    }
                    return;
                }
                let loaded = match result {
                    Ok((items, more)) => Loaded::Ready(Paged::first(items, more)),
                    Err(e) => Loaded::Failed(e),
                };
                self.vn.cache.insert(ask, (loaded, Instant::now()));
            }
            VnMsg::Details { id, result } => {
                if let (Ok((vn, releases)), Some(e)) = (&result, self.vn.library.find_mut(id)) {
                    e.vn = vn.clone();
                    e.releases = releases.clone();
                    self.vn.save_library();
                }
                if let (Ok((vn, _)), Page::Vn(p)) = (&result, &mut self.page)
                    && p.vn.id == id
                {
                    p.vn = vn.clone();
                }
                let loaded = match result {
                    Ok(d) => Loaded::Ready(d),
                    Err(e) => Loaded::Failed(e),
                };
                self.vn.details.insert(id, (loaded, Instant::now()));
            }
            VnMsg::Known(result) => match result {
                Ok(list) => {
                    for v in list {
                        self.vn.known.insert(v.id, v);
                    }
                }
                Err(e) => tracing::warn!("couldn't read visual novels from VNDB: {e}"),
            },
            VnMsg::VndbSignedIn(result) => {
                self.vn.signing_in_vndb = false;
                match result {
                    Ok(a) => {
                        self.set_info(format!("Signed in to VNDB as {}", a.name));
                        self.vn.accounts.vndb = Some(a);
                        self.vn.typed_token.clear();
                        self.vn.list_at = None;
                        self.vn.list_error = None;
                        self.vn.save_accounts();
                    }
                    Err(e) => self.set_error(format!("Couldn't sign in to VNDB: {e}")),
                }
            }
            VnMsg::List(result) => {
                self.vn.list_loading = false;
                match result {
                    Ok(list) => {
                        self.vn.list = list.into_iter().collect();
                        self.vn.list_error = None;
                    }
                    Err(e) => self.vn.list_error = Some(e),
                }
            }
            VnMsg::Saved { id, entry, result } => {
                self.vn.saving.remove(&id);
                match result {
                    Ok(()) => match entry {
                        Some(e) => {
                            self.vn.list.insert(id, e);
                        }
                        None => {
                            self.vn.list.remove(&id);
                        }
                    },
                    Err(e) => self.set_error(format!("VNDB didn't take the change: {e}")),
                }
            }
            VnMsg::SteamSignedIn(result) => {
                self.vn.signing_in_steam = None;
                match result {
                    Ok((id, name)) => {
                        self.set_info(format!("Signed in to Steam as {name}"));
                        let was = self.vn.accounts.steam.take();
                        let key = was.as_ref().and_then(|s| s.key.clone());
                        // (Signed in with your password as this account:
                        // that kept.)
                        let login = was.and_then(|s| s.login).filter(|l| l.steamid == id);
                        self.vn.accounts.steam = Some(SteamAccount {
                            id,
                            name,
                            key,
                            login,
                        });
                        self.vn.stores_at = None;
                        self.vn.save_accounts();
                    }
                    Err(e) if e.contains("cancelled") => {}
                    Err(e) => self.set_error(format!("Couldn't sign in to Steam: {e}")),
                }
            }
            VnMsg::SteamLoggedIn(result) => match result {
                Ok((login, name)) => {
                    self.vn.steam_login = None;
                    self.set_info(format!(
                        "Signed in to Steam as {name}: its games download here"
                    ));
                    let key = (self.vn.accounts.steam.as_ref())
                        .filter(|s| s.id == login.steamid)
                        .and_then(|s| s.key.clone());
                    self.vn.accounts.steam = Some(SteamAccount {
                        id: login.steamid,
                        name,
                        key,
                        login: Some(login),
                    });
                    self.vn.typed_steam_password.clear();
                    self.vn.typed_steam_code.clear();
                    self.vn.stores_at = None;
                    self.vn.save_accounts();
                }
                // (Cancelled: another sign-in may have started since.)
                Err(e) if e.contains("cancelled") => {}
                Err(e) => {
                    self.vn.steam_login = None;
                    self.set_error(format!("Couldn't sign in to Steam: {e}"));
                }
            },
            VnMsg::GogSignedIn(result) => {
                self.vn.signing_in_gog = false;
                match result {
                    Ok(a) => {
                        self.set_info(format!("Signed in to GOG as {}", a.name));
                        self.vn.accounts.gog = Some(a);
                        self.vn.typed_gog.clear();
                        self.vn.stores_at = None;
                        self.vn.save_accounts();
                    }
                    Err(e) => self.set_error(format!("Couldn't sign in to GOG: {e}")),
                }
            }
            VnMsg::Owned {
                steam,
                gog,
                tokens,
                vns,
            } => {
                self.vn.stores_loading = false;
                let mut errors = Vec::new();
                // (A store that failed: what it said last time, kept.)
                match steam {
                    Some(Ok(apps)) => {
                        self.vn.steam_owned = apps.into_iter().collect();
                        self.vn.steam_vns = vns.0.into_iter().collect();
                    }
                    Some(Err(e)) => errors.push(format!("Steam: {e}")),
                    None => {
                        self.vn.steam_owned.clear();
                        self.vn.steam_vns.clear();
                    }
                }
                match gog {
                    Some(Ok(owned)) => {
                        self.vn.gog_owned = owned;
                        self.vn.gog_vns = vns.1.into_iter().collect();
                    }
                    Some(Err(e)) => errors.push(format!("GOG: {e}")),
                    None => {
                        self.vn.gog_owned.clear();
                        self.vn.gog_vns.clear();
                    }
                }
                if let (Some(t), Some(g)) = (tokens, &mut self.vn.accounts.gog) {
                    g.tokens = t;
                    self.vn.save_accounts();
                }
                self.vn.store_error = (!errors.is_empty()).then(|| errors.join(" · "));
            }
            VnMsg::Saves {
                id,
                job,
                tokens,
                state,
                result,
            } => {
                if let (Some(t), Some(g)) = (tokens, &mut self.vn.accounts.gog) {
                    g.tokens = t;
                    self.vn.save_accounts();
                }
                self.saves_done(id, job, *state, result);
            }
            VnMsg::Closed(id) => self.game_closed(id),
            VnMsg::Dlcs {
                product,
                tokens,
                result,
            } => {
                if let (Some(t), Some(g)) = (tokens, &mut self.vn.accounts.gog) {
                    g.tokens = t;
                    self.vn.save_accounts();
                }
                let loaded = match result {
                    Ok((dlcs, owned)) => {
                        self.vn.gog_owned_ids = owned;
                        Loaded::Ready(dlcs)
                    }
                    Err(e) => Loaded::Failed(e),
                };
                self.vn.dlcs.insert(product, (loaded, Instant::now()));
            }
            VnMsg::DlcChanged {
                id,
                dlc,
                on,
                tokens,
                result,
            } => {
                self.vn.downloads.remove(&id);
                if let (Some(t), Some(g)) = (tokens, &mut self.vn.accounts.gog) {
                    g.tokens = t;
                    self.vn.save_accounts();
                }
                match result {
                    Ok(bytes) => {
                        if let Some(g) = self
                            .vn
                            .library
                            .find_mut(id)
                            .and_then(|e| e.installed.as_mut())
                        {
                            g.dlc.retain(|d| *d != dlc);
                            if on {
                                g.dlc.push(dlc);
                            }
                            g.bytes = bytes;
                        }
                        self.vn.save_library();
                        self.set_info(if on {
                            "The DLC's in the game"
                        } else {
                            "The DLC's out of the game"
                        });
                    }
                    Err(e) if e.contains("cancelled") => {}
                    Err(e) => {
                        self.vn.errors.insert(id, e.clone());
                        self.set_error(format!("Couldn't change the DLC: {e}"));
                    }
                }
            }
            VnMsg::RemulatorReady { id, result } => match result {
                Ok(()) => self.start_game(id),
                Err(e) => {
                    self.vn.errors.insert(id, e.clone());
                    self.set_error(format!("Couldn't get Locale Remulator: {e}"));
                }
            },
            VnMsg::RunnerReleases(result) => {
                self.vn.runner_releases = Some(match result {
                    Ok(list) => {
                        if self.vn.runner_pick.is_none() {
                            self.vn.runner_pick = list.first().cloned();
                        }
                        Loaded::Ready(list)
                    }
                    Err(e) => Loaded::Failed(e),
                });
            }
            VnMsg::RunnerGot(result) => {
                self.vn.runner_download = None;
                match result {
                    Ok(r) => {
                        self.set_info(format!("{} downloaded: Windows games run with it", r.name));
                        self.vn.settings.runner = Some(r.path);
                        self.vn.save_settings();
                        self.vn.runner_error = None;
                    }
                    Err(e) if e == "cancelled" => {}
                    Err(e) => self.vn.runner_error = Some(e),
                }
                self.look_for_runners(true);
            }
            VnMsg::Downloaded { id, tokens, result } => {
                self.vn.downloads.remove(&id);
                if let (Some(t), Some(g)) = (tokens, &mut self.vn.accounts.gog) {
                    g.tokens = t;
                    self.vn.save_accounts();
                }
                match result {
                    Ok(installed) => {
                        let title = self.vn.vn(id).map(|v| v.title.clone()).unwrap_or_default();
                        if let Some(e) = self.vn.library.find_mut(id) {
                            e.installed = Some(installed);
                        }
                        self.vn.save_library();
                        self.vn.errors.remove(&id);
                        self.set_info(format!("{title} is ready to play"));
                    }
                    Err(e) if e.contains("cancelled") => {}
                    Err(e) => {
                        self.vn.errors.insert(id, e.clone());
                        self.set_error(format!("Couldn't download it: {e}"));
                    }
                }
            }
        }
    }

    pub(super) fn vn_action(&mut self, a: VnAction) {
        match a {
            VnAction::Open(vn, origin) => {
                self.cancel_listing();
                let id = vn.id;
                let vn = self.vn.library.find(vn.id).map_or(*vn, |e| e.vn.clone());
                self.page = Page::Vn(VnPage { vn, origin });
                self.check_saves(id);
            }
            VnAction::OpenSaved(id) => {
                if let Some(vn) = self.vn.vn(id).cloned() {
                    self.cancel_listing();
                    self.page = Page::Vn(VnPage {
                        vn,
                        origin: Origin::Library,
                    });
                    self.check_saves(id);
                }
            }
            VnAction::Add => {
                let Page::Vn(p) = &self.page else { return };
                let vn = p.vn.clone();
                let releases = self.vn.releases(vn.id).to_vec();
                let root = self.vn_root();
                self.vn.library.add(&vn, releases, &root);
                self.vn.save_library();
            }
            VnAction::AskRemove(id) => {
                let Some(e) = self.vn.library.find(id) else {
                    return;
                };
                let has = std::fs::read_dir(&e.folder).is_ok_and(|mut d| d.next().is_some());
                if has || self.vn.downloads.contains_key(&id) {
                    self.confirm_delete = Some((DeleteTarget::Vn(id), e.vn.title.clone()));
                } else {
                    self.vn_action(VnAction::Remove(id));
                }
            }
            VnAction::Remove(id) => {
                self.confirm_delete = None;
                if let Some(d) = self.vn.downloads.remove(&id) {
                    d.progress.cancel.store(true, Ordering::Relaxed);
                }
                if let Some(e) = self.vn.library.remove(id) {
                    if self.deletable(&e.folder)
                        && e.folder.starts_with(self.vn_root())
                        && let Err(err) = std::fs::remove_dir_all(&e.folder)
                        && e.folder.exists()
                    {
                        self.set_error(format!("Couldn't delete {}: {err}", e.folder.display()));
                    }
                    self.vn.save_library();
                }
            }
            VnAction::Hide(id, hidden) => {
                self.vn.library.set_hidden(id, hidden);
                self.vn.save_library();
                if let Some(title) = self.vn.vn(id).map(|v| v.title.clone()) {
                    self.set_info(if hidden {
                        format!("{title} is hidden (the library's Hidden shows it)")
                    } else {
                        format!("{title} shows in the library again")
                    });
                }
            }
            VnAction::SetLabel(id, label) => self.vn_list_change(id, label.map(Some), None),
            VnAction::Vote(id, vote) => self.vn_list_change(id, None, Some(vote)),
            VnAction::Search => self.vn.ask.words = self.vn.typed.trim().to_owned(),
            VnAction::SetSort(s) => self.vn.ask.sort = s,
            VnAction::SetLanguage(l) => self.vn.ask.language = l,
            VnAction::More => self.vn_more(),
            VnAction::Retry => {
                let ask = self.vn_ask();
                self.vn.cache.remove(&ask);
            }
            VnAction::SetFilter(f) => self.vn.filter = f,
            VnAction::VndbSignIn => {
                let token = self.vn.typed_token.trim().to_owned();
                if token.is_empty() || self.vn.signing_in_vndb {
                    return;
                }
                self.vn.signing_in_vndb = true;
                let http = self.http.clone();
                self.spawn(async move {
                    let result = vndb::account(&http, &token)
                        .await
                        .map(|a| VndbAccount {
                            token,
                            user: a.user,
                            name: a.name,
                            can_write: a.can_write,
                        })
                        .map_err(|e| format!("{e:#}"));
                    Msg::Vn(VnMsg::VndbSignedIn(result))
                });
            }
            VnAction::VndbSignOut => {
                self.vn.accounts.vndb = None;
                self.vn.list.clear();
                self.vn.list_at = None;
                self.vn.save_accounts();
            }
            VnAction::SteamSignIn => {
                if self.vn.signing_in_steam.is_some() {
                    return;
                }
                let cancel = Arc::new(AtomicBool::new(false));
                self.vn.signing_in_steam = Some(cancel.clone());
                let (http, ctx) = (self.http.clone(), self.ctx.clone());
                self.spawn(async move {
                    let result = async {
                        let id =
                            steam::sign_in(&http, steam::PORT, &cancel, |url| ctx.open_url(&url))
                                .await?;
                        let name = steam::profile_name(&http, id)
                            .await
                            .unwrap_or_else(|_| "Steam".into());
                        anyhow::Ok((id, name))
                    }
                    .await
                    .map_err(|e| format!("{e:#}"));
                    Msg::Vn(VnMsg::SteamSignedIn(result))
                });
            }
            VnAction::SteamCancel => {
                if let Some(c) = self.vn.signing_in_steam.take() {
                    c.store(true, Ordering::Relaxed);
                }
            }
            VnAction::SteamSignOut => {
                self.vn.accounts.steam = None;
                self.vn.steam_owned.clear();
                self.vn.steam_vns.clear();
                if matches!(self.vn.filter, VnFilter::Steam | VnFilter::Owned) {
                    self.vn.filter = VnFilter::Active;
                }
                self.vn.stores_at = None;
                self.vn.save_accounts();
            }
            VnAction::SteamSetKey => {
                let key = self.vn.typed_steam_key.trim().to_owned();
                if let Some(s) = &mut self.vn.accounts.steam {
                    s.key = (!key.is_empty()).then_some(key);
                    self.vn.typed_steam_key.clear();
                    self.vn.stores_at = None;
                    self.vn.save_accounts();
                }
            }
            VnAction::SteamLogIn => {
                if self.vn.steam_login.is_some() {
                    return;
                }
                let account = self.vn.typed_steam_account.trim().to_owned();
                let password = self.vn.typed_steam_password.clone();
                if account.is_empty() || password.is_empty() {
                    self.set_error("Type your Steam account name and password");
                    return;
                }
                let progress = Arc::new(steam_cm::SignIn::default());
                self.vn.steam_login = Some(progress.clone());
                let http = self.http.clone();
                self.spawn(async move {
                    let result = async {
                        let login = steam_cm::sign_in(&http, &account, &password, progress).await?;
                        let name = (steam::profile_name(&http, login.steamid).await.ok())
                            .filter(|n| !n.is_empty() && n != "Steam")
                            .unwrap_or_else(|| login.account.clone());
                        anyhow::Ok((login, name))
                    }
                    .await
                    .map_err(|e| format!("{e:#}"));
                    Msg::Vn(VnMsg::SteamLoggedIn(result))
                });
            }
            VnAction::SteamCode => {
                let code = self.vn.typed_steam_code.trim().to_owned();
                if code.is_empty() {
                    return;
                }
                if let Some(p) = &self.vn.steam_login {
                    let mut st = p.state.lock().unwrap();
                    st.code = Some(code);
                    st.wrong_code = false;
                }
                self.vn.typed_steam_code.clear();
            }
            VnAction::SteamLogInCancel => {
                if let Some(p) = self.vn.steam_login.take() {
                    p.cancel.store(true, Ordering::Relaxed);
                }
            }
            VnAction::SteamLogOut => {
                if let Some(s) = &mut self.vn.accounts.steam {
                    s.login = None;
                }
                self.vn.stores_at = None;
                self.vn.save_accounts();
            }
            VnAction::SteamDownload(id) => self.download_steam_game(id),
            VnAction::GogOpenSignIn => self.ctx.open_url(&gog::sign_in_url()),
            VnAction::GogSignIn => {
                let Some(code) = gog::code_of(&self.vn.typed_gog) else {
                    self.set_error(
                        "Paste the address GOG's sign-in ended on (it has \"code=\" in it)",
                    );
                    return;
                };
                if self.vn.signing_in_gog {
                    return;
                }
                self.vn.signing_in_gog = true;
                let http = self.http.clone();
                self.spawn(async move {
                    let result = async {
                        let tokens = gog::sign_in(&http, &code).await?;
                        let name = gog::user_name(&http, &tokens.access)
                            .await
                            .unwrap_or_else(|_| "GOG".into());
                        anyhow::Ok(GogAccount {
                            tokens,
                            name,
                            no_save_sync: false,
                        })
                    }
                    .await
                    .map_err(|e| format!("{e:#}"));
                    Msg::Vn(VnMsg::GogSignedIn(result))
                });
            }
            VnAction::GogSignOut => {
                self.vn.accounts.gog = None;
                self.vn.gog_owned.clear();
                self.vn.gog_vns.clear();
                if matches!(self.vn.filter, VnFilter::Gog | VnFilter::Owned) {
                    self.vn.filter = VnFilter::Active;
                }
                self.vn.stores_at = None;
                self.vn.save_accounts();
            }
            VnAction::RefreshStores => {
                self.vn.stores_at = None;
                self.vn.list_at = None;
            }
            VnAction::Download(id) => self.download_game(id),
            VnAction::CancelDownload(id) => {
                if let Some(d) = self.vn.downloads.get(&id) {
                    d.progress.cancel.store(true, Ordering::Relaxed);
                }
            }
            VnAction::Play(id) => self.play_with_saves(id),
            VnAction::SyncAnyway(id, on) => self.sync_anyway(id, on),
            VnAction::SyncSaves(on) => self.sync_saves_setting(on),
            VnAction::SetRunner(path) => {
                self.vn.settings.runner = path;
                self.vn.save_settings();
            }
            VnAction::SetLocale(None, l) => {
                self.vn.settings.locale = l;
                self.vn.save_settings();
            }
            VnAction::SetLocale(Some(id), l) => {
                if let Some(e) = self.vn.library.find_mut(id) {
                    e.locale = l;
                    self.vn.save_library();
                }
            }
            VnAction::SetDlc(id, dlc, on) => self.set_dlc(id, dlc, on),
            VnAction::SetGameRunner(id, path) => {
                if let Some(e) = self.vn.library.find_mut(id) {
                    e.runner = path;
                    self.vn.save_library();
                }
            }
            VnAction::FindRunners => {
                self.vn.runner_releases = Some(Loaded::Loading);
                let http = self.http.clone();
                self.spawn(async move {
                    let result = runners::releases(&http).await.map_err(|e| format!("{e:#}"));
                    Msg::Vn(VnMsg::RunnerReleases(result))
                });
            }
            VnAction::PickRunner(r) => self.vn.runner_pick = Some(r),
            VnAction::GetRunner => {
                let Some(release) = self.vn.runner_pick.clone() else {
                    return;
                };
                if self.vn.runner_download.is_some() {
                    return;
                }
                let progress = Arc::new(gog::Progress::default());
                self.vn.runner_download = Some(RunnerDownload {
                    release: release.clone(),
                    progress: progress.clone(),
                });
                self.vn.runner_error = None;
                let http = self.http.clone();
                let own = self.runners_dir();
                self.spawn(async move {
                    let result = runners::install(&http, &release, &own, progress)
                        .await
                        .map_err(|e| format!("{e:#}"));
                    Msg::Vn(VnMsg::RunnerGot(result))
                });
            }
            VnAction::CancelRunner => {
                if let Some(d) = &self.vn.runner_download {
                    d.progress.cancel.store(true, Ordering::Relaxed);
                }
            }
            VnAction::DeleteRunner(path) => {
                let Some(r) = self.vn.runners.iter().find(|r| r.path == path).cloned() else {
                    return;
                };
                match runners::remove(&r, &self.runners_dir()) {
                    Ok(()) => {
                        if self.vn.settings.runner.as_ref() == Some(&path) {
                            self.vn.settings.runner = None;
                            self.vn.save_settings();
                        }
                        // (Games it ran: Settings' choice runs them.)
                        let mut changed = false;
                        for e in &mut self.vn.library.items {
                            if e.runner.as_ref() == Some(&path) {
                                e.runner = None;
                                changed = true;
                            }
                        }
                        if changed {
                            self.vn.save_library();
                        }
                        self.set_info(format!("{} deleted", r.name));
                    }
                    Err(e) => self.set_error(format!("Couldn't delete it: {e:#}")),
                }
                self.look_for_runners(true);
            }
            VnAction::Uninstall(id) => {
                let Some(dir) = (self.vn.library.find(id))
                    .and_then(|e| e.installed.as_ref())
                    .map(|i| i.dir.clone())
                else {
                    return;
                };
                if dir.starts_with(self.vn_root()) && self.deletable(&dir) {
                    let _ = std::fs::remove_dir_all(&dir);
                }
                if let Some(e) = self.vn.library.find_mut(id) {
                    e.installed = None;
                }
                self.vn.save_library();
            }
            VnAction::OpenFolder(id) => {
                if let Some(e) = self.vn.library.find(id) {
                    let dir = e
                        .installed
                        .as_ref()
                        .map_or(e.folder.clone(), |i| i.dir.clone());
                    let _ = std::fs::create_dir_all(&dir);
                    if let Err(e) = super::open_folder(&dir) {
                        self.set_error(format!("Couldn't open the folder: {e}"));
                    }
                }
            }
            VnAction::SteamInstall(id) | VnAction::SteamPlay(id) => {
                let Some(app) = self.vn.steam_apps(id).first().copied() else {
                    return;
                };
                let install = matches!(a, VnAction::SteamInstall(_));
                let url = if cfg!(target_os = "android") || !steam::present() {
                    steam::store_url(app)
                } else if install {
                    steam::install_uri(app)
                } else {
                    steam::run_uri(app)
                };
                self.ctx.open_url(&url);
                self.vn.steam_scanned = None;
            }
        }
    }

    /// Your list changed: a label (`Some(None)`: off the list), a vote.
    fn vn_list_change(&mut self, id: u32, label: Option<Option<Label>>, vote: Option<u8>) {
        let Some(a) = self.vn.accounts.vndb.clone() else {
            self.set_error("Sign in to VNDB first (Settings › Lists)");
            return;
        };
        if !a.can_write {
            self.set_error("Your VNDB token can't change your list: make one with list access");
            return;
        }
        if self.vn.saving.contains(&id) {
            return;
        }
        self.vn.saving.insert(id);
        let now = self.vn.list.get(&id).cloned();
        let http = self.http.clone();
        self.spawn(async move {
            let (entry, result) = match label {
                Some(None) => (None, vndb::remove(&http, &a.token, id).await),
                _ => {
                    let mut e = now.unwrap_or_default();
                    if let Some(Some(l)) = label {
                        e.label = Some(l);
                    }
                    if let Some(v) = vote {
                        e.vote = (v > 0).then_some(v.clamp(10, 100));
                    }
                    // (On the list at all: a label, wishlist if none.)
                    if e.label.is_none() {
                        e.label = Some(Label::Wishlist);
                    }
                    let r = vndb::set(&http, &a.token, id, e.label, vote).await;
                    (Some(e), r)
                }
            };
            Msg::Vn(VnMsg::Saved {
                id,
                entry,
                result: result.map_err(|e| format!("{e:#}")),
            })
        });
    }

    /// The game of a visual novel, from GOG, into its folder (it's added to
    /// the library if it isn't there).
    fn download_game(&mut self, id: u32) {
        if self.vn.downloads.contains_key(&id) {
            return;
        }
        let Some(account) = self.vn.accounts.gog.clone() else {
            self.set_error("Sign in to GOG first (Settings › Lists)");
            return;
        };
        let Some(product) = self.vn.gog_owned_product(id) else {
            self.set_error("You don't own it on GOG");
            return;
        };
        if self.vn.library.find(id).is_none() {
            let Some(vn) = self.vn.vn(id).cloned() else {
                return;
            };
            let releases = self.vn.releases(id).to_vec();
            let root = self.vn_root();
            self.vn.library.add(&vn, releases, &root);
            self.vn.save_library();
        }
        let folder = self
            .vn
            .library
            .find(id)
            .map(|e| e.folder.clone())
            .unwrap_or_default();
        let dlc_off = (self.vn.library.find(id))
            .map(|e| e.dlc_off.clone())
            .unwrap_or_default();
        let progress = Arc::new(gog::Progress::default());
        self.vn.downloads.insert(
            id,
            Download {
                progress: progress.clone(),
                what: "Asking GOG…".into(),
                store: "GOG",
            },
        );
        self.vn.errors.remove(&id);
        let http = self.http.clone();
        self.spawn(async move {
            let mut tokens = None;
            let result = async {
                let (t, refreshed) = fresh(&http, account.tokens).await?;
                if refreshed {
                    tokens = Some(t.clone());
                }
                get_game(&http, &t.access, product, &folder, &dlc_off, progress).await
            }
            .await
            .map_err(|e| format!("{e:#}"));
            Msg::Vn(VnMsg::Downloaded { id, tokens, result })
        });
    }

    /// Whether its game can be downloaded from Steam: you own it there,
    /// and its app's known (its releases read).
    pub(super) fn steam_downloadable(&self, id: u32) -> bool {
        self.vn.owned_on_steam(id) && !self.vn.steam_apps(id).is_empty()
    }

    /// Its Steam app to download: the one you own (else the first).
    pub(super) fn steam_app_to_get(&self, id: u32) -> Option<u32> {
        let apps = self.vn.steam_apps(id);
        (apps.iter().find(|a| self.vn.steam_owned.contains(a)))
            .or(apps.first())
            .copied()
    }

    /// The game of a visual novel, from Steam, into its folder (it's added
    /// to the library if it isn't there): its depots for here, downloaded
    /// as Steam's client downloads them.
    fn download_steam_game(&mut self, id: u32) {
        if self.vn.downloads.contains_key(&id) {
            return;
        }
        let Some(login) = (self.vn.accounts.steam.as_ref()).and_then(|s| s.login.clone()) else {
            self.set_error("Sign in to Steam with your password first (Settings › Lists)");
            return;
        };
        let Some(app) = self.steam_app_to_get(id) else {
            self.set_error("VNDB knows of no release of it on Steam");
            return;
        };
        if self.vn.library.find(id).is_none() {
            let Some(vn) = self.vn.vn(id).cloned() else {
                return;
            };
            let releases = self.vn.releases(id).to_vec();
            let root = self.vn_root();
            self.vn.library.add(&vn, releases, &root);
            self.vn.save_library();
        }
        let folder = (self.vn.library.find(id))
            .map(|e| e.folder.clone())
            .unwrap_or_default();
        let progress = Arc::new(gog::Progress::default());
        self.vn.downloads.insert(
            id,
            Download {
                progress: progress.clone(),
                what: "Asking Steam…".into(),
                store: "Steam",
            },
        );
        self.vn.errors.remove(&id);
        let http = self.http.clone();
        self.spawn(async move {
            let result = async {
                let got = steam_depot::download(
                    &http,
                    &login,
                    app,
                    &folder,
                    play::builds_wanted(),
                    progress,
                )
                .await?;
                anyhow::Ok(Installed {
                    steam: app,
                    version: got.build,
                    os: got.os,
                    bytes: play::size_of(&got.dir),
                    dir: got.dir,
                    exe: got.exe,
                    args: got.args,
                    working_dir: got.working_dir,
                    ..Default::default()
                })
            }
            .await
            .map_err(|e| format!("{e:#}"));
            Msg::Vn(VnMsg::Downloaded {
                id,
                tokens: None,
                result,
            })
        });
    }

    /// The game started (its saves already synced, if they're to be).
    pub(super) fn start_game(&mut self, id: u32) {
        let Some(e) = self.vn.library.find(id) else {
            return;
        };
        let Some(game) = e.installed.clone() else {
            return;
        };
        let prefixes = self.state_dir.join("wine-prefixes");
        if cfg!(target_os = "android") {
            let o = e.phone.over(&self.vn.settings.phone);
            self.vn.launch = Some(Launch {
                title: e.vn.title.clone(),
                dir: game.dir.clone(),
                exe: game.exe.clone(),
                args: game.args.clone(),
                working_dir: game.working_dir.clone(),
                prefix: prefixes.join(game.prefix_name()),
                locale: windows_locale::phone(
                    &e.locale.over(&self.vn.settings.locale),
                    e.vn.olang.as_deref(),
                ),
                proton: o.proton.unwrap_or_default(),
                driver: o.driver.unwrap_or_default(),
                dxvk: o.dxvk.unwrap_or_default(),
                resolution: o.resolution.unwrap_or_default(),
                fullscreen: o.fullscreen.unwrap_or(true),
            });
            self.vn.playing = Some(id);
            return;
        }
        let title = e.vn.title.clone();
        let locale = e.locale.over(&self.vn.settings.locale);
        let olang = e.vn.olang.clone();
        // On Windows, a locale picked: Locale Remulator, got first.
        let remulator = self.state_dir.join("locale-remulator");
        if cfg!(windows)
            && game.os == "windows"
            && (locale.system.is_some() || locale.display.is_some())
            && !locale_remulator::installed(&remulator)
        {
            self.set_info("Getting Locale Remulator (for the locale picked)…");
            let http = self.http.clone();
            self.spawn(async move {
                let result = locale_remulator::install(&http, &remulator)
                    .await
                    .map_err(|e| format!("{e:#}"));
                Msg::Vn(VnMsg::RemulatorReady { id, result })
            });
            return;
        }
        // (What's here now: what runs it, Wine or Proton, the one picked.)
        self.look_for_runners(true);
        let places = runners::Places::here(&self.runners_dir());
        let runner = self.vn.runner_for(id).cloned();
        let ways = play::Ways {
            prefixes: &prefixes,
            runner: runner.as_ref(),
            places: &places,
            locale: &locale,
            olang: olang.as_deref(),
            remulator: &remulator,
        };
        let started = play::command(&game, &ways).and_then(|mut s| {
            use anyhow::Context as _;
            let child = s.command.spawn().context("couldn't start it")?;
            Ok((child, s.then_wait_for))
        });
        match started {
            Ok((mut child, then_wait_for)) => {
                self.set_info(format!("Starting {title}"));
                // When it closes: its saves synced. (Started by Locale
                // Remulator, which exits once it's started: the game's own
                // program, waited for.)
                self.spawn(async move {
                    let _ = tokio::task::spawn_blocking(move || {
                        let _ = child.wait();
                        if let Some(name) = then_wait_for {
                            let s = std::time::Duration::from_secs;
                            locale_remulator::wait_for(
                                &name,
                                s(30),
                                s(2),
                                locale_remulator::running,
                            );
                        }
                    })
                    .await;
                    Msg::Vn(VnMsg::Closed(id))
                });
            }
            Err(err) => {
                self.vn.errors.insert(id, format!("{err:#}"));
                self.set_error(format!("Couldn't start it: {err:#}"));
            }
        }
    }

    /// The GOG product of a visual novel's game: the one downloaded, or
    /// the one you own.
    pub(super) fn vn_gog_product(&self, id: u32) -> Option<u64> {
        (self.vn.library.find(id).and_then(|e| e.installed.as_ref()))
            .map(|g| g.gog)
            .filter(|p| *p != 0)
            .or_else(|| self.vn.gog_owned_product(id))
    }

    /// A game's DLC on GOG, and what you own there, asked for (again ten
    /// minutes on; a minute on, if it failed).
    fn request_dlcs(&mut self, id: u32) {
        let Some(product) = self.vn_gog_product(id) else {
            return;
        };
        let Some(account) = self.vn.accounts.gog.clone() else {
            return;
        };
        let fresh_enough = |(l, at): &(Loaded<Vec<gog::Dlc>>, Instant)| match l {
            Loaded::Loading => true,
            Loaded::Ready(_) => at.elapsed() < Duration::from_secs(600),
            Loaded::Failed(_) => at.elapsed() < Duration::from_secs(60),
        };
        if self.vn.dlcs.get(&product).is_some_and(fresh_enough) {
            return;
        }
        self.vn
            .dlcs
            .insert(product, (Loaded::Loading, Instant::now()));
        let http = self.http.clone();
        self.spawn(async move {
            let mut tokens = None;
            let result = async {
                let (t, refreshed) = fresh(&http, account.tokens).await?;
                if refreshed {
                    tokens = Some(t.clone());
                }
                let dlcs = gog::dlcs(&http, product).await?;
                let owned = gog::owned_ids(&http, &t.access).await?;
                anyhow::Ok((dlcs, owned))
            }
            .await
            .map_err(|e| format!("{e:#}"));
            Msg::Vn(VnMsg::Dlcs {
                product,
                tokens,
                result,
            })
        });
    }

    /// A visual novel's game's DLC, as its page shows it (none known yet:
    /// empty).
    pub(super) fn vn_dlcs(&self, id: u32) -> Vec<DlcRow> {
        let Some(product) = self.vn_gog_product(id) else {
            return Vec::new();
        };
        let Some((Loaded::Ready(dlcs), _)) = self.vn.dlcs.get(&product) else {
            return Vec::new();
        };
        let entry = self.vn.library.find(id);
        let off = entry.map(|e| e.dlc_off.as_slice()).unwrap_or_default();
        let installed = entry.and_then(|e| e.installed.as_ref());
        dlcs.iter()
            .map(|d| {
                let owned = self.vn.gog_owned_ids.contains(&d.id);
                DlcRow {
                    dlc: d.clone(),
                    owned,
                    on: owned && !off.contains(&d.id),
                    installed: installed.map(|g| g.dlc.contains(&d.id)),
                }
            })
            .collect()
    }

    /// A DLC wanted or not: kept as wanted, and, the game downloaded, put
    /// into it or taken out.
    fn set_dlc(&mut self, id: u32, dlc: u64, on: bool) {
        if self.vn.library.find(id).is_none() {
            let Some(vn) = self.vn.vn(id).cloned() else {
                return;
            };
            let releases = self.vn.releases(id).to_vec();
            let root = self.vn_root();
            self.vn.library.add(&vn, releases, &root);
        }
        let Some(e) = self.vn.library.find_mut(id) else {
            return;
        };
        e.dlc_off.retain(|d| *d != dlc);
        if !on {
            e.dlc_off.push(dlc);
        }
        let installed = e.installed.clone();
        self.vn.save_library();
        let Some(game) = installed else {
            return;
        };
        if game.dlc.contains(&dlc) == on || self.vn.downloads.contains_key(&id) {
            return;
        }
        let Some(account) = self.vn.accounts.gog.clone() else {
            self.set_error("Sign in to GOG first (Settings › Lists)");
            return;
        };
        let progress = Arc::new(gog::Progress::default());
        self.vn.downloads.insert(
            id,
            Download {
                progress: progress.clone(),
                what: if on {
                    "Adding the DLC…".into()
                } else {
                    "Taking the DLC out…".into()
                },
                store: "GOG",
            },
        );
        self.vn.errors.remove(&id);
        let http = self.http.clone();
        self.spawn(async move {
            let mut tokens = None;
            let result = async {
                let (t, refreshed) = fresh(&http, account.tokens).await?;
                if refreshed {
                    tokens = Some(t.clone());
                }
                change_dlc(&http, &t.access, &game, dlc, on, progress).await
            }
            .await
            .map_err(|e| format!("{e:#}"));
            Msg::Vn(VnMsg::DlcChanged {
                id,
                dlc,
                on,
                tokens,
                result,
            })
        });
    }

    /// Where Ichioshi's downloaded Wine and Proton builds are.
    pub(super) fn runners_dir(&self) -> PathBuf {
        self.state_dir.join("runners")
    }

    /// The Wine and Proton builds here, looked for (again, when `now`, or
    /// half a minute on).
    pub(super) fn look_for_runners(&mut self, now: bool) {
        if !now
            && self
                .vn
                .runners_at
                .is_some_and(|t| t.elapsed() < Duration::from_secs(30))
        {
            return;
        }
        self.vn.runners_at = Some(Instant::now());
        self.vn.runners = runners::find(&runners::Places::here(&self.runners_dir()));
        self.vn.locales_here = windows_locale::installed();
    }

    /// The phone's runtime closed (its game): its saves synced.
    pub(crate) fn vn_game_closed(&mut self) {
        if let Some(id) = self.vn.playing.take() {
            self.game_closed(id);
        }
    }
}

/// A GOG game downloaded into `folder`: Galaxy's build of it for here (or
/// a Windows one, to run through Wine or the phone's runtime); else, on a
/// computer, its installer.
async fn get_game(
    http: &reqwest::Client,
    access: &str,
    product: u64,
    folder: &Path,
    dlc_off: &[u64],
    progress: Arc<gog::Progress>,
) -> anyhow::Result<Installed> {
    use anyhow::Context;
    // Its DLC: the ones you own and want (none known: just the game).
    let owned = gog::owned_ids(http, access).await.unwrap_or_default();
    let wanted: Vec<u64> = (gog::dlcs(http, product).await.unwrap_or_default().iter())
        .map(|d| d.id)
        .filter(|d| owned.contains(d) && !dlc_off.contains(d))
        .collect();
    for os in play::builds_wanted() {
        let builds = gog::builds(http, Some(access), product, os)
            .await
            .unwrap_or_default();
        let Some(build) = builds.first() else {
            continue;
        };
        let mut contents = gog::contents(http, build, "en").await?;
        let base = contents.base_product;
        contents.only(|p| p == product || p == base || wanted.contains(&p));
        let dlc: Vec<u64> = (contents.products().into_iter())
            .filter(|p| wanted.contains(p))
            .collect();
        let name = crate::engine::sanitize_folder_name(&contents.install_dir);
        let dir = folder.join(if name.is_empty() { "Game".into() } else { name });
        std::fs::create_dir_all(&dir)?;
        gog::download(http, access, &contents, &dir, progress).await?;
        let base = if contents.base_product != 0 {
            contents.base_product
        } else {
            product
        };
        let (exe, args, working_dir) = gog::play_task(&dir, base)
            .or_else(|| linux_start(&dir))
            .context("the game doesn't say how it starts (no goggame-….info)")?;
        return Ok(Installed {
            gog: product,
            version: build.version.clone(),
            os: os.to_string(),
            bytes: play::size_of(&dir),
            dir,
            exe,
            args,
            working_dir,
            sync_anyway: false,
            dlc,
            steam: 0,
        });
    }
    if cfg!(target_os = "android") {
        anyhow::bail!("GOG has only installers for this game, which the phone can't set up yet");
    }
    install_from_installer(http, access, product, folder, progress).await
}

/// A DLC put into a downloaded game (its files downloaded into it), or
/// taken out (its files deleted, the game's own ones it had replaced
/// downloaded again): the game's size after.
async fn change_dlc(
    http: &reqwest::Client,
    access: &str,
    game: &Installed,
    dlc: u64,
    on: bool,
    progress: Arc<gog::Progress>,
) -> anyhow::Result<u64> {
    use anyhow::Context;
    let builds = gog::builds(http, Some(access), game.gog, &game.os).await?;
    let build = builds
        .first()
        .context("GOG has no build of it to take the DLC from")?;
    let mut contents = gog::contents(http, build, "en").await?;
    if on {
        contents.only(|p| p == dlc);
        if contents.files.is_empty() {
            anyhow::bail!("GOG's build of it has none of the DLC's files");
        }
        gog::download(http, access, &contents, &game.dir, progress).await?;
    } else {
        let mut kept: Vec<u64> = vec![game.gog, contents.base_product];
        kept.extend(game.dlc.iter().filter(|d| **d != dlc));
        let back = contents.take_out(dlc, &kept, &game.dir)?;
        if !back.files.is_empty() {
            gog::download(http, access, &back, &game.dir, progress).await?;
        }
    }
    Ok(play::size_of(&game.dir))
}

/// A Linux game's own start script.
fn linux_start(dir: &Path) -> Option<(PathBuf, String, PathBuf)> {
    dir.join("start.sh")
        .is_file()
        .then(|| (PathBuf::from("start.sh"), String::new(), PathBuf::new()))
}

/// The older way: GOG's installer downloaded and set up (on Windows, run
/// quietly; a Linux one, unpacked).
async fn install_from_installer(
    http: &reqwest::Client,
    access: &str,
    product: u64,
    folder: &Path,
    progress: Arc<gog::Progress>,
) -> anyhow::Result<Installed> {
    use anyhow::{Context, bail};
    let installers = gog::installers(http, access, product).await?;
    let here = play::os_here();
    let os_of = |i: &gog::Installer| {
        if i.os == "mac" {
            "osx".to_owned()
        } else {
            i.os.clone()
        }
    };
    let pick = (["en"].iter())
        .find_map(|l| {
            installers
                .iter()
                .find(|i| os_of(i) == here && i.language == *l)
        })
        .or_else(|| installers.iter().find(|i| os_of(i) == here))
        .context("GOG has no installer of it for this computer")?;
    if !matches!(here, "windows" | "linux") {
        bail!("installing GOG's installers isn't done on this computer yet");
    }
    let total: u64 = pick.files.iter().map(|f| f.0).sum();
    progress.total.store(total, Ordering::Relaxed);
    let store = folder.join(".installer");
    std::fs::create_dir_all(&store)?;
    let mut paths = Vec::new();
    for (_, link) in &pick.files {
        let url = gog::downlink(http, access, link).await?;
        let mut resp = http
            .get(&url)
            .timeout(Duration::from_secs(6 * 3600))
            .send()
            .await?
            .error_for_status()?;
        let name = resp
            .url()
            .path_segments()
            .and_then(|mut s| s.next_back().map(str::to_owned))
            .map(|n| urlencoding_decode(&n))
            .unwrap_or_else(|| "setup".into());
        let path = store.join(crate::engine::sanitize_folder_name(&name));
        let mut f = tokio::fs::File::create(&path).await?;
        use tokio::io::AsyncWriteExt;
        while let Some(chunk) = resp.chunk().await? {
            if progress.cancel.load(Ordering::Relaxed) {
                bail!("cancelled");
            }
            f.write_all(&chunk).await?;
            progress
                .done
                .fetch_add(chunk.len() as u64, Ordering::Relaxed);
        }
        f.flush().await?;
        paths.push(path);
    }
    let first = paths
        .first()
        .context("GOG's installer had no files")?
        .clone();
    let dir = folder.join("Game");
    std::fs::create_dir_all(&dir)?;
    let dir2 = dir.clone();
    tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
        if cfg!(target_os = "windows") {
            let status = std::process::Command::new(&first)
                .args([
                    "/VERYSILENT",
                    "/SUPPRESSMSGBOXES",
                    "/NORESTART",
                    "/SP-",
                    "/NOICONS",
                ])
                .arg(format!("/DIR={}", dir2.display()))
                .status()?;
            if !status.success() {
                bail!("its installer stopped ({status})");
            }
        } else {
            // A Linux installer: a script with a zip after it.
            let file = std::fs::File::open(&first)?;
            let mut zip = zip::ZipArchive::new(file).context("its installer wasn't readable")?;
            for i in 0..zip.len() {
                let mut entry = zip.by_index(i)?;
                let Some(name) = entry.enclosed_name() else {
                    continue;
                };
                let Ok(rest) = name.strip_prefix("data/noarch") else {
                    continue;
                };
                if rest.as_os_str().is_empty() {
                    continue;
                }
                let to = dir2.join(rest);
                if entry.is_dir() {
                    std::fs::create_dir_all(&to)?;
                    continue;
                }
                if let Some(p) = to.parent() {
                    std::fs::create_dir_all(p)?;
                }
                let mut out = std::fs::File::create(&to)?;
                std::io::copy(&mut entry, &mut out)?;
                #[cfg(unix)]
                if let Some(mode) = entry.unix_mode() {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = std::fs::set_permissions(&to, std::fs::Permissions::from_mode(mode));
                }
            }
        }
        Ok(())
    })
    .await??;
    let _ = std::fs::remove_dir_all(&store);
    let (exe, args, working_dir) = gog::play_task(&dir, product)
        .or_else(|| linux_start(&dir))
        .context("the game doesn't say how it starts")?;
    Ok(Installed {
        gog: product,
        version: pick.version.clone(),
        os: here.to_owned(),
        bytes: play::size_of(&dir),
        dir,
        exe,
        args,
        working_dir,
        sync_anyway: false,
        // (An installer's game: without its DLC, their installers apart.)
        dlc: Vec::new(),
        steam: 0,
    })
}

/// "setup%20x.exe" read as "setup x.exe".
fn urlencoding_decode(s: &str) -> String {
    url::form_urlencoded::parse(format!("x={s}").as_bytes())
        .next()
        .map(|(_, v)| v.into_owned())
        .unwrap_or_else(|| s.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vn::runners::{Kind, Runner, Source};

    /// A game's own pick runs it; else Settings' one; else the automatic one
    /// (the system's Wine); a pick no longer here is passed over.
    #[test]
    fn a_games_runner_then_settings_then_automatic() {
        let dir = tempfile::tempdir().unwrap();
        let r = |kind, name: &str, source| Runner {
            kind,
            name: name.into(),
            path: format!("/r/{name}").into(),
            source,
        };
        let mut s = VnState {
            runners: vec![
                r(Kind::Proton, "GE", Source::Ichioshi),
                r(Kind::Proton, "Cachy", Source::System),
                r(Kind::Wine, "Wine 11.0", Source::System),
            ],
            ..Default::default()
        };
        let vn = Vn {
            id: 17,
            title: "Lamp Street".into(),
            ..Default::default()
        };
        s.library.add(&vn, vec![], dir.path());
        assert_eq!(s.runner_for(17).unwrap().name, "Wine 11.0");
        s.settings.runner = Some("/r/Cachy".into());
        assert_eq!(s.runner_for(17).unwrap().name, "Cachy");
        s.library.find_mut(17).unwrap().runner = Some("/r/GE".into());
        assert_eq!(s.runner_for(17).unwrap().name, "GE");
        assert_eq!(s.runner_for(99).unwrap().name, "Cachy");
        s.runners.remove(0);
        assert_eq!(s.runner_for(17).unwrap().name, "Cachy");
        s.runners.remove(0);
        assert_eq!(s.runner_for(17).unwrap().name, "Wine 11.0");
    }
}
