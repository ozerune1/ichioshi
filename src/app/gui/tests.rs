//! The GUI, driven like a person would: clicking what's drawn, typing,
//! waiting for background work; and screenshots of each page.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use iced::Theme;
use iced_test::Simulator;
use iced_test::selector::{Bounded, Candidate, Selector, Text};

use super::*;
use crate::library::{Library, NewSeries};

pub(super) struct Harness {
    pub gui: Gui,
    /// Runs the app's background work (dropped last).
    _rt: tokio::runtime::Runtime,
}

impl Harness {
    /// The runtime the app's background work runs on.
    pub(super) fn _rt_handle(&self) -> tokio::runtime::Handle {
        self._rt.handle().clone()
    }
}

impl std::ops::Deref for Harness {
    type Target = Gui;
    fn deref(&self) -> &Gui {
        &self.gui
    }
}

impl std::ops::DerefMut for Harness {
    fn deref_mut(&mut self) -> &mut Gui {
        &mut self.gui
    }
}

/// The GUI on `state_dir`, with the library and downloads under `base`
/// (never the real ones).
pub(super) fn harness(base: &Path, state_dir: &Path) -> Harness {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let wake = Arc::new(Notify::new());
    let waker = {
        let wake = wake.clone();
        Waker::new(move || wake.notify_one(), |_| {})
    };
    let mut app = App::create(rt.handle().clone(), state_dir.to_owned(), waker);
    app.settings.library_dir = base.join("library");
    app.settings.download_dir = base.join("downloads");
    // THEME=neon: any test's screens in that theme.
    if let Ok(key) = std::env::var("THEME") {
        app.settings.theme = crate::look::Look::from_key(&key).expect("one of the themes");
    }
    let mut gui = Gui::with(app, wake);
    let _ = gui.duties();
    Harness { gui, _rt: rt }
}

/// Nothing's fetched: AniList and Kitsu point nowhere.
pub(super) struct Offline(#[allow(dead_code)] std::sync::RwLockWriteGuard<'static, ()>);

impl Offline {
    pub(super) fn new() -> Self {
        let guard = crate::mock_http::mocked();
        *crate::seadex::ANILIST_BASE.lock().unwrap() = Some("http://127.0.0.1:9/anilist".into());
        *crate::seadex::KITSU_BASE.lock().unwrap() = Some("http://127.0.0.1:9/kitsu".into());
        Offline(guard)
    }
}

impl Drop for Offline {
    fn drop(&mut self) {
        *crate::seadex::ANILIST_BASE.lock().unwrap() = None;
        *crate::seadex::KITSU_BASE.lock().unwrap() = None;
    }
}

fn settings() -> iced::Settings {
    iced::Settings {
        default_font: INTER,
        fonts: super::style::FONTS
            .iter()
            .chain(super::look::THEME_FONTS)
            .map(|f| std::borrow::Cow::Borrowed(*f))
            .collect(),
        ..Default::default()
    }
}

thread_local! {
    /// The window's size in this test (end-to-end tests use a tall one, so
    /// whole pages are on screen to click).
    static SIZE: std::cell::Cell<(f32, f32)> = const { std::cell::Cell::new((1440.0, 900.0)) };
}

/// A phone's window (a Pixel 7's width; tall, for whole pages).
const PHONE: (f32, f32) = (412.0, 1500.0);

pub(super) fn set_size(w: f32, h: f32) {
    // (Some themes' pages are taller than Studio's.)
    let h = if std::env::var_os("THEME").is_some() {
        (h * 1.5).min(4000.0).max(h)
    } else {
        h
    };
    SIZE.with(|s| s.set((w, h)));
}

pub(super) fn simulator(gui: &Gui) -> Simulator<'_, Message> {
    Simulator::with_size(settings(), SIZE.with(std::cell::Cell::get), gui.view())
}

/// Run messages as the app would (tasks they return aren't run).
pub(super) fn send(gui: &mut Gui, messages: impl IntoIterator<Item = Message>) {
    for m in messages {
        let _ = gui.update(m);
    }
}

/// Click what `selector` finds, waiting (up to a few seconds) for it to
/// show up, and run what it sends.
pub(super) fn click_with<S>(gui: &mut Gui, what: &str, mut selector: impl FnMut() -> S)
where
    S: iced_test::selector::Selector + Send,
    S::Output: Bounded + Clone + Send + Sync + 'static,
{
    for _ in 0..100 {
        let mut ui = simulator(gui);
        if ui.click(selector()).is_ok() {
            let messages: Vec<Message> = ui.into_messages().collect();
            send(gui, messages);
            return;
        }
        drop(ui);
        std::thread::sleep(Duration::from_millis(30));
        let _ = gui.update(Message::Tick);
    }
    panic!("nothing to click: {what}");
}

/// Click the widget showing `label`.
pub(super) fn click(gui: &mut Gui, label: &str) {
    let l = label.to_owned();
    click_with(gui, &format!("{label:?}"), move || l.clone());
}

/// Click the `n`th (from 0) widget showing `label`.
pub(super) fn click_nth(gui: &mut Gui, label: &str, n: usize) {
    let l = label.to_owned();
    click_with(gui, &format!("{label:?} #{n}"), move || nth(l.clone(), n));
}

fn nth(label: String, n: usize) -> impl FnMut(Candidate<'_>) -> Option<Text> + Send {
    let mut seen = 0;
    move |c| {
        let t = Selector::select(&mut label.as_str(), c)?;
        seen += 1;
        (seen == n + 1).then_some(t)
    }
}

/// Text that contains `part`.
pub(super) fn containing(part: String) -> impl FnMut(Candidate<'_>) -> Option<Text> + Send {
    move |c| {
        let text = match &c {
            Candidate::Text { content, .. } if content.contains(&part) => (*content).to_owned(),
            _ => return None,
        };
        Selector::select(&mut text.as_str(), c)
    }
}

/// Type into the field with `id` (replacing what's there), then press
/// Enter if `submit`.
pub(super) fn type_into(gui: &mut Gui, id: &'static str, text: &str, submit: bool) {
    let mut ui = simulator(gui);
    ui.click(iced::widget::Id::new(id))
        .unwrap_or_else(|e| panic!("no field {id:?}: {e:?}"));
    ui.typewrite(text);
    if submit {
        ui.tap_key(iced::keyboard::key::Named::Enter);
    }
    let messages: Vec<Message> = ui.into_messages().collect();
    send(gui, messages);
}

/// Draw a frame as the app does, and run what that sends (a list's end
/// coming into view asks for more).
pub(super) fn redraw(gui: &mut Gui) {
    let mut ui = simulator(gui);
    ui.simulate([iced::Event::Window(iced::window::Event::RedrawRequested(
        iced::time::Instant::now(),
    ))]);
    let messages: Vec<Message> = ui.into_messages().collect();
    send(gui, messages);
}

pub(super) fn shows(gui: &Gui, label: &str) -> bool {
    simulator(gui).find(label).is_ok()
}

pub(super) fn shows_containing(gui: &Gui, part: &str) -> bool {
    simulator(gui).find(containing(part.to_owned())).is_ok()
}

/// Let background work run until `done`.
pub(super) fn wait(gui: &mut Gui, what: &str, done: impl Fn(&Gui) -> bool) {
    let until = Instant::now() + Duration::from_secs(90);
    while !done(gui) {
        assert!(Instant::now() < until, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(50));
        let _ = gui.update(Message::Tick);
    }
}

/// Wait until the app draws `label`.
pub(super) fn wait_for(gui: &mut Gui, label: &str) {
    let l = label.to_owned();
    wait(gui, &format!("{label:?} to show"), move |g| shows(g, &l));
}

/// Fetch the images the page asks for, as the app would in the background.
pub(super) fn fetch_images(h: &mut Harness) {
    let http = h.app.http.clone();
    for _ in 0..3 {
        drop(simulator(h));
        let wanted = h.images.take_wanted();
        if wanted.is_empty() {
            return;
        }
        for (url, file) in wanted {
            let bytes = h
                ._rt_handle()
                .block_on(super::images::load(&http, &url, &file));
            h.images.loaded(url, bytes.map(super::images::picture));
        }
    }
}

/// A screenshot, once images are in.
pub(super) fn snapshot(gui: &Gui, path: &Path) {
    // SHOT_TRIES=0: sooner, for pages with no pictures.
    let tries = std::env::var("SHOT_TRIES").ok();
    snapshot_after(gui, path, tries.and_then(|t| t.parse().ok()).unwrap_or(4));
}

