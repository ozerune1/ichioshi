//! Changes to your AniList and MyAnimeList lists, from being made to the
//! sites having them: shown at once, sent one after another, tried again
//! when they don't get through, and said when they haven't. Also what the
//! two lists say differently, and taking titles off them.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use super::tracking_ui::{Confirmed, Failure, Finished, TrackingAction, TrackingMsg};
use super::{App, DeleteTarget, Msg, Page, counted};
use crate::media::MediaKind;
use crate::tracking::queue::{Job, Request};
use crate::tracking::{Change, Entry, Listing, Service, Status, day_at, days_text, today};

/// How long after a change is confirmed a list may still come without it.
const LAG: Duration = Duration::from_secs(60);
/// How long a change waits for how many episodes there are.
const COUNT_WAIT: Duration = Duration::from_secs(20);

/// What came of a title's change on a list.
enum Heard {
    Updated,
    /// The list said so already.
    Nothing,
    Failed(String),
}

/// What a list says of a title.
#[derive(Debug)]
pub(super) struct ListLine {
    pub text: String,
    /// A change of yours isn't on it.
    pub missing: bool,
}

/// A title's box about your lists, under its status and score.
#[derive(Debug, Default)]
pub(super) struct ListBox {
    pub lines: Vec<ListLine>,
    /// "Your lists don't match", say.
    pub warning: Option<&'static str>,
    pub note: Option<&'static str>,
    /// To put things right.
    pub fixes: Vec<(String, TrackingAction)>,
    /// Off the lists, or kept off them (or no longer).
    pub remove: Option<(&'static str, TrackingAction)>,
}

/// A title your lists disagree on, or have as unfinished though all of it
/// is watched.
#[derive(Debug)]
pub(super) struct ListCheck {
    pub kind: MediaKind,
    pub id: u64,
    pub title: String,
    pub says: Vec<String>,
    pub fixes: Vec<(String, TrackingAction)>,
    /// The lists it can be copied from to the other.
    pub from: Vec<Service>,
}

/// A change that hasn't been confirmed.
#[derive(Debug)]
pub(super) struct WaitingChange {
    pub id: u64,
    pub title: String,
    /// "MyAnimeList: Completed · 12/12".
    pub change: String,
    /// Why it isn't there yet (or that it's being sent).
    pub why: String,
    pub late: bool,
}

fn other(service: Service) -> Service {
    match service {
        Service::AniList => Service::Mal,
        Service::Mal => Service::AniList,
    }
}

fn names(services: &[Service]) -> String {
    let names: Vec<&str> = services.iter().map(|s| s.name()).collect();
    names.join(" and ")
}

/// "Completed · 12/12".
fn entry_text(e: &Entry, kind: MediaKind, episodes: Option<u32>) -> String {
    let progress = match episodes {
        Some(n) => format!("{}/{n}", e.progress),
        None if kind.is_book() => format!("{} read", e.progress),
        None => format!("{} watched", e.progress),
    };
    format!("{} · {progress}", e.status.label(kind))
}

impl App {
    // ── Making changes ────────────────────────────────────────────────

    /// The lists your changes go to: those signed in to, and those that
    /// signed you out (sent once you've signed in again).
    fn change_services(&self) -> Vec<Service> {
        let c = &self.tracking.config;
        [Service::AniList, Service::Mal]
            .into_iter()
            .filter(|s| {
                c.signed_in(*s)
                    || match s {
                        Service::AniList => c.anilist.user.is_some(),
                        Service::Mal => c.mal.user.is_some(),
                    }
            })
            .collect()
    }

    /// An episode was finished in the player (or a chapter read): put it on
    /// the lists.
    pub(super) fn sync_watched(&mut self, id: u64, episode: u32) {
        self.sync_watched_on(id, episode, &today());
    }

    /// (`day`: the day it was.)
    fn sync_watched_on(&mut self, id: u64, episode: u32, day: &str) {
        if !self.tracking.config.sync_watched {
            return;
        }
        // Numbered past the end (counted from the show's start, say): which
        // episode it is here isn't clear, so leave the lists be.
        if self.episode_count(id).is_some_and(|n| n > 0 && episode > n) {
            return;
        }
        let left = self.change_list_entry_on(id, Change::Watched(episode), day);
        // (Those that signed you out get it later, so nothing's said of
        // them now.)
        let left: HashSet<Service> = (left.into_iter())
            .filter(|s| self.tracking.config.signed_in(*s))
            .collect();
        if left.is_empty() {
            return;
        }
        let what = if self.kind_of(id).is_book() {
            format!("Chapter {episode} read")
        } else {
            format!("Episode {episode} watched")
        };
        self.tracking.finished.insert(
            id,
            Finished {
                what,
                left,
                ..Default::default()
            },
        );
    }

    /// A manga's (or novel's) whole volume was read: put it on the lists.
    pub(super) fn sync_volumes(&mut self, id: u64, volume: u32) {
        if self.tracking.config.sync_watched {
            self.change_list_entry(id, Change::Volumes(volume));
        }
    }

    /// Change an entry on every list (each keeps its other fields): shown
    /// at once, kept until each site has it. The lists it's going to.
    pub(super) fn change_list_entry(&mut self, id: u64, change: Change) -> Vec<Service> {
        self.change_list_entry_on(id, change, &today())
    }

    /// (`day`: the day it's for, which its start or finish date is filled
    /// in with.)
    fn change_list_entry_on(&mut self, id: u64, change: Change, day: &str) -> Vec<Service> {
        // 18+ anime stay off the lists unless that's the setting.
        if !self.may_list(id) {
            return Vec::new();
        }
        // Taken off by hand, it stays off until you put it back by hand.
        let off = &mut self.tracking.config.off_lists;
        if change.by_hand() {
            let changed = match change {
                Change::Remove => off.insert(id),
                _ => off.remove(&id),
            };
            if changed {
                self.tracking.save();
            }
        } else if off.contains(&id) {
            return Vec::new();
        }
        let kind = self.kind_of(id).lists();
        let services: Vec<Service> = self
            .change_services()
            .into_iter()
            .filter(|s| self.queue_change(*s, kind, id, change.clone(), Some(day)))
            .collect();
        self.tracking.queue.save();
        services
    }

    /// Your notes on a title, for these lists: those it's on.
    pub(super) fn change_notes(&mut self, id: u64, on: &[Service], note: Change) {
        if !self.may_list(id) {
            return;
        }
        let kind = self.kind_of(id).lists();
        for service in on {
            if self.tracking.entry_of(kind, *service, id).is_some() {
                self.queue_change(*service, kind, id, note.clone(), None);
            }
        }
        self.tracking.queue.save();
    }

    /// A change for one list, to be sent: whether that list can have it.
    /// (`day`: when it was made, if that's what it's about.)
    fn queue_change(
        &mut self,
        service: Service,
        kind: MediaKind,
        id: u64,
        change: Change,
        day: Option<&str>,
    ) -> bool {
        if service == Service::Mal
            && self.tracking.key(service, id).is_none()
            && self.tracking.no_mal.contains(&id)
        {
            return false;
        }
        let mut job = Job::new(service, kind, id, self.list_title(kind, id));
        job.account = self.tracking.account(service);
        job.episodes = self.list_count(kind, id);
        self.tracking.queue.push(job, change, day);
        self.settle_list_changes();
        self.show_list_change(service, id);
        true
    }

    /// How many episodes (or chapters) a title on your lists has, if known.
    fn list_count(&self, kind: MediaKind, id: u64) -> Option<u32> {
        let count = if kind.is_book() {
            self.chapter_count(id)
        } else {
            self.anime_count(id)
        };
        count
            .or_else(|| self.tracking.about.get(&(kind, id))?.episodes)
            .filter(|n| *n > 0)
    }

