//! The pieces every page is made of (buttons, fields, cards, badges,
//! progress bars, dialogs), in the theme's colors, letters and shapes.

use iced::widget::{
    Column, Row, Space, button, checkbox, column, container, image, mouse_area, opaque, pick_list,
    progress_bar, row, scrollable, space, stack, text_input,
};
use iced::{
    Alignment, Background, Border, Color, ContentFit, Element, Fill, Font, Length, Shadow, Theme,
    Vector, font,
};

use super::look::{self, color, now};
pub(super) use super::look::{desk, studio};
use super::paint::{self, dressed};
use super::skin::{self, Part};
use super::{Message, nav};
use crate::tracking::Status;

macro_rules! theme_colors {
    ($($(#[$about:meta])* $name:ident = $field:ident),* $(,)?) => {
        $($(#[$about])*
        pub(super) fn $name() -> Color {
            color(now().colors().$field)
        })*
    };
}

theme_colors! {
    bg = bg,
    bars = bars,
    surface = surface,
    surface2 = surface2,
    /// What's over the page (dialogs, menus, tips): never see-through.
    raised = raised,
    line_color = line,
    ink = text,
    muted = muted,
    faint = faint,
    accent = accent,
    accent2 = accent2,
    /// What's written on the accent.
    on_accent = on_accent,
    progress = progress,
    green = green,
    blue = blue,
    gold = gold,
    red = red,
}

pub(super) const INTER: Font = Font::with_name("Inter");
/// Inter's weights the app uses (built in: not every system has Inter), and
/// the few symbols its icons use that Inter lacks.
pub(crate) const FONTS: [&[u8]; 6] = [
    include_bytes!("../../../assets/fonts/Inter-Regular.ttf"),
    include_bytes!("../../../assets/fonts/Inter-Medium.ttf"),
    include_bytes!("../../../assets/fonts/Inter-SemiBold.ttf"),
    include_bytes!("../../../assets/fonts/Inter-Bold.ttf"),
    include_bytes!("../../../assets/fonts/Symbols-DejaVu.ttf"),
    include_bytes!("../../../assets/fonts/Symbols-Noto.ttf"),
];
pub(super) const MEDIUM: Font = Font {
    weight: font::Weight::Medium,
    ..INTER
};
pub(super) const SEMI: Font = Font {
    weight: font::Weight::Semibold,
    ..INTER
};
pub(super) const BOLD: Font = Font {
    weight: font::Weight::Bold,
    ..INTER
};

/// The theme's letters, by weight.
pub(super) fn regular() -> Font {
    desk().body[0]
}

pub(super) fn medium() -> Font {
    desk().body[1]
}

pub(super) fn semi() -> Font {
    desk().body[2]
}

pub(super) fn bold() -> Font {
    desk().body[3]
}

/// Titles' and headings'.
pub(super) fn display() -> Font {
    desk().display
}

/// (Android's own: iced finds no "monospace" there; gui/mod.rs loads it.)
#[cfg(target_os = "android")]
pub(super) const MONO: Font = Font::with_name("Droid Sans Mono");
#[cfg(not(target_os = "android"))]
pub(super) const MONO: Font = Font::MONOSPACE;

pub(super) fn status_color(s: Status) -> Color {
    match s {
        Status::Watching => blue(),
        Status::Completed => green(),
        Status::Planning => Color::from_rgb8(0xc0, 0x84, 0xfc),
        Status::Rewatching => Color::from_rgb8(0x22, 0xd3, 0xee),
        Status::Paused => gold(),
        Status::Dropped => red(),
    }
}

// ── Surfaces ──────────────────────────────────────────────────────────

pub(super) fn fill_color(c: Color) -> Background {
    Background::Color(c)
}

pub(super) fn fill(c: Color) -> container::Style {
    container::Style {
        background: Some(fill_color(c)),
        ..Default::default()
    }
}

/// How round the theme makes what's rounded this much in Studio.
pub(super) fn round(r: f32) -> f32 {
    if r >= 100.0 {
        desk().pill
    } else {
        r * desk().round
    }
}

pub(super) fn rounded(r: f32) -> Border {
    Border {
        radius: round(r).into(),
        ..Border::default()
    }
}

/// Rounded this much whatever the theme (the player's always the same).
pub(super) fn exactly(r: f32) -> Border {
    Border {
        radius: r.into(),
        ..Border::default()
    }
}

pub(super) fn pill(bg: Color) -> container::Style {
    container::Style {
        background: Some(fill_color(bg)),
        border: rounded(ROUND),
        ..Default::default()
    }
}

/// A genre on a series' page.
pub(super) fn genre_style() -> container::Style {
    if studio() {
        return pill(Color::WHITE.scale_alpha(0.1));
    }
    container::Style {
        border: Border {
            color: line_color(),
            width: 1.0,
            ..rounded(ROUND)
        },
        ..pill(Color {
            a: surface2().a.min(0.72),
            ..surface2()
        })
    }
}

/// Round-ended, or as near as the theme goes.
pub(super) const ROUND: f32 = 999.0;

pub(super) fn card_style(bg: Color) -> container::Style {
    container::Style {
        background: Some(fill_color(bg)),
        border: Border {
            color: line_color(),
            width: 1.0,
            radius: round(12.0).into(),
        },
        ..Default::default()
    }
}

/// A bordered box around a group of things.
pub(super) fn card<'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    if !studio() {
        let inside = container(content)
            .padding(if compact() { 14 } else { 20 })
            .width(Fill);
        return dressed(inside)
            .under(|r, b, _| skin::part(r, b, Part::Card, false))
            .layered()
            .into();
    }
    container(content)
        .padding(if compact() { 14 } else { 18 })
        .width(Fill)
        .style(|_| card_style(surface()))
        .into()
}

pub(super) fn accent_gradient() -> Background {
    Background::Gradient(
        iced::gradient::Linear::new(std::f32::consts::FRAC_PI_2 * 1.5)
            .add_stop(0.0, accent())
            .add_stop(1.0, accent2())
            .into(),
    )
}

pub(super) fn dot<'a>(color: Color) -> Element<'a, Message> {
    container(space())
        .width(8)
        .height(8)
        .style(move |_| pill(color))
        .into()
}

// ── Text ──────────────────────────────────────────────────────────────

// (`text` the module: `text::Wrapping`, `text::IntoFragment`.)
pub(super) use iced::widget::text::{self};

/// Text in the theme's letters. (Some fonts are small for their size, some
/// wide: `size` is Inter's, and set to look as big.)
pub(super) fn text<'a>(s: impl text::IntoFragment<'a>) -> Txt<'a> {
    Txt(iced::widget::text(s)
        .font(regular())
        .size(16.0 * desk().scale))
}

