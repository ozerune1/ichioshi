//! The GUI (iced): draws the app (`super::App`) and turns clicks into its
//! actions.
//!
//! Background work reports to the app through its channel and wakes the
//! GUI with a `Waker`; after every message, the app's regular duties run
//! (moving finished downloads into the library, setting default tracks,
//! reading lists).

mod backdrop;
mod calendar;
mod controller;
#[cfg(test)]
mod controller_tests;
#[cfg(test)]
mod demo;
mod devices;
mod dialogs;
mod discover;
mod discussion;
mod downloads;
#[cfg(test)]
mod flows;
mod images;
mod library;
mod look;
mod manage;
mod manga;
mod nav;
mod notes;
mod novel;
mod pad;
mod paint;
mod party;
#[cfg(test)]
mod party_tests;
mod phone;
#[cfg(not(target_os = "android"))]
mod player;
#[cfg(target_os = "android")]
#[path = "player_android.rs"]
mod player;
#[cfg(not(target_os = "android"))]
mod player_skin;
mod player_types;
mod player_view;
mod playlist;
mod reader;
mod remux;
mod search;
mod series;
mod servers;
mod settings;
mod skin;
mod storage;
mod style;
#[cfg(not(target_os = "android"))]
mod subs_overlay;
#[cfg(test)]
mod tests;
mod themes;
mod tiles;
mod vn;
#[cfg(not(target_os = "android"))]
mod web_player;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use iced::keyboard::{self, Key, key::Named};
use iced::widget::{button, container, row, stack};
use iced::{Alignment, Element, Fill, Subscription, Task};
use tokio::sync::Notify;

use super::watching::{PlayerAction, episode_files};
use super::{Action, App, Page, TRAILER, Waker};
use crate::library::Watch;
use style::*;

/// Run the GUI until its window closes.
/// Android: the phone's own fonts for what the app's don't have (Japanese
/// titles, say); iced doesn't find them by itself there.
fn system_fonts() -> &'static [&'static [u8]] {
    #[cfg(target_os = "android")]
    {
        static FONTS: std::sync::LazyLock<Vec<&'static [u8]>> = std::sync::LazyLock::new(|| {
            let mut out = Vec::new();
            for entry in std::fs::read_dir("/system/fonts")
                .into_iter()
                .flatten()
                .flatten()
            {
                let name = entry.file_name().to_string_lossy().into_owned();
                let wanted = name.starts_with("NotoSansCJK-Regular")
                    || name.starts_with("NotoSansSymbols")
                    || name.starts_with("DroidSansFallback")
                    || name == "DroidSansMono.ttf";
                if wanted && let Ok(bytes) = std::fs::read(entry.path()) {
                    out.push(&*Box::leak(bytes.into_boxed_slice()));
                }
            }
            out
        });
        &FONTS
    }
    #[cfg(not(target_os = "android"))]
    {
        &[]
    }
}

/// The app's windows: the main one, and the player's picture-in-picture
/// window while it's open. Closing the main one quits. `play_vn`: started
/// from Steam's library to play a visual novel's game (`--play-vn`): it's
/// played, and the app closes once it's closed.
pub fn run(rt: tokio::runtime::Handle, state_dir: PathBuf, play_vn: Option<u32>) -> iced::Result {
    let app = iced::daemon(
        move || {
            let mut gui = Gui::new(rt.clone(), state_dir.clone());
            if let Some(id) = play_vn {
                gui.app.play_from_steam(id);
            }
            let (id, open) = iced::window::open(window_settings());
            gui.main_window = Some(id);
            let scale = iced::window::scale_factor(id).map(Message::Scale);
            (
                gui,
                Task::batch([open.discard(), Task::done(Message::Tick), scale]),
            )
        },
        Gui::update,
        Gui::view_window,
    )
    .title(Gui::title)
    .subscription(Gui::subscription)
    .theme(|gui: &Gui, _| look::iced_theme(gui.app.settings.theme))
    .scale_factor(Gui::scale_factor)
    .default_font(INTER);
    let app = style::FONTS
        .iter()
        .chain(look::THEME_FONTS)
        .chain(system_fonts())
        .fold(app, |app, f| app.font(*f));
    app.run()
}

/// The player's picture-in-picture window.
struct Pip {
    id: iced::window::Id,
    /// Its size (logical) and display scale.
    size: iced::Size,
    scale: f32,
}

/// The picture-in-picture window: the picture's shape, small, in the
/// screen's corner, over other windows. (On Linux its app ID is
/// "ichioshi-pip": Wayland desktops float and pin a window by their own
/// rules, which can match it.)
fn pip_settings(size: iced::Size) -> iced::window::Settings {
    iced::window::Settings {
        size,
        min_size: Some(iced::Size::new(200.0, 112.0)),
        position: iced::window::Position::SpecificWith(|window, screen| {
            iced::Point::new(
                (screen.width - window.width - 24.0).max(0.0),
                (screen.height - window.height - 72.0).max(0.0),
            )
        }),
        level: iced::window::Level::AlwaysOnTop,
        icon: iced::window::icon::from_file_data(ICON_PNG, None).ok(),
        exit_on_close_request: false,
        #[cfg(target_os = "linux")]
        platform_specific: iced::window::settings::PlatformSpecific {
            application_id: "ichioshi-pip".into(),
            ..Default::default()
        },
        ..Default::default()
    }
}

pub(crate) use style::FONTS;

/// The app's icon (assets/icon/ichioshi.svg, as made by scripts/make-icons.sh).
pub(super) const ICON_SVG: &[u8] = include_bytes!("../../../assets/icon/ichioshi.svg");
const ICON_PNG: &[u8] = include_bytes!("../../../assets/icon/png/ichioshi-256.png");

/// The main window: its size and icon (and, on Linux, the app ID desktops
/// match it to its desktop entry by).
fn window_settings() -> iced::window::Settings {
    iced::window::Settings {
        size: iced::Size::new(1440.0, 900.0),
        icon: iced::window::icon::from_file_data(ICON_PNG, None).ok(),
        exit_on_close_request: false,
        #[cfg(target_os = "linux")]
        platform_specific: iced::window::settings::PlatformSpecific {
            application_id: "ichioshi".into(),
            ..Default::default()
        },
        ..Default::default()
    }
}

#[derive(Clone)]
pub(super) enum Message {
    /// Something for the app to do.
    Act(Action),
    /// A change to what's being edited (fields, choices).
    Edit(Edit),
    /// Paste the clipboard's text into a field (Android's keyboards can't).
    Paste(Paste),
    Player(player::Msg),
    /// Background work finished; its results are in the app's channel.
    Wake,
    Tick,
    Image(String, Option<images::Picture>),
    /// The reader into full screen, or out.
    ReaderFullscreen,
    /// What's in an episode's file on Jellyfin, to stream it.
    Stream {
        id: u64,
        episode: u32,
        result: Result<Box<crate::servers::jellyfin::Playable>, String>,
    },
    /// An episode not saved, from the direct-download sites, to stream.
    DirectStream {
        id: u64,
        episode: u32,
        result: Result<crate::ddl::Playable, String>,
    },
    /// An anime's trailer (titled `title`, on YouTube at `page`): the
    /// address of YouTube's own player's page for it, here.
    #[cfg(not(target_os = "android"))]
    Trailer {
        title: String,
        page: String,
        result: Result<String, String>,
        /// Why yt-dlp couldn't get it (it was to play in the app's player).
        why: Option<String>,
    },
    Key(Key, keyboard::Modifiers),
    /// A window's size (logical), and the main window's display scale.
    Resized(iced::window::Id, iced::Size),
    Scale(f32),
    /// The picture-in-picture window's display scale.
    PipScale(f32),
    /// A window has the keyboard, or hasn't.
    Focused(iced::window::Id),
    Unfocused(iced::window::Id),
    /// A controller's button, way or stick (gui/pad.rs).
    Pad(pad::Input),
    /// What a pass of the controller's focus found (gui/nav.rs).
    Nav(nav::Event),
    /// The mouse used again (the controller UI gives way).
    Pointer,
    DismissNote,
    /// The window is closing: stop downloads cleanly first.
    Close(iced::window::Id),
}

impl std::fmt::Debug for Message {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Message::Player(m) => write!(f, "Player({m:?})"),
            Message::Key(k, _) => write!(f, "Key({k:?})"),
            Message::Pad(i) => write!(f, "Pad({i:?})"),
            Message::Nav(e) => write!(f, "Nav({e:?})"),
            Message::Image(url, _) => write!(f, "Image({url})"),
            Message::Stream { id, episode, .. } => write!(f, "Stream({id}, {episode})"),
            Message::DirectStream { id, episode, .. } => {
                write!(f, "DirectStream({id}, {episode})")
            }
            #[cfg(not(target_os = "android"))]
            Message::Trailer { title, .. } => write!(f, "Trailer({title})"),
            other => f.write_str(match other {
                Message::Act(_) => "Act",
                Message::Edit(_) => "Edit",
                Message::Paste(_) => "Paste",
                Message::Wake => "Wake",
                Message::Tick => "Tick",
                Message::Resized(..) => "Resized",
                Message::Scale(_) => "Scale",
                Message::PipScale(_) => "PipScale",
                Message::Focused(_) => "Focused",
                Message::Unfocused(_) => "Unfocused",
                Message::Pointer => "Pointer",
                Message::DismissNote => "DismissNote",
                _ => "Close",
            }),
        }
    }
}

