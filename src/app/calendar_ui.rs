//! The library's calendars: a week of what comes out, day by day, for
//! what's yours (or, asked, everything), each shown seen or not.
//!
//! - Anime: episodes airing (AniList's schedule), of the anime on your
//!   lists but not dropped (without lists, your library's). Seen as the
//!   library's episodes are: as you marked it by hand, else watched here
//!   to the end, else within your lists' episodes watched.
//! - Manga: chapters put up, of your manga library's manga (not dropped),
//!   by when each could be read on MangaDex (its last hundred, in your
//!   language or English), with those the other sites date once a manga's
//!   page has read them there. Read as the manga library's chapters are.
//! - Visual novels: releases (editions, translations, patches) VNDB dates
//!   to the day, of the visual novels in your library and on your VNDB
//!   list (not dropped), or every one in your language. Played: Finished
//!   on your VNDB list.
//!
//! Novels have none (see [`MediaKind::has_calendar`]).

use std::collections::HashMap;
use std::time::{Duration, Instant};

use chrono::{Datelike, Days, Local, NaiveDate, TimeZone};

use super::calendar_do::{Doing, Quick};
use super::discover_ui::Loaded;
use super::vn_ui::VnAction;
use super::{Action, App, Msg, Origin, Page};
use crate::browse::{self, Airing, Media};
use crate::manga::MangaSeries;
use crate::mangadex::Chapter;
use crate::media::MediaKind;
use crate::tracking::{Service, Status};
use crate::vn::vndb::{self, Label};

/// How long what's been read is kept before it's read again.
const KEEP: Duration = Duration::from_secs(3600);
/// How soon what couldn't be read is tried again.
const RETRY: Duration = Duration::from_secs(60);

pub(super) struct CalendarState {
    /// The Monday of the week shown (each kind's calendar shows it).
    pub(super) week: NaiveDate,
    /// Anime: everything airing, not just your lists'.
    pub(super) full: bool,
    /// Anime: each week's schedule.
    pub(super) weeks: HashMap<NaiveDate, (Loaded<Vec<Airing>>, Instant)>,
    /// Manga: each library manga's latest chapters on MangaDex, dated (by
    /// AniList ID); none when MangaDex hasn't got it.
    pub(super) manga: HashMap<u64, (Loaded<Latest>, Instant)>,
    /// Visual novels: every release in your language, not just yours'.
    pub(super) vn_full: bool,
    /// Visual novels: each week's releases (yours, or all of them).
    pub(super) vn: HashMap<(NaiveDate, bool), VnWeek>,
    /// Episodes being downloaded from it (by anime and number).
    pub(super) getting: HashMap<(u64, u32), Quick>,
}

/// A manga's MangaDex ID (once found), and its latest chapters there.
pub(super) type MangaFound = (Option<String>, Latest);

/// A manga's latest chapters on MangaDex, with when each could be read
/// (none: MangaDex hasn't got it).
pub(super) type Latest = Option<Vec<(Chapter, i64)>>;

/// A week's releases, and the visual novels they were asked for.
pub(super) struct VnWeek {
    loaded: Loaded<Vec<vndb::Dated>>,
    at: Instant,
    ids: Vec<u32>,
}

impl Default for CalendarState {
    fn default() -> Self {
        Self {
            week: monday_of(Local::now().date_naive()),
            full: false,
            weeks: HashMap::new(),
            manga: HashMap::new(),
            vn_full: false,
            vn: HashMap::new(),
            getting: HashMap::new(),
        }
    }
}

impl CalendarState {
    /// Everything read is read again (18+ turned on or off).
    pub(super) fn forget(&mut self) {
        self.weeks.clear();
        self.manga.clear();
        self.vn.clear();
    }
}

pub(super) fn monday_of(day: NaiveDate) -> NaiveDate {
    day - Days::new(u64::from(day.weekday().num_days_from_monday()))
}

/// Midnight starting `day`, here (Unix time).
pub(super) fn midnight(day: NaiveDate) -> i64 {
    let at = day.and_hms_opt(0, 0, 0).expect("midnight");
    Local
        .from_local_datetime(&at)
        .earliest()
        .map_or_else(|| at.and_utc().timestamp(), |t| t.timestamp())
}

/// "23:30", here.
fn clock(at: i64) -> String {
    chrono::DateTime::from_timestamp(at, 0)
        .map(|t| t.with_timezone(&Local).format("%H:%M").to_string())
        .unwrap_or_default()
}

/// The day it is here then.
fn day_of(at: i64) -> Option<NaiveDate> {
    Some(
        chrono::DateTime::from_timestamp(at, 0)?
            .with_timezone(&Local)
            .date_naive(),
    )
}

/// When a site says a chapter went up ("2024-09-07T17:04:15.717Z",
/// "2031-01-02 03:04:05+00"), as Unix time.
fn published_at(s: &str) -> Option<i64> {
    let s = s.trim();
    if let Ok(t) = chrono::DateTime::parse_from_rfc3339(s) {
        return Some(t.timestamp());
    }
    for f in ["%Y-%m-%d %H:%M:%S%.f%#z", "%Y-%m-%dT%H:%M:%S%.f%#z"] {
        if let Ok(t) = chrono::DateTime::parse_from_str(s, f) {
            return Some(t.timestamp());
        }
    }
    let naive = ["%Y-%m-%d %H:%M:%S%.f", "%Y-%m-%dT%H:%M:%S%.f"]
        .into_iter()
        .find_map(|f| chrono::NaiveDateTime::parse_from_str(s, f).ok())?;
    Some(naive.and_utc().timestamp())
}

/// VNDB's code for a language the app knows by its ISO 639-2 code.
fn vndb_language(iso: &str) -> &'static str {
    match crate::mangadex::language(iso) {
        "es-la" => "es",
        "zh" => "zh-Hans",
        code => code,
    }
}

/// On a list, and dropped on none: a list you've dropped it on is the one
/// you keep up to date (the other may not be).
fn still_yours(statuses: impl Iterator<Item = Status>) -> bool {
    let mut any = false;
    for s in statuses {
        if s == Status::Dropped {
            return false;
        }
        any = true;
    }
    any
}

