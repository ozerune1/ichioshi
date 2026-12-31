//! Signing in to AniList and MyAnimeList, and changing your list entries
//! (status, score, episodes watched) from the library: on each series card
//! and each series page. A change goes to every list you're signed in to
//! (`list_changes`).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use super::{App, Msg, Page};
use crate::media::MediaKind;
use crate::tracking::queue::{Kept, Queue};
use crate::tracking::{
    About, Change, Config, Endpoints, Entry, Listing, Service, SignedOut, SiteError, anilist, mal,
};

/// How often the lists are read again (changes made on the sites show up).
const REFRESH: Duration = Duration::from_secs(15 * 60);
/// How soon a list that couldn't be read is tried again.
const LIST_RETRY: Duration = Duration::from_secs(60);

pub(super) struct SignIn {
    pub(super) service: Service,
    seq: u64,
    cancel: Arc<AtomicBool>,
    pub(super) url: Option<String>,
}

pub(super) struct TrackingState {
    pub(super) config: Config,
    file: PathBuf,
    pub(super) endpoints: Endpoints,
    pub(super) anilist: Option<Arc<anilist::Session>>,
    pub(super) mal: Option<Arc<mal::Session>>,
    /// The anime lists: AniList's by AniList ID, MyAnimeList's by its own.
    /// (With the changes on their way made: `queue`.)
    pub(super) lists: HashMap<Service, HashMap<u64, Entry>>,
    /// The manga lists, the same way (MyAnimeList numbers manga apart from
    /// anime: its manga 5 isn't its anime 5).
    pub(super) manga_lists: HashMap<Service, HashMap<u64, Entry>>,
    fetching: HashSet<(Service, MediaKind)>,
    pub(super) fetched: HashMap<(Service, MediaKind), Instant>,
    /// Lists that couldn't be read: when to try again.
    pub(super) retry_at: HashMap<(Service, MediaKind), Instant>,
    /// AniList IDs being looked up for MyAnimeList's, and ones it hasn't got.
    looking_up: HashSet<u64>,
    pub(super) no_mal: HashSet<u64>,
    pub(super) lookup_failed: Option<Instant>,
    /// Changes the sites haven't confirmed yet.
    pub(super) queue: Queue,
    /// Services that asked to be left alone until then.
    pub(super) hold: HashMap<Service, Instant>,
    /// Entries just confirmed: a list asked for before then doesn't have
    /// them yet.
    pub(super) confirmed: Vec<Confirmed>,
    /// Episodes finished in the player, to say when they're on the lists.
    pub(super) finished: BTreeMap<u64, Finished>,
    /// The titles on your AniList lists, as AniList has them.
    pub(super) about: HashMap<(MediaKind, u64), About>,
    pub(super) errors: HashMap<Service, String>,
    pub(super) signing_in: Option<SignIn>,
    seq: u64,
    /// The API clients this build carries (`crate::tracking::built_in`).
    pub(crate) built_in: HashMap<Service, crate::tracking::Client>,
    /// Services whose own-client form is open, though one's built in.
    pub(crate) own_client: HashSet<Service>,
}

/// An entry as a site confirmed it (none: taken off the list).
pub(super) struct Confirmed {
    pub(super) service: Service,
    pub(super) kind: MediaKind,
    pub(super) key: u64,
    pub(super) at: Instant,
    pub(super) entry: Option<Entry>,
}

/// An episode finished in the player: what to say ("Episode 5 watched"),
/// the lists still to hear from, and those updated.
#[derive(Default)]
pub(super) struct Finished {
    pub(super) what: String,
    pub(super) left: HashSet<Service>,
    pub(super) updated: Vec<Service>,
    /// What kept the others from it.
    pub(super) trouble: Vec<String>,
}

pub(super) enum Account {
    AniList(anilist::SignedIn),
    Mal(mal::Tokens, String),
}