/// A change to the GUI's state, made when the message arrives.
#[derive(Clone)]
pub(super) struct Edit(Arc<dyn Fn(&mut Gui) + Send + Sync>);

/// What a field does with text: its `on_input`, for pasting into it.
#[derive(Clone)]
pub(super) struct Paste(pub(super) Arc<dyn Fn(String) -> Message + Send + Sync>);

/// A message that changes something (a field, a choice) when it arrives.
pub(super) fn edit(f: impl Fn(&mut Gui) + Send + Sync + 'static) -> Message {
    Message::Edit(Edit(Arc::new(f)))
}

pub(super) fn act(a: Action) -> Message {
    Message::Act(a)
}

/// Which of your series the library shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Filter {
    All,
    Only(crate::tracking::Status),
    /// 18+ series, kept off your lists (their own tab, then).
    Adult,
}

pub(super) struct Gui {
    app: App,
    wake: Arc<Notify>,
    images: images::Images,
    /// The note being written on a title.
    note: notes::Editor,
    /// The episode playing, shown over everything.
    player: Option<player::Player>,
    fullscreen: bool,
    window: iced::Size,
    scale: f32,
    /// How much of the window's top and bottom the system covers
    /// (Android's status bar, its gesture bar or buttons, the keyboard):
    /// kept clear.
    top_clear: f32,
    bottom_clear: f32,
    /// A phone's: the settings' group open (a page of its own), and the
    /// calendar's day.
    settings_section: Option<phone::Section>,
    cal_day: Option<chrono::NaiveDate>,
    /// A phone's list of kinds (anime, manga), open under its title.
    kind_menu: bool,
    /// The manga reader's pages, decoded.
    reader_images: reader::ReaderImages,
    /// The novel's pictures, as images.
    novel_images: novel::NovelImages,
    /// The manga library's filter and type shown ("Manhwa").
    manga_filter: manga::MangaFilter,
    manga_type: Option<&'static str>,
    /// The library page's search and filter.
    lib_search: String,
    filter: Filter,
    /// The library's type shown (AniList's: "MOVIE"), or all.
    lib_type: Option<String>,
    /// The series whose release choice is open (to change it).
    release_open: Option<u64>,
    /// Downloads whose files are shown.
    expanded: std::collections::HashSet<String>,
    /// Downloads picked on the Downloads page (to remove together).
    picked: std::collections::HashSet<crate::app::Picked>,
    /// Text to put on the clipboard.
    copy: Option<String>,
    /// The note in the corner (the app's status), and since when.
    note_since: Option<(String, Instant)>,
    /// Where the next episode opened starts, whether it plays, and at
    /// what speed (the party's player, not where you left it).
    party_start: Option<(Option<f64>, bool, Option<f64>)>,
    /// The watch party's chat is open beside the player.
    chat_open: bool,
    /// The speed you play at (this session's: each episode starts at it).
    speed: f64,
    /// The main window, and the player's picture-in-picture one.
    main_window: Option<iced::window::Id>,
    pip: Option<Pip>,
    /// The window with the keyboard.
    focused: Option<iced::window::Id>,
    /// The controller UI (gui/controller.rs).
    pad: controller::Pad,
    /// An episode playing in its site's own player (YouTube's), in a
    /// window of its own.
    #[cfg(not(target_os = "android"))]
    web_player: Option<web_player::WebPlayer>,
}

impl Gui {
    fn new(rt: tokio::runtime::Handle, state_dir: PathBuf) -> Self {
        let wake = Arc::new(Notify::new());
        let waker = {
            let wake = wake.clone();
            Waker::with_browser(move || wake.notify_one())
        };
        let app = App::create(rt, state_dir, waker);
        Self::with(app, wake)
    }

    fn with(app: App, wake: Arc<Notify>) -> Self {
        let mut images = images::Images::new(app.state_dir.join("images"));
        images.swaps = app.cover_swaps();
        Self {
            app,
            wake,
            images,
            note: Default::default(),
            player: None,
            fullscreen: false,
            window: iced::Size::new(1440.0, 900.0),
            scale: 1.0,
            top_clear: 0.0,
            bottom_clear: 0.0,
            settings_section: None,
            cal_day: None,
            kind_menu: false,
            reader_images: Default::default(),
            novel_images: Default::default(),
            manga_filter: manga::MangaFilter::All,
            manga_type: None,
            lib_search: String::new(),
            filter: Filter::All,
            lib_type: None,
            release_open: None,
            expanded: Default::default(),
            picked: Default::default(),
            copy: None,
            note_since: None,
            party_start: None,
            chat_open: false,
            speed: 1.0,
            main_window: None,
            pip: None,
            focused: None,
            pad: controller::Pad::new(),
            #[cfg(not(target_os = "android"))]
            web_player: None,
        }
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        let task = match message {
            Message::Act(action) => self.act(action),
            Message::Edit(Edit(f)) => {
                f(self);
                match self.copy.take() {
                    #[cfg(target_os = "android")]
                    Some(text) => {
                        crate::android::set_clipboard(&text);
                        self.app.set_info("Copied");
                        Task::none()
                    }
                    #[cfg(not(target_os = "android"))]
                    Some(text) => iced::clipboard::write(text),
                    None => Task::none(),
                }
            }
            Message::Paste(Paste(f)) => {
                #[cfg(target_os = "android")]
                {
                    match crate::android::clipboard() {
                        Some(text) if !text.trim().is_empty() => {
                            return self.update(f(text.trim().to_owned()));
                        }
                        _ => self
                            .app
                            .set_error("Nothing to paste. Copy something first."),
                    }
                    Task::none()
                }
                #[cfg(not(target_os = "android"))]
                iced::clipboard::read().map(move |text| match text {
                    Some(t) if !t.trim().is_empty() => f(t.trim().to_owned()),
                    _ => Message::Wake,
                })
            }
            Message::Player(msg) => self.player_message(msg),
            Message::Wake => Task::none(),
            Message::Tick => Task::batch([self.tick(), self.hold_focus()]),
            Message::Image(url, handle) => {
                self.images.loaded(url, handle);
                Task::none()
            }
            Message::ReaderFullscreen => self.reader_fullscreen(),
            Message::Stream {
                id,
                episode,
                result,
            } => match result {
                Ok(p) => self.open_stream(id, episode, *p),
                Err(e) => {
                    self.app
                        .set_error(format!("Couldn't play it from Jellyfin: {e}"));
                    Task::none()
                }
            },
            Message::DirectStream {
                id,
                episode,
                result,
            } => match result {
                Ok(p) => self.open_direct_stream(id, episode, p),
                Err(e) => {
                    self.app
                        .set_error(format!("Couldn't stream episode {episode}: {e}"));
                    Task::none()
                }
            },
            #[cfg(not(target_os = "android"))]
            Message::Trailer {
                title,
                page,
                result,
                why,
            } => self.open_trailer_window(&title, &page, result, why),
            Message::Key(key, modifiers) => self.key(key, modifiers),
            Message::Resized(id, size) => {
                match &mut self.pip {
                    Some(pip) if pip.id == id => pip.size = size,
                    _ => {
                        self.window = size;
                        style::set_width(size.width);
                    }
                }
                self.size_player();
                Task::none()
            }
            Message::Scale(scale) => {
                self.scale = scale;
                self.size_player();
                Task::none()
            }
            Message::PipScale(scale) => {
                if let Some(pip) = &mut self.pip {
                    pip.scale = scale;
                }
                self.size_player();
                Task::none()
            }
            Message::Focused(id) => {
                self.focused = Some(id);
                self.pad.window_active = true;
                Task::none()
            }
            // (Another app has the keyboard: a controller's for it.)
            Message::Unfocused(id) => {
                if self.focused.is_none_or(|f| f == id) {
                    self.pad.window_active = false;
                }
                Task::none()
            }
            Message::Pad(input) => self.pad_input(input),
            Message::Nav(event) => self.nav_event(event),
            Message::Pointer => self.pointer_used(),
            Message::DismissNote => {
                self.app.status = None;
                Task::none()
            }
            // The picture-in-picture window: the picture goes back to the
            // app's window. The app's: Ichioshi closes.
            Message::Close(id) if self.pip.as_ref().is_some_and(|p| p.id == id) => self.leave_pip(),
            Message::Close(_) => {
                self.close();
                return iced::exit();
            }
        };
        let trailer = self.duties();
        // Started from Steam to play a game: it's closed and its saves are
        // synced, so Ichioshi closes, and Steam's library comes back.
        if self.app.done_from_steam() {
            self.close();
            return iced::exit();
        }
        // The player closed: so does its picture-in-picture window.
        let task = if self.player.is_none() && self.pip.is_some() {
            Task::batch([task, self.leave_pip()])
        } else {
            task
        };
        let pages = self.reader_fetch();
        let novel = self.novel_update();
        let focus = self.controller_duties();
        self.images.swaps = self.app.cover_swaps();
        Task::batch([
            task,
            trailer,
            self.images.fetch(&self.app.http),
            pages,
            novel,
            focus,
        ])
    }