/// How an entry looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mark {
    /// Yours, seen (watched, read, finished).
    Seen,
    /// Yours, out, and not seen yet.
    New,
    /// Still to come.
    Coming,
    /// Out, and not yours (the full schedule's).
    Out,
}

impl Mark {
    /// Seen or not (none: not yours, so neither), and whether it's out.
    /// What isn't out yet is still to come, whatever's been seen (a
    /// finished visual novel's next release).
    fn of(seen: Option<bool>, out: bool) -> Mark {
        match (seen, out) {
            (_, false) => Mark::Coming,
            (Some(true), true) => Mark::Seen,
            (Some(false), true) => Mark::New,
            (None, true) => Mark::Out,
        }
    }

    /// As the phone's view says it.
    pub(super) fn key(self) -> &'static str {
        match self {
            Mark::Seen => "seen",
            Mark::New => "new",
            Mark::Coming => "coming",
            Mark::Out => "out",
        }
    }
}

/// Something coming out on a day.
#[derive(Clone)]
pub(super) struct Entry {
    /// When (Unix time); a release's: its day's start.
    pub(super) at: i64,
    /// Its time of day ("23:30"), when it has one.
    pub(super) time: Option<String>,
    /// The series (or visual novel).
    pub(super) title: String,
    /// What comes out: "Ep 5 of 12", "Ch 50–52", a release's name.
    pub(super) what: String,
    /// More about it: a release's kind, languages and platforms.
    pub(super) detail: Option<String>,
    pub(super) cover: Option<String>,
    pub(super) mark: Mark,
    /// What its mark says ("✓ Watched", "Unread", "2 of 3 read"); none
    /// when it isn't yours.
    pub(super) badge: Option<String>,
    /// Your list's status for it (its color), named for its kind.
    pub(super) status: Option<(Status, &'static str)>,
    pub(super) open: Action,
    /// Once it's out: played or read, and downloaded, from here.
    pub(super) doing: Doing,
}

/// A day of the week shown.
pub(super) struct Day {
    pub(super) date: NaiveDate,
    pub(super) today: bool,
    pub(super) entries: Vec<Entry>,
}

/// The calendar shown (the library's kind's), ready to draw.
pub(super) struct CalendarView {
    pub(super) kind: MediaKind,
    pub(super) week: NaiveDate,
    /// "30 November – 6 December 2026".
    pub(super) range: String,
    /// Whose it is: "the anime on your lists (but not dropped)".
    pub(super) whose: String,
    /// Instead of the days: reading, or why it couldn't be read (and
    /// whether trying again helps).
    pub(super) state: Option<(String, bool)>,
    /// Said under the days: some still being read, some not had.
    pub(super) notes: Vec<String>,
    /// Some couldn't be read: a way to try them again.
    pub(super) retry: bool,
    pub(super) days: Vec<Day>,
    /// Everything, not just yours: its switch (on, and what it's called on
    /// a computer and a phone), for kinds that have one.
    pub(super) full: Option<(bool, &'static str, &'static str)>,
    pub(super) empty_week: &'static str,
    pub(super) empty_day: &'static str,
    /// What each look means: seen, out and not seen, still to come.
    pub(super) legend: Vec<(Mark, &'static str)>,
}

impl CalendarView {
    /// Whether nothing's on any day.
    pub(super) fn empty(&self) -> bool {
        self.days.iter().all(|d| d.entries.is_empty())
    }

    /// "Monday 30 November", for a day.
    pub(super) fn long_day(d: NaiveDate) -> String {
        d.format("%A %-d %B").to_string()
    }
}

/// "30 November – 6 December 2026" (one month: "1 – 7 December 2026").
fn range_of(week: NaiveDate) -> String {
    let last = week + Days::new(6);
    if week.format("%b").to_string() == last.format("%b").to_string() {
        format!("{} – {}", week.format("%-d"), last.format("%-d %B %Y"))
    } else {
        format!("{} – {}", week.format("%-d %b"), last.format("%-d %b %Y"))
    }
}

/// "Ch 52", "Ch 50–52", "Oneshot".
fn chapters_said(chapters: &[&Chapter]) -> String {
    let numbered: Vec<&str> = chapters
        .iter()
        .filter_map(|c| c.number.as_deref())
        .collect();
    match numbered.as_slice() {
        [] => chapters.first().map(|c| c.label()).unwrap_or_default(),
        [one] => format!("Ch {one}"),
        [first, .., last] => format!("Ch {first}–{last}"),
    }
}

/// A release's kind, languages and platforms: "Patch · EN · Windows".
fn release_said(r: &vndb::Release) -> String {
    let mut parts = vec![
        if r.patch {
            "Patch"
        } else if r.freeware {
            "Free release"
        } else {
            "Release"
        }
        .to_owned(),
    ];
    if !r.languages.is_empty() {
        let mut langs: Vec<String> = r.languages.iter().map(|l| l.to_uppercase()).collect();
        if langs.len() > 4 {
            let more = langs.len() - 3;
            langs.truncate(3);
            langs.push(format!("+{more}"));
        }
        parts.push(langs.join(", "));
    }
    let platforms: Vec<&str> = (r.platforms.iter())
        .map(|p| {
            (vndb::PLATFORMS.iter())
                .find(|(code, _)| code == p)
                .map_or(p.as_str(), |(_, name)| name)
        })
        .take(3)
        .collect();
    if !platforms.is_empty() {
        parts.push(platforms.join(", "));
    }
    if r.minage == Some(18) {
        parts.push("18+".into());
    }
    parts.join(" · ")
}

/// A VNDB label as a list status's color, and its own name.
fn label_status(l: Label) -> (Status, &'static str) {
    let s = match l {
        Label::Playing => Status::Watching,
        Label::Finished => Status::Completed,
        Label::Stalled => Status::Paused,
        Label::Dropped => Status::Dropped,
        Label::Wishlist => Status::Planning,
    };
    (s, l.name())
}

impl App {
    /// Every frame on the calendar: what it shows, read if it isn't here
    /// (or is old).
    pub(super) fn calendar_tick(&mut self) {
        if !matches!(self.page, Page::Calendar) {
            return;
        }
        match self.kind() {
            MediaKind::Anime => self.request_schedule(),
            MediaKind::Manga => {
                self.request_manga_chapters();
                self.look_for_saved_chapters();
            }
            MediaKind::VisualNovel => self.request_vn_releases(),
            MediaKind::Novel => {}
        }
    }

