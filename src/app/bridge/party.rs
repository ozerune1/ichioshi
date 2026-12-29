//! The watch party on the phone: host one or join one; then its waiting
//! room: what's watched now and next (and whether everyone has it), who's
//! there, what's read together, and, on a tab of its own, the chat.

use serde_json::{Value, json};

use super::form::{big_code, boxed, buttons, check, field, heading, said, text};
use super::ui::Ui;
use crate::app::party_room::{QueueRow, going};
use crate::app::party_ui::{PartyAction as P, Role, have_text};
use crate::app::{Action, App, Page, TRAILER};
use crate::media::MediaKind;
use crate::party::{HOST, Have, LINE_LEN};

fn go(a: P) -> Option<Action> {
    Some(Action::Party(a))
}

/// What More says about it.
pub(super) fn note(app: &App) -> String {
    match (app.party_size(), app.party_host_name()) {
        (Some(n), Some(host)) => format!("In {host}'s party · {n} people"),
        (Some(1), None) => "Hosting · waiting for friends".to_owned(),
        (Some(n), None) => format!("Hosting · {n} people"),
        (None, _) => "Watch or read together, and chat".to_owned(),
    }
}

/// The chat's read, if it's on screen (`playing`: the phone's player is
/// over it).
pub(super) fn look(app: &mut App, playing: bool) {
    let on = matches!(app.page, Page::Party) && app.party.room.chat_tab && app.party_has_room();
    app.party_look(on && !playing);
}

pub(super) fn page(ui: &mut Ui) -> Value {
    let app = ui.app;
    if app.party.role.is_none() {
        return json!({"kind": "party", "top": outside(ui)});
    }
    let room = app.party_has_room();
    let chat = room && app.party.room.chat_tab;
    let tabs = room.then(|| {
        json!([
            {"label": "Party", "on": !chat, "id": ui.act(Action::Party(P::ChatTab(false)))},
            {"label": "Chat", "on": chat, "new": app.party_unread(),
             "id": ui.act(Action::Party(P::ChatTab(true)))},
        ])
    });
    if chat {
        return json!({"kind": "party", "tabs": tabs, "chat": self::chat(ui)});
    }
    let mut top = whose(ui);
    top.push(watching(ui));
    if !room {
        let host = app.party_host_name().unwrap_or("The host".into());
        top.push(said(
            format!(
                "{host} is on an older version of Ichioshi, without the chat and the queue. \
                 They're here once {host} updates it."
            ),
            "muted",
        ));
    }
    let leave = match app.party_hosting() {
        true => "End the party",
        false => "Leave the party",
    };
    json!({
        "kind": "party",
        "tabs": tabs,
        "top": top,
        "queue": room.then(|| queue(ui)),
        "rest": [
            people(app),
            reading(app),
            buttons(vec![ui.button(leave, go(P::Leave))], false),
        ],
    })
}

/// Not in one: your name, hosting, joining.
fn outside(ui: &mut Ui) -> Vec<Value> {
    let app = ui.app;
    let (code, busy) = (app.party.code.clone(), app.party.busy);
    let host = match busy {
        true => "Starting…",
        false => "Start a party",
    };
    let mut items = vec![
        said(
            "Watch episodes together (everyone needs a copy), or read a manga or novel together. \
             Chat while you wait, and queue what's next so everyone can download it beforehand. \
             The host controls playback and turns the pages for everyone.",
            "muted",
        ),
        field(
            ui,
            "Your name",
            &app.party_name(),
            &app.settings.party_name,
            false,
            |app, v| app.party_action(P::SetName(v)),
        ),
        boxed(vec![
            heading("Host a party", None),
            said(
                "You'll get a code to send your friends. They wait here with you: chat, and \
                 choose what to watch. An episode starts once everyone has it, and your player \
                 controls theirs.",
                "muted",
            ),
            buttons(
                vec![ui.button(host, (!busy).then_some(Action::Party(P::Host)))],
                true,
            ),
        ]),
        boxed(vec![
            heading("Join a party", None),
            field(
                ui,
                "Party code",
                "4 letters and numbers",
                &code,
                false,
                |app, v| app.party_action(P::SetCode(v)),
            ),
            buttons(
                vec![ui.button(
                    if busy { "Joining…" } else { "Join" },
                    (!busy && !code.trim().is_empty()).then_some(Action::Party(P::Join)),
                )],
                true,
            ),
        ]),
    ];
    if let Some(e) = &app.party.error {
        items.push(said(e.clone(), "error"));
    }
    items
}