pub(super) struct Failure {
    pub(super) message: String,
    /// What went wrong at bottom ("connection aborted").
    pub(super) cause: String,
    pub(super) signed_out: bool,
    /// It may well work later.
    pub(super) passing: bool,
    /// How long the site asks to be left alone.
    pub(super) wait: Option<Duration>,
    /// The site has this instead of what was asked for.
    pub(super) kept: Option<Entry>,
}

impl From<anyhow::Error> for Failure {
    fn from(e: anyhow::Error) -> Self {
        let site = e.downcast_ref::<SiteError>();
        Failure {
            signed_out: e.is::<SignedOut>(),
            message: format!("{e:#}"),
            cause: e.root_cause().to_string(),
            passing: crate::net::dropped(&e) || site.is_some_and(SiteError::passing),
            wait: site.and_then(|s| s.wait),
            kept: e.downcast_ref::<Kept>().map(|k| k.entry.clone()),
        }
    }
}

pub(super) enum TrackingMsg {
    SignInUrl {
        seq: u64,
        url: String,
    },
    SignedIn {
        seq: u64,
        result: Result<Account, String>,
    },
    Listed {
        service: Service,
        kind: MediaKind,
        result: Result<Listing, Failure>,
    },
    /// A change sent: the entry now (none: off the list).
    Saved {
        service: Service,
        kind: MediaKind,
        /// AniList's ID, and the site's.
        id: u64,
        key: u64,
        result: Result<Option<Entry>, Failure>,
    },
    MalIds {
        asked: Vec<u64>,
        result: Result<HashMap<u64, u64>, String>,
    },
}

#[derive(Clone, Debug)]
pub(super) enum TrackingAction {
    SignIn(Service),
    CancelSignIn,
    SignOut(Service),
    Change {
        id: u64,
        change: Change,
    },
    /// Off your lists: asks first.
    AskRemove(u64),
    Remove(u64),
    /// Never added to your lists by watching it, or no longer so.
    KeepOff(u64, bool),
    /// Send what hasn't got through again, now (a title's, or all).
    Retry(Option<u64>),
    /// Forget a title's changes that haven't got through.
    Discard(u64),
    /// Make the other list say what this one does, for a title.
    Copy {
        kind: MediaKind,
        id: u64,
        from: Service,
    },
    /// The same for every title that differs: asks first.
    AskCopyAll(Service),
    CopyAll(Service),
    Refresh,
}

impl TrackingState {
    pub(super) fn load(state_dir: &Path) -> Self {
        let file = state_dir.join("tracking.json");
        Self {
            config: Config::load(&file),
            file,
            endpoints: Endpoints::default(),
            anilist: None,
            mal: None,
            lists: HashMap::new(),
            manga_lists: HashMap::new(),
            fetching: HashSet::new(),
            fetched: HashMap::new(),
            retry_at: HashMap::new(),
            looking_up: HashSet::new(),
            no_mal: HashSet::new(),
            lookup_failed: None,
            queue: Queue::load(state_dir.join("list-changes.json")),
            hold: HashMap::new(),
            confirmed: Vec::new(),
            finished: BTreeMap::new(),
            about: HashMap::new(),
            errors: HashMap::new(),
            signing_in: None,
            seq: 0,
            built_in: [Service::AniList, Service::Mal]
                .into_iter()
                .filter_map(|s| Some((s, crate::tracking::built_in(s)?)))
                .collect(),
            own_client: HashSet::new(),
        }
    }

    /// The API client to sign in (and stay signed in) with: yours, else the
    /// one built in.
    pub(crate) fn client(&self, service: Service) -> Option<crate::tracking::Client> {
        let (id, secret) = match service {
            Service::AniList => (
                &self.config.anilist.client_id,
                &self.config.anilist.client_secret,
            ),
            Service::Mal => (&self.config.mal.client_id, &self.config.mal.client_secret),
        };
        crate::tracking::client(id, secret, self.built_in.get(&service))
    }

