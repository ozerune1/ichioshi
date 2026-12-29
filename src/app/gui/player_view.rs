//! The player's look, after the players people like:
//! - IINA's floating controls: a translucent panel with volume on the left,
//!   big transport buttons in the middle, tools on the right, and the
//!   timeline under them with the time either side;
//! - uosc's timeline: chapters as segments, openings and endings marked;
//! - Netflix's audio & subtitles panel and outlined "Skip intro" button.
//!
//! Icons: Lucide (ISC, assets/icons/LICENSE).

use std::sync::LazyLock;

use iced::widget::{
    Column, button, column, container, mouse_area, progress_bar, row, scrollable, slider, space,
    stack, svg, toggler,
};
use iced::{
    Alignment, Background, Border, Color, ContentFit, Element, Fill, Length, Shadow, Vector,
};
use iced_video_player::VideoPlayer;

use super::paint::dressed;
use super::player::{Msg, Panel, Player, SKIP, SPEEDS, Setting, TrackChoice, clock, speed_label};
use super::player_skin::{self, Bit};
use super::skin::{self, Part as Piece};
use super::style::{
    accent, bold, desk, display, exactly as rounded, faint, fill_color, ink, medium, muted,
    on_accent, progress, semi, studio, text,
};
use super::{Message, look, nav};
use crate::player::{Part, TrackKind};

macro_rules! icons {
    ($($name:ident = $file:literal;)*) => {
        $(static $name: LazyLock<svg::Handle> =
            LazyLock::new(|| svg::Handle::from_memory(include_bytes!(concat!("../../../assets/icons/", $file, ".svg")).as_slice()));)*
    };
}

icons! {
    PLAY = "play";
    PAUSE = "pause";
    PREV = "skip-back";
    NEXT = "skip-forward";
    BACK10 = "rotate-ccw";
    FWD10 = "rotate-cw";
    VOLUME = "volume-2";
    VOLUME_LOW = "volume-1";
    MUTED = "volume-x";
    CAPTIONS = "captions";
    SETTINGS = "settings-2";
    FULLSCREEN = "maximize";
    WINDOWED = "minimize";
    ARROW_LEFT = "arrow-left";
    CHECK = "check";
    MINUS = "minus";
    PLUS = "plus";
    PIP = "picture-in-picture-2";
}

/// The watch party's chat, as its button says: whether it's beside the
/// player, and how many lines are new.
pub(super) struct Chat {
    pub open: bool,
    pub unread: usize,
}

const WHITE: Color = Color::WHITE;
const DIM: Color = Color {
    r: 1.0,
    g: 1.0,
    b: 1.0,
    a: 0.62,
};
const FAINT: Color = Color {
    r: 1.0,
    g: 1.0,
    b: 1.0,
    a: 0.38,
};
const AMBER: Color = Color::from_rgb8(0xff, 0xc4, 0x5c);

/// What's written over the picture and on the panel, by how much it
/// matters (white in Studio).
fn bright() -> Color {
    if studio() { WHITE } else { ink() }
}

fn dim() -> Color {
    if studio() { DIM } else { muted() }
}

fn weak() -> Color {
    if studio() { FAINT } else { faint() }
}

/// (Off the panel, over the picture itself: brighter than `dim`.)
fn dim_over() -> Color {
    if studio() {
        DIM
    } else {
        ink().scale_alpha(0.78)
    }
}

fn m(msg: Msg) -> Message {
    Message::Player(msg)
}

fn icon<'a>(handle: &svg::Handle, size: f32, color: Color) -> Element<'a, Message> {
    svg(handle.clone())
        .width(size)
        .height(size)
        .style(move |_, _| svg::Style { color: Some(color) })
        .into()
}

/// `c` on one of the player's panels: the theme's, or (Studio) `style`.
fn on<'a>(
    c: container::Container<'a, Message>,
    bit: Bit,
    style: fn() -> container::Style,
) -> Element<'a, Message> {
    if studio() {
        return c.style(move |_| style()).into();
    }
    dressed(c)
        .under(move |r, b, _| player_skin::put(r, b, bit, false))
        .layered()
        .into()
}

/// A button of the theme's shape.
fn shaped<'a>(b: button::Button<'a, Message>, bit: Bit, enabled: bool) -> Element<'a, Message> {
    dressed(b.style(move |_, _| button::Style {
        background: None,
        text_color: player_skin::bit_ink(bit),
        ..button::Style::default()
    }))
    .under(move |r, b, hot| player_skin::put(r, b, bit, hot && enabled))
    .into()
}

/// The frosted panel the controls sit on.
/// Menus over the picture: nearly solid, so a busy frame doesn't show
/// through the text.
fn menu() -> container::Style {
    container::Style {
        background: Some(fill_color(Color::from_rgba8(18, 18, 24, 0.96))),
        ..glass()
    }
}

