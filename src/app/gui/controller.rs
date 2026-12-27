//! The controller UI (a Steam Deck's, a gamepad's): up once a controller's
//! used, until the mouse is (or always, as Settings say). It's the app's
//! pages in a frame made for the couch: the kinds and the app's places
//! along the top, switched with the triggers and bumpers; what the buttons
//! do along the bottom, named as on the controller in hand (✕ on a
//! PlayStation's, B where an Xbox's A is on a Nintendo's); a bit bigger.
//!
//! On pages, the d-pad moves the focus and A presses what it's on
//! (gui/nav.rs); in the player and the readers, the buttons play, seek and
//! turn pages.

use std::sync::LazyLock;
use std::time::Instant;

use iced::widget::{Row, column, container, row, space, stack, svg};
use iced::{Alignment, Color, Element, Fill, Length, Task, Vector};

use super::nav::{self, Dir};
use super::pad::{Button, Input};
use super::style::*;
use super::{Gui, Message, act, edit, player};
use crate::app::novel_reader_ui::NovelAction;
use crate::app::reader_ui::ReaderAction;
use crate::app::vn_ui::VnAction;
use crate::app::{Action, Page};
use crate::controller::{Family, Mode};
use crate::media::MediaKind;

/// The controller UI's state.
pub(super) struct Pad {
    /// A controller was used last (the UI's up, unless it's set to always
    /// or never be).
    pub on: bool,
    /// The kind of controller used last.
    pub family: Family,
    /// What the focus is on, as last said.
    pub focus: Option<nav::Focus>,
    /// Where that was last seen (in the window).
    pub at: Option<iced::Rectangle>,
    /// A dropdown's options, being picked from.
    pub choosing: Option<nav::Choices>,
    /// The page, and what's over it, as the focus last found them.
    pub page: Option<String>,
    pub over: Option<String>,
    /// One of the app's windows has the keyboard (a controller's input
    /// counts then only: not while a game has it).
    pub window_active: bool,
    /// The size drawn at now (1: the usual).
    pub scale: f32,
    pub last_input: Option<Instant>,
}

impl Pad {
    pub(super) fn new() -> Self {
        Self {
            // (Started from Steam's controller UI: up from the start.)
            on: crate::controller::from_steam_gamepad_ui(),
            family: if crate::controller::on_steam_deck() {
                Family::SteamDeck
            } else {
                Family::Xbox
            },
            focus: None,
            at: None,
            choosing: None,
            page: None,
            over: None,
            window_active: true,
            scale: 1.0,
            last_input: None,
        }
    }
}

/// How far a d-pad press scrolls a reader's text (points).
const READ_STEP: f32 = 160.0;

impl Gui {
    /// Whether the controller UI is up.
    pub(super) fn controller_ui(&self) -> bool {
        match self.app.settings.controller.mode {
            Mode::Off => false,
            Mode::Always => true,
            Mode::Auto => self.pad.on,
        }
    }

    /// The buttons' names: the controller's own, or as Settings say.
    pub(super) fn family(&self) -> Family {
        self.app
            .settings
            .controller
            .labels
            .unwrap_or(self.pad.family)
    }

    /// How big the main window's drawn (the controller UI's a bit bigger).
    pub(super) fn ui_scale(&self) -> f32 {
        if self.controller_ui() {
            self.app.settings.controller.size.clamp(50, 300) as f32 / 100.0
        } else {
            1.0
        }
    }

    /// The window's scale for iced: the main window's, as drawn now.
    pub(super) fn scale_factor(&self, id: iced::window::Id) -> f32 {
        if self.main_window == Some(id) {
            self.pad.scale
        } else {
            1.0
        }
    }

    /// The main window drawn at its new size, if that's changed: its size
    /// in points changes with it (iced says nothing of it).
    pub(super) fn rescale(&mut self) {
        let want = self.ui_scale();
        if (want - self.pad.scale).abs() < 1e-3 {
            return;
        }
        let ratio = self.pad.scale / want;
        self.window = iced::Size::new(self.window.width * ratio, self.window.height * ratio);
        super::style::set_width(self.window.width);
        self.pad.scale = want;
        self.size_player();
    }

    /// After every message: the size; and the focus put on a new page (or
    /// a dialog) as it comes, where it starts.
    pub(super) fn controller_duties(&mut self) -> Task<Message> {
        self.rescale();
        nav::set_shown(self.controller_ui());
        if !self.controller_ui() {
            self.pad.page = None;
            self.pad.over = None;
            return Task::none();
        }
        if !self.navigating() {
            return Task::none();
        }
        let (page, over) = self.nav_keys();
        if self.pad.page.as_ref() != Some(&page) {
            self.pad.page = Some(page);
            self.pad.over = Some(over);
            self.pad.focus = None;
            self.pad.at = None;
            return nav::begin();
        }
        if self.pad.over.as_ref() != Some(&over) {
            self.pad.over = Some(over);
            self.pad.focus = None;
            self.pad.at = None;
            return nav::settle();
        }
        // (Nothing to focus yet, a page still loading: again as it comes.)
        if self.pad.focus.is_none() {
            return nav::settle();
        }
        Task::none()
    }

    /// Now and then: what the focus is on may have gone from the page (a
    /// Download button, once pressed). It stays near where that was.
    pub(super) fn hold_focus(&self) -> Task<Message> {
        if self.controller_ui() && self.navigating() && self.pad.focus.is_some() {
            nav::hold(self.pad.at)
        } else {
            Task::none()
        }
    }