    /// A title on your lists, by name.
    fn list_title(&self, kind: MediaKind, id: u64) -> String {
        let page = match &self.page {
            Page::Anime(ap) if ap.anime.anilist_id == id => Some(ap.anime.title.clone()),
            Page::Manga(mp) if mp.media.id == id => Some(mp.media.title().to_owned()),
            _ => None,
        };
        (self.library.find(id).map(|s| s.title().to_owned()))
            .or_else(|| Some(self.manga.library.find(id)?.title().to_owned()))
            .or(page)
            .or_else(|| Some(self.tracking.about.get(&(kind, id))?.title.clone()))
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| "Untitled".to_owned())
    }

    /// Whether a title may be named and changed from pages about your lists
    /// as a whole: 18+ ones only when they're shown, and on your lists.
    fn list_shows(&self, kind: MediaKind, id: u64) -> bool {
        let adult =
            self.is_adult(id) || (self.tracking.about.get(&(kind, id))).is_some_and(|a| a.adult);
        !adult || (self.adult_on() && self.settings.adult_lists)
    }

    // ── Sending them ──────────────────────────────────────────────────

    /// The changes waiting, brought up to date with what's known now: the
    /// site's entry, its ID there, how many episodes there are.
    fn settle_list_changes(&mut self) {
        let mut jobs = std::mem::take(&mut self.tracking.queue.jobs);
        let (mut show, mut gone) = (Vec::new(), Vec::new());
        jobs.retain_mut(|j| {
            let Some(key) = self.tracking.key(j.service, j.id) else {
                // (MyAnimeList hasn't got it.)
                let never = self.tracking.no_mal.contains(&j.id);
                if never {
                    gone.push((j.service, j.id));
                }
                return !never;
            };
            let count = self.list_count(j.kind, j.id).or(j.episodes);
            let mut news = count != j.episodes;
            j.episodes = count;
            if j.base.is_none()
                && let Some(list) = self.tracking.lists_of(j.kind).get(&j.service)
            {
                j.base = Some(list.get(&key).cloned());
                news = true;
            }
            if news {
                show.push((j.service, j.id));
            }
            true
        });
        self.tracking.queue.jobs = jobs;
        for (service, id) in show {
            self.show_list_change(service, id);
        }
        if !gone.is_empty() {
            self.tracking.queue.save();
        }
        for (service, id) in gone {
            self.heard(service, id, Heard::Nothing);
        }
    }

    /// The lists show a title as its changes will have it.
    fn show_list_change(&mut self, service: Service, id: u64) {
        let t = &mut self.tracking;
        let Some(key) = t.key(service, id) else {
            return;
        };
        let Some((kind, Some(entry))) = t.queue.find(service, id).map(|j| (j.kind, j.shown()))
        else {
            return;
        };
        self.put_entry(service, kind, key, entry);
    }

    fn put_entry(&mut self, service: Service, kind: MediaKind, key: u64, entry: Option<Entry>) {
        // (Only on a list that's been read: another would look like all of
        // it.)
        let Some(list) = self.tracking.lists_of_mut(kind).get_mut(&service) else {
            return;
        };
        match entry {
            Some(e) => list.insert(key, e),
            None => list.remove(&key),
        };
    }

    /// How many episodes there are is being asked, and matters to a change
    /// (the last one completes it).
    fn count_coming(&self, j: &Job) -> bool {
        j.episodes.is_none()
            && j.changes.iter().any(|c| {
                matches!(
                    c,
                    Change::Watched(_) | Change::Progress(_) | Change::Status(Status::Completed)
                )
            })
            && self.details(j.id).is_none()
            && !self.tracking.about.contains_key(&(j.kind, j.id))
            && !self.details_refused(j.id)
            && j.since.elapsed() < COUNT_WAIT
    }

    /// Titles whose number of episodes a change is waiting for.
    pub(super) fn counts_wanted(&self) -> Vec<u64> {
        let jobs = &self.tracking.queue.jobs;
        let mut ids: Vec<u64> = (jobs.iter())
            .filter(|j| self.count_coming(j))
            .map(|j| j.id)
            .collect();
        ids.dedup();
        ids
    }

    /// Every frame: the next change for each list, sent.
    pub(super) fn send_list_changes(&mut self) {
        if self.tracking.queue.jobs.is_empty() {
            return;
        }
        self.settle_list_changes();
        for service in self.tracking.services() {
            if let Some(until) = self.tracking.hold.get(&service) {
                if Instant::now() < *until {
                    continue;
                }
                self.tracking.hold.remove(&service);
            }
            while let Some((id, request)) = self
                .tracking
                .queue
                .next(service, |j| j.base.is_some() && !self.count_coming(j))
                .map(|j| (j.id, j.request(j.base.as_ref().and_then(Option::as_ref))))
            {
                let Some(request) = request else {
                    // The list says so already.
                    self.tracking.queue.take(service, id);
                    self.tracking.queue.save();
                    self.heard(service, id, Heard::Nothing);
                    continue;
                };
                self.send_list_change(service, id, request);
                break;
            }
        }
    }

    fn send_list_change(&mut self, service: Service, id: u64, request: Request) {
        let t = &mut self.tracking;
        let Some(key) = t.key(service, id) else {
            return;
        };
        let Some(j) = t.queue.find_mut(service, id) else {
            return;
        };
        let kind = j.kind;
        let (anilist, mal) = (t.anilist.clone(), t.mal.clone());
        if match service {
            Service::AniList => anilist.is_none(),
            Service::Mal => mal.is_none(),
        } {
            return;
        }
        j.sending = j.changes.len();
        self.spawn(async move {
            let result = match (service, request) {
                (Service::AniList, Request::Save(f)) => match &anilist {
                    Some(s) => s.save(kind, key, &f).await.map(Some),
                    None => Ok(None),
                },
                (Service::AniList, Request::Remove) => match &anilist {
                    Some(s) => s.remove(key).await.map(|()| None),
                    None => Ok(None),
                },
                (Service::Mal, Request::Save(f)) => match &mal {
                    Some(s) => s.save(kind, key, &f).await.map(Some),
                    None => Ok(None),
                },
                (Service::Mal, Request::Remove) => match &mal {
                    Some(s) => s.remove(kind, key).await.map(|()| None),
                    None => Ok(None),
                },
            };
            let result = result.map_err(|e| {
                let message = crate::tracking::trouble(service, &e);
                tracing::warn!("changing {} on {}: {e:#}", id, service.name());
                Failure {
                    message,
                    ..Failure::from(e)
                }
            });
            Msg::Tracking(TrackingMsg::Saved {
                service,
                kind,
                id,
                key,
                result,
            })
        });
    }