pub(super) struct Txt<'a>(iced::widget::Text<'a>);

impl<'a> Txt<'a> {
    pub(super) fn size(self, size: impl Into<iced::Pixels>) -> Self {
        Self(self.0.size(size.into().0 * desk().scale))
    }

    pub(super) fn font(self, font: Font) -> Self {
        Self(self.0.font(font))
    }

    pub(super) fn color(self, color: Color) -> Self {
        Self(self.0.color(color))
    }

    pub(super) fn width(self, width: impl Into<Length>) -> Self {
        Self(self.0.width(width))
    }

    /// (So many lines' height, as big as the letters.)
    pub(super) fn height(self, height: impl Into<Length>) -> Self {
        Self(self.0.height(match height.into() {
            Length::Fixed(h) => Length::Fixed((h * desk().scale).ceil()),
            h => h,
        }))
    }

    pub(super) fn line_height(self, height: impl Into<text::LineHeight>) -> Self {
        Self(self.0.line_height(height))
    }

    pub(super) fn wrapping(self, wrapping: text::Wrapping) -> Self {
        Self(self.0.wrapping(wrapping))
    }

    pub(super) fn center(self) -> Self {
        Self(self.0.center())
    }
}

impl<'a, M: 'a> From<Txt<'a>> for Element<'a, M> {
    fn from(t: Txt<'a>) -> Self {
        t.0.into()
    }
}

/// A title, or a heading: in the theme's display letters, lit its way.
pub(super) fn title_text<'a>(s: impl ToString, size: f32, heading: bool) -> Element<'a, Message> {
    let s = s.to_string();
    let one = |c: Color| {
        iced::widget::text(s.clone())
            .size(size)
            .font(display())
            .color(c)
            .line_height(text::LineHeight::Relative(desk().leading))
    };
    let echoes = skin::echoes(heading);
    let front = one(if heading { heading_ink() } else { ink() });
    let lit: Element<'a, Message> = if echoes.is_empty() {
        front.into()
    } else {
        // (Side by side they'd be read twice by what finds text: only the
        // front one's laid out here, the others drawn under it.)
        let shadow = s.clone();
        dressed(front)
            .under(move |r, b, _| {
                for (x, y, c) in skin::echoes(heading) {
                    paint::write(r, &shadow, b, (*x, *y), size, display(), color(*c));
                }
            })
            .layered()
            .into()
    };
    if now() == look::Look::Neon {
        return dressed(lit)
            .under(move |r, b, _| skin::halo(r, b, heading))
            .layered()
            .into();
    }
    lit
}

/// Headings' color.
fn heading_ink() -> Color {
    use look::Look;
    match now() {
        Look::Theatre => gold(),
        Look::Neon => blue(),
        Look::Terminal => gold(),
        Look::Cockpit => progress(),
        Look::Hifi => muted(),
        Look::MangaNight => Color::BLACK,
        _ => ink(),
    }
}

/// A page's title and what it's about.
pub(super) fn page_title<'a>(title: &'a str, note: String) -> Element<'a, Message> {
    // A phone's has its title in the bar on top.
    if compact() {
        return text(note).size(12).color(muted()).into();
    }
    if studio() {
        return column![
            text(title).size(30).font(bold()).color(ink()),
            text(note).size(13).color(muted()),
        ]
        .spacing(2)
        .into();
    }
    let title: Element<'a, Message> = if now() == look::Look::Terminal {
        row![
            text("$").size(20).font(bold()).color(accent()),
            title_text(title.to_lowercase(), desk().title, false),
        ]
        .spacing(10)
        .align_y(Alignment::Center)
        .into()
    } else {
        title_text(title, desk().title, false)
    };
    let note: Element<'a, Message> = if now() == look::Look::MangaNight {
        container(text(note).size(13).font(bold()).color(Color::BLACK))
            .padding([3, 12])
            .style(|_| fill(Color::WHITE))
            .into()
    } else {
        text(note).size(14).color(muted()).into()
    };
    column![title, note]
        .spacing(if desk().title > 44.0 { 8 } else { 4 })
        .into()
}