    /// Whether the focus is what the controller moves (not the player's
    /// or a manga's own buttons).
    fn navigating(&self) -> bool {
        if let Some(p) = &self.player
            && self.pip.is_none()
        {
            return p.panel.is_some() || self.app.discussion.is_some();
        }
        if let Some(r) = &self.app.reader.novel {
            return r.contents;
        }
        self.app.reader.reading.is_none()
    }

    /// What's on screen: the page (a new one: the focus starts afresh), and
    /// what's over it (opened or closed: the focus goes there, or back).
    fn nav_keys(&self) -> (String, String) {
        let a = &self.app;
        let id = match &a.page {
            Page::Anime(p) => p.anime.anilist_id,
            Page::Manga(p) => p.media.id,
            Page::Vn(p) => u64::from(p.vn.id),
            _ => 0,
        };
        let page = format!(
            "{:?} {id} {:?} {:?} {} {} {}",
            std::mem::discriminant(&a.page),
            a.kind(),
            self.settings_section,
            self.player.is_some() && self.pip.is_none(),
            a.reader.novel.is_some(),
            a.reader.reading.is_some(),
        );
        let over = format!(
            "{} {} {} {} {} {} {} {} {:?} {:?} {}",
            a.confirm_delete.is_some(),
            a.pages.languages.is_some(),
            a.pages.themes,
            a.usenet.dialog.is_some(),
            a.drive.browser.is_some(),
            a.discussion.is_some(),
            a.import.is_some(),
            self.pad.choosing.is_some(),
            self.player.as_ref().and_then(|p| p.panel),
            a.reader.novel.as_ref().map(|r| r.contents),
            self.release_open.is_some(),
        );
        (page, over)
    }

    // ── Input ─────────────────────────────────────────────────────────

    pub(super) fn pad_input(&mut self, input: Input) -> Task<Message> {
        if self.app.settings.controller.mode == Mode::Off {
            return Task::none();
        }
        if let Input::Family(f) = input {
            self.pad.family = f;
            return Task::none();
        }
        if !self.pad.window_active {
            return Task::none();
        }
        self.pad.last_input = Some(Instant::now());
        let was = self.controller_ui();
        self.pad.on = true;
        // The player and the readers act at once; pages first change to
        // the controller UI (that's what the press shows).
        if let Some(p) = &self.player
            && self.pip.is_none()
            && p.panel.is_none()
            && self.app.discussion.is_none()
        {
            return self.pad_player(input);
        }
        if self.app.reader.novel.as_ref().is_some_and(|r| !r.contents) {
            return self.pad_novel(input);
        }
        if self.app.reader.reading.is_some() && self.player.is_none() {
            return self.pad_manga(input);
        }
        if !was {
            return Task::none();
        }
        self.pad_pages(input)
    }

    /// On pages (and dialogs, lists, the player's panels): the focus.
    fn pad_pages(&mut self, input: Input) -> Task<Message> {
        // (The player's panels, a novel's contents: the pages under them
        // stay as they are.)
        let over = (self.player.is_some() && self.pip.is_none())
            || self.app.reader.novel.is_some()
            || self.app.reader.reading.is_some();
        match input {
            Input::Move(d) => nav::go(d, self.pad.at),
            Input::Scroll(x, y) => nav::scroll(Vector::new(x, y)),
            Input::Press(b) => match b {
                Button::South => nav::press(self.pad.at),
                Button::West => nav::also(),
                Button::East => self.pad_back(),
                Button::North | Button::L1 | Button::R1 | Button::L2 | Button::R2 if over => {
                    Task::none()
                }
                Button::Start if over => {
                    match &mut self.player {
                        Some(p) if self.pip.is_none() => {
                            p.update(player::Msg::Panel(player::Panel::Settings));
                        }
                        _ => {}
                    }
                    Task::none()
                }
                Button::North => {
                    self.app.cancel_listing();
                    self.app.page = Page::Results;
                    Task::none()
                }
                Button::L1 | Button::R1 => self.next_place(b == Button::R1),
                Button::L2 | Button::R2 => self.next_kind(b == Button::R2),
                Button::Start => {
                    self.app.cancel_listing();
                    self.app.page = Page::Settings;
                    Task::none()
                }
                Button::Select => {
                    self.fullscreen = !self.fullscreen;
                    self.set_fullscreen(self.fullscreen)
                }
                Button::L3 | Button::R3 => Task::none(),
            },
            Input::Family(_) => Task::none(),
        }
    }

    /// B: out of what's open (a list, a panel, a dialog), or back a page.
    fn pad_back(&mut self) -> Task<Message> {
        if self.pad.choosing.take().is_some() {
            return Task::none();
        }
        if let Some(p) = &mut self.player
            && self.pip.is_none()
            && self.app.discussion.is_none()
            && p.panel.is_some()
        {
            p.panel = None;
            return Task::none();
        }
        if let Some(r) = &self.app.reader.novel
            && r.contents
        {
            self.app
                .perform(Action::Reader(ReaderAction::Novel(NovelAction::Contents)));
            return self.novel_update();
        }
        if self.release_open.take().is_some() {
            return Task::none();
        }
        self.go_back()
    }

    /// LB and RB: the app's places, one way or the other.
    fn next_place(&mut self, forward: bool) -> Task<Message> {
        let places = self.places();
        if places.is_empty() {
            return Task::none();
        }
        let n = places.len() as i32;
        let to = match places.iter().position(|p| p.3) {
            Some(i) => (i as i32 + if forward { 1 } else { -1 }).rem_euclid(n),
            None if forward => 0,
            None => n - 1,
        };
        let go = places[to as usize].4.clone();
        self.update(go)
    }