/// Your party's code, or whose party you're in.
fn whose(ui: &mut Ui) -> Vec<Value> {
    let app = ui.app;
    match &app.party.role {
        Some(Role::Host(h)) => vec![boxed(vec![
            heading("Your party's code", None),
            big_code(h.code.clone()),
            said(
                "Share this code with your friends. Anyone with it can join under More › Watch \
                 party.",
                "muted",
            ),
        ])],
        Some(Role::Member(m)) => {
            let host = app.party_host_name().unwrap_or("the host".into());
            let mut items = vec![said(
                format!(
                    "You're in {host}'s party. Your player and reader follow theirs. If you \
                     pause, {host} is asked to pause for everyone."
                ),
                "muted",
            )];
            if !m.following && m.host_playing() {
                items.push(buttons(vec![ui.button("Watch along", go(P::Follow))], true));
            }
            if !m.read_following && m.reading.is_some() {
                items.push(buttons(vec![ui.button("Read along", go(P::Follow))], true));
            }
            items
        }
        None => Vec::new(),
    }
}

/// The episode chosen, and (the host) starting it.
fn watching(ui: &mut Ui) -> Value {
    let app = ui.app;
    let mut items = vec![heading("Watching", None)];
    let Some(e) = app.party_episode().cloned() else {
        items.push(said(
            if app.party_hosting() {
                "Nothing yet. Play an episode from your library, or start one that's queued: it \
                 starts once everyone has it."
            } else {
                "Nothing yet. The host chooses what to watch."
            },
            "muted",
        ));
        return boxed(items);
    };
    items.push(text(app.episode_label(&e)));
    let trailer = e.episode == TRAILER;
    match &app.party.role {
        Some(Role::Host(h)) => {
            let waiting = app.party_waiting_for();
            if h.starting {
                items.push(said(format!("Starts {}", app.party_once()), "muted"));
                items.push(buttons(vec![ui.button("Cancel", go(P::Cancel))], false));
            } else {
                items.push(said(
                    match waiting.is_empty() {
                        true => "Everyone has it.".to_owned(),
                        false => format!("Waiting for {}.", waiting.join(", ")),
                    },
                    "muted",
                ));
                let start = ui.button("Start for everyone", go(P::Start));
                items.push(buttons(vec![start], true));
            }
            // (Your own, queued and not here yet.)
            if h.me != Have::Ready && !trailer {
                items.extend(getting(ui, h.me, e.series, e.episode));
            }
        }
        Some(Role::Member(m)) => match m.me {
            Have::Ready => items.push(said(
                if m.host_playing() {
                    "Playing now."
                } else {
                    "You have this. It'll play when the host starts it."
                },
                "good",
            )),
            Have::Downloading(_) => items.push(said(have_text(m.me), "accent")),
            // (A phone can't get a trailer: there's no yt-dlp here.)
            Have::Missing if trailer => items.push(said(
                "Trailers can only be played in a watch party on a computer. You can watch this \
                 one from its page.",
                "warn",
            )),
            Have::Missing => {
                items.push(said("You don't have this yet.", "warn"));
                items.extend(getting(ui, m.me, e.series, e.episode));
            }
        },
        None => {}
    }
    for line in app.share_lines() {
        items.push(said(line, "muted"));
    }
    boxed(items)
}

/// Getting what's on: how that's going, the button for it, and its page's.
fn getting(ui: &mut Ui, have: Have, series: u64, episode: u32) -> Vec<Value> {
    let doing = ui.app.party_doing(series, episode);
    let mut items = Vec::new();
    if let Some((state, tone)) = going(have, &doing) {
        items.push(said(state, tone));
    }
    if let Some(why) = &doing.failed {
        items.push(said(why.clone(), "muted"));
    }
    let mut list = Vec::new();
    if have == Have::Missing
        && let Some(get) = doing.get
    {
        list.push(ui.button_why(get.label, get.action, get.why));
    }
    if ui.app.library.find(series).is_some() {
        list.push(ui.button("Open page", Some(Action::OpenSeries(series))));
    }
    if !list.is_empty() {
        items.push(buttons(list, false));
    }
    items
}