    /// Back to the build's own API client: yours forgotten.
    pub(crate) fn use_built_in(&mut self, service: Service) {
        self.own_client.remove(&service);
        let c = &mut self.config;
        match service {
            Service::AniList => (c.anilist.client_id.clear(), c.anilist.client_secret.clear()),
            Service::Mal => (c.mal.client_id.clear(), c.mal.client_secret.clear()),
        };
        self.save();
    }

    /// Signing in is one button: a client's built in, and you haven't given
    /// (or asked to give) your own.
    pub(crate) fn just_sign_in(&self, service: Service) -> bool {
        let own = match service {
            Service::AniList => &self.config.anilist.client_id,
            Service::Mal => &self.config.mal.client_id,
        };
        self.built_in.contains_key(&service)
            && own.trim().is_empty()
            && !self.own_client.contains(&service)
    }

    pub(super) fn save(&self) {
        if let Err(e) = self.config.save(&self.file) {
            tracing::warn!("couldn't save {}: {e:#}", self.file.display());
        }
    }

    /// Signed in to AniList as "jake", with `list` as the list (tests and
    /// screenshots: nothing is fetched).
    #[cfg(test)]
    pub(super) fn pretend_lists(&mut self, list: HashMap<u64, Entry>) {
        self.config.anilist.token = Some("token".into());
        self.config.anilist.user = Some(crate::tracking::anilist::User {
            id: 1,
            name: "jake".into(),
        });
        self.endpoints.anilist_api = "http://127.0.0.1:9".into();
        self.fetched
            .insert((Service::AniList, MediaKind::Anime), Instant::now());
        self.fetched
            .insert((Service::AniList, MediaKind::Manga), Instant::now());
        self.lists.insert(Service::AniList, list);
        self.manga_lists.insert(Service::AniList, HashMap::new());
    }

    /// A kind's lists.
    pub(super) fn lists_of(&self, kind: MediaKind) -> &HashMap<Service, HashMap<u64, Entry>> {
        match kind.lists() {
            MediaKind::Anime => &self.lists,
            _ => &self.manga_lists,
        }
    }

    pub(super) fn lists_of_mut(
        &mut self,
        kind: MediaKind,
    ) -> &mut HashMap<Service, HashMap<u64, Entry>> {
        match kind.lists() {
            MediaKind::Anime => &mut self.lists,
            _ => &mut self.manga_lists,
        }
    }

    /// An entry on a kind's list.
    pub(super) fn entry_of(
        &self,
        kind: MediaKind,
        service: Service,
        anilist_id: u64,
    ) -> Option<&Entry> {
        self.lists_of(kind)
            .get(&service)?
            .get(&self.key(service, anilist_id)?)
    }

    /// [`Self::shown`], for a kind.
    pub(super) fn shown_of(&self, kind: MediaKind, anilist_id: u64) -> Option<&Entry> {
        self.services()
            .into_iter()
            .find_map(|s| self.entry_of(kind, s, anilist_id))
    }

    /// Still working out where it is (a kind's lists loading, or its
    /// MyAnimeList ID being looked up).
    pub(super) fn pending_of(&self, kind: MediaKind, anilist_id: u64) -> bool {
        self.services()
            .iter()
            .any(|s| !self.lists_of(kind).contains_key(s))
            || (self.signed_in(Service::Mal)
                && self.key(Service::Mal, anilist_id).is_none()
                && !self.no_mal.contains(&anilist_id))
    }

    pub(super) fn signed_in(&self, service: Service) -> bool {
        self.config.signed_in(service)
    }

    pub(super) fn any(&self) -> bool {
        !self.services().is_empty()
    }

    /// The services signed in to, AniList first.
    pub(super) fn services(&self) -> Vec<Service> {
        [Service::AniList, Service::Mal]
            .into_iter()
            .filter(|s| self.signed_in(*s))
            .collect()
    }