fn glass() -> container::Style {
    container::Style {
        background: Some(fill_color(Color::from_rgba8(18, 18, 24, 0.82))),
        border: Border {
            color: Color::WHITE.scale_alpha(0.09),
            width: 1.0,
            radius: 18.0.into(),
        },
        shadow: Shadow {
            color: Color::BLACK.scale_alpha(0.5),
            offset: Vector::new(0.0, 12.0),
            blur_radius: 40.0,
        },
        ..Default::default()
    }
}

/// A round icon button (disabled without a message).
fn tool<'a>(handle: &svg::Handle, size: f32, msg: Option<Msg>, on: bool) -> Element<'a, Message> {
    let enabled = msg.is_some();
    let color = if !enabled {
        weak()
    } else if !studio() {
        player_skin::bit_ink(Bit::Tool(on))
    } else if on {
        accent()
    } else {
        WHITE
    };
    let press = msg.clone().map(m);
    let b = button(container(icon(handle, size, color)).center(size + 18.0))
        .padding(0)
        .on_press_maybe(msg.map(m));
    if !studio() {
        return nav::target(shaped(b, Bit::Tool(on), enabled), press)
            .radius(player_skin::tool_radius())
            .into();
    }
    let b = b.style(move |_, status| button::Style {
        background: match status {
            button::Status::Hovered | button::Status::Pressed => {
                Some(fill_color(Color::WHITE.scale_alpha(0.12)))
            }
            _ if on => Some(fill_color(accent().scale_alpha(0.16))),
            _ => None,
        },
        border: rounded(999.0),
        ..button::Style::default()
    });
    nav::target(b, press).radius(999.0).into()
}

fn scrim(top: bool, height: f32) -> Element<'static, Message> {
    let (a, b) = if top { (0.7, 0.0) } else { (0.0, 0.55) };
    let black = |a: f32| Color { a, ..Color::BLACK };
    let mut shade = iced::gradient::Linear::new(std::f32::consts::PI).add_stop(0.0, black(a));
    // (In the theme whose controls have no panel, dark behind all of them.)
    let bare = !top && look::now() == look::Look::LightsOut;
    if bare {
        shade = shade.add_stop(0.42, black(0.72));
    }
    let shade = shade.add_stop(1.0, black(if bare { 0.96 } else { b }));
    container(space())
        .width(Fill)
        .height(height)
        .style(move |_| container::Style {
            background: Some(Background::Gradient(shade.into())),
            ..Default::default()
        })
        .into()
}