    /// The calendar shows everything, or only what's yours (kinds with
    /// that switch: anime, visual novels).
    pub(super) fn set_calendar_full(&mut self, on: bool) {
        match self.kind() {
            MediaKind::Anime => self.calendar.full = on,
            MediaKind::VisualNovel => self.calendar.vn_full = on,
            _ => {}
        }
    }

    /// Another week (`by` weeks on; back when less than none).
    pub(super) fn calendar_shift(&mut self, by: i64) {
        let days = Days::new(by.unsigned_abs() * 7);
        let w = self.calendar.week;
        self.calendar.week = if by < 0 { w - days } else { w + days };
    }

    pub(super) fn calendar_this_week(&mut self) {
        self.calendar.week = monday_of(Local::now().date_naive());
    }

    /// What couldn't be read, asked again now.
    pub(super) fn calendar_retry(&mut self) {
        let week = self.calendar.week;
        match self.kind() {
            MediaKind::Anime => {
                self.calendar.weeks.remove(&week);
            }
            MediaKind::Manga => self
                .calendar
                .manga
                .retain(|_, (l, _)| !matches!(l, Loaded::Failed(_))),
            MediaKind::VisualNovel => {
                let full = self.calendar.vn_full;
                self.calendar.vn.remove(&(week, full));
            }
            MediaKind::Novel => {}
        }
    }

    // ── Anime ─────────────────────────────────────────────────────────

    fn request_schedule(&mut self) {
        let week = self.calendar.week;
        let stale = |(loaded, at): &(Loaded<Vec<Airing>>, Instant)| match loaded {
            Loaded::Loading => false,
            Loaded::Ready(_) => at.elapsed() > KEEP,
            Loaded::Failed(_) => at.elapsed() > RETRY,
        };
        if self.calendar.weeks.get(&week).is_some_and(|w| !stale(w)) {
            return;
        }
        self.calendar
            .weeks
            .insert(week, (Loaded::Loading, Instant::now()));
        let client = self.http.clone();
        let (from, to) = (midnight(week), midnight(week + Days::new(7)));
        let adult = self.adult_on();
        self.spawn(async move {
            let result = browse::schedule(&client, from, to, adult)
                .await
                .map_err(|e| format!("{e:#}"));
            Msg::Schedule { week, result }
        });
    }

    pub(super) fn handle_schedule(&mut self, week: NaiveDate, result: Result<Vec<Airing>, String>) {
        let loaded = match result {
            Ok(list) => Loaded::Ready(list),
            Err(e) => Loaded::Failed(e),
        };
        self.calendar.weeks.insert(week, (loaded, Instant::now()));
    }

    /// An anime's entries on your lists (AniList's, MyAnimeList's).
    fn list_entries(&self, m: &Media) -> Vec<&crate::tracking::Entry> {
        let t = &self.tracking;
        let anilist = t.lists.get(&Service::AniList).and_then(|l| l.get(&m.id));
        let mal = m
            .id_mal
            .or_else(|| t.key(Service::Mal, m.id))
            .and_then(|k| t.lists.get(&Service::Mal)?.get(&k));
        [anilist, mal].into_iter().flatten().collect()
    }

    /// Whether an anime is on your lists, and not dropped on any of them.
    /// Without lists, whether it's in the library.
    pub(super) fn on_your_lists(&self, m: &Media) -> bool {
        if !self.tracking.any() {
            return self.library.find(m.id).is_some();
        }
        still_yours(self.list_entries(m).into_iter().map(|e| e.status))
    }

    /// Whether an anime's episode has been seen, as the library's episodes
    /// are (`episode_seen`: as you marked it by hand; else watched here to
    /// the end, or within your lists' episodes watched). The schedule's
    /// MyAnimeList ID finds its MyAnimeList entry when the app doesn't know
    /// it yet.
    pub(super) fn aired_seen(&self, m: &Media, episode: u32) -> bool {
        let marked = (self.library.find(m.id)).and_then(|s| s.marks.get(&episode).copied());
        marked.unwrap_or_else(|| {
            self.episode_seen(m.id, episode)
                || (self.list_entries(m).iter()).any(|e| e.progress >= episode)
        })
    }

    /// An anime on the calendar (whether or not it's in the library).
    pub(super) fn calendar_anime(&self, id: u64) -> Option<crate::seadex::Anime> {
        let loaded = self.calendar.weeks.values().filter_map(|(l, _)| match l {
            Loaded::Ready(airing) => Some(airing),
            _ => None,
        });
        (loaded.flatten())
            .find(|a| a.media.id == id)
            .map(|a| a.media.to_anime())
    }