    /// LT and RT: anime, manga, novels, visual novels.
    fn next_kind(&mut self, forward: bool) -> Task<Message> {
        let all = MediaKind::ALL;
        let i = all.iter().position(|k| *k == self.app.kind()).unwrap_or(0) as i32;
        let to = (i + if forward { 1 } else { -1 }).rem_euclid(all.len() as i32);
        self.act(Action::SetKind(all[to as usize]))
    }

    /// In the player: play, seek, skip, the volume; the panels.
    fn pad_player(&mut self, input: Input) -> Task<Message> {
        use player::Msg;
        let Some(p) = &mut self.player else {
            return Task::none();
        };
        // (Pressed, the controls come up, as the mouse brings them.)
        p.active = Instant::now();
        let (volume, ended) = (p.volume, p.ended);
        let next = self.neighbour(true);
        let msg = match input {
            Input::Move(Dir::Left) => Msg::SeekBy(-10.0),
            Input::Move(Dir::Right) => Msg::SeekBy(10.0),
            Input::Move(Dir::Up) => Msg::Volume(volume + 5.0),
            Input::Move(Dir::Down) => Msg::Volume(volume - 5.0),
            Input::Scroll(..) | Input::Family(_) => return Task::none(),
            Input::Press(b) => match b {
                Button::South if ended && next.is_some() => Msg::Next,
                Button::South => Msg::TogglePause,
                Button::East => Msg::Back,
                Button::West => Msg::Panel(player::Panel::Tracks),
                Button::North => self.skip_now().1,
                Button::L1 => Msg::Prev,
                Button::R1 => Msg::Next,
                Button::L2 => Msg::SeekBy(-player::SKIP),
                Button::R2 => Msg::SeekBy(player::SKIP),
                Button::Start => Msg::Panel(player::Panel::Settings),
                Button::Select => Msg::Fullscreen,
                Button::L3 | Button::R3 => Msg::Mute,
            },
        };
        self.player_message(msg)
    }

    /// Y in the player: past the opening or ending (or on to the next
    /// episode, at the last ending), as its button says; without chapters
    /// saying where they are, 85 seconds on.
    fn skip_now(&self) -> (&'static str, player::Msg) {
        use crate::player::Part;
        let fallback = ("Skip 85s", player::Msg::SeekBy(player::SKIP));
        let Some(p) = &self.player else {
            return fallback;
        };
        let named = p
            .chapters
            .iter()
            .any(|c| matches!(c.part, Part::Opening | Part::Ending));
        match p.current_part() {
            Some((_, chapter, end)) if named => {
                let last = (end - p.duration()).abs() < 0.5;
                match chapter.part {
                    Part::Opening => ("Skip opening", player::Msg::SkipPart),
                    Part::Ending if last && self.neighbour(true).is_some() => {
                        ("Next episode", player::Msg::Next)
                    }
                    Part::Ending => ("Skip ending", player::Msg::SkipPart),
                    _ => fallback,
                }
            }
            _ => fallback,
        }
    }

    /// Reading a manga: pages, chapters, how it reads.
    fn pad_manga(&mut self, input: Input) -> Task<Message> {
        use iced::keyboard::Key;
        use iced::keyboard::key::Named;
        let vertical = self
            .app
            .reader
            .reading
            .as_ref()
            .is_some_and(|r| r.mode == crate::manga::ReadMode::Vertical);
        let key = |k: Named| Key::Named(k);
        let pressed = match input {
            Input::Scroll(x, y) => return nav::scroll(Vector::new(x, y)),
            Input::Move(Dir::Up | Dir::Down) if vertical => {
                let by = if input == Input::Move(Dir::Up) {
                    -READ_STEP * 2.0
                } else {
                    READ_STEP * 2.0
                };
                return nav::scroll(Vector::new(0.0, by));
            }
            Input::Move(Dir::Left) => key(Named::ArrowLeft),
            Input::Move(Dir::Right) => key(Named::ArrowRight),
            Input::Move(Dir::Up) => key(Named::ArrowUp),
            Input::Move(Dir::Down) => key(Named::ArrowDown),
            Input::Family(_) => return Task::none(),
            Input::Press(b) => match b {
                Button::South if vertical => {
                    return nav::scroll(Vector::new(0.0, self.window.height * 0.8));
                }
                Button::South => key(Named::Space),
                Button::East => {
                    if self.fullscreen {
                        self.fullscreen = false;
                        let windowed = self.set_fullscreen(false);
                        self.app.perform(Action::Reader(ReaderAction::Close));
                        return windowed;
                    }
                    key(Named::Escape)
                }
                Button::West => Key::Character("d".into()),
                Button::North => Key::Character("m".into()),
                Button::L1 => Key::Character("p".into()),
                Button::R1 => Key::Character("n".into()),
                Button::L2 => key(Named::Home),
                Button::R2 => key(Named::End),
                Button::Select | Button::Start => Key::Character("f".into()),
                Button::L3 | Button::R3 => return Task::none(),
            },
        };
        self.reader_key(&pressed).unwrap_or_else(Task::none)
    }