impl Player {
    pub fn view<'a>(
        &'a self,
        (next, prev): (Option<String>, Option<u32>),
        fullscreen: bool,
        settings: &crate::player::Settings,
        (prefs, own): (&crate::prefs::LangPrefs, bool),
        locked: bool,
        chat: Option<Chat>,
    ) -> Element<'a, Message> {
        let picture = VideoPlayer::new(&self.video)
            .width(Fill)
            .height(Fill)
            .content_fit(ContentFit::Contain)
            .on_end_of_stream(m(Msg::Ended))
            .on_new_frame(m(Msg::Frame));
        let base =
            mouse_area(
                container(picture)
                    .width(Fill)
                    .height(Fill)
                    .style(|_| container::Style {
                        background: Some(fill_color(Color::BLACK)),
                        ..Default::default()
                    }),
            )
            .on_press(m(Msg::Surface))
            .on_double_click(m(Msg::Fullscreen))
            .on_move(|_| m(Msg::Moved));
        let show = self.controls_shown();
        // (The pointer goes with the controls: moving it brings both back.)
        let base = if show {
            base
        } else {
            base.interaction(iced::mouse::Interaction::Hidden)
        };
        let mut layers: Vec<Element<'a, Message>> = vec![base.into()];
        if show {
            layers.push(column![scrim(true, 140.0), space::vertical(), scrim(false, 220.0)].into());
            layers.push(self.top_bar(chat));
        }
        // Subtitles (libass), drawn at the picture's size so they sit on it;
        // above the shading, under the controls.
        if let Some(subs) = &self.overlay {
            layers.push(super::subs_overlay::view(subs));
        }
        if self.paused() && !self.ended && !studio() {
            let sign = container(icon(&PLAY, 34.0, ink())).center(84);
            layers.push(container(on(sign, Bit::Paused, glass)).center(Fill).into());
        } else if self.paused() && !self.ended {
            layers.push(
                container(container(icon(&PLAY, 34.0, WHITE)).center(84).style(|_| {
                    container::Style {
                        background: Some(fill_color(Color::BLACK.scale_alpha(0.45))),
                        border: Border {
                            color: Color::WHITE.scale_alpha(0.25),
                            width: 1.0,
                            radius: 999.0.into(),
                        },
                        ..Default::default()
                    }
                }))
                .center(Fill)
                .into(),
            );
        }
        // Out of the way while a panel is open (as Netflix does).
        if let Some(skip) = self
            .skip_button(next.is_some(), show)
            .filter(|_| self.panel.is_none())
        {
            layers.push(skip);
        }
        if self.ended
            && let Some(next) = next.clone()
        {
            layers.push(up_next(next));
        }
        if show {
            if let Some(panel) = self.panel {
                let content = match panel {
                    Panel::Tracks => self.tracks_panel(),
                    Panel::Settings => settings_panel(settings, prefs, own, self.speed, locked),
                };
                // (A controller's focus kept in it while it's open.)
                layers.push(nav::layer(
                    container(content)
                        .width(Fill)
                        .height(Fill)
                        .align_x(Alignment::End)
                        .align_y(Alignment::End)
                        .padding(iced::Padding {
                            // (A theme's edges don't touch.)
                            bottom: if studio() { 150.0 } else { 164.0 },
                            right: 40.0,
                            ..Default::default()
                        }),
                ));
            }
            layers.push(self.controls(next.is_some(), prev.is_some(), fullscreen));
        }
        iced::widget::stack(layers).width(Fill).height(Fill).into()
    }

    /// The picture-in-picture window: the picture and subtitles; a click
    /// pauses, a double click goes back to the app's window. Pointing at it
    /// shows a few controls.
    pub fn pip_view<'a>(&'a self) -> Element<'a, Message> {
        let picture = VideoPlayer::new(&self.video)
            .width(Fill)
            .height(Fill)
            .content_fit(ContentFit::Contain)
            .on_end_of_stream(m(Msg::Ended))
            .on_new_frame(m(Msg::Frame));
        let base =
            mouse_area(
                container(picture)
                    .width(Fill)
                    .height(Fill)
                    .style(|_| container::Style {
                        background: Some(fill_color(Color::BLACK)),
                        ..Default::default()
                    }),
            )
            .on_press(m(Msg::TogglePause))
            .on_double_click(m(Msg::Pip))
            .on_move(|_| m(Msg::Moved));
        let show = self.paused()
            || self.ended
            || self.active.elapsed() < std::time::Duration::from_millis(2000);
        // (The pointer goes with the controls: moving it brings both back.)
        let base = if show {
            base
        } else {
            base.interaction(iced::mouse::Interaction::Hidden)
        };
        let mut layers: Vec<Element<'a, Message>> = vec![base.into()];
        if let Some(subs) = &self.overlay {
            layers.push(super::subs_overlay::view(subs));
        }
        if show {
            let playing = !(self.paused() || self.ended);
            let play = play_button(playing, 18.0, 40.0);
            layers.push(
                container(space())
                    .width(Fill)
                    .height(Fill)
                    .style(|_| container::Style {
                        background: Some(fill_color(Color::BLACK.scale_alpha(0.35))),
                        ..Default::default()
                    })
                    .into(),
            );
            layers.push(
                container(
                    row![
                        tool(&BACK10, 17.0, Some(Msg::SeekBy(-10.0)), false),
                        play,
                        tool(&FWD10, 17.0, Some(Msg::SeekBy(10.0)), false),
                    ]
                    .spacing(14)
                    .align_y(Alignment::Center),
                )
                .center(Fill)
                .into(),
            );
            layers.push(
                container(tool(&FULLSCREEN, 15.0, Some(Msg::Pip), false))
                    .width(Fill)
                    .align_x(Alignment::End)
                    .padding(6)
                    .into(),
            );
            let (pos, dur) = (self.position(), self.duration().max(0.001));
            layers.push(
                container(
                    progress_bar(0.0..=1.0, (pos / dur) as f32)
                        .girth(3)
                        .style(|_| progress_bar::Style {
                            background: fill_color(Color::WHITE.scale_alpha(0.25)),
                            bar: fill_color(if studio() { accent() } else { progress() }),
                            border: rounded(0.0),
                        }),
                )
                .width(Fill)
                .height(Fill)
                .align_y(Alignment::End)
                .into(),
            );
        }
        iced::widget::stack(layers).width(Fill).height(Fill).into()
    }

    fn top_bar<'a>(&'a self, chat: Option<Chat>) -> Element<'a, Message> {
        let back = button(container(icon(&ARROW_LEFT, 20.0, bright())).center(40))
            .padding(0)
            .on_press(m(Msg::Back));
        let back = over_picture(back, 0.1, 0.2);
        let trailer = self.episode == crate::app::TRAILER;
        let episode = match &self.name {
            Some(n) if trailer => n.clone(),
            _ if trailer => "Trailer".to_owned(),
            Some(n) => format!("Episode {} · {n}", self.episode),
            None => format!("Episode {}", self.episode),
        };
        let titles = column![
            iced::widget::tooltip(
                title(self.series_title.clone()),
                on(
                    container(
                        text(self.path.display().to_string())
                            .size(12)
                            .color(bright())
                    )
                    .padding(8),
                    Bit::Tip,
                    glass
                ),
                iced::widget::tooltip::Position::Bottom,
            ),
            text(episode).size(13).font(medium()).color(dim_over()),
        ]
        .spacing(2);
        // The episode's discussion (AniList and MyAnimeList), over the
        // player (paused).
        let discuss = button(text("Discuss").size(13).font(semi()).color(bright()))
            .padding([8, 14])
            .on_press(super::act(crate::app::Action::OpenDiscussion {
                id: self.series,
                episode: self.episode,
            }));
        let discuss = over_picture(discuss, 0.1, 0.2);
        // (A trailer has no discussion.)
        let mut bar = row![back, titles, space::horizontal()]
            .spacing(14)
            .align_y(Alignment::Center);
        if !trailer {
            bar = bar.push(discuss);
        }
        // The watch party's chat, beside the player.
        if let Some(chat) = chat {
            let label = match (chat.open, chat.unread) {
                (true, _) => "Hide chat".to_owned(),
                (false, 0) => "Chat".to_owned(),
                (false, n) => format!("Chat ({n})"),
            };
            let b = button(text(label).size(13).font(semi()).color(bright()))
                .padding([8, 14])
                .on_press(super::edit(|g| g.show_chat(!g.chat_open)));
            bar = bar.push(over_picture(b, 0.1, 0.2));
        }
        container(bar).padding([22, 28]).into()
    }

    /// The floating controls: volume, transport, tools; the timeline.
    fn controls<'a>(&'a self, next: bool, prev: bool, fullscreen: bool) -> Element<'a, Message> {
        let muted = self.video.muted() || self.volume <= 0.0;
        let speaker = if muted {
            &*MUTED
        } else if self.volume < 50.0 {
            &*VOLUME_LOW
        } else {
            &*VOLUME
        };
        let volume = row![
            tool(speaker, 18.0, Some(Msg::Mute), false),
            slider(0.0..=150.0, if muted { 0.0 } else { self.volume }, |v| m(
                Msg::Volume(v)
            ))
            .width(92)
            .height(14)
            .style(|_, _| thin_slider(bright())),
        ]
        .spacing(4)
        .align_y(Alignment::Center);

        let playing = !(self.paused() || self.ended);
        let play = play_button(playing, 22.0, 52.0);
        let transport = row![
            tool(&PREV, 18.0, prev.then_some(Msg::Prev), false),
            tool(&BACK10, 19.0, Some(Msg::SeekBy(-10.0)), false),
            play,
            tool(&FWD10, 19.0, Some(Msg::SeekBy(10.0)), false),
            tool(&NEXT, 18.0, next.then_some(Msg::Next), false),
        ]
        .spacing(10)
        .align_y(Alignment::Center);

        // Not at normal speed: says so (and opens the panel to change it).
        let speed = ((self.speed - 1.0).abs() > 1e-6).then(|| {
            let b = button(
                text(speed_label(self.speed))
                    .size(12)
                    .font(bold())
                    .color(bright()),
            )
            .padding([4, 9])
            .on_press(m(Msg::Panel(Panel::Settings)));
            over_picture(b, 0.15, 0.25)
        });
        let tools = row![
            speed,
            tool(
                &CAPTIONS,
                19.0,
                Some(Msg::Panel(Panel::Tracks)),
                self.panel == Some(Panel::Tracks)
            ),
            tool(
                &SETTINGS,
                18.0,
                Some(Msg::Panel(Panel::Settings)),
                self.panel == Some(Panel::Settings)
            ),
            tool(&PIP, 18.0, Some(Msg::Pip), false),
            tool(
                if fullscreen { &WINDOWED } else { &FULLSCREEN },
                18.0,
                Some(Msg::Fullscreen),
                false
            ),
        ]
        .spacing(2)
        .align_y(Alignment::Center);

        let (pos, dur) = (self.position(), self.duration().max(0.001));
        let chapter = self
            .current_part()
            .map(|(_, c, _)| c.title.clone())
            .filter(|t| !t.is_empty());
        let left_time = column![text(clock(pos)).size(12).font(semi()).color(bright())].width(64);
        let right_time = column![
            text(format!("-{}", clock(dur - pos)))
                .size(12)
                .font(semi())
                .color(dim())
        ]
        .width(64)
        .align_x(Alignment::End);
        let mut timeline = column![
            row![left_time, self.timeline(pos, dur), right_time]
                .spacing(12)
                .align_y(Alignment::Center)
        ];
        if let Some(name) = chapter {
            timeline = timeline.push(
                container(text(name).size(11).font(medium()).color(dim()))
                    .width(Fill)
                    .align_x(Alignment::Center),
            );
        }

        let panel = container(
            column![
                row![
                    container(volume).width(Fill),
                    transport,
                    container(tools).width(Fill).align_x(Alignment::End),
                ]
                .align_y(Alignment::Center),
                timeline.spacing(4),
            ]
            .spacing(10),
        )
        .padding([14, 20])
        .max_width(880);
        container(on(panel, Bit::Panel, glass))
            .width(Fill)
            .height(Fill)
            .align_x(Alignment::Center)
            .align_y(Alignment::End)
            .padding(iced::Padding {
                // (Room under it for a controller's hints.)
                bottom: if nav::shown() { 48.0 } else { 28.0 },
                left: 24.0,
                right: 24.0,
                top: 0.0,
            })
            .into()
    }

    /// The timeline: a segment per chapter (openings and endings marked),
    /// filled as it plays, under a seek slider with only its knob showing.
    fn timeline<'a>(&'a self, pos: f64, dur: f64) -> Element<'a, Message> {
        let mut spans: Vec<(f64, f64, bool)> = self
            .chapters
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let end = self.chapters.get(i + 1).map_or(dur, |n| n.start);
                (c.start, end, matches!(c.part, Part::Opening | Part::Ending))
            })
            .filter(|(s, e, _)| e > s)
            .collect();
        if spans.is_empty() {
            spans.push((0.0, dur, false));
        }
        if !studio() {
            let share = |t: f64| (t / dur) as f32;
            let parts: Vec<player_skin::Stretch> = (spans.iter())
                .map(|(start, end, marked)| (share(*start), share(*end), *marked))
                .collect();
            let at = share(pos);
            // (Drawn under it, knob and all: the slider only takes the mouse.)
            let seek = slider(0.0..=dur, pos.min(dur), |v| m(Msg::Seek(v)))
                .on_release(m(Msg::SeekDone))
                .step(0.1)
                .height(22)
                .style(|_, _| unseen_slider());
            return dressed(seek)
                .under(move |r, b, hot| player_skin::timeline(r, b, &parts, at, hot))
                .into();
        }
        let mut bar = row![].spacing(3).height(5);
        for (start, end, marked) in spans {
            let share = (((end - start) / dur) * 10_000.0).round().max(1.0) as u16;
            let done = (((pos - start) / (end - start)).clamp(0.0, 1.0) * 1000.0).round() as u16;
            let rest = if marked {
                AMBER.scale_alpha(0.45)
            } else {
                Color::WHITE.scale_alpha(0.22)
            };
            let played = if marked { AMBER } else { accent() };
            let mut seg = row![].height(5);
            if done > 0 {
                seg = seg.push(
                    container(space())
                        .width(Length::FillPortion(done))
                        .height(5)
                        .style(move |_| bar_style(played)),
                );
            }
            if done < 1000 {
                seg = seg.push(
                    container(space())
                        .width(Length::FillPortion(1000 - done))
                        .height(5)
                        .style(move |_| bar_style(rest)),
                );
            }
            bar = bar.push(
                container(seg)
                    .width(Length::FillPortion(share))
                    .clip(true)
                    .style(|_| container::Style {
                        border: rounded(3.0),
                        ..Default::default()
                    }),
            );
        }
        let knob = slider(0.0..=dur, pos.min(dur), |v| m(Msg::Seek(v)))
            .on_release(m(Msg::SeekDone))
            .step(0.1)
            .height(18)
            .style(|_, status| slider::Style {
                rail: slider::Rail {
                    backgrounds: (
                        Background::Color(Color::TRANSPARENT),
                        Background::Color(Color::TRANSPARENT),
                    ),
                    width: 5.0,
                    border: rounded(3.0),
                },
                handle: slider::Handle {
                    shape: slider::HandleShape::Circle {
                        radius: if matches!(
                            status,
                            slider::Status::Hovered | slider::Status::Dragged
                        ) {
                            8.0
                        } else {
                            6.0
                        },
                    },
                    background: fill_color(WHITE),
                    border_width: 0.0,
                    border_color: Color::TRANSPARENT,
                },
            });
        stack![container(bar).height(18).align_y(Alignment::Center), knob]
            .width(Fill)
            .into()
    }

    /// "Skip opening" (and so on) when chapters say where it is; else
    /// 85 seconds, an opening's usual length.
    fn skip_button<'a>(&'a self, next: bool, show: bool) -> Option<Element<'a, Message>> {
        let named = self
            .chapters
            .iter()
            .any(|c| matches!(c.part, Part::Opening | Part::Ending));
        let (label, msg) = match self.current_part() {
            Some((_, chapter, end)) if named => {
                let last = (end - self.duration()).abs() < 0.5;
                match chapter.part {
                    Part::Opening => ("Skip opening", Msg::SkipPart),
                    Part::Ending if last && next => ("Next episode", Msg::Next),
                    Part::Ending => ("Skip ending", Msg::SkipPart),
                    _ => return None,
                }
            }
            _ if !named
                && show
                && self.episode != crate::app::TRAILER
                && self.duration() - self.position() > SKIP =>
            {
                ("Skip 85s", Msg::SeekBy(SKIP))
            }
            _ => return None,
        };
        let b = button(
            row![
                text(label).size(15).font(semi()).color(bright()),
                icon(&NEXT, 15.0, bright())
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        )
        .padding([12, 20])
        .on_press(m(msg));
        let b: Element<'a, Message> = if studio() {
            b.style(|_, status| button::Style {
                background: Some(fill_color(Color::BLACK.scale_alpha(
                    if status == button::Status::Hovered {
                        0.75
                    } else {
                        0.55
                    },
                ))),
                text_color: WHITE,
                border: Border {
                    color: Color::WHITE.scale_alpha(0.85),
                    width: 2.0,
                    radius: 8.0.into(),
                },
                ..button::Style::default()
            })
            .into()
        } else {
            shaped(b, Bit::Skip, true)
        };
        let b: Element<'a, Message> = if label == "Skip 85s" {
            iced::widget::tooltip(
                b,
                on(
                    container(
                        text("This episode has no chapter markers, so this skips 85 seconds (L)")
                            .size(12)
                            .color(bright()),
                    )
                    .padding(8),
                    Bit::Tip,
                    glass,
                ),
                iced::widget::tooltip::Position::Top,
            )
            .into()
        } else {
            b
        };
        let gap = if show { 170.0 } else { 48.0 };
        Some(
            container(b)
                .width(Fill)
                .height(Fill)
                .align_x(Alignment::End)
                .align_y(Alignment::End)
                .padding(iced::Padding {
                    bottom: gap,
                    right: 40.0,
                    ..Default::default()
                })
                .into(),
        )
    }

    /// Audio and subtitles side by side (Netflix-style), long lists scroll.
    fn tracks_panel<'a>(&'a self) -> Element<'a, Message> {
        let list = |title: &'static str, kind: TrackKind| {
            let chosen = self.chosen(kind);
            let items: Vec<Element<'a, Message>> = self
                .choices(kind)
                .into_iter()
                .map(|c: TrackChoice| {
                    let picked = c.index == chosen;
                    let mark: Element<'a, Message> = if picked {
                        icon(&CHECK, 16.0, accent())
                    } else {
                        space().width(16).into()
                    };
                    let label = text(c.label.clone())
                        .size(14)
                        .font(if picked { semi() } else { medium() })
                        .color(if picked { bright() } else { dim() });
                    let msg = if kind == TrackKind::Audio {
                        Msg::Audio(c)
                    } else {
                        Msg::Subs(c)
                    };
                    let b = button(row![mark, label].spacing(10).align_y(Alignment::Center))
                        .width(Fill)
                        .padding([7, 10])
                        .on_press(m(msg.clone()));
                    let b: Element<'a, Message> = if studio() {
                        b.style(|_, status| button::Style {
                            background: matches!(status, button::Status::Hovered)
                                .then(|| fill_color(Color::WHITE.scale_alpha(0.08))),
                            border: rounded(8.0),
                            ..button::Style::default()
                        })
                        .into()
                    } else {
                        shaped(b, Bit::Row, true)
                    };
                    // (With a controller, the focus starts on the audio
                    // playing.)
                    let b = nav::target(b, Some(m(msg))).radius(8.0);
                    if picked && kind == TrackKind::Audio {
                        nav::start(b)
                    } else {
                        b.into()
                    }
                })
                .collect();
            // Subtitles get a delay (as IINA's panel has): Z and X too.
            let header: Element<'a, Message> = if kind == TrackKind::Sub {
                let ms = self.sub_delay_ms;
                row![
                    text(title).size(12).font(bold()).color(weak()),
                    space::horizontal(),
                    text("Delay").size(12).color(weak()),
                    tool(&MINUS, 13.0, Some(Msg::SubDelay(-100)), false),
                    text(format!(
                        "{}{:.1} s",
                        if ms > 0 { "+" } else { "" },
                        ms as f64 / 1000.0
                    ))
                    .size(12)
                    .font(semi())
                    .color(if ms == 0 { dim() } else { bright() }),
                    tool(&PLUS, 13.0, Some(Msg::SubDelay(100)), false),
                ]
                .spacing(4)
                .align_y(Alignment::Center)
                .into()
            } else {
                text(title).size(12).font(bold()).color(weak()).into()
            };
            let header = container(header).height(34).align_y(Alignment::Center);
            column![
                header,
                scrollable(
                    Column::with_children(items)
                        .spacing(1)
                        .padding(iced::Padding {
                            right: 10.0,
                            ..Default::default()
                        })
                )
                .height(300)
                .style(thin_scroll),
            ]
            .spacing(10)
            .width(Fill)
        };
        let lists = container(
            row![
                list("AUDIO", TrackKind::Audio),
                list("SUBTITLES", TrackKind::Sub)
            ]
            .spacing(18),
        )
        .padding(18)
        .width(760);
        on(lists, Bit::Menu, menu)
    }
}

