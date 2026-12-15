//! Other devices: bringing this device's linked accounts to another, so
//! each device needn't be signed in to everything again. Two ways, with
//! no server of Ichioshi's own:
//!
//! - Pairing (`crate::pairing`): one device shows a code (and its QR
//!   code), the other types or scans it in; one sends, the other gets.
//! - Syncing through Google Drive: an encrypted file (`crate::sealed`) in
//!   the app data folder of your own Drive, sealed with a passphrase only
//!   you know. Each device signs in to Google once and enters the
//!   passphrase once; then it keeps in step by itself. (Not Usenet
//!   providers: they're signed in to with a password, and passwords aren't
//!   kept anywhere new.)
//!
//! What moves is the linked accounts: AniList and MyAnimeList, the debrid
//! services' keys, Usenet providers, Jellyfin, Sonarr and Radarr, Google
//! Drive (uploads), VNDB, Steam, GOG and the stores. Not folders or other
//! settings, which are each device's. Another device's sign-in is added
//! here, or replaces this device's sign-in to the same service; nothing
//! here is removed (signing out on one device doesn't sign the others
//! out).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tokio::sync::oneshot;

use super::{App, Msg};
use crate::gdrive::{self, AppFile, Drive, OAuthClient};
use crate::pairing::{self, Code, Role, Showing};
use crate::sealed::{self, WrongPassphrase};
use crate::tracking::Service;

/// The synced file's name, in Drive's app data folder.
pub(crate) const SYNC_FILE: &str = "ichioshi-accounts.json";
/// How often the synced file is looked at.
const SYNC_EVERY: Duration = Duration::from_secs(300);
/// The shortest passphrase taken for a new file.
pub(crate) const MIN_PASSPHRASE: usize = 8;

/// Whether two things are the same, as saved.
pub(super) fn same_json<T: Serialize + ?Sized>(a: &T, b: &T) -> bool {
    serde_json::to_value(a).ok() == serde_json::to_value(b).ok()
}

/// The linked accounts, as they go from device to device.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Bundle {
    pub(super) v: u32,
    /// The device they're from.
    pub(super) from: String,
    tracking: Option<crate::tracking::Config>,
    debrid: Option<crate::debrid::Config>,
    usenet: Option<crate::usenet::Config>,
    servers: Option<crate::servers::Config>,
    drive: Option<gdrive::Account>,
    vn: Option<super::vn_ui::Accounts>,
}

impl Bundle {
    /// What's in it, by name ("AniList", "Real-Debrid", …).
    pub(super) fn names(&self) -> Vec<String> {
        let mut names = Vec::new();
        if let Some(t) = &self.tracking {
            if t.anilist.token.is_some() {
                names.push("AniList".to_owned());
            }
            if t.mal.tokens.is_some() {
                names.push("MyAnimeList".to_owned());
            }
        }
        if let Some(d) = &self.debrid {
            names.extend(d.keys.keys().map(|p| p.name().to_owned()));
        }
        if self
            .usenet
            .as_ref()
            .is_some_and(|u| !u.providers.is_empty())
        {
            names.push("Usenet".to_owned());
        }
        if let Some(s) = &self.servers {
            if s.jellyfin.signed_in() {
                names.push("Jellyfin".to_owned());
            }
            if s.sonarr.is_set() {
                names.push("Sonarr".to_owned());
            }
            if s.radarr.is_set() {
                names.push("Radarr".to_owned());
            }
        }
        if self
            .drive
            .as_ref()
            .is_some_and(|d| d.refresh_token.is_some())
        {
            names.push("Google Drive".to_owned());
        }
        if let Some(a) = &self.vn {
            for (name, has) in [
                ("VNDB", a.vndb.is_some()),
                ("Steam", a.steam.is_some()),
                ("GOG", a.gog.is_some()),
                ("JAST", a.jast.is_some()),
                ("itch.io", a.itch.is_some()),
            ] {
                if has {
                    names.push(name.to_owned());
                }
            }
            names.extend(a.shops.keys().map(|s| s.name().to_owned()));
        }
        names
    }

    pub(super) fn is_empty(&self) -> bool {
        self.names().is_empty()
    }

    /// A fingerprint of the accounts (not of where they're from): whether
    /// they changed since they were last sent.
    fn fingerprint(&self) -> String {
        let mut b = self.clone();
        b.from.clear();
        hash_json(&b)
    }