/// What a group of settings or a box is about: smaller than a section's.
pub(super) fn box_title<'a>(s: impl ToString) -> Element<'a, Message> {
    let s = s.to_string();
    // (Letters that are only for large sizes stay out of the boxes.)
    use look::Look;
    let font = match now() {
        Look::Theatre
        | Look::Sumi
        | Look::Study
        | Look::BigType
        | Look::Magazine
        | Look::Sakura
        | Look::Festival => display(),
        _ => semi(),
    };
    let size = if studio() {
        17.0
    } else {
        (desk().heading * 0.95).clamp(17.0, 22.0) / desk().scale
    };
    text(s).size(size).font(font).color(ink()).into()
}

/// A series' title, across the top of its page.
pub(super) fn hero_title<'a>(s: String, room: f32) -> Element<'a, Message> {
    let small = compact();
    if studio() || small {
        return text(s)
            .size(if small { 24 } else { 34 })
            .font(bold())
            .color(if studio() { Color::WHITE } else { ink() })
            .into();
    }
    // As big as a page's title, but on two lines at most.
    let wide = if now() == look::Look::MangaNight {
        0.72
    } else if desk().leading < 1.05 {
        0.44
    } else {
        0.54
    };
    let fits = (2.0 * 0.86 * room / (s.chars().count().max(1) as f32 * wide)).max(26.0);
    title_text(s, desk().title.clamp(34.0, 72.0).min(fits), false)
}

/// The heading over a list on a page ("Episodes").
pub(super) fn heading<'a>(s: &'a str) -> Element<'a, Message> {
    if studio() {
        return text(s).size(18).font(semi()).color(ink()).into();
    }
    let title = title_text(s, desk().heading, true);
    if now() == look::Look::MangaNight {
        // (A label stuck on, black on white.)
        return container(title)
            .padding([5, 14])
            .style(|_| fill(Color::WHITE))
            .into();
    }
    title
}

pub(super) fn section<'a>(title: &'a str, note: Option<String>) -> Element<'a, Message> {
    if !studio() {
        return themed_section(title, note);
    }
    let mut r = row![text(title).size(18).font(semi()).color(ink())]
        .spacing(12)
        .align_y(Alignment::End);
    if let Some(n) = note {
        r = r.push(text(n).size(13).color(muted()));
    }
    container(r)
        .padding(iced::Padding {
            bottom: 12.0,
            ..Default::default()
        })
        .into()
}

fn themed_section<'a>(title: &'a str, note: Option<String>) -> Element<'a, Message> {
    use look::Look;
    let heading = heading(title);
    let note = note.map(|n| text(n).size(13).color(muted()));
    let line: Element<'a, Message> = match now() {
        // (Instrument marks to the edge.)
        Look::Cockpit => row![
            heading,
            dressed(space().width(Fill).height(9)).under(|r, b, _| {
                for i in 0..(b.width / 10.0) as usize {
                    let at = paint::rect(b.x + i as f32 * 10.0, b.y, 1.0, b.height);
                    paint::quad(r, at, 0.0, line_color());
                }
            }),
        ]
        .push(note)
        .spacing(14)
        .align_y(Alignment::Center)
        .into(),
        _ => row![heading]
            .push(note)
            .spacing(12)
            .align_y(Alignment::End)
            .into(),
    };
    container(line)
        .padding(iced::Padding {
            bottom: 14.0,
            ..Default::default()
        })
        .into()
}

/// A small heading in capitals, over a group of settings or a list.
pub(super) fn label<'a>(s: &'a str) -> Element<'a, Message> {
    text(s.to_uppercase())
        .size(11)
        .font(semi())
        .color(faint())
        .into()
}

pub(super) fn body<'a>(s: impl text::IntoFragment<'a>) -> Txt<'a> {
    text(s).size(14).color(ink())
}

pub(super) fn weak<'a>(s: impl text::IntoFragment<'a>) -> Txt<'a> {
    text(s).size(13).color(muted())
}

pub(super) fn error_text<'a>(s: impl text::IntoFragment<'a>) -> Txt<'a> {
    text(s).size(13).color(red())
}

/// A colored tag: "★ Best", "Usenet", "Dual audio".
pub(super) fn badge<'a>(s: impl text::IntoFragment<'a>, color: Color) -> Element<'a, Message> {
    container(text(s).size(11).font(semi()).color(color))
        .padding([2, 8])
        .style(move |_| pill(color.scale_alpha(0.15)))
        .into()
}

pub(super) fn clip(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_owned()
    } else {
        format!("{}…", s.chars().take(n - 1).collect::<String>().trim_end())
    }
}

// ── Buttons ───────────────────────────────────────────────────────────