fn settings_panel<'a>(
    s: &crate::player::Settings,
    prefs: &crate::prefs::LangPrefs,
    own: bool,
    speed: f64,
    locked: bool,
) -> Element<'a, Message> {
    let switch = |label: &'static str, on: bool, which: Setting| {
        let flip = m(Msg::Setting(which, !on));
        let t = toggler(on)
            .label(label)
            .font(super::style::regular())
            .text_size(14.0 * desk().scale)
            .size(20)
            .spacing(12)
            .on_toggle(move |v| m(Msg::Setting(which, v)))
            .style(|_, status| toggler::Style {
                background: fill_color(
                    if matches!(
                        status,
                        toggler::Status::Active { is_toggled: true }
                            | toggler::Status::Hovered { is_toggled: true }
                    ) {
                        accent()
                    } else {
                        Color::WHITE.scale_alpha(0.2)
                    },
                ),
                background_border_width: 0.0,
                background_border_color: Color::TRANSPARENT,
                foreground: fill_color(match status {
                    toggler::Status::Active { is_toggled: true }
                    | toggler::Status::Hovered { is_toggled: true }
                        if !studio() =>
                    {
                        on_accent()
                    }
                    _ => WHITE,
                }),
                foreground_border_width: 0.0,
                foreground_border_color: Color::TRANSPARENT,
                text_color: Some(bright()),
                border_radius: player_skin::switch_corners(),
                padding_ratio: 0.12,
            });
        nav::target(t, Some(flip)).radius(8.0)
    };
    let page = container(
        column![
            text("PLAYBACK").size(12).font(bold()).color(weak()),
            switch(
                "Skip openings automatically",
                s.skip_openings,
                Setting::SkipOpenings
            ),
            switch(
                "Skip endings automatically",
                s.skip_endings,
                Setting::SkipEndings
            ),
            switch(
                "Play the next episode automatically",
                s.autoplay,
                Setting::Autoplay
            ),
            super::style::gap(6.0),
            text("SPEED").size(12).font(bold()).color(weak()),
            speed_choices(speed, locked),
            super::style::gap(6.0),
            text("LANGUAGES").size(12).font(bold()).color(weak()),
            text(if own {
                "Only for this series. Other series use the defaults in Settings."
            } else {
                "For every episode, and for remuxes. You can still switch tracks with the tracks \
                 button."
            })
            .size(12)
            .color(note()),
            super::series::lang_editor(prefs, |p| m(Msg::Languages(p))),
        ]
        .spacing(14),
    )
    .padding(20)
    .width(420);
    on(page, Bit::Menu, menu)
}