    /// A fingerprint of each part (the trackers, the debrid services, …).
    fn parts(&self) -> BTreeMap<String, String> {
        [
            ("tracking", hash_json(&self.tracking)),
            ("debrid", hash_json(&self.debrid)),
            ("usenet", hash_json(&self.usenet)),
            ("servers", hash_json(&self.servers)),
            ("drive", hash_json(&self.drive)),
            ("vn", hash_json(&self.vn)),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v))
        .collect()
    }

    /// Only the parts changed since `seen` (as `parts` gave them): what
    /// another device changed. (So an account signed out of here isn't
    /// brought back from the file, where it's as it was.)
    fn changed_since(mut self, seen: &BTreeMap<String, String>) -> Self {
        let parts = self.parts();
        let same = |k: &str| seen.get(k).is_some_and(|h| parts.get(k) == Some(h));
        if same("tracking") {
            self.tracking = None;
        }
        if same("debrid") {
            self.debrid = None;
        }
        if same("usenet") {
            self.usenet = None;
        }
        if same("servers") {
            self.servers = None;
        }
        if same("drive") {
            self.drive = None;
        }
        if same("vn") {
            self.vn = None;
        }
        self
    }
}

/// A SHA-256 of something as JSON (as a JSON value first: its maps' keys
/// in order).
fn hash_json<T: Serialize>(v: &T) -> String {
    let bytes = serde_json::to_value(v)
        .and_then(|v| serde_json::to_vec(&v))
        .unwrap_or_default();
    ring::digest::digest(&ring::digest::SHA256, &bytes)
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// This device, as the other device names it: the computer's name, or
/// what it is.
pub(crate) fn device_name() -> String {
    if cfg!(target_os = "android") {
        return "Android device".to_owned();
    }
    hostname()
        .map(|h| h.trim().to_owned())
        .filter(|h| !h.is_empty() && h != "localhost")
        .unwrap_or_else(|| "Computer".to_owned())
}

#[cfg(unix)]
fn hostname() -> Option<String> {
    let mut buf = [0u8; 256];
    // SAFETY: the buffer is as long as said; it's NUL-terminated on success
    // (or the whole buffer is used, which CStr then refuses).
    let ok = unsafe { libc::gethostname(buf.as_mut_ptr().cast(), buf.len()) } == 0;
    if !ok {
        return None;
    }
    std::ffi::CStr::from_bytes_until_nul(&buf)
        .ok()
        .map(|s| s.to_string_lossy().into_owned())
}

#[cfg(not(unix))]
fn hostname() -> Option<String> {
    std::env::var("COMPUTERNAME").ok()
}

/// The OAuth client a release build carries for syncing (given when
/// building: `ICHIOSHI_GOOGLE_CLIENT_ID` and `_SECRET`, a "Desktop app"
/// client of the project's own Google Cloud project), never in the
/// repository.
pub(crate) fn built_in_client() -> Option<OAuthClient> {
    let given = |s: Option<&'static str>| s.map(str::trim).filter(|s| !s.is_empty());
    Some(OAuthClient {
        id: given(option_env!("ICHIOSHI_GOOGLE_CLIENT_ID"))?.to_owned(),
        secret: given(option_env!("ICHIOSHI_GOOGLE_CLIENT_SECRET"))?.to_owned(),
    })
}

/// A device's pairing, going on.
pub(crate) struct Pairing {
    pub(crate) role: Role,
    /// Shown here, once it's ready: the code ("ABCD-EFGH"), and its QR code
    /// (an SVG).
    pub(crate) shown: Option<(String, String)>,
    /// The other device's code was typed in here.
    pub(crate) typed: bool,
    cancel: Option<oneshot::Sender<()>>,
}

/// What's saved of syncing, in `account-sync.json` (privately: the Google
/// sign-in and the file's key are in it).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct SyncConfig {
    pub(crate) refresh_token: Option<String>,
    pub(crate) email: Option<String>,
    /// The client the sign-in was made with (it's needed to refresh it).
    client: Option<OAuthClient>,
    /// Worked out from the passphrase (which is never kept).
    key: Option<sealed::Key>,
    /// The file as last read or written here.
    seen: Option<AppFile>,
    /// The accounts as last sent (their fingerprint).
    sent: Option<String>,
    /// The file's parts as last read or written here (`Bundle::parts`).
    parts: BTreeMap<String, String>,
    /// Visual novels' saves aren't synced through Drive
    /// (`crate::app::vn_drive_saves`).
    pub(crate) saves_off: bool,
}

pub(crate) struct SignIn {
    cancel: Arc<AtomicBool>,
    pub(crate) url: Option<String>,
}

#[derive(Default)]
pub(crate) struct SyncState {
    pub(crate) config: SyncConfig,
    file: PathBuf,
    drive: Option<Arc<Drive>>,
    pub(crate) signing_in: Option<SignIn>,
    /// The file in Drive, as read when there's no key yet: none (there's
    /// no file: a new passphrase starts one), or its contents.
    pub(crate) found: Option<Option<(AppFile, Vec<u8>)>>,
    /// The passphrase being typed (never saved).
    pub(crate) passphrase: String,
    /// Working out the key, or syncing.
    pub(crate) busy: bool,
    pub(crate) error: Option<String>,
    /// When it last synced, and what came of it.
    pub(crate) last: Option<(Instant, String)>,
    next: Option<Instant>,
    seq: u64,
}

