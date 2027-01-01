//! A watch party's waiting room: the chat, and the queue (what's watched
//! next). Everyone's in it as soon as they join, whatever's playing.
//!
//! The host's app keeps both, and tells the others: a member's line goes to
//! the host, who sends it to everyone (the member too, so all see the same
//! lines in the same order). A member asks for episodes to be queued; the
//! host adds them, or doesn't. Each app says whether it has what's queued,
//! so everyone sees who's ready for it, and can download it before it's on.
//!
//! What others send is words and AniList IDs only: covers, and whether
//! something's 18+, are asked of AniList here.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use super::calendar_do::{Doing, Quick};
use super::party_ui::{PartyAction, PartyMsg, Role, have_text, join_names};
use super::{Action, App, Msg, TRAILER};
use crate::browse::Media;
use crate::party::{self, Episode, HOST, Have, Line, MemberId, Queued, ROOM, ToHost, ToMember};

/// How many lines of chat are kept.
const LINES: usize = 200;
/// How many episodes can be queued (asked for included).
const QUEUE: usize = 100;
/// How many of those one member can have asked for.
const ASKS: usize = 30;
/// AniList didn't answer: asked again after this.
const RETRY: Duration = Duration::from_secs(60);
/// How many releases are looked for at once, downloading what's queued.
const FINDING: usize = 3;
/// Someone's lines this close together (seconds) are under one name.
const TOGETHER: u64 = 5 * 60;
/// The longest a line is in a note (characters).
const NOTE: usize = 120;

#[derive(Default)]
pub(crate) struct Room {
    /// What's been said, and the party's news.
    pub(crate) lines: Vec<Line>,
    /// What's queued, in order, then what's been asked for.
    pub(crate) queue: Vec<Queued>,
    /// What you're typing.
    pub(crate) draft: String,
    /// Lines said since the chat was last on screen.
    pub(crate) unread: usize,
    /// The chat's on screen.
    looking: bool,
    /// The phone's page is on its chat (not on what's watched).
    pub(crate) chat_tab: bool,
    /// Said since the phone's player last looked, to be shown over it.
    notes: Vec<String>,
    /// The last line of the chat put in a note (gone once the chat's seen).
    noted: String,
    /// What's queued, as AniList has it, by its ID; those being asked for;
    /// when that last didn't work.
    media: HashMap<u64, Media>,
    asking: HashSet<u64>,
    failed: Option<Instant>,
    /// To be downloaded, a few at a time.
    get: Vec<(u64, u32)>,
    /// Those that have been: each once, when it's done for you. (With
    /// whether it was on your servers: once it is, it's saved from there.)
    tried: HashSet<(u64, u32, bool)>,
    /// The host: the last number given to a line, or to something queued.
    last: u64,
    /// The host: who has what's changed since the queue was last sent.
    dirty: bool,
    /// A member: what you've told the host you have of what's queued.
    told: HashMap<u64, Have>,
}

impl Room {
    /// What's queued is of, as AniList has it.
    pub(super) fn titles(&self) -> impl Iterator<Item = &Media> {
        self.media.values()
    }
}

/// Something queued, as it's shown.
pub(crate) struct QueueRow {
    pub(crate) id: u64,
    pub(crate) title: String,
    /// "Episode 3" (none: a film).
    pub(crate) which: Option<String>,
    pub(crate) cover: Option<String>,
    /// "Added by Mai", "Mai asks for this".
    pub(crate) by: String,
    /// You added it, or asked for it.
    pub(crate) yours: bool,
    /// The host hasn't said yes yet.
    pub(crate) asked: bool,
    /// "Everyone has it", "1 of 3 have it · Mai 45%".
    pub(crate) who: String,
    /// Everyone has it.
    pub(crate) ready: bool,
    /// Whether you have it.
    pub(crate) have: Have,
    /// Downloading it: the button, and how that's going.
    pub(super) doing: Doing,
}

/// A line of the chat, as it's shown.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ChatRow {
    /// Whose it is, above the first of theirs.
    pub(crate) name: Option<String>,
    /// Yours.
    pub(crate) you: bool,
    /// Nobody said it: it's the party's news.
    pub(crate) news: bool,
    pub(crate) text: String,
    /// "21:04", by your clock.
    pub(crate) time: String,
}

/// Put what someone has with the rest (`Missing`: not said). Whether it's
/// different.
fn set_have(all: &mut Vec<(MemberId, Have)>, who: MemberId, have: Have) -> bool {
    match (all.iter().position(|h| h.0 == who), have) {
        (None, Have::Missing) => false,
        (None, _) => {
            all.push((who, have));
            all.sort_by_key(|h| h.0);
            true
        }
        (Some(i), Have::Missing) => {
            all.remove(i);
            true
        }
        (Some(i), _) => std::mem::replace(&mut all[i].1, have) != have,
    }
}

/// How getting something of the party's is going, in words, and their tone
/// (none: not yet, and nothing in the way).
pub(super) fn going(have: Have, doing: &Doing) -> Option<(String, &'static str)> {
    match have {
        Have::Ready => Some(("✓ You have it".to_owned(), "good")),
        Have::Downloading(_) => {
            let state = doing.state.clone();
            Some((state.unwrap_or_else(|| have_text(have)), "accent"))
        }
        Have::Missing => (doing.state.clone()).map(|s| match doing.failed {
            Some(_) => (s, "error"),
            None => (s, "muted"),
        }),
    }
}

/// How far along a download is, in whole hundredths (so it isn't said
/// again for less).
fn rounded(have: Have) -> Have {
    match have {
        Have::Downloading(Some(f)) => {
            Have::Downloading(Some((f.clamp(0.0, 1.0) * 100.0).floor() / 100.0))
        }
        other => other,
    }
}

