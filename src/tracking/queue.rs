//! Changes to your lists on their way to AniList and MyAnimeList. Each is
//! kept, on disk too, until the site has confirmed it: a dropped
//! connection, a busy site or the app closing doesn't lose it.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use super::{Change, Entry, Service, Status};
use crate::media::MediaKind;

/// How long until a change that didn't get through is sent again: after
/// the first try, the second, and so on (then as long as the last).
const WAITS: [u64; 5] = [3, 15, 60, 5 * 60, 15 * 60];
/// How often a change is sent again when the site answers but keeps
/// something else.
const KEPT_TRIES: u32 = 3;
/// How long a change waits before it's worth saying it hasn't been sent.
const SLOW: Duration = Duration::from_secs(30);

/// What to ask of a site: only what changed (both leave the rest be).
#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    Save(Fields),
    Remove,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Fields {
    pub status: Option<Status>,
    pub score: Option<f32>,
    pub progress: Option<u32>,
    pub volumes: Option<u32>,
    /// The day it was started, and finished (inside: none, to be cleared).
    pub started: Option<Option<String>>,
    pub finished: Option<Option<String>>,
    pub notes: Option<String>,
}

impl Fields {
    pub(super) fn any(&self) -> bool {
        *self != Fields::default()
    }

    /// What the site's entry still says otherwise ("Watching", "11 episodes
    /// watched"), when it isn't what was asked for.
    pub fn missed(&self, saved: &Entry, kind: MediaKind) -> Option<String> {
        if self.status.is_some_and(|s| s != saved.status) {
            return Some(saved.status.label(kind).to_owned());
        }
        // (A completed one has the site's own number of episodes.)
        if self.progress.is_some_and(|p| p != saved.progress) && saved.status != Status::Completed {
            let (one, done) = if kind.is_book() {
                ("chapter", "read")
            } else {
                ("episode", "watched")
            };
            let s = if saved.progress == 1 { "" } else { "s" };
            return Some(format!("{} {one}{s} {done}", saved.progress));
        }
        // (MyAnimeList's scores are whole numbers.)
        if self
            .score
            .is_some_and(|s| (s - saved.score).abs() >= 1.0 || (s > 0.0) != (saved.score > 0.0))
        {
            return Some(format!("★ {}", saved.score_text()));
        }
        None
    }
}

/// The site answered, but kept something else than was asked for.
#[derive(Debug)]
pub struct Kept {
    pub service: Service,
    pub entry: Entry,
    pub says: String,
}

impl std::fmt::Display for Kept {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} still says {}", self.service.name(), self.says)
    }
}

impl std::error::Error for Kept {}

/// Why a change hasn't got through.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Problem {
    pub message: String,
    /// The site won't have it: sent again only when you say so.
    pub refused: bool,
}

/// The days a title's changes were made on: what its start and finish
/// dates are filled in with. (Kept with the changes, which may be sent
/// days later.)
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Days {
    /// When its first episode (chapter, volume) was finished.
    pub first: Option<String>,
    /// When what may have been its last was, or when it was completed.
    pub last: Option<String>,
}

impl Days {
    fn note(&mut self, change: &Change, day: &str) {
        match change {
            Change::Remove => *self = Self::default(),
            // (Counted by mistake, and taken back.)
            Change::Progress(0) => self.first = None,
            Change::Watched(0..=1) | Change::Volumes(0..=1) | Change::Progress(1) => {
                self.first.get_or_insert_with(|| day.to_owned());
            }
            _ => {}
        }
        if matches!(
            change,
            Change::Watched(_) | Change::Progress(_) | Change::Status(Status::Completed)
        ) {
            self.last = Some(day.to_owned());
        }
    }

