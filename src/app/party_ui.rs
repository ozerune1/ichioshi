//! A watch party in the app (`crate::party`): hosting one or joining one,
//! who has the episode, and this app's player kept with the host's. (Its
//! chat and its queue are in `party_room`.)
//!
//! Only the host controls playback. The host's player says where it is;
//! a member's player follows it (opened, paused, played and moved by the
//! party), and a member's pause asks the host instead. Nothing starts until
//! everyone has the episode on disk.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use super::watching::episode_files;
use super::{App, Msg};
use crate::party::{
    self, Ask, Episode, HOST, Have, HostEvent, Hosting, Joined, Member, MemberEvent, MemberId,
    Playback, ToHost, ToMember,
};

/// How far (seconds) a member's player may be from the host's before
/// it's moved.
const DRIFT: f64 = 1.0;
/// The host says where its player is at least this often.
const HEARTBEAT: Duration = Duration::from_secs(3);
/// After telling the player something, give it this long to do it.
const SETTLE: Duration = Duration::from_millis(1500);
/// A player opening (the phone's takes a moment).
const OPENING: Duration = Duration::from_secs(6);
/// How often whether you have the episode is looked at.
const LOOK: Duration = Duration::from_secs(1);
/// On to another episode: how long the player's left on the one before, in
/// case the new one starts in a moment (everyone has it).
const GRACE: Duration = Duration::from_secs(4);
/// The host's player is on its way to the episode chosen (one that's
/// streamed takes a while to open): what it's still on isn't the party's.
const CHANGING: Duration = Duration::from_secs(20);

#[derive(Default)]
pub(crate) struct PartyState {
    pub(crate) role: Option<Role>,
    /// The code typed in, to join with.
    pub(crate) code: String,
    /// Starting a party, or joining one.
    pub(crate) busy: bool,
    /// Why the last try didn't work.
    pub(crate) error: Option<String>,
    pub(super) seq: u64,
    pub(super) looked: Option<Instant>,
    /// Sharing the episode with members (and getting it from them).
    pub(crate) share: super::party_share::Sharing,
    /// The chat, and the queue.
    pub(crate) room: super::party_room::Room,
}

pub(crate) enum Role {
    Host(HostSide),
    Member(MemberSide),
}

pub(crate) struct HostSide {
    hosting: Option<Hosting>,
    pub(crate) code: String,
    /// Everyone else, by number.
    pub(crate) members: BTreeMap<MemberId, Member>,
    /// Whether you have the episode.
    pub(crate) me: Have,
    pub(crate) episode: Option<Episode>,
    /// It starts once everyone has the episode.
    pub(crate) starting: bool,
    /// When the episode was chosen, until your player's on it.
    chosen: Option<Instant>,
    sent: Option<Playback>,
    sent_at: Instant,
    /// Your place in what you're reading, as last sent; and its chapter
    /// (series, key), as last found.
    pub(super) reading_sent: Option<party::Reading>,
    pub(super) reading_chapter: Option<(u64, String, crate::mangadex::Chapter)>,
}

pub(crate) struct MemberSide {
    joined: Option<Joined>,
    pub(crate) you: MemberId,
    /// Everyone, the host first.
    pub(crate) members: Vec<Member>,
    pub(crate) episode: Option<Episode>,
    /// The host's player (on the host's clock).
    playback: Option<Playback>,
    /// The host's clock, less this app's (ms).
    offset: i64,
    pub(crate) me: Have,
    sent_have: Option<(u64, u32, Have)>,
    /// Your player follows the host's (unless you closed it).
    pub(crate) following: bool,
    /// The episode the party opened in your player (series, number).
    shown: Option<(u64, u32)>,
    /// When the party went on to its episode from another.
    moved: Option<Instant>,
    told: Option<Instant>,
    opened: Option<Instant>,
    /// The host's place in what's read; whether you have it (as last
    /// told); your reader following it (until you close it), and the
    /// place it was last put at.
    pub(crate) reading: Option<party::Reading>,
    pub(crate) reads: Have,
    pub(super) reads_sent: Option<(u64, String, Have)>,
    pub(crate) read_following: bool,
    pub(super) read_applied: Option<party::Reading>,
    pub(super) read_shown: bool,
    /// The chapter being opened for the party, and when.
    pub(super) read_opening: Option<(String, Instant)>,
}

impl HostSide {
    pub(super) fn hosting(&self) -> Option<&Hosting> {
        self.hosting.as_ref()
    }
}

impl MemberSide {
    pub(super) fn joined(&self) -> Option<&Joined> {
        self.joined.as_ref()
    }

    /// The host's player is playing (or paused) an episode.
    pub(crate) fn host_playing(&self) -> bool {
        self.playback.is_some() && self.episode.is_some()
    }
}