/// [1, 2, 3, 5] -> "1–3, 5"
fn numbers(mut all: Vec<u32>) -> String {
    all.sort_unstable();
    all.dedup();
    let mut runs: Vec<(u32, u32)> = Vec::new();
    for n in all {
        match runs.last_mut() {
            Some((_, to)) if *to + 1 == n => *to = n,
            _ => runs.push((n, n)),
        }
    }
    let said = runs.into_iter().map(|(from, to)| match to - from {
        0 => from.to_string(),
        1 => format!("{from}, {to}"),
        _ => format!("{from}–{to}"),
    });
    said.collect::<Vec<_>>().join(", ")
}

/// Whether an episode's out, as far as AniList knows.
fn out(m: &Media, episode: u32) -> bool {
    m.status.as_deref() != Some("NOT_YET_RELEASED")
        && m.next_airing.is_none_or(|(next, _)| episode < next)
}

fn is(e: &Episode, key: (u64, u32)) -> bool {
    (e.series, e.episode) == key
}

fn now() -> u64 {
    chrono::Utc::now().timestamp().max(0) as u64
}

impl App {
    /// Whether your party has a chat and a queue (a host's app from before
    /// them hasn't).
    pub(crate) fn party_has_room(&self) -> bool {
        match &self.party.role {
            Some(Role::Host(_)) => true,
            Some(Role::Member(m)) => m.joined().is_none_or(|j| j.version >= ROOM),
            None => false,
        }
    }

    /// Members whose apps are from before the chat and the queue: they see
    /// neither.
    pub(crate) fn party_without_room(&self) -> Vec<String> {
        let old = |m: &&party::Member| m.id != HOST && m.version < ROOM;
        match &self.party.role {
            Some(Role::Host(h)) => (h.members.values().filter(old))
                .map(|m| m.name.clone())
                .collect(),
            Some(Role::Member(s)) if self.party_has_room() => (s.members.iter().filter(old))
                .map(|m| m.name.clone())
                .collect(),
            _ => Vec::new(),
        }
    }

    /// Your number in the party.
    fn party_you(&self) -> MemberId {
        match &self.party.role {
            Some(Role::Member(m)) => m.you,
            _ => HOST,
        }
    }

    pub(crate) fn party_hosting(&self) -> bool {
        matches!(self.party.role, Some(Role::Host(_)))
    }

    // ── The chat ──────────────────────────────────────────────────────

    /// The chat's on screen (or isn't): what's said there is read.
    pub(crate) fn party_look(&mut self, looking: bool) {
        let room = &mut self.party.room;
        room.looking = looking;
        if looking && room.unread > 0 {
            room.unread = 0;
            if (self.status.as_ref()).is_some_and(|s| s.text == room.noted) {
                self.status = None;
            }
        }
    }

    /// How many lines you haven't seen.
    pub(crate) fn party_unread(&self) -> usize {
        self.party.room.unread
    }

    /// The host: a line for everyone (`from`: none, it's news).
    fn room_line(&mut self, from: Option<(MemberId, String)>, text: String) {
        let Some(Role::Host(h)) = &self.party.role else {
            return;
        };
        let room = &mut self.party.room;
        room.last += 1;
        let (from, name) = match from {
            Some((id, name)) => (Some(id), name),
            None => (None, String::new()),
        };
        let line = Line {
            id: room.last,
            from,
            name,
            text,
            at: now(),
        };
        if let Some(hosting) = h.hosting() {
            hosting.send_all(ToMember::Chat(vec![line.clone()]));
        }
        self.room_lines(vec![line]);
    }

    /// The host: the party's news, in its chat.
    pub(super) fn room_news(&mut self, text: impl Into<String>) {
        self.room_line(None, text.into());
    }

    /// Lines, as they come: each once, in order.
    pub(super) fn room_lines(&mut self, lines: Vec<Line>) {
        let you = self.party_you();
        let room = &mut self.party.room;
        // (What was said before you came is all at once: not new.)
        let new = lines.len() == 1;
        let mut note = None;
        for line in lines {
            if room.lines.iter().any(|l| l.id == line.id) {
                continue;
            }
            let Some(text) = party::clean_text(&line.text) else {
                continue;
            };
            let name = match line.from {
                Some(_) => party::clean_name(&line.name),
                None => String::new(),
            };
            if new && !room.looking && line.from.is_some_and(|id| id != you) {
                room.unread += 1;
                let mut said: String = text.chars().take(NOTE).collect();
                if said.len() < text.len() {
                    said.push('…');
                }
                note = Some(format!("{name}: {said}"));
            }
            let at = room.lines.partition_point(|l| l.id < line.id);
            room.lines.insert(at, Line { text, name, ..line });
        }
        let over = room.lines.len().saturating_sub(LINES);
        room.lines.drain(..over);
        if let Some(note) = note {
            room.noted.clone_from(&note);
            self.room_note(note);
        }
    }

    /// Say something to you: in the app, and over the phone's player.
    pub(super) fn room_note(&mut self, text: String) {
        let notes = &mut self.party.room.notes;
        notes.push(text.clone());
        let over = notes.len().saturating_sub(5);
        notes.drain(..over);
        self.set_info(text);
    }

    /// What's to be shown over the phone's player since it last looked.
    pub(crate) fn party_notes(&mut self) -> Vec<String> {
        std::mem::take(&mut self.party.room.notes)
    }