    /// Reading a novel: on through its parts, the text scrolled, its size.
    fn pad_novel(&mut self, input: Input) -> Task<Message> {
        let novel = |a: NovelAction| Action::Reader(ReaderAction::Novel(a));
        let action = match input {
            Input::Scroll(x, y) => return nav::scroll(Vector::new(x, y)),
            Input::Move(Dir::Up) => return nav::scroll(Vector::new(0.0, -READ_STEP)),
            Input::Move(Dir::Down) => return nav::scroll(Vector::new(0.0, READ_STEP)),
            Input::Move(Dir::Left) => novel(NovelAction::Prev),
            Input::Move(Dir::Right) => novel(NovelAction::Next),
            Input::Family(_) => return Task::none(),
            Input::Press(b) => match b {
                Button::South => {
                    return nav::scroll(Vector::new(0.0, self.window.height * 0.75));
                }
                Button::East => Action::Reader(ReaderAction::Close),
                Button::North => novel(NovelAction::Contents),
                Button::L1 => novel(NovelAction::Prev),
                Button::R1 => novel(NovelAction::Next),
                Button::L2 => novel(NovelAction::Font(-1)),
                Button::R2 => novel(NovelAction::Font(1)),
                Button::Select => return self.reader_fullscreen(),
                Button::West | Button::Start | Button::L3 | Button::R3 => {
                    return Task::none();
                }
            },
        };
        self.app.perform(action);
        self.novel_update()
    }

    /// What a pass of the focus said.
    pub(super) fn nav_event(&mut self, event: nav::Event) -> Task<Message> {
        match event {
            nav::Event::Focused(f) => {
                self.pad.focus = Some(f);
                Task::none()
            }
            nav::Event::At(at) => {
                self.pad.at = Some(at);
                Task::none()
            }
            nav::Event::Pressed(at, message) => {
                self.pad.at = Some(at);
                self.update(*message)
            }
            nav::Event::Choose(choices) => {
                self.pad.choosing = Some(choices);
                Task::none()
            }
            nav::Event::Pick(message) => {
                self.pad.choosing = None;
                self.update(*message)
            }
            nav::Event::Type => {
                open_steam_keyboard();
                self.app.set_info(if crate::controller::on_steam_deck() {
                    "Press STEAM + X to open the keyboard"
                } else {
                    "Type on your keyboard"
                });
                Task::none()
            }
        }
    }

    /// The mouse is in use again: the usual UI (when the controller UI is
    /// up only while a controller's used).
    pub(super) fn pointer_used(&mut self) -> Task<Message> {
        if self.app.settings.controller.mode != Mode::Auto || !self.pad.on {
            return Task::none();
        }
        self.pad.on = false;
        self.pad.focus = None;
        self.pad.at = None;
        self.pad.choosing = None;
        nav::clear()
    }

    // ── Drawing ───────────────────────────────────────────────────────

    /// What the main window's content reports of the mouse: its use, while
    /// the controller UI's up until it is.
    pub(super) fn pointer_watch(&self) -> Option<Message> {
        (self.controller_ui() && self.app.settings.controller.mode == Mode::Auto)
            .then_some(Message::Pointer)
    }