/// A button drawn the theme's way, `part`, instead of iced's.
pub(super) fn shaped<'a>(
    b: button::Button<'a, Message>,
    part: Part,
    enabled: bool,
) -> Element<'a, Message> {
    let ink = skin::part_ink(part);
    let b = b.style(move |_, _| button::Style {
        background: None,
        text_color: ink,
        ..button::Style::default()
    });
    dressed(b)
        .under(move |r, b, hot| skin::part(r, b, part, hot && enabled))
        .into()
}

/// The main thing to do: filled with the accent. `None` grays it out.
pub(super) fn primary<'a>(
    label: impl text::IntoFragment<'a>,
    on_press: Option<Message>,
) -> Element<'a, Message> {
    let enabled = on_press.is_some();
    let press = on_press.clone();
    if !studio() {
        let part = if enabled { Part::Primary } else { Part::Plain };
        let c = if enabled {
            skin::part_ink(part)
        } else {
            faint()
        };
        let b = button(text(label).size(14).font(semi()).color(c))
            .padding([10, 20])
            .on_press_maybe(on_press);
        return nav::target(shaped(b, part, enabled), press).into();
    }
    let b = button(text(label).size(14).font(semi()).color(Color::WHITE))
        .padding([10, 18])
        .on_press_maybe(on_press)
        .style(move |_, status| button::Style {
            background: Some(if enabled {
                accent_gradient()
            } else {
                fill_color(surface2())
            }),
            text_color: Color::WHITE,
            border: rounded(10.0),
            shadow: if enabled && status != button::Status::Pressed {
                Shadow {
                    color: accent().scale_alpha(0.35),
                    offset: Vector::new(0.0, 6.0),
                    blur_radius: 18.0,
                }
            } else {
                Shadow::default()
            },
            ..button::Style::default()
        });
    nav::target(b, press).into()
}

/// Other things to do: outlined.
pub(super) fn secondary<'a>(
    label: impl text::IntoFragment<'a>,
    on_press: Option<Message>,
) -> Element<'a, Message> {
    outlined(label, on_press, [10, 16], 14.0, ink())
}

/// A small outlined button, for rows in lists.
pub(super) fn small<'a>(
    label: impl text::IntoFragment<'a>,
    on_press: Option<Message>,
) -> Element<'a, Message> {
    outlined(label, on_press, [5, 10], 12.0, ink())
}

/// A smaller one still, for a week's narrow columns (as tall on a phone
/// as a small one).
pub(super) fn tiny<'a>(
    label: impl text::IntoFragment<'a>,
    on_press: Option<Message>,
    color: Color,
) -> Element<'a, Message> {
    if compact() {
        return outlined(label, on_press, [5, 10], 12.0, color);
    }
    outlined(label, on_press, [3, 7], 11.0, color)
}

/// A small button for things that delete.
pub(super) fn danger<'a>(
    label: impl text::IntoFragment<'a>,
    on_press: Option<Message>,
) -> Element<'a, Message> {
    outlined(label, on_press, [10, 16], 14.0, red())
}

fn outlined<'a>(
    label: impl text::IntoFragment<'a>,
    on_press: Option<Message>,
    padding: [u16; 2],
    size: f32,
    color: Color,
) -> Element<'a, Message> {
    let enabled = on_press.is_some();
    let press = on_press.clone();
    let b =
        button(
            text(label)
                .size(size)
                .font(medium())
                .color(if enabled { color } else { faint() }),
        )
        .padding(padding)
        .on_press_maybe(on_press);
    if !studio() {
        return nav::target(shaped(b, Part::Plain, enabled), press)
            .radius(9.0)
            .into();
    }
    let b = b.style(move |_, status| button::Style {
        background: Some(fill_color(
            if enabled && matches!(status, button::Status::Hovered | button::Status::Pressed) {
                surface2()
            } else {
                surface()
            },
        )),
        text_color: color,
        border: Border {
            color: line_color(),
            width: 1.0,
            radius: round(9.0).into(),
        },
        ..button::Style::default()
    });
    nav::target(b, press).radius(9.0).into()
}

/// Seen or not (an episode watched, a chapter read), and a tap to mark it
/// the other way: a round tick, green when it's seen.
pub(super) fn seen_toggle<'a>(seen: bool, on_press: Message, tip: &str) -> Element<'a, Message> {
    let mark = button(
        container(
            text("✓")
                .size(12)
                .font(bold())
                .color(if seen { bg() } else { faint() }),
        )
        .center(20),
    )
    .padding(0)
    .on_press(on_press.clone())
    .style(move |_, status| {
        let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
        button::Style {
            background: Some(fill_color(match (seen, hovered) {
                (true, false) => green(),
                (true, true) => green().scale_alpha(0.75),
                (false, false) => surface(),
                (false, true) => surface2(),
            })),
            border: Border {
                color: if seen { green() } else { line_color() },
                width: 1.0,
                radius: round(10.0).into(),
            },
            ..button::Style::default()
        }
    });
    let mark = nav::target(mark, Some(on_press)).radius(10.0);
    iced::widget::tooltip(
        mark,
        container(text(tip.to_owned()).size(12).color(ink()))
            .padding([6, 10])
            .style(|_| card_style(if studio() { surface2() } else { raised() })),
        iced::widget::tooltip::Position::Top,
    )
    .into()
}