    /// The chat, as it's shown.
    pub(crate) fn chat_rows(&self) -> Vec<ChatRow> {
        let you = self.party_you();
        let mut before: Option<&Line> = None;
        let mut rows = Vec::new();
        for line in &self.party.room.lines {
            let first = before.is_none_or(|b| {
                b.from != line.from || b.name != line.name || line.at.abs_diff(b.at) > TOGETHER
            });
            before = Some(line);
            let time = chrono::DateTime::from_timestamp(line.at as i64, 0)
                .map(|t| t.with_timezone(&chrono::Local).format("%H:%M").to_string())
                .unwrap_or_default();
            rows.push(ChatRow {
                name: (first && line.from.is_some()).then(|| line.name.clone()),
                you: line.from == Some(you),
                news: line.from.is_none(),
                text: line.text.clone(),
                time,
            });
        }
        rows
    }

    // ── The queue ─────────────────────────────────────────────────────

    pub(super) fn room_action(&mut self, action: PartyAction) {
        match action {
            // (Kept as it's typed: the party may just have ended.)
            PartyAction::SetDraft(text) if self.party_has_room() => self.party.room.draft = text,
            PartyAction::Say => {
                let Some(text) = party::clean_text(&std::mem::take(&mut self.party.room.draft))
                else {
                    return;
                };
                match &self.party.role {
                    Some(Role::Host(_)) => {
                        let you = (HOST, self.party_name());
                        self.room_line(Some(you), text);
                    }
                    Some(Role::Member(m)) => {
                        if let Some(j) = m.joined() {
                            j.send(ToHost::Say(text));
                        }
                    }
                    None => {}
                }
            }
            PartyAction::Add(episodes) => self.room_add_yours(&episodes),
            PartyAction::Accept(id) => self.room_accept(&[id]),
            PartyAction::AcceptAll => {
                let asked = self.party.room.queue.iter().filter(|q| q.asked);
                let ids: Vec<u64> = asked.map(|q| q.id).collect();
                self.room_accept(&ids);
            }
            PartyAction::Unqueue(id) => {
                let you = self.party_you();
                let hosting = self.party_hosting();
                let queue = &mut self.party.room.queue;
                let before = queue.len();
                // (A member: what's theirs. The host's app does the same.)
                queue.retain(|q| q.id != id || !(hosting || q.by == you));
                if queue.len() == before {
                    return;
                }
                if let Some(Role::Member(m)) = &self.party.role
                    && let Some(j) = m.joined()
                {
                    j.send(ToHost::TakeBack(id));
                }
                self.send_queue();
            }
            PartyAction::Move { id, up } => {
                let queue = &mut self.party.room.queue;
                let Some(at) = queue.iter().position(|q| q.id == id && !q.asked) else {
                    return;
                };
                let Some(to) = (if up { at.checked_sub(1) } else { Some(at + 1) }) else {
                    return;
                };
                if queue.get(to).is_some_and(|q| !q.asked) {
                    queue.swap(at, to);
                    self.send_queue();
                }
            }
            PartyAction::StartQueued(id) => {
                let queued = self.party.room.queue.iter().find(|q| q.id == id);
                if let Some(e) = queued.map(|q| q.episode.clone()) {
                    self.party_choose(e);
                    self.party_action(PartyAction::Start);
                }
            }
            PartyAction::GetQueued => {
                let missing = self.queue_missing();
                let room = &mut self.party.room;
                for key in missing {
                    if !room.get.contains(&key) {
                        room.get.push(key);
                    }
                }
                self.room_get();
            }
            PartyAction::AutoGet(on) => self.settings.party_auto_get = on,
            PartyAction::ChatTab(on) => self.party.room.chat_tab = on,
            _ => {}
        }
    }

    /// The host: tell everyone what's queued.
    pub(super) fn send_queue(&mut self) {
        if let Some(Role::Host(h)) = &self.party.role
            && let Some(hosting) = h.hosting()
        {
            hosting.send_all(ToMember::Queue(self.party.room.queue.clone()));
            self.party.room.dirty = false;
        }
    }

    /// Episodes as they're said: "Night Tide · Episodes 3–5".
    fn episodes_said(&self, episodes: &[Episode]) -> String {
        let mut by_series: Vec<(&Episode, Vec<u32>)> = Vec::new();
        for e in episodes {
            match by_series.iter_mut().find(|(s, _)| s.series == e.series) {
                Some((_, all)) => all.push(e.episode),
                None => by_series.push((e, vec![e.episode])),
            }
        }
        let said = by_series.into_iter().map(|(e, all)| {
            let title = self.queued_title(e);
            if self.party_one_episode(e.series) {
                title
            } else if all.len() == 1 {
                format!("{title} · Episode {}", e.episode)
            } else {
                format!("{title} · Episodes {}", numbers(all))
            }
        });
        said.collect::<Vec<_>>().join(", ")
    }

    /// The series' title: AniList's once it's known (others' apps can say
    /// anything).
    fn queued_title(&self, e: &Episode) -> String {
        match self.party.room.media.get(&e.series) {
            Some(m) => m.title().to_owned(),
            None => e.title.clone(),
        }
    }

    /// Whether it's a film, or the like: which episode isn't said.
    pub(super) fn party_one_episode(&self, series: u64) -> bool {
        match (
            self.library.find(series),
            self.party.room.media.get(&series),
        ) {
            (Some(s), _) => s.one_episode(),
            (None, Some(m)) => self.one_episode(&m.to_anime()),
            (None, None) => false,
        }
    }