    /// The page in the controller UI's frame: the kinds and places on top,
    /// what the buttons do along the bottom.
    pub(super) fn controller_frame<'a>(
        &'a self,
        page: Element<'a, Message>,
    ) -> Element<'a, Message> {
        // (The focus starts on the page, not along the top.)
        let page = container(page).width(Fill).height(Fill);
        if !studio() {
            // (What hangs from the top of a theme's pages hangs under the
            // bar.)
            if super::backdrop::hangs() {
                let page = nav::start(self.on_backdrop(page.into()));
                let frame = column![self.couch_bar(), page, self.hint_bar()];
                return container(frame).style(|_| fill(bg())).into();
            }
            let frame = column![self.couch_bar(), nav::start(page), self.hint_bar()];
            return self.on_backdrop(frame.into());
        }
        let page = nav::start(page.style(|_| fill(bg())));
        column![self.couch_bar(), page, self.hint_bar()].into()
    }

    /// The kinds (LT, RT) and the app's places (LB, RB).
    fn couch_bar(&self) -> Element<'_, Message> {
        let family = self.family();
        let now = self.app.kind();
        let mut kinds = Row::new().spacing(2).align_y(Alignment::Center);
        for kind in MediaKind::ALL {
            let on = kind == now;
            kinds = kinds.push(tab(
                None,
                kind.short_name(),
                None,
                on,
                true,
                act(Action::SetKind(kind)),
            ));
        }
        let kinds = row![
            glyph(family, Button::L2),
            container(kinds).padding(3).style(|_| container::Style {
                background: Some(fill_color(surface())),
                border: rounded(12.0),
                ..Default::default()
            }),
            glyph(family, Button::R2),
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        // Every place's name, if there's room; else the one you're at.
        let places = self.places();
        let roomy = window_width() >= 1240.0;
        let mut tabs = Row::new().spacing(2).align_y(Alignment::Center);
        for (icon, name, badge, active, to) in places {
            tabs = tabs.push(tab(Some(icon), name, badge, active, roomy || active, to));
        }
        let places = row![glyph(family, Button::L1), tabs, glyph(family, Button::R1)]
            .spacing(8)
            .align_y(Alignment::Center);
        let logo = iced::widget::svg(iced::widget::svg::Handle::from_memory(super::ICON_SVG))
            .width(30)
            .height(30);
        container(
            row![logo, kinds, space::horizontal(), places]
                .spacing(18)
                .align_y(Alignment::Center),
        )
        .padding([10, 20])
        .width(Fill)
        .style(|_| container::Style {
            background: Some(fill_color(bars())),
            border: iced::Border {
                color: line_color(),
                width: 0.0,
                radius: 0.0.into(),
            },
            ..Default::default()
        })
        .into()
    }

    /// What the buttons do here, along the bottom; how things are, left.
    fn hint_bar(&self) -> Element<'_, Message> {
        let left: Element<'_, Message> = {
            let (active, done) = self.app.download_summary();
            if active > 0 {
                let part = done.map_or(String::new(), |d| format!(" · {:.0}%", d * 100.0));
                text(format!("↓ {active} downloading{part}"))
                    .size(13)
                    .color(muted())
                    .into()
            } else {
                space().into()
            }
        };
        container(
            row![left, space::horizontal(), self.hints()]
                .spacing(16)
                .align_y(Alignment::Center),
        )
        .padding([8, 20])
        .height(48)
        .width(Fill)
        .align_y(Alignment::Center)
        .style(|_| fill(bars()))
        .into()
    }

    /// What the buttons do now, as hints: on pages, in a dialog, in a list
    /// to pick from.
    pub(super) fn hints(&self) -> Element<'_, Message> {
        let f = self.family();
        let focus = self.pad.focus.clone().unwrap_or_default();
        let mut list: Vec<(Button, String)> = Vec::new();
        let select = if focus.field { "Type" } else { "Select" };
        if self.pad.choosing.is_some() {
            list.push((Button::South, "Select".into()));
            list.push((Button::East, "Cancel".into()));
            return hint_row(f, list);
        }
        list.push((Button::South, select.into()));
        if let Some(also) = &focus.also {
            list.push((Button::West, also.clone()));
        }
        let a = &self.app;
        let dialog = a.confirm_delete.is_some()
            || a.pages.languages.is_some()
            || a.pages.themes
            || a.usenet.dialog.is_some()
            || a.drive.browser.is_some()
            || a.discussion.is_some()
            || a.import.is_some();
        if dialog {
            list.push((Button::East, "Close".into()));
            return hint_row(f, list);
        }
        if !matches!(a.page, Page::Home) || self.settings_section.is_some() {
            list.push((Button::East, "Back".into()));
        }
        list.push((Button::North, "Search".into()));
        list.push((Button::Start, "Settings".into()));
        hint_row(f, list)
    }

    /// The player's hints (with its controls).
    pub(super) fn player_hints(&self) -> Option<Element<'_, Message>> {
        let p = self.player.as_ref()?;
        if !self.controller_ui() || !p.controls_shown() {
            return None;
        }
        let f = self.family();
        let list: Vec<(Button, String)> = if p.panel.is_some() {
            vec![
                (Button::South, "Select".into()),
                (Button::East, "Close".into()),
            ]
        } else {
            let playing = !(p.paused() || p.ended);
            let mut l = vec![(Button::South, if playing { "Pause" } else { "Play" }.into())];
            l.push((Button::North, self.skip_now().0.into()));
            l.push((Button::West, "Audio & subtitles".into()));
            l.push((Button::Start, "Settings".into()));
            l.push((Button::East, "Back".into()));
            l
        };
        let mut r = Row::new().spacing(18).align_y(Alignment::Center);
        if p.panel.is_none() {
            r = r
                .push(arrows("◀ ▶", "10s"))
                .push(pair(f, Button::L2, Button::R2, "85s"))
                .push(pair(f, Button::L1, Button::R1, "Episode"))
                .push(arrows("▲ ▼", "Volume"));
        }
        r = r.push(hint_row(f, list));
        Some(
            container(container(r).padding([6, 14]).style(|_| container::Style {
                background: Some(fill_color(Color::BLACK.scale_alpha(0.55))),
                border: rounded(999.0),
                ..Default::default()
            }))
            .width(Fill)
            .height(Fill)
            .align_x(Alignment::Center)
            .align_y(Alignment::End)
            .padding(iced::Padding {
                bottom: 4.0,
                ..Default::default()
            })
            .into(),
        )
    }

    /// A reader's hints, along its bottom.
    pub(super) fn reader_hints(&self) -> Option<Element<'_, Message>> {
        if !self.controller_ui() || self.player.is_some() {
            return None;
        }
        let f = self.family();
        let mut r = Row::new().spacing(18).align_y(Alignment::Center);
        if let Some(n) = &self.app.reader.novel {
            if n.contents {
                r = r.push(hint_row(
                    f,
                    vec![
                        (Button::South, "Select".into()),
                        (Button::East, "Back to reading".into()),
                    ],
                ));
            } else {
                r = r
                    .push(arrows("◀ ▶", "Part"))
                    .push(arrows("▲ ▼", "Scroll"))
                    .push(pair(f, Button::L2, Button::R2, "Text size"))
                    .push(hint_row(
                        f,
                        vec![
                            (Button::South, "Keep reading".into()),
                            (Button::North, "Contents".into()),
                            (Button::East, "Close".into()),
                        ],
                    ));
            }
        } else if self.app.reader.reading.is_some() {
            r = r
                .push(arrows("◀ ▶", "Page"))
                .push(pair(f, Button::L1, Button::R1, "Chapter"))
                .push(hint_row(
                    f,
                    vec![
                        (Button::North, "Mode".into()),
                        (Button::West, "Direction".into()),
                        (Button::East, "Close".into()),
                    ],
                ));
        } else {
            return None;
        }
        Some(
            container(container(r).padding([6, 14]).style(|_| container::Style {
                background: Some(fill_color(bars().scale_alpha(0.92))),
                border: iced::Border {
                    color: line_color(),
                    width: 1.0,
                    radius: 999.0.into(),
                },
                ..Default::default()
            }))
            .width(Fill)
            .height(Fill)
            .align_x(Alignment::Center)
            .align_y(Alignment::End)
            .padding(iced::Padding {
                bottom: 10.0,
                ..Default::default()
            })
            .into(),
        )
    }

    /// A dropdown's options as a list over the page, the one picked now
    /// first in focus.
    pub(super) fn chooser<'a>(&'a self, base: Element<'a, Message>) -> Element<'a, Message> {
        // (In the same place in the tree of widgets as under the list: see
        // `Gui::dialogs`.)
        let Some(c) = &self.pad.choosing else {
            return stack![base].into();
        };
        let mut list = iced::widget::Column::new().spacing(4);
        for (i, (name, message)) in c.options.iter().enumerate() {
            let on = c.chosen == Some(i);
            let item = nav::target(
                container(
                    row![
                        text(if on { "✓" } else { "" })
                            .size(15)
                            .color(accent())
                            .width(18),
                        text(name.clone())
                            .size(15)
                            .font(if on { semi() } else { medium() })
                            .color(ink()),
                    ]
                    .spacing(10)
                    .align_y(Alignment::Center),
                )
                .padding([10, 14])
                .width(Fill)
                .style(move |_| container::Style {
                    background: Some(fill_color(if on { surface2() } else { surface() })),
                    border: rounded(10.0),
                    ..Default::default()
                }),
                Some(Message::Nav(nav::Event::Pick(Box::new(message.clone())))),
            );
            list = list.push(if on { nav::start(item) } else { item.into() });
        }
        dialog(
            base,
            column![dialog_title("Choose".into(), None), list]
                .spacing(14)
                .into(),
            420.0,
            edit(|g| g.pad.choosing = None),
        )
    }
}