    /// The player in a small window of its own, over other windows.
    fn enter_pip(&mut self) -> Task<Message> {
        let Some(p) = &mut self.player else {
            return Task::none();
        };
        // The picture's shape, 480 points wide (or less tall, if tall).
        let (vw, vh) = p.video.size();
        let aspect = if vw > 0 && vh > 0 {
            vw as f32 / vh as f32
        } else {
            16.0 / 9.0
        };
        let size = if aspect >= 1.0 {
            iced::Size::new(480.0, (480.0 / aspect).round())
        } else {
            iced::Size::new((360.0 * aspect).round(), 360.0)
        };
        p.in_pip = true;
        p.panel = None;
        let (id, open) = iced::window::open(pip_settings(size));
        self.pip = Some(Pip {
            id,
            size,
            scale: self.scale,
        });
        self.size_player();
        let windowed = if std::mem::take(&mut self.fullscreen) {
            self.set_fullscreen(false)
        } else {
            Task::none()
        };
        Task::batch([
            windowed,
            open.discard(),
            iced::window::scale_factor(id).map(Message::PipScale),
        ])
    }

    /// Back to the app's window (the picture-in-picture one closes).
    fn leave_pip(&mut self) -> Task<Message> {
        let Some(pip) = self.pip.take() else {
            return Task::none();
        };
        if let Some(p) = &mut self.player {
            p.in_pip = false;
        }
        self.size_player();
        let close = iced::window::close(pip.id);
        match self.main_window {
            Some(main) => Task::batch([close, iced::window::gain_focus(main)]),
            None => close,
        }
    }

    /// A window's title.
    fn title(&self, id: iced::window::Id) -> String {
        match (&self.pip, &self.player) {
            (Some(pip), Some(p)) if pip.id == id && p.episode == TRAILER => {
                let name = p.name.as_deref().unwrap_or("Trailer");
                format!("{} · {name} · Ichioshi", p.series_title)
            }
            (Some(pip), Some(p)) if pip.id == id => {
                format!("{} · Episode {} · Ichioshi", p.series_title, p.episode)
            }
            _ => "Ichioshi".into(),
        }
    }