    /// The host: put episodes in the queue (`asked`: for the host to say
    /// yes to), those that aren't in it already. Which they are.
    fn room_add(
        &mut self,
        by: (MemberId, String),
        episodes: Vec<Episode>,
        asked: bool,
    ) -> Vec<Episode> {
        let mut added = Vec::new();
        let mut accepted = Vec::new();
        let current = self.party_episode().map(|e| (e.series, e.episode));
        let room = &mut self.party.room;
        for e in episodes.into_iter().filter_map(party::clean_request) {
            let key = (e.series, e.episode);
            if current == Some(key) {
                continue;
            }
            if let Some(q) = room.queue.iter().find(|q| is(&q.episode, key)) {
                // Asked for already, and the host wants it too: accepted.
                if q.asked && !asked {
                    accepted.push(q.id);
                }
                continue;
            }
            let theirs = (room.queue.iter()).filter(|q| q.asked && q.by == by.0);
            if room.queue.len() >= QUEUE || (asked && theirs.count() >= ASKS) {
                break;
            }
            room.last += 1;
            let new = Queued {
                id: room.last,
                episode: e.clone(),
                by: by.0,
                by_name: by.1.clone(),
                asked,
                have: Vec::new(),
            };
            // What's asked for is after what's queued.
            let at = match asked {
                true => room.queue.len(),
                false => room.queue.partition_point(|q| !q.asked),
            };
            room.queue.insert(at, new);
            added.push(e);
        }
        if !accepted.is_empty() {
            self.room_accept(&accepted);
        }
        if !added.is_empty() {
            // (Who has it is looked at right away.)
            self.party.looked = None;
            self.send_queue();
        }
        added
    }

    /// You'd like these queued: the host's are; a member's are asked for.
    fn room_add_yours(&mut self, episodes: &[(u64, u32)]) {
        let episodes: Vec<Episode> = (episodes.iter())
            .map(|(series, n)| self.party_episode_of(*series, *n))
            .filter_map(party::clean_request)
            .collect();
        if !self.party_has_room() || episodes.is_empty() {
            return;
        }
        if self.party_hosting() {
            let you = self.party_name();
            let added = self.room_add((HOST, you.clone()), episodes, false);
            if !added.is_empty() {
                let said = self.episodes_said(&added);
                self.room_news(format!("{you} added {said} to the queue"));
                self.set_info(format!("Added {said} to the queue"));
            }
            return;
        }
        let new: Vec<Episode> = (episodes.into_iter())
            .filter(|e| {
                let key = (e.series, e.episode);
                !(self.party.room.queue.iter().map(|q| &q.episode))
                    .chain(self.party_episode())
                    .any(|q| is(q, key))
            })
            .collect();
        if new.is_empty() {
            return;
        }
        let said = self.episodes_said(&new);
        let host = self.party_host_name().unwrap_or("the host".into());
        if let Some(Role::Member(m)) = &self.party.role
            && let Some(j) = m.joined()
        {
            j.send(ToHost::Request(new));
        }
        self.set_info(format!("Asked {host} to add {said} to the queue"));
    }

    /// The host says yes to these.
    fn room_accept(&mut self, ids: &[u64]) {
        if !self.party_hosting() {
            return;
        }
        let queue = &mut self.party.room.queue;
        let (yes, rest): (Vec<Queued>, Vec<Queued>) =
            (std::mem::take(queue).into_iter()).partition(|q| q.asked && ids.contains(&q.id));
        *queue = rest;
        if yes.is_empty() {
            return;
        }
        let episodes: Vec<Episode> = yes.iter().map(|q| q.episode.clone()).collect();
        let at = queue.partition_point(|q| !q.asked);
        queue.splice(
            at..at,
            yes.into_iter().map(|q| Queued { asked: false, ..q }),
        );
        self.send_queue();
        let (you, said) = (self.party_name(), self.episodes_said(&episodes));
        self.room_news(format!("{you} added {said} to the queue"));
    }

    /// The host: something for the chat or the queue from a member.
    pub(super) fn room_said(&mut self, id: MemberId, msg: ToHost) {
        let Some(Role::Host(h)) = &self.party.role else {
            return;
        };
        let Some(name) = h.members.get(&id).map(|m| m.name.clone()) else {
            return;
        };
        match msg {
            ToHost::Say(text) => {
                if let Some(text) = party::clean_text(&text) {
                    self.room_line(Some((id, name)), text);
                }
            }
            ToHost::Request(episodes) => {
                let added = self.room_add((id, name.clone()), episodes, true);
                if !added.is_empty() {
                    let said = self.episodes_said(&added);
                    self.room_news(format!("{name} asks for {said}"));
                    self.room_note(format!("{name} asks for {said}"));
                }
            }
            ToHost::TakeBack(queued) => {
                let queue = &mut self.party.room.queue;
                let before = queue.len();
                queue.retain(|q| q.id != queued || q.by != id);
                if queue.len() != before {
                    self.send_queue();
                }
            }
            ToHost::HaveQueued(all) => {
                let room = &mut self.party.room;
                for (queued, have) in all {
                    if let Some(q) = room.queue.iter_mut().find(|q| q.id == queued) {
                        room.dirty |= set_have(&mut q.have, id, rounded(have));
                    }
                }
            }
            _ => {}
        }
    }

    /// The host: someone's in. What's been said, and what's queued.
    pub(super) fn room_joined(&mut self, id: MemberId, name: &str) {
        let room = &self.party.room;
        if let Some(Role::Host(h)) = &self.party.role
            && let Some(hosting) = h.hosting()
        {
            hosting.send(id, ToMember::Chat(room.lines.clone()));
            hosting.send(id, ToMember::Queue(room.queue.clone()));
        }
        self.room_news(format!("{name} joined"));
    }

    /// The host: someone's gone.
    pub(super) fn room_left(&mut self, id: MemberId, name: &str) {
        let room = &mut self.party.room;
        for q in &mut room.queue {
            room.dirty |= set_have(&mut q.have, id, Have::Missing);
        }
        self.room_news(format!("{name} left"));
    }

