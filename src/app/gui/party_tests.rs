//! Watch parties, end to end: two apps (each its own library and player)
//! on this machine, one hosting and one joining through the page.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::tests::*;
use super::*;
use crate::app::party_ui::{PartyAction, Role};

/// Tick both apps until `done` (each runs its own background work).
fn both(a: &mut Gui, b: &mut Gui, what: &str, done: impl Fn(&Gui, &Gui) -> bool) {
    let until = Instant::now() + Duration::from_secs(60);
    while !done(a, b) {
        assert!(Instant::now() < until, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(50));
        let _ = a.update(Message::Tick);
        let _ = b.update(Message::Tick);
    }
}

fn position(g: &Gui) -> f64 {
    g.player.as_ref().map_or(-1.0, |p| p.position())
}

fn paused(g: &Gui) -> bool {
    g.player.as_ref().is_some_and(|p| p.paused())
}

fn note(g: &Gui) -> String {
    g.app
        .status
        .as_ref()
        .map(|s| s.text.clone())
        .unwrap_or_default()
}

fn play(id: u64, episode: u32) -> Message {
    act(Action::Player(PlayerAction::Play { id, episode }))
}

/// A host and a member in a party (named Ren and Mai), on the party page.
fn party_of_two(host: &mut Gui, member: &mut Gui) {
    send(host, [edit(|g| g.app.page = Page::Party)]);
    type_into(host, "party-name", "Ren", false);
    click(host, "Start a party");
    wait(host, "the party to start", |g| g.app.party_size().is_some());
    wait_for(host, "Your party's code");
    let code = match &host.app.party.role {
        Some(Role::Host(h)) => h.code.clone(),
        _ => unreachable!(),
    };
    send(member, [edit(|g| g.app.page = Page::Party)]);
    type_into(member, "party-name", "Mai", false);
    type_into(member, "party-code", &code, false);
    click(member, "Join");
    both(host, member, "the member to join", |h, m| {
        h.app.party_size() == Some(2) && m.app.party_host_name().as_deref() == Some("Ren")
    });
}