/// The speeds, the one playing lit; a party's member can't change it.
fn speed_choices<'a>(speed: f64, locked: bool) -> Element<'a, Message> {
    let chips = SPEEDS.iter().map(|&s| {
        let on = (s - speed).abs() < 1e-6;
        let press = (!locked).then_some(m(Msg::Speed(s)));
        let piece = Piece::Chip(on);
        let b = button(
            text(speed_label(s))
                .size(13)
                .font(if on { bold() } else { medium() })
                .color(if locked && !on {
                    dim()
                } else if studio() {
                    WHITE
                } else {
                    skin::part_ink(piece)
                }),
        )
        .padding([6, 10])
        .on_press_maybe(press.clone());
        if !studio() {
            return nav::target(super::style::shaped(b, piece, !locked), press)
                .radius(8.0)
                .into();
        }
        let b = b.style(move |_, status| button::Style {
            background: Some(fill_color(if on {
                accent()
            } else if status == button::Status::Hovered {
                Color::WHITE.scale_alpha(0.18)
            } else {
                Color::WHITE.scale_alpha(0.08)
            })),
            text_color: WHITE,
            border: rounded(8.0),
            ..button::Style::default()
        });
        nav::target(b, press).radius(8.0).into()
    });
    let row = iced::widget::Row::with_children(chips).spacing(6);
    if locked {
        column![
            row,
            text("The host controls the speed").size(12).color(note())
        ]
        .spacing(8)
        .into()
    } else {
        row.into()
    }
}

