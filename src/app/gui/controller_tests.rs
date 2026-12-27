//! The controller UI, driven as a Steam Deck would: its buttons pressed,
//! the focus moved round the pages (its widget operations run over what's
//! drawn, as the app's runtime runs them), the mouse used again; and
//! screenshots of it (`LIVE_TEST_DIR=<dir>` keeps them).

use std::path::Path;

use iced::futures::{FutureExt, StreamExt};
use iced::{Size, Theme};
use iced_runtime::user_interface::{self, UserInterface};

use super::nav::Dir;
use super::pad::{Button, Input};
use super::tests::{Offline, harness, screens_dir};
use super::*;
use crate::controller::{Family, Mode};
use crate::library::{Library, NewSeries, Watch};

/// The app's window, drawn as the app draws it: what's in its widgets (the
/// focus, scrolling) kept from one frame to the next.
struct Screen {
    cache: user_interface::Cache,
    renderer: iced::Renderer,
}

impl Screen {
    fn new(gui: &Gui) -> Self {
        use iced::advanced::renderer::Headless;
        // (A simulator loads the app's fonts.)
        drop(super::tests::simulator(gui));
        let renderer =
            iced::futures::executor::block_on(iced::Renderer::new(INTER, iced::Pixels(16.0), None))
                .expect("a headless renderer");
        Self {
            cache: user_interface::Cache::default(),
            renderer,
        }
    }