/// AniList standing in: what it knows of "Show" (9) and "Night Tide" (5),
/// until dropped.
struct Known(#[allow(dead_code)] std::sync::RwLockWriteGuard<'static, ()>);

impl Known {
    fn new(rt: &tokio::runtime::Runtime) -> Self {
        use crate::mock_http::{mock, reply};
        use serde_json::json;
        let guard = crate::mock_http::mocked();
        let server = rt.block_on(mock(|req| {
            let asked: serde_json::Value = serde_json::from_slice(&req.body).unwrap_or_default();
            let Some(ids) = asked["variables"]["ids"].as_array() else {
                return reply(404, json!({}));
            };
            let all = [(9, "Show", 2), (5, "Night Tide", 12)];
            let media: Vec<_> = (all.iter().filter(|m| ids.contains(&json!(m.0))))
                .map(|(id, title, episodes)| {
                    json!({"id": id, "type": "ANIME", "format": "TV", "episodes": episodes,
                           "status": "FINISHED", "title": {"english": title}})
                })
                .collect();
            let page = json!({"pageInfo": {"hasNextPage": false}, "media": media});
            reply(200, json!({"data": {"Page": page}}))
        }));
        *crate::seadex::ANILIST_BASE.lock().unwrap() = Some(server.clone());
        *crate::seadex::KITSU_BASE.lock().unwrap() = Some(server);
        Known(guard)
    }
}

impl Drop for Known {
    fn drop(&mut self) {
        *crate::seadex::ANILIST_BASE.lock().unwrap() = None;
        *crate::seadex::KITSU_BASE.lock().unwrap() = None;
    }
}

/// The waiting room, before anything's played: they talk; the member asks
/// for an episode, and the host adds it; both see it's next, and who has
/// it, as the member's copy comes.
#[test]
fn a_waiting_room_to_talk_and_queue_in() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let _known = Known::new(&rt);
    let base = tempfile::tempdir().unwrap();
    let file = base.path().join("episode.mkv");
    std::fs::write(&file, b"an episode").unwrap();
    let (hb, mb) = (base.path().join("host"), base.path().join("member"));
    let both_files: [(&str, &Path); 2] = [("Show - 01.mkv", &file), ("Show - 02.mkv", &file)];
    let mut host = harness(&hb, &one_series(&hb, &both_files));
    let mut member = harness(&mb, &one_series(&mb, &[]));
    party_of_two(&mut host, &mut member);
    let screens = screens_dir(base.path(), "party-room");

    // What's said goes to both, and the news with it.
    type_into(&mut member, "party-chat", "hello! what's on?", true);
    assert_eq!(member.app.party.room.draft, "", "said");
    both(&mut host, &mut member, "the host to hear it", |h, m| {
        shows(h, "hello! what's on?") && shows(m, "hello! what's on?")
    });
    assert!(shows(&member, "Mai joined"), "the news too");
    // On another page: said in a note, and counted beside the party.
    send(&mut member, [edit(|g| g.app.page = Page::Home)]);
    let _ = member.update(Message::Tick);
    type_into(&mut host, "party-chat", "you choose", false);
    click(&mut host, "Send");
    both(&mut host, &mut member, "the member to hear it", |_, m| {
        note(m) == "Ren: you choose" && shows(m, "1 new")
    });

    // The member asks for an episode, on its page.
    send(&mut member, [act(Action::OpenSeries(9))]);
    wait_for(&mut member, "+ Queue");
    snapshot(&member, &screens.join("episodes"));
    click_nth(&mut member, "+ Queue", 1);
    assert!(
        note(&member).contains("Asked Ren to add Show · Episode 2"),
        "{}",
        note(&member)
    );
    both(&mut host, &mut member, "the host to be asked", |h, m| {
        shows(h, "Mai asks for this") && shows(m, "Asked for")
    });
    assert!(host.app.party_up_next().is_none(), "not queued yet");
    snapshot(&host, &screens.join("host-asked"));
    click(&mut host, "Add");
    both(&mut host, &mut member, "it to be queued", |h, m| {
        shows(h, "Asked for by Mai") && shows(m, "Queued")
    });
    assert!(note(&member).contains("Show · Episode 2: added to the queue"));

    // Both see who has it: the host does, the member's to download it.
    send(
        &mut member,
        [edit(|g| g.app.page = Page::Party), Message::Tick],
    );
    both(&mut host, &mut member, "who has it to be seen", |h, m| {
        shows(h, "1 of 2 have it") && shows(m, "1 of 2 have it") && shows(m, "↓ Download")
    });
    assert!(shows(&host, "✓ You have it"));
    assert_eq!(member.app.party_unread(), 0, "read, on the party's page");
    snapshot(&host, &screens.join("host"));
    snapshot(&member, &screens.join("member"));
    // Started now, it waits for the member.
    click(&mut host, "Start");
    both(&mut host, &mut member, "it to be chosen", |h, m| {
        shows(h, "Starts once Mai has it") && shows(m, "Ren chose Show · Episode 2")
    });
    assert!(host.app.party.room.queue.is_empty() && host.player.is_none());
    assert!(shows(&member, "You don't have this yet."));
    snapshot(&member, &screens.join("member-chosen"));
    click(&mut host, "Cancel");

    // The host's own goes in at once; the member's copy comes, and it's
    // ready for both.
    send(
        &mut host,
        [act(Action::Party(PartyAction::Add(vec![(9, 1)])))],
    );
    both(&mut host, &mut member, "the host's to be queued", |_, m| {
        shows(m, "Added by Ren") && shows(m, "1 of 2 have it")
    });
    let folder = member.app.library.find(9).unwrap().folder.clone();
    std::fs::copy(&file, folder.join("Show - 01.mkv")).unwrap();
    both(&mut host, &mut member, "both to have it", |h, m| {
        shows(h, "Everyone has it") && shows(m, "Everyone has it")
    });

    // Someone who comes later sees what's been said, and what's queued.
    let lb = base.path().join("late");
    let mut late = harness(&lb, &one_series(&lb, &[]));
    let code = match &host.app.party.role {
        Some(Role::Host(h)) => h.code.clone(),
        _ => unreachable!(),
    };
    let join = [
        PartyAction::SetName("Sora".into()),
        PartyAction::SetCode(code),
        PartyAction::Join,
    ];
    send(&mut late, join.map(|a| act(Action::Party(a))));
    send(&mut late, [edit(|g| g.app.page = Page::Party)]);
    both(&mut host, &mut late, "them to be told", |h, l| {
        shows(l, "you choose") && shows(l, "Added by Ren") && shows(h, "2 of 3 have it")
    });
    assert_eq!(late.app.party_unread(), 0, "it isn't new");
    send(&mut host, [act(Action::Party(PartyAction::Leave))]);
    both(&mut host, &mut member, "the member to hear", |_, m| {
        m.app.party.role.is_none()
    });
    assert!(member.app.party.room.lines.is_empty(), "it's over");
}