/// What's next (`next`: "Episode 4"), once this one's over.
fn up_next<'a>(next: String) -> Element<'a, Message> {
    let c = if studio() {
        Color::BLACK
    } else {
        skin::part_ink(Piece::Primary)
    };
    let b = button(
        row![
            icon(&PLAY, 16.0, c),
            text(next).size(17).font(bold()).color(c)
        ]
        .spacing(10)
        .align_y(Alignment::Center),
    )
    .padding([14, 26])
    .on_press(m(Msg::Next));
    let b: Element<'a, Message> = if studio() {
        b.style(|_, _| button::Style {
            background: Some(fill_color(WHITE)),
            border: rounded(999.0),
            ..button::Style::default()
        })
        .into()
    } else {
        super::style::shaped(b, Piece::Primary, true)
    };
    container(
        column![text("Up next").size(13).font(semi()).color(dim_over()), b]
            .spacing(12)
            .align_x(Alignment::Center),
    )
    .center(Fill)
    .into()
}

/// Play and pause, `size` big, its icon `glyph`.
fn play_button<'a>(playing: bool, glyph: f32, size: f32) -> Element<'a, Message> {
    let sign = if playing { &PAUSE } else { &PLAY };
    let c = if studio() {
        Color::BLACK
    } else {
        player_skin::bit_ink(Bit::Play)
    };
    // (Where it has no box, it's bigger.)
    let glyph = if look::now() == look::Look::LightsOut {
        glyph * 1.5
    } else {
        glyph
    };
    let b = button(container(icon(sign, glyph, c)).center(size))
        .padding(0)
        .on_press(m(Msg::TogglePause));
    if !studio() {
        return shaped(b, Bit::Play, true);
    }
    // (The small window's has nothing under it to stand out from.)
    let big = size > 45.0;
    b.style(move |_, status| button::Style {
        background: Some(fill_color(if big && status == button::Status::Hovered {
            Color::from_rgb8(0xe6, 0xe6, 0xee)
        } else {
            WHITE
        })),
        border: rounded(999.0),
        shadow: if big {
            Shadow {
                color: Color::BLACK.scale_alpha(0.35),
                offset: Vector::new(0.0, 4.0),
                blur_radius: 14.0,
            }
        } else {
            Shadow::default()
        },
        ..button::Style::default()
    })
    .into()
}