#[derive(Clone, Debug)]
pub(crate) enum PartyAction {
    Host,
    /// Join with the code typed in.
    Join,
    SetCode(String),
    SetName(String),
    /// Leave (or, the host: end it for everyone).
    Leave,
    /// The host: start the episode for everyone once they all have it.
    Start,
    /// The host: don't start it after all.
    Cancel,
    /// A member: ask the host's player to pause or play.
    Ask(Ask),
    /// A member: follow the host's player again (after closing yours).
    Follow,
    /// What you're typing in the chat; and saying it.
    SetDraft(String),
    Say,
    /// Queue episodes (series, number); a member: ask the host to.
    Add(Vec<(u64, u32)>),
    /// The host: add what a member asked for (by its number in the queue),
    /// or all that's been asked for.
    Accept(u64),
    AcceptAll,
    /// Take something off the queue, or don't add it (a member: what
    /// they'd asked for).
    Unqueue(u64),
    /// The host: move something queued one up, or down.
    Move {
        id: u64,
        up: bool,
    },
    /// The host: start something queued now (once everyone has it).
    StartQueued(u64),
    /// Download what's queued that you don't have.
    GetQueued,
    /// Whether that's done without asking.
    AutoGet(bool),
    /// The phone's page: on its chat, or on what's watched.
    ChatTab(bool),
}

pub(super) enum PartyMsg {
    Hosted {
        seq: u64,
        result: Result<Hosting, String>,
    },
    Joined {
        seq: u64,
        result: Result<Joined, String>,
    },
    Host(u64, HostEvent),
    Member(u64, MemberEvent),
    /// What AniList says these are (what's queued).
    Known {
        seq: u64,
        ids: Vec<u64>,
        result: Result<Vec<crate::browse::Media>, String>,
    },
    /// Seeding the episode to member `to` (or why not).
    Seeding {
        seq: u64,
        to: MemberId,
        result: Result<crate::party_seed::Seeder, String>,
    },
}

/// What this app's player is playing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Watching {
    pub(crate) series: u64,
    pub(crate) episode: u32,
    pub(crate) position: f64,
    pub(crate) playing: bool,
    /// 1 is normal speed.
    pub(crate) speed: f64,
}

/// What the party wants this app's player to do.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum PlayerCmd {
    /// Play an episode (`at`: from there; none: from where you left it),
    /// at `speed` (none: the speed you play at).
    Open {
        series: u64,
        episode: u32,
        at: Option<f64>,
        playing: bool,
        speed: Option<f64>,
    },
    Seek(f64),
    /// Play at this speed (the host's).
    Speed(f64),
    Pause,
    Play,
    Close,
}

/// "Has it", "Downloading (45%)", "Doesn't have it".
pub(crate) fn have_text(have: Have) -> String {
    match have {
        Have::Ready => "Has it".into(),
        Have::Downloading(Some(f)) => format!("Downloading ({:.0}%)", f * 100.0),
        Have::Downloading(None) => "Downloading".into(),
        Have::Missing => "Doesn't have it".into(),
    }
}

/// Your name, unless you've given one: your account's on this computer.
fn default_name() -> String {
    let user = std::env::var("USER")
        .or_else(|_| std::env::var("USERNAME"))
        .unwrap_or_default();
    let mut chars = user.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => "Someone".into(),
    }
}

impl App {
    /// Your name in parties.
    pub(crate) fn party_name(&self) -> String {
        match self.settings.party_name.trim() {
            "" => default_name(),
            name => party::clean_name(name),
        }
    }