    /// The ID a service knows an anime by.
    pub(super) fn key(&self, service: Service, anilist_id: u64) -> Option<u64> {
        match service {
            Service::AniList => Some(anilist_id),
            Service::Mal => self.config.mal_ids.get(&anilist_id).copied().or_else(|| {
                // (As your AniList list has it: IDs aren't shared by the
                // sites' kinds, so either.)
                [MediaKind::Anime, MediaKind::Manga]
                    .iter()
                    .find_map(|k| self.about.get(&(*k, anilist_id))?.mal)
            }),
        }
    }

    /// Whose account a service's changes are for.
    pub(super) fn account(&self, service: Service) -> String {
        match service {
            Service::AniList => self.config.anilist.user.as_ref().map(|u| u.name.clone()),
            Service::Mal => self.config.mal.user.clone(),
        }
        .unwrap_or_default()
    }

    /// Changes waiting for another account than the one signed in now are
    /// nobody's to send.
    fn drop_others_changes(&mut self, service: Service) {
        let me = self.account(service);
        let before = self.queue.jobs.len();
        self.queue
            .jobs
            .retain(|j| j.service != service || j.account == me);
        if self.queue.jobs.len() != before {
            self.queue.save();
        }
    }

    /// An anime's entry on a service's list.
    pub(super) fn entry(&self, service: Service, anilist_id: u64) -> Option<&Entry> {
        self.entry_of(MediaKind::Anime, service, anilist_id)
    }

    /// The entry to show: AniList's when you're signed in to it, else
    /// MyAnimeList's.
    pub(super) fn shown(&self, anilist_id: u64) -> Option<&Entry> {
        self.shown_of(MediaKind::Anime, anilist_id)
    }

    /// Another device's sign-in to `service` (in its `from`), in place of
    /// this one's: whether it's new here.
    pub(super) fn take_sign_in(&mut self, service: Service, from: &Config) -> bool {
        use super::devices_ui::same_json as same;
        match service {
            Service::AniList => {
                let theirs = &from.anilist;
                if theirs.token.is_none()
                    || theirs.user.is_none()
                    || same(theirs, &self.config.anilist)
                {
                    return false;
                }
                self.config.anilist = theirs.clone();
                self.anilist = None;
            }
            Service::Mal => {
                let theirs = &from.mal;
                if theirs.tokens.is_none() || same(theirs, &self.config.mal) {
                    return false;
                }
                self.config.mal = theirs.clone();
                self.mal = None;
            }
        }
        self.forget_lists(service);
        self.errors.remove(&service);
        self.drop_others_changes(service);
        self.save();
        true
    }

    /// A service's lists, to be read again (whoever's they were).
    fn forget_lists(&mut self, service: Service) {
        self.lists.remove(&service);
        self.manga_lists.remove(&service);
        self.fetched.retain(|(s, _), _| *s != service);
        self.confirmed.retain(|c| c.service != service);
        for j in &mut self.queue.jobs {
            if j.service == service {
                j.base = None;
                j.sending = 0;
            }
        }
    }

    /// Signed out: by you, or (`forced`) by the site. Then who you were
    /// is kept, and your changes are sent once you've signed in again.
    fn sign_out_locally(&mut self, service: Service, forced: bool) {
        match service {
            Service::AniList => {
                self.config.anilist.token = None;
                if !forced {
                    self.config.anilist.user = None;
                }
                self.anilist = None;
            }
            Service::Mal => {
                self.config.mal.tokens = None;
                if !forced {
                    self.config.mal.user = None;
                }
                self.mal = None;
            }
        }
        self.forget_lists(service);
        self.save();
    }
}