/// A screenshot after `tries` draws, a tenth of a second apart (large
/// images take a while to decode, and have no size until then).
pub(super) fn snapshot_after(gui: &Gui, path: &Path, tries: usize) {
    // PHONE_SHOTS=1: the same, as a phone shows it, beside it ("-phone").
    if std::env::var_os("PHONE_SHOTS").is_some() {
        let size = SIZE.with(std::cell::Cell::get);
        set_size(PHONE.0, PHONE.1);
        super::style::set_width(PHONE.0);
        let mut ui = simulator(gui);
        for _ in 0..tries {
            let _ = ui.snapshot(&Theme::Dark).unwrap();
            std::thread::sleep(Duration::from_millis(100));
        }
        let mut name = path.file_name().unwrap_or_default().to_owned();
        name.push("-phone");
        let shot = ui.snapshot(&Theme::Dark).unwrap();
        let _ = shot.matches_image(path.with_file_name(name));
        set_size(size.0, size.1);
        super::style::set_width(size.0);
    }
    let mut ui = simulator(gui);
    for _ in 0..tries {
        let _ = ui.snapshot(&Theme::Dark).unwrap();
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(
        ui.snapshot(&Theme::Dark)
            .unwrap()
            .matches_image(path)
            .unwrap()
    );
}

/// Where screenshots go: `$LIVE_TEST_DIR/<name>`, else a temporary folder.
pub(super) fn screens_dir(base: &Path, name: &str) -> PathBuf {
    let out = std::env::var_os("LIVE_TEST_DIR")
        .map_or(base.join("screens"), |d| PathBuf::from(d).join(name));
    let _ = std::fs::remove_dir_all(&out);
    std::fs::create_dir_all(&out).unwrap();
    out
}

/// A library with one series ("Show", AniList 9) and `files` in its folder.
pub(super) fn one_series(base: &Path, files: &[(&str, &Path)]) -> PathBuf {
    let state = base.join("state");
    let mut library = Library::load(state.join("library.json"), &base.join("library"));
    let new = NewSeries {
        anilist_id: 9,
        english: Some("Show".into()),
        episodes: Some(2),
        ..Default::default()
    };
    let folder = library.add(&new, &base.join("library")).folder.clone();
    std::fs::create_dir_all(&folder).unwrap();
    for (name, from) in files {
        std::fs::copy(from, folder.join(name)).unwrap();
    }
    library.save_or_warn();
    state
}

/// The demo library (`DEMO_DIR`, made by `demo::make`), copied so nothing
/// in it changes; its covers and lists shown as if fetched.
fn demo(base: &Path) -> Option<Harness> {
    let dir = PathBuf::from(std::env::var_os("DEMO_DIR")?);
    let state = base.join("state");
    std::fs::create_dir_all(&state).unwrap();
    for name in ["library.json", "lists-cache.json"] {
        std::fs::copy(dir.join("state").join(name), state.join(name)).unwrap();
    }
    let mut h = harness(base, &state);
    let images = dir.join("state/images");
    let series: Vec<_> = h.app.library.series.clone();
    for s in &series {
        let d = s.details.clone().unwrap_or_default();
        for (url, stem) in [
            (s.cover.clone().or(d.cover.clone()), "cover"),
            (d.cover.clone(), "cover"),
            (d.banner.clone(), "banner"),
        ] {
            let Some(url) = url else { continue };
            for ext in ["jpg", "png", "webp"] {
                let file = images.join(format!("{}-{stem}.{ext}", s.anilist_id));
                if file.exists() {
                    let bytes = std::fs::read(&file).unwrap();
                    h.images
                        .loaded(url.clone(), Some(super::images::picture(bytes)));
                }
            }
        }
    }
    let lists: std::collections::HashMap<u64, crate::tracking::Entry> =
        serde_json::from_slice(&std::fs::read(state.join("lists-cache.json")).unwrap()).unwrap();
    h.app.tracking.pretend_lists(lists);
    // The stats (episodes on disk) are counted in the background.
    wait(&mut h, "the library's stats", |g| {
        g.app.pages.stats.len() == g.app.library.series.len()
    });
    Some(h)
}

/// `DEMO_DIR=<demo library>`: screenshots of the library and a series.
#[test]
#[ignore = "needs DEMO_DIR"]
fn library_screens() {
    // AniList is asked for details: the real one, not another test's mock.
    let _net = crate::mock_http::real();
    let base = tempfile::tempdir().unwrap();
    let Some(mut h) = demo(base.path()) else {
        return;
    };
    let out = screens_dir(base.path(), "iced-library");
    snapshot(&h, &out.join("1-library"));
    let id = h
        .app
        .library
        .series
        .iter()
        .find(|s| s.title().contains("Apothecary"))
        .map_or(h.app.library.series[0].anilist_id, |s| s.anilist_id);
    send(&mut h, [act(Action::OpenSeries(id))]);
    snapshot(&h, &out.join("2-series"));

    // Search results: the library's series, as if found.
    let mut results = Vec::new();
    for s in h.app.library.series.clone().iter().take(5) {
        h.app.open_series(s.anilist_id);
        if let Page::Anime(ap) = &h.app.page {
            results.push(ap.anime.clone());
        }
    }
    h.app.results = results;
    h.app.query = "demo".into();
    h.app.last_query = "demo".into();
    h.app.page = Page::Results;
    snapshot(&h, &out.join("3-search"));

    send(&mut h, [act(Action::GoDownloads)]);
    snapshot(&h, &out.join("4-downloads"));

    h.app.page = Page::Settings;
    snapshot(&h, &out.join("5-settings"));
    send(&mut h, [act(Action::OpenLanguages)]);
    snapshot(&h, &out.join("6-languages"));
    send(
        &mut h,
        [
            edit(|g| g.app.pages.languages = None),
            act(Action::UsenetOpenProviders),
        ],
    );
    click(&mut h, "Add provider");
    snapshot(&h, &out.join("7-usenet-provider"));
    send(&mut h, [edit(|g| g.app.usenet.dialog = None)]);

    let files: Vec<PathBuf> = h
        .app
        .library
        .find(id)
        .unwrap()
        .video_files()
        .into_iter()
        .take(6)
        .collect();
    send(
        &mut h,
        [
            act(Action::AddToPlaylist { id, files }),
            act(Action::OpenPlaylist),
        ],
    );
    snapshot(&h, &out.join("8-playlist"));
}

/// Settings › Theme: every theme's in the picker, drawn small; one click
/// wears it, and it's still worn the next time.
#[test]
fn picks_a_theme() {
    use crate::look::Look;
    // (Its library's series is looked up: not at another test's stand-in.)
    let _net = Offline::new();
    let base = tempfile::tempdir().unwrap();
    let state = one_series(base.path(), &[]);
    let mut h = harness(base.path(), &state);
    h.app.settings.theme = Look::default();
    h.app.page = Page::Settings;
    assert!(shows(&h, "Studio"), "the one worn, in Settings");
    click(&mut h, "Choose a theme…");
    for look in Look::ALL {
        assert!(shows(&h, look.name()), "{} in the picker", look.name());
    }
    click(&mut h, "Glass");
    assert_eq!(h.app.settings.theme.key(), "glass");
    assert!(shows(&h, "Done"), "still open, to try another");
    click(&mut h, "Done");
    assert!(!shows(&h, "Done"));
    // The menu's the same in all of them, whatever's drawn around it.
    for look in Look::ALL {
        send(&mut h, [act(Action::SetTheme(*look))]);
        click(&mut h, "Downloads");
        assert!(matches!(h.app.page, Page::Downloads), "{}", look.name());
        click(&mut h, "Settings");
        assert!(matches!(h.app.page, Page::Settings), "{}", look.name());
    }
    drop(h);
    let h = harness(base.path(), &state);
    if std::env::var_os("THEME").is_none() {
        assert_eq!(Some(&h.app.settings.theme), Look::ALL.last(), "saved");
    }
}

/// `DEMO_DIR=<demo library>`, `LIVE_TEST_DIR=<folder>`: each theme on the
/// pages it changes most (`THEMES=glass,neon`: only those).
#[test]
#[ignore = "needs DEMO_DIR"]
fn theme_screens() {
    let _net = crate::mock_http::real();
    let base = tempfile::tempdir().unwrap();
    let Some(mut h) = demo(base.path()) else {
        return;
    };
    // Some way into the first two.
    let first: Vec<u64> = (h.app.library.series.iter())
        .filter(|s| {
            (h.app.tracking.shown(s.anilist_id))
                .is_some_and(|e| e.status == crate::tracking::Status::Watching)
        })
        .map(|s| s.anilist_id)
        .take(2)
        .collect();
    for id in &first {
        let s = h
            .app
            .library
            .series
            .iter_mut()
            .find(|s| s.anilist_id == *id);
        let next = crate::app::watching::up_next(s.as_ref().unwrap(), 1..=99, None);
        s.unwrap().watched.insert(
            next.unwrap_or(1),
            Watch {
                position: 610.0,
                duration: 1420.0,
                ..Watch::default()
            },
        );
    }
    let out = std::env::var_os("LIVE_TEST_DIR").map_or(base.path().join("screens"), |d| {
        PathBuf::from(d).join("themes")
    });
    std::fs::create_dir_all(&out).unwrap();
    let only = std::env::var("THEMES").unwrap_or_default();
    let pages = std::env::var("PAGES").unwrap_or_else(|_| "library,series,settings".into());
    for look in crate::look::Look::ALL {
        if !only.is_empty() && !only.split(',').any(|k| k == look.key()) {
            continue;
        }
        h.app.settings.theme = *look;
        for page in pages.split(',') {
            match page {
                "series" => {
                    let id = first
                        .first()
                        .copied()
                        .unwrap_or_else(|| h.app.library.series[0].anilist_id);
                    send(&mut h, [act(Action::OpenSeries(id))]);
                }
                "settings" => h.app.page = Page::Settings,
                "downloads" => h.app.page = Page::Downloads,
                "themes" => {
                    h.app.page = Page::Settings;
                    send(&mut h, [act(Action::OpenThemes)]);
                }
                _ => h.app.page = Page::Home,
            }
            let file = out.join(format!("{}-{page}", look.key()));
            snapshot(&h, &file);
            // (The dialog of them, scrolled.)
            if page == "themes" && only == look.key() {
                let mut ui = simulator(&h);
                ui.point_at(iced::Point::new(720.0, 500.0));
                for n in 1..5 {
                    let delta = iced::mouse::ScrollDelta::Pixels { x: 0.0, y: -560.0 };
                    ui.simulate([iced::Event::Mouse(iced::mouse::Event::WheelScrolled {
                        delta,
                    })]);
                    let shot = ui.snapshot(&Theme::Dark).unwrap();
                    let name = format!("{}-{page}{n}", look.key());
                    let _ = shot.matches_image(out.join(name));
                }
            }
        }
    }
}

// ── The player ────────────────────────────────────────────────────────

/// Read the playing episode's subtitles now (the app does it in the
/// background, which the simulator doesn't run).
fn load_subs(gui: &mut Gui) {
    let p = gui.player.as_mut().unwrap();
    let subs = crate::mkv::text_subtitles(&p.path).unwrap();
    p.subs_loaded(Arc::new(subs));
}

fn play(id: u64, episode: u32) -> Message {
    act(Action::Player(PlayerAction::Play { id, episode }))
}

/// A line that began before a seek is on screen right after it (the
/// bug GStreamer's own subtitles had: resuming and skipping lost lines).
#[test]
#[ignore = "needs GStreamer, libass and ffmpeg"]
fn shows_the_line_a_seek_lands_in() {
    if !crate::gst_video::available() || !crate::subs::available() {
        eprintln!("skipping: no GStreamer or libass");
        return;
    }
    let base = tempfile::tempdir().unwrap();
    let Some(sample) = crate::gst_video::tests::one_line(&base.path().join("sample"), "srt") else {
        return;
    };
    let state = one_series(base.path(), &[("Show - 01.mkv", &sample)]);
    let mut h = harness(base.path(), &state);
    send(&mut h, [play(9, 1)]);
    load_subs(&mut h);
    // (Playing: the picture's size known, the subtitles drawn for it. Its
    // one subtitle track has no language: no preference picks it.)
    wait(&mut h, "playing", |g| {
        g.player.as_ref().unwrap().position() > 0.2
    });
    let track = super::player_types::TrackChoice {
        index: Some(0),
        label: "SRT".into(),
    };
    send(&mut h, [Message::Player(player::Msg::Subs(track))]);
    let overlay = |h: &Harness| h.player.as_ref().unwrap().overlay.is_some();
    assert!(!overlay(&h), "nothing before 2 s");
    h.player.as_mut().unwrap().seek_to(3.5, true);
    assert!(overlay(&h), "the 2–6 s line, at 3.5 s");
    h.player.as_mut().unwrap().seek_to(7.0, true);
    assert!(!overlay(&h), "gone after 6 s");
    // A delay moves it: 3 seconds later, it's on at 7 s. (Once there: a
    // seek's under way, the picture's where it was.)
    wait(&mut h, "at 7 s", |g| {
        g.player.as_ref().unwrap().position() >= 6.9
    });
    send(&mut h, [Message::Player(player::Msg::SubDelay(3000))]);
    assert!(overlay(&h));
}

/// An anime's trailer: got by yt-dlp (a stand-in, leaving YouTube's two
/// files: an H.264 picture and AAC sound apart, fragmented and indexed),
/// joined, and played in the app's own player, its picture and sound, as
/// a trailer; nothing of it kept, and its file gone once it's closed.
#[cfg(unix)]
#[test]
#[ignore = "needs GStreamer and ffmpeg"]
fn plays_a_trailer_in_its_own_player() {
    if !crate::gst_video::available() {
        eprintln!("skipping: no GStreamer");
        return;
    }
    let base = tempfile::tempdir().unwrap();
    let files = base.path().join("youtube");
    std::fs::create_dir_all(&files).unwrap();
    let made = |args: &[&str]| {
        std::process::Command::new("ffmpeg")
            .args(["-loglevel", "error", "-y"])
            .args(args)
            .current_dir(&files)
            .status()
            .is_ok_and(|s| s.success())
    };
    let dash = ["-movflags", "dash+global_sidx", "-f", "mp4"];
    let picture = [
        "-f",
        "lavfi",
        "-i",
        "testsrc=size=640x360:rate=24",
        "-t",
        "12",
        "-c:v",
        "libx264",
        "-g",
        "48",
        "-pix_fmt",
        "yuv420p",
        "-an",
    ];
    let sound = [
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=440:sample_rate=44100",
        "-t",
        "12",
        "-c:a",
        "aac",
        "-vn",
        "-frag_duration",
        "2000000",
    ];
    if !made(&[&picture[..], &dash, &["137.mp4"]].concat())
        || !made(&[&sound[..], &dash, &["140.m4a"]].concat())
    {
        eprintln!("skipping: no ffmpeg");
        return;
    }
    let state = one_series(base.path(), &[]);
    let tools = state.join("tools");
    std::fs::create_dir_all(&tools).unwrap();
    crate::ytdlp::tests::stand_in(&tools, &files);
    std::fs::write(tools.join("yt-dlp.checked"), "").unwrap();
    let mut h = harness(base.path(), &state);
    h.app.library.find_mut(9).unwrap().details = Some(crate::library::Details {
        trailer: Some(crate::library::Trailer {
            site: "youtube".into(),
            id: "aaaaaaaaa09".into(),
            ..Default::default()
        }),
        asked: crate::library::Details::ASKED,
        fetched: chrono::Utc::now().timestamp(),
        ..Default::default()
    });
    send(
        &mut h,
        [act(Action::Player(PlayerAction::Trailer {
            id: 9,
            video: "aaaaaaaaa09".into(),
        }))],
    );
    wait(&mut h, "the trailer playing", |g| {
        g.player
            .as_ref()
            .is_some_and(|p| p.episode == TRAILER && p.position() > 0.5)
    });
    let p = h.player.as_ref().unwrap();
    assert!((p.duration() - 12.0).abs() < 0.5, "{}", p.duration());
    let sounds: i32 = gstreamer::prelude::ObjectExt::property(&p.video.pipeline(), "n-audio");
    assert_eq!(sounds, 1, "its sound");
    assert_eq!(p.series_title, "Show");
    let file = p.path.clone();
    assert!(file.is_file());
    assert!(shows(&h, "Trailer") && !shows(&h, "Discuss"));
    // It moves about as an episode does (back, and on past its middle).
    h.player.as_mut().unwrap().seek_to(1.0, true);
    wait(&mut h, "back at 1 s", |g| {
        (1.0..3.0).contains(&g.player.as_ref().unwrap().position())
    });
    h.player.as_mut().unwrap().seek_to(9.0, true);
    wait(&mut h, "past 9 s", |g| {
        g.player.as_ref().unwrap().position() > 9.2
    });
    send(&mut h, [Message::Player(player::Msg::Back)]);
    assert!(!file.parent().unwrap().exists(), "gone once closed");
    assert!(h.app.library.find(9).unwrap().watched.is_empty());
}

/// Without chapters, "Skip 85s" jumps an opening's usual length, and
/// goes away when there's less than that left.
#[test]
#[ignore = "needs GStreamer and ffmpeg"]
fn skips_85_seconds_without_chapters() {
    if !crate::gst_video::available() {
        eprintln!("skipping: no GStreamer");
        return;
    }
    let base = tempfile::tempdir().unwrap();
    let Some(sample) = crate::gst_video::tests::plain_sample(&base.path().join("sample"), 120)
    else {
        return;
    };
    let state = one_series(base.path(), &[("Show - 01.mkv", &sample)]);
    let mut h = harness(base.path(), &state);
    send(&mut h, [play(9, 1)]);
    assert!(
        h.player.is_some(),
        "didn't play: {:?}",
        h.app.status.as_ref().map(|s| &s.text)
    );
    wait(&mut h, "playing", |g| {
        g.player.as_ref().unwrap().position() > 0.3
    });
    assert!(h.player.as_ref().unwrap().chapters.is_empty());
    assert!(!shows(&h, "Skip opening"));
    click(&mut h, "Skip 85s");
    wait(&mut h, "85 seconds on", |g| {
        g.player.as_ref().unwrap().position() >= 85.0
    });
    send(&mut h, [Message::Player(player::Msg::Moved)]);
    assert!(!shows(&h, "Skip 85s"), "less than 85 seconds left");
}

/// A file whose chapters don't say where its opening is: AniSkip's mark
/// for an episode as long says (by the series' MyAnimeList ID); "Skip
/// opening" jumps past it.
#[test]
#[ignore = "needs GStreamer and ffmpeg"]
fn skips_the_opening_aniskip_marks() {
    if !crate::gst_video::available() {
        eprintln!("skipping: no GStreamer");
        return;
    }
    let _net = crate::mock_http::mocked();
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            *crate::aniskip::BASE.lock().unwrap() = None;
        }
    }
    let base = tempfile::tempdir().unwrap();
    let Some(sample) = crate::gst_video::tests::plain_sample(&base.path().join("sample"), 120)
    else {
        return;
    };
    let rt = tokio::runtime::Runtime::new().unwrap();
    let server = rt.block_on(crate::mock_http::mock(|req| {
        assert!(req.target.starts_with("/v2/skip-times/5001/1?"), "{}", req.target);
        crate::mock_http::reply(
            200,
            serde_json::json!({"found": true, "results": [
                {"interval": {"startTime": 2.0, "endTime": 40.0}, "skipType": "op", "episodeLength": 120.0},
                {"interval": {"startTime": 10.0, "endTime": 50.0}, "skipType": "op", "episodeLength": 140.0}]}),
        )
    }));
    *crate::aniskip::BASE.lock().unwrap() = Some(server);
    let _reset = Reset;
    let state = one_series(base.path(), &[("Show - 01.mkv", &sample)]);
    let mut h = harness(base.path(), &state);
    h.app.library.find_mut(9).unwrap().details = Some(crate::library::Details {
        id_mal: Some(5001),
        ..Default::default()
    });
    send(&mut h, [play(9, 1)]);
    wait(&mut h, "AniSkip's opening", |g| {
        g.player
            .as_ref()
            .unwrap()
            .chapters
            .iter()
            .any(|c| c.part == crate::player::Part::Opening)
    });
    let starts: Vec<f64> = (h.player.as_ref().unwrap().chapters.iter())
        .map(|c| c.start)
        .collect();
    assert_eq!(
        starts,
        [0.0, 2.0, 40.0],
        "the mark for an episode this long"
    );
    h.player.as_mut().unwrap().seek_to(3.0, true);
    send(&mut h, [Message::Player(player::Msg::Moved)]);
    click(&mut h, "Skip opening");
    wait(&mut h, "past the opening", |g| {
        g.player.as_ref().unwrap().position() >= 39.5
    });
}