    fn with_ui<T>(
        &mut self,
        gui: &Gui,
        f: impl FnOnce(&mut UserInterface<'_, Message, Theme, iced::Renderer>, &mut iced::Renderer) -> T,
    ) -> T {
        super::style::set_width(gui.window.width);
        let mut ui = UserInterface::build(
            gui.view(),
            gui.window,
            std::mem::take(&mut self.cache),
            &mut self.renderer,
        );
        let out = f(&mut ui, &mut self.renderer);
        self.cache = ui.into_cache();
        out
    }

    /// Run what a message's task does as the app would: its widget
    /// operations over what's drawn, and the messages they send, until
    /// nothing more's ready (what waits on the network isn't run).
    fn run(&mut self, gui: &mut Gui, task: Task<Message>) {
        let mut pending = vec![task];
        let mut rounds = 0;
        while let Some(task) = pending.pop() {
            rounds += 1;
            assert!(rounds < 500, "tasks that never end");
            let Some(mut stream) = iced_runtime::task::into_stream(task) else {
                continue;
            };
            while let Some(Some(action)) = stream.next().now_or_never() {
                match action {
                    iced_runtime::Action::Output(m) => pending.push(gui.update(m)),
                    iced_runtime::Action::Widget(op) => self.operate(gui, op),
                    _ => {}
                }
            }
        }
    }

    fn operate(&mut self, gui: &Gui, op: Box<dyn iced::advanced::widget::Operation>) {
        use iced::advanced::widget::operation::Outcome;
        self.with_ui(gui, |ui, renderer| {
            let mut current = Some(op);
            while let Some(mut op) = current.take() {
                ui.operate(renderer, op.as_mut());
                if let Outcome::Chain(next) = op.finish() {
                    current = Some(next);
                }
            }
        });
    }

    /// A message, as the app gets it.
    fn send(&mut self, gui: &mut Gui, m: Message) {
        let task = gui.update(m);
        self.run(gui, task);
    }

    fn press(&mut self, gui: &mut Gui, b: Button) {
        self.send(gui, Message::Pad(Input::Press(b)));
    }

    fn go(&mut self, gui: &mut Gui, d: Dir) {
        self.send(gui, Message::Pad(Input::Move(d)));
    }

    /// Mouse events over the window (what they send, sent).
    fn mouse(&mut self, gui: &mut Gui, events: &[iced::Event], at: iced::Point) {
        let mut messages = Vec::new();
        self.with_ui(gui, |ui, renderer| {
            let _ = ui.update(
                events,
                iced::mouse::Cursor::Available(at),
                renderer,
                &mut iced::advanced::clipboard::Null,
                &mut messages,
            );
        });
        for m in messages {
            self.send(gui, m);
        }
    }

    /// A screenshot at the window's size in pixels (the controller UI's
    /// drawn bigger: its points are).
    fn shot(&mut self, gui: &Gui, path: &Path) {
        use iced::advanced::renderer::Headless;
        let scale = gui.pad.scale;
        // (Pictures are decoded in the background: drawn a few times.)
        for _ in 0..4 {
            self.with_ui(gui, |ui, renderer| {
                ui.draw(
                    renderer,
                    &Theme::Dark,
                    &iced::advanced::renderer::Style {
                        text_color: iced::Color::WHITE,
                    },
                    iced::mouse::Cursor::Unavailable,
                );
                let _ = renderer.screenshot(iced::Size::new(8, 8), 1.0, iced::Color::BLACK);
            });
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        self.with_ui(gui, |ui, renderer| {
            let base = iced::theme::Base::base(&Theme::Dark);
            let mut ignored = Vec::new();
            let _ = ui.update(
                &[iced::Event::Window(iced::window::Event::RedrawRequested(
                    iced::time::Instant::now(),
                ))],
                iced::mouse::Cursor::Unavailable,
                renderer,
                &mut iced::advanced::clipboard::Null,
                &mut ignored,
            );
            ui.draw(
                renderer,
                &Theme::Dark,
                &iced::advanced::renderer::Style {
                    text_color: base.text_color,
                },
                iced::mouse::Cursor::Unavailable,
            );
            let size = iced::Size::new(
                (gui.window.width * scale).round() as u32,
                (gui.window.height * scale).round() as u32,
            );
            let rgba = renderer.screenshot(size, scale, base.background_color);
            image::RgbaImage::from_raw(size.width, size.height, rgba)
                .unwrap()
                .save(path)
                .unwrap();
        });
    }
}

/// Made-up series, with an episode or two on disk, and covers.
const SHOWS: [(&str, &str, (u8, u8, u8)); 6] = [
    ("Lamp Street", "TV", (0x6b, 0x5c, 0xe8)),
    ("Night Tide", "TV", (0x1f, 0x8a, 0x9c)),
    ("Paper Moon Club", "TV", (0xd0, 0x6a, 0x4a)),
    ("Salt Harbor", "MOVIE", (0x3a, 0x6f, 0xc4)),
    ("Glass Orchard", "TV", (0x5a, 0xa0, 0x52)),
    ("Kite Weather", "TV", (0xc4, 0x48, 0x8a)),
];

/// A cover: two of its color, top to bottom, and a band.
fn cover((r, g, b): (u8, u8, u8)) -> Vec<u8> {
    let img = image::RgbImage::from_fn(230, 325, |_, y| {
        let t = y as f32 / 325.0;
        let k = |c: u8| (f32::from(c) * (1.15 - 0.75 * t)).clamp(0.0, 255.0) as u8;
        if (200..214).contains(&y) {
            image::Rgb([240, 236, 228])
        } else {
            image::Rgb([k(r), k(g), k(b)])
        }
    });
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

/// The GUI on a library of `SHOWS` (with nothing fetched: AniList and
/// Kitsu aren't there), at a Steam Deck's screen size.
fn deck(base: &Path) -> super::tests::Harness {
    let state = base.join("state");
    let mut library = Library::load(state.join("library.json"), &base.join("library"));
    for (i, (title, format, _)) in SHOWS.iter().enumerate() {
        let id = 7000 + i as u64;
        let new = NewSeries {
            anilist_id: id,
            english: Some((*title).into()),
            format: Some((*format).into()),
            episodes: Some(12),
            cover: Some(format!("https://covers.invalid/{id}.png")),
            ..Default::default()
        };
        let folder = library.add(&new, &base.join("library")).folder.clone();
        std::fs::create_dir_all(&folder).unwrap();
        for ep in 1..=3 {
            std::fs::write(
                folder.join(format!("[Group] {title} - {ep:02} (1080p).mkv")),
                b"",
            )
            .unwrap();
        }
        // (All added at once: the newest come first, and the clock's second
        // may turn while they're added.)
        let s = library.find_mut(id).unwrap();
        s.added = 1_700_000_000;
        // The first two are being watched (the shelf on top).
        if i < 2 {
            s.watched.insert(
                1,
                Watch {
                    position: 1400.0,
                    duration: 1420.0,
                    done: true,
                    at: 1,
                },
            );
            s.watched.insert(
                2,
                Watch {
                    position: 610.0,
                    duration: 1420.0,
                    done: false,
                    at: 2,
                },
            );
        }
    }
    library.save_or_warn();
    let mut h = harness(base, &state);
    for (i, (_, _, color)) in SHOWS.iter().enumerate() {
        h.images.loaded(
            format!("https://covers.invalid/{}.png", 7000 + i),
            Some(super::images::picture(cover(*color))),
        );
    }
    super::tests::wait(&mut h, "the library's stats", |g| {
        g.app.pages.stats.len() == g.app.library.series.len()
    });
    // A Steam Deck's screen (1280×800, drawn at 1).
    let _ = h.gui.update(Message::Resized(
        iced::window::Id::unique(),
        Size::new(1280.0, 800.0),
    ));
    h
}

#[test]
fn a_controller_brings_up_its_ui_and_moves_round_the_app() {
    let _net = Offline::new();
    let base = tempfile::tempdir().unwrap();
    let mut h = deck(base.path());
    let shots = screens_dir(base.path(), "controller");
    let mut s = Screen::new(&h);
    s.with_ui(&h, |_, _| ());
    assert!(!h.controller_ui());
    // The first press brings up the controller UI (and does nothing else):
    // bigger, the focus on the page.
    s.press(&mut h, Button::South);
    assert!(h.controller_ui());
    assert!((h.pad.scale - 1.15).abs() < 1e-3);
    assert!((h.window.width - 1280.0 / 1.15).abs() < 0.5);
    assert!(matches!(h.app.page, Page::Home));
    s.shot(&h, &shots.join("library.png"));
    let first = h.pad.focus.clone().expect("the focus, on the page");
    // It starts on the first "continue watching" card (X plays it).
    assert_eq!(first.also.as_deref(), Some("Play episode 2"));
    // Right: the next card; down: the posters. (Under the first in the
    // themes that have it as wide as the page.)
    s.go(&mut h, second_card());
    assert_eq!(
        h.pad.focus.as_ref().and_then(|f| f.also.as_deref()),
        Some("Play episode 2")
    );
    s.go(&mut h, Dir::Down);
    s.go(&mut h, Dir::Down);
    let poster = h.pad.focus.clone().unwrap();
    assert!(poster.also.is_none() && !poster.field && !poster.choice);
    s.shot(&h, &shots.join("library-posters.png"));
    // A opens the series; B goes back, to the poster it was on.
    s.press(&mut h, Button::South);
    let Page::Anime(ap) = &h.app.page else {
        panic!(
            "not a series' page: {:?}",
            std::mem::discriminant(&h.app.page)
        );
    };
    assert!(SHOWS.iter().any(|(t, _, _)| ap.anime.title == *t));
    assert!(h.pad.focus.is_some(), "the focus, on the series' page");
    s.shot(&h, &shots.join("series.png"));
    // Down the page: to an episode's row (its name plays it).
    for _ in 0..12 {
        s.go(&mut h, Dir::Down);
    }
    s.shot(&h, &shots.join("series-episodes.png"));
    s.press(&mut h, Button::East);
    assert!(matches!(h.app.page, Page::Home));
    // The places: RB, LB.
    s.press(&mut h, Button::R1);
    assert!(!matches!(h.app.page, Page::Home));
    s.press(&mut h, Button::L1);
    assert!(matches!(h.app.page, Page::Home));
    // The kinds: RT (manga), LT (back to anime).
    s.press(&mut h, Button::R2);
    assert_eq!(h.app.kind(), crate::media::MediaKind::Manga);
    s.press(&mut h, Button::L2);
    assert_eq!(h.app.kind(), crate::media::MediaKind::Anime);

    // A dropdown (the library's types): A lists its options, A picks one.
    // (Back on the first card; the types are under it.)
    let on_choice = |h: &Gui| h.pad.focus.as_ref().is_some_and(|f| f.choice);
    assert_eq!(
        h.pad.focus.as_ref().and_then(|f| f.also.as_deref()),
        Some("Play episode 2")
    );
    if second_card() == Dir::Down {
        s.go(&mut h, Dir::Down);
    }
    s.go(&mut h, Dir::Down);
    assert!(on_choice(&h), "no dropdown found");
    s.press(&mut h, Button::South);
    let choices = h.pad.choosing.clone().expect("the dropdown's options");
    let names: Vec<&str> = choices.options.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names[0], "All types");
    assert_eq!(choices.chosen, Some(0));
    s.shot(&h, &shots.join("choosing.png"));
    s.go(&mut h, Dir::Down);
    s.press(&mut h, Button::South);
    assert!(h.pad.choosing.is_none());
    assert!(h.lib_type.is_some(), "a type picked");

    // Settings (the menu button): the controller's own, with its buttons
    // named as on a PlayStation's.
    s.send(&mut h, Message::Pad(Input::Family(Family::PlayStation)));
    s.press(&mut h, Button::Start);
    assert!(matches!(h.app.page, Page::Settings));
    s.shot(&h, &shots.join("settings-playstation.png"));

    // The mouse moved: the usual UI, as it was.
    let at = iced::Point::new(300.0, 300.0);
    s.mouse(
        &mut h,
        &[iced::Event::Mouse(iced::mouse::Event::CursorMoved {
            position: at,
        })],
        at,
    );
    let far = iced::Point::new(340.0, 330.0);
    s.mouse(
        &mut h,
        &[iced::Event::Mouse(iced::mouse::Event::CursorMoved {
            position: far,
        })],
        far,
    );
    assert!(!h.controller_ui());
    assert!((h.window.width - 1280.0).abs() < 0.5);
    assert!(h.pad.focus.is_none());
    // Set to be always up, it stays.
    h.app.settings.controller.mode = Mode::Always;
    s.send(&mut h, Message::Pointer);
    assert!(h.controller_ui());
}

#[test]
fn a_dialog_keeps_the_focus_and_gives_it_back() {
    let _net = Offline::new();
    let base = tempfile::tempdir().unwrap();
    let mut h = deck(base.path());
    let shots = screens_dir(base.path(), "controller-dialog");
    let mut s = Screen::new(&h);
    s.press(&mut h, Button::South);
    s.go(&mut h, second_card());
    let before = h.pad.focus.clone();
    // The languages dialog (from the library's "Change…").
    s.send(&mut h, act(Action::OpenLanguages));
    assert!(h.app.pages.languages.is_some());
    assert!(h.pad.focus.is_some(), "the focus, in the dialog");
    s.shot(&h, &shots.join("dialog.png"));
    // Moving can't leave it.
    for _ in 0..20 {
        s.go(&mut h, Dir::Up);
        s.go(&mut h, Dir::Left);
    }
    assert!(h.app.pages.languages.is_some());
    // B closes it; the focus is back where it was.
    s.press(&mut h, Button::East);
    assert!(h.app.pages.languages.is_none());
    assert_eq!(h.pad.focus, before);
    // (The second card, not the first: A opens it.)
    s.press(&mut h, Button::South);
    let Page::Anime(ap) = &h.app.page else {
        panic!("nothing pressed");
    };
    assert_eq!(ap.anime.title, "Night Tide");
}

/// Where the second "continue watching" card is from the first.
fn second_card() -> Dir {
    use super::look::{Look, now};
    match now() {
        Look::Theatre | Look::Billboard | Look::Magazine => Dir::Down,
        _ => Dir::Right,
    }
}

/// Discover's scores, picked from their menus: the most isn't offered under
/// the least picked. The focus is on the menu again once its list is gone,
/// not back where the page starts.
#[test]
fn discovers_scores_are_picked() {
    use crate::browse::Scores;
    let _net = Offline::new();
    let base = tempfile::tempdir().unwrap();
    let mut h = deck(base.path());
    let shots = screens_dir(base.path(), "controller");
    let mut s = Screen::new(&h);
    s.with_ui(&h, |_, _| ());
    s.press(&mut h, Button::South);
    while !matches!(h.app.page, Page::Discover) {
        s.press(&mut h, Button::R1);
        assert!(!matches!(h.app.page, Page::Home), "no Discover");
    }
    // A picks from the menu whose first choice is `menu`, along the row
    // (B out of the others' lists), the `within`th from where it is.
    let mut choose =
        |h: &mut super::tests::Harness, menu: &str, pick: &str, within: usize| -> Vec<String> {
            for _ in 0..within {
                if h.pad.focus.as_ref().is_some_and(|f| f.choice) {
                    s.press(h, Button::South);
                    let list = h.pad.choosing.clone().expect("a menu's choices");
                    let names: Vec<String> = list.options.iter().map(|(n, _)| n.clone()).collect();
                    if names[0] == menu {
                        let at = names.iter().position(|n| n == pick).expect(pick);
                        for _ in list.chosen.unwrap_or(0)..at {
                            s.go(h, Dir::Down);
                        }
                        s.shot(h, &shots.join("discover-scores.png"));
                        s.press(h, Button::South);
                        return names;
                    }
                    s.press(h, Button::East);
                }
                s.go(h, Dir::Right);
            }
            panic!("no menu {menu} within {within}");
        };
    choose(&mut h, "Min score: any", "Min score: 70%", 4);
    assert_eq!(h.app.discover.filter.scores.min, Some(70));
    // (Still on it; the other's the next.)
    choose(&mut h, "Min score: any", "Min score: 70%", 1);
    let most = choose(&mut h, "Max score: any", "Max score: 85%", 2);
    assert_eq!(most.last().unwrap(), "Max score: 70%");
    let both = Scores {
        min: Some(70),
        max: Some(85),
    };
    assert_eq!(h.app.discover.filter.scores, both);
}

/// A note in the corner (a download done, say) leaves the focus where it
/// is, on a page as in a dropdown's list; so does its going.
#[test]
fn a_note_leaves_the_focus_where_it_is() {
    let _net = Offline::new();
    let base = tempfile::tempdir().unwrap();
    let mut h = deck(base.path());
    let mut s = Screen::new(&h);
    s.with_ui(&h, |_, _| ());
    s.press(&mut h, Button::South);
    // On the second card, as a note comes, or goes.
    for note in [true, false] {
        h.app.status = None;
        if !note {
            h.app.set_info("Paper Moon Club: episode 3 is here");
        }
        s.with_ui(&h, |_, _| ());
        s.go(&mut h, second_card());
        h.app.status = None;
        if note {
            h.app.set_info("Paper Moon Club: episode 3 is here");
        }
        s.with_ui(&h, |_, _| ());
        s.press(&mut h, Button::South);
        let Page::Anime(ap) = &h.app.page else {
            panic!("nothing pressed (a note come: {note})");
        };
        assert_eq!(ap.anime.title, "Night Tide", "as a note comes: {note}");
        h.app.status = None;
        // (Back: on the first card again.)
        s.press(&mut h, Button::East);
    }
    // In a dropdown's list (the types, under the cards).
    for _ in 0..4 {
        if h.pad.focus.as_ref().is_some_and(|f| f.choice) {
            break;
        }
        s.go(&mut h, Dir::Down);
    }
    s.press(&mut h, Button::South);
    assert!(h.pad.choosing.is_some(), "the dropdown's options");
    s.go(&mut h, Dir::Down);
    h.app.set_info("Paper Moon Club: episode 3 is here");
    s.with_ui(&h, |_, _| ());
    s.press(&mut h, Button::South);
    assert!(h.lib_type.is_some(), "the second option picked");
}

#[test]
fn a_controller_in_another_app_does_nothing_here() {
    let _net = Offline::new();
    let base = tempfile::tempdir().unwrap();
    let mut h = deck(base.path());
    let mut s = Screen::new(&h);
    let id = iced::window::Id::unique();
    s.send(&mut h, Message::Focused(id));
    s.send(&mut h, Message::Unfocused(id));
    s.press(&mut h, Button::South);
    assert!(!h.controller_ui());
    s.send(&mut h, Message::Focused(id));
    s.press(&mut h, Button::South);
    assert!(h.controller_ui());
    // Turned off, controllers are left alone.
    h.app.settings.controller.mode = Mode::Off;
    s.send(&mut h, Message::Wake);
    assert!(!h.controller_ui());
    assert!((h.window.width - 1280.0).abs() < 0.5);
}

/// In the player: A pauses, the d-pad seeks, X opens the audio and
/// subtitles (the focus in them), B closes them, then the player.
#[test]
#[ignore = "needs GStreamer and ffmpeg"]
fn a_controller_plays() {
    if !crate::gst_video::available() {
        eprintln!("skipping: no GStreamer");
        return;
    }
    let _net = Offline::new();
    let base = tempfile::tempdir().unwrap();
    let Some(sample) = crate::gst_video::tests::plain_sample(&base.path().join("sample"), 120)
    else {
        return;
    };
    let state = super::tests::one_series(base.path(), &[("Show - 01.mkv", &sample)]);
    let mut h = harness(base.path(), &state);
    let _ = h.gui.update(Message::Resized(
        iced::window::Id::unique(),
        Size::new(1280.0, 800.0),
    ));
    let shots = screens_dir(base.path(), "controller-player");
    // (Tasks that start background work are polled on the app's runtime.)
    let rt = h._rt_handle();
    let _in_rt = rt.enter();
    let mut s = Screen::new(&h);
    s.send(
        &mut h,
        act(Action::Player(crate::app::watching::PlayerAction::Play {
            id: 9,
            episode: 1,
        })),
    );
    assert!(h.player.is_some(), "didn't play");
    super::tests::wait(&mut h, "playing", |g| {
        g.player.as_ref().unwrap().position() > 0.3
    });
    // A pauses (at once: the player doesn't wait for the controller UI).
    s.press(&mut h, Button::South);
    assert!(h.controller_ui());
    assert!(h.player.as_ref().unwrap().paused());
    let at = h.player.as_ref().unwrap().position();
    s.go(&mut h, Dir::Right);
    super::tests::wait(&mut h, "10 seconds on", |g| {
        g.player.as_ref().unwrap().position() >= at + 9.0
    });
    s.send(&mut h, Message::Player(player::Msg::Frame));
    s.shot(&h, &shots.join("player.png"));
    // X: the audio and subtitles, the focus in them.
    s.press(&mut h, Button::West);
    assert_eq!(
        h.player.as_ref().unwrap().panel,
        Some(player::Panel::Tracks)
    );
    assert!(h.pad.focus.is_some(), "the focus, in the panel");
    s.shot(&h, &shots.join("player-tracks.png"));
    s.press(&mut h, Button::East);
    assert!(h.player.as_ref().unwrap().panel.is_none());
    // Start: its settings; B, then B again: out of the player.
    s.press(&mut h, Button::Start);
    assert_eq!(
        h.player.as_ref().unwrap().panel,
        Some(player::Panel::Settings)
    );
    s.shot(&h, &shots.join("player-settings.png"));
    s.press(&mut h, Button::East);
    s.press(&mut h, Button::East);
    assert!(h.player.is_none());
}

/// What's out in the calendar is played and downloaded from there with a
/// controller: down through the day's entries, to each and to its buttons.
#[test]
fn a_controller_downloads_from_the_calendar() {
    let _net = Offline::new();
    let base = tempfile::tempdir().unwrap();
    let out = screens_dir(base.path(), "controller-calendar");
    let mut h = deck(base.path());
    let (past, _) = crate::app::calendar_ui::pretend_calendars(&mut h.app, base.path());
    h.app.calendar.week = past;
    h.app.page = Page::Calendar;
    let mut s = Screen::new(&h);
    s.with_ui(&h, |_, _| ());
    // Down past the switch, the weeks' buttons and "Show full schedule", to
    // Monday's entry, its Stream and its Download.
    for _ in 0..6 {
        s.go(&mut h, Dir::Down);
    }
    s.shot(&h, &out.join("1-download.png"));
    s.press(&mut h, Button::South);
    let asked: Vec<_> = h.app.calendar.getting.keys().copied().collect();
    assert_eq!(asked, [(1, 3)], "Lamp Street's third asked for");
    // The button's gone while it's looked for: the focus goes to what's
    // nearest (Stream). From there up, the entry: its page, and back.
    s.send(&mut h, Message::Tick);
    s.shot(&h, &out.join("2-asked.png"));
    s.go(&mut h, Dir::Up);
    s.shot(&h, &out.join("3-up.png"));
    s.press(&mut h, Button::South);
    let Page::Anime(ap) = &h.app.page else {
        panic!("its page not opened");
    };
    assert_eq!(ap.anime.anilist_id, 1, "Lamp Street's");
    s.press(&mut h, Button::East);
    assert!(matches!(h.app.page, Page::Calendar), "back");
    assert_eq!(h.app.calendar.week, past);
}