impl App {
    /// Every frame: sessions for the accounts, the lists now and then, and
    /// MyAnimeList IDs for the library's series.
    pub(super) fn tracking_tick(&mut self) {
        let t = &mut self.tracking;
        if t.anilist.is_none()
            && let (Some(token), Some(user)) = (&t.config.anilist.token, &t.config.anilist.user)
        {
            let session = anilist::Session::new(
                self.http.clone(),
                t.endpoints.anilist_api.clone(),
                token.clone(),
                user.id,
            );
            t.anilist = Some(Arc::new(session));
        }
        if t.mal.is_none()
            && let Some(tokens) = &t.config.mal.tokens
        {
            let (client_id, secret) = t.client(Service::Mal).unwrap_or_default();
            let session = mal::Session::new(
                self.http.clone(),
                t.endpoints.clone(),
                client_id,
                secret,
                tokens.clone(),
            );
            t.mal = Some(Arc::new(session));
        }
        if let Some(tokens) = t.mal.as_ref().and_then(|s| s.take_refreshed()) {
            t.config.mal.tokens = Some(tokens);
            t.save();
        }
        // Manga lists once manga have been looked at.
        let kinds: &[MediaKind] = if self.wants_manga_lists() {
            &[MediaKind::Anime, MediaKind::Manga]
        } else {
            &[MediaKind::Anime]
        };
        let t = &self.tracking;
        let due: Vec<(Service, MediaKind)> = t
            .services()
            .into_iter()
            .flat_map(|s| kinds.iter().map(move |k| (s, *k)))
            .filter(|key| {
                !t.fetching.contains(key)
                    && t.fetched.get(key).is_none_or(|at| at.elapsed() > REFRESH)
                    && t.retry_at.get(key).is_none_or(|at| Instant::now() >= *at)
            })
            .collect();
        for (service, kind) in due {
            self.fetch_list(service, kind);
        }
        if self.tracking.signed_in(Service::Mal) {
            self.look_up_mal_ids();
        }
        self.send_list_changes();
    }

    fn fetch_list(&mut self, service: Service, kind: MediaKind) {
        let t = &mut self.tracking;
        t.fetched.insert((service, kind), Instant::now());
        match service {
            Service::AniList => {
                let Some(s) = t.anilist.clone() else { return };
                t.fetching.insert((service, kind));
                self.spawn(async move {
                    let result = s.list(kind).await.map_err(Failure::from);
                    Msg::Tracking(TrackingMsg::Listed {
                        service,
                        kind,
                        result,
                    })
                });
            }
            Service::Mal => {
                let Some(s) = t.mal.clone() else { return };
                t.fetching.insert((service, kind));
                self.spawn(async move {
                    let result = s.list(kind).await.map_err(Failure::from);
                    Msg::Tracking(TrackingMsg::Listed {
                        service,
                        kind,
                        result,
                    })
                });
            }
        }
    }

    fn look_up_mal_ids(&mut self) {
        let t = &self.tracking;
        if !t.looking_up.is_empty()
            || t.lookup_failed
                .is_some_and(|at| at.elapsed() < Duration::from_secs(60))
        {
            return;
        }
        let mut want: Vec<u64> = self.library.series.iter().map(|s| s.anilist_id).collect();
        want.extend(self.manga.library.series.iter().map(|s| s.anilist_id));
        match &self.page {
            Page::Anime(ap) => want.push(ap.anime.anilist_id),
            Page::Manga(mp) => want.push(mp.media.id),
            _ => {}
        }
        // (And what's to go on it.)
        want.extend(t.queue.jobs.iter().map(|j| j.id));
        want.retain(|id| t.key(Service::Mal, *id).is_none() && !t.no_mal.contains(id));
        want.sort_unstable();
        want.dedup();
        if want.is_empty() {
            return;
        }
        self.tracking.looking_up.extend(&want);
        let (http, api) = (
            self.http.clone(),
            self.tracking.endpoints.anilist_api.clone(),
        );
        self.spawn(async move {
            let result = anilist::mal_ids(&http, &api, &want)
                .await
                .map_err(|e| format!("{e:#}"));
            Msg::Tracking(TrackingMsg::MalIds {
                asked: want,
                result,
            })
        });
    }