/// An episode not on disk, streamed from a direct-download site (a
/// stand-in AniZone): its HLS (the audio apart) through the stream server
/// here, its subtitle file as one of its tracks.
#[test]
#[ignore = "needs GStreamer and ffmpeg"]
fn streams_an_episode_not_on_disk() {
    if !crate::gst_video::available() {
        eprintln!("skipping: no GStreamer");
        return;
    }
    let _net = crate::mock_http::mocked();
    use crate::mock_http::{Resp, mock};
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            *crate::ddl::anizone::BASE.lock().unwrap() = None;
        }
    }
    let base = tempfile::tempdir().unwrap();
    // The stream: video and audio apart, as AniZone's are.
    let hls = base.path().join("hls");
    for (dir, input, codec) in [
        (
            "v",
            "testsrc2=s=320x240:r=24:d=8",
            [
                "-c:v",
                "libx264",
                "-preset",
                "ultrafast",
                "-pix_fmt",
                "yuv420p",
                "-g",
                "48",
            ]
            .as_slice(),
        ),
        (
            "a",
            "sine=f=440:d=8",
            ["-c:a", "aac", "-b:a", "96k"].as_slice(),
        ),
    ] {
        std::fs::create_dir_all(hls.join(dir)).unwrap();
        let ok = std::process::Command::new("ffmpeg")
            .args(["-v", "error", "-y", "-f", "lavfi", "-i", input])
            .args(codec)
            .args(["-f", "hls", "-hls_time", "2", "-hls_playlist_type", "vod"])
            .arg("-hls_segment_filename")
            .arg(hls.join(dir).join("seg%03d.ts"))
            .arg(hls.join(dir).join("index.m3u8"))
            .status()
            .is_ok_and(|s| s.success());
        if !ok {
            eprintln!("skipping: no ffmpeg");
            return;
        }
    }
    std::fs::write(
        hls.join("master.m3u8"),
        "#EXTM3U\n#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"aud\",NAME=\"Japanese\",LANGUAGE=\"ja\",DEFAULT=YES,URI=\"a/index.m3u8\"\n\
         #EXT-X-STREAM-INF:BANDWIDTH=500000,RESOLUTION=320x240,CODECS=\"avc1.640015,mp4a.40.2\",AUDIO=\"aud\"\nv/index.m3u8\n",
    )
    .unwrap();
    std::fs::write(
        hls.join("en.ass"),
        "[Script Info]\nScriptType: v4.00+\nPlayResX: 320\nPlayResY: 240\n\n[V4+ Styles]\n\
         Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\n\
         Style: Default,Arial,20,&H00FFFFFF,&H000000FF,&H00000000,&H00000000,0,0,0,0,100,100,0,0,1,1,0,2,10,10,10,1\n\n\
         [Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n\
         Dialogue: 0,0:00:00.00,0:00:07.00,Default,,0,0,0,,Hello from the stream\n",
    )
    .unwrap();
    let rt = tokio::runtime::Runtime::new().unwrap();
    let here = Arc::new(std::sync::Mutex::new(String::new()));
    let at = here.clone();
    let files = hls.clone();
    let server = rt.block_on(mock(move |req| {
        let path = req.target.split('?').next().unwrap();
        let me = at.lock().unwrap().clone();
        match path {
            "/anime" => Resp::html(
                200,
                "<div x-data=\"{ items: JSON.parse('[{\\u0022slug\\u0022:\\u0022show1234\\u0022,\\u0022main_title\\u0022:\\u0022Show\\u0022,\\u0022type\\u0022:\\u0022TV Series\\u0022,\\u0022start_year\\u0022:2031,\\u0022episode_count\\u0022:2}]') }\">",
            ),
            "/anime/show1234/1" => Resp::html(
                200,
                &format!(
                    "<div x-data=\"vidstackPlayer(JSON.parse('{{\\u0022src\\u0022:\\u0022{me}/hls/master.m3u8\\u0022,\\u0022subtitles\\u0022:[{{\\u0022title\\u0022:\\u0022English\\u0022,\\u0022format\\u0022:\\u0022ass\\u0022,\\u0022language\\u0022:\\u0022en\\u0022,\\u0022file\\u0022:\\u0022{me}/hls/en.ass\\u0022}}]}}'))\">"
                ),
            ),
            p if p.starts_with("/hls/") => {
                match std::fs::read(files.join(p.trim_start_matches("/hls/"))) {
                    Ok(bytes) => Resp::binary(200, bytes),
                    Err(_) => Resp::html(404, ""),
                }
            }
            other => Resp::html(404, &format!("no {other}")),
        }
    }));
    *here.lock().unwrap() = server.clone();
    *crate::ddl::anizone::BASE.lock().unwrap() = Some(server);
    let _reset = Reset;

    let state = one_series(base.path(), &[]);
    let mut h = harness(base.path(), &state);
    send(&mut h, [play(9, 1)]);
    assert_eq!(
        h.app.status.as_ref().map(|s| s.text.as_str()),
        Some("Finding episode 1 to stream…"),
        "not on disk: streamed"
    );
    // (The GUI's own task, run here.)
    let task = h.app.playable_task(9, 1).expect("streamable");
    let found = h._rt_handle().block_on(task).expect("found on the site");
    assert!(found.url.starts_with("http://127.0.0.1:"));
    assert_eq!(found.subs.len(), 1);
    assert_eq!(found.site, crate::streams::StreamSite::AniZone);
    send(
        &mut h,
        [Message::DirectStream {
            id: 9,
            episode: 1,
            result: Ok(found.clone()),
        }],
    );
    assert!(
        h.player.is_some(),
        "{:?}",
        h.app.status.as_ref().map(|s| &s.text)
    );
    wait(&mut h, "it playing", |g| {
        g.player.as_ref().unwrap().position() > 1.0
    });
    let p = h.player.as_mut().unwrap();
    assert!(p.duration() > 7.0, "the whole of it: {}", p.duration());
    {
        use gstreamer::prelude::ObjectExt;
        let n_audio: i32 = p.video.pipeline().property("n-audio");
        let n_video: i32 = p.video.pipeline().property("n-video");
        assert_eq!((n_video, n_audio), (1, 1), "its video, and its audio apart");
    }
    assert!(p.subs.is_some(), "its subtitles chosen");
    let track = crate::sidecar::read_ass(&found.subs[0].1).unwrap();
    let mut subs = crate::mkv::TextSubtitles::default();
    subs.tracks.insert(crate::sidecar::FIRST_NUMBER, track);
    p.subs_loaded(Arc::new(subs));
    p.draw_subs(Some(2.0));
    assert!(p.overlay.is_some(), "its line on screen");
    // The next: the site's episode 2.
    assert_eq!(h.app.stream_neighbour(9, 1, true), Some(2));
}