/// A tab along the top: a kind, or one of the app's places.
fn tab<'a>(
    icon: Option<&'static str>,
    name: &'static str,
    badge: Option<String>,
    on: bool,
    named: bool,
    to: Message,
) -> Element<'a, Message> {
    let mut r = Row::new().spacing(8).align_y(Alignment::Center);
    if let Some(i) = icon {
        r = r.push(text(i).size(16).color(if on { accent() } else { muted() }));
    }
    if named {
        r = r.push(
            text(name)
                .size(15)
                .font(if on { semi() } else { medium() })
                .color(if on { ink() } else { muted() }),
        );
    }
    if let Some(b) = badge {
        r = r.push(
            container(text(b).size(11).font(semi()).color(ink()))
                .padding([1, 7])
                .style(|_| pill(surface2())),
        );
    }
    let tab = container(r)
        .padding([7, 12])
        .style(move |_| container::Style {
            background: on.then(|| fill_color(accent().scale_alpha(0.22))),
            border: rounded(9.0),
            ..Default::default()
        });
    nav::target(
        iced::widget::mouse_area(tab)
            .on_press(to.clone())
            .interaction(iced::mouse::Interaction::Pointer),
        Some(to),
    )
    .radius(9.0)
    .into()
}

fn hint_row<'a>(f: Family, list: Vec<(Button, String)>) -> Element<'a, Message> {
    Row::with_children(list.into_iter().map(|(b, label)| hint(f, b, label)))
        .spacing(18)
        .align_y(Alignment::Center)
        .into()
}

/// A button's glyph and what it does.
fn hint<'a>(f: Family, b: Button, label: String) -> Element<'a, Message> {
    row![
        glyph(f, b),
        text(label).size(14).font(medium()).color(ink())
    ]
    .spacing(7)
    .align_y(Alignment::Center)
    .into()
}

/// Two buttons, one thing (LB and RB: the episode before and after).
fn pair<'a>(f: Family, a: Button, b: Button, label: &'a str) -> Element<'a, Message> {
    row![
        glyph(f, a),
        glyph(f, b),
        text(label).size(14).font(medium()).color(ink())
    ]
    .spacing(5)
    .align_y(Alignment::Center)
    .into()
}

/// The d-pad's ways and what they do.
fn arrows<'a>(ways: &'a str, label: &'a str) -> Element<'a, Message> {
    row![
        container(text(ways).size(10).color(ink()))
            .padding([3, 7])
            .style(|_| container::Style {
                background: Some(fill_color(surface2())),
                border: iced::Border {
                    color: line_color(),
                    width: 1.0,
                    radius: super::style::round(6.0).into(),
                },
                ..Default::default()
            }),
        text(label).size(14).font(medium()).color(ink())
    ]
    .spacing(7)
    .align_y(Alignment::Center)
    .into()
}