impl SyncState {
    fn load(state_dir: &Path) -> Self {
        let file = state_dir.join("account-sync.json");
        let config = std::fs::read(&file)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        Self {
            config,
            file,
            ..Default::default()
        }
    }

    fn save(&self) {
        let saved = serde_json::to_vec_pretty(&self.config)
            .map_err(anyhow::Error::from)
            .and_then(|json| crate::fsutil::write_private(&self.file, &json));
        if let Err(e) = saved {
            tracing::warn!("couldn't save {}: {e:#}", self.file.display());
        }
    }

    /// Signed in to Google for syncing.
    pub(crate) fn signed_in(&self) -> bool {
        self.drive.is_some()
    }

    /// Drive, signed in (for visual novels' saves too).
    pub(crate) fn drive(&self) -> Option<Arc<Drive>> {
        self.drive.clone()
    }

    /// Signed in, and the passphrase given: it syncs.
    pub(crate) fn on(&self) -> bool {
        self.drive.is_some() && self.config.key.is_some()
    }

    /// Whether there's a file in Drive already (once it's been looked at).
    pub(crate) fn file_found(&self) -> Option<bool> {
        self.found.as_ref().map(Option::is_some)
    }
}

#[derive(Default)]
pub(crate) struct DevicesState {
    pub(crate) pairing: Option<Pairing>,
    /// The other device's code, typed in.
    pub(crate) code: String,
    /// How the last pairing went (said until the next).
    pub(crate) said: Option<Result<String, String>>,
    seq: u64,
    pub(crate) sync: SyncState,
}