    /// A member: what's queued, from the host. What became of what you
    /// asked for is said.
    pub(super) fn room_queue(&mut self, queue: Vec<Queued>) {
        let you = self.party_you();
        let queue: Vec<Queued> = (queue.into_iter().take(QUEUE))
            .filter_map(|q| {
                Some(Queued {
                    episode: party::clean_request(q.episode)?,
                    by_name: party::clean_name(&q.by_name),
                    ..q
                })
            })
            .collect();
        let current = self.party_episode().map(|e| (e.series, e.episode));
        let (mut yes, mut no) = (Vec::new(), Vec::new());
        for old in (self.party.room.queue.iter()).filter(|q| q.asked && q.by == you) {
            match queue.iter().find(|q| q.id == old.id) {
                Some(q) if !q.asked => yes.push(old.episode.clone()),
                Some(_) => {}
                None if current.is_some_and(|c| is(&old.episode, c)) => {}
                None => no.push(old.episode.clone()),
            }
        }
        let new = |q: &Queued| !self.party.room.queue.iter().any(|o| o.id == q.id);
        if queue.iter().any(new) {
            self.party.looked = None;
        }
        self.party.room.queue = queue;
        if !yes.is_empty() {
            let said = self.episodes_said(&yes);
            self.room_note(format!("{said}: added to the queue"));
        } else if !no.is_empty() {
            let said = self.episodes_said(&no);
            self.room_note(format!("{said}: not added to the queue"));
        }
    }

    /// The host: what's played next: the first queued.
    pub(crate) fn party_up_next(&self) -> Option<&Queued> {
        let first = self.party.room.queue.first()?;
        (self.party_hosting() && !first.asked).then_some(first)
    }

    /// The episode's off the queue (it's on now): who has it, as said.
    pub(super) fn room_take(&mut self, series: u64, episode: u32) -> Option<Queued> {
        let queue = &mut self.party.room.queue;
        let at = (queue.iter()).position(|q| is(&q.episode, (series, episode)))?;
        Some(queue.remove(at))
    }

    /// Whether you have something queued, as last counted: it's looked at
    /// for all of them, every second, so their folders aren't read.
    fn room_have(&self, series: u64, episode: u32) -> Have {
        let have = if self.library.find(series).is_some()
            && !self.on_servers(series)
            && self.aside_files(series).is_none()
            && !self.others_have(series, episode)
        {
            let stats = self.pages.stats.get(&series);
            if let Some(f) = stats.and_then(|s| s.progress.get(&episode)) {
                Have::Downloading(Some(*f))
            } else if stats.is_some_and(|s| s.episodes.contains_key(&episode)) {
                Have::Ready
            } else {
                Have::Missing
            }
        } else {
            self.party_have(series, episode)
        };
        // (Its release being looked for: it's on its way.)
        let getting = self.calendar.getting.get(&(series, episode));
        match (have, getting) {
            (Have::Missing, Some(Quick::Finding { .. } | Quick::Started(_))) => {
                Have::Downloading(None)
            }
            _ => rounded(have),
        }
    }

    /// Now and then: whether you have what's queued, told to the party;
    /// what it is, looked up; and downloading it, if that's wanted.
    pub(super) fn room_tick(&mut self) {
        if !self.party_has_room() {
            return;
        }
        self.room_look_up();
        let haves: Vec<(u64, Have)> = (self.party.room.queue.iter())
            .map(|q| (q.id, self.room_have(q.episode.series, q.episode.episode)))
            .collect();
        let room = &mut self.party.room;
        match &self.party.role {
            Some(Role::Host(_)) => {
                for (q, (_, have)) in room.queue.iter_mut().zip(haves) {
                    room.dirty |= set_have(&mut q.have, HOST, have);
                }
                if room.dirty {
                    self.send_queue();
                }
            }
            Some(Role::Member(m)) => {
                room.told.retain(|id, _| haves.iter().any(|h| h.0 == *id));
                let changed: Vec<(u64, Have)> = (haves.into_iter())
                    .filter(|(id, have)| room.told.get(id).copied().unwrap_or_default() != *have)
                    .collect();
                if !changed.is_empty() {
                    room.told.extend(changed.iter().copied());
                    if let Some(j) = m.joined() {
                        j.send(ToHost::HaveQueued(changed));
                    }
                }
            }
            None => {}
        }
        if self.settings.party_auto_get {
            for (series, n) in self.queue_missing() {
                let there = self.has_itself(series, n);
                let room = &mut self.party.room;
                if !room.tried.contains(&(series, n, there)) && !room.get.contains(&(series, n)) {
                    room.get.push((series, n));
                }
            }
        }
        self.room_get();
    }

    /// Ask AniList about what's queued, and what's on.
    fn room_look_up(&mut self) {
        let room = &self.party.room;
        if room.failed.is_some_and(|t| t.elapsed() < RETRY) {
            return;
        }
        let current = self.party_episode().filter(|e| e.episode != TRAILER);
        let ids: HashSet<u64> = (room.queue.iter().map(|q| q.episode.series))
            .chain(current.map(|e| e.series))
            .filter(|id| !room.media.contains_key(id) && !room.asking.contains(id))
            .collect();
        if ids.is_empty() {
            return;
        }
        let (http, seq) = (self.http.clone(), self.party.seq);
        self.party.room.asking.extend(&ids);
        let ids: Vec<u64> = ids.into_iter().collect();
        self.spawn(async move {
            let result = crate::browse::by_ids(&http, &ids).await;
            Msg::Party(PartyMsg::Known {
                seq,
                ids,
                result: result.map_err(|e| format!("{e:#}")),
            })
        });
    }

    /// AniList's answer. (One it doesn't know isn't asked about again.)
    pub(super) fn room_known(&mut self, ids: &[u64], result: Result<Vec<Media>, String>) {
        let room = &mut self.party.room;
        match result {
            Ok(all) => {
                let asked = all.into_iter().filter(|m| ids.contains(&m.id));
                room.media.extend(asked.map(|m| (m.id, m)));
            }
            Err(e) => {
                tracing::info!("what's queued in the party: {e}");
                room.failed = Some(Instant::now());
                room.asking.retain(|id| !ids.contains(id));
            }
        }
    }