    /// What a site said to a change.
    pub(super) fn list_change_sent(
        &mut self,
        service: Service,
        kind: MediaKind,
        id: u64,
        key: u64,
        result: Result<Option<Entry>, Failure>,
    ) {
        match result {
            Ok(entry) => {
                self.entry_confirmed(service, kind, key, entry.clone());
                let (mut told, mut done) = (false, false);
                if let Some(j) = self.tracking.queue.find_mut(service, id)
                    && j.is_sending()
                {
                    told = std::mem::take(&mut j.told) | std::mem::take(&mut j.asked);
                    done = j.confirmed(entry);
                }
                if done {
                    self.tracking.queue.take(service, id);
                } else {
                    self.show_list_change(service, id);
                }
                self.site_answers(service);
                self.tracking.queue.save();
                self.heard(service, id, Heard::Updated);
                // (You were told it hadn't got through.)
                let more = (self.tracking.queue.jobs.iter())
                    .any(|j| j.service == service && (j.told || j.asked));
                if told && done && !more {
                    self.set_info(format!("Your {} list is up to date", service.name()));
                }
            }
            Err(f) if f.signed_out => {
                if let Some(j) = self.tracking.queue.find_mut(service, id) {
                    j.sending = 0;
                }
                self.heard(service, id, Heard::Nothing);
                self.tracking_failed(service, f);
            }
            Err(f) => {
                if let Some(wait) = f.wait {
                    self.tracking.hold.insert(service, Instant::now() + wait);
                }
                let kept = f.kept.clone();
                if let Some(e) = kept.clone() {
                    self.entry_confirmed(service, kind, key, Some(e));
                }
                // (Said once for a site that's out of reach, not for each
                // title.)
                let known = (self.tracking.queue.jobs.iter()).any(|j| {
                    j.service == service
                        && j.id != id
                        && j.told
                        && !j.problem.as_ref().is_some_and(|p| p.refused)
                });
                let Some(j) = self.tracking.queue.find_mut(service, id) else {
                    return;
                };
                if let Some(e) = &kept {
                    j.base = Some(Some(e.clone()));
                }
                j.failed(f.message.clone(), f.passing, kept.is_some(), f.wait);
                let refused = j.problem.as_ref().is_some_and(|p| p.refused);
                // (Kept as it was: tried a few times first, which is soon.)
                let slow = j.tries >= 2 || j.since.elapsed() > COUNT_WAIT;
                let tell = refused || kept.is_none() && (j.asked || !j.told && slow);
                let asked = tell && std::mem::take(&mut j.asked);
                j.told |= tell;
                self.show_list_change(service, id);
                self.tracking.queue.save();
                if tell && (refused || asked || !known) {
                    let title = self.shown_title(kind, id);
                    let m = f.message;
                    let text = match (refused, kept.is_some()) {
                        (false, _) => format!(
                            "{m}, so {title} hasn't been updated there. Ichioshi will keep trying"
                        ),
                        (true, true) => format!("{m} for {title}. You can try again on its page"),
                        (true, false) => format!(
                            "{m}. {title} hasn't been updated there. You can try again on its page"
                        ),
                    };
                    self.heard(service, id, Heard::Failed(text));
                }
            }
        }
    }

    /// A site has an entry like this now.
    fn entry_confirmed(
        &mut self,
        service: Service,
        kind: MediaKind,
        key: u64,
        entry: Option<Entry>,
    ) {
        self.put_entry(service, kind, key, entry.clone());
        let kind = kind.lists();
        let confirmed = &mut self.tracking.confirmed;
        confirmed.retain(|c| (c.service, c.kind, c.key) != (service, kind, key));
        confirmed.push(Confirmed {
            service,
            kind,
            key,
            at: Instant::now(),
            entry,
        });
    }

    /// A site can be reached: what it couldn't be sent, it's sent now.
    fn site_answers(&mut self, service: Service) {
        for j in &mut self.tracking.queue.jobs {
            if j.service == service && j.problem.as_ref().is_some_and(|p| !p.refused) {
                j.again_at = None;
            }
        }
    }

    /// A list was read (asked for at `asked`): as it is, but for changes
    /// it's too early for.
    pub(super) fn listed(
        &mut self,
        service: Service,
        kind: MediaKind,
        list: Listing,
        asked: Option<Instant>,
    ) {
        let mut entries = list.entries;
        let t = &mut self.tracking;
        for c in &t.confirmed {
            if (c.service, c.kind) == (service, kind) && asked.is_none_or(|a| c.at + LAG > a) {
                match &c.entry {
                    Some(e) => entries.insert(c.key, e.clone()),
                    None => entries.remove(&c.key),
                };
            }
        }
        t.confirmed.retain(|c| c.at.elapsed() < 10 * LAG);
        if service == Service::AniList {
            t.about.retain(|(k, _), _| *k != kind);
            t.about
                .extend(list.about.into_iter().map(|(id, a)| ((kind, id), a)));
        }
        for j in &mut t.queue.jobs {
            if (j.service, j.kind) == (service, kind) {
                // (Its entry as it is now; read below.)
                j.base = None;
            }
        }
        t.lists_of_mut(kind).insert(service, entries);
        self.site_answers(service);
        self.settle_list_changes();
        self.note_lists_read();
    }

    /// Say what came of an episode finished in the player, once every list
    /// has been heard from; a failure of anything else at once.
    fn heard(&mut self, service: Service, id: u64, heard: Heard) {
        let Some(f) = self.tracking.finished.get_mut(&id) else {
            if let Heard::Failed(text) = heard {
                self.set_error(text);
            }
            return;
        };
        f.left.remove(&service);
        match heard {
            Heard::Updated if !f.updated.contains(&service) => f.updated.push(service),
            Heard::Failed(text) => f.trouble.push(text),
            _ => {}
        }
        if !f.left.is_empty() {
            return;
        }
        let Some(mut f) = self.tracking.finished.remove(&id) else {
            return;
        };
        f.updated.sort();
        let updated = match f.updated.as_slice() {
            [] => f.what,
            s => format!("{}. Updated {}", f.what, names(s)),
        };
        if !f.trouble.is_empty() {
            self.set_error(format!("{updated}. {}", f.trouble.join(". ")));
        } else if !f.updated.is_empty() {
            self.set_info(updated);
        }
    }

    /// Send again now what hasn't got through (a title's, or all).
    pub(super) fn retry_list_changes(&mut self, id: Option<u64>) {
        let t = &mut self.tracking;
        for j in &mut t.queue.jobs {
            if id.is_none_or(|id| j.id == id) && !j.is_sending() {
                j.again();
                j.asked = true;
            }
        }
        t.hold.clear();
        t.retry_at.clear();
        t.lookup_failed = None;
        t.queue.save();
    }

    /// Forget a title's changes that haven't got through: the lists stay as
    /// they are.
    pub(super) fn discard_list_change(&mut self, id: u64) {
        for service in [Service::AniList, Service::Mal] {
            let late = (self.tracking.queue.find(service, id)).is_some_and(Job::late);
            if late && let Some(j) = self.tracking.queue.take(service, id) {
                if let (Some(key), Some(base)) = (self.tracking.key(service, id), j.base) {
                    self.put_entry(service, j.kind, key, base);
                }
                self.tracking.fetched.remove(&(service, j.kind));
            }
        }
        self.tracking.finished.remove(&id);
        self.tracking.queue.save();
    }

    /// How many episodes an anime has became known: if you'd watched the
    /// last one here before, it's finished on your lists.
    pub(super) fn count_known(&mut self, id: u64) {
        let Some(count) = self.anime_count(id).filter(|n| *n > 0) else {
            return;
        };
        let watched = (self.library.find(id))
            .and_then(|s| s.watched.get(&count))
            .filter(|w| w.done)
            .map(|w| day_at(w.at));
        let unfinished = self.tracking.services().into_iter().any(|s| {
            self.tracking.entry(s, id).is_some_and(|e| {
                matches!(e.status, Status::Watching | Status::Rewatching) && e.progress >= count
            })
        });
        if let Some(day) = watched.filter(|_| unfinished) {
            self.sync_watched_on(id, count, &day);
        }
    }

    // ── Off the lists ─────────────────────────────────────────────────

    pub(super) fn ask_remove_from_lists(&mut self, id: u64) {
        let title = self.list_title(self.kind_of(id), id);
        self.confirm_delete = Some((DeleteTarget::Listed(id), title));
    }

    /// The question before a title leaves your lists (or before one list
    /// is copied to the other): its title, what it does, and its button.
    pub(super) fn lists_question(
        &self,
        target: &DeleteTarget,
        name: &str,
    ) -> Option<(String, String, &'static str, TrackingAction)> {
        match target {
            DeleteTarget::Listed(id) => {
                let kind = self.kind_of(*id);
                let on: Vec<Service> = (self.tracking.services().into_iter())
                    .filter(|s| self.tracking.entry_of(kind, *s, *id).is_some())
                    .collect();
                let (progress, doing) = if kind.is_book() {
                    ("chapters read", "Reading")
                } else {
                    ("episodes watched", "Watching")
                };
                let lists = if on.len() > 1 { "lists" } else { "list" };
                Some((
                    format!("Remove {name} from your {lists}?"),
                    format!(
                        "Its status, score and {progress} will be deleted from {}. {doing} it won't \
                         add it again. It stays in your library.",
                        names(&on)
                    ),
                    "Remove",
                    TrackingAction::Remove(*id),
                ))
            }
            DeleteTarget::ListCopies(from) => {
                let to = other(*from).name();
                let from_name = from.name();
                Some((
                    format!("Update {name} on {to}?"),
                    format!(
                        "Their status, progress and score on {to} will be replaced with what's on \
                         {from_name}."
                    ),
                    "Update",
                    TrackingAction::CopyAll(*from),
                ))
            }
            _ => None,
        }
    }