/// A text-only button (links, "Back").
pub(super) fn link<'a>(
    label: impl text::IntoFragment<'a>,
    on_press: Option<Message>,
) -> Element<'a, Message> {
    let enabled = on_press.is_some();
    let press = on_press.clone();
    let b = button(text(label).size(13).font(medium()))
        .padding([4, 6])
        .on_press_maybe(on_press)
        .style(move |_, status| button::Style {
            background: None,
            text_color: if !enabled {
                faint()
            } else if status == button::Status::Hovered {
                ink()
            } else {
                accent()
            },
            ..button::Style::default()
        });
    nav::target(b, press).radius(6.0).into()
}

/// A selectable chip (filters, choices).
/// A chip tapped round three ways: off, wanted ("+", the accent), not
/// wanted ("−", red).
pub(super) fn tri_chip<'a>(
    label: &str,
    state: Option<crate::browse::Choice>,
    on_press: Message,
) -> Element<'a, Message> {
    use crate::browse::Choice;
    let shown = match state {
        None => label.to_owned(),
        Some(Choice::Include) => format!("+ {label}"),
        Some(Choice::Exclude) => format!("− {label}"),
    };
    let press = on_press.clone();
    if !studio() {
        let part = match state {
            None => Part::Chip(false),
            Some(Choice::Include) => Part::Chip(true),
            Some(Choice::Exclude) => Part::Refused,
        };
        return chip_button(shown, part, Some(press));
    }
    let b = button(text(shown).size(13).font(medium()).color(match state {
        None => muted(),
        Some(Choice::Include) => Color::WHITE,
        Some(Choice::Exclude) => red(),
    }))
    .padding([7, 14])
    .on_press(on_press)
    .style(move |_, status| button::Style {
        background: Some(match state {
            Some(Choice::Include) => accent_gradient(),
            Some(Choice::Exclude) => fill_color(red().scale_alpha(0.12)),
            None if status == button::Status::Hovered => fill_color(surface2()),
            None => fill_color(surface()),
        }),
        border: Border {
            color: match state {
                Some(Choice::Include) => Color::TRANSPARENT,
                Some(Choice::Exclude) => red().scale_alpha(0.6),
                None => line_color(),
            },
            width: 1.0,
            radius: round(ROUND).into(),
        },
        text_color: ink(),
        ..button::Style::default()
    });
    nav::target(b, Some(press)).radius(18.0).into()
}

/// A chip in the theme's shape.
fn chip_button<'a>(
    label: impl text::IntoFragment<'a>,
    part: Part,
    on_press: Option<Message>,
) -> Element<'a, Message> {
    use look::Look;
    let on = part == Part::Chip(true);
    let press = on_press.clone();
    let enabled = on_press.is_some();
    // (Those without a box are bigger, and need no room inside one.)
    let (size, pad) = match now() {
        Look::Billboard | Look::Sumi | Look::Magazine | Look::LightsOut => (15, [8, 6]),
        Look::BigType => (15, [14, 20]),
        Look::Terminal => (14, [7, 6]),
        _ => (14, [8, 16]),
    };
    let b = button(
        text(label)
            .size(size)
            .font(if on { semi() } else { medium() })
            .color(skin::part_ink(part)),
    )
    .padding(pad)
    .on_press_maybe(on_press);
    nav::target(shaped(b, part, enabled), press)
        .radius(18.0)
        .into()
}

pub(super) fn chip<'a>(
    label: impl text::IntoFragment<'a>,
    on: bool,
    on_press: Option<Message>,
) -> Element<'a, Message> {
    if !studio() {
        return chip_button(label, Part::Chip(on), on_press);
    }
    let press = on_press.clone();
    let b =
        button(
            text(label)
                .size(13)
                .font(medium())
                .color(if on { Color::WHITE } else { muted() }),
        )
        .padding([7, 14])
        .on_press_maybe(on_press)
        .style(move |_, status| button::Style {
            background: Some(if on {
                accent_gradient()
            } else if status == button::Status::Hovered {
                fill_color(surface2())
            } else {
                fill_color(surface())
            }),
            border: Border {
                color: if on { Color::TRANSPARENT } else { line_color() },
                width: 1.0,
                radius: round(ROUND).into(),
            },
            text_color: ink(),
            ..button::Style::default()
        });
    nav::target(b, press).radius(18.0).into()
}

// ── Fields ────────────────────────────────────────────────────────────

pub(super) fn field<'a>(placeholder: &str, value: &str) -> text_input::TextInput<'a, Message> {
    text_input(placeholder, value)
        .padding([10, 14])
        .font(regular())
        .size(14.0 * desk().scale)
        .style(field_style)
}

pub(super) fn field_style(_: &Theme, status: text_input::Status) -> text_input::Style {
    let focused = matches!(status, text_input::Status::Focused { .. });
    text_input::Style {
        background: fill_color(surface()),
        border: Border {
            color: if focused { accent() } else { line_color() },
            width: 1.0,
            radius: round(10.0).into(),
        },
        icon: muted(),
        placeholder: faint(),
        value: ink(),
        selection: accent().scale_alpha(0.4),
    }
}