    /// Something in the party's queue (or on in it), as AniList has it.
    pub(super) fn party_media(&self, id: u64) -> Option<&Media> {
        self.party.room.media.get(&id)
    }

    /// Whether something 18+ is kept off the screen.
    fn party_hides(&self, m: &Media) -> bool {
        m.adult && !self.adult_on()
    }

    /// Downloading an episode of the party's, here: the button, and how
    /// that's going (nothing until AniList's said what it is).
    pub(super) fn party_doing(&self, series: u64, episode: u32) -> Doing {
        let Some(m) = self.party_media(series) else {
            return Doing::default();
        };
        if !out(m, episode) {
            return Doing {
                state: Some("Not out yet".into()),
                ..Default::default()
            };
        }
        Doing {
            play: None,
            ..self.episode_doing(m, episode)
        }
    }

    /// What's queued (or on) that you can download, and haven't.
    fn queue_missing(&self) -> Vec<(u64, u32)> {
        let queued = self.party.room.queue.iter().filter(|q| !q.asked);
        (self.party_episode().filter(|e| e.episode != TRAILER))
            .into_iter()
            .chain(queued.map(|q| &q.episode))
            .map(|e| (e.series, e.episode))
            .filter(|(series, n)| {
                self.party_media(*series)
                    .is_some_and(|m| !self.party_hides(m))
                    && self.room_have(*series, *n) == Have::Missing
                    && (self.party_doing(*series, *n).get).is_some_and(|g| g.action.is_some())
            })
            .collect()
    }

    /// How many there are to download, when that's worth one button.
    pub(crate) fn queue_to_get(&self) -> Option<usize> {
        let room = &self.party.room;
        let missing = self.queue_missing();
        let n = (missing.iter()).filter(|k| !room.get.contains(k)).count();
        (n > 1).then_some(n)
    }

    /// Download what's wanted of the queue, a few at a time.
    fn room_get(&mut self) {
        while !self.party.room.get.is_empty() {
            let finding = (self.calendar.getting.values())
                .filter(|q| matches!(q, Quick::Finding { .. }))
                .count();
            if finding >= FINDING {
                return;
            }
            let (series, n) = self.party.room.get.remove(0);
            let there = self.has_itself(series, n);
            self.party.room.tried.insert((series, n, there));
            if self.room_have(series, n) != Have::Missing {
                continue;
            }
            if let Some(action) = self.party_doing(series, n).get.and_then(|g| g.action) {
                self.perform(action);
            }
        }
    }

    /// Everyone who's to have something: number and name, you first.
    fn queue_people(&self) -> Vec<(MemberId, String)> {
        let you = self.party_you();
        let mut all: Vec<(MemberId, String)> =
            (self.party_people().into_iter().map(|p| (p.0, p.1))).collect();
        all.sort_by_key(|p| (p.0 != you, p.0));
        all
    }

    /// The queue, as it's shown.
    pub(crate) fn queue_rows(&self) -> Vec<QueueRow> {
        let you = self.party_you();
        let hosting = self.party_hosting();
        let people = self.queue_people();
        let rows = self.party.room.queue.iter().map(|q| {
            let (series, n) = (q.episode.series, q.episode.episode);
            let mine = self.room_have(series, n);
            let have = |id: MemberId| match id == you {
                true => mine,
                false => (q.have.iter())
                    .find(|h| h.0 == id)
                    .map_or(Have::Missing, |h| h.1),
            };
            let ready = people.iter().filter(|p| have(p.0) == Have::Ready).count();
            let who = if people.len() < 2 {
                String::new()
            } else if ready == people.len() {
                "Everyone has it".to_owned()
            } else {
                let mut said = vec![match ready {
                    0 => "Nobody has it yet".to_owned(),
                    n => format!("{n} of {} have it", people.len()),
                }];
                // (Yours is by its button.)
                said.extend(people.iter().filter(|p| p.0 != you).filter_map(
                    |(id, name)| match have(*id) {
                        Have::Downloading(Some(f)) => Some(format!("{name} {:.0}%", f * 100.0)),
                        Have::Downloading(None) => Some(format!("{name} is getting it")),
                        _ => None,
                    },
                ));
                said.join(" · ")
            };
            let yours = q.by == you;
            let by = match (q.asked, yours) {
                (true, true) => "You asked for this".to_owned(),
                (true, false) => format!("{} asks for this", q.by_name),
                (false, true) => "Added by you".to_owned(),
                (false, false) if hosting => format!("Asked for by {}", q.by_name),
                (false, false) => format!("Added by {}", q.by_name),
            };
            let media = self.party_media(series);
            QueueRow {
                id: q.id,
                title: self.queued_title(&q.episode),
                which: self.episode_which(&q.episode),
                cover: media
                    .filter(|m| !self.party_hides(m))
                    .and_then(|m| m.cover.clone()),
                by,
                yours,
                asked: q.asked,
                ready: ready == people.len(),
                who,
                have: mine,
                doing: match mine {
                    Have::Ready => Doing::default(),
                    _ => self.party_doing(series, n),
                },
            }
        });
        rows.collect()
    }

    /// An episode's button to queue it, on its series' page: what it says,
    /// and what it does (none: it's queued). Not in a party with a queue:
    /// there's none.
    pub(crate) fn queue_button(&self, series: u64, n: u32) -> Option<(&'static str, bool)> {
        if !self.party_has_room() || n == TRAILER {
            return None;
        }
        if self.party_episode().is_some_and(|e| is(e, (series, n))) {
            return Some(("In the party", false));
        }
        let queued = self.party.room.queue.iter();
        let mut queued = queued.filter(|q| is(&q.episode, (series, n)));
        Some(match queued.next() {
            Some(q) if !q.asked => ("Queued", false),
            Some(_) if !self.party_hosting() => ("Asked for", false),
            _ => ("+ Queue", true),
        })
    }