    fn anime_view(&self, v: &mut CalendarView, now: i64) {
        let full = self.calendar.full;
        let week = self.calendar.week;
        v.whose = if full {
            "all airing anime"
        } else if self.tracking.any() {
            "anime on your lists (except dropped)"
        } else {
            "anime in your library (sign in to AniList or MyAnimeList to use your lists)"
        }
        .into();
        v.full = Some((full, "Show full schedule", "Full schedule"));
        (v.empty_week, v.empty_day) = if full {
            ("Nothing airing this week.", "Nothing airs that day.")
        } else {
            (
                "None of your anime airs this week. Show the full schedule to see everything.",
                "None of your anime airs that day.",
            )
        };
        v.legend = vec![
            (Mark::Seen, "✓ Watched"),
            (Mark::New, "Aired, not watched"),
            (Mark::Coming, "Upcoming"),
        ];
        let airing = match self.calendar.weeks.get(&week).map(|(l, _)| l) {
            None | Some(Loaded::Loading) => {
                v.state = Some(("Loading AniList's schedule…".into(), false));
                return;
            }
            Some(Loaded::Failed(e)) => {
                v.state = Some((format!("Couldn't load the schedule: {e}"), true));
                return;
            }
            Some(Loaded::Ready(airing)) => airing,
        };
        for a in airing {
            let m = &a.media;
            if !full && !self.on_your_lists(m) {
                continue;
            }
            // Seen or not, for anime you follow (in the library, or on a
            // list).
            let follows = self.library.find(m.id).is_some() || !self.list_entries(m).is_empty();
            let seen = follows.then(|| self.aired_seen(m, a.episode));
            let mark = Mark::of(seen, a.at <= now);
            let status = self
                .list_entries(m)
                .first()
                .map(|e| (e.status, e.status.label(MediaKind::Anime)));
            self.place(
                v,
                Entry {
                    at: a.at,
                    time: Some(clock(a.at)),
                    title: m.title().to_owned(),
                    what: match m.episodes {
                        Some(n) => format!("Ep {} of {n}", a.episode),
                        None => format!("Ep {}", a.episode),
                    },
                    detail: None,
                    cover: m.cover.clone(),
                    mark,
                    badge: follows.then(|| {
                        match mark {
                            Mark::Seen => "✓ Watched",
                            Mark::Coming => "Upcoming",
                            _ => "Not watched",
                        }
                        .to_owned()
                    }),
                    status,
                    open: Action::OpenMedia(Box::new(m.clone()), Origin::Calendar),
                    doing: match mark {
                        Mark::Coming => Doing::default(),
                        _ => self.episode_doing(m, a.episode),
                    },
                },
            );
        }
    }

    // ── Manga ─────────────────────────────────────────────────────────

    /// The manga whose chapters the calendar shows: the manga library's
    /// (not its novels, nhentai's galleries, or 18+ ones with 18+ off),
    /// those dropped on a list left out.
    fn calendar_manga(&self) -> Vec<&MangaSeries> {
        let t = &self.tracking;
        self.shown_books(MediaKind::Manga)
            .filter(|s| crate::manga::online::nhentai_gallery_of(s.anilist_id).is_none())
            .filter(|s| {
                !t.services().into_iter().any(|svc| {
                    t.entry_of(MediaKind::Manga, svc, s.anilist_id)
                        .is_some_and(|e| e.status == Status::Dropped)
                })
            })
            .collect()
    }

    fn request_manga_chapters(&mut self) {
        let stale = |e: Option<&(Loaded<Latest>, Instant)>| match e {
            None => true,
            Some((Loaded::Loading, _)) => false,
            Some((Loaded::Ready(_), at)) => at.elapsed() > KEEP,
            Some((Loaded::Failed(_), at)) => at.elapsed() > RETRY,
        };
        let wanted: Vec<(u64, Option<String>, Vec<String>)> = self
            .calendar_manga()
            .into_iter()
            .filter(|s| stale(self.calendar.manga.get(&s.anilist_id)))
            .map(|s| {
                let id = s.anilist_id;
                (id, s.mangadex.clone(), self.manga_names(id))
            })
            .collect();
        let lang =
            crate::mangadex::language(self.settings.prefs.subtitles.as_deref().unwrap_or("eng"));
        let adult = self.adult_on();
        for (id, known, names) in wanted {
            self.calendar
                .manga
                .insert(id, (Loaded::Loading, Instant::now()));
            let http = self.http.clone();
            // (MangaDex's own limits keep these spaced.)
            self.spawn(async move {
                let result = async {
                    let md = match known {
                        Some(md) => Some(md),
                        None => {
                            let titles: Vec<&str> = names.iter().map(String::as_str).collect();
                            crate::mangadex::find(&http, &titles, id, adult)
                                .await?
                                .map(|t| t.id)
                        }
                    };
                    let Some(md) = md else {
                        return anyhow::Ok((None, None));
                    };
                    let mut langs = vec![lang];
                    if lang != "en" {
                        langs.push("en");
                    }
                    let chapters = crate::mangadex::recent(&http, &md, &langs, adult).await?;
                    Ok((Some(md), Some(chapters)))
                }
                .await
                .map_err(|e| format!("{e:#}"));
                Msg::CalendarChapters { id, result }
            });
        }
    }

    pub(super) fn handle_calendar_chapters(&mut self, id: u64, result: Result<MangaFound, String>) {
        let loaded = match result {
            Ok((md, chapters)) => {
                // (Its MangaDex ID, found: kept, as its page keeps it.)
                if let (Some(md), Some(s)) = (md, self.manga.library.find_mut(id))
                    && s.mangadex.as_deref() != Some(md.as_str())
                {
                    s.mangadex = Some(md);
                    self.manga.library.save_or_warn();
                }
                Loaded::Ready(chapters)
            }
            Err(e) => Loaded::Failed(e),
        };
        self.calendar.manga.insert(id, (loaded, Instant::now()));
    }

    /// A manga's chapters with when they went up: MangaDex's, and those
    /// the other sites date (as its page last read them); each chapter
    /// once, when it first went up.
    fn dated_chapters(&self, id: u64) -> Vec<(Chapter, i64)> {
        let mut out: Vec<(Chapter, i64)> = match self.calendar.manga.get(&id) {
            Some((Loaded::Ready(Some(list)), _)) => list.clone(),
            _ => Vec::new(),
        };
        let elsewhere = self.reader.online_list(id).unwrap_or_default();
        out.extend(
            (elsewhere.iter())
                .filter_map(|c| Some((c.clone(), published_at(c.published.as_deref()?)?))),
        );
        // Each chapter once: when it first could be read.
        out.sort_by_key(|(_, at)| *at);
        let mut seen = std::collections::HashSet::new();
        out.retain(|(c, _)| seen.insert(c.key()));
        out
    }