/// A checkbox whose label can be clicked too.
pub(super) fn check<'a>(
    label: impl text::IntoFragment<'a>,
    on: bool,
    on_toggle: impl Fn(bool) -> Message + 'a,
) -> Element<'a, Message> {
    let flip = on_toggle(!on);
    let boxed = checkbox(on)
        .on_toggle(on_toggle)
        .size(16)
        .style(|_, status| {
            let (checked, hovered) = match status {
                checkbox::Status::Active { is_checked } => (is_checked, false),
                checkbox::Status::Hovered { is_checked } => (is_checked, true),
                checkbox::Status::Disabled { is_checked } => (is_checked, false),
            };
            checkbox::Style {
                background: fill_color(if checked {
                    accent()
                } else if hovered {
                    surface2()
                } else {
                    surface()
                }),
                icon_color: on_accent(),
                border: Border {
                    color: if checked { accent() } else { line_color() },
                    width: 1.0,
                    radius: round(5.0).into(),
                },
                text_color: Some(ink()),
            }
        });
    let area = mouse_area(
        row![boxed, text(label).size(14).color(ink())]
            .spacing(10)
            .align_y(Alignment::Center),
    )
    .on_press(flip.clone())
    .interaction(iced::mouse::Interaction::Pointer);
    nav::target(area, Some(flip)).radius(6.0).into()
}

pub(super) fn pick_style(_: &Theme, _: pick_list::Status) -> pick_list::Style {
    pick_list::Style {
        text_color: ink(),
        placeholder_color: faint(),
        handle_color: muted(),
        background: fill_color(surface2()),
        border: Border {
            color: line_color(),
            width: 1.0,
            radius: round(8.0).into(),
        },
    }
}

pub(super) fn menu_style(_: &Theme) -> iced::overlay::menu::Style {
    iced::overlay::menu::Style {
        background: fill_color(if studio() { surface2() } else { raised() }),
        border: Border {
            color: line_color(),
            width: 1.0,
            radius: round(8.0).into(),
        },
        text_color: ink(),
        selected_text_color: if studio() { Color::WHITE } else { on_accent() },
        selected_background: fill_color(if studio() {
            accent().scale_alpha(0.6)
        } else {
            accent()
        }),
        shadow: Shadow {
            color: Color::BLACK.scale_alpha(0.4),
            offset: Vector::new(0.0, 8.0),
            blur_radius: 20.0,
        },
    }
}

/// A dropdown in the app's colors.
pub(super) fn dropdown<'a, T>(
    options: Vec<T>,
    selected: Option<T>,
    on_select: impl Fn(T) -> Message + 'a,
) -> Element<'a, Message>
where
    T: ToString + PartialEq + Clone + 'a,
{
    // (With a controller: its options listed to pick from.)
    let choices = options
        .iter()
        .map(|o| (o.to_string(), on_select(o.clone())))
        .collect();
    let chosen = selected
        .as_ref()
        .and_then(|s| options.iter().position(|o| o == s));
    let list = pick_list(options, selected, on_select)
        .font(regular())
        .text_size(13.0 * desk().scale)
        .padding([7, 10])
        .style(pick_style)
        .menu_style(menu_style);
    nav::choice(list, choices, chosen).into()
}

pub(super) fn scroll_style(_: &Theme, _: scrollable::Status) -> scrollable::Style {
    let rail = scrollable::Rail {
        background: None,
        border: Border::default(),
        scroller: scrollable::Scroller {
            background: fill_color(line_color()),
            border: rounded(ROUND),
        },
    };
    scrollable::Style {
        container: container::Style::default(),
        vertical_rail: rail,
        horizontal_rail: rail,
        gap: None,
        auto_scroll: scrollable::AutoScroll {
            background: fill_color(surface()),
            border: rounded(ROUND),
            shadow: Shadow::default(),
            icon: ink(),
        },
    }
}

/// A page's content, scrolling, with the usual margins.
/// Android has no file manager to open, nor dialogs to pick files and
/// folders with: what needs them is left out there.
pub(super) const DESKTOP: bool = !cfg!(target_os = "android");

/// A field you'd paste into (an address, a key): on Android, whose
/// keyboards can't paste into the app, with a Paste button beside it.
/// `set` is what the field does with text (its `on_input`).
pub(super) fn pasteable<'a>(
    input: text_input::TextInput<'a, Message>,
    set: impl Fn(String) -> Message + Send + Sync + 'static,
) -> Element<'a, Message> {
    if DESKTOP {
        return input.into();
    }
    let paste = super::Message::Paste(super::Paste(std::sync::Arc::new(set)));
    row![input.width(Fill), small("Paste", Some(paste))]
        .spacing(8)
        .align_y(Alignment::Center)
        .into()
}

/// What the app runs on, in words.
pub(super) const HERE: &str = if DESKTOP {
    "this computer"
} else {
    "this phone"
};

/// `e` on computers; nothing on Android (see [`DESKTOP`]).
pub(super) fn desktop_only<'a>(e: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    if DESKTOP {
        e.into()
    } else {
        iced::widget::space().width(0).height(0).into()
    }
}

// Is the window narrow (a phone's)? Then the app has a phone's layout
// (gui/phone.rs): a bar on top, tabs along the bottom, pages in one
// column. Kept for the thread that draws (the app's, or a test's).
thread_local! {
    // (Clippy asks for `const` on Android, where it already is.)
    #[allow(clippy::missing_const_for_thread_local)]
    static WIDTH: std::cell::Cell<f32> = const { std::cell::Cell::new(1440.0) };
}