/// A button as it looks on the controller in hand.
pub(super) fn glyph<'a>(f: Family, b: Button) -> Element<'a, Message> {
    match b {
        Button::South | Button::East | Button::West | Button::North => face(f, b),
        Button::L1 | Button::R1 | Button::L2 | Button::R2 => {
            let name = match (f, b) {
                (Family::Xbox, Button::L1) => "LB",
                (Family::Xbox, Button::R1) => "RB",
                (Family::Xbox, Button::L2) => "LT",
                (Family::Xbox, Button::R2) => "RT",
                (Family::Nintendo, Button::L1) => "L",
                (Family::Nintendo, Button::R1) => "R",
                (Family::Nintendo, Button::L2) => "ZL",
                (Family::Nintendo, Button::R2) => "ZR",
                (_, Button::L1) => "L1",
                (_, Button::R1) => "R1",
                (_, Button::L2) => "L2",
                _ => "R2",
            };
            key_cap(text(name).size(11).font(bold()).color(ink()).into(), 30.0)
        }
        Button::Start | Button::Select => {
            let start = b == Button::Start;
            match f {
                Family::PlayStation => key_cap(
                    text(if start { "OPTIONS" } else { "CREATE" })
                        .size(9)
                        .font(bold())
                        .color(ink())
                        .into(),
                    0.0,
                ),
                Family::Nintendo => round(
                    text(if start { "+" } else { "−" })
                        .size(15)
                        .font(bold())
                        .color(ink())
                        .into(),
                    surface2(),
                ),
                Family::Xbox | Family::SteamDeck => {
                    round(icon(if start { &MENU } else { &VIEW }, 13.0), surface2())
                }
            }
        }
        Button::L3 => key_cap(text("L3").size(11).font(bold()).color(ink()).into(), 30.0),
        Button::R3 => key_cap(text("R3").size(11).font(bold()).color(ink()).into(), 30.0),
    }
}

/// The four buttons on the right: by where they are, named (and colored)
/// as this maker does.
fn face<'a>(f: Family, b: Button) -> Element<'a, Message> {
    let letter = |l: &'static str, bg: Color, fg: Color| {
        round(text(l).size(13).font(bold()).color(fg).into(), bg)
    };
    match f {
        Family::Xbox => {
            let (l, c) = match b {
                Button::South => ("A", Color::from_rgb8(0x6b, 0xbe, 0x45)),
                Button::East => ("B", Color::from_rgb8(0xe0, 0x44, 0x3b)),
                Button::West => ("X", Color::from_rgb8(0x3b, 0x8e, 0xe0)),
                _ => ("Y", Color::from_rgb8(0xf2, 0xc2, 0x30)),
            };
            letter(l, c, bg())
        }
        Family::SteamDeck => {
            let l = match b {
                Button::South => "A",
                Button::East => "B",
                Button::West => "X",
                _ => "Y",
            };
            letter(l, surface2(), ink())
        }
        Family::Nintendo => {
            let l = match b {
                Button::South => "B",
                Button::East => "A",
                Button::West => "Y",
                _ => "X",
            };
            letter(l, Color::from_rgb8(0xd8, 0xdc, 0xe4), bg())
        }
        Family::PlayStation => {
            let shape: &svg::Handle = match b {
                Button::South => &CROSS,
                Button::East => &CIRCLE,
                Button::West => &SQUARE,
                _ => &TRIANGLE,
            };
            round(icon(shape, 14.0), surface2())
        }
    }
}

fn round<'a>(content: Element<'a, Message>, bg: Color) -> Element<'a, Message> {
    container(content)
        .center(22)
        .style(move |_| container::Style {
            background: Some(fill_color(bg)),
            border: iced::Border {
                color: Color::WHITE.scale_alpha(0.12),
                width: 1.0,
                radius: 999.0.into(),
            },
            ..Default::default()
        })
        .into()
}

/// A shoulder button's (or a menu button's name): a rounded key.
fn key_cap<'a>(content: Element<'a, Message>, min_width: f32) -> Element<'a, Message> {
    container(content)
        .padding([3, 6])
        .height(22)
        .width(if min_width > 0.0 {
            Length::Fixed(min_width)
        } else {
            Length::Shrink
        })
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .style(|_| container::Style {
            background: Some(fill_color(surface2())),
            border: iced::Border {
                color: Color::WHITE.scale_alpha(0.12),
                width: 1.0,
                radius: super::style::round(6.0).into(),
            },
            ..Default::default()
        })
        .into()
}

fn icon<'a>(handle: &svg::Handle, size: f32) -> Element<'a, Message> {
    svg(handle.clone()).width(size).height(size).into()
}

fn svg_handle(body: &str) -> svg::Handle {
    svg::Handle::from_memory(
        format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24">{body}</svg>"#)
            .into_bytes(),
    )
}

// A PlayStation's shapes, in their colors; the menu and view buttons.
static CROSS: LazyLock<svg::Handle> = LazyLock::new(|| {
    svg_handle(
        r##"<path d="M6.5 6.5L17.5 17.5M17.5 6.5L6.5 17.5" stroke="#7cb2e8" stroke-width="2.6" stroke-linecap="round" fill="none"/>"##,
    )
});
static CIRCLE: LazyLock<svg::Handle> = LazyLock::new(|| {
    svg_handle(
        r##"<circle cx="12" cy="12" r="6.5" stroke="#ff6b6b" stroke-width="2.4" fill="none"/>"##,
    )
});
static SQUARE: LazyLock<svg::Handle> = LazyLock::new(|| {
    svg_handle(
        r##"<rect x="6" y="6" width="12" height="12" rx="1" stroke="#f38bcb" stroke-width="2.4" fill="none"/>"##,
    )
});
static TRIANGLE: LazyLock<svg::Handle> = LazyLock::new(|| {
    svg_handle(
        r##"<path d="M12 5.5L19 17.5H5Z" stroke="#40e2a0" stroke-width="2.4" stroke-linejoin="round" fill="none"/>"##,
    )
});
static MENU: LazyLock<svg::Handle> = LazyLock::new(|| {
    svg_handle(
        r##"<path d="M5 7H19M5 12H19M5 17H19" stroke="#e9ecf3" stroke-width="2.4" stroke-linecap="round" fill="none"/>"##,
    )
});
static VIEW: LazyLock<svg::Handle> = LazyLock::new(|| {
    svg_handle(
        r##"<rect x="4" y="8" width="10" height="9" rx="1.5" stroke="#e9ecf3" stroke-width="2.2" fill="none"/><path d="M10 8V6.5A1.5 1.5 0 0 1 11.5 5H18.5A1.5 1.5 0 0 1 20 6.5V12.5A1.5 1.5 0 0 1 18.5 14H14" stroke="#e9ecf3" stroke-width="2.2" fill="none"/>"##,
    )
});