    /// What a window shows: the player in its picture-in-picture window,
    /// and the app in the main one (its pages, while the picture's in the
    /// other).
    fn view_window(&self, id: iced::window::Id) -> Element<'_, Message> {
        if let (Some(pip), Some(p)) = (&self.pip, &self.player)
            && pip.id == id
        {
            return p.pip_view();
        }
        self.view()
    }

    /// The main window full screen (or not).
    fn set_fullscreen(&self, on: bool) -> Task<Message> {
        let mode = if on {
            iced::window::Mode::Fullscreen
        } else {
            iced::window::Mode::Windowed
        };
        match self.main_window {
            Some(id) => iced::window::set_mode(id, mode),
            None => iced::window::latest().and_then(move |id| iced::window::set_mode(id, mode)),
        }
    }

    /// After every message: take in background results, and keep the
    /// library, downloads and lists going. A trailer got plays (or, not
    /// got, plays in YouTube's player).
    fn duties(&mut self) -> Task<Message> {
        self.app.trailers.playing = self
            .player
            .as_ref()
            .filter(|p| p.episode == TRAILER)
            .map(|p| p.series);
        // (The episode the player has open isn't deleted from under it.)
        self.app.playing = (self.player.as_ref())
            .filter(|p| p.episode != TRAILER)
            .map(|p| (p.series, p.episode));
        self.app.duties();
        self.sync_note();
        let mut tasks = Vec::new();
        if let Some(id) = self.app.trailers.to_play.take() {
            tasks.push(self.play(id, TRAILER));
        }
        if let Some((id, why)) = self.app.trailers.instead.take() {
            tasks.push(self.youtube_trailer(id, Some(why)));
        }
        Task::batch(tasks)
    }

    /// Stop what's running before the window goes.
    fn close(&mut self) {
        self.save_progress();
        self.player = None;
        #[cfg(not(target_os = "android"))]
        self.close_web_player();
        self.app.playing = None;
        self.app.save_settings();
        self.app.shut_down();
    }

    fn act(&mut self, action: Action) -> Task<Message> {
        match action {
            Action::Player(PlayerAction::Play { id, episode }) => {
                // (What played from the Storage page is done with: the
                // library's plays from here on.)
                let closed = if self.app.aside.is_some() {
                    self.close_player()
                } else {
                    Task::none()
                };
                self.app.aside = None;
                Task::batch([closed, self.play(id, episode)])
            }
            Action::Player(PlayerAction::Kept { held, episode }) => {
                // (Closed first: how far it got is kept where it's from.)
                let closed = self.close_player();
                let play = match self.app.play_aside(&held) {
                    Some(id) => self.play(id, episode),
                    None => Task::none(),
                };
                Task::batch([closed, play])
            }
            Action::Player(PlayerAction::Trailer { id, video }) => {
                self.app.choose_trailer(id, &video);
                self.play_trailer(id)
            }
            // The update in place: the app closes, and the new version starts.
            Action::Update(crate::app::update_ui::UpdateAction::Install) => {
                self.app.perform(action);
                if self.app.update.restart {
                    self.close();
                    return iced::exit();
                }
                Task::none()
            }
            Action::OpenDiscussion { id, episode } => {
                // Reading over the player: it waits.
                if let Some(p) = &mut self.player
                    && !p.paused()
                {
                    p.update(player::Msg::TogglePause);
                    self.save_progress();
                }
                self.app.perform(Action::OpenDiscussion { id, episode });
                Task::none()
            }
            Action::RemoveMany { ref items, .. } => {
                for p in items {
                    self.picked.remove(p);
                }
                self.app.perform(action);
                Task::none()
            }
            other => {
                self.app.perform(other);
                Task::none()
            }
        }
    }

    /// Every quarter second: the player's progress and the note's time.
    fn tick(&mut self) -> Task<Message> {
        let mut tasks = Vec::new();
        #[cfg(target_os = "android")]
        {
            let (top, bottom) = crate::android::covered();
            let scale = self.scale.max(1.0);
            self.top_clear = top / scale;
            self.bottom_clear = bottom / scale;
        }
        // The end (the widget says so too, while the window draws).
        if self
            .player
            .as_ref()
            .is_some_and(player::Player::reached_end)
        {
            tasks.push(self.player_message(player::Msg::Ended));
        }
        // AniSkip's marks, once they and the video's length are here: its
        // opening and ending as chapters.
        if let Some(p) = &mut self.player
            && !p.aniskip
            && p.duration() > 0.0
            && let Some(marks) = self.app.skip_marks(p.series, p.episode)
        {
            p.aniskip = true;
            let fit = crate::aniskip::fitting(marks, p.duration());
            if !fit.is_empty() {
                p.chapters = crate::aniskip::chapters(&fit, p.duration());
            }
        }
        if let Some(p) = &mut self.player {
            // Skip openings and endings, if that's the setting (once each).
            let s = &self.app.settings.player;
            if let Some((i, chapter, _)) = p.current_part()
                && !self.app.party_locked()
                && ((chapter.part == crate::player::Part::Opening && s.skip_openings)
                    || (chapter.part == crate::player::Part::Ending && s.skip_endings))
                && p.skipped.insert(i)
            {
                p.skip_part();
            }
            // Paused, no frames arrive: subtitles for seeks while paused.
            if p.paused() {
                p.draw_subs(None);
            }
            if !p.paused() && p.last_saved.elapsed() > Duration::from_secs(15) {
                self.save_progress();
            }
        }
        // The watch party: its chat read, if it's on screen; what this
        // player's doing, and what it's to do.
        let looking = self.chat_shown();
        self.app.party_look(looking);
        if self.chat_open && !self.app.party_has_room() {
            self.show_chat(false);
        }
        let watching = self
            .player
            .as_ref()
            .map(|p| crate::app::party_ui::Watching {
                series: p.series,
                episode: p.episode,
                position: p.position(),
                playing: !p.paused() && !p.ended,
                speed: p.speed,
            });
        if let Some(cmd) = self.app.party_player(watching) {
            tasks.push(self.party_command(cmd));
        }
        #[cfg(not(target_os = "android"))]
        tasks.push(self.web_player_tick());
        // Notes go away after a while (errors stay longer).
        match &self.app.status {
            None => self.note_since = None,
            Some(s) => match &self.note_since {
                Some((text, since)) if *text == s.text => {
                    let keep = Duration::from_secs(if s.error { 12 } else { 6 });
                    if since.elapsed() > keep {
                        self.app.status = None;
                        self.note_since = None;
                    }
                }
                _ => self.note_since = Some((s.text.clone(), Instant::now())),
            },
        }
        Task::batch(tasks)
    }

    // ── The player ────────────────────────────────────────────────────

    /// Tell the player its size in pixels (subtitles are drawn at it).
    /// The player's size: the main window's, or its picture-in-picture
    /// window's (subtitles are drawn for the picture's size).
    fn size_player(&mut self) {
        // (The main window's drawn bigger in the controller UI: its points
        // are bigger, its pixels the same.)
        let (size, scale) = match &self.pip {
            Some(pip) => (pip.size, pip.scale),
            None => (self.player_size(), self.scale * self.pad.scale),
        };
        let px = (
            (size.width * scale).round() as u32,
            (size.height * scale).round() as u32,
        );
        if let Some(p) = &mut self.player {
            p.view_px = px;
            p.scale = scale;
            p.draw_subs(None);
        }
    }

    /// The player's part of the main window: all of it, but for the watch
    /// party's chat beside it (a phone's: under it).
    fn player_size(&self) -> iced::Size {
        let mut size = self.window;
        if self.chat_open && self.app.party_has_room() {
            match style::compact() {
                true => size.height = (size.height - party::CHAT_BOX).max(1.0),
                false => size.width = (size.width - party::CHAT).max(1.0),
            }
        }
        size
    }

    /// The watch party's chat, beside the player (or not).
    fn show_chat(&mut self, open: bool) {
        self.chat_open = open;
        self.size_player();
    }

    /// Whether the watch party's chat is on screen: beside the player, or
    /// on the party's page.
    fn chat_shown(&self) -> bool {
        if !self.app.party_has_room() {
            return false;
        }
        if self.player.is_some() && self.pip.is_none() {
            return self.chat_open;
        }
        matches!(self.app.page, Page::Party)
            && self.app.reader.novel.is_none()
            && self.app.reader.reading.is_none()
    }

    /// Remember how far the episode playing got; a newly finished one goes
    /// to the lists.
    fn save_progress(&mut self) {
        let Some(p) = &mut self.player else { return };
        if p.episode == TRAILER {
            return;
        }
        let (pos, dur) = (p.position(), p.duration());
        if dur <= 0.0 {
            return;
        }
        p.last_saved = Instant::now();
        let done = p.watched_enough();
        let (id, episode) = (p.series, p.episode);
        self.app.save_watch(id, episode, pos, dur, done);
    }

    /// Close the player (if it's open): how far it got saved, and the
    /// window as it was.
    fn close_player(&mut self) -> Task<Message> {
        self.save_progress();
        let Some(p) = &self.player else {
            return Task::none();
        };
        self.app.settings.player.volume = p.volume;
        self.player = None;
        let pip = self.leave_pip();
        if std::mem::take(&mut self.fullscreen) {
            return Task::batch([pip, self.set_fullscreen(false)]);
        }
        pip
    }

    /// What's played after the one playing, as the player says it: what's
    /// queued in your watch party, else its series' next episode.
    fn next_label(&self) -> Option<String> {
        let p = self.player.as_ref()?;
        if let Some(q) = self.app.party_up_next() {
            return Some(match q.episode.series == p.series {
                true => format!("Episode {}", q.episode.episode),
                false => self.app.episode_label(&q.episode),
            });
        }
        (self.neighbour(true)).map(|n| format!("Episode {n}"))
    }

    /// Play what's after the one playing (none: there's nothing).
    fn play_next(&mut self) -> Option<Task<Message>> {
        // (The party starts it, once everyone has it.)
        if let Some(id) = self.app.party_up_next().map(|q| q.id) {
            let start = crate::app::party_ui::PartyAction::StartQueued(id);
            self.app.perform(Action::Party(start));
            return Some(Task::none());
        }
        let id = self.player.as_ref()?.series;
        let next = self.neighbour(true)?;
        Some(self.play(id, next))
    }

    /// Close the player, for the watch party: back to its waiting room.
    fn back_to_party(&mut self) -> Task<Message> {
        // (In its own window: the page you're on stays.)
        if self.pip.is_none() {
            self.app.cancel_listing();
            self.app.page = Page::Party;
        }
        self.close_player()
    }

    /// The next (or previous) episode of the one playing, on disk (or in
    /// Jellyfin).
    fn neighbour(&self, forward: bool) -> Option<u32> {
        let p = self.player.as_ref()?;
        self.neighbour_of(p.series, p.episode, forward)
    }

    /// The next (or previous) episode of a series', on disk (or in
    /// Jellyfin), or streamed.
    fn neighbour_of(&self, id: u64, episode: u32, forward: bool) -> Option<u32> {
        if episode == TRAILER {
            return None;
        }
        // (From the Storage page: of the episodes here.)
        if let Some(files) = self.app.aside_files(id) {
            return if forward {
                files.range(episode + 1..).next().map(|(e, _)| *e)
            } else {
                files.range(..episode).next_back().map(|(e, _)| *e)
            };
        }
        let series = self.app.library.find(id)?;
        let streamed = self.app.stream_neighbour(id, episode, forward);
        let mut files: std::collections::BTreeMap<u32, ()> = match &series.remote {
            Some(r) => r
                .episodes
                .iter()
                .filter(|(_, e)| e.jellyfin.is_some())
                .map(|(n, _)| (*n, ()))
                .collect(),
            None => episode_files(series, &self.app.busy_files())
                .into_keys()
                .map(|n| (n, ()))
                .collect(),
        };
        // (Those the other library has here too.)
        let others = self.app.others_files(id).into_iter();
        files.extend(others.flat_map(|f| f.keys().map(|n| (*n, ()))));
        // On disk, or else streamed (the one right after, if the sites
        // have it).
        let on_disk = if forward {
            files.range(episode + 1..).next().map(|(e, _)| *e)
        } else {
            files.range(..episode).next_back().map(|(e, _)| *e)
        };
        match (on_disk, streamed) {
            (Some(d), Some(s)) => Some(if forward { d.min(s) } else { d.max(s) }),
            (d, s) => d.or(s),
        }
    }

    fn play(&mut self, id: u64, episode: u32) -> Task<Message> {
        // In a party, the host's episode waits for everyone to have it.
        if self.app.party_play(id, episode) {
            return Task::none();
        }
        self.play_now(id, episode)
    }

    fn play_now(&mut self, id: u64, episode: u32) -> Task<Message> {
        if episode == TRAILER {
            return self.play_trailer_file(id);
        }
        if self.app.played_aside(id) {
            self.save_progress();
            return match self.app.aside_file(id, episode) {
                Some(path) => self.play_file(id, episode, path),
                None => Task::none(),
            };
        }
        if self.app.on_servers(id) {
            // Its offline copy, if there's one; else Jellyfin's stream.
            return match self.app.offline_copy(id, episode).cloned() {
                Some(path) => {
                    self.save_progress();
                    self.play_file(id, episode, path)
                }
                None => {
                    self.save_progress();
                    match self.app.play_others(id, episode) {
                        Some(path) => self.play_file(id, episode, path),
                        None => self.play_from_jellyfin(id, episode),
                    }
                }
            };
        }
        self.save_progress();
        let busy = self.app.busy_files();
        let own =
            (self.app.library.find(id)).and_then(|s| episode_files(s, &busy).remove(&episode));
        // (Not in this library, but the other has it here: that plays.)
        if let Some(path) = own.or_else(|| self.app.play_others(id, episode)) {
            return self.play_file(id, episode, path);
        }
        // (Streamed from its page: into the library to keep its progress.)
        if self.app.playable_task(id, episode).is_some() {
            self.app.add_to_library_to_watch(id);
        }
        if self.app.library.find(id).is_none() {
            return Task::none();
        }
        self.stream_episode(id, episode)
    }

    /// An episode not on disk: streamed from the direct-download sites.
    fn stream_episode(&mut self, id: u64, episode: u32) -> Task<Message> {
        let Some(task) = self.app.playable_task(id, episode) else {
            self.app
                .set_error(format!("Episode {episode} isn't in the library"));
            return Task::none();
        };
        self.app
            .set_info(format!("Finding episode {episode} to stream…"));
        Task::perform(task, move |result| Message::DirectStream {
            id,
            episode,
            result,
        })
    }

    /// Android: a streamed episode opens in a player app.
    #[cfg(target_os = "android")]
    fn open_direct_stream(
        &mut self,
        id: u64,
        episode: u32,
        p: crate::ddl::Playable,
    ) -> Task<Message> {
        // (One that plays only in its site's own player: its page there.)
        let opened = match (p.site.embedded(), &p.page) {
            (true, Some(page)) => crate::android::view(page, None),
            _ => crate::android::view(&p.url, Some("video/*")),
        };
        self.watched_elsewhere(id, episode, opened);
        Task::none()
    }

    /// An episode from the direct-download sites: its stream (the best
    /// video, the original audio) with its subtitle files.
    #[cfg(not(target_os = "android"))]
    fn open_direct_stream(
        &mut self,
        id: u64,
        episode: u32,
        p: crate::ddl::Playable,
    ) -> Task<Message> {
        if p.site.embedded() {
            return self.open_web_player(id, episode, p);
        }
        let Some(series) = self.app.library.find(id) else {
            return Task::none();
        };
        let prefs = self.app.prefs_for(series);
        let mut info = stream_tracks(&p.audio);
        crate::sidecar::add_tracks(&mut info, &p.subs);
        let described = crate::gst_video::describe_info(&info, Some(&prefs));
        let key = PathBuf::from(format!("stream/{id}/{episode}"));
        let files = p.subs.clone();
        let subs = async move {
            tokio::task::spawn_blocking(move || {
                let mut subs: Option<crate::mkv::TextSubtitles> = None;
                for (i, (_, file)) in files.iter().enumerate() {
                    match crate::sidecar::read_ass(file) {
                        Ok(track) => {
                            subs.get_or_insert_with(Default::default)
                                .tracks
                                .insert(crate::sidecar::FIRST_NUMBER + i as u64, track);
                        }
                        Err(e) => tracing::warn!("{}: {e:#}", file.display()),
                    }
                }
                subs
            })
            .await
            .ok()
            .flatten()
        };
        self.app.set_info(p.note());
        self.start_player(id, episode, &p.url, key, described, subs)
    }

    /// An episode from a site that plays it only in its own player
    /// (YouTube's): that player in a window of its own, from where you
    /// left it; the app's player (and any such window) closes first.
    #[cfg(not(target_os = "android"))]
    fn open_web_player(&mut self, id: u64, episode: u32, p: crate::ddl::Playable) -> Task<Message> {
        let Some(series) = self.app.library.find(id) else {
            return Task::none();
        };
        let start = series
            .watched
            .get(&episode)
            .and_then(Watch::resume_at)
            .unwrap_or(0.0);
        let title = format!("{} – Episode {episode}", series.title());
        let closing = if self.player.is_some() {
            self.player_message(player::Msg::Back)
        } else {
            Task::none()
        };
        self.close_web_player();
        let opened = crate::web_sign_in::window_program()
            .ok_or_else(|| {
                "Ichioshi's web window (ichioshi-web) is missing from the app's folder".to_owned()
            })
            .and_then(|program| {
                web_player::WebPlayer::open(&program, &p.url, &title, start, id, Some(episode))
            });
        match opened {
            Ok(w) => {
                self.web_player = Some(w);
                let mut note = p.note();
                if start > 0.0 {
                    note.push_str(&format!(", from {}", player::clock(start)));
                }
                self.app.set_info(note);
            }
            Err(e) => match &p.page {
                // (No window of its own: YouTube's page, in your browser.)
                Some(page) => {
                    tracing::warn!("{e}");
                    self.app.ctx.open_url(page);
                    self.app
                        .set_info(format!("Episode {episode} is open on {}", p.site.name()));
                }
                None => self.app.set_error(format!("Couldn't play it: {e}")),
            },
        }
        closing
    }

    /// The window playing in its site's own player: how far it got, kept;
    /// its error said; links from it opened in your browser; gone once
    /// it's closed. At its end, the next episode (autoplay's on).
    #[cfg(not(target_os = "android"))]
    fn web_player_tick(&mut self) -> Task<Message> {
        let Some(w) = &mut self.web_player else {
            return Task::none();
        };
        let news = w.poll();
        let (id, episode) = (w.series, w.episode);
        // (A trailer's isn't kept.)
        if let (Some(episode), Some((position, duration, done))) = (episode, news.progress) {
            self.app.save_watch(id, episode, position, duration, done);
        }
        if let Some(e) = news.error {
            self.app.set_error(e);
        }
        for url in &news.open {
            self.app.ctx.open_url(url);
        }
        if news.closed {
            self.web_player = None;
        }
        if news.ended
            && self.app.settings.player.autoplay
            && let Some(episode) = episode
            && let Some(next) = self.neighbour_of(id, episode, true)
        {
            self.close_web_player();
            return self.play(id, next);
        }
        Task::none()
    }

    /// That window closed (how far it got kept first).
    #[cfg(not(target_os = "android"))]
    fn close_web_player(&mut self) {
        let Some(w) = self.web_player.take() else {
            return;
        };
        if let (Some(episode), Some((position, duration, done))) = (w.episode, w.last_progress()) {
            self.app
                .save_watch(w.series, episode, position, duration, done);
        }
    }

    /// An anime's trailer (AniList's), in the app's own player: got by
    /// yt-dlp (it comes with the app) first. In a party, it's the party's,
    /// and starts once everyone has it.
    fn play_trailer(&mut self, id: u64) -> Task<Message> {
        if self.app.trailer(id).is_none() {
            self.app
                .set_error("Neither AniList nor MyAnimeList has a trailer for this");
            return Task::none();
        }
        if !crate::app::trailer_ui::in_app() {
            return self.youtube_trailer(id, None);
        }
        // Being got already: it plays once it's here.
        if self.app.trailer_fetching(id).is_some() {
            self.app.fetch_trailer(id, true);
            return Task::none();
        }
        self.play(id, TRAILER)
    }

    /// The trailer the party (or you) chose, in the app's player: its file,
    /// if it's here; else it's got, and plays once it's here.
    fn play_trailer_file(&mut self, id: u64) -> Task<Message> {
        if !crate::app::trailer_ui::in_app() {
            return self.youtube_trailer(id, None);
        }
        let Some(path) = self.app.open_trailer_file(id) else {
            self.app.fetch_trailer(id, true);
            return Task::none();
        };
        self.play_trailer_at(id, path)
    }

    #[cfg(target_os = "android")]
    fn play_trailer_at(&mut self, id: u64, _path: PathBuf) -> Task<Message> {
        self.youtube_trailer(id, None)
    }

    /// A trailer's file: its picture and its sound.
    #[cfg(not(target_os = "android"))]
    fn play_trailer_at(&mut self, id: u64, path: PathBuf) -> Task<Message> {
        self.save_progress();
        let uri = match crate::gst_video::file_uri(&path) {
            Ok(u) => u,
            Err(e) => {
                self.app.set_error(format!("Couldn't play it: {e:#}"));
                return Task::none();
            }
        };
        let described = crate::gst_video::describe_info(&stream_tracks("und"), None);
        self.start_player(id, TRAILER, &uri, path, described, async { None })
    }

    /// A trailer on its own site: a YouTube video in YouTube's own player
    /// (as an episode from YouTube's channels plays), one on another site
    /// on its page there, in your browser. `why`: yt-dlp couldn't get it.
    fn youtube_trailer(&mut self, id: u64, why: Option<String>) -> Task<Message> {
        let title = self.app.trailer_title(id);
        let Some(trailer) = self.app.trailer_to_get(id) else {
            if let Some(why) = why {
                self.app
                    .set_error(format!("Couldn't load the trailer: {why}"));
            }
            return Task::none();
        };
        let title = format!("{title} – {}", trailer.label());
        match trailer.youtube() {
            Some(video) => self.open_trailer(video, &title, trailer.page(), why),
            None => {
                self.app.ctx.open_url(&trailer.page());
                match why {
                    Some(why) => self.app.set_error(format!(
                        "Couldn't load the trailer ({why}), so it's open on {} instead",
                        trailer.site_name()
                    )),
                    None => self
                        .app
                        .set_info(format!("The trailer is open on {}", trailer.site_name())),
                }
                Task::none()
            }
        }
    }

    /// Android: YouTube's app (or the browser) plays it.
    #[cfg(target_os = "android")]
    fn open_trailer(
        &mut self,
        _video: &str,
        _title: &str,
        page: String,
        _why: Option<String>,
    ) -> Task<Message> {
        if let Err(e) = crate::android::view(&page, None) {
            self.app
                .set_error(format!("Couldn't open the trailer: {e}"));
        }
        Task::none()
    }

    /// YouTube's player's page for it, served here, then its window.
    #[cfg(not(target_os = "android"))]
    fn open_trailer(
        &mut self,
        video: &str,
        title: &str,
        page: String,
        why: Option<String>,
    ) -> Task<Message> {
        self.app.set_info("Opening the trailer…");
        let title = title.to_owned();
        Task::perform(self.app.youtube_player_task(video, &title), move |result| {
            Message::Trailer {
                title,
                page,
                result,
                why,
            }
        })
    }

    /// A trailer in YouTube's own player, in a window of its own (any
    /// such window closes first; the app's player waits, paused). With no
    /// window, YouTube's page in your browser.
    #[cfg(not(target_os = "android"))]
    fn open_trailer_window(
        &mut self,
        title: &str,
        page: &str,
        served: Result<String, String>,
        why: Option<String>,
    ) -> Task<Message> {
        if let Some(p) = &mut self.player
            && !p.paused()
        {
            p.update(player::Msg::TogglePause);
            self.save_progress();
        }
        self.close_web_player();
        let opened = served.and_then(|url| {
            let program = crate::web_sign_in::window_program().ok_or_else(|| {
                "Ichioshi's web window (ichioshi-web) is missing from the app's folder".to_owned()
            })?;
            web_player::WebPlayer::open(&program, &url, title, 0.0, 0, None)
        });
        let place = match opened {
            Ok(w) => {
                self.web_player = Some(w);
                "is playing in YouTube's player"
            }
            Err(e) => {
                tracing::warn!("trailer: {e}");
                self.app.ctx.open_url(page);
                "is open on YouTube"
            }
        };
        match why {
            Some(why) => self.app.set_error(format!(
                "Couldn't load the trailer ({why}), so it {place} instead"
            )),
            None => self.app.set_info(format!("The trailer {place}")),
        }
        Task::none()
    }

    /// Android: an episode's file opens in a player app.
    #[cfg(target_os = "android")]
    fn play_file(&mut self, id: u64, episode: u32, path: PathBuf) -> Task<Message> {
        let opened = crate::android::play_file(&path);
        self.watched_elsewhere(id, episode, opened);
        Task::none()
    }

    /// Android: Jellyfin's stream opens in a player app.
    #[cfg(target_os = "android")]
    fn open_stream(
        &mut self,
        id: u64,
        episode: u32,
        p: crate::servers::jellyfin::Playable,
    ) -> Task<Message> {
        if let Some(j) = self.app.jellyfin() {
            let opened = crate::android::view(&j.stream_url(&p), Some("video/*"));
            self.watched_elsewhere(id, episode, opened);
        }
        Task::none()
    }

    /// A video opened in the phone's player app (or not).
    #[cfg(target_os = "android")]
    fn watched_elsewhere(&mut self, id: u64, episode: u32, opened: Result<(), String>) {
        match opened {
            Ok(()) => self
                .app
                .set_info(format!("Episode {episode} is open in your player app")),
            Err(e) => self.app.set_error(format!(
                "Couldn't open it: {e}. Install a player app such as VLC or mpv."
            )),
        }
        let _ = id;
    }

    /// Play an episode's file on this computer.
    #[cfg(not(target_os = "android"))]
    fn play_file(&mut self, id: u64, episode: u32, path: PathBuf) -> Task<Message> {
        let Some(series) = self.app.played_series(id) else {
            return Task::none();
        };
        // Your languages choose the audio and subtitles (the series' own,
        // else the library's), as they do for remuxes.
        let prefs = self.app.prefs_for(series);
        // Subtitle files beside it (streamed episodes' "<name>.en.ass") are
        // more of its tracks.
        let sidecars = crate::sidecar::find(&path);
        let mut info = crate::mkv::probe(&path).unwrap_or_default();
        crate::sidecar::add_tracks(&mut info, &sidecars);
        let described = crate::gst_video::describe_info(&info, Some(&prefs));
        let uri = match crate::gst_video::file_uri(&path) {
            Ok(u) => u,
            Err(e) => {
                self.app.set_error(format!("Couldn't play it: {e:#}"));
                return Task::none();
            }
        };
        // The subtitles and fonts, read off the UI thread.
        let read = path.clone();
        let subs = async move {
            tokio::task::spawn_blocking(move || {
                let mut subs = crate::mkv::text_subtitles(&read).ok();
                for (i, (_, file)) in sidecars.iter().enumerate() {
                    match crate::sidecar::read_ass(file) {
                        Ok(track) => {
                            subs.get_or_insert_with(Default::default)
                                .tracks
                                .insert(crate::sidecar::FIRST_NUMBER + i as u64, track);
                        }
                        Err(e) => tracing::warn!("{}: {e:#}", file.display()),
                    }
                }
                subs
            })
            .await
            .ok()
            .flatten()
        };
        self.start_player(id, episode, &uri, path, described, subs)
    }

    /// Ask Jellyfin what's in the episode's file; it plays once that's in.
    fn play_from_jellyfin(&mut self, id: u64, episode: u32) -> Task<Message> {
        self.save_progress();
        let Some(j) = self.app.jellyfin() else {
            self.app
                .set_error("Sign in to Jellyfin in Settings to watch from your servers");
            return Task::none();
        };
        let item = self
            .app
            .library
            .find(id)
            .and_then(|s| s.remote.as_ref()?.episodes.get(&episode)?.jellyfin.clone());
        let Some(item) = item else {
            self.app.set_error(format!(
                "Jellyfin doesn't have episode {episode} yet. It'll appear after Jellyfin's next \
                 library scan"
            ));
            return Task::none();
        };
        self.app.set_info("Opening from Jellyfin…");
        Task::perform(
            async move {
                j.playable(&item)
                    .await
                    .map(Box::new)
                    .map_err(|e| format!("{e:#}"))
            },
            move |result| Message::Stream {
                id,
                episode,
                result,
            },
        )
    }

    /// Jellyfin said what's in the file: stream it.
    #[cfg(not(target_os = "android"))]
    fn open_stream(
        &mut self,
        id: u64,
        episode: u32,
        p: crate::servers::jellyfin::Playable,
    ) -> Task<Message> {
        let (Some(j), Some(series)) = (self.app.jellyfin(), self.app.library.find(id)) else {
            return Task::none();
        };
        let prefs = self.app.prefs_for(series);
        let described = crate::gst_video::describe_info(
            &crate::servers::jellyfin::track_info(&p),
            Some(&prefs),
        );
        let uri = j.stream_url(&p);
        let key = PathBuf::from(format!("jellyfin/{}", p.item));
        let subs = async move { Some(j.text_subtitles(&p).await) };
        self.start_player(id, episode, &uri, key, described, subs)
    }

    /// Play `uri` (named `key`): episode `episode` of series `id`, from
    /// where it was left; its text subtitles and fonts arrive from `subs`.
    #[cfg(not(target_os = "android"))]
    fn start_player(
        &mut self,
        id: u64,
        episode: u32,
        uri: &str,
        key: PathBuf,
        described: crate::gst_video::Described,
        subs: impl std::future::Future<Output = Option<crate::mkv::TextSubtitles>> + Send + 'static,
    ) -> Task<Message> {
        // (A trailer's anime needn't be in the library.)
        let trailer = episode == TRAILER;
        let series = self.app.played_series(id);
        if series.is_none() && !trailer {
            return Task::none();
        }
        let party = self.party_start.take();
        let start = match party {
            Some((Some(at), _, _)) => Some(at),
            _ => series
                .and_then(|s| s.watched.get(&episode))
                .and_then(Watch::resume_at),
        };
        let speed = party.and_then(|(_, _, s)| s).unwrap_or(self.speed);
        let title = match &self.app.page {
            Page::Anime(ap) if ap.anime.anilist_id == id => ap.anime.title.clone(),
            _ => series
                .map(|s| s.title().to_owned())
                .or_else(|| self.app.trailer(id).map(|(_, t)| t))
                .or_else(|| {
                    let e = self.app.party_episode()?;
                    (e.series == id).then(|| e.title.clone())
                })
                .unwrap_or_default(),
        };
        // (A trailer's: its name, "PV 2".)
        let name = if trailer {
            self.app.trailer_to_get(id).and_then(|t| t.name)
        } else {
            self.app
                .details(id)
                .and_then(|d| d.episode(episode))
                .and_then(|e| e.title.clone())
                .filter(|t| !t.starts_with("Episode "))
        };
        let volume = self
            .player
            .as_ref()
            .map_or(self.app.settings.player.volume, |p| p.volume);
        // The old one stops before the new one starts.
        self.player = None;
        #[cfg(not(target_os = "android"))]
        self.close_web_player();
        let opened = player::Player::open(
            uri,
            &key,
            described,
            start,
            (id, episode),
            title,
            name,
            volume,
        );
        match opened {
            Ok(mut p) => {
                p.set_speed(speed);
                // Its chapters don't say where the opening and ending are:
                // AniSkip's marks might (not a trailer's).
                if !trailer
                    && !p.chapters.iter().any(|c| {
                        matches!(
                            c.part,
                            crate::player::Part::Opening | crate::player::Part::Ending
                        )
                    })
                {
                    self.app.want_skip_marks(id, episode);
                }
                let note = p.note.take();
                self.player = Some(p);
                self.size_player();
                let resuming = start.map(|at| format!("Resuming at {}", player::clock(at)));
                match (resuming, note) {
                    (Some(r), Some(n)) => self.app.set_info(format!("{r} · {n}")),
                    (r, n) => {
                        if let Some(text) = r.or(n) {
                            self.app.set_info(text);
                        }
                    }
                }
                Task::perform(
                    async move { (key, subs.await.map(Arc::new)) },
                    |(key, subs)| Message::Player(player::Msg::SubsLoaded(key, subs)),
                )
            }
            Err(e) => {
                self.app.set_error(format!("Couldn't play it: {e:#}"));
                Task::none()
            }
        }
    }

    fn player_message(&mut self, msg: player::Msg) -> Task<Message> {
        use player::Msg;
        // Following the host's player: pausing asks the host, and moving
        // around is the host's.
        if self.app.party_locked() {
            let panel = self.player.as_ref().is_some_and(|p| p.panel.is_some());
            match msg {
                Msg::TogglePause | Msg::Surface if !(panel && matches!(msg, Msg::Surface)) => {
                    let paused = self.player.as_ref().is_none_or(|p| p.paused());
                    let ask = if paused {
                        crate::party::Ask::Play
                    } else {
                        crate::party::Ask::Pause
                    };
                    self.app
                        .perform(Action::Party(crate::app::party_ui::PartyAction::Ask(ask)));
                    return Task::none();
                }
                Msg::Seek(_)
                | Msg::SeekDone
                | Msg::SeekBy(_)
                | Msg::SkipPart
                | Msg::Next
                | Msg::Prev => {
                    self.app.set_info("The host controls playback");
                    return Task::none();
                }
                Msg::Speed(_) => {
                    self.app.set_info("The host controls the speed");
                    return Task::none();
                }
                Msg::Ended => {
                    if let Some(p) = &mut self.player {
                        p.update(Msg::Ended);
                    }
                    self.save_progress();
                    return Task::none();
                }
                _ => {}
            }
        }
        match msg {
            Msg::Back => self.close_player(),
            // (From the picture-in-picture window: back to the app's.)
            Msg::Fullscreen if self.pip.is_some() => self.leave_pip(),
            Msg::Fullscreen => {
                self.fullscreen = !self.fullscreen;
                self.set_fullscreen(self.fullscreen)
            }
            Msg::Pip if self.pip.is_some() => self.leave_pip(),
            Msg::Pip => self.enter_pip(),
            Msg::Languages(prefs) => {
                // The series' own, if it has them; else everyone's (the
                // library's default tracks follow, as remuxes do).
                let id = self.player.as_ref().map(|p| p.series);
                let own = id
                    .and_then(|id| self.app.played_series(id))
                    .is_some_and(|s| s.prefs.is_some());
                match id {
                    // (Played from the Storage page: kept in the library
                    // it's from.)
                    Some(id) if own && self.app.played_aside(id) => {
                        let prefs = Some(prefs.clone());
                        self.app.change_played(id, |s| s.prefs = prefs.clone());
                    }
                    Some(id) if own => self.app.perform(Action::SetSeriesPrefs {
                        id,
                        prefs: Some(prefs.clone()),
                    }),
                    _ => {
                        self.app.settings.prefs = prefs.clone();
                        self.app.recheck_defaults();
                        self.app.pages.last_stats = None;
                    }
                }
                if let Some(p) = &mut self.player {
                    p.use_languages(&prefs);
                }
                Task::none()
            }
            Msg::Setting(setting, on) => {
                let s = &mut self.app.settings.player;
                match setting {
                    player::Setting::SkipOpenings => s.skip_openings = on,
                    player::Setting::SkipEndings => s.skip_endings = on,
                    player::Setting::Autoplay => s.autoplay = on,
                }
                Task::none()
            }
            Msg::Next => self.play_next().unwrap_or_else(Task::none),
            Msg::Prev => match (
                self.neighbour(false),
                self.player.as_ref().map(|p| p.series),
            ) {
                (Some(ep), Some(id)) => self.play(id, ep),
                _ => Task::none(),
            },
            Msg::Ended => {
                // Once (the widget and the tick may both see it).
                match &mut self.player {
                    Some(p) if !p.ended => p.update(Msg::Ended),
                    _ => return Task::none(),
                }
                self.save_progress();
                if self.app.settings.player.autoplay
                    && let Some(task) = self.play_next()
                {
                    return task;
                }
                // Your party, with nothing more to watch: everyone's back
                // in its waiting room, to choose.
                if self.app.party_hosting() && self.next_label().is_none() {
                    return self.back_to_party();
                }
                Task::none()
            }
            Msg::Speed(speed) => {
                self.speed = speed;
                if let Some(p) = &mut self.player {
                    p.update(Msg::Speed(speed));
                }
                self.app
                    .set_info(format!("Speed {}", player::speed_label(speed)));
                Task::none()
            }
            Msg::SubDelay(d) => {
                if let Some(p) = &mut self.player {
                    p.update(Msg::SubDelay(d));
                    let ms = p.sub_delay_ms;
                    self.app.set_info(format!(
                        "Subtitle delay {}{:.1} s",
                        if ms > 0 { "+" } else { "" },
                        ms as f64 / 1000.0
                    ));
                }
                Task::none()
            }
            other => {
                let pause_change = matches!(other, Msg::TogglePause);
                if let Some(p) = &mut self.player {
                    p.update(other);
                }
                if pause_change {
                    self.save_progress();
                }
                Task::none()
            }
        }
    }

    /// Do what the watch party says with the player.
    fn party_command(&mut self, cmd: crate::app::party_ui::PlayerCmd) -> Task<Message> {
        use crate::app::party_ui::PlayerCmd;
        match cmd {
            PlayerCmd::Open {
                series,
                episode,
                at,
                playing,
                speed,
            } => {
                self.party_start = Some((at, playing, speed));
                let task = self.play_now(series, episode);
                self.party_start = None;
                if let Some(p) = &mut self.player
                    && !playing
                {
                    p.set_paused(true);
                }
                task
            }
            PlayerCmd::Seek(to) => {
                if let Some(p) = &mut self.player {
                    p.seek_to(to, true);
                }
                Task::none()
            }
            // The host's speed, for now (yours is kept for later).
            PlayerCmd::Speed(speed) => {
                if let Some(p) = &mut self.player {
                    p.set_speed(speed);
                }
                Task::none()
            }
            PlayerCmd::Pause | PlayerCmd::Play => {
                if let Some(p) = &mut self.player {
                    p.set_paused(cmd == PlayerCmd::Pause);
                }
                Task::none()
            }
            PlayerCmd::Close => self.back_to_party(),
        }
    }

    fn key(&mut self, key: Key, modifiers: keyboard::Modifiers) -> Task<Message> {
        if modifiers.control() || modifiers.alt() {
            return Task::none();
        }
        // Reading a novel: its keys.
        if self.player.is_none() && self.app.reader.novel.is_some() {
            if key == Key::Named(Named::BrowserBack) {
                self.app
                    .perform(Action::Reader(crate::app::reader_ui::ReaderAction::Close));
                return Task::none();
            }
            if let Some(task) = self.novel_key(&key) {
                return task;
            }
        }
        // Reading a manga: its keys (Android's back closes it).
        if self.player.is_none() && self.app.reader.reading.is_some() {
            if key == Key::Named(Named::BrowserBack) {
                self.app
                    .perform(Action::Reader(crate::app::reader_ui::ReaderAction::Close));
                return Task::none();
            }
            if let Some(task) = self.reader_key(&key) {
                return task;
            }
        }
        // Android's back button (and back gesture).
        if key == Key::Named(Named::BrowserBack) && self.player.is_none() {
            return self.go_back();
        }
        // While the player's in its picture-in-picture window, the keys are
        // its there, and the app's in the main window.
        let pip_window = self.pip.as_ref().map(|p| p.id);
        let in_main = pip_window.is_some() && self.focused != pip_window;
        if self.player.is_none() || self.app.discussion.is_some() || in_main {
            if key == Key::Named(Named::Escape) {
                self.app.close_dialogs();
            }
            return Task::none();
        }
        use player::Msg;
        let volume = self.player.as_ref().map_or(100.0, |p| p.volume);
        let speed = self.player.as_ref().map_or(self.speed, |p| p.speed);
        let msg = match key.as_ref() {
            Key::Named(Named::Space) | Key::Character("k") => Msg::TogglePause,
            Key::Named(Named::ArrowRight) => Msg::SeekBy(5.0),
            Key::Named(Named::ArrowLeft) => Msg::SeekBy(-5.0),
            Key::Character("l") => Msg::SeekBy(player::SKIP),
            Key::Character("j") => Msg::SeekBy(-player::SKIP),
            Key::Named(Named::ArrowUp) => Msg::Volume(volume + 5.0),
            Key::Named(Named::ArrowDown) => Msg::Volume(volume - 5.0),
            Key::Character("m") => Msg::Mute,
            Key::Character("f") => Msg::Fullscreen,
            Key::Character("i") => Msg::Pip,
            // The watch party's chat, to type in it right away.
            Key::Character("c") if self.app.party_has_room() => {
                self.show_chat(!self.chat_open);
                return match self.chat_open {
                    true => iced::widget::operation::focus(party::TYPED),
                    false => Task::none(),
                };
            }
            Key::Character("s") => Msg::SkipPart,
            Key::Character("n") => Msg::Next,
            Key::Character("p") => Msg::Prev,
            Key::Character("z") => Msg::SubDelay(-100),
            Key::Character("x") => Msg::SubDelay(100),
            // Slower and faster (mpv's keys, and YouTube's).
            Key::Character("[" | "<") => Msg::Speed(player::speed_step(speed, false)),
            Key::Character("]" | ">") => Msg::Speed(player::speed_step(speed, true)),
            Key::Named(Named::Backspace) => Msg::Speed(1.0),
            Key::Named(Named::Escape) if self.fullscreen => Msg::Fullscreen,
            Key::Named(Named::Escape) => Msg::Back,
            _ => return Task::none(),
        };
        self.player_message(msg)
    }

    fn subscription(&self) -> Subscription<Message> {
        let controllers = if self.app.settings.controller.mode == crate::controller::Mode::Off {
            Subscription::none()
        } else {
            pad::subscription()
        };
        Subscription::batch([
            controllers,
            Subscription::run_with(Wakeups(self.wake.clone()), wakeups),
            iced::time::every(Duration::from_millis(250)).map(|_| Message::Tick),
            iced::window::resize_events().map(|(id, size)| Message::Resized(id, size)),
            iced::event::listen_with(|event, _, id| match event {
                iced::Event::Window(iced::window::Event::Focused) => Some(Message::Focused(id)),
                iced::Event::Window(iced::window::Event::Unfocused) => Some(Message::Unfocused(id)),
                _ => None,
            }),
            iced::window::close_requests().map(Message::Close),
            keyboard::listen().filter_map(key_message),
        ])
    }

    // ── Drawing ───────────────────────────────────────────────────────

    /// The main window: what's on it, with the controller's focus (and
    /// the mouse watched, to give the usual UI back).
    fn view(&self) -> Element<'_, Message> {
        look::set(self.app.settings.theme);
        look::set_beside_sidebar(!self.controller_ui());
        style::set_height(self.window.height);
        nav::root(self.screen(), self.pointer_watch())
    }

    fn screen(&self) -> Element<'_, Message> {
        // A novel's volume, over everything.
        if let Some(r) = &self.app.reader.novel
            && self.player.is_none()
        {
            return self.with_note(self.with_reader_hints(self.novel_view(r)));
        }
        // A manga's chapter, over everything.
        if let Some(r) = &self.app.reader.reading
            && self.player.is_none()
        {
            return self.with_note(self.with_reader_hints(self.reader_view(r)));
        }
        // (The player in its picture-in-picture window: the app's pages here.)
        if let Some(p) = &self.player
            && self.pip.is_none()
        {
            let own = self
                .app
                .library
                .find(p.series)
                .and_then(|s| s.prefs.as_ref());
            let room = self.app.party_has_room();
            let view = p.view(
                (self.next_label(), self.neighbour(false)),
                self.fullscreen,
                &self.app.settings.player,
                (own.unwrap_or(&self.app.settings.prefs), own.is_some()),
                self.app.party_locked(),
                room.then(|| player_view::Chat {
                    open: self.chat_open,
                    unread: self.app.party_unread(),
                }),
            );
            let view = match self.player_hints() {
                Some(hints) => stack![view, hints].into(),
                None => view,
            };
            // The party's chat beside it (a phone's: under it).
            let chat = (room && self.chat_open)
                .then(|| self.chat_panel(Some(edit(|g| g.show_chat(false)))));
            let view = match (chat, style::compact()) {
                (None, _) => view,
                (Some(chat), true) => iced::widget::column![view, chat].into(),
                (Some(chat), false) => row![view, chat].into(),
            };
            let view = self.chooser(view);
            return self.with_note(match &self.app.discussion {
                Some(d) => self.discussion(view, d),
                None => stack![view].into(),
            });
        }
        let page: Element<'_, Message> = match &self.app.page {
            Page::Anime(ap) => self.series_page(ap),
            Page::Manga(mp) => self.manga_page(mp),
            Page::Vn(p) => self.vn_page(p),
            Page::Home => self.library_page(),
            Page::Results => self.search_page(),
            Page::Files(fp) => self.files_page(fp),
            Page::Downloads => self.downloads_page(),
            Page::Settings => self.settings_page(),
            Page::Remux(rp) => self.remux_page(rp),
            Page::Playlist(pp) => self.playlist_page(pp),
            Page::Storage(sp) => self.storage_page(sp),
            Page::Discover => self.discover_page(),
            Page::Calendar => self.calendar_page(),
            Page::Party => self.party_page(),
        };
        // (The controller UI's: over the page, between its bars.)
        if self.controller_ui() && !style::compact() {
            let page = match backdrop::crown() {
                0.0 => page,
                crown => container(page)
                    .padding(iced::Padding::ZERO.top(crown))
                    .into(),
            };
            let page = self.chooser(self.dialogs(page));
            return self.with_note(self.controller_frame(page));
        }
        let body: Element<'_, Message> = if style::compact() {
            self.phone_frame(page)
        } else if !look::studio() {
            let page = container(page)
                .width(Fill)
                .height(Fill)
                .padding(iced::Padding::ZERO.top(backdrop::crown()));
            self.on_backdrop(row![self.sidebar(), page].into())
        } else {
            let page = container(page)
                .width(Fill)
                .height(Fill)
                .style(|_| fill(bg()));
            row![self.sidebar(), page].into()
        };
        let page = self.chooser(self.dialogs(body));
        self.with_note(page)
    }

    /// A theme's page over what's behind it (and under what's over it).
    fn on_backdrop<'a>(&'a self, body: Element<'a, Message>) -> Element<'a, Message> {
        // (What moves in it does while the window's in use.)
        let motion = self.focused.is_some() && self.focused == self.main_window;
        let behind = backdrop::Backdrop {
            lit: self.lit(),
            motion,
        };
        let mut all = stack![behind, body];
        if look::now() == look::Look::Vhs {
            all = all.push(backdrop::Film { motion });
        }
        all.into()
    }

    /// The picture a theme's lit by (Glass's panels, Quest's sky): the
    /// page's series', else the one you're likeliest to watch next.
    fn lit(&self) -> Option<backdrop::Lit> {
        if !matches!(look::now(), look::Look::Glass | look::Look::Quest) {
            return None;
        }
        let a = &self.app;
        let art = |d: Option<&crate::library::Details>| {
            d.and_then(|d| d.banner.as_deref().or(d.cover.as_deref()))
                .map(str::to_owned)
        };
        let url = match &a.page {
            Page::Anime(ap) => art(a.details(ap.anime.anilist_id)),
            Page::Manga(mp) => mp.media.banner.clone().or_else(|| mp.media.cover.clone()),
            Page::Vn(p) if p.vn.cover_safe() => p.vn.cover.clone(),
            _ => {
                let watching = |s: &&crate::library::Series| {
                    a.tracking
                        .shown(s.anilist_id)
                        .is_some_and(|e| e.status == crate::tracking::Status::Watching)
                };
                let newest = |list: Vec<&crate::library::Series>| {
                    (list.into_iter())
                        .filter(|s| !s.is_adult())
                        .max_by(|x, y| x.added.cmp(&y.added))
                        .and_then(|s| art(s.details.as_ref()).or_else(|| s.cover.clone()))
                };
                newest(a.library.series.iter().filter(watching).collect())
                    .or_else(|| newest(a.library.series.iter().collect()))
            }
        };
        self.images.lit(url.as_deref())
    }

    /// A reader with what the controller's buttons do there.
    fn with_reader_hints<'a>(&'a self, view: Element<'a, Message>) -> Element<'a, Message> {
        let view = self.chooser(view);
        match self.reader_hints() {
            Some(hints) => stack![view, hints].into(),
            None => view,
        }
    }

    /// The page, with the app's note in the corner if there is one. (The
    /// page is in the same place in the tree of widgets with a note and
    /// without: what they hold, a controller's focus and how far lists are
    /// scrolled, would be lost as a note came or went.)
    fn with_note<'a>(&'a self, page: Element<'a, Message>) -> Element<'a, Message> {
        let Some(status) = &self.app.status else {
            return stack![page].into();
        };
        let color = if status.error { red() } else { green() };
        let toast = button(
            row![dot(color), text(status.text.clone()).size(13).color(ink())]
                .spacing(10)
                .align_y(Alignment::Center),
        )
        .padding([10, 14])
        .on_press(Message::DismissNote)
        .style(|_, _| button::Style {
            background: Some(fill_color(if studio() { surface2() } else { raised() })),
            text_color: ink(),
            border: iced::Border {
                color: line_color(),
                width: 1.0,
                radius: round(10.0).into(),
            },
            ..button::Style::default()
        });
        // A phone's: under the bar on top, clear of the tabs and of the
        // buttons at a sheet's foot.
        if style::compact() {
            return stack![
                page,
                container(toast.width(Fill))
                    .width(Fill)
                    .height(Fill)
                    .align_y(Alignment::Start)
                    .padding(iced::Padding {
                        top: 60.0 + self.top_clear,
                        right: 12.0,
                        bottom: 0.0,
                        left: 12.0,
                    })
            ]
            .into();
        }
        // (Over the controller UI's hints; clear of the party's chat, where
        // it's typed.)
        let bottom = if self.controller_ui() { 64.0 } else { 20.0 };
        let beside = match self.player.is_some() && self.pip.is_none() {
            true => self.chat_shown(),
            false => self.chat_shown() && self.chat_beside(),
        };
        stack![
            page,
            container(container(toast).max_width(560))
                .width(Fill)
                .height(Fill)
                .align_x(Alignment::End)
                .align_y(Alignment::End)
                .padding(iced::Padding {
                    top: 20.0,
                    right: if beside { 20.0 + party::CHAT } else { 20.0 },
                    bottom,
                    left: 20.0,
                })
        ]
        .into()
    }
}