/// A button on the bare picture: a little lighter than it (this much; and
/// hovered) in Studio.
fn over_picture<'a>(
    b: button::Button<'a, Message>,
    rest: f32,
    hovered: f32,
) -> Element<'a, Message> {
    if !studio() {
        return shaped(b, Bit::Over, true);
    }
    b.style(move |_, status| button::Style {
        background: Some(fill_color(Color::WHITE.scale_alpha(
            if status == button::Status::Hovered {
                hovered
            } else {
                rest
            },
        ))),
        text_color: WHITE,
        border: rounded(999.0),
        ..button::Style::default()
    })
    .into()
}

/// The series' name, in the theme's own letters for titles.
fn title<'a>(name: String) -> Element<'a, Message> {
    if studio() {
        return text(name).size(18).font(bold()).color(WHITE).into();
    }
    iced::widget::text(name)
        .size(desk().heading.max(18.0))
        .line_height(iced::widget::text::LineHeight::Relative(desk().leading))
        .font(display())
        .color(ink())
        .into()
}

/// What a menu says about itself.
fn note() -> Color {
    if studio() {
        WHITE.scale_alpha(0.6)
    } else {
        muted()
    }
}

/// A slider there's nothing of to see (what's under it shows it).
fn unseen_slider() -> slider::Style {
    slider::Style {
        rail: slider::Rail {
            backgrounds: (
                Background::Color(Color::TRANSPARENT),
                Background::Color(Color::TRANSPARENT),
            ),
            width: 5.0,
            border: Border::default(),
        },
        handle: slider::Handle {
            shape: slider::HandleShape::Circle { radius: 7.0 },
            background: fill_color(Color::TRANSPARENT),
            border_width: 0.0,
            border_color: Color::TRANSPARENT,
        },
    }
}