impl DevicesState {
    pub(super) fn load(state_dir: &Path) -> Self {
        Self {
            sync: SyncState::load(state_dir),
            ..Default::default()
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) enum DevicesAction {
    /// Show a code here: this device sends its accounts (or gets the other
    /// device's) once the other device enters it.
    Show(Role),
    /// Pair with the code typed in, this device on side `Role`.
    Enter(Role),
    SetCode(String),
    /// Stop pairing.
    Cancel,
    /// Sign in to Google, for syncing.
    SyncSignIn,
    SyncCancelSignIn,
    SetPassphrase(String),
    /// Unlock the synced file with the passphrase typed (or, with none in
    /// Drive yet, start one with it).
    SyncUnlock,
    /// The passphrase is forgotten: a new file, with the passphrase typed,
    /// in place of the old one.
    SyncStartOver,
    SyncNow,
    /// Stop syncing on this device (the file stays in Drive).
    SyncOff,
    /// Visual novels' saves synced through Drive, or not.
    SyncSaves(bool),
}

pub(super) enum DevicesMsg {
    Shown {
        seq: u64,
        code: String,
        qr: String,
    },
    Paired {
        seq: u64,
        role: Role,
        result: Result<pairing::Done, String>,
    },
    SignInUrl {
        seq: u64,
        url: String,
    },
    SignedIn {
        seq: u64,
        result: Result<gdrive::SignedIn, String>,
    },
    /// The file in Drive (when there's no key yet).
    Found {
        seq: u64,
        result: Result<Option<(AppFile, Vec<u8>)>, String>,
    },
    /// The passphrase, worked out into a key (`fresh`: for a new file).
    Key {
        seq: u64,
        fresh: bool,
        result: Result<sealed::Key, String>,
    },
    /// The file read: newer accounts from another device (if it changed),
    /// and the file as it is.
    Pulled {
        seq: u64,
        result: Result<(Option<AppFile>, Option<Bundle>), SyncFailure>,
    },
    /// This device's accounts written: the file, and their fingerprint.
    Pushed {
        seq: u64,
        result: Result<(AppFile, String, BTreeMap<String, String>), SyncFailure>,
    },
}

pub(super) enum SyncFailure {
    /// The file needs the passphrase again (it was changed on another
    /// device).
    Passphrase,
    /// Google no longer takes the sign-in.
    SignedOut,
    Other(String),
}

impl SyncFailure {
    fn of(e: anyhow::Error) -> Self {
        if e.downcast_ref::<WrongPassphrase>().is_some() {
            Self::Passphrase
        } else if e.downcast_ref::<gdrive::SignInExpired>().is_some() {
            Self::SignedOut
        } else {
            Self::Other(format!("{e:#}"))
        }
    }
}

impl App {
    /// This device's linked accounts, as they go to another.
    pub(super) fn account_bundle(&self) -> Bundle {
        let t = &self.tracking.config;
        let mut vn = self.vn.accounts.clone();
        // (A Steam sign-in made on a phone is that phone's.)
        vn.steam_phone = None;
        let s = &self.servers.config;
        let d = &self.drive.account;
        Bundle {
            v: 1,
            from: device_name(),
            tracking: (t.anilist.token.is_some() || t.mal.tokens.is_some()).then(|| t.clone()),
            debrid: (!self.debrid.config.keys.is_empty()).then(|| self.debrid.config.clone()),
            usenet: (!self.usenet.config.providers.is_empty()).then(|| self.usenet.config.clone()),
            servers: (s.jellyfin.signed_in() || s.sonarr.is_set() || s.radarr.is_set())
                .then(|| s.clone()),
            drive: (d.client.is_some() && d.refresh_token.is_some()).then(|| d.clone()),
            vn: Some(vn),
        }
    }

    /// Another device's accounts, taken in: the names of those new here.
    pub(super) fn take_bundle(&mut self, b: Bundle) -> Vec<String> {
        let mut new = Vec::new();
        if let Some(t) = &b.tracking {
            for (service, name) in [(Service::AniList, "AniList"), (Service::Mal, "MyAnimeList")] {
                if self.tracking.take_sign_in(service, t) {
                    new.push(name.to_owned());
                }
            }
            let ids = &mut self.tracking.config.mal_ids;
            let before = ids.len();
            for (k, v) in &t.mal_ids {
                ids.entry(*k).or_insert(*v);
            }
            if ids.len() != before {
                self.tracking.save();
            }
        }
        if let Some(d) = b.debrid {
            let mine = &mut self.debrid.config;
            let had_none = mine.keys.is_empty();
            let mut changed = false;
            for (provider, key) in d.keys {
                if key.trim().is_empty() || mine.keys.get(&provider) == Some(&key) {
                    continue;
                }
                new.push(provider.name().to_owned());
                mine.keys.insert(provider, key);
                changed = true;
            }
            // Downloading through the service, as there, if nothing here
            // was set up.
            if had_none && changed && d.enabled {
                mine.enabled = true;
                mine.provider = d.provider;
            }
            if changed {
                self.debrid.save();
            }
        }
        if let Some(u) = b.usenet {
            let mine = &mut self.usenet.config.providers;
            let mut changed = false;
            for p in u.providers {
                let same = |q: &&mut crate::usenet::Provider| {
                    q.host.eq_ignore_ascii_case(&p.host)
                        && q.port == p.port
                        && q.username == p.username
                };
                match mine.iter_mut().find(|q| same(q)) {
                    Some(q) => {
                        let id = q.id;
                        let p = crate::usenet::Provider { id, ..p };
                        if !same_json(&*q, &p) {
                            *q = p;
                            changed = true;
                        }
                    }
                    None => {
                        let id = mine.iter().map(|q| q.id).max().unwrap_or(0) + 1;
                        mine.push(crate::usenet::Provider { id, ..p });
                        changed = true;
                    }
                }
            }
            if changed {
                new.push("Usenet".to_owned());
                self.usenet.save();
            }
        }
        if let Some(s) = b.servers {
            // (Saved by servers_tick.)
            let mine = &mut self.servers.config;
            if s.jellyfin.signed_in() && !same_json(&s.jellyfin, &mine.jellyfin) {
                mine.jellyfin = s.jellyfin;
                new.push("Jellyfin".to_owned());
            }
            if s.sonarr.is_set() && !same_json(&s.sonarr, &mine.sonarr) {
                mine.sonarr = s.sonarr;
                new.push("Sonarr".to_owned());
            }
            if s.radarr.is_set() && !same_json(&s.radarr, &mine.radarr) {
                mine.radarr = s.radarr;
                new.push("Radarr".to_owned());
            }
        }
        if let Some(d) = &b.drive
            && self.drive.take_account(d)
        {
            new.push("Google Drive".to_owned());
        }
        if let Some(theirs) = b.vn {
            let mine = &mut self.vn.accounts;
            let mut changed = false;
            macro_rules! take {
                ($field:ident, $name:expr) => {
                    if let Some(t) = theirs.$field
                        && !same_json(&Some(&t), &mine.$field.as_ref())
                    {
                        mine.$field = Some(t);
                        new.push($name.to_owned());
                        changed = true;
                    }
                };
            }
            take!(vndb, "VNDB");
            take!(steam, "Steam");
            take!(gog, "GOG");
            take!(jast, "JAST");
            take!(itch, "itch.io");
            for (shop, session) in theirs.shops {
                if mine
                    .shops
                    .get(&shop)
                    .is_none_or(|s| !same_json(s, &session))
                {
                    new.push(shop.name().to_owned());
                    mine.shops.insert(shop, session);
                    changed = true;
                }
            }
            if changed {
                self.vn.save_accounts();
            }
        }
        new
    }

    /// Another device's accounts came: said.
    fn took(&mut self, from: &str, b: Bundle) -> String {
        let new = self.take_bundle(b);
        if new.is_empty() {
            format!("Nothing new from {from}: this device has the same accounts")
        } else {
            format!("From {from}: {}", new.join(", "))
        }
    }

    /// News from background work, as messages to the app.
    fn devices_events(&self) -> impl Fn(DevicesMsg) + Send + 'static {
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        move |m| {
            let _ = tx.send(Msg::Devices(m));
            ctx.request_repaint();
        }
    }

    pub(crate) fn devices_action(&mut self, action: DevicesAction) {
        match action {
            DevicesAction::SetCode(code) => self.devices.code = code,
            DevicesAction::Show(role) => self.pair(role, None),
            DevicesAction::Enter(role) => {
                match Code::normalize(&self.devices.code) {
                    Ok(code) => self.pair(role, Some(code)),
                    Err(e) => self.devices.said = Some(Err(e)),
                };
            }
            DevicesAction::Cancel => {
                self.devices.seq += 1;
                if let Some(mut p) = self.devices.pairing.take()
                    && let Some(cancel) = p.cancel.take()
                {
                    let _ = cancel.send(());
                }
            }
            DevicesAction::SyncSignIn => self.sync_sign_in(),
            DevicesAction::SyncCancelSignIn => {
                if let Some(job) = self.devices.sync.signing_in.take() {
                    job.cancel.store(true, Ordering::Relaxed);
                }
                self.devices.sync.seq += 1;
            }
            DevicesAction::SetPassphrase(p) => self.devices.sync.passphrase = p,
            DevicesAction::SyncUnlock => self.sync_unlock(false),
            DevicesAction::SyncStartOver => self.sync_unlock(true),
            DevicesAction::SyncNow => self.sync_now(),
            DevicesAction::SyncOff => self.sync_off(),
            DevicesAction::SyncSaves(on) => {
                self.devices.sync.config.saves_off = !on;
                self.devices.sync.save();
            }
        }
    }

    /// Pair: show a code (`code` none), or use the other device's.
    fn pair(&mut self, role: Role, code: Option<String>) {
        if self.devices.pairing.is_some() {
            return;
        }
        let payload = if role == Role::Send {
            let b = self.account_bundle();
            if b.is_empty() {
                self.devices.said = Some(Err(
                    "This device has no linked accounts to copy yet".to_owned()
                ));
                return;
            }
            match serde_json::to_value(&b) {
                Ok(v) => Some(v),
                Err(e) => {
                    self.devices.said = Some(Err(e.to_string()));
                    return;
                }
            }
        } else {
            None
        };
        self.devices.said = None;
        self.devices.seq += 1;
        let seq = self.devices.seq;
        let name = device_name();
        let events = self.devices_events();
        let typed = code.is_some();
        let (cancel, cancelled) = oneshot::channel();
        self.devices.pairing = Some(Pairing {
            role,
            shown: None,
            typed,
            cancel: (!typed).then_some(cancel),
        });
        self.rt.spawn(async move {
            let result = match code {
                Some(code) => {
                    // What the code stands for takes a moment to work out.
                    match tokio::task::spawn_blocking(move || Code::from_code(&code)).await {
                        Ok(code) => pairing::connect(&code, role, &name, payload).await,
                        Err(e) => Err(anyhow::anyhow!("{e}")),
                    }
                }
                None => match Showing::start(role).await {
                    Ok(showing) => {
                        events(DevicesMsg::Shown {
                            seq,
                            code: showing.code.shown(),
                            qr: showing.code.qr_svg(),
                        });
                        showing.finish(name, payload, cancelled).await
                    }
                    Err(e) => Err(e),
                },
            };
            events(DevicesMsg::Paired {
                seq,
                role,
                result: result.map_err(|e| format!("{e:#}")),
            });
        });
    }

    /// The client to sign in to Google with, for syncing: the one built
    /// in, else the one loaded for Drive uploads.
    pub(crate) fn sync_client(&self) -> Option<OAuthClient> {
        built_in_client().or_else(|| self.drive.account.client.clone())
    }

    fn sync_sign_in(&mut self) {
        let client = self.sync_client();
        let s = &mut self.devices.sync;
        if s.signing_in.is_some() {
            return;
        }
        let Some(client) = client else {
            s.error = Some(
                "Syncing needs a Google OAuth client: this build has none, so load one under \
                 Google Drive first"
                    .to_owned(),
            );
            return;
        };
        s.error = None;
        s.seq += 1;
        let seq = s.seq;
        let cancel = Arc::new(AtomicBool::new(false));
        s.signing_in = Some(SignIn {
            cancel: cancel.clone(),
            url: None,
        });
        s.config.client = Some(client.clone());
        let http = self.http.clone();
        let events = self.devices_events();
        self.rt.spawn(async move {
            let result = gdrive::sign_in_for(
                &http,
                &gdrive::Endpoints::default(),
                &client,
                gdrive::APPDATA_SCOPE,
                &cancel,
                |url| events(DevicesMsg::SignInUrl { seq, url }),
            )
            .await
            .map_err(|e| format!("{e:#}"));
            events(DevicesMsg::SignedIn { seq, result });
        });
    }

    /// Drive, from the saved sign-in.
    fn sync_connect(&mut self) {
        let s = &mut self.devices.sync;
        s.drive = match (&s.config.client, &s.config.refresh_token) {
            (Some(client), Some(token)) => Some(Arc::new(Drive::new(
                self.http.clone(),
                gdrive::Endpoints::default(),
                client.clone(),
                token.clone(),
            ))),
            _ => None,
        };
    }

    /// Read the file in Drive, to see whether there's one (signed in, no
    /// key yet).
    fn sync_look(&mut self) {
        let s = &mut self.devices.sync;
        let Some(drive) = s.drive.clone() else {
            return;
        };
        s.busy = true;
        // (Looked at again in a minute, if it fails.)
        s.next = Some(Instant::now() + Duration::from_secs(60));
        s.seq += 1;
        let seq = s.seq;
        self.spawn(async move {
            let result = async {
                let Some(file) = drive.app_file(SYNC_FILE).await? else {
                    return Ok(None);
                };
                let bytes = drive.read_app_file(&file.id).await?;
                anyhow::Ok(Some((file, bytes)))
            }
            .await
            .map_err(|e| format!("{e:#}"));
            Msg::Devices(DevicesMsg::Found { seq, result })
        });
    }

    /// Work the passphrase typed into the file's key (`fresh`: a new file,
    /// in place of any there is).
    fn sync_unlock(&mut self, fresh: bool) {
        let s = &mut self.devices.sync;
        if s.busy || s.drive.is_none() {
            return;
        }
        let passphrase = std::mem::take(&mut s.passphrase);
        let existing = match &s.found {
            Some(Some((_, bytes))) if !fresh => Some(bytes.clone()),
            _ => None,
        };
        let new_file = existing.is_none();
        if new_file && passphrase.chars().count() < MIN_PASSPHRASE {
            s.passphrase = passphrase;
            s.error = Some(format!(
                "Use a passphrase of at least {MIN_PASSPHRASE} characters"
            ));
            return;
        }
        s.error = None;
        s.busy = true;
        s.seq += 1;
        let seq = s.seq;
        self.spawn(async move {
            let result = tokio::task::spawn_blocking(move || match existing {
                Some(file) => {
                    let key = sealed::Key::for_file(&passphrase, &file)?;
                    key.open(&file)?;
                    Ok(key)
                }
                None => sealed::Key::new(&passphrase),
            })
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r.map_err(|e: anyhow::Error| format!("{e:#}")));
            Msg::Devices(DevicesMsg::Key {
                seq,
                fresh: new_file,
                result,
            })
        });
    }