    /// Which of the week's chapters are saved here: their manga's folders
    /// looked in now and then.
    fn look_for_saved_chapters(&mut self) {
        let week = self.calendar.week;
        let (from, to) = (midnight(week), midnight(week + Days::new(7)));
        let shown: Vec<u64> = (self.calendar_manga().into_iter())
            .map(|s| s.anilist_id)
            .filter(|id| (self.dated_chapters(*id).iter()).any(|(_, at)| (from..to).contains(at)))
            .collect();
        for id in shown {
            self.manga.rescan(id, false);
        }
    }

    fn manga_view(&self, v: &mut CalendarView) {
        let week = self.calendar.week;
        let (from, to) = (midnight(week), midnight(week + Days::new(7)));
        v.whose = "new chapters of manga in your library (except dropped), from MangaDex".into();
        v.empty_week = "No new chapters this week.";
        v.empty_day = "No new chapters that day.";
        v.legend = vec![(Mark::Seen, "✓ Read"), (Mark::New, "Not read yet")];
        let manga = self.calendar_manga();
        if manga.is_empty() {
            v.state = Some((
                "No manga in your library yet. Add some to see their new chapters here.".into(),
                false,
            ));
            return;
        }
        let mut loading = 0;
        let mut failed: Vec<&str> = Vec::new();
        let mut missing: Vec<&str> = Vec::new();
        for s in &manga {
            match self.calendar.manga.get(&s.anilist_id).map(|(l, _)| l) {
                None | Some(Loaded::Loading) => loading += 1,
                Some(Loaded::Failed(e)) => failed.push(e),
                Some(Loaded::Ready(None)) => missing.push(s.title()),
                Some(Loaded::Ready(Some(_))) => {}
            }
        }
        if loading == manga.len() {
            v.state = Some(("Loading from MangaDex…".into(), false));
            return;
        }
        if failed.len() == manga.len() {
            v.state = Some((format!("Couldn't load from MangaDex: {}", failed[0]), true));
            return;
        }
        if loading > 0 {
            v.notes.push(format!(
                "Still loading {loading} of your {} manga from MangaDex…",
                manga.len()
            ));
        }
        if !failed.is_empty() {
            v.notes.push(format!(
                "Couldn't load {} of them from MangaDex: {}",
                failed.len(),
                failed[0]
            ));
            v.retry = true;
        }
        if !missing.is_empty() {
            let mut names: Vec<String> = missing.iter().take(3).map(|t| format!("“{t}”")).collect();
            if missing.len() > 3 {
                names.push(format!("{} more", missing.len() - 3));
            }
            v.notes.push(format!(
                "Not on MangaDex: {} (open their pages to load chapters from other sites).",
                names.join(", ")
            ));
        }
        let jobs = self.chapter_jobs();
        for s in manga {
            let id = s.anilist_id;
            let dated = self.dated_chapters(id);
            // (All of them: a volume's read when every chapter in it is.)
            let all: Vec<Chapter> = dated.iter().map(|(c, _)| c.clone()).collect();
            let mut by_day: Vec<(NaiveDate, Vec<(Chapter, i64)>)> = Vec::new();
            for (c, at) in dated {
                if at < from || at >= to {
                    continue;
                }
                let Some(day) = day_of(at) else { continue };
                match by_day.iter_mut().find(|(d, _)| *d == day) {
                    Some((_, list)) => list.push((c, at)),
                    None => by_day.push((day, vec![(c, at)])),
                }
            }
            let media = super::manga_ui::media_of(s);
            let status = (self.tracking.shown_of(MediaKind::Manga, id))
                .map(|e| (e.status, e.status.label(MediaKind::Manga)));
            for (_, mut list) in by_day {
                list.sort_by(|a, b| a.0.order().total_cmp(&b.0.order()));
                let at = list.iter().map(|(_, at)| *at).min().unwrap_or(from);
                let chapters: Vec<&Chapter> = list.iter().map(|(c, _)| c).collect();
                let unread: Vec<&Chapter> = (chapters.iter().copied())
                    .filter(|c| !self.chapter_read(id, c, &all))
                    .collect();
                let read = chapters.len() - unread.len();
                let mark = Mark::of(Some(read == chapters.len()), true);
                let badge = match (read, chapters.len()) {
                    (r, n) if r == n => "✓ Read".to_owned(),
                    (0, _) => "Not read".to_owned(),
                    (r, n) => format!("{r} of {n} read"),
                };
                self.place(
                    v,
                    Entry {
                        at,
                        time: Some(clock(at)),
                        title: s.title().to_owned(),
                        what: chapters_said(&chapters),
                        detail: (chapters.len() > 1)
                            .then(|| format!("{} chapters", chapters.len())),
                        cover: media.cover.clone(),
                        mark,
                        badge: Some(badge),
                        status,
                        open: Action::OpenMedia(Box::new(media.clone()), Origin::Calendar),
                        doing: self.chapters_doing(id, &chapters, unread.first().copied(), &jobs),
                    },
                );
            }
        }
    }

    // ── Visual novels ─────────────────────────────────────────────────

    /// The visual novels whose releases the calendar shows: your
    /// library's and your VNDB list's, those dropped on it left out (and
    /// 18+ ones, with 18+ off).
    fn calendar_vns(&self) -> Vec<u32> {
        let s = &self.vn;
        let adult = self.adult_on();
        let mut ids: Vec<u32> = (s.library.items.iter().map(|e| e.vn.id))
            .chain(s.list.keys().copied())
            .filter(|id| s.list.get(id).and_then(|e| e.label) != Some(Label::Dropped))
            .filter(|id| adult || !s.is_adult(*id))
            .collect();
        ids.sort_unstable();
        ids.dedup();
        ids
    }