    /// The network's news, as messages to the app.
    fn party_events<E: Send + 'static>(
        &self,
        wrap: impl Fn(E) -> PartyMsg + Send + Sync + 'static,
    ) -> impl Fn(E) + Send + Sync + 'static {
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        move |e| {
            let _ = tx.send(Msg::Party(wrap(e)));
            ctx.request_repaint();
        }
    }

    pub(crate) fn party_action(&mut self, action: PartyAction) {
        match action {
            PartyAction::SetCode(code) => self.party.code = code,
            PartyAction::SetName(name) => self.settings.party_name = name,
            PartyAction::Host => {
                if self.party.role.is_some() || self.party.busy {
                    return;
                }
                self.party.busy = true;
                self.party.error = None;
                self.party.seq += 1;
                let seq = self.party.seq;
                let events = self.party_events(move |e| PartyMsg::Host(seq, e));
                self.spawn(async move {
                    let result = Hosting::start(events).await.map_err(|e| format!("{e:#}"));
                    Msg::Party(PartyMsg::Hosted { seq, result })
                });
            }
            PartyAction::Join => {
                if self.party.role.is_some() || self.party.busy {
                    return;
                }
                let code = match party::Invite::normalize(&self.party.code) {
                    Ok(c) => c,
                    Err(e) => {
                        self.party.error = Some(e);
                        return;
                    }
                };
                self.party.busy = true;
                self.party.error = None;
                self.party.seq += 1;
                let seq = self.party.seq;
                let name = self.party_name();
                let events = self.party_events(move |e| PartyMsg::Member(seq, e));
                self.spawn(async move {
                    // What the code stands for takes a moment to work out.
                    let result =
                        match tokio::task::spawn_blocking(move || party::Invite::from_code(&code))
                            .await
                        {
                            Ok(invite) => Joined::join(&invite, &name, events)
                                .await
                                .map_err(|e| format!("{e:#}")),
                            Err(e) => Err(e.to_string()),
                        };
                    Msg::Party(PartyMsg::Joined { seq, result })
                });
            }
            PartyAction::Leave => self.leave_party(),
            PartyAction::Start => {
                if let Some(Role::Host(h)) = &mut self.party.role
                    && h.episode.is_some()
                {
                    h.starting = true;
                }
            }
            PartyAction::Cancel => {
                if let Some(Role::Host(h)) = &mut self.party.role {
                    h.starting = false;
                }
            }
            PartyAction::Ask(ask) => {
                if let Some(Role::Member(m)) = &self.party.role
                    && let Some(j) = &m.joined
                {
                    j.send(ToHost::Ask(ask));
                    self.set_info(match ask {
                        Ask::Pause => "Asked the host to pause",
                        Ask::Play => "Asked the host to play",
                    });
                }
            }
            PartyAction::Follow => {
                if let Some(Role::Member(m)) = &mut self.party.role {
                    m.following = true;
                    m.told = None;
                    m.opened = None;
                    m.read_following = true;
                    m.read_applied = None;
                    m.read_opening = None;
                }
                self.follow_reading();
            }
            other => self.room_action(other),
        }
    }

    fn leave_party(&mut self) {
        // News from this party is old news now.
        self.party.seq += 1;
        self.share_reset();
        self.party.room = Default::default();
        match self.party.role.take() {
            Some(Role::Host(mut h)) => {
                if let Some(hosting) = h.hosting.take() {
                    self.rt
                        .spawn(async move { hosting.end("The host ended the party").await });
                }
                self.set_info("The party has ended");
            }
            Some(Role::Member(mut m)) => {
                if let Some(j) = m.joined.take() {
                    self.rt.spawn(async move { j.leave().await });
                }
                self.set_info("You left the party");
            }
            None => {}
        }
    }

    /// The app's closing: the party ends (or you leave it), said before
    /// the app goes.
    pub(super) fn party_shut_down(&mut self) {
        self.share_reset();
        let end = match self.party.role.take() {
            Some(Role::Host(mut h)) => h.hosting.take().map(|hosting| {
                Box::pin(async move { hosting.end("The host closed Ichioshi").await })
                    as std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>>
            }),
            Some(Role::Member(mut m)) => m
                .joined
                .take()
                .map(|j| Box::pin(async move { j.leave().await }) as _),
            None => None,
        };
        let Some(end) = end else { return };
        let end = async {
            let _ = tokio::time::timeout(Duration::from_secs(2), end).await;
        };
        if tokio::runtime::Handle::try_current().is_ok() {
            tokio::task::block_in_place(|| self.rt.block_on(end));
        } else {
            self.rt.block_on(end);
        }
    }

    pub(super) fn handle_party_msg(&mut self, msg: PartyMsg) {
        match msg {
            PartyMsg::Hosted { seq, result } => {
                if seq != self.party.seq {
                    if let Ok(h) = result {
                        self.rt
                            .spawn(async move { h.end("The party was canceled").await });
                    }
                    return;
                }
                self.party.busy = false;
                match result {
                    Ok(hosting) => {
                        let code = hosting.invite.code.clone();
                        self.party.role = Some(Role::Host(HostSide {
                            hosting: Some(hosting),
                            code,
                            members: BTreeMap::new(),
                            me: Have::Missing,
                            episode: None,
                            starting: false,
                            chosen: None,
                            sent: None,
                            sent_at: Instant::now(),
                            reading_sent: None,
                            reading_chapter: None,
                        }));
                        self.party.looked = None;
                        self.party.room = Default::default();
                        let you = self.party_name();
                        self.room_news(format!("{you} started the party"));
                        self.set_info("Your party has started. Send your friends the code");
                    }
                    Err(e) => self.party.error = Some(e),
                }
            }
            PartyMsg::Joined { seq, result } => {
                if seq != self.party.seq {
                    if let Ok(j) = result {
                        self.rt.spawn(async move { j.leave().await });
                    }
                    return;
                }
                self.party.busy = false;
                match result {
                    Ok(joined) => {
                        self.party.role = Some(Role::Member(MemberSide {
                            you: joined.you,
                            joined: Some(joined),
                            members: Vec::new(),
                            episode: None,
                            playback: None,
                            offset: 0,
                            me: Have::Missing,
                            sent_have: None,
                            following: true,
                            shown: None,
                            moved: None,
                            told: None,
                            opened: None,
                            reading: None,
                            reads: Have::Missing,
                            reads_sent: None,
                            read_following: true,
                            read_applied: None,
                            read_shown: false,
                            read_opening: None,
                        }));
                        self.party.code.clear();
                        self.party.looked = None;
                        self.party.room = Default::default();
                        self.set_info("You're in the party");
                    }
                    Err(e) => self.party.error = Some(e),
                }
            }
            PartyMsg::Host(seq, event) if seq == self.party.seq => self.host_event(event),
            PartyMsg::Member(seq, event) if seq == self.party.seq => self.member_event(event),
            PartyMsg::Known { seq, ids, result } if seq == self.party.seq => {
                self.room_known(&ids, result)
            }
            PartyMsg::Host(..) | PartyMsg::Member(..) | PartyMsg::Known { .. } => {}
            PartyMsg::Seeding { seq, to, result } => {
                // (An old party's seeder stops here, dropped.)
                if seq == self.party.seq {
                    self.share_started(to, result);
                }
            }
        }
    }

    fn host_event(&mut self, event: HostEvent) {
        let event = match event {
            HostEvent::Said {
                id,
                msg: ToHost::Torrenting(w),
            } => return self.share_wanted(id, w),
            HostEvent::Said {
                msg: ToHost::Seeding { to, addrs },
                ..
            } => return self.share_seeding(to, addrs),
            HostEvent::Said {
                id,
                msg:
                    msg @ (ToHost::Say(_)
                    | ToHost::Request(_)
                    | ToHost::TakeBack(_)
                    | ToHost::HaveQueued(_)),
            } => return self.room_said(id, msg),
            other => other,
        };
        let Some(Role::Host(h)) = &mut self.party.role else {
            return;
        };
        // (Someone's come, or gone: the chat says so too.)
        let (mut came, mut went) = (None, None);
        let note = match event {
            HostEvent::Joined { id, name, version } => {
                let note = format!("{name} joined the party");
                came = Some((id, name.clone()));
                h.members.insert(
                    id,
                    Member {
                        id,
                        name,
                        have: Have::Missing,
                        reads: Have::Missing,
                        version,
                    },
                );
                if let Some(hosting) = &h.hosting {
                    hosting.send(id, ToMember::Episode(h.episode.clone()));
                    hosting.send(id, ToMember::Playback(h.sent));
                    hosting.send(id, ToMember::Reading(h.reading_sent.clone().map(Box::new)));
                }
                Some(note)
            }
            HostEvent::Said {
                id,
                msg:
                    ToHost::Have {
                        series,
                        episode,
                        have,
                    },
            } => {
                let current = h
                    .episode
                    .as_ref()
                    .is_some_and(|e| e.series == series && e.episode == episode);
                if let Some(m) = h.members.get_mut(&id)
                    && current
                {
                    m.have = have;
                }
                None
            }
            HostEvent::Said {
                id,
                msg: ToHost::Reads { series, key, have },
            } => {
                let current = h
                    .reading_sent
                    .as_ref()
                    .is_some_and(|r| r.series == series && r.chapter.key() == key);
                if let Some(m) = h.members.get_mut(&id)
                    && current
                {
                    m.reads = have;
                }
                None
            }
            HostEvent::Said {
                id,
                msg: ToHost::Ask(ask),
            } => {
                let name = h
                    .members
                    .get(&id)
                    .map_or("Someone".into(), |m| m.name.clone());
                Some(match ask {
                    Ask::Pause => format!("{name} asks you to pause"),
                    Ask::Play => format!("{name} asks you to play"),
                })
            }
            HostEvent::Said { .. } => None,
            HostEvent::Left { id } => h.members.remove(&id).map(|m| {
                let note = format!("{} left the party", m.name);
                went = Some((id, m.name));
                note
            }),
        };
        self.send_members();
        if let Some((id, name)) = came {
            self.room_joined(id, &name);
        }
        if let Some((id, name)) = went {
            self.room_left(id, &name);
        }
        if let Some(note) = note {
            self.room_note(note);
        }
    }

    fn member_event(&mut self, event: MemberEvent) {
        let event = match event {
            MemberEvent::Said(ToMember::Wanted(w)) => return self.seed_for(w),
            MemberEvent::Said(ToMember::Seeders(addrs)) => return self.share_peers(addrs),
            MemberEvent::Said(ToMember::Chat(lines)) => return self.room_lines(lines),
            MemberEvent::Said(ToMember::Queue(queue)) => return self.room_queue(queue),
            other => other,
        };
        let Some(Role::Member(m)) = &mut self.party.role else {
            return;
        };
        match event {
            MemberEvent::Said(ToMember::Members(members)) => m.members = members,
            MemberEvent::Said(ToMember::Episode(episode)) => {
                if episode != m.episode {
                    m.episode = episode;
                    self.party.share = Default::default();
                    m.me = Have::Missing;
                    m.sent_have = None;
                    m.following = true;
                    m.moved = Some(Instant::now());
                    self.party.looked = None;
                }
            }
            MemberEvent::Said(ToMember::Playback(playback)) => m.playback = playback,
            MemberEvent::Said(ToMember::Reading(reading)) => {
                let reading = reading.map(|r| *r);
                let other = |a: &Option<party::Reading>, b: &Option<party::Reading>| {
                    a.as_ref().map(|r| (r.series, r.chapter.key()))
                        != b.as_ref().map(|r| (r.series, r.chapter.key()))
                };
                // Something else read: followed again, and whether you
                // have it asked anew.
                if other(&m.reading, &reading) {
                    m.read_following = true;
                    m.reads_sent = None;
                }
                m.reading = reading;
                self.follow_reading();
            }
            MemberEvent::Said(_) => {}
            MemberEvent::Clock(offset) => m.offset = offset,
            MemberEvent::Lost(why) => {
                self.party.role = None;
                self.party.seq += 1;
                self.party.share = Default::default();
                self.party.room = Default::default();
                self.set_info(why);
            }
        }
    }

    /// The host: tell everyone who's there, and who has the episode.
    pub(super) fn send_members(&self) {
        let Some(Role::Host(h)) = &self.party.role else {
            return;
        };
        let Some(hosting) = &h.hosting else { return };
        let mut all = vec![Member {
            id: HOST,
            name: self.party_name(),
            have: h.me,
            reads: if h.reading_sent.is_some() {
                Have::Ready
            } else {
                Have::Missing
            },
            version: party::VERSION,
        }];
        all.extend(h.members.values().cloned());
        hosting.send_all(ToMember::Members(all));
    }

    /// Whether you have an episode on disk (or are getting it).
    pub(super) fn party_have(&self, series: u64, episode: u32) -> Have {
        if episode == super::TRAILER {
            return self.trailer_have(series);
        }
        if self
            .aside_files(series)
            .is_some_and(|f| f.contains_key(&episode))
        {
            return Have::Ready;
        }
        if self.others_have(series, episode) {
            return Have::Ready;
        }
        let Some(s) = self.library.find(series) else {
            return Have::Missing;
        };
        if self.on_servers(series) {
            if self.offline_copy(series, episode).is_some() {
                return Have::Ready;
            }
            return match self.offline_job(series, episode) {
                Some(j) => Have::Downloading(Some(j.fraction())),
                None => Have::Missing,
            };
        }
        if episode_files(s, &self.busy_files()).contains_key(&episode) {
            return Have::Ready;
        }
        match self
            .pages
            .stats
            .get(&series)
            .and_then(|st| st.progress.get(&episode))
        {
            Some(f) => Have::Downloading(Some(*f)),
            None => Have::Missing,
        }
    }

    /// Now and then (with the app's duties): whether you have the episode,
    /// told to the party when it changes.
    pub(super) fn party_tick(&mut self) {
        if self.party.role.is_none() || self.party.looked.is_some_and(|t| t.elapsed() < LOOK) {
            return;
        }
        self.party.looked = Some(Instant::now());
        let chosen = match &self.party.role {
            Some(Role::Host(h)) => h.episode.as_ref(),
            Some(Role::Member(m)) => m.episode.as_ref(),
            None => None,
        };
        let have = chosen.map(|e| (e.series, e.episode, self.party_have(e.series, e.episode)));
        match &mut self.party.role {
            Some(Role::Host(h)) => {
                let me = have.map_or(Have::Missing, |(_, _, h)| h);
                if me != h.me {
                    h.me = me;
                    self.send_members();
                }
            }
            Some(Role::Member(m)) => {
                m.me = have.map_or(Have::Missing, |(_, _, h)| h);
                if let Some(have) = have
                    && m.sent_have != Some(have)
                    && let Some(j) = &m.joined
                {
                    j.send(ToHost::Have {
                        series: have.0,
                        episode: have.1,
                        have: have.2,
                    });
                    m.sent_have = Some(have);
                }
            }
            None => {}
        }
        self.share_tick();
        self.room_tick();
    }

    /// The host: everyone who doesn't have the episode yet ("you" too, if
    /// you can't play it).
    pub(crate) fn party_waiting_for(&self) -> Vec<String> {
        let Some(Role::Host(h)) = &self.party.role else {
            return Vec::new();
        };
        let you = self.party_host_lacks().then(|| "you".to_owned());
        let others = h.members.values().filter(|m| m.have != Have::Ready);
        you.into_iter()
            .chain(others.map(|m| m.name.clone()))
            .collect()
    }

    /// The host: you can't play the episode chosen (it was queued, and
    /// isn't here yet; a trailer's got when it's played).
    fn party_host_lacks(&self) -> bool {
        let Some(Role::Host(h)) = &self.party.role else {
            return false;
        };
        h.episode.as_ref().is_some_and(|e| {
            e.episode != super::TRAILER
                && h.me != Have::Ready
                && !self.has_itself(e.series, e.episode)
                && !self.streamable(e.series, e.episode)
        })
    }

    /// Everyone in the party: number, name, whether they have the episode
    /// (you included).
    pub(crate) fn party_people(&self) -> Vec<(MemberId, String, Have, bool)> {
        match &self.party.role {
            Some(Role::Host(h)) => std::iter::once((HOST, self.party_name(), h.me, true))
                .chain(
                    h.members
                        .values()
                        .map(|m| (m.id, m.name.clone(), m.have, false)),
                )
                .collect(),
            Some(Role::Member(m)) => m
                .members
                .iter()
                .map(|p| {
                    let you = p.id == m.you;
                    (p.id, p.name.clone(), if you { m.me } else { p.have }, you)
                })
                .collect(),
            None => Vec::new(),
        }
    }

    /// How many are in your party (none: you're not in one).
    pub(crate) fn party_size(&self) -> Option<usize> {
        match &self.party.role {
            Some(Role::Host(h)) => Some(h.members.len() + 1),
            Some(Role::Member(m)) => Some(m.members.len().max(1)),
            None => None,
        }
    }

    /// The host's name (you're a member).
    pub(crate) fn party_host_name(&self) -> Option<String> {
        match &self.party.role {
            Some(Role::Member(m)) => m
                .members
                .iter()
                .find(|p| p.id == HOST)
                .map(|p| p.name.clone()),
            _ => None,
        }
    }

    pub(crate) fn party_episode(&self) -> Option<&Episode> {
        match &self.party.role {
            Some(Role::Host(h)) => h.episode.as_ref(),
            Some(Role::Member(m)) => m.episode.as_ref(),
            None => None,
        }
    }

    /// The party's episode, as you'd say it.
    pub(crate) fn episode_label(&self, e: &Episode) -> String {
        if e.episode == super::TRAILER {
            let name = e.trailer.as_ref().map_or("Trailer", |t| t.label());
            return format!("{} · {name}", e.title);
        }
        match self.episode_which(e) {
            Some(which) => format!("{} · {which}", e.title),
            None => e.title.clone(),
        }
    }

    /// Which episode it is of its series: "Episode 3: Low Water" (none: a
    /// film, or the like).
    pub(super) fn episode_which(&self, e: &Episode) -> Option<String> {
        if self.party_one_episode(e.series) {
            return None;
        }
        let name = self
            .library
            .find(e.series)
            .and_then(|s| s.details.as_ref()?.episode(e.episode)?.title.clone())
            .filter(|t| !t.starts_with("Episode "));
        Some(match name {
            Some(n) => format!("Episode {}: {n}", e.episode),
            None => format!("Episode {}", e.episode),
        })
    }

    /// An episode (or a trailer), as the party's told of it.
    pub(super) fn party_episode_of(&self, series: u64, episode: u32) -> Episode {
        let trailer = if episode == super::TRAILER {
            self.trailer(series)
        } else {
            None
        };
        let title = self
            .played_series(series)
            .map(|s| s.title().to_owned())
            .or_else(|| trailer.as_ref().map(|(_, t)| t.clone()))
            // (Not in the library: from its page, or the queue.)
            .or_else(|| self.shown_anime(series).map(|a| a.title))
            .unwrap_or_default();
        Episode {
            series,
            episode,
            title,
            trailer: trailer.map(|(t, _)| t),
        }
    }

    /// The party's trailer, to be got here: you're the host, or your
    /// player follows the host's.
    pub(super) fn party_wants_trailer(&self) -> Option<u64> {
        let (e, follows) = match &self.party.role {
            Some(Role::Host(h)) => (h.episode.as_ref()?, true),
            Some(Role::Member(m)) => (m.episode.as_ref()?, m.following),
            None => return None,
        };
        (follows && e.episode == super::TRAILER).then_some(e.series)
    }

    /// A member whose player follows the host's: only the host controls it.
    pub(crate) fn party_locked(&self) -> bool {
        matches!(&self.party.role, Some(Role::Member(m)) if m.following && m.host_playing())
    }

    /// The host: the party's on to this episode. (Queued: it's off the
    /// queue, and who has it is known already.)
    pub(super) fn party_choose(&mut self, new: Episode) {
        let queued = self.room_take(new.series, new.episode);
        let me = self.party_have(new.series, new.episode);
        let Some(Role::Host(h)) = &mut self.party.role else {
            return;
        };
        h.episode = Some(new.clone());
        h.me = me;
        h.starting = false;
        h.chosen = Some(Instant::now());
        for m in h.members.values_mut() {
            m.have = queued
                .iter()
                .flat_map(|q| &q.have)
                .find(|have| have.0 == m.id)
                .map_or(Have::Missing, |have| have.1);
        }
        if let Some(hosting) = &h.hosting {
            hosting.send_all(ToMember::Episode(Some(new.clone())));
            // (Where the player was is in the episode before.)
            if h.sent.take().is_some() {
                hosting.send_all(ToMember::Playback(None));
            }
        }
        self.party.share = Default::default();
        self.party.looked = None;
        self.send_members();
        if queued.is_some() {
            self.send_queue();
        }
        let (you, label) = (self.party_name(), self.episode_label(&new));
        self.room_news(format!("{you} chose {label}"));
    }

    /// Something's to play. The host: it's the party's episode now, and it
    /// waits until everyone has it (`true`: don't play it yet). A member:
    /// not while the host's player is going.
    pub(crate) fn party_play(&mut self, series: u64, episode: u32) -> bool {
        match &self.party.role {
            None => return false,
            Some(Role::Member(m)) => {
                if m.following && m.host_playing() {
                    self.set_info("The host chooses what plays");
                    return true;
                }
                return false;
            }
            Some(Role::Host(_)) => {}
        }
        let new = self.party_episode_of(series, episode);
        if self.party_episode() != Some(&new) {
            self.party_choose(new);
        }
        let Some(Role::Host(h)) = &mut self.party.role else {
            return false;
        };
        h.starting = h.members.values().any(|m| m.have != Have::Ready);
        if h.starting {
            let label = h.episode.clone().map(|e| self.episode_label(&e));
            let once = self.party_once();
            self.set_info(format!("{} starts {once}", label.unwrap_or_default()));
        }
        matches!(&self.party.role, Some(Role::Host(h)) if h.starting)
    }

    /// The party and this app's player, often (every quarter second or
    /// so): what the player's doing (`watching`), and what the party wants
    /// it to do.
    pub(crate) fn party_player(&mut self, watching: Option<Watching>) -> Option<PlayerCmd> {
        match &self.party.role {
            None => None,
            Some(Role::Host(_)) => self.party_leads(watching),
            Some(Role::Member(_)) => self.party_follows(watching),
        }
    }

    /// The host's player: the others are told where it is.
    fn party_leads(&mut self, watching: Option<Watching>) -> Option<PlayerCmd> {
        let lacks = self.party_host_lacks();
        let on = |h: &HostSide, w: &Watching| {
            (h.episode.as_ref()).is_some_and(|e| e.series == w.series && e.episode == w.episode)
        };
        let Some(Role::Host(h)) = &mut self.party.role else {
            return None;
        };
        if watching.is_some_and(|w| on(h, &w)) {
            h.starting = false;
            h.chosen = None;
        }
        if h.starting {
            // Everyone has it now: it starts.
            if !lacks
                && h.members.values().all(|m| m.have == Have::Ready)
                && let Some(e) = &h.episode
            {
                h.starting = false;
                h.chosen = Some(Instant::now());
                return Some(PlayerCmd::Open {
                    series: e.series,
                    episode: e.episode,
                    at: None,
                    playing: true,
                    speed: None,
                });
            }
            // Not yet: the one before is over, and everyone waits.
            let late = h.chosen.is_none_or(|t| t.elapsed() >= GRACE);
            return (watching.is_some() && late).then_some(PlayerCmd::Close);
        }
        if let Some(w) = watching
            && !on(h, &w)
        {
            if h.chosen.is_some_and(|t| t.elapsed() < CHANGING) {
                return None;
            }
            // Playing something else: that's the episode now.
            let other = self.party_episode_of(w.series, w.episode);
            self.party_choose(other);
        }
        let Some(Role::Host(h)) = &mut self.party.role else {
            return None;
        };
        let hosting = h.hosting.as_ref()?;
        match watching {
            Some(w) => {
                let now = Playback {
                    position: w.position,
                    playing: w.playing,
                    at: party::now_ms(),
                    speed: w.speed,
                };
                let moved = h.sent.is_none_or(|s| {
                    s.playing != now.playing
                        || s.speed != now.speed
                        || (s.position_at(now.at) - now.position).abs() > DRIFT
                });
                if moved || h.sent_at.elapsed() >= HEARTBEAT {
                    hosting.send_all(ToMember::Playback(Some(now)));
                    h.sent = Some(now);
                    h.sent_at = Instant::now();
                }
            }
            None => {
                if h.sent.take().is_some() {
                    hosting.send_all(ToMember::Playback(None));
                }
            }
        }
        None
    }

    /// A member's player: it goes where the host's is.
    fn party_follows(&mut self, watching: Option<Watching>) -> Option<PlayerCmd> {
        let Some(Role::Member(m)) = &mut self.party.role else {
            return None;
        };
        let watched = watching.map(|w| (w.series, w.episode));
        let playing = m.playback.zip(m.episode.clone());
        let current = playing.as_ref().map(|(_, e)| (e.series, e.episode));
        // The party opened something that isn't what's on now (the host
        // stopped, or it's on to one you haven't got): closed, unless the
        // next one starts in a moment.
        if m.shown.is_some() && (current != m.shown || m.me != Have::Ready) {
            if watched != m.shown {
                m.shown = None;
            } else if current.is_none() || m.me != Have::Ready {
                if m.moved.is_some_and(|t| t.elapsed() < GRACE) {
                    return None;
                }
                m.shown = None;
                return Some(PlayerCmd::Close);
            }
        }
        let (pb, e) = playing?;
        if m.me != Have::Ready || !m.following {
            return None;
        }
        // (Known at once: the host may stop, or go on, any moment.)
        if watched == current {
            m.shown = current;
            m.moved = None;
            m.opened = None;
        }
        if m.told.is_some_and(|t| t.elapsed() < SETTLE) {
            return None;
        }
        let host_now = (party::now_ms() as i64 + m.offset).max(0) as u64;
        let expected = pb.position_at(host_now);
        match watching {
            Some(w) if watched == current => {
                if w.playing != pb.playing {
                    m.told = Some(Instant::now());
                    return Some(if pb.playing {
                        PlayerCmd::Play
                    } else {
                        PlayerCmd::Pause
                    });
                }
                if (w.speed - pb.speed).abs() > 0.001 {
                    m.told = Some(Instant::now());
                    return Some(PlayerCmd::Speed(pb.speed));
                }
                if (w.position - expected).abs() > DRIFT {
                    m.told = Some(Instant::now());
                    return Some(PlayerCmd::Seek(expected));
                }
                None
            }
            None if m.shown.is_some() => {
                // You closed it: it stays closed until you follow again.
                m.shown = None;
                m.following = false;
                None
            }
            _ => {
                if m.opened.is_some_and(|t| t.elapsed() < OPENING) {
                    return None;
                }
                m.opened = Some(Instant::now());
                m.told = Some(Instant::now());
                Some(PlayerCmd::Open {
                    series: e.series,
                    episode: e.episode,
                    at: Some(expected),
                    playing: pb.playing,
                    speed: Some(pb.speed),
                })
            }
        }
    }
}