    /// Fill in the dates of an entry that `change` made what it is, as far
    /// as they're known to be right. Never over one it has, nor for a title
    /// completed before (its dates are of the first time), nor the finish
    /// of one that wasn't being watched: what you mark completed without
    /// having started it here, you've likely seen long ago.
    fn fill(&self, before: Option<&Entry>, change: &Change, total: Option<u32>, e: &mut Entry) {
        let status = before.map(|b| b.status);
        if matches!(status, Some(Status::Completed | Status::Rewatching)) {
            return;
        }
        let starts = self.first.is_some()
            && before.is_none_or(|b| b.progress == 0 && b.volumes == 0)
            && (e.progress > 0 || e.volumes > 0);
        if starts && e.started.is_none() {
            e.started = self.first.clone();
        }
        // (All of it was watched already, and it's only now marked so.)
        let late = matches!(change, Change::Status(_))
            && before.is_some_and(|b| total.is_some_and(|n| n > 0 && b.progress >= n));
        let going = matches!(
            status,
            Some(Status::Watching | Status::Paused | Status::Dropped)
        );
        if e.status == Status::Completed && (starts || going) && !late && e.finished.is_none() {
            e.finished = self.last.clone();
        }
    }
}

/// A title's changes for one of the lists, not confirmed yet.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Job {
    pub service: Service,
    /// Whose account they're for.
    #[serde(default)]
    pub account: String,
    pub kind: MediaKind,
    /// AniList's ID.
    pub id: u64,
    pub title: String,
    /// In order, one of each sort.
    pub changes: Vec<Change>,
    #[serde(default)]
    pub days: Days,
    /// How many episodes (or chapters) it has, if known.
    #[serde(default)]
    pub episodes: Option<u32>,
    #[serde(default)]
    pub problem: Option<Problem>,
    #[serde(skip)]
    pub tries: u32,
    /// You've been told it didn't get through.
    #[serde(skip)]
    pub told: bool,
    /// You said to try again: say what comes of it.
    #[serde(skip)]
    pub asked: bool,
    /// The site's entry before these (outside: not known yet; inside: it
    /// isn't on the list).
    #[serde(skip)]
    pub base: Option<Option<Entry>>,
    /// How many of `changes` are being sent now.
    #[serde(skip)]
    pub sending: usize,
    #[serde(skip)]
    pub again_at: Option<Instant>,
    #[serde(skip, default = "Instant::now")]
    pub since: Instant,
}

impl Job {
    pub fn new(service: Service, kind: MediaKind, id: u64, title: String) -> Self {
        Job {
            service,
            account: String::new(),
            kind,
            id,
            title,
            changes: Vec::new(),
            days: Days::default(),
            episodes: None,
            problem: None,
            tries: 0,
            told: false,
            asked: false,
            base: None,
            sending: 0,
            again_at: None,
            since: Instant::now(),
        }
    }

    /// The entry with its changes made (none: off the list).
    pub fn after(&self, base: Option<&Entry>) -> Option<Entry> {
        self.changes.iter().fold(base.cloned(), |before, c| {
            let mut e = c.apply(before.as_ref(), self.episodes)?;
            self.days.fill(before.as_ref(), c, self.episodes, &mut e);
            Some(e)
        })
    }

    /// The entry to show meanwhile, once the site's is known.
    pub fn shown(&self) -> Option<Option<Entry>> {
        self.base.as_ref().map(|b| self.after(b.as_ref()))
    }