    /// Those of a series' episodes that can be queued, for one button (and
    /// what it says).
    pub(super) fn queue_all(&self, series: u64, all: &[u32]) -> Option<(String, Action)> {
        let can = |n: &u32| matches!(self.queue_button(series, *n), Some((_, true)));
        let new: Vec<(u64, u32)> = (all.iter().filter(|n| can(n)))
            .map(|n| (series, *n))
            .take(ASKS)
            .collect();
        (new.len() > 1).then(|| {
            let label = format!("+ Queue ({})", new.len());
            (label, Action::Party(PartyAction::Add(new)))
        })
    }

    /// When the party's episode starts: "once Mai has it".
    pub(crate) fn party_once(&self) -> String {
        let waiting = self.party_waiting_for();
        let has = match &waiting[..] {
            [one] if one != "you" => "has",
            _ => "have",
        };
        format!("once {} {has} it", join_names(&waiting))
    }
}

#[cfg(test)]
mod tests {
    use super::super::party_ui::tests::{host, member};
    use super::*;

    fn episode(series: u64, n: u32) -> Episode {
        Episode {
            series,
            episode: n,
            title: match series {
                5 => "Night Tide".into(),
                _ => "Paper Harbour".into(),
            },
            trailer: None,
        }
    }

    fn app(dir: &std::path::Path) -> (App, tokio::runtime::Runtime) {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        let waker = super::super::Waker::new(|| {}, |_| {});
        let mut app = App::create(rt.handle().clone(), dir.join("state"), waker);
        app.settings.library_dir = dir.join("library");
        app.settings.download_dir = dir.join("downloads");
        app.settings.party_name = "Ren".into();
        (app, rt)
    }

    /// The queue as "Night Tide 3", asked for with a "?".
    fn queue(app: &App) -> Vec<String> {
        (app.party.room.queue.iter())
            .map(|q| {
                let asked = if q.asked { "?" } else { "" };
                format!("{} {}{asked}", q.episode.title, q.episode.episode)
            })
            .collect()
    }

    fn said(app: &App) -> Vec<String> {
        let lines = app.party.room.lines.iter();
        lines.map(|l| format!("{}: {}", l.name, l.text)).collect()
    }

    #[test]
    fn numbers_are_said_in_runs() {
        assert_eq!(numbers(vec![3]), "3");
        assert_eq!(numbers(vec![4, 3]), "3, 4");
        assert_eq!(numbers(vec![1, 2, 3, 5, 8, 9]), "1–3, 5, 8, 9");
    }

    /// Asked for by a member, added by the host: in order, once each, and
    /// what's asked for after what's queued.
    #[test]
    fn a_queue_of_what_was_asked_for() {
        let dir = tempfile::tempdir().unwrap();
        let (mut app, _rt) = app(dir.path());
        app.party.role = Some(Role::Host(host(&[(1, "Mai")])));
        app.room_said(1, ToHost::Request(vec![episode(5, 1), episode(5, 2)]));
        assert_eq!(queue(&app), ["Night Tide 1?", "Night Tide 2?"]);
        assert_eq!(app.party_up_next().map(|q| q.id), None);
        // Asked for twice, a trailer, or by nobody who's here: not added.
        app.room_said(1, ToHost::Request(vec![episode(5, 2), episode(5, TRAILER)]));
        app.room_said(7, ToHost::Request(vec![episode(6, 1)]));
        assert_eq!(queue(&app).len(), 2);
        // The host's own go before; one asked for that the host adds too
        // is accepted.
        app.room_add((HOST, "Ren".into()), vec![episode(6, 1)], false);
        assert_eq!(
            queue(&app),
            ["Paper Harbour 1", "Night Tide 1?", "Night Tide 2?"]
        );
        app.room_add((HOST, "Ren".into()), vec![episode(5, 2)], false);
        assert_eq!(
            queue(&app),
            ["Paper Harbour 1", "Night Tide 2", "Night Tide 1?"]
        );
        assert_eq!(app.party.room.queue[1].by_name, "Mai");
        // Moved among what's queued, never past it.
        let id = |app: &App, i: usize| app.party.room.queue[i].id;
        let (first, second, asked) = (id(&app, 0), id(&app, 1), id(&app, 2));
        let moved = |id, up| PartyAction::Move { id, up };
        app.party_action(moved(second, true));
        assert_eq!(id(&app, 0), second);
        app.party_action(moved(second, true));
        app.party_action(moved(first, false));
        app.party_action(moved(asked, true));
        assert_eq!([id(&app, 0), id(&app, 1)], [second, first]);
        assert_eq!(app.party_up_next().map(|q| q.id), Some(second));
        // A member takes back their own, not the host's.
        app.room_said(1, ToHost::TakeBack(first));
        app.room_said(1, ToHost::TakeBack(asked));
        assert_eq!(queue(&app), ["Night Tide 2", "Paper Harbour 1"]);
        assert_eq!(
            said(&app),
            [
                ": Mai asks for Night Tide · Episodes 1, 2",
                ": Ren added Night Tide · Episode 2 to the queue"
            ]
        );
    }

    /// One member can't fill the queue.
    #[test]
    fn a_member_asks_for_so_many() {
        let dir = tempfile::tempdir().unwrap();
        let (mut app, _rt) = app(dir.path());
        app.party.role = Some(Role::Host(host(&[(1, "Mai"), (2, "Sora")])));
        let all = |s| (1..200).map(|n| episode(s, n)).collect::<Vec<_>>();
        app.room_said(1, ToHost::Request(all(5)));
        assert_eq!(app.party.room.queue.len(), ASKS);
        app.room_said(2, ToHost::Request(all(6)));
        assert_eq!(app.party.room.queue.len(), 2 * ASKS);
        app.room_add((HOST, "Ren".into()), all(8), false);
        assert_eq!(app.party.room.queue.len(), QUEUE);
    }