/// How wide a window has to be for the sidebar.
pub(super) const COMPACT_BELOW: f32 = 720.0;

/// `e` in a computer's layout; nothing in a phone's.
pub(super) fn desktop_layout<'a>(e: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    if compact() {
        space().width(0).height(0).into()
    } else {
        e.into()
    }
}

pub(super) fn compact() -> bool {
    WIDTH.with(std::cell::Cell::get) < COMPACT_BELOW
}

pub(super) fn window_width() -> f32 {
    WIDTH.with(std::cell::Cell::get)
}

thread_local! {
    #[allow(clippy::missing_const_for_thread_local)]
    static HEIGHT: std::cell::Cell<f32> = const { std::cell::Cell::new(900.0) };
}

pub(super) fn window_height() -> f32 {
    HEIGHT.with(std::cell::Cell::get)
}

pub(super) fn set_height(height: f32) {
    HEIGHT.with(|h| h.set(height));
}

/// The window's width (logical pixels), as it changes.
pub(super) fn set_width(width: f32) {
    WIDTH.with(|w| w.set(width));
}

/// The page's side margin.
pub(super) fn side() -> f32 {
    if compact() { 16.0 } else { desk().side }
}

/// `px` wide on computers; as wide as there is on a phone (fields and
/// pickers in forms).
pub(super) fn w(px: f32) -> iced::Length {
    if compact() {
        Fill
    } else {
        iced::Length::Fixed(px)
    }
}

/// Things side by side on computers; one under another on a phone.
pub(super) fn line<'a>(items: Vec<Element<'a, Message>>) -> Element<'a, Message> {
    if compact() {
        Column::with_children(items).spacing(8).width(Fill).into()
    } else {
        Row::with_children(items)
            .spacing(10)
            .align_y(Alignment::Center)
            .into()
    }
}

/// A poster's size: `desktop`'s on computers; on a phone, three to a row.
pub(super) fn poster_size(desktop: (f32, f32)) -> (f32, f32) {
    if !compact() {
        return desktop;
    }
    let width = WIDTH.with(std::cell::Cell::get);
    let w = ((width - 2.0 * side() - 2.0 * POSTER_GAP) / 3.0).floor();
    (w, (w * desktop.1 / desktop.0).round())
}

/// The gap between posters on a phone.
pub(super) const POSTER_GAP: f32 = 10.0;

pub(super) fn page<'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    let margin = [if compact() { 14.0 } else { 28.0 }, side()];
    scrollable(container(content).padding(margin).width(Fill))
        .height(Fill)
        .style(scroll_style)
        .into()
}

/// How far ahead of the screen (in pixels) a list's end asks for its next
/// page, so it's there before you reach it.
const AHEAD: f32 = 900.0;

/// The end of a list read a page at a time, for endless scrolling: while
/// there's more, it asks (`ask`) for the next page as it comes within
/// [`AHEAD`] of the screen, scrolled to or not (a list too short to scroll
/// fills itself), and again each page (`next`) while it's still there. If
/// a page couldn't be had, why, and a button to try again. None at the
/// very end.
pub(super) fn list_end<'a>(
    more: &crate::app::discover_ui::More,
    next: Option<u32>,
    ask: Message,
) -> Option<Element<'a, Message>> {
    use crate::app::discover_ui::More;
    let end: Element<'a, Message> = match (more, next) {
        (More::Failed(e), _) => column![
            error_text(format!("Couldn't load more: {e}")),
            secondary("Try again", Some(ask)),
        ]
        .spacing(10)
        .into(),
        (_, None) => return None,
        (_, Some(page)) => iced::widget::sensor(weak("Loading more…"))
            .on_show(move |_| ask.clone())
            .anticipate(AHEAD)
            .key(page)
            .into(),
    };
    Some(container(end).padding([16, 0]).into())
}

// ── Progress ──────────────────────────────────────────────────────────

pub(super) fn bar<'a>(value: f32, color: Color, girth: f32) -> Element<'a, Message> {
    if studio() {
        return bar_on(value, color, girth, surface2());
    }
    // (What's green in Studio is how far you are: the theme's own color
    // for that.)
    paint::meter_bar(value, themed_progress(color), girth)
}

/// The same, over a picture.
pub(super) fn bar_over<'a>(
    value: f32,
    color: Color,
    girth: f32,
    back: f32,
) -> Element<'a, Message> {
    if studio() {
        return bar_on(value, color, girth, Color::WHITE.scale_alpha(back));
    }
    paint::meter_bar(value, themed_progress(color), girth)
}

fn themed_progress(c: Color) -> Color {
    if c == green() || c == accent() {
        progress()
    } else {
        c
    }
}

fn bar_on<'a>(value: f32, color: Color, girth: f32, back: Color) -> Element<'a, Message> {
    progress_bar(0.0..=1.0, value.clamp(0.0, 1.0))
        .girth(girth)
        .style(move |_| progress_bar::Style {
            background: fill_color(back),
            bar: fill_color(color),
            border: rounded(ROUND),
        })
        .into()
}

// ── Pictures ──────────────────────────────────────────────────────────