    /// What to ask of the site, given its entry; none when there's nothing
    /// to change. What you set by hand is sent even if the site's entry
    /// seems to say so already (it may have changed there since).
    pub fn request(&self, base: Option<&Entry>) -> Option<Request> {
        let removed = self.changes.contains(&Change::Remove);
        let Some(after) = self.after(base) else {
            return (removed && base.is_some()).then_some(Request::Remove);
        };
        // Taken off and put on again, before the site heard of either:
        // nothing of the old entry stays.
        let all = removed && base.is_some();
        let set = |f: fn(&Change) -> bool| all || self.changes.iter().any(f);
        let day =
            |was: Option<&String>, now: &Option<String>| (was != now.as_ref()).then(|| now.clone());
        let fields = Fields {
            status: (set(|c| matches!(c, Change::Status(_)))
                || base.is_none_or(|b| b.status != after.status))
            .then_some(after.status),
            score: (set(|c| matches!(c, Change::Score(_)))
                || base.map_or(0.0, |b| b.score) != after.score)
                .then_some(after.score),
            progress: (set(|c| {
                matches!(c, Change::Progress(_) | Change::Status(Status::Completed))
            }) && (all || after.progress > 0 || base.is_some())
                || base.map_or(0, |b| b.progress) != after.progress)
                .then_some(after.progress),
            volumes: (all && after.volumes > 0 || base.map_or(0, |b| b.volumes) != after.volumes)
                .then_some(after.volumes),
            started: day(base.and_then(|b| b.started.as_ref()), &after.started),
            finished: day(base.and_then(|b| b.finished.as_ref()), &after.finished),
            notes: (self.changes.iter().any(|c| matches!(c, Change::Notes(_)))
                || base.map_or("", |b| b.notes.as_str()) != after.notes)
                .then(|| after.notes.clone()),
        };
        // (Only watched, and the list is past it: nothing to say.)
        fields.any().then_some(Request::Save(fields))
    }

    /// (`day`: when it was made, if its dates are to be filled in.)
    fn add(&mut self, change: Change, day: Option<&str>) {
        // What's being sent stays as it is.
        let mut later = self.changes.split_off(self.sending.min(self.changes.len()));
        if change == Change::Remove {
            later.clear();
        }
        // (Watching to episode 5 after episode 7 doesn't undo 7.)
        let furthest = later.iter().any(|c| match (c, &change) {
            (Change::Watched(a), Change::Watched(b)) | (Change::Volumes(a), Change::Volumes(b)) => {
                a >= b
            }
            _ => false,
        });
        if !furthest {
            if let Some(day) = day {
                self.days.note(&change, day);
            }
            later.retain(|c| std::mem::discriminant(c) != std::mem::discriminant(&change));
            later.push(change);
        }
        self.changes.append(&mut later);
    }

    /// Sent now, whatever happened before.
    pub fn again(&mut self) {
        self.problem = None;
        self.tries = 0;
        self.told = false;
        self.again_at = None;
        self.since = Instant::now();
    }

    pub fn is_sending(&self) -> bool {
        self.sending > 0
    }

    /// Whether it's worth telling you about: it failed (more than once,
    /// if it may well pass), or it's been waiting a while.
    pub fn late(&self) -> bool {
        self.told || self.problem.as_ref().is_some_and(|p| p.refused) || self.since.elapsed() > SLOW
    }

    /// It didn't get through: when it's sent again (`wait`: as the site
    /// asked), or whether that's up to you now.
    pub fn failed(&mut self, message: String, passing: bool, kept: bool, wait: Option<Duration>) {
        self.sending = 0;
        self.tries += 1;
        let refused = !passing && (!kept || self.tries >= KEPT_TRIES);
        self.problem = Some(Problem { message, refused });
        let n = (self.tries as usize - 1).min(WAITS.len() - 1);
        let wait = Duration::from_secs(WAITS[n]).max(wait.unwrap_or_default());
        self.again_at = Some(Instant::now() + wait);
    }

    /// The site has what was sent: whether that was all.
    pub fn confirmed(&mut self, entry: Option<Entry>) -> bool {
        self.changes.drain(..self.sending.min(self.changes.len()));
        self.sending = 0;
        self.tries = 0;
        self.problem = None;
        self.again_at = None;
        self.base = Some(entry);
        self.changes.is_empty()
    }
}

/// The changes not confirmed yet, kept in `list-changes.json`.
#[derive(Default)]
pub struct Queue {
    pub jobs: Vec<Job>,
    file: Option<PathBuf>,
}

impl Queue {
    pub fn load(file: PathBuf) -> Self {
        let jobs = read(&file).unwrap_or_default();
        Self {
            jobs,
            file: Some(file),
        }
    }