/// Background work's wake-ups, as messages.
struct Wakeups(Arc<Notify>);

impl std::hash::Hash for Wakeups {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        "wakeups".hash(state);
    }
}

/// A stream's tracks as they're known before it plays: H.264 and AAC
/// (in `audio`'s language).
#[cfg(not(target_os = "android"))]
fn stream_tracks(audio: &str) -> crate::mkv::MkvInfo {
    use crate::mkv::{TrackInfo, TrackKind};
    let track = |number: u64, kind: TrackKind, codec: &str, language: &str| TrackInfo {
        number,
        uid: number,
        kind,
        codec_id: codec.into(),
        language: language.into(),
        name: String::new(),
        default: true,
        forced: false,
        hearing_impaired: false,
        commentary: false,
        channels: None,
    };
    crate::mkv::MkvInfo {
        title: None,
        tracks: vec![
            track(1, TrackKind::Video, "V_MPEG4/ISO/AVC", "und"),
            track(2, TrackKind::Audio, "A_AAC", audio),
        ],
        chapters: Vec::new(),
    }
}

fn wakeups(w: &Wakeups) -> impl iced::futures::Stream<Item = Message> + use<> {
    iced::futures::stream::unfold(w.0.clone(), |notify| async move {
        notify.notified().await;
        Some((Message::Wake, notify))
    })
}

fn key_message(event: keyboard::Event) -> Option<Message> {
    match event {
        keyboard::Event::KeyPressed { key, modifiers, .. } => Some(Message::Key(key, modifiers)),
        _ => None,
    }
}