/// A cover (or banner), rounded with a shadow; a plain box until it's here.
pub(super) fn picture<'a>(
    handle: Option<image::Handle>,
    w: impl Into<Length>,
    h: impl Into<Length>,
    radius: f32,
) -> Element<'a, Message> {
    let (w, h) = (w.into(), h.into());
    // (Rounded as the theme has it; `radius` is Studio's.)
    let corner = radius * desk().round;
    match handle {
        Some(handle) => container(
            image(handle)
                .width(w)
                .height(h)
                .content_fit(ContentFit::Cover)
                .border_radius(corner),
        )
        .style(move |_| container::Style {
            shadow: Shadow {
                color: Color::BLACK.scale_alpha(0.45),
                offset: Vector::new(0.0, 8.0),
                blur_radius: 20.0,
            },
            border: rounded(radius),
            ..Default::default()
        })
        .into(),
        None => container(space())
            .width(w)
            .height(h)
            .style(move |_| container::Style {
                background: Some(fill_color(surface2())),
                border: rounded(radius),
                ..Default::default()
            })
            .into(),
    }
}

// ── Dialogs ───────────────────────────────────────────────────────────

/// `content` in a box over the dimmed page; clicking outside sends
/// `dismiss`.
pub(super) fn dialog<'a>(
    base: Element<'a, Message>,
    content: Element<'a, Message>,
    width: f32,
    dismiss: Message,
) -> Element<'a, Message> {
    if compact() {
        return sheet(base, content, dismiss);
    }
    let panel = container(scrollable(content).style(scroll_style))
        .padding(24)
        .max_width(width)
        .max_height(760)
        .style(|_| container::Style {
            background: Some(fill_color(raised())),
            border: Border {
                color: line_color(),
                width: 1.0,
                radius: round(16.0).into(),
            },
            shadow: Shadow {
                color: Color::BLACK.scale_alpha(0.6),
                offset: Vector::new(0.0, 16.0),
                blur_radius: 48.0,
            },
            ..Default::default()
        });
    // (The controller's focus kept in it while it's open.)
    stack![
        base,
        nav::layer(opaque(
            mouse_area(
                container(opaque(panel))
                    .center(Fill)
                    .style(|_| fill(Color::BLACK.scale_alpha(0.55)))
            )
            .on_press(dismiss)
        ))
    ]
    .into()
}

/// A phone's dialog: a sheet from the bottom, as wide as the screen.
fn sheet<'a>(
    base: Element<'a, Message>,
    content: Element<'a, Message>,
    dismiss: Message,
) -> Element<'a, Message> {
    let handle = container(space().width(36).height(4))
        .style(|_| pill(Color::WHITE.scale_alpha(0.25)))
        .center_x(Fill);
    let panel = container(
        column![
            handle,
            scrollable(container(content).padding([4, 18]).width(Fill)).style(scroll_style)
        ]
        .spacing(12),
    )
    .padding(iced::Padding {
        top: 10.0,
        right: 0.0,
        bottom: 18.0,
        left: 0.0,
    })
    .width(Fill)
    .style(|_| container::Style {
        background: Some(fill_color(raised())),
        border: Border {
            color: line_color(),
            width: 1.0,
            radius: iced::border::Radius {
                top_left: round(20.0),
                top_right: round(20.0),
                bottom_right: 0.0,
                bottom_left: 0.0,
            },
        },
        ..Default::default()
    });
    // The dimmed page above the sheet closes it.
    let above = mouse_area(
        container(space())
            .width(Fill)
            .height(iced::Length::FillPortion(1)),
    )
    .on_press(dismiss);
    stack![
        base,
        nav::layer(opaque(
            container(
                // (A tall sheet still leaves a strip of the page showing.)
                column![above, opaque(panel)]
                    .height(Fill)
                    .padding(iced::Padding {
                        top: 56.0,
                        ..iced::Padding::ZERO
                    })
            )
            .style(|_| fill(Color::BLACK.scale_alpha(0.55)))
        ))
    ]
    .into()
}

/// A dialog's heading and what it's about.
pub(super) fn dialog_title<'a>(title: String, note: Option<String>) -> Element<'a, Message> {
    let title: Element<'a, Message> = if studio() {
        text(title).size(20).font(bold()).color(ink()).into()
    } else {
        // (Display letters are for being big: small, they're hard to read.)
        let size = desk().heading.max(22.0);
        title_text(title, size, false)
    };
    let mut c = column![title].spacing(6);
    if let Some(n) = note {
        c = c.push(weak(n));
    }
    c.into()
}

pub(super) fn gap<'a>(h: f32) -> Element<'a, Message> {
    Space::new().height(h).into()
}

/// A field with its name beside it (a phone's: above it), and what goes
/// after it.
pub(super) fn labelled<'a>(
    name: &'a str,
    input: Element<'a, Message>,
    after: Option<Element<'a, Message>>,
) -> Element<'a, Message> {
    let name = text(name).size(14).color(muted());
    if compact() {
        let mut c = column![name, input].spacing(6);
        if let Some(a) = after {
            c = c.push(a);
        }
        return c.into();
    }
    let mut r = row![name.width(80), input]
        .spacing(10)
        .align_y(Alignment::Center);
    if let Some(a) = after {
        r = r.push(a);
    }
    r.into()
}