    pub(super) fn handle_tracking_msg(&mut self, msg: TrackingMsg) {
        match msg {
            TrackingMsg::SignInUrl { seq, url } => {
                if let Some(job) = &mut self.tracking.signing_in
                    && job.seq == seq
                {
                    job.url = Some(url.clone());
                    self.ctx.open_url(&url);
                }
            }
            TrackingMsg::SignedIn { seq, result } => {
                if self
                    .tracking
                    .signing_in
                    .as_ref()
                    .is_none_or(|j| j.seq != seq)
                {
                    return;
                }
                let Some(job) = self.tracking.signing_in.take() else {
                    return;
                };
                let t = &mut self.tracking;
                match result {
                    Ok(Account::AniList(s)) => {
                        let name = s.user.name.clone();
                        t.config.anilist.token = Some(s.token);
                        t.config.anilist.expires_at = s.expires_at;
                        t.config.anilist.user = Some(s.user);
                        t.anilist = None;
                        t.fetched.retain(|(s, _), _| *s != Service::AniList);
                        t.errors.remove(&Service::AniList);
                        t.drop_others_changes(Service::AniList);
                        t.save();
                        self.set_info(format!("Signed in to AniList as {name}"));
                    }
                    Ok(Account::Mal(tokens, name)) => {
                        t.config.mal.tokens = Some(tokens);
                        t.config.mal.user = Some(name.clone());
                        t.mal = None;
                        t.fetched.retain(|(s, _), _| *s != Service::Mal);
                        t.errors.remove(&Service::Mal);
                        t.drop_others_changes(Service::Mal);
                        t.save();
                        self.set_info(format!("Signed in to MyAnimeList as {name}"));
                    }
                    Err(e) if job.cancel.load(Ordering::Relaxed) => {
                        tracing::debug!("sign-in cancelled: {e}")
                    }
                    Err(e) => {
                        self.tracking.errors.insert(job.service, e.clone());
                        self.set_error(format!("{} sign-in: {e}", job.service.name()));
                    }
                }
            }
            TrackingMsg::Listed {
                service,
                kind,
                result,
            } => {
                self.tracking.fetching.remove(&(service, kind));
                match result {
                    Ok(list) => {
                        let asked = self.tracking.fetched.get(&(service, kind)).copied();
                        self.tracking.errors.remove(&service);
                        self.tracking.retry_at.remove(&(service, kind));
                        self.listed(service, kind, list, asked);
                    }
                    Err(f) if f.signed_out => self.tracking_failed(service, f),
                    Err(f) => {
                        // Again in a minute, not at the next refresh: the
                        // connection may have dropped (on a phone, while the
                        // app was in the background).
                        self.tracking.fetched.remove(&(service, kind));
                        self.tracking
                            .retry_at
                            .insert((service, kind), Instant::now() + LIST_RETRY);
                        let message = format!(
                            "Couldn't load your list: {}. Trying again in a minute.",
                            f.cause
                        );
                        self.tracking_failed(service, Failure { message, ..f });
                    }
                }
            }
            TrackingMsg::Saved {
                service,
                kind,
                id,
                key,
                result,
            } => self.list_change_sent(service, kind, id, key, result),
            TrackingMsg::MalIds { asked, result } => {
                let t = &mut self.tracking;
                for id in &asked {
                    t.looking_up.remove(id);
                }
                match result {
                    Ok(found) => {
                        for id in asked {
                            match found.get(&id) {
                                Some(mal) => {
                                    t.config.mal_ids.insert(id, *mal);
                                }
                                None => {
                                    t.no_mal.insert(id);
                                }
                            }
                        }
                        t.save();
                    }
                    Err(e) => {
                        t.lookup_failed = Some(Instant::now());
                        tracing::warn!("looking up MyAnimeList IDs: {e}");
                    }
                }
            }
        }
    }