/// Speed: the ] key steps it up to 2×, and the video (subtitles with it)
/// goes twice as fast; the next episode starts at it too.
#[test]
#[ignore = "renders screenshots; needs GStreamer and ffmpeg"]
fn plays_at_other_speeds() {
    if !crate::gst_video::available() {
        eprintln!("skipping: no GStreamer");
        return;
    }
    let base = tempfile::tempdir().unwrap();
    let Some(sample) = crate::gst_video::tests::typeset_sample(&base.path().join("sample")) else {
        return;
    };
    let state = one_series(
        base.path(),
        &[("Show - 01.mkv", &sample), ("Show - 02.mkv", &sample)],
    );
    let mut h = harness(base.path(), &state);
    let out = screens_dir(base.path(), "iced-speed");
    send(&mut h, [act(Action::OpenSeries(9))]);
    wait_for(&mut h, "▶  Play episode 1");
    click(&mut h, "▶  Play episode 1");
    wait(&mut h, "playing", |g| {
        g.player.as_ref().unwrap().position() > 0.2
    });
    let faster = || Message::Key(Key::Character("]".into()), keyboard::Modifiers::empty());
    send(&mut h, [faster(), faster(), faster(), faster(), faster()]);
    assert_eq!(h.player.as_ref().unwrap().speed, 2.0, "2× is the top");
    // GStreamer takes it with the next frame.
    wait(&mut h, "at 2×", |g| {
        let p = g.player.as_ref().unwrap();
        p.video.speed() == 2.0
    });
    let (from, t) = (h.player.as_ref().unwrap().position(), Instant::now());
    std::thread::sleep(Duration::from_millis(1000));
    let moved = h.player.as_ref().unwrap().position() - from;
    let took = t.elapsed().as_secs_f64();
    assert!(
        (moved / took - 2.0).abs() < 0.35,
        "{moved:.2} s of video in {took:.2} s"
    );
    let panel = Message::Player(player::Msg::Panel(player::Panel::Settings));
    send(&mut h, [panel, Message::Player(player::Msg::Frame)]);
    assert!(shows(&h, "2×"), "the speeds, 2× lit");
    snapshot(&h, &out.join("1-speeds"));
    // The next episode plays at it too.
    send(&mut h, [Message::Player(player::Msg::Next)]);
    wait(&mut h, "episode 2 at 2×", |g| {
        g.player
            .as_ref()
            .is_some_and(|p| p.episode == 2 && p.video.speed() == 2.0)
    });
    // Backspace: normal speed.
    let reset = Message::Key(Key::Named(Named::Backspace), keyboard::Modifiers::empty());
    send(&mut h, [reset]);
    assert_eq!(h.player.as_ref().unwrap().speed, 1.0);
}