/// What's next, and what's been asked for.
fn queue(ui: &mut Ui) -> Value {
    let app = ui.app;
    let host = app.party_hosting();
    let mut tools = vec![json!({"label": "Find episodes", "id": ui.edit(|app| {
        app.set_kind(MediaKind::Anime);
        app.page = Page::Home;
    })})];
    if let Some(n) = app.queue_to_get() {
        tools.push(ui.button(format!("↓ Download all ({n})"), go(P::GetQueued)));
    }
    let (asked, queued): (Vec<QueueRow>, Vec<QueueRow>) =
        app.queue_rows().into_iter().partition(|r| r.asked);
    let empty = queued.is_empty().then_some(if host {
        "Nothing yet. Press \"+ Queue\" under an episode on its anime's page. Everyone sees \
         what's coming, can download it beforehand, and can ask for more."
    } else {
        "Nothing yet. To ask for an episode, press \"+ Queue\" under it on its anime's page. \
         Once the host adds it, everyone can download it beforehand."
    });
    let last = queued.len().saturating_sub(1);
    let mut rows = Vec::new();
    for (i, r) in queued.into_iter().enumerate() {
        rows.push(row(ui, r, host, (i == 0, i == last)));
    }
    let add_all = (host && asked.len() > 1).then(|| ui.button("Add all", go(P::AcceptAll)));
    let asked: Vec<Value> = (asked.into_iter())
        .map(|r| row(ui, r, host, (true, true)))
        .collect();
    json!({
        "tools": tools,
        "empty": empty,
        "rows": rows,
        "asked": asked,
        "add_all": add_all,
        "auto": [check(
            ui,
            "Download what's queued automatically",
            app.settings.party_auto_get,
            |app, on| app.party_action(P::AutoGet(on)),
        )],
    })
}

/// Something queued (`ends`: it's the first, the last): what it is, who
/// has it, getting it; and the host's to order, start and take off.
fn row(ui: &mut Ui, r: QueueRow, host: bool, (first, last): (bool, bool)) -> Value {
    let id = r.id;
    let state = going(r.have, &r.doing)
        .map(|(state, tone)| json!({"text": state, "tone": tone, "why": r.doing.failed}));
    let mut list = Vec::new();
    if r.have == Have::Missing
        && let Some(get) = r.doing.get
    {
        list.push(ui.button_why(get.label, get.action, get.why));
    }
    let mut order = Vec::new();
    if host && r.asked {
        list.push(ui.button("Add", go(P::Accept(id))));
        list.push(ui.button("Decline", go(P::Unqueue(id))));
    } else if host {
        list.push(ui.button("Start", go(P::StartQueued(id))));
        list.push(ui.button("Remove", go(P::Unqueue(id))));
        // (One alone has no order.)
        if !(first && last) {
            let to = |up| Action::Party(P::Move { id, up });
            order.push(ui.button("↑", (!first).then(|| to(true))));
            order.push(ui.button("↓", (!last).then(|| to(false))));
        }
    } else if r.yours {
        list.push(ui.button("Take back", go(P::Unqueue(id))));
    }
    json!({
        "key": id,
        "title": r.title,
        "which": r.which,
        "cover": r.cover,
        "by": r.by,
        "who": r.who,
        "ready": r.ready,
        "state": state,
        "buttons": list,
        "order": order,
    })
}