    /// Never put on your lists by watching it, or no longer so.
    pub(super) fn keep_off_lists(&mut self, id: u64, off: bool) {
        let set = &mut self.tracking.config.off_lists;
        if off {
            set.insert(id);
        } else {
            set.remove(&id);
        }
        self.tracking.save();
    }

    // ── What the lists say ────────────────────────────────────────────

    fn shown_title(&self, kind: MediaKind, id: u64) -> String {
        if self.list_shows(kind, id) {
            self.list_title(kind, id)
        } else {
            "an 18+ title".to_owned()
        }
    }

    /// A title's lists, as its page has them.
    pub(super) fn list_box(&self, id: u64) -> ListBox {
        let t = &self.tracking;
        let kind = self.kind_of(id);
        let episodes = self.episode_count(id);
        let mut b = ListBox::default();
        let (mut late, mut waiting) = (false, false);
        let mut entries = Vec::new();
        for service in self.change_services() {
            let name = service.name();
            let job = t.queue.find(service, id);
            waiting |= job.is_some();
            if !t.signed_in(service) {
                if job.is_some() {
                    b.lines.push(ListLine {
                        text: format!("{name}: signed out. Sign in again to update it"),
                        missing: true,
                    });
                }
                continue;
            }
            let entry = t.entry_of(kind, service, id);
            let key = t.key(service, id);
            let read = t.lists_of(kind).contains_key(&service);
            if read && key.is_some() {
                entries.push((service, entry));
            }
            let line = match (entry, key) {
                _ if !read && t.retry_at.contains_key(&(service, kind.lists())) => {
                    "couldn't load your list".to_owned()
                }
                _ if !read => "loading your list…".to_owned(),
                (Some(e), _) => {
                    let progress = match episodes {
                        Some(n) => format!("{}/{n}", e.progress),
                        None if kind.is_book() => format!("{} read", e.progress),
                        None => format!("{} watched", e.progress),
                    };
                    format!(
                        "{} · ★ {} · {progress}",
                        e.status.label(kind),
                        e.score_text()
                    )
                }
                (None, None) if t.no_mal.contains(&id) => "no page for this title".to_owned(),
                (None, None) => "searching…".to_owned(),
                (None, Some(_)) => "not on your list".to_owned(),
            };
            let missing = job.is_some_and(Job::late);
            late |= missing;
            let state = match job {
                None => String::new(),
                Some(_) if !missing => " · saving…".to_owned(),
                Some(j) => match &j.problem {
                    Some(p) => format!(" · not saved: {}", p.message),
                    None => " · not saved yet".to_owned(),
                },
            };
            b.lines.push(ListLine {
                text: format!("{name}: {line}{state}"),
                missing,
            });
        }
        // (Filled in alike on both: said once.)
        let days = entries
            .iter()
            .flat_map(|(_, e)| *e)
            .find_map(|e| days_text(e.started.as_deref(), e.finished.as_deref()));
        b.lines.extend(days.map(|text| ListLine {
            text,
            missing: false,
        }));
        if late {
            b.fixes
                .push(("Try again".into(), TrackingAction::Retry(Some(id))));
            b.fixes
                .push(("Discard the change".into(), TrackingAction::Discard(id)));
        }
        let off = t.config.off_lists.contains(&id);
        if let [(_, x), (_, y)] = entries.as_slice()
            && !waiting
            && !off
        {
            let differ = match (x, y) {
                (Some(a), Some(b)) => !super::tracking_ui::same(a, b),
                (None, None) => false,
                _ => true,
            };
            if differ {
                b.warning = Some("Your lists don't match");
                b.fixes.extend(self.copy_fixes(kind.lists(), id, &entries));
            }
        }
        if off && entries.iter().all(|(_, e)| e.is_none()) {
            b.note = Some(if kind.is_book() {
                "Kept off your lists. Reading it won't add it."
            } else {
                "Kept off your lists. Watching it won't add it."
            });
        }
        b.remove = self.list_removal(id);
        b
    }

    /// Taking a title off your lists; or, on none of them, keeping it off
    /// them (or no longer).
    pub(super) fn list_removal(&self, id: u64) -> Option<(&'static str, TrackingAction)> {
        let t = &self.tracking;
        let kind = self.kind_of(id);
        if t.pending_of(kind, id) {
            return None;
        }
        let on = (t.services().into_iter())
            .filter(|s| t.entry_of(kind, *s, id).is_some())
            .count();
        Some(match on {
            0 if t.config.off_lists.contains(&id) => {
                ("Allow on my lists", TrackingAction::KeepOff(id, false))
            }
            0 => ("Keep off my lists", TrackingAction::KeepOff(id, true)),
            1 => ("Remove from my list", TrackingAction::AskRemove(id)),
            _ => ("Remove from my lists", TrackingAction::AskRemove(id)),
        })
    }

    /// Buttons that make one list say what the other does.
    fn copy_fixes(
        &self,
        kind: MediaKind,
        id: u64,
        entries: &[(Service, Option<&Entry>)],
    ) -> Vec<(String, TrackingAction)> {
        entries
            .iter()
            .filter(|(_, e)| e.is_some())
            .map(|(from, _)| {
                let to = other(*from);
                let there = entries.iter().any(|(s, e)| *s == to && e.is_some());
                let name = to.name();
                let label = if there {
                    format!("Update {name}")
                } else {
                    format!("Add to {name}")
                };
                let from = *from;
                (label, TrackingAction::Copy { kind, id, from })
            })
            .collect()
    }

    /// Make the other list say what `from` does of a title.
    pub(super) fn copy_list_entry(&mut self, kind: MediaKind, id: u64, from: Service) {
        let to = other(from);
        let Some(e) = self.tracking.entry_of(kind, from, id).cloned() else {
            return;
        };
        if !self.tracking.signed_in(to) || !self.list_shows(kind, id) {
            return;
        }
        // (The status last: reaching the last episode changes it.)
        let mut changes = vec![Change::Progress(e.progress)];
        if e.volumes > 0 {
            changes.push(Change::Volumes(e.volumes));
        }
        if e.score > 0.0 {
            changes.push(Change::Score(e.score));
        }
        changes.push(Change::Status(e.status));
        for c in changes {
            self.queue_change(to, kind, id, c, None);
        }
        self.tracking.queue.save();
    }