/// Picture in picture: the player goes to a small window of its own (its
/// subtitles sized for it), the main window shows the app again and its
/// keys are the app's; back with the button, and gone with the player.
#[test]
#[ignore = "renders screenshots; needs GStreamer and ffmpeg"]
fn plays_in_picture_in_picture() {
    if !crate::gst_video::available() {
        eprintln!("skipping: no GStreamer");
        return;
    }
    let base = tempfile::tempdir().unwrap();
    let Some(sample) = crate::gst_video::tests::typeset_sample(&base.path().join("sample")) else {
        return;
    };
    let state = one_series(base.path(), &[("Show - 01.mkv", &sample)]);
    let mut h = harness(base.path(), &state);
    let out = screens_dir(base.path(), "iced-pip");
    send(&mut h, [act(Action::OpenSeries(9))]);
    wait_for(&mut h, "▶  Play episode 1");
    click(&mut h, "▶  Play episode 1");
    load_subs(&mut h);
    wait(&mut h, "playing", |g| {
        g.player.as_ref().unwrap().position() > 0.3
    });
    let pip = || Message::Player(player::Msg::Pip);
    send(&mut h, [pip()]);
    let size = h.pip.as_ref().expect("its window").size;
    assert_eq!(size, iced::Size::new(480.0, 270.0), "the picture's shape");
    let p = h.player.as_ref().unwrap();
    assert!(p.in_pip && p.view_px == (480, 270), "{:?}", p.view_px);
    // The main window: the app (the series' page), not the player.
    snapshot(&h, &out.join("1-main"));
    assert!(shows(&h, "▶  Play episode 1"));
    // Its keys are the app's: space doesn't pause the picture.
    let space = || Message::Key(Key::Named(Named::Space), keyboard::Modifiers::empty());
    send(&mut h, [space()]);
    assert!(!h.player.as_ref().unwrap().paused());
    // The small window: the picture, with its subtitles.
    send(&mut h, [Message::Player(player::Msg::Frame)]);
    assert!(h.player.as_ref().unwrap().overlay.is_some(), "subtitles");
    let mut ui = Simulator::with_size(settings(), size, h.player.as_ref().unwrap().pip_view());
    for _ in 0..4 {
        let _ = ui.snapshot(&Theme::Dark).unwrap();
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(
        ui.snapshot(&Theme::Dark)
            .unwrap()
            .matches_image(out.join("2-pip"))
            .unwrap()
    );
    drop(ui);
    // Its keys, with it in front, are the player's.
    h.focused = h.pip.as_ref().map(|p| p.id);
    send(&mut h, [space()]);
    assert!(h.player.as_ref().unwrap().paused());
    // Back to the app's window: the player's there again.
    send(&mut h, [pip()]);
    assert!(h.pip.is_none() && !h.player.as_ref().unwrap().in_pip);
    assert!(!shows(&h, "▶  Play episode 1"));
    // And again, then the player closes: so does its window.
    send(&mut h, [pip(), Message::Player(player::Msg::Back)]);
    assert!(h.player.is_none() && h.pip.is_none());
}

/// The player: plays an episode from the library with its subtitles,
/// skips the opening, saves how far it got, and goes on to the next
/// episode at the end.
#[test]
#[ignore = "renders screenshots; needs GStreamer and ffmpeg"]
fn plays_episodes() {
    if !crate::gst_video::available() {
        eprintln!("skipping: no GStreamer");
        return;
    }
    let base = tempfile::tempdir().unwrap();
    let Some(sample) = crate::gst_video::tests::typeset_sample(&base.path().join("sample")) else {
        return;
    };
    let state = one_series(
        base.path(),
        &[("Show - 01.mkv", &sample), ("Show - 02.mkv", &sample)],
    );
    let mut h = harness(base.path(), &state);
    let out = screens_dir(base.path(), "iced-player");
    send(&mut h, [act(Action::OpenSeries(9))]);
    wait_for(&mut h, "▶  Play episode 1");
    click(&mut h, "▶  Play episode 1");
    assert!(h.player.is_some());
    load_subs(&mut h);
    let p = h.player.as_ref().unwrap();
    let labels: Vec<String> = p.tracks.iter().map(crate::player::Track::label).collect();
    assert_eq!(labels, ["Japanese · FLAC 1.0", "English · Full Subtitles"]);
    assert_eq!(
        (p.audio, p.subs),
        (Some(0), Some(0)),
        "the file's default tracks"
    );

    // In the opening: skip it from the button (chapters say where it is,
    // so no 85-second skip).
    wait(&mut h, "playing", |g| {
        g.player.as_ref().unwrap().position() > 0.5
    });
    assert!(!shows(&h, "Skip 85s"));
    send(&mut h, [Message::Player(player::Msg::Frame)]);
    assert!(
        h.player.as_ref().unwrap().overlay.is_some(),
        "the typeset subtitles, by libass"
    );
    snapshot(&h, &out.join("1-opening"));

    click(&mut h, "Skip opening");
    wait(&mut h, "past the opening", |g| {
        g.player.as_ref().unwrap().position() >= 2.0
    });

    // Pause (space): progress saved.
    let space = || Message::Key(Key::Named(Named::Space), keyboard::Modifiers::empty());
    send(&mut h, [space()]);
    wait(&mut h, "paused", |g| g.player.as_ref().unwrap().paused());
    snapshot(&h, &out.join("2-paused"));
    let w = h.app.library.find(9).unwrap().watched[&1].clone();
    assert!(w.position >= 2.0 && !w.done, "{w:?}");
    let saved = Library::load(state.join("library.json"), base.path());
    assert!(
        saved.find(9).unwrap().watched.contains_key(&1),
        "saved to disk"
    );

    // Languages, from the player's own settings: no subtitles, now and
    // for what plays next.
    let panel = || Message::Player(player::Msg::Panel(player::Panel::Settings));
    send(&mut h, [panel(), Message::Player(player::Msg::Frame)]);
    assert!(shows(&h, "LANGUAGES"));
    snapshot(&h, &out.join("2b-languages"));
    let mut none = h.app.settings.prefs.clone();
    none.subtitles = None;
    send(&mut h, [Message::Player(player::Msg::Languages(none))]);
    assert_eq!(h.player.as_ref().unwrap().subs, None, "off now");
    assert_eq!(h.app.settings.prefs.subtitles, None, "and from now on");
    send(&mut h, [panel()]);

    // On to the end: episode 1 watched, episode 2 playing.
    send(&mut h, [space()]);
    wait(&mut h, "playing again", |g| {
        !g.player.as_ref().unwrap().paused()
    });
    h.player.as_mut().unwrap().seek_to(4.6, true);
    wait(&mut h, "episode 2", |g| {
        g.player.as_ref().is_some_and(|p| p.episode == 2)
    });
    assert!(h.app.library.find(9).unwrap().watched[&1].done);

    // Back to the series page, which says what's next.
    send(
        &mut h,
        [Message::Key(
            Key::Named(Named::Escape),
            keyboard::Modifiers::empty(),
        )],
    );
    assert!(h.player.is_none());
    assert!(matches!(&h.app.page, Page::Anime(ap) if ap.anime.anilist_id == 9));
    snapshot(&h, &out.join("3-series"));
}

/// `PLAYER_SAMPLE=<episode>`: the player over a real episode (linked,
/// not copied), paused at `PLAYER_AT`, with its panels; in each of the
/// themes `PLAYER_LOOKS` names ("studio,glass"; "all").
#[test]
#[ignore = "needs PLAYER_SAMPLE"]
fn player_screens() {
    let Some(file) = std::env::var_os("PLAYER_SAMPLE").map(PathBuf::from) else {
        return;
    };
    let at: f64 = std::env::var("PLAYER_AT")
        .ok()
        .and_then(|t| t.parse().ok())
        .unwrap_or(122.5);
    let base = tempfile::tempdir().unwrap();
    let state = base.path().join("state");
    let mut library = Library::load(state.join("library.json"), &base.path().join("library"));
    let new = NewSeries {
        anilist_id: 9,
        english: Some("Lamp Street".into()),
        ..Default::default()
    };
    let folder = library
        .add(&new, &base.path().join("library"))
        .folder
        .clone();
    std::fs::create_dir_all(&folder).unwrap();
    // A link, not a copy: the episode isn't touched.
    std::os::unix::fs::symlink(&file, folder.join("Lamp Street - 01.mkv")).unwrap();
    library.save_or_warn();
    let out = screens_dir(base.path(), "player-design");
    let mut h = harness(base.path(), &state);
    // The simulator draws at twice the size.
    send(&mut h, [Message::Scale(2.0), play(9, 1)]);
    assert!(h.player.is_some(), "didn't play");
    load_subs(&mut h);
    h.player.as_mut().unwrap().name = Some("The Long Way Home".into());
    h.player.as_mut().unwrap().seek_to(at, true);
    wait(&mut h, "there", |g| {
        g.player.as_ref().unwrap().position() >= at + 0.3
    });
    // Each snapshot is a new renderer, which only gets the picture from
    // a new frame: panels are shown playing.
    let frame = |h: &mut Harness| send(h, [Message::Player(player::Msg::Frame)]);
    let looks = std::env::var("PLAYER_LOOKS").unwrap_or("studio".into());
    for look in crate::look::Look::ALL {
        if looks != "all" && !looks.split(',').any(|l| l == look.key()) {
            continue;
        }
        h.app.settings.theme = *look;
        let out = out.join(look.key());
        std::fs::create_dir_all(&out).unwrap();
        send(
            &mut h,
            [Message::Player(player::Msg::Panel(player::Panel::Tracks))],
        );
        frame(&mut h);
        snapshot(&h, &out.join("2-tracks"));
        send(
            &mut h,
            [Message::Player(player::Msg::Panel(player::Panel::Settings))],
        );
        frame(&mut h);
        snapshot(&h, &out.join("3-settings"));
        send(
            &mut h,
            [Message::Player(player::Msg::Panel(player::Panel::Settings))],
        );
        let back = h.player.as_ref().unwrap().position() - 1.2;
        h.player.as_mut().unwrap().seek_to(back, true);
        wait(&mut h, "back", |g| {
            g.player.as_ref().unwrap().position() >= back + 0.3
        });
        send(&mut h, [Message::Player(player::Msg::TogglePause)]);
        wait(&mut h, "paused", |g| g.player.as_ref().unwrap().paused());
        frame(&mut h);
        snapshot(&h, &out.join("1-paused"));
        send(&mut h, [Message::Player(player::Msg::TogglePause)]);
        std::thread::sleep(Duration::from_millis(400));
        h.player.as_mut().unwrap().active = Instant::now() - Duration::from_secs(10);
        frame(&mut h);
        assert!(
            !h.player.as_ref().unwrap().controls_shown(),
            "frames don't count as activity"
        );
        snapshot(&h, &out.join("4-playing"));
    }
}

/// The real thing on this Linux computer, as you'd do it: Settings (on
/// Anime) lists this computer's Wine and Proton builds; the newest Wine is
/// found on GitHub, downloaded and picked; a game gets its own Proton
/// (ICHIOSHI_REAL_RUNNER, part of its name) and Play starts it, then
/// Settings' choice (the Wine downloaded) does. The game: ICHIOSHI_REAL_GAME
/// (its folder) and ICHIOSHI_REAL_EXE; everything else goes in
/// ICHIOSHI_REAL_DIR.
#[cfg(target_os = "linux")]
#[test]
#[ignore = "uses this computer's Wine and Proton, GitHub, and starts a program"]
fn windows_games_for_real() {
    use crate::app::discover_ui::Loaded;
    use crate::app::vn_ui::VnAction;
    let var = |k: &str| std::env::var(k).ok();
    let (Some(dir), Some(game), Some(exe), Some(own_proton)) = (
        var("ICHIOSHI_REAL_DIR"),
        var("ICHIOSHI_REAL_GAME"),
        var("ICHIOSHI_REAL_EXE"),
        var("ICHIOSHI_REAL_RUNNER"),
    ) else {
        return;
    };
    let _net = crate::mock_http::real();
    let base = std::path::PathBuf::from(dir);
    let state = base.join("state");
    let mut h = harness(&base, &state);
    let vn = |a: VnAction| act(Action::Vn(a));
    let tick = |h: &mut Harness| {
        let _ = h.update(Message::Tick);
    };

    // Settings, the media picked being anime: this computer's builds.
    // (The desktop's settings are one page: tall enough for its end.)
    set_size(1280.0, 7000.0);
    h.app.page = Page::Settings;
    tick(&mut h);
    let found: Vec<String> = h.app.vn.runners.iter().map(|r| r.to_string()).collect();
    eprintln!("found: {found:#?}");
    assert!(!found.is_empty(), "no Wine or Proton listed");
    // (A dropdown's text isn't a widget the simulator finds: its label.)
    assert!(shows(&h, "Run Windows games with"), "the dropdown");

    // The newest Wine, found on GitHub, downloaded and picked.
    click(&mut h, "Find versions");
    wait(&mut h, "GitHub's releases", |g| {
        matches!(
            g.app.vn.runner_releases,
            Some(Loaded::Ready(_) | Loaded::Failed(_))
        )
    });
    let Some(Loaded::Ready(list)) = &h.app.vn.runner_releases else {
        panic!(
            "{:?}",
            h.app
                .vn
                .runner_releases
                .as_ref()
                .map(|l| matches!(l, Loaded::Failed(_)))
        );
    };
    eprintln!(
        "to download: {:#?}",
        list.iter().map(|r| r.to_string()).collect::<Vec<_>>()
    );
    let wine = list
        .iter()
        .find(|r| r.family == crate::vn::runners::Family::Wine)
        .unwrap()
        .clone();
    send(&mut h, [vn(VnAction::PickRunner(wine.clone()))]);
    click(&mut h, "Download");
    let until = Instant::now() + Duration::from_secs(900);
    while h.app.vn.runner_download.is_some() {
        assert!(Instant::now() < until, "the download took too long");
        std::thread::sleep(Duration::from_millis(200));
        tick(&mut h);
    }
    assert_eq!(h.app.vn.runner_error, None);
    let picked = h.app.vn.runner().unwrap().clone();
    eprintln!(
        "downloaded and picked: {picked} at {}",
        picked.path.display()
    );
    assert!(picked.path.starts_with(state.join("runners")));

    // A game: its own Proton, then Settings' choice.
    let v = crate::vn::vndb::Vn {
        id: 17,
        title: "Lamp Street".into(),
        ..Default::default()
    };
    let e = h.app.vn.library.add(&v, vec![], &base.join("vns"));
    e.installed = Some(crate::vn::library::Installed {
        gog: 1207,
        os: "windows".into(),
        dir: game.into(),
        exe: exe.clone().into(),
        ..Default::default()
    });
    h.app.page = Page::Vn(crate::app::vn_ui::VnPage {
        vn: v,
        origin: crate::app::Origin::Library,
    });
    set_size(1280.0, 1400.0);
    tick(&mut h);
    assert!(shows(&h, "Run with"));
    let proton = (h.app.vn.runners.iter())
        .find(|r| r.to_string().contains(&own_proton))
        .unwrap_or_else(|| panic!("no {own_proton} here"))
        .clone();
    let name = std::path::Path::new(&exe)
        .file_name()
        .unwrap()
        .to_string_lossy()
        .to_lowercase();
    let running = || -> bool {
        (std::fs::read_dir("/proc").unwrap().flatten())
            .filter_map(|e| std::fs::read(e.path().join("cmdline")).ok())
            .map(|b| String::from_utf8_lossy(&b).to_lowercase())
            .any(|c| c.contains(&name) && !c.contains("cargo") && !c.contains("ichioshi-"))
    };
    let prefix = state.join("wine-prefixes/1207");
    for (label, pick) in [("its own", Some(proton.path.clone())), ("Settings'", None)] {
        send(&mut h, [vn(VnAction::SetGameRunner(17, pick))]);
        let runner = h.app.vn.runner_for(17).unwrap().clone();
        eprintln!("{label}: {runner}");
        click(&mut h, "▶  Play");
        let until = Instant::now() + Duration::from_secs(120);
        while !running() {
            assert!(
                Instant::now() < until,
                "{runner} didn't start it: {:?}",
                h.app.vn.errors
            );
            std::thread::sleep(Duration::from_millis(500));
            tick(&mut h);
        }
        eprintln!("  started with {runner}");
        std::thread::sleep(Duration::from_secs(8));
        if let Some(shot) = var("ICHIOSHI_REAL_SHOT") {
            let _ = std::process::Command::new("grim")
                .arg(format!("{shot}-{}.png", runner.name))
                .status();
        }
        let server = match runner.kind {
            crate::vn::runners::Kind::Wine => runner.path.with_file_name("wineserver"),
            crate::vn::runners::Kind::Proton => runner.path.join("files/bin/wineserver"),
        };
        let _ = std::process::Command::new(server)
            .arg("-k")
            .env("WINEPREFIX", &prefix)
            .status();
        let until = Instant::now() + Duration::from_secs(30);
        while running() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(500));
        }
        // (Its closing seen: the next Play isn't refused.)
        for _ in 0..20 {
            tick(&mut h);
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    assert!(prefix.join("drive_c/users/steamuser").exists());
}

/// Settings › Player on Linux: what runs Windows games (Wine or Proton),
/// versions to download, one downloading (screenshots in
/// `$LIVE_TEST_DIR/runner-settings`).
#[test]
#[ignore = "screenshots"]
fn runner_settings() {
    use crate::vn::runners::{Family, Kind, Release, Runner, Source};
    let _net = crate::mock_http::mocked();
    let base = tempfile::tempdir().unwrap();
    let out = screens_dir(base.path(), "runner-settings");
    let mut h = harness(base.path(), &base.path().join("state"));
    // (The desktop's settings are one page: tall enough for its end.)
    set_size(1280.0, 7000.0);
    h.app.page = Page::Settings;
    let runner = |kind, name: &str, path: &str, source| Runner {
        kind,
        name: name.into(),
        path: path.into(),
        source,
    };
    h.app.vn.runners = vec![
        runner(
            Kind::Proton,
            "GE-Proton11-15",
            "/own/GE-Proton11-15",
            Source::Ichioshi,
        ),
        runner(
            Kind::Proton,
            "proton-cachyos",
            "/usr/share/steam/compatibilitytools.d/proton-cachyos",
            Source::System,
        ),
        runner(
            Kind::Proton,
            "Proton 10.0",
            "/steam/Proton 10.0",
            Source::Steam,
        ),
        runner(Kind::Wine, "Wine 11.0", "/usr/bin/wine", Source::System),
    ];
    snapshot(&h, &out.join("1-automatic"));
    let release = |family, name: &str, mb: u64| Release {
        family,
        name: name.into(),
        url: String::new(),
        size: mb * 1_000_000,
    };
    let list = vec![
        release(Family::ProtonGe, "GE-Proton11-15", 598),
        release(
            Family::ProtonCachyos,
            "proton-cachyos-11.0-20261015-slr-x86_64_v3",
            341,
        ),
        release(Family::Wine, "wine-11.23-staging-amd64-wow64", 100),
    ];
    h.app.vn.settings.runner = Some("/own/GE-Proton11-15".into());
    h.app.vn.runner_pick = Some(list[1].clone());
    let progress = std::sync::Arc::new(crate::vn::gog::Progress::default());
    progress
        .total
        .store(341_000_000, std::sync::atomic::Ordering::Relaxed);
    progress
        .done
        .store(120_000_000, std::sync::atomic::Ordering::Relaxed);
    h.app.vn.runner_download = Some(crate::app::vn_ui::RunnerDownload {
        release: list[1].clone(),
        progress,
    });
    h.app.vn.runner_releases = Some(crate::app::discover_ui::Loaded::Ready(list));
    snapshot(&h, &out.join("2-picked-and-downloading"));

    // A game's page: its own pick (Steam's Proton), Settings' GE otherwise.
    let vn = crate::vn::vndb::Vn {
        id: 17,
        title: "Lamp Street".into(),
        ..Default::default()
    };
    let root = base.path().join("vns");
    let e = h.app.vn.library.add(&vn, vec![], &root);
    e.installed = Some(crate::vn::library::Installed {
        gog: 1207,
        os: "windows".into(),
        dir: root.join("Lamp Street"),
        exe: "Lamp.exe".into(),
        version: "1.2".into(),
        bytes: 2_000_000_000,
        ..Default::default()
    });
    e.runner = Some("/steam/Proton 10.0".into());
    e.locale.system = Some("vn".into());
    e.vn.olang = Some("ko".into());
    // (This computer has English and Japanese, not Korean: said.)
    h.app.vn.locales_here = vec!["c.utf8".into(), "en_us.utf8".into(), "ja_jp.utf8".into()];
    h.app.page = Page::Vn(crate::app::vn_ui::VnPage {
        vn,
        origin: crate::app::Origin::Library,
    });
    set_size(1280.0, 1000.0);
    snapshot(&h, &out.join("3-game-page"));
}

/// A phone's settings: More, each group, the library on servers, and the
/// sheets (screenshots in `$LIVE_TEST_DIR/phone-settings`).
#[test]
#[ignore = "screenshots"]
fn phone_settings() {
    use super::phone::Section;
    let _net = crate::mock_http::mocked();
    let base = tempfile::tempdir().unwrap();
    let out = screens_dir(base.path(), "phone-settings");
    let mut h = harness(base.path(), &base.path().join("state"));
    set_size(PHONE.0, PHONE.1);
    super::style::set_width(PHONE.0);
    h.app.page = Page::Settings;
    snapshot(&h, &out.join("0-more"));
    for (i, s) in [
        Section::Library,
        Section::Languages,
        Section::Downloading,
        Section::Usenet,
        Section::Vpn,
        Section::Lists,
        Section::Drive,
        Section::Player,
        Section::Devices,
    ]
    .into_iter()
    .enumerate()
    {
        h.settings_section = Some(s);
        snapshot(&h, &out.join(format!("{}-{}", i + 1, s.name())));
    }
    // The library on servers: Jellyfin to sign in to, Sonarr set up.
    h.app.servers.config.mode = crate::servers::LibraryMode::Servers;
    h.app.servers.config.sonarr.url = "http://nas:8989".into();
    h.app.servers.config.sonarr.api_key = "key".into();
    h.settings_section = Some(Section::Library);
    snapshot(&h, &out.join("9-servers"));
    h.app.servers.config.mode = crate::servers::LibraryMode::Local;
    // The sheets.
    send(&mut h, [act(Action::OpenLanguages)]);
    snapshot(&h, &out.join("10-languages-sheet"));
    send(
        &mut h,
        [
            edit(|g| g.app.pages.languages = None),
            act(Action::UsenetOpenProviders),
        ],
    );
    snapshot(&h, &out.join("11-usenet-sheet"));
    set_size(1440.0, 900.0);
    super::style::set_width(1440.0);
}

/// The middle pixel of `view`'s first frame, at 640×360 (1280×720 drawn);
/// none when it isn't drawn on the GPU (wgpu), as custom shaders need.
fn first_frame_middle(view: Element<'_, Message>, dir: &Path, name: &str) -> Option<[u8; 4]> {
    let mut ui = Simulator::with_size(settings(), iced::Size::new(640.0, 360.0), view);
    let snap = ui.snapshot(&Theme::Dark).unwrap();
    assert!(snap.matches_image(dir.join(name)).unwrap());
    // (Saved as "<name>-<renderer>.png".)
    let saved = std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|p| {
            p.file_name()
                .is_some_and(|f| f.to_string_lossy().starts_with(&format!("{name}-")))
        })?;
    if !saved.to_string_lossy().ends_with("-wgpu.png") {
        return None;
    }
    let shot = image::open(saved).unwrap().to_rgba8();
    Some(shot.get_pixel(shot.width() / 2, shot.height() / 2).0)
}