    /// Sync now: read the file (taking in what's new), then write this
    /// device's accounts if they're not what's there.
    fn sync_now(&mut self) {
        let s = &mut self.devices.sync;
        let (Some(drive), Some(key)) = (s.drive.clone(), s.config.key.clone()) else {
            return;
        };
        if s.busy {
            return;
        }
        s.busy = true;
        s.next = Some(Instant::now() + SYNC_EVERY);
        s.seq += 1;
        let seq = s.seq;
        let seen = s.config.seen.clone();
        self.spawn(async move {
            let result = async {
                let file = drive.app_file(SYNC_FILE).await?;
                let mut theirs = None;
                if let Some(f) = &file
                    && seen.as_ref() != Some(f)
                {
                    let bytes = drive.read_app_file(&f.id).await?;
                    if !key.fits(&bytes) {
                        anyhow::bail!(WrongPassphrase);
                    }
                    let plain = key.open(&bytes)?;
                    theirs = Some(serde_json::from_slice::<Bundle>(&plain)?);
                }
                anyhow::Ok((file, theirs))
            }
            .await
            .map_err(SyncFailure::of);
            Msg::Devices(DevicesMsg::Pulled { seq, result })
        });
    }

    /// Write this device's accounts over `file` (or as a new file).
    fn sync_push(&mut self, file: Option<AppFile>) {
        let mut bundle = self.account_bundle();
        // (Usenet providers are signed in to with a password, and passwords
        // aren't kept anywhere new: they go to another device only with a
        // code.)
        bundle.usenet = None;
        let fingerprint = bundle.fingerprint();
        let parts = bundle.parts();
        let s = &mut self.devices.sync;
        let (Some(drive), Some(key)) = (s.drive.clone(), s.config.key.clone()) else {
            s.busy = false;
            return;
        };
        if file.is_some() && s.config.sent.as_deref() == Some(fingerprint.as_str()) {
            s.busy = false;
            s.config.seen = file;
            s.save();
            s.last = Some((Instant::now(), "Up to date".to_owned()));
            return;
        }
        let seq = s.seq;
        self.spawn(async move {
            let result = async {
                let plain = serde_json::to_vec(&bundle)?;
                let sealed = key.seal(&plain)?;
                let written = drive
                    .write_app_file(file.as_ref().map(|f| f.id.as_str()), SYNC_FILE, &sealed)
                    .await?;
                anyhow::Ok((written, fingerprint, parts))
            }
            .await
            .map_err(SyncFailure::of);
            Msg::Devices(DevicesMsg::Pushed { seq, result })
        });
    }