    /// Titles your two lists say different things of (their status or
    /// progress; scores aren't counted alike), or that only one has; and
    /// anime watched to the end that are still being watched there.
    pub(super) fn list_checks(&self) -> Vec<ListCheck> {
        let t = &self.tracking;
        let mut out = Vec::new();
        for kind in [MediaKind::Anime, MediaKind::Manga] {
            let lists = t.lists_of(kind);
            let mut ids: HashSet<u64> = lists
                .get(&Service::AniList)
                .into_iter()
                .flat_map(|l| l.keys().copied())
                .collect();
            // (MyAnimeList's, for those in the library: the others' AniList
            // IDs aren't known.)
            if kind == MediaKind::Anime {
                ids.extend(self.library.series.iter().map(|s| s.anilist_id));
            } else {
                ids.extend(self.manga.library.series.iter().map(|s| s.anilist_id));
            }
            for id in ids {
                if t.config.off_lists.contains(&id)
                    || [Service::AniList, Service::Mal]
                        .iter()
                        .any(|s| t.queue.find(*s, id).is_some())
                    || !self.list_shows(kind, id)
                {
                    continue;
                }
                let entries: Vec<(Service, Option<&Entry>)> = t
                    .services()
                    .into_iter()
                    .filter(|s| lists.contains_key(s) && t.key(*s, id).is_some())
                    .map(|s| (s, t.entry_of(kind, s, id)))
                    .collect();
                let count = self.list_count(kind, id);
                let differ = match entries.as_slice() {
                    [(_, Some(a)), (_, Some(b))] => {
                        a.status != b.status
                            || a.status != Status::Completed && a.progress != b.progress
                    }
                    [(_, a), (_, b)] => a.is_some() != b.is_some(),
                    _ => false,
                };
                // All of it watched, and the lists agree it's unfinished.
                let finished = kind == MediaKind::Anime
                    && !differ
                    && entries.iter().any(|(_, e)| {
                        e.is_some_and(|e| {
                            e.status == Status::Watching && count.is_some_and(|n| e.progress >= n)
                        })
                    });
                if !differ && !finished {
                    continue;
                }
                let says = entries
                    .iter()
                    .map(|(s, e)| {
                        let text = e.map_or("not on your list".to_owned(), |e| {
                            entry_text(e, kind, count)
                        });
                        format!("{}: {text}", s.name())
                    })
                    .collect();
                let (fixes, from) = if differ {
                    let from = (entries.iter())
                        .filter(|(_, e)| e.is_some())
                        .map(|(s, _)| *s)
                        .collect();
                    (self.copy_fixes(kind, id, &entries), from)
                } else {
                    let change = Change::Status(Status::Completed);
                    let done = TrackingAction::Change { id, change };
                    (vec![("Mark completed".to_owned(), done)], Vec::new())
                };
                out.push(ListCheck {
                    kind,
                    id,
                    title: self.list_title(kind, id),
                    says,
                    fixes,
                    from,
                });
            }
        }
        out.sort_by_cached_key(|c| (c.title.to_lowercase(), c.id));
        out
    }

    /// The titles `from` could bring the other list up to date with.
    pub(super) fn copies_from(&self, from: Service) -> Vec<(MediaKind, u64)> {
        self.list_checks()
            .into_iter()
            .filter(|c| c.from.contains(&from))
            .map(|c| (c.kind, c.id))
            .collect()
    }

    /// The changes no site has confirmed yet, oldest first.
    pub(super) fn waiting_changes(&self) -> Vec<WaitingChange> {
        (self.tracking.queue.jobs.iter())
            .map(|j| {
                let change = match j.after(j.base.as_ref().and_then(Option::as_ref)) {
                    None if j.changes.contains(&Change::Remove) => {
                        "remove from your list".to_owned()
                    }
                    _ if j.changes.iter().all(|c| matches!(c, Change::Notes(_))) => {
                        "your notes".to_owned()
                    }
                    None => "not on your list".to_owned(),
                    Some(e) => entry_text(&e, j.kind, j.episodes),
                };
                let why = if !self.tracking.signed_in(j.service) {
                    format!("Sign in to {} again to send it", j.service.name())
                } else if !j.late() {
                    "Saving…".to_owned()
                } else {
                    match (&j.problem, self.tracking.errors.get(&j.service)) {
                        (Some(p), _) => p.message.clone(),
                        (None, Some(e)) => e.clone(),
                        (None, None) => "Not sent yet".to_owned(),
                    }
                };
                WaitingChange {
                    id: j.id,
                    title: self.shown_title(j.kind, j.id),
                    change: format!("{}: {change}", j.service.name()),
                    why,
                    late: j.late(),
                }
            })
            .collect()
    }

    /// Changes that haven't got through, in a line for the library's page;
    /// none when there aren't any.
    pub(super) fn list_trouble(&self) -> Option<String> {
        let late: Vec<&Job> = (self.tracking.queue.jobs.iter())
            .filter(|j| j.late())
            .collect();
        let first = late.first()?;
        let mut services: Vec<Service> = late.iter().map(|j| j.service).collect();
        services.sort();
        services.dedup();
        let titles: HashSet<u64> = late.iter().map(|j| j.id).collect();
        let mut text = match titles.len() {
            1 => format!(
                "{} isn't up to date on {}",
                capital(&self.shown_title(first.kind, first.id)),
                names(&services)
            ),
            n => format!(
                "{} aren't up to date on {}",
                counted(n, "title"),
                names(&services)
            ),
        };
        if let Some(s) = services.iter().find(|s| !self.tracking.signed_in(**s)) {
            text += &format!(". Sign in to {} again to update it", s.name());
        } else if let Some(p) = late.iter().find_map(|j| j.problem.as_ref()) {
            text += &format!(". {}", p.message);
        }
        Some(text)
    }
}

/// The two lists' differences: how many, and what they're about.
pub(super) fn checks_title(n: usize) -> String {
    match n {
        1 => "1 title to check on your lists".to_owned(),
        n => format!("{n} titles to check on your lists"),
    }
}

pub(super) const CHECKS_NOTE: &str =
    "These are different on AniList and MyAnimeList, or watched to the end but not completed.";