/// Subtitles show in the very frame they change, however big. (They were
/// an iced image: one past 2 MiB, a 720p picture's subtitles and up, is
/// uploaded on another thread and left out until it's there, so each
/// change left them out a frame or more; signs and karaoke, changing every
/// frame, flickered. Seen here: such an image's first frame, empty.)
/// On the GPU only: `ICED_TEST_BACKEND=wgpu WGPU_BACKEND=vulkan`.
#[test]
fn subtitles_show_in_the_frame_they_change() {
    let dir = tempfile::tempdir().unwrap();
    let (w, h) = (1280u32, 720u32);
    let mut px = vec![0u8; (w * h * 4) as usize];
    for y in 300..420 {
        for x in 500..780 {
            let i = ((y * w + x) * 4) as usize;
            px[i..i + 4].copy_from_slice(&[255, 255, 255, 255]);
        }
    }
    for n in 0..3 {
        // (A new drawing each time, as each frame of a moving sign is.)
        let frame = super::subs_overlay::SubsFrame::new((w, h), px.clone());
        let view = super::subs_overlay::view(&frame);
        let Some(c) = first_frame_middle(view, dir.path(), &format!("subs-{n}")) else {
            eprintln!(
                "skipping: not drawn on the GPU (ICED_TEST_BACKEND=wgpu WGPU_BACKEND=vulkan)"
            );
            return;
        };
        assert!(c[0] > 200 && c[1] > 200 && c[2] > 200, "drawing {n}: {c:?}");
    }
}