/// Reading together: the member's reader goes where the host is (a
/// novel's chapter and how far down it; a manga's page) whenever the host
/// moves; closed, it stays closed until they read along again; a volume
/// only the host has is said to be missing for the member.
#[test]
fn a_member_reads_along() {
    use crate::app::novel_reader_ui::NovelAction;
    use crate::app::reader_ui::ReaderAction;
    use crate::media::MediaKind;
    let base = tempfile::tempdir().unwrap();
    let (hb, mb) = (base.path().join("host"), base.path().join("member"));
    let mut host = harness(&hb, &one_series(&hb, &[]));
    let mut member = harness(&mb, &one_series(&mb, &[]));
    let png = crate::manga::epub::tests::png(40, 60, |_, _| false);
    for (g, only_host) in [(&mut host, true), (&mut member, false)] {
        let novel = crate::browse::Media {
            id: 40001,
            english: Some("Lamp Street Tales".into()),
            format: Some("NOVEL".into()),
            kind: MediaKind::Novel,
            ..Default::default()
        };
        let root = g.app.book_root(MediaKind::Novel);
        let folder = g.app.manga.library.add(&novel, &root).folder.clone();
        std::fs::create_dir_all(&folder).unwrap();
        crate::manga::epub::tests::make_book(&folder.join("Lamp Street Tales Vol. 1.epub"));
        if only_host {
            crate::manga::epub::tests::make_book(&folder.join("Lamp Street Tales Vol. 2.epub"));
        }
        let manga = crate::browse::Media {
            id: 30001,
            english: Some("Ink Road".into()),
            format: Some("MANGA".into()),
            ..Default::default()
        };
        let root = g.app.book_root(MediaKind::Manga);
        let folder = g.app.manga.library.add(&manga, &root).folder.clone();
        crate::manga::files::write_cbz(
            &folder.join("Ink Road - Ch. 001.cbz"),
            &[
                (png.clone(), "png"),
                (png.clone(), "png"),
                (png.clone(), "png"),
            ],
            &Default::default(),
        )
        .unwrap();
        g.app.manga.rescan(40001, true);
        g.app.manga.rescan(30001, true);
    }
    party_of_two(&mut host, &mut member);
    let reader = |a: ReaderAction| act(Action::Reader(a));
    let novel = |a: NovelAction| reader(ReaderAction::Novel(a));
    let novel_at = |g: &Gui| {
        g.app
            .reader
            .novel
            .as_ref()
            .map(|n| (n.key.clone(), n.part, n.spot))
    };

    // The host opens the volume: the member's opens too, where the host is.
    send(
        &mut host,
        [reader(ReaderAction::Open {
            id: 40001,
            key: "v1".into(),
        })],
    );
    both(
        &mut host,
        &mut member,
        "the member's reader to open",
        |_, m| novel_at(m).is_some_and(|(k, _, _)| k == "v1"),
    );
    wait_for(&mut host, "Lamp Street Tales · Volume 1");
    // On to chapter 1, and down it.
    send(
        &mut host,
        [novel(NovelAction::Next), novel(NovelAction::Spot(0.5))],
    );
    both(
        &mut host,
        &mut member,
        "the member at chapter 1, halfway",
        |_, m| novel_at(m).is_some_and(|(_, part, spot)| part == 1 && (spot - 0.5).abs() < 0.01),
    );
    // Looking around is the member's own, until the host moves.
    send(&mut member, [novel(NovelAction::Spot(0.1))]);
    for _ in 0..10 {
        let _ = host.update(Message::Tick);
        let _ = member.update(Message::Tick);
    }
    assert!(
        (novel_at(&member).unwrap().2 - 0.1).abs() < 0.01,
        "left where they looked"
    );
    send(&mut host, [novel(NovelAction::Spot(0.8))]);
    both(
        &mut host,
        &mut member,
        "the member moved with the host",
        |_, m| novel_at(m).is_some_and(|(_, _, spot)| (spot - 0.8).abs() < 0.01),
    );

    // The member closes theirs: it stays closed as the host reads on…
    send(&mut member, [reader(ReaderAction::Close)]);
    send(&mut host, [novel(NovelAction::Next)]);
    for _ in 0..20 {
        let _ = host.update(Message::Tick);
        let _ = member.update(Message::Tick);
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(member.app.reader.novel.is_none(), "closed");
    wait_for(&mut member, "Read along");
    // …until they read along again: where the host is now.
    click(&mut member, "Read along");
    both(
        &mut host,
        &mut member,
        "the member back with the host",
        |_, m| novel_at(m).is_some_and(|(_, part, _)| part == 3),
    );

    // A volume only the host has: said to be missing for the member.
    send(
        &mut host,
        [reader(ReaderAction::Open {
            id: 40001,
            key: "v2".into(),
        })],
    );
    both(
        &mut host,
        &mut member,
        "the host to hear Mai hasn't it",
        |h, _| h.app.party_reading_without() == ["Mai"],
    );
    // (What the party page says; the reader's over it.)
    assert_eq!(host.app.party_reading_without(), ["Mai"]);
    assert!(
        novel_at(&member).is_some_and(|(k, _, _)| k == "v1"),
        "theirs stays"
    );

    // A manga's chapter: the member's page follows the host's.
    send(
        &mut host,
        [reader(ReaderAction::Open {
            id: 30001,
            key: "1".into(),
        })],
    );
    both(
        &mut host,
        &mut member,
        "the member's chapter to open",
        |_, m| {
            m.app
                .reader
                .reading
                .as_ref()
                .is_some_and(|r| r.chapter.key() == "1")
        },
    );
    send(&mut host, [reader(ReaderAction::Turn(1))]);
    both(
        &mut host,
        &mut member,
        "the member's page to turn",
        |_, m| m.app.reader.reading.as_ref().is_some_and(|r| r.at == 1),
    );
    assert_eq!(
        member.app.party_reading_label().as_deref(),
        Some("Ink Road · Chapter 1 · page 2")
    );
    // The member's party page, their reader closed.
    send(&mut member, [reader(ReaderAction::Close)]);
    for _ in 0..3 {
        let _ = member.update(Message::Tick);
    }
    snapshot(
        &member,
        &screens_dir(base.path(), "party-reading").join("member"),
    );
}

#[test]
#[ignore = "needs GStreamer and ffmpeg"]
fn a_member_follows_the_hosts_player() {
    if !crate::gst_video::available() {
        eprintln!("skipping: no GStreamer");
        return;
    }
    let base = tempfile::tempdir().unwrap();
    let Some(sample) = crate::gst_video::tests::plain_sample(&base.path().join("sample"), 120)
    else {
        return;
    };
    let (hb, mb) = (base.path().join("host"), base.path().join("member"));
    let mut host = harness(&hb, &one_series(&hb, &[("Show - 01.mkv", &sample)]));
    let mut member = harness(&mb, &one_series(&mb, &[("Show - 01.mkv", &sample)]));

    // The host starts a party; the member joins with its code.
    send(&mut host, [edit(|g| g.app.page = Page::Party)]);
    type_into(&mut host, "party-name", "Ren", false);
    click(&mut host, "Start a party");
    wait(&mut host, "the party to start", |g| {
        g.app.party_size().is_some()
    });
    wait_for(&mut host, "Your party's code");
    let code = match &host.app.party.role {
        Some(Role::Host(h)) => h.code.clone(),
        _ => unreachable!(),
    };
    send(&mut member, [edit(|g| g.app.page = Page::Party)]);
    type_into(&mut member, "party-name", "Mai", false);
    type_into(&mut member, "party-code", &code, false);
    click(&mut member, "Join");
    both(&mut host, &mut member, "the member to join", |h, m| {
        h.app.party_size() == Some(2) && m.app.party_host_name().as_deref() == Some("Ren")
    });
    wait_for(&mut member, "You're in Ren's party");
    assert!(note(&host).contains("Mai joined"), "{}", note(&host));

    // The host plays the episode: it starts once the member says they have
    // it, and the member's player follows.
    send(&mut host, [play(9, 1)]);
    both(&mut host, &mut member, "both players to play", |h, m| {
        position(h) > 1.0 && position(m) > 1.0 && !paused(h) && !paused(m)
    });
    let mut h_list = host.app.party_people();
    h_list.sort_by_key(|p| p.0);
    assert_eq!(h_list[1].1, "Mai");
    assert_eq!(h_list[1].2, crate::party::Have::Ready);
    both(
        &mut host,
        &mut member,
        "the players to be together",
        |h, m| (position(h) - position(m)).abs() < 1.2,
    );

    // The member's pause asks the host; their player plays on.
    send(&mut member, [Message::Player(player::Msg::TogglePause)]);
    assert!(!paused(&member));
    both(&mut host, &mut member, "the host to hear it", |h, _| {
        note(h).contains("Mai asks you to pause")
    });
    // Moving around is the host's.
    let before = position(&member);
    send(&mut member, [Message::Player(player::Msg::SeekBy(30.0))]);
    assert!(position(&member) < before + 5.0);
    assert!(note(&member).contains("The host controls playback"));

    // The host pauses, seeks and plays: the member's player does too.
    send(&mut host, [Message::Player(player::Msg::TogglePause)]);
    both(&mut host, &mut member, "the member to pause", |_, m| {
        paused(m)
    });
    host.player.as_mut().unwrap().seek_to(70.0, true);
    both(&mut host, &mut member, "the member to seek", |_, m| {
        (position(m) - 70.0).abs() < 1.2
    });
    send(&mut host, [Message::Player(player::Msg::TogglePause)]);
    both(&mut host, &mut member, "both to play from there", |h, m| {
        !paused(m) && position(h) > 71.0 && (position(h) - position(m)).abs() < 1.2
    });

    // The host plays faster: so does the member, and they stay together;
    // the member can't change it.
    send(&mut host, [Message::Player(player::Msg::Speed(1.5))]);
    both(&mut host, &mut member, "the member at 1.5×", |_, m| {
        m.player.as_ref().is_some_and(|p| p.speed == 1.5)
    });
    send(&mut member, [Message::Player(player::Msg::Speed(1.0))]);
    assert_eq!(member.player.as_ref().unwrap().speed, 1.5);
    assert!(note(&member).contains("The host controls the speed"));
    let t = Instant::now();
    both(&mut host, &mut member, "a while at 1.5×", |_, _| {
        t.elapsed() > Duration::from_secs(4)
    });
    assert!(
        (position(&host) - position(&member)).abs() < 1.2,
        "{} and {}",
        position(&host),
        position(&member)
    );

    // The host closes the player: so does the member's.
    send(&mut host, [Message::Player(player::Msg::Back)]);
    both(
        &mut host,
        &mut member,
        "the member's player to close",
        |_, m| m.player.is_none(),
    );

    // The host ends the party: the member's told.
    send(&mut host, [act(Action::Party(PartyAction::Leave))]);
    both(&mut host, &mut member, "the member to hear", |_, m| {
        m.app.party.role.is_none()
    });
    assert!(note(&member).contains("The host ended the party"));
}

/// Nothing starts until everyone has the episode: the host's waits, and
/// starts once the member's copy is there.
#[test]
#[ignore = "needs GStreamer and ffmpeg"]
fn it_waits_for_everyone_to_have_the_episode() {
    if !crate::gst_video::available() {
        eprintln!("skipping: no GStreamer");
        return;
    }
    let base = tempfile::tempdir().unwrap();
    let Some(sample) = crate::gst_video::tests::plain_sample(&base.path().join("sample"), 30)
    else {
        return;
    };
    let (hb, mb) = (base.path().join("host"), base.path().join("member"));
    let mut host = harness(&hb, &one_series(&hb, &[("Show - 01.mkv", &sample)]));
    // The member has the series, but not the episode yet.
    let mut member = harness(&mb, &one_series(&mb, &[]));

    send(&mut host, [act(Action::Party(PartyAction::Host))]);
    wait(&mut host, "the party to start", |g| {
        g.app.party_size().is_some()
    });
    let code = match &host.app.party.role {
        Some(Role::Host(h)) => h.code.clone(),
        _ => unreachable!(),
    };
    send(
        &mut member,
        [
            act(Action::Party(PartyAction::SetCode(code))),
            act(Action::Party(PartyAction::Join)),
        ],
    );
    both(&mut host, &mut member, "the member to join", |h, _| {
        h.app.party_size() == Some(2)
    });

    send(&mut host, [play(9, 1)]);
    assert!(host.player.is_none(), "it waits");
    both(
        &mut host,
        &mut member,
        "the member to see it's missing",
        |h, m| m.app.party_episode().is_some() && !h.app.party_waiting_for().is_empty(),
    );
    send(&mut member, [edit(|g| g.app.page = Page::Party)]);
    wait_for(&mut member, "You don't have this yet.");
    send(&mut host, [edit(|g| g.app.page = Page::Party)]);
    assert!(shows_containing(&host, "Starts once"));

    // The member's copy arrives: it starts for both.
    let folder = member.app.library.find(9).unwrap().folder.clone();
    std::fs::copy(&sample, folder.join("Show - 01.mkv")).unwrap();
    both(&mut host, &mut member, "both to play", |h, m| {
        position(h) > 0.5 && position(m) > 0.5
    });
    send(&mut host, [act(Action::Party(PartyAction::Leave))]);
}

/// What's queued plays next, at once if everyone has it, for everyone; if
/// someone hasn't, the players close, and it's waited for; and at the end
/// of the last, everyone's back in the waiting room.
#[test]
#[ignore = "needs GStreamer and ffmpeg"]
fn what_is_queued_plays_next() {
    if !crate::gst_video::available() {
        eprintln!("skipping: no GStreamer");
        return;
    }
    let rt = tokio::runtime::Runtime::new().unwrap();
    let _known = Known::new(&rt);
    let base = tempfile::tempdir().unwrap();
    let Some(sample) = crate::gst_video::tests::plain_sample(&base.path().join("sample"), 30)
    else {
        return;
    };
    let (hb, mb) = (base.path().join("host"), base.path().join("member"));
    let files: [(&str, &Path); 3] = [
        ("Show - 01.mkv", &sample),
        ("Show - 02.mkv", &sample),
        ("Show - 03.mkv", &sample),
    ];
    let mut host = harness(&hb, &one_series(&hb, &files));
    let mut member = harness(&mb, &one_series(&mb, &files[1..]));
    party_of_two(&mut host, &mut member);
    let on = |g: &Gui, n: u32| g.player.as_ref().is_some_and(|p| p.episode == n);

    // Episode 3 first (the series' own next would be another).
    let add = |all: Vec<(u64, u32)>| act(Action::Party(PartyAction::Add(all)));
    send(&mut host, [add(vec![(9, 3), (9, 1)])]);
    both(&mut host, &mut member, "both to have it", |h, _| {
        shows(h, "Everyone has it")
    });
    send(&mut host, [play(9, 2)]);
    both(&mut host, &mut member, "both to play", |h, m| {
        on(h, 2) && on(m, 2) && position(h) > 1.0 && position(m) > 1.0
    });
    assert_eq!(host.next_label().as_deref(), Some("Episode 3"));
    // The chat, beside the player: closed, what's said is a note.
    type_chat(&mut member, "nice");
    both(&mut host, &mut member, "the host to hear it", |h, _| {
        note(h) == "Mai: nice" && h.app.party_unread() == 1
    });
    let full = host.player.as_ref().unwrap().view_px;
    send(&mut host, [edit(|g| g.show_chat(true)), Message::Tick]);
    assert_eq!(host.app.party_unread(), 0);
    assert!(shows(&host, "nice"));
    assert!(host.player.as_ref().unwrap().view_px.0 < full.0, "narrower");
    let screens = screens_dir(base.path(), "party-player");
    snapshot(&host, &screens.join("host"));
    send(&mut host, [edit(|g| g.show_chat(false))]);

    // Next: the queue's, from its start, with nobody waiting.
    host.player.as_mut().unwrap().seek_to(20.0, true);
    both(&mut host, &mut member, "the member to seek", |_, m| {
        position(m) > 18.0
    });
    send(&mut host, [Message::Player(player::Msg::Next)]);
    let t = Instant::now();
    both(&mut host, &mut member, "both to be on the next", |h, m| {
        assert!(h.player.is_some(), "the host's never closes");
        on(h, 3) && on(m, 3) && position(m) > 0.5
    });
    assert!(t.elapsed() < Duration::from_secs(8), "{:?}", t.elapsed());
    assert!(position(&member) < 8.0, "from its start");

    // The next one, the member hasn't: both players close, and it's waited
    // for in the waiting room.
    send(&mut host, [Message::Player(player::Msg::Next)]);
    both(&mut host, &mut member, "both to be waiting", |h, m| {
        h.player.is_none() && m.player.is_none() && shows(h, "Starts once Mai has it")
    });
    assert!(matches!(member.app.page, Page::Party));
    assert_eq!(
        host.app.party_episode().unwrap().episode,
        1,
        "still the one"
    );
    let folder = member.app.library.find(9).unwrap().folder.clone();
    std::fs::copy(&sample, folder.join("Show - 01.mkv")).unwrap();
    both(&mut host, &mut member, "both to play it", |h, m| {
        on(h, 1) && on(m, 1) && position(m) > 0.5
    });

    // Its end, with nothing queued (and the series' next not played by
    // itself, as set): the next one's offered. After the last, everyone's
    // back.
    host.app.settings.player.autoplay = false;
    host.player.as_mut().unwrap().seek_to(27.0, true);
    both(&mut host, &mut member, "its end", |h, _| {
        h.player.as_ref().is_some_and(|p| p.ended)
    });
    assert_eq!(host.next_label().as_deref(), Some("Episode 2"));
    send(&mut host, [play(9, 3)]);
    both(&mut host, &mut member, "the last to play", |h, m| {
        on(h, 3) && on(m, 3) && position(m) > 0.5
    });
    host.player.as_mut().unwrap().seek_to(27.0, true);
    both(&mut host, &mut member, "everyone back", |h, m| {
        h.player.is_none() && m.player.is_none()
    });
    assert!(matches!(host.app.page, Page::Party) && matches!(member.app.page, Page::Party));
    send(&mut host, [act(Action::Party(PartyAction::Leave))]);
}

/// Say something in the party.
fn type_chat(g: &mut Gui, text: &str) {
    let say = [PartyAction::SetDraft(text.into()), PartyAction::Say];
    send(g, say.map(|a| act(Action::Party(a))));
}

/// Host a party for a phone (by hand: `ICHIOSHI_PARTY_RELAY=1`, over
/// iroh's relays). The code goes to `$PARTY_CODE_FILE`; once someone's
/// joined and has the episode, it plays, pauses, seeks and plays again,
/// closes and ends, saying what it does.
#[test]
#[ignore = "by hand, with a phone"]
fn hosts_for_a_phone() {
    let Some(sample) = std::env::var_os("PARTY_SAMPLE").map(std::path::PathBuf::from) else {
        eprintln!("skipping: by hand, with PARTY_SAMPLE and PARTY_CODE_FILE");
        return;
    };
    let base = tempfile::tempdir().unwrap();
    let hb = base.path().join("host");
    let mut host = harness(&hb, &one_series(&hb, &[("Show - 01.mkv", &sample)]));
    send(&mut host, [edit(|g| g.app.page = Page::Party)]);
    type_into(&mut host, "party-name", "Desk", false);
    click(&mut host, "Start a party");
    wait(&mut host, "the party to start", |g| {
        g.app.party_size().is_some()
    });
    let code = match &host.app.party.role {
        Some(Role::Host(h)) => h.code.clone(),
        _ => unreachable!(),
    };
    std::fs::write(std::env::var_os("PARTY_CODE_FILE").unwrap(), &code).unwrap();
    eprintln!("code written ({} characters)", code.len());
    let until = Instant::now() + Duration::from_secs(600);
    while host.app.party_size() != Some(2) {
        assert!(Instant::now() < until, "nobody joined");
        std::thread::sleep(Duration::from_millis(100));
        let _ = host.update(Message::Tick);
    }
    eprintln!("joined: {:?}", host.app.party_people());
    send(&mut host, [play(9, 1)]);
    let mut step = 0;
    let mut at = Instant::now();
    let mut last = Instant::now();
    loop {
        std::thread::sleep(Duration::from_millis(100));
        let _ = host.update(Message::Tick);
        if last.elapsed() > Duration::from_secs(2) {
            last = Instant::now();
            eprintln!(
                "host at {:.1} {} · {:?} · note: {}",
                position(&host),
                if paused(&host) { "paused" } else { "playing" },
                host.app
                    .party_people()
                    .iter()
                    .map(|p| (p.1.clone(), p.2))
                    .collect::<Vec<_>>(),
                note(&host)
            );
        }
        if host.player.is_none() && step == 0 {
            at = Instant::now();
            continue;
        }
        let t = at.elapsed().as_secs();
        let next = match step {
            0 if t >= 25 => Some("pause"),
            1 if t >= 40 => Some("seek to 100"),
            2 if t >= 55 => Some("play"),
            3 if t >= 75 => Some("close"),
            4 if t >= 85 => Some("end"),
            5 if t >= 88 => break,
            _ => None,
        };
        if let Some(what) = next {
            eprintln!(">>> {what} (host at {:.1})", position(&host));
            match step {
                0 | 2 => send(&mut host, [Message::Player(player::Msg::TogglePause)]),
                1 => host.player.as_mut().unwrap().seek_to(100.0, true),
                3 => send(&mut host, [Message::Player(player::Msg::Back)]),
                _ => send(&mut host, [act(Action::Party(PartyAction::Leave))]),
            }
            step += 1;
        }
    }
}

/// A party: the host ("Ren") with the episode, and a member ("Mai")
/// downloading its release with BitTorrent (a torrent with no other peers),
/// with a debrid service set up too if `debrid`. The member's episode
/// folder, and the release's bytes.
fn torrenting_member(base: &Path, debrid: bool) -> Option<(Harness, Harness, PathBuf, Vec<u8>)> {
    if !crate::gst_video::available() {
        eprintln!("skipping: no GStreamer");
        return None;
    }
    let sample = crate::gst_video::tests::plain_sample(&base.join("sample"), 20)?;
    let (hb, mb) = (base.join("host"), base.join("member"));
    let mut host = harness(&hb, &one_series(&hb, &[("Show - 01.mkv", &sample)]));
    let mut member = harness(&mb, &one_series(&mb, &[]));
    wait(&mut member, "the member's torrent engine", |g| {
        g.app.engine().is_some()
    });
    if debrid {
        let c = &mut member.app.debrid.config;
        c.enabled = true;
        c.keys.insert(c.provider, "a key".into());
    }

    send(
        &mut host,
        [
            act(Action::Party(PartyAction::SetName("Ren".into()))),
            act(Action::Party(PartyAction::Host)),
        ],
    );
    wait(&mut host, "the party to start", |g| {
        g.app.party_size().is_some()
    });
    let code = match &host.app.party.role {
        Some(Role::Host(h)) => h.code.clone(),
        _ => unreachable!(),
    };
    send(
        &mut member,
        [
            act(Action::Party(PartyAction::SetName("Mai".into()))),
            act(Action::Party(PartyAction::SetCode(code))),
            act(Action::Party(PartyAction::Join)),
        ],
    );
    both(&mut host, &mut member, "the member to join", |h, _| {
        h.app.party_size() == Some(2)
    });

    // The host's app sets the episode's default tracks, in the file: the
    // host's copy isn't quite the release any more, but it keeps what it
    // changed.
    wait(&mut host, "the host's default tracks", |g| {
        let s = g.app.library.find(9).unwrap();
        g.app.pending_defaults(s, &Default::default()).is_empty()
    });
    let host_file = host
        .app
        .library
        .find(9)
        .unwrap()
        .folder
        .join("Show - 01.mkv");
    assert_ne!(
        std::fs::read(&host_file).unwrap(),
        std::fs::read(&sample).unwrap(),
        "the host's copy changed"
    );
    assert!(
        host.app.library.find(9).unwrap().applied["Show - 01.mkv"]
            .original
            .is_some()
    );

    // The member downloads the release (as it came) with BitTorrent.
    let bytes = std::fs::read(&sample).unwrap();
    let torrent = crate::party_seed::tests::torrent(&[("Show - 01.mkv", &bytes)], 65_536);
    let hash = crate::engine::info_hash_of(&torrent).unwrap();
    let folder = member.app.library.find(9).unwrap().folder.clone();
    member
        .app
        .library
        .find_mut(9)
        .unwrap()
        .downloads
        .insert(hash);
    let engine = member.app.engine().unwrap();
    member
        ._rt_handle()
        .block_on(engine.download(torrent, None, folder.clone()))
        .unwrap();
    Some((host, member, folder, bytes))
}

/// A member whose only way to download is BitTorrent gets the episode from
/// the host, who stops sharing it once the member has it; then it plays
/// for both.
#[test]
#[ignore = "needs GStreamer and ffmpeg"]
fn the_host_shares_the_episode_with_a_member() {
    let base = tempfile::tempdir().unwrap();
    let Some((mut host, mut member, folder, bytes)) = torrenting_member(base.path(), false) else {
        return;
    };
    // The host plays it: it waits for the member, who gets it from the host.
    send(&mut host, [play(9, 1)]);
    assert!(host.player.is_none(), "it waits");
    both(&mut host, &mut member, "the host to share it", |h, _| {
        !h.app.party.share.seeding.is_empty()
    });
    assert!(
        note(&host).contains("Sharing the episode with Mai"),
        "{}",
        note(&host)
    );
    both(&mut host, &mut member, "the member to have it", |h, m| {
        h.app.party.share.seeding.is_empty()
            && m.app.party_waiting_for().is_empty()
            && h.app.party_waiting_for().is_empty()
    });
    assert_eq!(
        std::fs::metadata(folder.join("Show - 01.mkv"))
            .unwrap()
            .len(),
        bytes.len() as u64
    );
    assert!(
        note(&host).contains("Mai has the episode now, so sharing has stopped")
            || host.player.is_some(),
        "{}",
        note(&host)
    );
    both(&mut host, &mut member, "both to play", |h, m| {
        position(h) > 0.5 && position(m) > 0.5
    });
    send(&mut host, [act(Action::Party(PartyAction::Leave))]);
}

/// A member with another way to download (a debrid service here) doesn't
/// ask the party: nobody seeds, even while they're torrenting it.
#[test]
#[ignore = "needs GStreamer and ffmpeg"]
fn nobody_seeds_to_a_member_with_another_way() {
    let base = tempfile::tempdir().unwrap();
    let Some((mut host, mut member, _, _)) = torrenting_member(base.path(), true) else {
        return;
    };
    assert!(!member.app.torrent_only());
    send(&mut host, [play(9, 1)]);
    both(
        &mut host,
        &mut member,
        "the host to see the member downloading",
        |h, _| {
            h.app
                .party_people()
                .iter()
                .any(|p| p.1 == "Mai" && matches!(p.2, crate::party::Have::Downloading(_)))
        },
    );
    let until = Instant::now() + Duration::from_secs(5);
    while Instant::now() < until {
        std::thread::sleep(Duration::from_millis(50));
        let _ = host.update(Message::Tick);
        let _ = member.update(Message::Tick);
        assert!(host.app.party.share.seeding.is_empty(), "the host seeded");
        assert!(member.app.party.share.peers.is_empty());
    }
    send(&mut host, [act(Action::Party(PartyAction::Leave))]);
}