    pub(super) fn tracking_failed(&mut self, service: Service, f: Failure) {
        if f.signed_out {
            self.tracking.sign_out_locally(service, true);
            self.tracking
                .errors
                .insert(service, "Signed out. Sign in again".into());
            let waiting = self
                .tracking
                .queue
                .jobs
                .iter()
                .filter(|j| j.service == service)
                .count();
            let more = match waiting {
                0 => String::new(),
                1 => ". 1 change to your list is waiting to be sent".to_owned(),
                n => format!(". {n} changes to your list are waiting to be sent"),
            };
            self.set_error(format!(
                "{} signed you out. Sign in again in Settings › Lists{more}",
                service.name()
            ));
        } else {
            // Said once (not again each time it's retried).
            let again = self.tracking.errors.get(&service) == Some(&f.message);
            self.tracking.errors.insert(service, f.message.clone());
            if !again {
                self.set_error(format!("{}: {}", service.name(), f.message));
            }
        }
    }

    pub(super) fn tracking_action(&mut self, action: TrackingAction) {
        match action {
            TrackingAction::SignIn(service) => self.tracking_sign_in(service),
            TrackingAction::CancelSignIn => {
                if let Some(job) = self.tracking.signing_in.take() {
                    job.cancel.store(true, Ordering::Relaxed);
                }
            }
            TrackingAction::SignOut(service) => {
                self.tracking.sign_out_locally(service, false);
                self.tracking.queue.jobs.retain(|j| j.service != service);
                self.tracking.queue.save();
                self.tracking.errors.remove(&service);
                self.set_info(format!("Signed out of {}", service.name()));
            }
            TrackingAction::Change { id, change } => {
                self.change_list_entry(id, change);
            }
            TrackingAction::AskRemove(id) => self.ask_remove_from_lists(id),
            TrackingAction::Remove(id) => {
                self.confirm_delete = None;
                self.change_list_entry(id, Change::Remove);
            }
            TrackingAction::KeepOff(id, off) => self.keep_off_lists(id, off),
            TrackingAction::Retry(id) => self.retry_list_changes(id),
            TrackingAction::Discard(id) => self.discard_list_change(id),
            TrackingAction::Copy { kind, id, from } => self.copy_list_entry(kind, id, from),
            TrackingAction::AskCopyAll(from) => {
                let n = self.copies_from(from).len();
                if n > 0 {
                    self.confirm_delete = Some((
                        super::DeleteTarget::ListCopies(from),
                        super::counted(n, "title"),
                    ));
                }
            }
            TrackingAction::CopyAll(from) => {
                self.confirm_delete = None;
                for (kind, id) in self.copies_from(from) {
                    self.copy_list_entry(kind, id, from);
                }
            }
            TrackingAction::Refresh => {
                self.tracking.fetched.clear();
                self.tracking.retry_at.clear();
            }
        }
    }

    fn tracking_sign_in(&mut self, service: Service) {
        if self.tracking.signing_in.is_some() {
            return;
        }
        let (client_id, secret) = self.tracking.client(service).unwrap_or_default();
        if client_id.is_empty() {
            self.set_error(format!("Paste the {} client ID first", service.name()));
            return;
        }
        if service == Service::AniList && secret.is_empty() {
            self.set_error("Paste the AniList client secret too");
            return;
        }
        self.tracking.save();
        self.tracking.seq += 1;
        let seq = self.tracking.seq;
        let cancel = Arc::new(AtomicBool::new(false));
        self.tracking.signing_in = Some(SignIn {
            service,
            seq,
            cancel: cancel.clone(),
            url: None,
        });
        self.tracking.errors.remove(&service);
        let (tx, ctx, http, ep) = (
            self.tx.clone(),
            self.ctx.clone(),
            self.http.clone(),
            self.tracking.endpoints.clone(),
        );
        self.rt.spawn(async move {
            let (url_tx, url_ctx) = (tx.clone(), ctx.clone());
            let open = move |url: String| {
                let _ = url_tx.send(Msg::Tracking(TrackingMsg::SignInUrl { seq, url }));
                url_ctx.request_repaint();
            };
            let result = match service {
                Service::AniList => {
                    anilist::sign_in(&http, &ep, &client_id, &secret, &cancel, open)
                        .await
                        .map(Account::AniList)
                }
                Service::Mal => mal::sign_in(&http, &ep, &client_id, &secret, &cancel, open)
                    .await
                    .map(|(tokens, name)| Account::Mal(tokens, name)),
            };
            let result = result.map_err(|e| format!("{e:#}"));
            let _ = tx.send(Msg::Tracking(TrackingMsg::SignedIn { seq, result }));
            ctx.request_repaint();
        });
    }