/// The pointer hides with the controls (over the picture), and comes back
/// with them when the mouse moves.
#[test]
#[ignore = "needs GStreamer and ffmpeg"]
fn the_pointer_hides_with_the_controls() {
    if !crate::gst_video::available() {
        eprintln!("skipping: no GStreamer");
        return;
    }
    let base = tempfile::tempdir().unwrap();
    let Some(sample) = crate::gst_video::tests::one_line(&base.path().join("sample"), "srt") else {
        return;
    };
    let state = one_series(base.path(), &[("Show - 01.mkv", &sample)]);
    let mut h = harness(base.path(), &state);
    send(&mut h, [play(9, 1)]);
    wait(&mut h, "playing", |g| {
        g.player.as_ref().unwrap().position() > 0.2
    });
    // What the pointer is over the picture, the mouse just moved there.
    let pointer = |h: &Harness| {
        use iced::advanced::renderer::Headless;
        let mut renderer = h
            ._rt_handle()
            .block_on(iced::Renderer::new(INTER, iced::Pixels(16.0), None))
            .unwrap();
        let (w, hh) = SIZE.with(std::cell::Cell::get);
        let mut ui = iced_runtime::UserInterface::build(
            h.view(),
            iced::Size::new(w, hh),
            iced_runtime::user_interface::Cache::default(),
            &mut renderer,
        );
        let at = iced::Point::new(w / 2.0, hh / 3.0);
        let (state, _) = ui.update(
            &[iced::Event::Mouse(iced::mouse::Event::CursorMoved {
                position: at,
            })],
            iced::mouse::Cursor::Available(at),
            &mut renderer,
            &mut iced::advanced::clipboard::Null,
            &mut Vec::new(),
        );
        match state {
            iced_runtime::user_interface::State::Updated {
                mouse_interaction, ..
            } => mouse_interaction,
            iced_runtime::user_interface::State::Outdated => panic!("outdated"),
        }
    };
    let hidden = iced::mouse::Interaction::Hidden;
    assert!(h.player.as_ref().unwrap().controls_shown());
    assert_ne!(pointer(&h), hidden, "the controls up: the pointer shows");
    std::thread::sleep(Duration::from_millis(2700));
    assert!(!h.player.as_ref().unwrap().controls_shown());
    assert_eq!(pointer(&h), hidden, "the controls gone: so is the pointer");
    send(&mut h, [Message::Player(player::Msg::Moved)]);
    assert_ne!(pointer(&h), hidden, "moved: both back");
}