/// Buttons that bring one list up to date with the other, for every title
/// that differs.
pub(super) fn copy_all(checks: &[ListCheck]) -> Vec<(String, TrackingAction)> {
    [Service::AniList, Service::Mal]
        .into_iter()
        .filter_map(|from| {
            let n = checks.iter().filter(|c| c.from.contains(&from)).count();
            (n > 1).then(|| {
                (
                    format!(
                        "Update {} to match {} ({n})",
                        other(from).name(),
                        from.name()
                    ),
                    TrackingAction::AskCopyAll(from),
                )
            })
        })
        .collect()
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map(|f| f.to_uppercase().chain(c).collect())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::notes_ui::{NoteAction, NoteOf};
    use crate::tracking::pretend::{self, Shared, Sites};

    const LAMP: pretend::Title = (1, 11, "Lamp Street", 12);
    const TIDE: pretend::Title = (2, 22, "Night Tide", 24);

    struct World {
        // (The app's threads go before the folder does.)
        app: App,
        sites: Shared,
        server: String,
        rt: tokio::runtime::Runtime,
        dir: tempfile::TempDir,
        _offline: pretend::Offline,
    }

    fn open(rt: &tokio::runtime::Runtime, dir: &tempfile::TempDir, server: &str) -> App {
        let mut app = App::create(
            rt.handle().clone(),
            dir.path().join("state"),
            crate::app::Waker::new(|| {}, |_| {}),
        );
        app.tracking.endpoints = pretend::signed_in(server).1;
        app
    }

    /// Signed in to both sites, "Lamp Street" and "Night Tide" in the
    /// library, and on the lists as `sites` says.
    fn world(sites: Sites) -> World {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let sites = Shared::new(std::sync::Mutex::new(sites));
        let server = rt.block_on(pretend::serve(sites.clone()));
        let _offline = pretend::offline(&server);
        let mut app = open(&rt, &dir, &server);
        app.tracking.config = pretend::signed_in(&server).0;
        app.tracking.save();
        app.settings.library_dir = dir.path().join("Anime");
        let root = app.library_dir();
        for (id, _, title, episodes) in [LAMP, TIDE] {
            let new = crate::library::NewSeries {
                anilist_id: id,
                english: Some(title.into()),
                episodes: Some(episodes),
                ..Default::default()
            };
            app.library.add(&new, &root);
        }
        app.library.save_or_warn();
        World {
            app,
            sites,
            server,
            rt,
            dir,
            _offline,
        }
    }

    fn sites() -> Sites {
        Sites {
            titles: vec![LAMP, TIDE],
            anilist: [(1, ("CURRENT".into(), 10, 8.0))].into(),
            mal: [(11, ("watching".into(), 10, 8))].into(),
            ..Default::default()
        }
    }

    impl World {
        /// Until `done`, what's to be sent again sent without the wait.
        fn until(&mut self, what: &str, done: impl Fn(&App) -> bool) {
            let start = Instant::now();
            loop {
                for j in &mut self.app.tracking.queue.jobs {
                    j.again_at = None;
                }
                self.app.tracking.hold.clear();
                self.app.duties();
                // (Where a torrent engine can't start, that's said too.)
                let other = |s: &mut crate::app::Status| s.text.starts_with("Torrent engine");
                self.app.status.take_if(other);
                if done(&self.app) {
                    return;
                }
                assert!(
                    start.elapsed() < Duration::from_secs(20),
                    "waiting for {what}: {:?}, {:?}",
                    self.app.tracking.queue.jobs,
                    self.sites.lock().unwrap().changes
                );
                std::thread::sleep(Duration::from_millis(4));
            }
        }

        fn lists(&mut self) {
            self.until("both lists", |a| a.tracking.lists.len() == 2);
        }

        fn sent(&mut self) {
            self.until("everything to be saved", |a| {
                a.tracking.queue.jobs.is_empty()
            });
        }

        fn changes(&self) -> Vec<String> {
            self.sites.lock().unwrap().changes.clone()
        }

        fn said(&self) -> (String, bool) {
            (self.app.status.as_ref()).map_or_else(Default::default, |s| (s.text.clone(), s.error))
        }

        fn status(&self, service: Service, id: u64) -> Option<Status> {
            self.app.tracking.entry(service, id).map(|e| e.status)
        }
    }

    /// MyAnimeList is down while a show's marked completed: it's said, it's
    /// kept over the app closing, and it gets there in the end.
    #[test]
    fn a_change_is_kept_until_the_site_has_it() {
        let mut w = world(sites());
        w.lists();
        w.sites.lock().unwrap().mal_down = Some(504);
        w.app
            .change_list_entry(1, Change::Status(Status::Completed));
        assert_eq!(
            w.status(Service::Mal, 1),
            Some(Status::Completed),
            "at once"
        );
        let file = w.dir.path().join("state").join("list-changes.json");
        assert!(file.exists(), "kept before it's sent");
        w.until("being told", |a| a.status.as_ref().is_some_and(|s| s.error));
        assert_eq!(
            w.said().0,
            "MyAnimeList is having trouble (HTTP 504), so Lamp Street hasn't been updated there. \
             Ichioshi will keep trying"
        );
        assert_eq!(
            w.app.list_trouble().as_deref(),
            Some(
                "Lamp Street isn't up to date on MyAnimeList. MyAnimeList is having trouble \
                 (HTTP 504)"
            )
        );
        let b = w.app.list_box(1);
        assert_eq!(b.lines[0].text, "AniList: Completed · ★ 8 · 12/12");
        assert!(b.lines[1].missing && b.lines[1].text.contains("not saved: MyAnimeList is having"));
        assert_eq!(b.fixes[0].0, "Try again");
        // Closed, and opened again with the site back.
        w.app = open(&w.rt, &w.dir, &w.server);
        w.sites.lock().unwrap().mal_down = None;
        w.until("its list", |a| a.tracking.lists.len() == 2);
        assert_eq!(
            w.status(Service::Mal, 1),
            Some(Status::Completed),
            "shown as you set it"
        );
        w.sent();
        assert_eq!(
            w.sites.lock().unwrap().mal[&11],
            ("completed".into(), 12, 8)
        );
        assert!(!file.exists() && w.app.list_trouble().is_none());
        let changes = w.changes();
        assert_eq!(
            changes.iter().filter(|c| c.starts_with("anilist")).count(),
            1,
            "AniList had it: {changes:?}"
        );
        assert_eq!(
            changes.last().unwrap(),
            &format!(
                "mal 11 finish_date={} is_rewatching=false num_watched_episodes=12 \
                 status=completed",
                today()
            )
        );
    }

    /// Changes made one after another arrive in that order, each list
    /// ending as you left it.
    #[test]
    fn quick_changes_arrive_in_order() {
        let mut w = world(sites());
        w.lists();
        for c in [
            Change::Progress(11),
            Change::Status(Status::Paused),
            Change::Status(Status::Watching),
        ] {
            w.app.change_list_entry(1, c);
            w.app.duties();
        }
        w.app
            .change_list_entry(1, Change::Status(Status::Completed));
        w.app.change_list_entry(1, Change::Score(9.0));
        w.sent();
        let s = w.sites.lock().unwrap();
        assert_eq!(s.mal[&11], ("completed".into(), 12, 9));
        assert_eq!(s.anilist[&1], ("COMPLETED".into(), 12, 9.0));
    }

    /// The last episode finished before the lists were even read: it's on
    /// both once they are, and only then does it say so.
    #[test]
    fn a_finished_episode_waits_for_the_lists() {
        let mut w = world(sites());
        w.app.sync_watched(1, 12);
        assert!(w.app.status.is_none(), "not said before it's so");
        w.sent();
        assert_eq!(
            w.said(),
            (
                "Episode 12 watched. Updated AniList and MyAnimeList".into(),
                false
            )
        );
        assert_eq!(
            w.sites.lock().unwrap().mal[&11],
            ("completed".into(), 12, 8)
        );
        // An earlier one again: nothing to change, nothing to say.
        w.app.status = None;
        let before = w.changes().len();
        w.app.sync_watched(1, 3);
        w.sent();
        assert_eq!((w.changes().len(), w.app.status.is_none()), (before, true));
        // One list has it, the other doesn't: both said together.
        w.sites.lock().unwrap().mal_down = Some(500);
        w.app.sync_watched(2, 1);
        w.until("being told", |a| a.status.is_some());
        assert_eq!(
            w.said(),
            (
                "Episode 1 watched. Updated AniList. MyAnimeList is having trouble (HTTP 500), so \
                 Night Tide hasn't been updated there. Ichioshi will keep trying"
                    .into(),
                true
            )
        );
        w.sites.lock().unwrap().mal_down = None;
        w.sent();
        assert_eq!(
            w.said(),
            ("Your MyAnimeList list is up to date".into(), false)
        );
    }

    /// The first episode and the last, finished in the player, are the
    /// title's start and finish dates on both lists, and its page says them;
    /// those a list has stay as they are.
    #[test]
    fn start_and_finish_dates_are_filled_in() {
        let mut s = sites();
        // (Night Tide was started years ago, as MyAnimeList has it.)
        s.mal.insert(22, ("plan_to_watch".into(), 0, 0));
        s.days
            .insert(("mal", 22), ("2020-05-01".into(), Default::default()));
        let mut w = world(s);
        w.lists();
        let day = today();
        let said = |w: &World, id| (w.app.list_box(id).lines.last()).map(|l| l.text.clone());
        w.app.sync_watched(2, 1);
        w.sent();
        let on = |w: &World, service| {
            let e = w.app.tracking.entry(service, 2).unwrap();
            (e.started.clone(), e.finished.clone())
        };
        assert_eq!(on(&w, Service::AniList), (Some(day.clone()), None));
        assert_eq!(on(&w, Service::Mal), (Some("2020-05-01".into()), None));
        assert_eq!(said(&w, 2), days_text(Some(&day), None));
        // (The last two with MyAnimeList out of reach, and the app closed
        // before it's back.)
        w.app.sync_watched(2, 23);
        w.sent();
        w.sites.lock().unwrap().mal_down = Some(500);
        w.app.sync_watched(2, 24);
        w.until("AniList", |a| a.tracking.queue.jobs.len() == 1);
        w.app = open(&w.rt, &w.dir, &w.server);
        w.sites.lock().unwrap().mal_down = None;
        w.lists();
        w.sent();
        assert_eq!(
            on(&w, Service::AniList),
            (Some(day.clone()), Some(day.clone()))
        );
        assert_eq!(
            on(&w, Service::Mal),
            (Some("2020-05-01".into()), Some(day.clone()))
        );
        assert_eq!(said(&w, 2), days_text(Some(&day), Some(&day)));
        // One under way before: no start date made up for it.
        w.app.sync_watched(1, 11);
        w.sent();
        let e = w.app.tracking.entry(Service::Mal, 1).unwrap();
        assert_eq!((e.progress, &e.started, &e.finished), (11, &None, &None));
    }

    /// A note goes to every list the title's on, and nothing else changes;
    /// lists with different ones have theirs shown and changed apart; and
    /// one that changed on its site meanwhile is shown before it's replaced.
    #[test]
    fn notes_go_to_your_lists() {
        let mut w = world(sites());
        w.lists();
        let of = NoteOf::Listed(1);
        let boxes = |w: &World| {
            (w.app.note_boxes(of).into_iter())
                .map(|b| (b.title, b.text, b.on))
                .collect::<Vec<_>>()
        };
        let both = vec![Service::AniList, Service::Mal];
        let yours = |text: &str, on: &[Service]| {
            vec![("Your notes".to_owned(), text.to_owned(), on.to_vec())]
        };
        assert_eq!(boxes(&w), yours("", &both));
        assert!(
            w.app.note_boxes(NoteOf::Listed(2)).is_empty(),
            "on no list: nowhere to keep one"
        );
        let on_site = |w: &World, site: &'static str, id: u64| {
            (w.sites.lock().unwrap().notes.get(&(site, id))).cloned()
        };
        let write = |w: &mut World, on: &[Service], text: &str| {
            w.app.note_action(NoteAction::Edit(of, on.to_vec()));
            w.app.note.as_mut().unwrap().text = text.to_owned();
            w.app.note_action(NoteAction::Save);
        };
        write(&mut w, &both, "The bridge!\nAnd the lamps.\n");
        assert!(w.app.note.is_none(), "done with");
        let text = "The bridge!\nAnd the lamps.";
        assert_eq!(boxes(&w), yours(text, &both), "at once");
        w.sent();
        assert_eq!(on_site(&w, "anilist", 1).as_deref(), Some(text));
        assert_eq!(on_site(&w, "mal", 11).as_deref(), Some(text));
        {
            let s = w.sites.lock().unwrap();
            assert_eq!((&s.mal[&11].0, s.mal[&11].1), (&"watching".to_owned(), 10));
        }
        // Another change leaves it.
        w.app.change_list_entry(1, Change::Score(9.0));
        w.sent();
        assert_eq!(boxes(&w), yours(text, &both));

        // Opened, and changed on MyAnimeList's site since: its own is shown
        // once it's read, and both are as they were.
        w.app.note_action(NoteAction::Edit(of, both.clone()));
        w.app.note.as_mut().unwrap().text = "The ending".into();
        let listed = |w: &mut World, notes: &str| {
            let mut entries = w.app.tracking.lists[&Service::Mal].clone();
            entries.get_mut(&11).unwrap().notes = notes.to_owned();
            let list = Listing {
                entries,
                ..Default::default()
            };
            let later = Instant::now() + LAG + LAG;
            w.app
                .listed(Service::Mal, MediaKind::Anime, list, Some(later));
        };
        listed(&mut w, "The tower");
        w.app.note_action(NoteAction::Save);
        let n = w.app.note.as_ref().expect("still being written");
        let now = n.changed.as_deref().unwrap();
        assert!(now.contains("AniList: The bridge!") && now.contains("MyAnimeList: The tower"));
        assert_eq!(n.text, "The ending");
        assert!(w.app.tracking.queue.jobs.is_empty());
        w.app.note_action(NoteAction::Cancel);

        // They differ: each its own.
        let apart = boxes(&w);
        assert_eq!(
            apart[0],
            (
                "Your notes on AniList".into(),
                text.into(),
                vec![Service::AniList]
            )
        );
        assert_eq!(
            apart[1],
            (
                "Your notes on MyAnimeList".into(),
                "The tower".into(),
                vec![Service::Mal]
            )
        );
        w.sites.lock().unwrap().changes.clear();
        write(&mut w, &[Service::Mal], text);
        w.sent();
        assert_eq!(boxes(&w), yours(text, &both), "the same again");
        assert!(w.changes().iter().all(|c| c.starts_with("mal")));

        // Opened and not touched: as the site has it once it's read.
        w.app.note_action(NoteAction::Edit(of, vec![Service::Mal]));
        listed(&mut w, "The stairs");
        assert_eq!(w.app.note.as_ref().unwrap().text, "The stairs");
        // Nothing changed: nothing sent.
        w.sites.lock().unwrap().changes.clear();
        w.app.note_action(NoteAction::Save);
        assert!(w.app.note.is_none() && w.app.tracking.queue.jobs.is_empty());
    }

    /// MyAnimeList says yes but doesn't do it: noticed, said, and left to
    /// you after a few tries.
    #[test]
    fn a_change_the_site_ignores_is_noticed() {
        let mut w = world(sites());
        w.lists();
        w.sites.lock().unwrap().mal_wont_complete = true;
        w.app
            .change_list_entry(1, Change::Status(Status::Completed));
        w.until("giving up", |a| {
            (a.tracking.queue.find(Service::Mal, 1))
                .is_some_and(|j| j.problem.as_ref().is_some_and(|p| p.refused))
        });
        assert_eq!(
            w.said().0,
            "MyAnimeList still says Watching for Lamp Street. You can try again on its page"
        );
        let tries = w.changes().iter().filter(|c| c.starts_with("mal")).count();
        assert_eq!(tries, 3);
        // Left alone until you say so.
        for _ in 0..20 {
            w.app.duties();
        }
        assert_eq!(
            w.changes().iter().filter(|c| c.starts_with("mal")).count(),
            3
        );
        w.sites.lock().unwrap().mal_wont_complete = false;
        w.app.retry_list_changes(Some(1));
        w.sent();
        assert_eq!(w.said().0, "Your MyAnimeList list is up to date");
        assert_eq!(w.sites.lock().unwrap().mal[&11].0, "completed");

        // Or forgotten: the list as it is.
        w.sites.lock().unwrap().mal_down = Some(400);
        w.app.change_list_entry(1, Change::Status(Status::Dropped));
        w.until("being refused", |a| {
            (a.tracking.queue.jobs.iter()).any(|j| j.problem.is_some())
                && a.tracking.queue.jobs.len() == 1
        });
        assert_eq!(w.status(Service::Mal, 1), Some(Status::Dropped));
        w.app.discard_list_change(1);
        assert_eq!(w.status(Service::Mal, 1), Some(Status::Completed));
        assert!(w.app.tracking.queue.jobs.is_empty());
    }

    /// A list asked for before a change, coming after it, doesn't bring the
    /// old entry back; one read while a change waits shows the change.
    #[test]
    fn an_older_list_doesnt_undo_a_change() {
        let mut w = world(sites());
        w.lists();
        let asked = Instant::now();
        let old = w.app.tracking.lists[&Service::Mal].clone();
        w.app
            .change_list_entry(1, Change::Status(Status::Completed));
        let list = |entries| Listing {
            entries,
            ..Default::default()
        };
        w.app.listed(
            Service::Mal,
            MediaKind::Anime,
            list(old.clone()),
            Some(asked),
        );
        assert_eq!(w.status(Service::Mal, 1), Some(Status::Completed));
        w.sent();
        w.app.listed(
            Service::Mal,
            MediaKind::Anime,
            list(old.clone()),
            Some(asked),
        );
        assert_eq!(w.status(Service::Mal, 1), Some(Status::Completed));
        // Changed on the site since: as the site has it.
        let later = Instant::now() + LAG + LAG;
        w.app
            .listed(Service::Mal, MediaKind::Anime, list(old), Some(later));
        assert_eq!(w.status(Service::Mal, 1), Some(Status::Watching));
    }

    /// Off the lists: from both, and watching it doesn't put it back until
    /// you do.
    #[test]
    fn takes_titles_off_the_lists() {
        let mut w = world(sites());
        w.lists();
        let b = w.app.list_box(1);
        assert_eq!(b.remove.as_ref().unwrap().0, "Remove from my lists");
        w.app.tracking_action(b.remove.unwrap().1);
        let (target, name) = w.app.confirm_delete.clone().expect("asked first");
        let (title, note, label, yes) = w.app.lists_question(&target, &name).unwrap();
        assert_eq!(title, "Remove Lamp Street from your lists?");
        assert!(note.contains("deleted from AniList and MyAnimeList"));
        assert_eq!(label, "Remove");
        w.app.tracking_action(yes);
        assert!(w.app.confirm_delete.is_none());
        assert_eq!(w.status(Service::AniList, 1), None, "gone at once");
        w.sent();
        {
            let s = w.sites.lock().unwrap();
            assert!(s.anilist.is_empty() && s.mal.is_empty());
        }
        assert!(w.app.library.find(1).is_some(), "still in the library");
        w.app.sync_watched(1, 11);
        assert!(w.app.tracking.queue.jobs.is_empty(), "kept off");
        let b = w.app.list_box(1);
        assert_eq!(
            b.note,
            Some("Kept off your lists. Watching it won't add it.")
        );
        assert_eq!(b.remove.unwrap().0, "Allow on my lists");
        assert!(w.app.list_checks().is_empty());
        // (Kept off after the app's closed, too.)
        w.app = open(&w.rt, &w.dir, &w.server);
        w.lists();
        assert!(w.app.tracking.config.off_lists.contains(&1));
        w.app.change_list_entry(1, Change::Status(Status::Planning));
        w.sent();
        assert_eq!(
            w.sites.lock().unwrap().mal[&11],
            ("plan_to_watch".into(), 0, 0)
        );
        assert!(w.app.tracking.config.off_lists.is_empty());

        // One that's on no list: kept off them before it's ever added.
        assert_eq!(w.app.list_box(2).remove.unwrap().0, "Keep off my lists");
        w.app.keep_off_lists(2, true);
        w.app.sync_watched(2, 1);
        assert!(w.app.tracking.queue.jobs.is_empty());
        w.app.keep_off_lists(2, false);
        w.app.sync_watched(2, 1);
        w.sent();
        assert_eq!(w.sites.lock().unwrap().mal[&22], ("watching".into(), 1, 0));
    }

    /// What was lost before is found by comparing the lists, and put right
    /// from the one that has it.
    #[test]
    fn finds_and_fixes_what_the_lists_disagree_on() {
        let mut s = sites();
        s.anilist = [
            (1, ("COMPLETED".into(), 12, 8.5)),
            (2, ("CURRENT".into(), 24, 0.0)),
        ]
        .into();
        let mut w = world(s);
        w.lists();
        let checks = w.app.list_checks();
        assert_eq!(checks.len(), 2, "{checks:?}");
        assert_eq!(checks[0].title, "Lamp Street");
        assert_eq!(
            checks[0].says,
            [
                "AniList: Completed · 12/12",
                "MyAnimeList: Watching · 10/12"
            ]
        );
        let labels = |c: &ListCheck| c.fixes.iter().map(|f| f.0.clone()).collect::<Vec<_>>();
        assert_eq!(labels(&checks[0]), ["Update MyAnimeList", "Update AniList"]);
        assert_eq!(labels(&checks[1]), ["Add to MyAnimeList"]);
        assert_eq!(
            w.app.list_box(1).warning,
            Some("Your lists don't match"),
            "on its page too"
        );
        // All at once, after asking.
        let all = copy_all(&checks);
        assert_eq!(all.len(), 1, "AniList's two; MyAnimeList's one");
        assert_eq!(all[0].0, "Update MyAnimeList to match AniList (2)");
        w.app.tracking_action(all[0].1.clone());
        let (target, name) = w.app.confirm_delete.clone().expect("asked first");
        let (title, _, _, yes) = w.app.lists_question(&target, &name).unwrap();
        assert_eq!(title, "Update 2 titles on MyAnimeList?");
        w.app.tracking_action(yes);
        w.sent();
        {
            let s = w.sites.lock().unwrap();
            assert_eq!(s.mal[&11], ("completed".into(), 12, 9));
            assert_eq!(s.mal[&22], ("watching".into(), 24, 0), "as AniList has it");
            assert!(s.changes.iter().all(|c| c.starts_with("mal")));
        }
        // They agree now; but all of one is watched, and it isn't finished.
        let checks = w.app.list_checks();
        assert_eq!(checks.len(), 1, "{checks:?}");
        assert_eq!(labels(&checks[0]), ["Mark completed"]);
        w.app.tracking_action(checks[0].fixes[0].1.clone());
        w.sent();
        assert!(w.app.list_checks().is_empty());
        let s = w.sites.lock().unwrap();
        assert_eq!(s.mal[&22].0, "completed");
        assert_eq!(s.anilist[&2].0, "COMPLETED");
    }

    /// Signed out by the site: changes wait for you to sign in again, to
    /// the same account.
    #[test]
    fn changes_wait_for_signing_in_again() {
        let mut w = world(sites());
        w.lists();
        let tokens = w.app.tracking.config.mal.tokens.clone();
        w.app.tracking_failed(
            Service::Mal,
            Failure::from(anyhow::Error::from(crate::tracking::SignedOut)),
        );
        assert!(!w.app.tracking.signed_in(Service::Mal));
        w.app
            .change_list_entry(1, Change::Status(Status::Completed));
        w.until("AniList", |a| a.tracking.queue.jobs.len() == 1);
        assert!(w.app.list_box(1).lines[1].text.contains("Sign in again"));
        assert_eq!(
            w.app.waiting_changes()[0].why,
            "Sign in to MyAnimeList again to send it"
        );
        // An episode's said to be on the list that's signed in to.
        w.app.sync_watched(2, 1);
        w.until("AniList's", |a| a.status.as_ref().is_some_and(|s| !s.error));
        assert_eq!(w.said().0, "Episode 1 watched. Updated AniList");
        let mut from = w.app.tracking.config.clone();
        from.mal.tokens = tokens;
        assert!(w.app.tracking.take_sign_in(Service::Mal, &from));
        w.sent();
        assert_eq!(w.sites.lock().unwrap().mal[&11].0, "completed");
        // Someone else's account isn't sent yours.
        w.sites.lock().unwrap().mal_down = Some(500);
        w.app.change_list_entry(1, Change::Score(2.0));
        w.until("AniList", |a| a.tracking.queue.jobs.len() == 1);
        from.mal.user = Some("someone else".into());
        assert!(w.app.tracking.take_sign_in(Service::Mal, &from));
        assert!(w.app.tracking.queue.jobs.is_empty());
    }

    /// 18+ titles stay out of the pages about your lists while they're
    /// hidden.
    #[test]
    fn hidden_titles_arent_listed() {
        let mut s = sites();
        s.anilist = [(1, ("COMPLETED".into(), 12, 0.0))].into();
        let mut w = world(s);
        w.app.library.find_mut(1).unwrap().adult = true;
        w.lists();
        assert!(w.app.list_checks().is_empty());
        assert!(w.app.copies_from(Service::AniList).is_empty());
        w.app.settings.adult = true;
        w.app.settings.adult_lists = true;
        assert_eq!(w.app.list_checks().len(), 1);
        assert_eq!(w.app.shown_title(MediaKind::Anime, 1), "Lamp Street");
        w.app.settings.adult = false;
        assert_eq!(w.app.shown_title(MediaKind::Anime, 1), "an 18+ title");
    }
}