    fn request_vn_releases(&mut self) {
        let week = self.calendar.week;
        let full = self.calendar.vn_full;
        let ids = if full {
            Vec::new()
        } else {
            self.calendar_vns()
        };
        if !full && ids.is_empty() {
            return;
        }
        let stale = match self.calendar.vn.get(&(week, full)) {
            None => true,
            Some(w) => match w.loaded {
                Loaded::Loading => false,
                Loaded::Ready(_) => w.at.elapsed() > KEEP || w.ids != ids,
                Loaded::Failed(_) => w.at.elapsed() > RETRY,
            },
        };
        if !stale {
            return;
        }
        self.calendar.vn.insert(
            (week, full),
            VnWeek {
                loaded: Loaded::Loading,
                at: Instant::now(),
                ids: ids.clone(),
            },
        );
        let http = self.http.clone();
        let lang = vndb_language(self.settings.prefs.subtitles.as_deref().unwrap_or("eng"));
        let (from, to) = (week.to_string(), (week + Days::new(6)).to_string());
        self.spawn(async move {
            let of = (!full).then_some(ids.as_slice());
            let result = vndb::releases_between(&http, &from, &to, of, lang)
                .await
                .map_err(|e| format!("{e:#}"));
            Msg::CalendarReleases {
                week,
                full,
                ids,
                result,
            }
        });
    }

    pub(super) fn handle_calendar_releases(
        &mut self,
        week: NaiveDate,
        full: bool,
        ids: Vec<u32>,
        result: Result<Vec<vndb::Dated>, String>,
    ) {
        let loaded = match result {
            Ok(list) => Loaded::Ready(list),
            Err(e) => Loaded::Failed(e),
        };
        self.calendar.vn.insert(
            (week, full),
            VnWeek {
                loaded,
                at: Instant::now(),
                ids,
            },
        );
    }

    fn vn_view(&self, v: &mut CalendarView, today: NaiveDate) {
        let week = self.calendar.week;
        let full = self.calendar.vn_full;
        let adult = self.adult_on();
        v.whose = if full {
            format!(
                "every release in {} (VNDB)",
                crate::mangadex::language_name(crate::mangadex::language(
                    self.settings.prefs.subtitles.as_deref().unwrap_or("eng")
                ))
            )
        } else {
            "releases of visual novels in your library and on your VNDB list (except dropped)"
                .into()
        };
        v.full = Some((full, "Show every release", "Every release"));
        (v.empty_week, v.empty_day) = if full {
            ("No releases this week.", "No releases that day.")
        } else {
            (
                "None of your visual novels come out this week. Show every release to see \
                 everything.",
                "None of your visual novels come out that day.",
            )
        };
        v.legend = vec![
            (Mark::Seen, "✓ Finished"),
            (Mark::New, "Out, not finished"),
            (Mark::Coming, "Upcoming"),
        ];
        let yours = self.calendar_vns();
        if !full && yours.is_empty() {
            v.state = Some((
                "Nothing in your visual novel library or on your VNDB list yet. Add some to see \
                 their releases here."
                    .into(),
                false,
            ));
            return;
        }
        let releases = match self.calendar.vn.get(&(week, full)).map(|w| &w.loaded) {
            None | Some(Loaded::Loading) => {
                v.state = Some(("Loading releases from VNDB…".into(), false));
                return;
            }
            Some(Loaded::Failed(e)) => {
                v.state = Some((format!("Couldn't load VNDB: {e}"), true));
                return;
            }
            Some(Loaded::Ready(list)) => list,
        };
        for d in releases {
            let r = &d.release;
            let Some(date) =
                (r.released.as_deref()).and_then(|s| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok())
            else {
                continue;
            };
            // Its visual novel: one of yours, else its first.
            let Some(of) = (d.vns.iter().find(|x| yours.contains(&x.id))).or(d.vns.first()) else {
                continue;
            };
            let mine = yours.contains(&of.id);
            // (18+ releases only with 18+ on.)
            if !adult && r.minage == Some(18) {
                continue;
            }
            let known = self.vn.vn(of.id);
            let label = self.vn.list.get(&of.id).and_then(|e| e.label);
            let seen = mine.then_some(label == Some(Label::Finished));
            let mark = Mark::of(seen, date <= today);
            let cover = match known {
                Some(k) if adult || k.cover_safe() => k.cover.clone(),
                Some(_) => None,
                None => of.cover.clone().filter(|_| adult || of.cover_sexual < 1.0),
            };
            let vn = known.cloned().unwrap_or_else(|| vndb::Vn {
                id: of.id,
                title: of.title.clone(),
                cover: of.cover.clone(),
                cover_sexual: of.cover_sexual,
                ..Default::default()
            });
            self.place(
                v,
                Entry {
                    at: midnight(date),
                    time: None,
                    title: vn.title.clone(),
                    what: r.title.clone(),
                    detail: Some(release_said(r)),
                    cover,
                    mark,
                    badge: mine.then(|| {
                        match mark {
                            Mark::Seen => "✓ Finished",
                            Mark::Coming => "Upcoming",
                            _ => "Not finished",
                        }
                        .to_owned()
                    }),
                    status: label.map(label_status),
                    open: Action::Vn(VnAction::Open(Box::new(vn), Origin::Calendar)),
                    doing: match mark {
                        Mark::Coming => Doing::default(),
                        _ => self.vn_doing(of.id),
                    },
                },
            );
        }
    }

    // ── The view ──────────────────────────────────────────────────────

    /// An entry on its day of the week shown.
    fn place(&self, v: &mut CalendarView, e: Entry) {
        let Some(day) = day_of(e.at) else { return };
        if let Some(d) = v.days.iter_mut().find(|d| d.date == day) {
            d.entries.push(e);
        }
    }