    fn sync_off(&mut self) {
        let s = &mut self.devices.sync;
        if let Some(drive) = s.drive.take() {
            self.rt.spawn(async move { drive.revoke().await });
        }
        s.seq += 1;
        s.config = SyncConfig::default();
        s.found = None;
        s.busy = false;
        s.error = None;
        s.last = None;
        s.next = None;
        s.passphrase.clear();
        let _ = std::fs::remove_file(&s.file);
    }

    /// Every frame: syncing now and then.
    pub(super) fn devices_tick(&mut self) {
        let s = &mut self.devices.sync;
        if s.drive.is_none() && s.config.refresh_token.is_some() && s.signing_in.is_none() {
            self.sync_connect();
        }
        let s = &self.devices.sync;
        if s.on() && !s.busy && s.next.is_none_or(|t| Instant::now() >= t) {
            self.sync_now();
        } else if s.signed_in()
            && s.config.key.is_none()
            && s.found.is_none()
            && !s.busy
            && s.next.is_none_or(|t| Instant::now() >= t)
        {
            self.sync_look();
        }
    }

    pub(super) fn handle_devices_msg(&mut self, msg: DevicesMsg) {
        match msg {
            DevicesMsg::Shown { seq, code, qr } => {
                if seq == self.devices.seq
                    && let Some(p) = &mut self.devices.pairing
                {
                    p.shown = Some((code, qr));
                }
            }
            DevicesMsg::Paired { seq, role, result } => {
                if seq != self.devices.seq {
                    return;
                }
                self.devices.pairing = None;
                self.devices.code.clear();
                let said = match (role, result) {
                    (_, Err(e)) => Err(e),
                    (Role::Send, Ok(done)) => {
                        Ok(format!("Copied this device's accounts to {}", done.peer))
                    }
                    (Role::Get, Ok(done)) => match done.got.map(serde_json::from_value::<Bundle>) {
                        Some(Ok(b)) => Ok(self.took(&done.peer, b)),
                        Some(Err(e)) => Err(format!(
                            "{} sent accounts this version can't read ({e}): update both",
                            done.peer
                        )),
                        None => Err("Nothing came".to_owned()),
                    },
                };
                match &said {
                    Ok(s) => self.set_info(s.clone()),
                    Err(e) => self.set_error(e.clone()),
                }
                self.devices.said = Some(said);
            }
            DevicesMsg::SignInUrl { seq, url } => {
                if let Some(job) = &mut self.devices.sync.signing_in
                    && seq == self.devices.sync.seq
                {
                    job.url = Some(url.clone());
                    self.ctx.open_url(&url);
                }
            }
            DevicesMsg::SignedIn { seq, result } => {
                let s = &mut self.devices.sync;
                if seq != s.seq {
                    return;
                }
                s.signing_in = None;
                match result {
                    Ok(signed) => {
                        s.config.refresh_token = Some(signed.refresh_token);
                        s.config.email = Some(signed.email);
                        s.config.key = None;
                        s.config.seen = None;
                        s.config.sent = None;
                        s.found = None;
                        s.config.parts.clear();
                        s.next = None;
                        s.save();
                        self.sync_connect();
                    }
                    Err(e) if e.contains("cancelled") => {}
                    Err(e) => s.error = Some(e),
                }
            }
            DevicesMsg::Found { seq, result } => {
                let s = &mut self.devices.sync;
                if seq != s.seq {
                    return;
                }
                s.busy = false;
                match result {
                    Ok(found) => s.found = Some(found),
                    Err(e) => s.error = Some(e),
                }
            }
            DevicesMsg::Key { seq, fresh, result } => {
                let s = &mut self.devices.sync;
                if seq != s.seq {
                    return;
                }
                s.busy = false;
                let key = match result {
                    Ok(key) => key,
                    Err(e) => {
                        s.error = Some(e);
                        return;
                    }
                };
                s.config.key = Some(key);
                s.config.sent = None;
                s.config.parts.clear();
                // A new file goes over the old one; else what's there is
                // read first.
                let old = s.found.take().flatten().map(|(f, _)| f);
                s.config.seen = if fresh { old.clone() } else { None };
                s.error = None;
                s.save();
                if fresh {
                    s.busy = true;
                    s.next = Some(Instant::now() + SYNC_EVERY);
                    s.seq += 1;
                    self.sync_push(old);
                } else {
                    self.sync_now();
                }
            }
            DevicesMsg::Pulled { seq, result } => {
                if seq != self.devices.sync.seq {
                    return;
                }
                match result {
                    Ok((file, theirs)) => {
                        if let Some(b) = theirs {
                            let from = b.from.clone();
                            let sync = &mut self.devices.sync;
                            let parts = std::mem::replace(&mut sync.config.parts, b.parts());
                            sync.save();
                            let new = self.take_bundle(b.changed_since(&parts));
                            if !new.is_empty() {
                                self.set_info(format!("Synced from {from}: {}", new.join(", ")));
                            }
                        }
                        self.sync_push(file);
                    }
                    Err(e) => self.sync_failed(e),
                }
            }
            DevicesMsg::Pushed { seq, result } => {
                let s = &mut self.devices.sync;
                if seq != s.seq {
                    return;
                }
                s.busy = false;
                match result {
                    Ok((file, fingerprint, parts)) => {
                        s.config.seen = Some(file);
                        s.config.sent = Some(fingerprint);
                        s.config.parts = parts;
                        s.error = None;
                        s.last = Some((Instant::now(), "Synced".to_owned()));
                        s.save();
                    }
                    Err(e) => self.sync_failed(e),
                }
            }
        }
    }