/// "Mai", "Mai and Ren", "Mai, Ren and Sora".
pub(super) fn join_names(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// You, a member of a party (`episode`: what it's watching).
    pub(in crate::app) fn member(episode: Option<Episode>) -> MemberSide {
        MemberSide {
            joined: None,
            you: 1,
            members: Vec::new(),
            episode,
            playback: None,
            offset: 0,
            me: Have::Missing,
            sent_have: None,
            following: true,
            shown: None,
            moved: None,
            told: None,
            opened: None,
            reading: None,
            reads: Have::Missing,
            reads_sent: None,
            read_following: true,
            read_applied: None,
            read_shown: false,
            read_opening: None,
        }
    }

    /// You, hosting a party with these members (their number and name).
    pub(in crate::app) fn host(members: &[(MemberId, &str)]) -> HostSide {
        HostSide {
            hosting: None,
            code: "K7QX".into(),
            members: (members.iter())
                .map(|(id, name)| {
                    let member = Member {
                        id: *id,
                        name: (*name).into(),
                        have: Have::Missing,
                        reads: Have::Missing,
                        version: party::VERSION,
                    };
                    (*id, member)
                })
                .collect(),
            me: Have::Missing,
            episode: None,
            starting: false,
            chosen: None,
            sent: None,
            sent_at: Instant::now(),
            reading_sent: None,
            reading_chapter: None,
        }
    }

    /// The party's trailer, got by a member's app as soon as the host's
    /// chosen it (the anime needn't be in its library); its player follows
    /// the host's once it's here; kept while it's the party's, gone once
    /// the party's on to something else. One AniList couldn't have linked
    /// isn't got.
    #[cfg(unix)]
    #[test]
    fn a_member_gets_the_partys_trailer() {
        use super::super::TRAILER;
        use super::super::trailer_ui::tests::{app_with_ytdlp, until};
        let dir = tempfile::tempdir().unwrap();
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let mut app = app_with_ytdlp(dir.path(), &rt);
        let trailer = |id: &str| crate::library::Trailer {
            site: "youtube".into(),
            id: id.into(),
            ..Default::default()
        };
        let chosen = Episode {
            series: 5,
            episode: TRAILER,
            title: "Night Tide".into(),
            trailer: Some(trailer("aaaaaaaaa05")),
        };
        assert_eq!(app.episode_label(&chosen), "Night Tide · Trailer");
        let named = Episode {
            trailer: Some(crate::library::Trailer {
                name: Some("PV 2".into()),
                ..trailer("aaaaaaaaa05")
            }),
            ..chosen.clone()
        };
        assert_eq!(app.episode_label(&named), "Night Tide · PV 2");
        app.party.role = Some(Role::Member(member(Some(chosen))));
        until(&mut app, "the party's trailer got", |a| {
            a.trailer_have(5) == Have::Ready
        });
        app.party.looked = None;
        app.duties();
        let Some(Role::Member(m)) = &mut app.party.role else {
            unreachable!()
        };
        assert_eq!(m.me, Have::Ready);
        m.playback = Some(Playback {
            position: 2.0,
            playing: true,
            at: party::now_ms(),
            speed: 1.0,
        });
        match app.party_player(None) {
            Some(PlayerCmd::Open {
                series: 5,
                episode: TRAILER,
                at: Some(at),
                playing: true,
                ..
            }) => assert!((at - 2.0).abs() < 1.0, "{at}"),
            other => panic!("{other:?}"),
        }
        // Played, and closed: still the party's, so kept.
        let file = app.open_trailer_file(5).expect("its file");
        app.trailers.playing = Some(5);
        app.duties();
        app.trailers.playing = None;
        app.duties();
        assert!(file.exists(), "kept while it's the party's");
        // On to an episode: gone.
        if let Some(Role::Member(m)) = &mut app.party.role {
            m.episode = Some(Episode {
                series: 5,
                episode: 1,
                title: "Night Tide".into(),
                trailer: None,
            });
        }
        app.duties();
        assert!(!file.exists(), "gone once the party's moved on");
        // A "trailer" that's no video AniList could link: not got.
        if let Some(Role::Member(m)) = &mut app.party.role {
            m.episode = Some(Episode {
                series: 6,
                episode: TRAILER,
                title: "Paper Harbour".into(),
                trailer: Some(trailer("../../etc/x")),
            });
        }
        app.duties();
        assert_eq!(app.trailer_have(6), Have::Missing);
        assert!(app.trailers.fetching.is_empty());
    }

    #[test]
    fn names_join_as_said() {
        let n = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(join_names(&n(&["Mai"])), "Mai");
        assert_eq!(join_names(&n(&["Mai", "Ren"])), "Mai and Ren");
        assert_eq!(join_names(&n(&["Mai", "Ren", "Sora"])), "Mai, Ren and Sora");
    }
}