    /// What's said is one line, kept to so many; lines that come twice are
    /// there once, in order.
    #[test]
    fn the_chat_keeps_the_last_lines() {
        let dir = tempfile::tempdir().unwrap();
        let (mut app, _rt) = app(dir.path());
        app.party.role = Some(Role::Host(host(&[(1, "Mai")])));
        app.room_said(1, ToHost::Say("  hello\nthere ".into()));
        app.room_said(1, ToHost::Say(" \n".into()));
        assert_eq!(said(&app), ["Mai: hello there"]);
        assert_eq!(app.party_unread(), 1);
        let status = |app: &App| app.status.as_ref().map(|s| s.text.clone());
        assert_eq!(status(&app).as_deref(), Some("Mai: hello there"));
        assert_eq!(app.party_notes(), ["Mai: hello there"]);
        // On screen: read as it comes.
        app.party_look(true);
        assert_eq!((app.party_unread(), status(&app)), (0, None));
        app.room_said(1, ToHost::Say("still here".into()));
        assert_eq!(app.party_unread(), 0);
        app.party_look(false);
        // Your own is never new to you.
        app.party_action(PartyAction::SetDraft("hi".into()));
        app.party_action(PartyAction::Say);
        assert_eq!((app.party_unread(), &*app.party.room.draft), (0, ""));
        assert_eq!(said(&app).last().unwrap(), "Ren: hi");
        for i in 0..LINES {
            app.room_said(1, ToHost::Say(format!("line {i}")));
        }
        assert_eq!(app.party.room.lines.len(), LINES);
        assert_eq!(app.party.room.lines[0].text, "line 0");

        // A member, from the host: what was said before isn't new.
        app.party.room = Room::default();
        app.party.role = Some(Role::Member(member(None)));
        let line = |id, from, text: &str| Line {
            id,
            from,
            name: "Ren".into(),
            text: text.into(),
            at: 1_800_000_000 + id,
        };
        app.room_lines(vec![line(3, Some(0), "three")]);
        app.room_lines(vec![line(1, Some(0), "one"), line(3, Some(0), "three")]);
        app.room_lines(vec![line(4, None, "news")]);
        app.room_lines(vec![line(5, Some(1), "yours")]);
        let texts: Vec<_> = app.party.room.lines.iter().map(|l| &*l.text).collect();
        assert_eq!(texts, ["one", "three", "news", "yours"]);
        assert_eq!(app.party_unread(), 1);
        // Under one name while it's the same person.
        let rows = app.chat_rows();
        let names: Vec<_> = rows.iter().map(|r| r.name.as_deref()).collect();
        assert_eq!(names, [Some("Ren"), None, None, Some("Ren")]);
        assert_eq!(
            rows.iter().map(|r| (r.you, r.news)).collect::<Vec<_>>(),
            [(false, false), (false, false), (false, true), (true, false)]
        );
    }

    /// Who has what's queued, as everyone's told; and what a member hears
    /// of what they asked for.
    #[test]
    fn who_has_what_is_queued() {
        let dir = tempfile::tempdir().unwrap();
        let (mut app, _rt) = app(dir.path());
        app.party.role = Some(Role::Host(host(&[(1, "Mai"), (2, "Sora")])));
        app.room_add((HOST, "Ren".into()), vec![episode(5, 3)], false);
        let id = app.party.room.queue[0].id;
        assert_eq!(app.queue_rows()[0].who, "Nobody has it yet");
        app.room_said(
            1,
            ToHost::HaveQueued(vec![(id, Have::Ready), (99, Have::Ready)]),
        );
        let some = Have::Downloading(Some(0.456));
        app.room_said(2, ToHost::HaveQueued(vec![(id, some)]));
        assert_eq!(app.queue_rows()[0].who, "1 of 3 have it · Sora 45%");
        assert!(app.party.room.dirty, "to be told");
        app.room_left(2, "Sora");
        assert_eq!(app.party.room.queue[0].have, [(1, Have::Ready)]);

        // A member's: theirs was added; another's wasn't theirs.
        app.party.room = Room::default();
        app.party.role = Some(Role::Member(member(None)));
        let queued = |id, n, by, asked| Queued {
            id,
            episode: episode(5, n),
            by,
            by_name: "Mai".into(),
            asked,
            have: vec![],
        };
        app.room_queue(vec![queued(1, 1, 1, true), queued(2, 2, 2, true)]);
        assert!(app.party_notes().is_empty());
        assert_eq!(app.queue_button(5, 1), Some(("Asked for", false)));
        assert_eq!(app.queue_button(5, 3), Some(("+ Queue", true)));
        app.room_queue(vec![queued(1, 1, 1, false)]);
        assert_eq!(
            app.party_notes(),
            ["Night Tide · Episode 1: added to the queue"]
        );
        assert_eq!(app.queue_button(5, 1), Some(("Queued", false)));
        app.room_queue(vec![queued(1, 1, 1, false), queued(3, 3, 1, true)]);
        app.room_queue(vec![queued(1, 1, 1, false)]);
        assert_eq!(
            app.party_notes(),
            ["Night Tide · Episode 3: not added to the queue"]
        );
        // Taken back by you: nothing's said.
        app.room_queue(vec![queued(4, 4, 1, true)]);
        app.party_action(PartyAction::Unqueue(4));
        app.room_queue(vec![]);
        assert!(app.party_notes().is_empty());
    }
}