    /// Whether an AniList ID is a manga's (in the manga library, or the
    /// manga page open), else an anime's.
    pub(super) fn kind_of(&self, id: u64) -> MediaKind {
        if self.manga_known(id) {
            MediaKind::Manga
        } else {
            MediaKind::Anime
        }
    }

    /// How many episodes an anime has (a manga: chapters), if known.
    pub(super) fn episode_count(&self, id: u64) -> Option<u32> {
        if self.kind_of(id) == MediaKind::Manga {
            return self.chapter_count(id);
        }
        self.anime_count(id)
    }

    pub(super) fn anime_count(&self, id: u64) -> Option<u32> {
        let shown = match &self.page {
            Page::Anime(ap) if ap.anime.anilist_id == id => ap.anime.episodes,
            _ => None,
        };
        self.details(id)
            .and_then(|d| d.episodes)
            .or_else(|| self.library.find(id).and_then(|s| s.episodes))
            .or(shown)
    }

    /// Episodes watched as your list says (the one `shown`), for what plays
    /// next; none when the anime isn't on a list, or its episodes here are
    /// numbered past the list's count (from the show's start, say), so the
    /// numbers don't match.
    pub(super) fn list_progress(&self, id: u64) -> Option<u32> {
        let progress = self.tracking.shown(id)?.progress;
        let count = self.episode_count(id).filter(|n| *n > 0);
        if let Some(count) = count
            && self.on_disk(id).last().is_some_and(|n| *n > count)
        {
            return None;
        }
        Some(progress)
    }

    /// Whether any of your lists' episodes (or chapters) watched reach `n`.
    pub(super) fn listed_reaches(&self, id: u64, n: u32) -> bool {
        self.tracking
            .services()
            .into_iter()
            .any(|s| self.tracking.entry(s, id).is_some_and(|e| e.progress >= n))
    }

    /// Episode `n` watched, as your lists say (their episodes watched reach
    /// it): its mark ("✓ AniList · MAL") and what that means. None when no
    /// list says so.
    pub(super) fn listed_watched(&self, id: u64, n: u32) -> Option<(String, String)> {
        let lists: Vec<Service> = self
            .tracking
            .services()
            .into_iter()
            .filter(|s| self.tracking.entry(*s, id).is_some_and(|e| e.progress >= n))
            .collect();
        if lists.is_empty() {
            return None;
        }
        let short: Vec<&str> = lists
            .iter()
            .map(|s| match s {
                Service::AniList => "AniList",
                Service::Mal => "MAL",
            })
            .collect();
        let long: Vec<&str> = lists.iter().map(|s| s.name()).collect();
        Some((
            format!("✓ {}", short.join(" · ")),
            if lists.len() == 1 {
                format!("Watched, according to your {} list", long[0])
            } else {
                format!("Watched, according to your {} lists", long.join(" and "))
            },
        ))
    }
}

/// The same entry, as far as each site can say (MyAnimeList's scores are
/// whole numbers).
pub(super) fn same(a: &Entry, b: &Entry) -> bool {
    a.status == b.status
        && a.progress == b.progress
        && (a.score.round() - b.score.round()).abs() < 0.5
}