    pub fn save(&self) {
        let Some(file) = &self.file else { return };
        let done = if self.jobs.is_empty() {
            match std::fs::remove_file(file) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
                _ => Ok(()),
            }
        } else {
            serde_json::to_vec_pretty(&self.jobs)
                .map_err(anyhow::Error::from)
                .and_then(|b| crate::fsutil::write_private(file, &b))
        };
        if let Err(e) = done {
            tracing::warn!("couldn't save {}: {e:#}", file.display());
        }
    }

    pub fn find(&self, service: Service, id: u64) -> Option<&Job> {
        self.jobs
            .iter()
            .find(|j| j.service == service && j.id == id)
    }

    pub fn find_mut(&mut self, service: Service, id: u64) -> Option<&mut Job> {
        self.jobs
            .iter_mut()
            .find(|j| j.service == service && j.id == id)
    }

    /// A change to send: with the title's others for that list, if it has
    /// any waiting. (`job`: as it would be without any; `day`: when it was
    /// made, to fill in its start and finish dates.)
    pub fn push(&mut self, job: Job, change: Change, day: Option<&str>) -> &mut Job {
        let at = match self
            .jobs
            .iter()
            .position(|j| j.service == job.service && j.id == job.id)
        {
            Some(at) => at,
            None => {
                self.jobs.push(job);
                self.jobs.len() - 1
            }
        };
        let j = &mut self.jobs[at];
        j.add(change, day);
        if !j.is_sending() {
            j.again();
        }
        j
    }

    pub fn take(&mut self, service: Service, id: u64) -> Option<Job> {
        let at = self
            .jobs
            .iter()
            .position(|j| j.service == service && j.id == id)?;
        Some(self.jobs.remove(at))
    }

    /// The next to send to a service: one at a time (so they arrive in the
    /// order they were made), those that keep failing after the others.
    pub fn next(&self, service: Service, ready: impl Fn(&Job) -> bool) -> Option<&Job> {
        if self
            .jobs
            .iter()
            .any(|j| j.service == service && j.is_sending())
        {
            return None;
        }
        let now = Instant::now();
        self.jobs
            .iter()
            .filter(|j| {
                j.service == service
                    && !j.problem.as_ref().is_some_and(|p| p.refused)
                    && j.again_at.is_none_or(|at| at <= now)
                    && ready(j)
            })
            .min_by_key(|j| j.tries)
    }
}