/// Who's there, and whether they have the episode.
fn people(app: &App) -> Value {
    let chosen = app.party_episode().is_some();
    let mut items = vec![heading(
        format!("People ({})", app.party_size().unwrap_or(1)),
        None,
    )];
    for (id, name, have, you) in app.party_people() {
        let who = match (you, id == HOST) {
            (true, true) => format!("{name} (you, hosting)"),
            (true, false) => format!("{name} (you)"),
            (false, true) => format!("{name} (hosting)"),
            (false, false) => name,
        };
        let tone = match have {
            Have::Ready => "good",
            Have::Downloading(_) => "warn",
            Have::Missing => "muted",
        };
        items.push(match chosen {
            true => said(format!("● {who} · {}", have_text(have)), tone),
            false => text(format!("● {who}")),
        });
    }
    let old = app.party_without_room();
    if !old.is_empty() {
        items.push(said(
            format!(
                "Without the chat and the queue, on an older version of Ichioshi: {}",
                old.join(", ")
            ),
            "muted",
        ));
    }
    boxed(items)
}

/// What's read together: the host's place; who hasn't got it.
fn reading(app: &App) -> Value {
    let mut items = vec![heading("Reading", None)];
    let Some(label) = app.party_reading_label() else {
        items.push(said(
            if app.party_hosting() {
                "Nothing yet. Open a manga chapter or a novel, and everyone will follow along."
            } else {
                "Nothing yet. When the host opens something to read, you'll follow along."
            },
            "muted",
        ));
        return boxed(items);
    };
    items.push(text(label));
    let without = app.party_reading_without();
    if !without.is_empty() {
        items.push(said(
            format!(
                "Not available for {}. This is a saved chapter or volume, so everyone needs a copy",
                without.join(", ")
            ),
            "warn",
        ));
    }
    boxed(items)
}