    /// The calendar of the kind shown, its week's days filled in.
    pub(super) fn calendar_view(&self) -> CalendarView {
        let kind = self.kind();
        let week = self.calendar.week;
        let today = Local::now().date_naive();
        let mut v = CalendarView {
            kind,
            week,
            range: range_of(week),
            whose: String::new(),
            state: None,
            notes: Vec::new(),
            retry: false,
            days: (0..7)
                .map(|i| {
                    let date = week + Days::new(i);
                    Day {
                        date,
                        today: date == today,
                        entries: Vec::new(),
                    }
                })
                .collect(),
            full: None,
            empty_week: "",
            empty_day: "",
            legend: Vec::new(),
        };
        let now = chrono::Utc::now().timestamp();
        match kind {
            MediaKind::Anime => self.anime_view(&mut v, now),
            MediaKind::Manga => self.manga_view(&mut v),
            MediaKind::VisualNovel => self.vn_view(&mut v, today),
            MediaKind::Novel => {}
        }
        for d in &mut v.days {
            d.entries.sort_by_key(|e| e.at);
        }
        v
    }
}

/// Each kind's calendar, read (nothing is fetched): last week's and the
/// week after next's (returned). Tests and screenshots.
///
/// - Anime: "Lamp Street" in the library (episode 3 watched here, 4 marked
///   not watched by hand) and on your list at 5; "Night Tide" on it at 2;
///   "Paper Moon" on no list.
/// - Manga: "Ink Road" read to chapter 9 (your list says), its chapters 8,
///   9 and 10 out last week; "Night Tide" not on MangaDex.
/// - Visual novels: "Lamp Street" in the library (not finished), "Night
///   Tide" finished on your VNDB list, "Paper Moon" dropped on it.
#[cfg(test)]
pub(super) fn pretend_calendars(app: &mut App, root: &std::path::Path) -> (NaiveDate, NaiveDate) {
    use crate::tracking::Entry as Listed;
    let this = app.calendar.week;
    let (past, ahead) = (this - Days::new(7), this + Days::new(14));
    // Noon on a week's `n`th day.
    let noon = |week: NaiveDate, n: u64| midnight(week + Days::new(n)) + 12 * 3600;
    let listed = |status, progress| Listed {
        status,
        score: 0.0,
        progress,
        ..Default::default()
    };

    let show = |id: u64, title: &str| Media {
        id,
        english: Some(title.into()),
        episodes: Some(12),
        ..Default::default()
    };
    app.tracking.pretend_lists(HashMap::from([
        (1, listed(Status::Watching, 5)),
        (2, listed(Status::Watching, 2)),
    ]));
    let mut lamp: crate::library::Series =
        serde_json::from_value(serde_json::json!({"anilist_id": 1, "folder": "/x"})).unwrap();
    lamp.watched.insert(
        3,
        crate::library::Watch {
            position: 1400.0,
            duration: 1420.0,
            done: true,
            at: 0,
        },
    );
    lamp.marks.insert(4, false);
    app.library.series.push(lamp);
    let airing = |at, episode, media| Airing { at, episode, media };
    let ready = |list| (Loaded::Ready(list), Instant::now());
    app.calendar.weeks.insert(
        past,
        ready(vec![
            airing(noon(past, 0), 3, show(1, "Lamp Street")),
            airing(noon(past, 1), 4, show(1, "Lamp Street")),
            airing(noon(past, 2), 5, show(1, "Lamp Street")),
            airing(noon(past, 2) + 60, 3, show(2, "Night Tide")),
            airing(noon(past, 3), 1, show(3, "Paper Moon")),
        ]),
    );
    let next = vec![airing(noon(ahead, 4), 6, show(2, "Night Tide"))];
    app.calendar.weeks.insert(ahead, ready(next));

    for (id, title) in [(30, "Ink Road"), (31, "Night Tide")] {
        let m = Media {
            id,
            english: Some(title.into()),
            ..Default::default()
        };
        app.manga.library.add(&m, &root.join("Manga"));
    }
    app.tracking.manga_lists.insert(
        Service::AniList,
        HashMap::from([(30, listed(Status::Watching, 9))]),
    );
    let ch = |n: &str| Chapter {
        id: format!("c{n}"),
        number: Some(n.into()),
        ..Default::default()
    };
    let chapters = vec![
        (ch("10"), noon(past, 4) + 60),
        (ch("9"), noon(past, 4)),
        (ch("8"), noon(past, 1)),
    ];
    let now = Instant::now();
    app.calendar
        .manga
        .insert(30, (Loaded::Ready(Some(chapters)), now));
    app.calendar.manga.insert(31, (Loaded::Ready(None), now));

    let vn = vndb::Vn {
        id: 17,
        title: "Lamp Street".into(),
        ..Default::default()
    };
    app.vn.library.add(&vn, vec![], &root.join("Visual novels"));
    for (id, label) in [(18, Label::Finished), (19, Label::Dropped)] {
        let entry = vndb::ListEntry {
            label: Some(label),
            ..Default::default()
        };
        app.vn.list.insert(id, entry);
    }
    let release = |of: u32, title: &str, day: NaiveDate| vndb::Dated {
        release: vndb::Release {
            id: of * 10,
            title: title.into(),
            released: Some(day.to_string()),
            languages: vec!["en".into()],
            platforms: vec!["win".into()],
            ..Default::default()
        },
        // (Not in the library: VNDB's title for it.)
        vns: vec![vndb::DatedVn {
            id: of,
            title: "Night Tide".into(),
            cover: None,
            cover_sexual: 0.0,
        }],
    };
    let week = |list| VnWeek {
        loaded: Loaded::Ready(list),
        at: now,
        ids: vec![17, 18],
    };
    app.calendar.vn.insert(
        (past, false),
        week(vec![
            release(17, "Lamp Street: English", past + Days::new(2)),
            release(18, "Night Tide: Steam", past + Days::new(2)),
        ]),
    );
    let next = vec![release(18, "Night Tide: Switch", ahead + Days::new(3))];
    app.calendar.vn.insert((ahead, false), week(next));
    (past, ahead)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dropped_on_either_list_is_not_yours() {
        use Status::*;
        assert!(still_yours([Watching].into_iter()));
        assert!(still_yours([Watching, Planning].into_iter()));
        assert!(!still_yours([Watching, Dropped].into_iter()));
        assert!(!still_yours([Dropped, Watching].into_iter()));
        assert!(!still_yours([].into_iter()), "on no list");
    }

    #[test]
    fn weeks_start_on_monday() {
        let day = |d| NaiveDate::from_ymd_opt(2026, 11, d).unwrap();
        assert_eq!(monday_of(day(22)), day(16), "a Sunday");
        assert_eq!(monday_of(day(16)), day(16));
        assert_eq!(midnight(day(17)) - midnight(day(16)), 86_400);
        assert_eq!(range_of(day(16)), "16 – 22 November 2026");
        assert_eq!(range_of(day(30)), "30 Nov – 6 Dec 2026");
    }

    /// Seen, out and not seen, and still to come look different; what
    /// isn't yours is only out or to come.
    #[test]
    fn marks() {
        assert_eq!(Mark::of(Some(true), true), Mark::Seen);
        assert_eq!(Mark::of(Some(false), true), Mark::New);
        assert_eq!(Mark::of(Some(false), false), Mark::Coming);
        assert_eq!(Mark::of(None, true), Mark::Out);
        assert_eq!(Mark::of(None, false), Mark::Coming);
        assert_eq!(Mark::of(Some(true), false), Mark::Coming, "not out yet");
    }

    /// Each kind's calendar says what you've seen as the library does:
    /// anime by your marks, what was watched here and your lists'
    /// progress; manga by what was read (your lists' chapters too);
    /// visual novels by VNDB's Finished. What's out and not seen yet, and
    /// what's still to come, look different.
    #[test]
    fn each_kind_marks_what_you_have_seen() {
        let dir = tempfile::tempdir().unwrap();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let mut app = App::create(
            rt.handle().clone(),
            dir.path().join("state"),
            crate::app::Waker::new(|| {}, |_| {}),
        );
        let (past, ahead) = pretend_calendars(&mut app, dir.path());
        let seen = |app: &App| -> Vec<(String, String, Mark, Option<String>)> {
            let v = app.calendar_view();
            (v.days.iter().flat_map(|d| &d.entries))
                .map(|e| (e.title.clone(), e.what.clone(), e.mark, e.badge.clone()))
                .collect()
        };
        let said = |t: &str, w: &str, m: Mark, b: Option<&str>| {
            (t.to_owned(), w.to_owned(), m, b.map(str::to_owned))
        };

        // Anime.
        app.calendar.week = past;
        assert_eq!(
            seen(&app),
            [
                said("Lamp Street", "Ep 3 of 12", Mark::Seen, Some("✓ Watched")),
                said("Lamp Street", "Ep 4 of 12", Mark::New, Some("Not watched")),
                said("Lamp Street", "Ep 5 of 12", Mark::Seen, Some("✓ Watched")),
                said("Night Tide", "Ep 3 of 12", Mark::New, Some("Not watched")),
            ],
            "on no list: not yours"
        );
        app.set_calendar_full(true);
        assert!(
            seen(&app).contains(&said("Paper Moon", "Ep 1 of 12", Mark::Out, None)),
            "everything's: out, neither seen nor not"
        );
        app.set_calendar_full(false);
        app.calendar.week = ahead;
        let coming = said("Night Tide", "Ep 6 of 12", Mark::Coming, Some("Upcoming"));
        assert_eq!(seen(&app), [coming]);

        // Manga.
        app.settings.kind = MediaKind::Manga;
        app.calendar.week = past;
        assert_eq!(
            seen(&app),
            [
                said("Ink Road", "Ch 8", Mark::Seen, Some("✓ Read")),
                said("Ink Road", "Ch 9–10", Mark::New, Some("1 of 2 read")),
            ]
        );
        let notes = app.calendar_view().notes;
        assert!(
            notes
                .iter()
                .any(|n| n.contains("Not on MangaDex: “Night Tide”")),
            "{notes:?}"
        );

        // Visual novels.
        app.settings.kind = MediaKind::VisualNovel;
        assert_eq!(app.calendar_vns(), [17, 18], "not the dropped one");
        let (lamp, night) = ("Lamp Street: English", "Night Tide: Steam");
        assert_eq!(
            seen(&app),
            [
                said("Lamp Street", lamp, Mark::New, Some("Not finished")),
                said("Night Tide", night, Mark::Seen, Some("✓ Finished")),
            ]
        );
        app.calendar.week = ahead;
        let coming = said(
            "Night Tide",
            "Night Tide: Switch",
            Mark::Coming,
            Some("Upcoming"),
        );
        assert_eq!(seen(&app), [coming]);
        // One only for adults: not with 18+ off.
        app.vn.library.items[0].vn.adults_only = Some(true);
        let id = app.vn.library.items[0].vn.id;
        assert!(!app.calendar_vns().contains(&id), "18+ off");
        app.set_adult(true);
        assert_eq!(app.calendar_vns(), [17, 18]);
    }

    /// The sites' dates, however they write them.
    #[test]
    fn sites_dates() {
        assert_eq!(
            published_at("2024-09-07T17:04:15.717Z"),
            Some(1_725_728_655)
        );
        assert_eq!(published_at("2031-01-02 03:04:05+00"), Some(1_925_089_445));
        assert_eq!(published_at("2031-01-02T03:04:05"), Some(1_925_089_445));
        assert_eq!(published_at("4 years ago"), None);
    }

    #[test]
    fn chapters_and_releases_said() {
        let c = |n: Option<&str>| Chapter {
            id: "x".into(),
            number: n.map(str::to_owned),
            ..Default::default()
        };
        let (a, b, d) = (c(Some("50")), c(Some("52")), c(None));
        assert_eq!(chapters_said(&[&a]), "Ch 50");
        assert_eq!(chapters_said(&[&a, &b]), "Ch 50–52");
        assert_eq!(chapters_said(&[&d]), "Oneshot");
        let r = vndb::Release {
            patch: true,
            languages: vec!["en".into()],
            platforms: vec!["win".into(), "lin".into()],
            ..Default::default()
        };
        assert_eq!(release_said(&r), "Patch · EN · Windows, Linux");
        let r = vndb::Release {
            languages: ["ja", "en", "zh-Hans", "ko", "es"]
                .map(String::from)
                .to_vec(),
            minage: Some(18),
            ..Default::default()
        };
        assert_eq!(release_said(&r), "Release · JA, EN, ZH-HANS, +2 · 18+");
        assert_eq!(vndb_language("eng"), "en");
        assert_eq!(vndb_language("spa"), "es");
    }
}