/// Steam's keyboard, for a field pressed with the controller (when Steam's
/// running: STEAM + X does the same).
fn open_steam_keyboard() {
    #[cfg(target_os = "linux")]
    {
        let steam = ["SteamGameId", "SteamAppId", "SteamGamepadUI", "SteamDeck"]
            .iter()
            .any(|v| std::env::var_os(v).is_some());
        if !steam || cfg!(test) {
            return;
        }
        match std::process::Command::new("xdg-open")
            .arg("steam://open/keyboard")
            .spawn()
        {
            // Reaped so it doesn't linger.
            Ok(mut child) => {
                std::thread::spawn(move || child.wait());
            }
            Err(e) => tracing::warn!("couldn't bring up Steam's keyboard: {e}"),
        }
    }
}

/// The controller's settings: when its UI's up, how big, the buttons'
/// names; and what the buttons do.
pub(super) fn settings<'a>(gui: &'a Gui) -> Element<'a, Message> {
    let s = &gui.app.settings.controller;
    let modes = [
        (Mode::Auto, "When a controller is used"),
        (Mode::Always, "Always"),
        (Mode::Off, "Off"),
    ];
    let modes = Row::with_children(modes.into_iter().map(|(m, name)| {
        chip(
            name,
            s.mode == m,
            Some(edit(move |g| g.app.settings.controller.mode = m)),
        )
    }))
    .spacing(8)
    .wrap();
    let sizes = Row::with_children(crate::controller::SIZES.into_iter().map(|n| {
        chip(
            format!("{n}%"),
            s.size == n,
            Some(edit(move |g| g.app.settings.controller.size = n)),
        )
    }))
    .spacing(8);
    let mut names = vec![chip(
        format!("Automatic ({})", gui.pad.family.name()),
        s.labels.is_none(),
        Some(edit(|g| g.app.settings.controller.labels = None)),
    )];
    for f in Family::ALL {
        names.push(chip(
            f.name(),
            s.labels == Some(f),
            Some(edit(move |g| g.app.settings.controller.labels = Some(f))),
        ));
    }
    let names = Row::with_children(names)
        .spacing(8)
        .wrap()
        .vertical_spacing(8);
    let f = gui.family();
    let line = |items: Vec<Element<'a, Message>>| {
        Row::with_children(items)
            .spacing(18)
            .wrap()
            .vertical_spacing(10)
    };
    let pages = line(vec![
        arrows("◀ ▲ ▼ ▶", "Move"),
        hint(f, Button::South, "Select".into()),
        hint(f, Button::East, "Back".into()),
        hint(f, Button::West, "Play (in Continue watching)".into()),
        hint(f, Button::North, "Search".into()),
        pair(f, Button::L1, Button::R1, "Switch pages"),
        pair(f, Button::L2, Button::R2, "Anime, manga, novels"),
        hint(f, Button::Start, "Settings".into()),
        hint(f, Button::Select, "Full screen".into()),
    ]);
    let playing = line(vec![
        hint(f, Button::South, "Play, pause".into()),
        arrows("◀ ▶", "10s"),
        arrows("▲ ▼", "Volume"),
        pair(f, Button::L2, Button::R2, "85s"),
        pair(f, Button::L1, Button::R1, "Episode"),
        hint(f, Button::North, "Skip opening".into()),
        hint(f, Button::West, "Audio & subtitles".into()),
    ]);
    let vn = &gui.app.vn;
    let mut c = column![
        labelled_block("Controller UI", modes.into()),
        labelled_block("Size", sizes.into()),
        labelled_block("Button labels", names.into()),
        weak(
            "Turns on when you use a controller and off when you move the mouse. Scroll with the \
             right stick. On a Steam Deck, start Ichioshi from your Steam library in Game Mode \
             (add it below, or as a non-Steam game), and press STEAM + X for the keyboard."
        ),
    ]
    .spacing(12);
    // (Where Steam is: Ichioshi itself put in its library, to be started
    // from Game Mode.)
    if vn.steam_here && vn.steam_accounts {
        let add = act(Action::Vn(VnAction::AddSelfToSteam));
        c = c.push(if vn.self_in_steam {
            row![
                weak(
                    "Ichioshi is in your Steam library. If you just added it, restart Steam to see \
                     it."
                ),
                link("Add again", Some(add)),
            ]
            .spacing(12)
            .align_y(Alignment::Center)
        } else {
            row![
                secondary("Add Ichioshi to Steam", Some(add)),
                weak("Start it from your Steam library, with artwork"),
            ]
            .spacing(12)
            .align_y(Alignment::Center)
        });
    }
    c.push(label("Browsing"))
        .push(pages)
        .push(label("Watching"))
        .push(playing)
        .into()
}

fn labelled_block<'a>(name: &'a str, content: Element<'a, Message>) -> Element<'a, Message> {
    column![text(name).size(14).color(muted()), content]
        .spacing(8)
        .into()
}