fn read(file: &Path) -> Option<Vec<Job>> {
    let text = std::fs::read_to_string(file).ok()?;
    match serde_json::from_str(&text) {
        Ok(jobs) => Some(jobs),
        Err(e) => {
            tracing::warn!("ignoring unreadable {}: {e}", file.display());
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(status: Status, score: f32, progress: u32) -> Entry {
        Entry {
            status,
            score,
            progress,
            ..Default::default()
        }
    }

    fn job(changes: &[Change]) -> Job {
        let mut j = Job::new(Service::Mal, MediaKind::Anime, 1, "Lamp Street".into());
        j.episodes = Some(12);
        for c in changes {
            j.add(c.clone(), None);
        }
        j
    }

    #[test]
    fn sends_only_what_changed() {
        let base = entry(Status::Watching, 7.0, 11);
        let ask = |changes: &[Change], base: Option<&Entry>| job(changes).request(base);
        let save = |f: Fields| Some(Request::Save(f));
        // Completed: the status and the episodes; the score isn't touched.
        assert_eq!(
            ask(&[Change::Status(Status::Completed)], Some(&base)),
            save(Fields {
                status: Some(Status::Completed),
                progress: Some(12),
                ..Default::default()
            })
        );
        assert_eq!(
            ask(&[Change::Score(9.0)], Some(&base)),
            save(Fields {
                score: Some(9.0),
                ..Default::default()
            })
        );
        // Set by hand: sent, though the list seems to say so.
        assert_eq!(
            ask(
                &[Change::Status(Status::Completed)],
                Some(&entry(Status::Completed, 7.0, 12))
            ),
            save(Fields {
                status: Some(Status::Completed),
                progress: Some(12),
                ..Default::default()
            })
        );
        // Watched: only if it says something new.
        assert_eq!(ask(&[Change::Watched(3)], Some(&base)), None);
        assert_eq!(
            ask(&[Change::Watched(12)], Some(&base)),
            save(Fields {
                status: Some(Status::Completed),
                progress: Some(12),
                ..Default::default()
            })
        );
        // Not on the list yet: put on it.
        assert_eq!(
            ask(&[Change::Status(Status::Planning)], None),
            save(Fields {
                status: Some(Status::Planning),
                ..Default::default()
            })
        );
        assert_eq!(ask(&[Change::Remove], Some(&base)), Some(Request::Remove));
        assert_eq!(ask(&[Change::Remove], None), None);
        // Taken off and put back on, all at once: a new entry.
        assert_eq!(
            ask(
                &[Change::Remove, Change::Status(Status::Planning)],
                Some(&base)
            ),
            save(Fields {
                status: Some(Status::Planning),
                score: Some(0.0),
                progress: Some(0),
                ..Default::default()
            })
        );
    }

    /// Start and finish dates are filled in with the days the first and the
    /// last episode were watched, and never where that's not what they'd
    /// say.
    #[test]
    fn fills_in_start_and_finish_dates() {
        const D1: &str = "2027-01-01";
        const D2: &str = "2027-01-02";
        let days = |changes: &[(Change, &str)], base: Option<Entry>| {
            let mut j = job(&[]);
            for (c, day) in changes {
                j.add(c.clone(), Some(day));
            }
            let e = j.after(base.as_ref()).unwrap();
            (e.started, e.finished)
        };
        let day = |d: &str| Some(d.to_owned());
        use Change::{Progress, Volumes, Watched};
        use Status::*;
        let done = || Change::Status(Completed);
        // The first episode: not on the list, or planned; not one further
        // on, nor the first again.
        assert_eq!(days(&[(Watched(1), D1)], None), (day(D1), None));
        let planned = || Some(entry(Planning, 0.0, 0));
        assert_eq!(days(&[(Watched(1), D1)], planned()), (day(D1), None));
        assert_eq!(days(&[(Progress(1), D1)], planned()), (day(D1), None));
        assert_eq!(days(&[(Volumes(1), D1)], planned()), (day(D1), None));
        assert_eq!(days(&[(Watched(5), D1)], planned()), (None, None));
        let at = |n| Some(entry(Watching, 0.0, n));
        assert_eq!(days(&[(Watched(1), D1)], at(5)), (None, None));
        assert_eq!(
            days(&[(Progress(1), D1), (Progress(0), D1)], planned()),
            (None, None),
            "taken back"
        );
        // The last one.
        assert_eq!(days(&[(Watched(12), D2)], at(11)), (None, day(D2)));
        assert_eq!(days(&[(Progress(12), D2)], at(11)), (None, day(D2)));
        assert_eq!(days(&[(done(), D2)], at(3)), (None, day(D2)));
        // All of them before the site could be reached: each its own day.
        let all: Vec<(Change, &str)> = (1..=12)
            .map(|n| (Watched(n), if n < 6 { D1 } else { D2 }))
            .collect();
        assert_eq!(days(&all, None), (day(D1), day(D2)));
        // (An earlier one again the day after changes neither.)
        assert_eq!(
            days(&[(Watched(12), D1), (Watched(1), D2)], at(11)),
            (None, day(D1))
        );
        // Marked completed without having been started here, or long after
        // its last episode: when it was finished isn't known.
        assert_eq!(days(&[(done(), D1)], None), (None, None));
        assert_eq!(days(&[(done(), D1)], planned()), (None, None));
        assert_eq!(days(&[(done(), D1)], at(12)), (None, None));
        // Watched again: the dates are of the first time.
        assert_eq!(
            days(
                &[(Watched(1), D1), (Watched(12), D2)],
                Some(entry(Rewatching, 0.0, 0))
            ),
            (None, None)
        );
        // What the list says already stays.
        let dated = Entry {
            started: day("2020-05"),
            finished: day("2020-06-07"),
            ..entry(Watching, 0.0, 0)
        };
        assert_eq!(
            days(&[(Watched(1), D1), (Watched(12), D2)], Some(dated)),
            (day("2020-05"), day("2020-06-07"))
        );
        // A film: both.
        let mut film = job(&[]);
        film.episodes = Some(1);
        film.add(Watched(1), Some(D1));
        let e = film.after(None).unwrap();
        assert_eq!((e.started, e.finished), (day(D1), day(D1)));
        // Copied from the other list: not watched today.
        assert_eq!(
            job(&[Progress(12), done()])
                .after(at(3).as_ref())
                .unwrap()
                .finished,
            None
        );
    }

    /// Only a date that's new is sent; an entry put on the list anew loses
    /// the old one's.
    #[test]
    fn sends_dates_that_are_new() {
        let base = Entry {
            started: Some("2026-12-05".into()),
            ..entry(Status::Watching, 7.0, 11)
        };
        let mut j = job(&[]);
        j.add(Change::Watched(12), Some("2027-01-02"));
        assert_eq!(
            j.request(Some(&base)),
            Some(Request::Save(Fields {
                status: Some(Status::Completed),
                progress: Some(12),
                finished: Some(Some("2027-01-02".into())),
                ..Default::default()
            }))
        );
        let anew = job(&[Change::Remove, Change::Status(Status::Planning)]);
        let Some(Request::Save(f)) = anew.request(Some(&base)) else {
            panic!("nothing to save");
        };
        assert_eq!((f.started, f.finished), (Some(None), None));
    }

    /// A note is sent alone, in place of what it was; it doesn't put a title
    /// on a list, nor stay on one that's put on it anew.
    #[test]
    fn notes_are_sent_alone() {
        let base = Entry {
            notes: "The bridge!".into(),
            ..entry(Status::Watching, 7.0, 11)
        };
        let note = |n: &str| Change::Notes(n.to_owned());
        let asked = |n: &str| {
            Some(Request::Save(Fields {
                notes: Some(n.to_owned()),
                ..Default::default()
            }))
        };
        let j = job(&[note("The bridge, again"), note("The lamps")]);
        assert_eq!(j.request(Some(&base)), asked("The lamps"), "the last one");
        assert_eq!(job(&[note("")]).request(Some(&base)), asked(""), "cleared");
        assert_eq!(job(&[note("The lamps")]).request(None), None);
        let Some(Request::Save(f)) = job(&[Change::Progress(12)]).request(Some(&base)) else {
            panic!("nothing to save");
        };
        assert_eq!(f.notes, None, "left alone");
        let anew = job(&[Change::Remove, Change::Status(Status::Planning)]);
        let Some(Request::Save(f)) = anew.request(Some(&base)) else {
            panic!("nothing to save");
        };
        assert_eq!(f.notes.as_deref(), Some(""));
    }

    #[test]
    fn keeps_the_last_of_each_change_in_order() {
        let j = job(&[
            Change::Progress(3),
            Change::Score(8.0),
            Change::Status(Status::Completed),
            Change::Progress(4),
            Change::Status(Status::Completed),
        ]);
        assert_eq!(
            j.changes,
            [
                Change::Score(8.0),
                Change::Progress(4),
                Change::Status(Status::Completed)
            ]
        );
        assert_eq!(j.after(None), Some(entry(Status::Completed, 8.0, 12)));
        // An earlier episode finished later doesn't count back.
        assert_eq!(
            job(&[Change::Watched(7), Change::Watched(5)]).changes,
            [Change::Watched(7)]
        );
        assert_eq!(
            job(&[Change::Score(8.0), Change::Remove]).changes,
            [Change::Remove]
        );
    }

    /// A change made while another's on its way waits its turn, and the
    /// first's answer doesn't undo it.
    #[test]
    fn changes_made_meanwhile_follow() {
        let mut j = job(&[Change::Progress(11)]);
        j.base = Some(Some(entry(Status::Watching, 0.0, 10)));
        j.sending = 1;
        j.add(Change::Status(Status::Completed), None);
        j.add(Change::Progress(12), None);
        assert_eq!(j.changes[0], Change::Progress(11), "being sent");
        assert!(!j.confirmed(Some(entry(Status::Watching, 0.0, 11))));
        assert_eq!(
            j.changes,
            [Change::Status(Status::Completed), Change::Progress(12)]
        );
        assert_eq!(
            j.shown(),
            Some(Some(entry(Status::Completed, 0.0, 12))),
            "shown as you set it"
        );
        j.sending = 2;
        assert!(j.confirmed(Some(entry(Status::Completed, 0.0, 12))));
    }

    #[test]
    fn tries_again_until_the_site_refuses() {
        let mut j = job(&[Change::Score(8.0)]);
        for _ in 0..20 {
            j.sending = 1;
            j.failed("MyAnimeList couldn't be reached".into(), true, false, None);
            assert!(!j.problem.as_ref().unwrap().refused && !j.is_sending());
        }
        let wait = j.again_at.unwrap() - Instant::now();
        assert!(wait > Duration::from_secs(14 * 60) && wait <= Duration::from_secs(15 * 60));
        // As long as the site asks for.
        let mut j = job(&[Change::Score(8.0)]);
        j.failed("busy".into(), true, false, Some(Duration::from_secs(50)));
        assert!(j.again_at.unwrap() - Instant::now() > Duration::from_secs(45));
        // Refused: up to you. Kept as it was: a few tries first.
        let mut j = job(&[Change::Score(8.0)]);
        j.failed("no".into(), false, false, None);
        assert!(j.problem.as_ref().unwrap().refused);
        j.again();
        assert!(j.problem.is_none() && j.again_at.is_none());
        let refused: Vec<bool> = (0..3)
            .map(|_| {
                j.failed("still says Watching".into(), false, true, None);
                j.problem.as_ref().unwrap().refused
            })
            .collect();
        assert_eq!(refused, [false, false, true]);
    }

    #[test]
    fn notices_what_the_site_kept() {
        let asked = Fields {
            status: Some(Status::Completed),
            progress: Some(12),
            score: Some(7.5),
            ..Default::default()
        };
        let missed = |e: Entry| asked.missed(&e, MediaKind::Anime);
        assert_eq!(missed(entry(Status::Completed, 8.0, 12)), None);
        // (Counted otherwise there.)
        assert_eq!(missed(entry(Status::Completed, 8.0, 13)), None);
        assert_eq!(
            missed(entry(Status::Watching, 8.0, 12)).as_deref(),
            Some("Watching")
        );
        assert_eq!(
            missed(entry(Status::Completed, 0.0, 12)).as_deref(),
            Some("★ –")
        );
        let asked = Fields {
            progress: Some(5),
            ..Default::default()
        };
        assert_eq!(
            asked
                .missed(&entry(Status::Watching, 0.0, 4), MediaKind::Anime)
                .as_deref(),
            Some("4 episodes watched")
        );
        assert_eq!(
            asked
                .missed(&entry(Status::Watching, 0.0, 1), MediaKind::Manga)
                .as_deref(),
            Some("1 chapter read")
        );
    }

    #[test]
    fn survives_the_app_closing() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("list-changes.json");
        let mut q = Queue::load(file.clone());
        q.push(
            job(&[]),
            Change::Status(Status::Completed),
            Some("2027-01-31"),
        );
        q.push(job(&[]), Change::Score(9.0), None).sending = 1;
        q.save();
        let mut q = Queue::load(file.clone());
        assert_eq!(q.jobs.len(), 1);
        let j = q.next(Service::Mal, |_| true).expect("sent again");
        assert_eq!(
            j.changes,
            [Change::Status(Status::Completed), Change::Score(9.0)]
        );
        assert_eq!(j.days.last.as_deref(), Some("2027-01-31"), "its day too");
        assert!(q.next(Service::AniList, |_| true).is_none());
        q.take(Service::Mal, 1);
        q.save();
        assert!(!file.exists(), "nothing waiting, nothing kept");
    }
}