fn bar_style(color: Color) -> container::Style {
    container::Style {
        background: Some(fill_color(color)),
        ..Default::default()
    }
}

fn thin_slider(color: Color) -> slider::Style {
    slider::Style {
        rail: slider::Rail {
            backgrounds: (
                fill_color(color),
                fill_color(Color::WHITE.scale_alpha(0.22)),
            ),
            width: 4.0,
            border: rounded(2.0),
        },
        handle: slider::Handle {
            shape: slider::HandleShape::Circle { radius: 6.0 },
            background: fill_color(WHITE),
            border_width: 0.0,
            border_color: Color::TRANSPARENT,
        },
    }
}

fn thin_scroll(_: &iced::Theme, _: scrollable::Status) -> scrollable::Style {
    let rail = scrollable::Rail {
        background: None,
        border: Border::default(),
        scroller: scrollable::Scroller {
            background: fill_color(Color::WHITE.scale_alpha(0.2)),
            border: rounded(999.0),
        },
    };
    scrollable::Style {
        container: container::Style::default(),
        vertical_rail: rail,
        horizontal_rail: rail,
        gap: None,
        auto_scroll: scrollable::AutoScroll {
            background: fill_color(Color::BLACK),
            border: rounded(999.0),
            shadow: Shadow::default(),
            icon: WHITE,
        },
    }
}