    fn sync_failed(&mut self, e: SyncFailure) {
        let s = &mut self.devices.sync;
        s.busy = false;
        match e {
            SyncFailure::Passphrase => {
                s.next = None;
                s.config.key = None;
                s.config.seen = None;
                s.found = None;
                s.error = Some(
                    "The sync passphrase was changed on another device: enter the new one"
                        .to_owned(),
                );
                s.save();
            }
            SyncFailure::SignedOut => {
                s.config.refresh_token = None;
                s.drive = None;
                s.error = Some("Google no longer takes this sign-in: sign in again".to_owned());
                s.save();
            }
            SyncFailure::Other(e) => {
                s.error = Some(e);
                s.last = Some((Instant::now(), "Couldn't sync".to_owned()));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bundle_names_whats_in_it() {
        let mut b = Bundle::default();
        assert!(b.is_empty());
        let mut t = crate::tracking::Config::default();
        t.anilist.token = Some("t".into());
        b.tracking = Some(t);
        let mut d = crate::debrid::Config::default();
        d.keys
            .insert(crate::debrid::Provider::RealDebrid, "k".into());
        b.debrid = Some(d);
        assert_eq!(b.names(), ["AniList", "Real-Debrid"]);
    }

    #[test]
    fn a_fingerprint_is_of_the_accounts_not_the_device() {
        let a = Bundle {
            from: "Desk".into(),
            ..Default::default()
        };
        let b = Bundle {
            from: "Phone".into(),
            ..Default::default()
        };
        assert_eq!(a.fingerprint(), b.fingerprint());
        let mut c = b.clone();
        c.usenet = Some(Default::default());
        assert_ne!(a.fingerprint(), c.fingerprint());
    }

    #[test]
    fn only_parts_changed_elsewhere_are_taken() {
        let mut d = crate::debrid::Config::default();
        d.keys
            .insert(crate::debrid::Provider::RealDebrid, "k".into());
        let before = Bundle {
            debrid: Some(d),
            usenet: Some(Default::default()),
            ..Default::default()
        };
        let seen = before.parts();
        // Nothing changed: nothing's taken (an account signed out of here
        // stays signed out).
        let same = before.clone().changed_since(&seen);
        assert!(same.debrid.is_none() && same.usenet.is_none());
        // Another device added a key: the debrid part is taken.
        let mut after = before.clone();
        after
            .debrid
            .as_mut()
            .unwrap()
            .keys
            .insert(crate::debrid::Provider::RealDebrid, "new".into());
        let changed = after.changed_since(&seen);
        assert!(changed.debrid.is_some() && changed.usenet.is_none());
        // Nothing seen yet: all of it.
        assert!(before.changed_since(&BTreeMap::new()).debrid.is_some());
    }

    #[test]
    fn a_device_has_a_name() {
        assert!(!device_name().is_empty());
    }
}