/// What's been said, and where you say something: what's typed is kept as
/// it is (`typed`), and said at once with its text (`say`).
fn chat(ui: &mut Ui) -> Value {
    let app = ui.app;
    let rows: Vec<Value> = (app.chat_rows().into_iter())
        .map(|r| {
            json!({
                "name": r.name,
                "you": r.you,
                "news": r.news,
                "text": r.text,
                "time": r.time,
            })
        })
        .collect();
    json!({
        "rows": rows,
        "draft": app.party.room.draft,
        "longest": LINE_LEN,
        "typed": ui.input(|app, text| app.party_action(P::SetDraft(text))),
        "say": ui.input(|app, text| {
            app.party_action(P::SetDraft(text));
            app.party_action(P::Say);
        }),
    })
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::Arc;

    use super::super::Core;
    use super::super::play::party_poll;
    use super::super::ui::Handles;
    use super::super::view::{Command, command, view};
    use super::*;
    use crate::app::Waker;
    use crate::app::party_ui::tests::{host, member};
    use crate::browse::Media;
    use crate::party::{Episode, Line, Queued, ToHost};

    fn start(dir: &Path) -> (App, Core, tokio::runtime::Runtime) {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        let waker = Waker::new(|| {}, |_| {});
        let mut app = App::create(rt.handle().clone(), dir.join("state"), waker);
        app.settings.library_dir = dir.join("library");
        app.settings.download_dir = dir.join("downloads");
        app.settings.party_name = "Ren".into();
        let core = Core {
            handles: Handles::default(),
            emit: Arc::new(|_, _| {}),
            rt: rt.handle().clone(),
        };
        (app, core, rt)
    }

    const NIGHT: (u64, &str) = (5, "Night Tide");
    const LAMP: (u64, &str) = (6, "Lamp Street");

    fn episode((series, title): (u64, &str), n: u32) -> Episode {
        Episode {
            series,
            episode: n,
            title: title.into(),
            trailer: None,
        }
    }

    /// What AniList would say of the two (with a cover drawn here).
    fn known(app: &mut App) {
        let media = [(NIGHT, "24476b"), (LAMP, "7a4a26")].map(|((id, title), color)| Media {
            id,
            english: Some(title.into()),
            format: Some("TV".into()),
            status: Some("FINISHED".into()),
            episodes: Some(12),
            cover: Some(format!(
                "data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 176 \
                 250'%3E%3Crect width='176' height='250' fill='%23{color}'/%3E%3C/svg%3E"
            )),
            ..Default::default()
        });
        app.room_known(&[NIGHT.0, LAMP.0], Ok(media.into()));
    }

    fn press(app: &mut App, core: &mut Core, id: &Value) {
        let id = id.as_str().expect("something to press").to_owned();
        command(app, core, Command::Press { id });
    }

    /// A button of these, by its label.
    fn labelled<'a>(list: &'a Value, label: &str) -> &'a Value {
        (list.as_array().unwrap().iter())
            .find(|b| b["label"] == label)
            .unwrap_or_else(|| panic!("no {label} in {list}"))
    }

    fn labels(list: &Value) -> Vec<&str> {
        let list = list.as_array().unwrap().iter();
        list.map(|b| b["label"].as_str().unwrap()).collect()
    }

    /// More › Watch party on the phone, hosting: what a member asks for is
    /// added to the queue; the chat's on its own tab, and its new lines are
    /// counted until it's looked at.
    #[test]
    fn a_waiting_room_on_the_phone() {
        let dir = tempfile::tempdir().unwrap();
        let (mut app, mut core, _rt) = start(dir.path());
        app.page = Page::Settings;
        let v = view(&app, &mut core.handles);
        press(&mut app, &mut core, &v["page"]["party"]["id"]);
        let v = view(&app, &mut core.handles);
        assert_eq!(v["page"]["kind"], "party");
        assert_eq!(v["tab"], "more");
        assert!(v["page"]["tabs"].is_null(), "not in one yet");

        app.party.role = Some(Role::Host(host(&[(1, "Mai")])));
        known(&mut app);
        let asks = vec![episode(NIGHT, 1), episode(NIGHT, 2)];
        app.room_said(1, ToHost::Request(asks));
        app.room_said(1, ToHost::Say("hello".into()));
        let v = view(&app, &mut core.handles);
        let queue = &v["page"]["queue"];
        assert_eq!(queue["rows"].as_array().unwrap().len(), 0);
        assert_eq!(queue["asked"][0]["title"], "Night Tide");
        assert_eq!(queue["asked"][0]["which"], "Episode 1");
        assert_eq!(queue["asked"][0]["by"], "Mai asks for this");
        press(&mut app, &mut core, &queue["add_all"]["id"]);
        let v = view(&app, &mut core.handles);
        let queue = &v["page"]["queue"];
        assert_eq!(queue["asked"].as_array().unwrap().len(), 0);
        assert_eq!(queue["rows"][0]["who"], "Nobody has it yet");
        assert_eq!(labels(&queue["rows"][0]["order"]), ["↑", "↓"]);
        let down = &queue["rows"][0]["order"][1]["id"];
        press(&mut app, &mut core, down);
        let v = view(&app, &mut core.handles);
        assert_eq!(v["page"]["queue"]["rows"][0]["which"], "Episode 2");

        // The chat: new lines counted, then read; what you say.
        assert_eq!(v["said"], 1);
        let tab = labelled(&v["page"]["tabs"], "Chat");
        assert_eq!(tab["new"], 1);
        press(&mut app, &mut core, &tab["id"]);
        let v = view(&app, &mut core.handles);
        assert_eq!(v["said"], 0);
        let say = v["page"]["chat"]["say"].as_str().unwrap().to_owned();
        let value = "evening!".to_owned();
        command(&mut app, &mut core, Command::Input { id: say, value });
        app.room_said(1, ToHost::Say("are you all ready?".into()));
        let v = view(&app, &mut core.handles);
        assert_eq!(v["said"], 0, "it's on screen");
        let rows = v["page"]["chat"]["rows"].as_array().unwrap();
        let said: Vec<(&Value, &Value)> = (rows.iter())
            .filter(|r| r["news"] == false)
            .map(|r| (&r["name"], &r["text"]))
            .collect();
        assert_eq!(
            said,
            [
                (&json!("Mai"), &json!("hello")),
                (&json!("Ren"), &json!("evening!")),
                (&json!("Mai"), &json!("are you all ready?")),
            ]
        );

        // The player over it: said there instead, and counted.
        let playing = json!({"open": true, "id": 5, "episode": 1, "position": 3.0});
        party_poll(&mut app, &mut core, Some(playing.clone()));
        app.room_said(1, ToHost::Say("wow".into()));
        let control = &party_poll(&mut app, &mut core, Some(playing.clone()))["control"];
        assert_eq!(control["say"], "Mai: wow");
        assert_eq!(app.party_unread(), 1);
        let control = &party_poll(&mut app, &mut core, Some(playing))["control"];
        assert!(control["say"].is_null(), "once");

        // Back: More, where it says so.
        command(&mut app, &mut core, Command::Back);
        let v = view(&app, &mut core.handles);
        assert_eq!(v["page"]["kind"], "more");
        assert_eq!(v["page"]["party"]["note"], "Hosting · 2 people");
        assert_eq!(v["page"]["party"]["new"], 1);
    }

    /// An anime's page on the phone, in a party: its episodes queued one by
    /// one, or all you haven't seen; nothing of it out of one.
    #[test]
    fn episodes_are_queued_from_their_page_on_the_phone() {
        use crate::app::{AnimePage, Origin};
        let dir = tempfile::tempdir().unwrap();
        let (mut app, mut core, _rt) = start(dir.path());
        known(&mut app);
        let new = crate::library::NewSeries {
            anilist_id: NIGHT.0,
            english: Some(NIGHT.1.into()),
            episodes: Some(4),
            ..Default::default()
        };
        let root = app.library_dir();
        app.library.add(&new, &root);
        let mut anime = app.party_media(NIGHT.0).unwrap().to_anime();
        anime.episodes = Some(4);
        app.page = Page::Anime(AnimePage {
            anime,
            chosen: None,
            nyaa: None,
            origin: Origin::Library,
            entry_loading: false,
            back: None,
        });
        let queues = |v: &Value| -> Vec<String> {
            let episodes = &v["page"]["episodes"];
            let rows = episodes["rows"].as_array().unwrap().iter();
            (labels(&episodes["tools"]).into_iter())
                .chain(rows.flat_map(|r| labels(&r["buttons"])))
                .filter(|l| l.contains("ueue") || *l == "In the party")
                .map(str::to_owned)
                .collect()
        };
        assert!(queues(&view(&app, &mut core.handles)).is_empty());
        app.party.role = Some(Role::Host(host(&[(1, "Mai")])));
        app.party_choose(episode(NIGHT, 1));
        let v = view(&app, &mut core.handles);
        let one = "+ Queue".to_owned();
        assert_eq!(
            queues(&v),
            ["+ Queue (3)", "In the party", &one, &one, &one]
        );
        let third = &v["page"]["episodes"]["rows"][2]["buttons"];
        press(&mut app, &mut core, &labelled(third, "+ Queue")["id"]);
        let v = view(&app, &mut core.handles);
        assert_eq!(
            queues(&v),
            ["+ Queue (2)", "In the party", &one, "Queued", &one]
        );
        let all = labelled(&v["page"]["episodes"]["tools"], "+ Queue (2)");
        press(&mut app, &mut core, &all["id"]);
        let queued: Vec<u32> = (app.party.room.queue.iter())
            .map(|q| q.episode.episode)
            .collect();
        assert_eq!(queued, [3, 2, 4]);
    }

    /// Your party's episode over on the phone: what's queued is next, once
    /// everyone has it, waited for in the waiting room; with nothing
    /// queued, it's where you choose.
    #[test]
    fn what_is_queued_is_next_on_the_phone() {
        let dir = tempfile::tempdir().unwrap();
        let (mut app, mut core, _rt) = start(dir.path());
        let mut side = host(&[(1, "Mai")]);
        side.episode = Some(episode(NIGHT, 1));
        app.party.role = Some(Role::Host(side));
        app.settings.player.autoplay = true;
        app.room_said(1, ToHost::Request(vec![episode(LAMP, 4)]));
        app.party_action(P::AcceptAll);
        let over = |then: Option<&str>, n: u32| Command::Played {
            id: NIGHT.0,
            episode: n,
            position: 1400.0,
            duration: 1400.0,
            then: then.map(str::to_owned),
            ended: true,
        };
        // (Queued while it played: the player didn't know there's a next.)
        command(&mut app, &mut core, over(None, 1));
        assert!(matches!(app.page, Page::Party));
        assert_eq!(app.party_episode(), Some(&episode(LAMP, 4)));
        assert!(app.party_up_next().is_none());
        let v = view(&app, &mut core.handles);
        let top = v["page"]["top"].to_string();
        assert!(top.contains("Starts once Mai has it"), "{top}");

        // Stopped by you in the middle: the page stays.
        app.page = Page::Home;
        app.party_choose(episode(NIGHT, 1));
        let stopped = Command::Played {
            id: NIGHT.0,
            episode: 1,
            position: 200.0,
            duration: 1400.0,
            then: None,
            ended: false,
        };
        command(&mut app, &mut core, stopped);
        assert!(matches!(app.page, Page::Home));
        // To its end, with nothing after it.
        command(&mut app, &mut core, over(None, 1));
        assert!(matches!(app.page, Page::Party));
        // (Not one watched on your own, in someone's party.)
        app.page = Page::Home;
        app.party.role = Some(Role::Member(member(Some(episode(NIGHT, 1)))));
        command(&mut app, &mut core, over(None, 7));
        assert!(matches!(app.page, Page::Home));
    }

    /// `LIVE_TEST_DIR=<folder>`: the party's page as the phone app gets it,
    /// hosting and not, to draw it in a browser.
    #[test]
    #[ignore = "writes files, to LIVE_TEST_DIR"]
    fn phone_party_views() {
        let Some(out) = std::env::var_os("LIVE_TEST_DIR").map(std::path::PathBuf::from) else {
            return;
        };
        std::fs::create_dir_all(&out).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let (mut app, mut core, _rt) = start(dir.path());
        let mut save = |app: &App, name: &str| {
            let json = view(app, &mut core.handles).to_string();
            std::fs::write(out.join(format!("party-{name}.json")), json).unwrap();
        };
        app.page = Page::Party;
        save(&app, "none");
        app.party.role = Some(Role::Host(host(&[(1, "Mai"), (2, "Sora")])));
        known(&mut app);
        save(&app, "new");
        app.room_said(1, ToHost::Say("Evening! Popcorn's ready".into()));
        app.room_said(1, ToHost::Say("what are we watching tonight?".into()));
        app.room_said(2, ToHost::Request(vec![episode(NIGHT, 3)]));
        app.party_action(P::AcceptAll);
        app.party_choose(episode(NIGHT, 1));
        app.party_action(P::Add(vec![(LAMP.0, 7), (NIGHT.0, 2)]));
        app.room_said(1, ToHost::Request(vec![episode(LAMP, 8), episode(LAMP, 9)]));
        let id = app.party.room.queue[0].id;
        app.room_said(1, ToHost::HaveQueued(vec![(id, Have::Ready)]));
        let some = Have::Downloading(Some(0.45));
        app.room_said(2, ToHost::HaveQueued(vec![(id, some)]));
        app.room_said(
            2,
            ToHost::Say(
                "Night Tide first, then the lamp one? I've got the first two already, the third's \
                 on its way"
                    .into(),
            ),
        );
        app.party_action(P::SetDraft("Works for me".into()));
        app.party_action(P::Say);
        save(&app, "host");
        app.party_action(P::ChatTab(true));
        app.party_look(true);
        save(&app, "chat");
        app.page = Page::Settings;
        app.party_look(false);
        app.room_said(1, ToHost::Say("ready when you are".into()));
        save(&app, "more");

        let lines: Vec<Line> = std::mem::take(&mut app.party.room.lines);
        let queue: Vec<Queued> = std::mem::take(&mut app.party.room.queue);
        let mut side = member(Some(episode(NIGHT, 1)));
        side.members = vec![
            crate::party::Member {
                id: HOST,
                name: "Ren".into(),
                have: Have::Ready,
                reads: Have::Missing,
                version: crate::party::VERSION,
            },
            crate::party::Member {
                id: 1,
                name: "Mai".into(),
                have: Have::Missing,
                reads: Have::Missing,
                version: crate::party::VERSION,
            },
        ];
        app.party.role = Some(Role::Member(side));
        app.page = Page::Party;
        app.party.room.chat_tab = false;
        app.room_lines(lines);
        app.room_queue(queue);
        save(&app, "member");
    }
}
