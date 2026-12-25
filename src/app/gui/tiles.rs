//! Posters and "Continue watching", as the themes draw them. (Studio's are
//! drawn by the pages themselves: `library`, `manga`, `vn`, `discover`.)

use iced::border::Radius;
use iced::widget::image::{FilterMethod, Handle};
use iced::widget::{Column, Row, button, column, container, row, scrollable, space, stack};
use iced::{Alignment, Color, Element, Fill, Padding, Rectangle, Shadow, Vector};

use super::backdrop::pane;
use super::look::{Look, Shelf, desk, now};
use super::paint::*;
use super::skin::{self, Part, petal_corners, tube, window};
use super::style::*;
use super::{Message, nav};

// ── Pictures ──────────────────────────────────────────────────────────

/// A picture filling `b`, cut to it; a plain box until it's here.
pub(super) fn photo(
    r: &mut iced::Renderer,
    art: Option<&Handle>,
    b: Rectangle,
    radius: impl Into<Radius>,
) {
    let radius = radius.into();
    match art.and_then(|h| Some((h, filling(r, h, b, 0.5)?))) {
        Some((h, at)) => draw(r, h.clone(), at, b, radius, 1.0, FilterMethod::Linear),
        None => quad(r, b, radius, surface2()),
    }
}

/// Where all of `art` goes for it to fill `b`: what's cut off its top, as
/// a part of what's cut off.
fn filling(r: &iced::Renderer, art: &Handle, b: Rectangle, top: f32) -> Option<Rectangle> {
    use iced::advanced::image::Renderer as _;
    let size = r.measure_image(art)?;
    let (w, h) = (size.width as f32, size.height as f32);
    let scale = (b.width / w).max(b.height / h);
    let (w, h) = (w * scale, h * scale);
    Some(rect(
        b.x + (b.width - w) / 2.0,
        b.y + (b.height - h) * top,
        w,
        h,
    ))
}

/// A picture cut to any shape: `sides` says where it starts and ends (from
/// the left) at each height (from the top), in rows `step` high.
fn cut_photo(
    r: &mut iced::Renderer,
    art: Option<&Handle>,
    b: Rectangle,
    step: f32,
    sides: impl Fn(f32) -> (f32, f32),
) {
    let at = art.and_then(|h| Some((h, filling(r, h, b, 0.5)?)));
    // Rows alike are drawn as one.
    let mut y = 0.0;
    while y < b.height {
        let (from, to) = sides(y);
        let mut end = (y + step).min(b.height);
        while end < b.height && sides(end) == (from, to) {
            end = (end + step).min(b.height);
        }
        let row = rect(b.x + from, b.y + y, to - from, end - y);
        match &at {
            Some((h, at)) => draw(r, (*h).clone(), *at, row, 0.0, 1.0, FilterMethod::Linear),
            None => quad(r, row, 0.0, surface2()),
        }
        y = end;
    }
}

/// With its top left and bottom right corners cut off.
fn cornerless(by: f32, b: Rectangle) -> impl Fn(f32) -> (f32, f32) {
    let (w, h) = (b.width, b.height);
    move |y| ((by - y - 0.5).max(0.0), w - (y + 0.5 - (h - by)).max(0.0))
}

/// Darker towards the bottom, for words over a picture.
fn shade(r: &mut iced::Renderer, b: Rectangle, radius: impl Into<Radius>, from: f32, c: Color) {
    quad(
        r,
        b,
        radius,
        down(&[
            (0.0, c.scale_alpha(0.0)),
            (from, c.scale_alpha(0.0)),
            (1.0, c.scale_alpha(0.94)),
        ]),
    );
}

/// A line around something the pointer's over, in its own light.
fn ring(r: &mut iced::Renderer, b: Rectangle, radius: f32, gap: f32, width: f32, c: Color) {
    shaded(
        r,
        b.expand(gap + width),
        radius + gap + width,
        Color::TRANSPARENT,
        width,
        c,
        glow(c.scale_alpha(0.55), 26.0),
    );
}

/// How wide a page's content is.
pub(super) fn room() -> f32 {
    let d = desk();
    let beside = if compact() || !super::look::beside_sidebar() {
        0.0
    } else {
        d.sidebar + d.float
    };
    (window_width() - beside - 2.0 * side()).max(240.0)
}

// ── Posters ───────────────────────────────────────────────────────────

/// A series, on a page of them.
pub(super) struct Poster<'a> {
    pub art: Option<Handle>,
    pub title: &'a str,
    /// Its title in its own language (upright beside Sumi's).
    pub native: Option<&'a str>,
    /// What it is to you ("Watching", "In library"), in Studio's color for
    /// it; and what's known about it ("★ 85%", "↓ 40%").
    pub tags: Vec<(String, Color)>,
    pub marks: Vec<(String, Color)>,
    /// How far you are.
    pub progress: f32,
    pub lines: Vec<(String, Color)>,
    /// Its status and score, to change.
    pub under: Option<Element<'a, Message>>,
    pub open: Message,
}

/// Posters, as many to a row as fit.
pub(super) fn posters<'a>(
    list: impl IntoIterator<Item = Poster<'a>>,
    leading: bool,
) -> Element<'a, Message> {
    let d = desk();
    let (gap_x, gap_y) = if compact() {
        (POSTER_GAP, 18.0)
    } else {
        d.gaps
    };
    let cards = list
        .into_iter()
        .enumerate()
        .map(|(n, p)| poster(p, n, leading));
    Row::with_children(cards)
        .spacing(gap_x)
        .wrap()
        .vertical_spacing(gap_y)
        .into()
}

/// `n`: where it is on the page (some themes' take turns looking
/// different); `leading`: the page's first two may be bigger.
pub(super) fn poster(p: Poster<'_>, n: usize, leading: bool) -> Element<'_, Message> {
    let look = now();
    if look == Look::Terminal {
        return terminal_row(p);
    }
    let small = compact();
    let (w, h) = poster_size(desk().poster);
    let big = leading && look == Look::Magazine && !small && n < 2 && room() > 780.0;
    let (w, h) = if big {
        (w * 2.0 + desk().gaps.0, h)
    } else {
        (w, h)
    };
    let open = p.open.clone();
    let radius = desk().cover;

    if small {
        // (Three to a row: a frame's room comes out of the picture.)
        let pic = cover(&p, w, h, n);
        let words = words(&p, w, 13.0, false);
        return nav::tap(column![pic, words].spacing(8).width(w), open)
            .radius(radius)
            .into();
    }
    match look {
        Look::Glass => {
            let (iw, ih) = (w - 16.0, ((w - 16.0) * h / w).round());
            let inside = column![cover(&p, iw, ih, n), words(&p, iw - 6.0, 14.0, false)]
                .spacing(10)
                .align_x(Alignment::Center);
            let mut c = column![nav::tap(inside, open).radius(18.0)].spacing(8);
            c = c.push(p.under);
            let c = container(c).padding([8, 8]).width(w);
            dressed(c)
                .under(|r, b, hot| {
                    pane(r, b, 26.0);
                    if hot {
                        quad(r, b, 26.0, white(0.09));
                    }
                })
                .layered()
                .into()
        }
        Look::Study => {
            // On a shelf: the plank runs on from book to book.
            let across = w + 34.0;
            let book = container(cover(&p, w, h, n)).padding([0, 17]);
            let plank = container(words(&p, w, 16.0, false))
                .padding(Padding {
                    top: 10.0,
                    right: 17.0,
                    bottom: 9.0,
                    left: 17.0,
                })
                .width(across);
            let plank = dressed(plank).under(|r, b, _| wood(r, b)).layered();
            let mut c = column![nav::tap(column![book, plank], open).radius(4.0)].width(across);
            if let Some(u) = p.under {
                c = c.push(container(u).padding(Padding {
                    top: 12.0,
                    right: 17.0,
                    bottom: 0.0,
                    left: 17.0,
                }));
            }
            c.into()
        }
        Look::Vhs => {
            let pic = cover(&p, w, h, n);
            let label = container(words(&p, w - 46.0, 14.0, false))
                .padding(Padding {
                    top: 9.0,
                    right: 9.0,
                    bottom: 6.0,
                    left: 9.0,
                })
                .width(w - 26.0);
            let label = dressed(label)
                .under(move |r, b, _| {
                    let c = [0xe63946, 0x2b6fe0, 0x35b56a][n % 3];
                    shaded(
                        r,
                        b,
                        2.0,
                        hex(0xfdf8e6),
                        0.0,
                        Color::TRANSPARENT,
                        drop_shadow(3.0, 6.0, 0.4),
                    );
                    quad(r, rect(b.x, b.y, b.width, 5.0), 0.0, hex(c));
                })
                .layered();
            let label = container(label).padding(Padding {
                top: h - 30.0,
                right: 0.0,
                bottom: 0.0,
                left: 20.0,
            });
            let c = column![nav::tap(stack![pic, label], open).radius(2.0)]
                .width(w)
                .spacing(8);
            c.push(p.under).into()
        }
        Look::BigType => {
            let (iw, tw) = (w + 8.0, w + 36.0);
            let ih = (iw * h / w).round();
            let inside = column![cover(&p, iw, ih, n), words(&p, iw, 20.0, false)]
                .spacing(12)
                .width(iw);
            let mut c = column![nav::tap(inside, open).radius(0.0)].spacing(8);
            c = c.push(p.under);
            dressed(container(c).padding(14).width(tw))
                .under(|r, b, hot| {
                    let b = rect(b.x, b.y, b.width + 2.0, b.height + 2.0);
                    edged(r, b, 0.0, bg(), 2.0, line_color());
                    if hot {
                        edged(r, b, 0.0, bg(), 5.0, accent());
                    }
                })
                .layered()
                .into()
        }
        Look::Sumi => {
            // Its own title down its side, as on a spine.
            let pic = cover(&p, w, h, n);
            let native = p
                .native
                .filter(|t| t.chars().any(|c| u32::from(c) > 0x2e7f))
                .unwrap_or_default();
            let mut down = Column::new().width(24).align_x(Alignment::Center);
            for c in native.chars().filter(|c| !c.is_whitespace()).take(11) {
                down = down.push(
                    iced::widget::text(upright(c))
                        .size(17)
                        .font(display())
                        .color(ink())
                        .line_height(iced::widget::text::LineHeight::Absolute(21.5.into())),
                );
            }
            let book = row![pic, down].spacing(8);
            let tw = w + 32.0;
            let c = column![
                nav::tap(
                    column![book, words(&p, w, 16.0, false)]
                        .spacing(10)
                        .width(tw),
                    open
                )
                .radius(0.0)
            ]
            .width(tw)
            .spacing(8);
            c.push(p.under.map(|u| container(u).width(w))).into()
        }
        _ => {
            let size = match look {
                Look::Festival | Look::Magazine if !big => 18.0,
                Look::Magazine => 30.0,
                _ => 15.0,
            };
            let c = column![
                nav::tap(
                    column![cover(&p, w, h, n), words(&p, w, size, big)]
                        .spacing(if look == Look::MangaNight { 16 } else { 11 })
                        .width(w),
                    open
                )
                .radius(radius)
            ]
            .width(w)
            .spacing(8);
            c.push(p.under.map(|u| container(u).max_width(200))).into()
        }
    }
}

/// How a character's written in a line that goes down.
fn upright(c: char) -> &'static str {
    // (The long vowel's line, and brackets, turn with it; everything else
    // is as it is.)
    match c {
        'ー' | '―' | '—' | '－' | '-' | '〜' | '～' => "｜",
        '「' => "﹁",
        '」' => "﹂",
        '『' => "﹃",
        '』' => "﹄",
        '（' | '(' => "︵",
        '）' | ')' => "︶",
        '…' => "︙",
        _ => leak(c),
    }
}

/// A character as a string that lasts (there are only so many).
fn leak(c: char) -> &'static str {
    use std::cell::RefCell;
    use std::collections::HashMap;
    thread_local! {
        static KEPT: RefCell<HashMap<char, &'static str>> = RefCell::default();
    }
    KEPT.with_borrow_mut(|k| {
        *k.entry(c)
            .or_insert_with(|| Box::leak(c.to_string().into()))
    })
}

/// A shelf's plank.
fn wood(r: &mut iced::Renderer, b: Rectangle) {
    shaded(
        r,
        b,
        0.0,
        down(&[(0.0, hex(0x7a4a26)), (1.0, hex(0x54301a))]),
        0.0,
        Color::TRANSPARENT,
        drop_shadow(12.0, 14.0, 0.4),
    );
    for i in 0..(b.height / 7.0) as usize {
        let y = b.y + 5.0 + i as f32 * 7.0;
        quad(r, rect(b.x, y, b.width, 1.0), 0.0, black(0.13));
        quad(
            r,
            rect(b.x, y + 3.0, b.width, 1.0),
            0.0,
            hex(0xffd296).scale_alpha(0.05),
        );
    }
    quad(r, rect(b.x, b.y, b.width, 2.0), 0.0, hex(0xb07a47));
}

/// A title and what's under it.
fn words<'a>(p: &Poster<'a>, w: f32, size: f32, big: bool) -> Element<'a, Message> {
    let look = now();
    let (font, wide) = match look {
        Look::Theatre => (display(), 0.56),
        Look::Sumi => (display(), 0.52),
        Look::Study => (display(), 0.44),
        Look::BigType | Look::Magazine => (display(), 0.42),
        Look::Festival => (display(), 0.52),
        Look::Vhs => (iced::Font::with_name("Permanent Marker"), 0.6),
        Look::MangaNight | Look::Mochi => (bold(), 0.56),
        Look::Quest => (regular(), 0.55),
        Look::Aurora => (medium(), 0.55),
        _ => (semi(), 0.56),
    };
    // Two lines, whatever they hold, so rows line up.
    let fits = ((2.0 * w / (size * wide)) * 0.9) as usize;
    let paper = look == Look::Vhs;
    let title = iced::widget::text(clip(p.title, fits.max(12)))
        .size(size)
        .font(font)
        .color(if paper { hex(0x17171f) } else { ink() })
        .line_height(iced::widget::text::LineHeight::Relative(1.2))
        .height((size * 1.2 * if big { 1.0 } else { 2.0 }).ceil())
        .width(Fill);
    let centered = matches!(look, Look::Theatre | Look::Aurora | Look::Festival);
    let title = if centered {
        title.align_x(iced::widget::text::Alignment::Center)
    } else {
        title
    };
    let mut c = Column::new().spacing(3).width(w);
    if centered {
        c = c.align_x(Alignment::Center);
    }
    // (Magazine says what it is to you over its title, not on the cover.)
    if look == Look::Magazine {
        let kicker = p.tags.first().map_or("", |t| t.0.as_str()).to_uppercase();
        c = c.push(text(kicker).size(11).font(semi()).color(accent()));
    }
    c = c.push(title);
    for (line, color) in p.lines.iter().take(2) {
        if line.is_empty() && p.lines.len() > 1 {
            // (Kept, for rows to line up.)
            c = c.push(text(" ").size(12));
            continue;
        }
        let color = if paper { hex(0x43434f) } else { *color };
        c = c.push(
            text(clip(line, ((w / 6.0) as usize).max(12)))
                .size(12)
                .color(color)
                .wrapping(text::Wrapping::None),
        );
    }
    c.into()
}

/// A tag's colors: what it's on, what's written, and the line around it.
fn tag_colors(c: Color) -> (Color, Color, Option<Color>) {
    let (watching, done, waiting) = (c == blue(), c == green(), c == gold());
    match now() {
        Look::Glass => (hex(0x0a0e18).scale_alpha(0.68), Color::WHITE, None),
        Look::Theatre => (hex(0x120407).scale_alpha(0.88), hex(0xf3d48b), None),
        Look::Billboard => (hex(0x070708).scale_alpha(0.86), Color::WHITE, None),
        Look::LightsOut => (black(0.74), Color::WHITE, None),
        Look::Neon => {
            let (ink, line) = if done {
                (0xffb1e4, 0xff3db4)
            } else if waiting {
                (0xffe07a, 0xe0b020)
            } else if watching {
                (0x8df3ff, 0x1fd9f5)
            } else {
                (0xe3d7ff, 0x8d73c9)
            };
            (hex(0x090514).scale_alpha(0.86), hex(ink), Some(hex(line)))
        }
        Look::Sumi => (bg(), if watching { hex(0xff8a72) } else { ink() }, None),
        Look::MangaNight => (
            if watching { accent() } else { Color::WHITE },
            Color::BLACK,
            None,
        ),
        Look::Cockpit => {
            if watching {
                (accent(), on_accent(), None)
            } else if waiting {
                (bg(), hex(0xffc46b), None)
            } else {
                (bg(), progress(), None)
            }
        }
        Look::Quest => (hex(0x0d1244), Color::WHITE, Some(Color::WHITE)),
        Look::Aurora => (hex(0x051226).scale_alpha(0.84), ink(), None),
        Look::Study => (hex(0x1d3128).scale_alpha(0.94), ink(), Some(accent())),
        Look::Hifi => (
            hex(0x151617),
            if done { hex(0x8fe388) } else { hex(0xffb84d) },
            None,
        ),
        Look::Mochi => {
            let (paper, ink) = if done {
                (0x8ff0c8, 0x06382a)
            } else if waiting {
                (0xffe08a, 0x3f2c00)
            } else if watching {
                (0xa9d4ff, 0x10294a)
            } else {
                (0xe6d4ff, 0x2f1650)
            };
            (hex(paper), hex(ink), None)
        }
        Look::BigType => {
            if watching {
                (accent(), on_accent(), None)
            } else {
                (bg(), ink(), None)
            }
        }
        Look::Sakura => (hex(0x1d1330).scale_alpha(0.88), hex(0xffd3e3), None),
        Look::Festival => (
            hex(if done {
                0x22307c
            } else if waiting {
                0x8a5a12
            } else if watching {
                0xd8401f
            } else {
                0x15101a
            }),
            Color::WHITE,
            None,
        ),
        // (White on it: no lighter than is readable.)
        _ => (
            Color {
                r: c.r * 0.5,
                g: c.g * 0.5,
                b: c.b * 0.5,
                a: 0.94,
            },
            Color::WHITE,
            None,
        ),
    }
}

/// Where a theme's tags go on a cover, how far in, and their corners.
fn tag_place() -> (Alignment, Alignment, f32, Radius) {
    use Alignment::{Center, End, Start};
    match now() {
        Look::Theatre => (Center, End, 6.0, 0.0.into()),
        Look::Billboard => (
            Start,
            Start,
            0.0,
            Radius {
                top_left: 6.0,
                top_right: 0.0,
                bottom_right: 6.0,
                bottom_left: 0.0,
            },
        ),
        Look::Sumi | Look::BigType => (Start, Start, 0.0, 0.0.into()),
        Look::MangaNight => (Start, Start, 0.0, 0.0.into()),
        Look::Quest => (Start, Start, 6.0, 0.0.into()),
        Look::Cockpit => (Start, Start, 14.0, 0.0.into()),
        Look::Aurora => (Center, End, 18.0, 99.0.into()),
        Look::Hifi => (Start, Start, 11.0, 3.0.into()),
        Look::Mochi => (Start, Start, 14.0, 99.0.into()),
        Look::Sakura => (
            End,
            Start,
            0.0,
            Radius {
                top_left: 0.0,
                top_right: 6.0,
                bottom_right: 0.0,
                bottom_left: 14.0,
            },
        ),
        Look::Festival => (
            Center,
            Start,
            9.0,
            Radius {
                top_left: 0.0,
                top_right: 0.0,
                bottom_right: 8.0,
                bottom_left: 8.0,
            },
        ),
        Look::Vhs => (Start, Start, 10.0, 3.0.into()),
        Look::Study => (Start, Start, 10.0, 3.0.into()),
        _ => (Start, Start, 10.0, desk().pill.min(99.0).into()),
    }
}

/// A cover in the theme's frame, with its tags: `w` by `h`, all of it.
fn cover<'a>(p: &Poster<'a>, w: f32, h: f32, n: usize) -> Element<'a, Message> {
    let look = now();
    let small = compact();
    let (x, y, inset_by, radius) = tag_place();
    let inset_by = if small { inset_by.min(7.0) } else { inset_by };
    let strip = look == Look::Theatre;
    let mut tags = Column::new().spacing(if strip { 0 } else { 5 }).align_x(x);
    if look != Look::Magazine {
        for (name, c) in &p.tags {
            let (paper, ink, line) = tag_colors(*c);
            let label = text(name.clone())
                .size(if small { 11 } else { 12 })
                .font(if look == Look::Quest {
                    regular()
                } else {
                    semi()
                })
                .color(ink);
            let label: Element<'_, Message> = if look == Look::Glass {
                row![dot(*c), label]
                    .spacing(6)
                    .align_y(Alignment::Center)
                    .into()
            } else {
                label.into()
            };
            let mut tag = container(label)
                .padding(if small { [2, 7] } else { [4, 11] })
                .style(move |_| container::Style {
                    background: Some(fill_color(paper)),
                    border: iced::Border {
                        color: line.unwrap_or(Color::TRANSPARENT),
                        width: if line.is_some() { 1.0 } else { 0.0 },
                        radius,
                    },
                    ..container::Style::default()
                });
            if strip {
                tag = tag.center_x(w - 12.0);
            }
            tags = tags.push(tag);
        }
    }
    // What's known about it: where the tags aren't.
    let mut marks = Column::new().spacing(5);
    for (name, c) in &p.marks {
        marks = marks.push(
            container(text(name.clone()).size(12).font(semi()).color(*c))
                .padding([3, 8])
                .style(move |_| container::Style {
                    background: Some(fill_color(Color { a: 0.88, ..bg() })),
                    border: rounded(ROUND),
                    ..container::Style::default()
                }),
        );
    }
    let low = y == Alignment::End;
    let edge = inset_by.max(10.0);
    let lift = if p.progress > 0.0 && !low { 10.0 } else { 0.0 };
    let place = |e: Column<'a, Message>, x, y, by: f32, lift: f32| {
        container(e)
            .width(w)
            .height(h)
            .align_x(x)
            .align_y(y)
            .padding(Padding {
                top: by,
                right: by,
                bottom: by + lift,
                left: by,
            })
    };
    let marks_y = if low {
        Alignment::Start
    } else {
        Alignment::End
    };
    let tags = place(tags, x, y, inset_by, 0.0);
    let content: Element<'a, Message> = if p.marks.is_empty() {
        tags.into()
    } else {
        stack![tags, place(marks, Alignment::Start, marks_y, edge, lift)].into()
    };
    let art = p.art.clone();
    let done = p.progress;
    let tagged = !p.tags.is_empty();
    dressed(content)
        .under(move |r, b, hot| cover_art(r, b, hot, art.as_ref(), done, tagged, n))
        .layered()
        .into()
}

/// The frame, the picture in it, and how far you are.
fn cover_art(
    r: &mut iced::Renderer,
    b: Rectangle,
    hot: bool,
    art: Option<&Handle>,
    done: f32,
    tagged: bool,
    n: usize,
) {
    let none = Color::TRANSPARENT;
    let shadow = drop_shadow(8.0, 20.0, 0.45);
    let radius = desk().cover;
    // Where the bar goes, if not along the bottom a little way in.
    let mut meter_at = rect(b.x + 12.0, b.y + b.height - 11.0, b.width - 24.0, 4.0);
    let backed = |r: &mut iced::Renderer, b: Rectangle, radius: Radius, shadow: Shadow| {
        shaded(r, b, radius, surface2(), 0.0, none, shadow);
    };
    match now() {
        Look::Theatre => {
            shaded(
                r,
                b,
                2.0,
                linear(
                    std::f32::consts::PI * 0.75,
                    &[
                        (0.0, hex(0xe9c57c)),
                        (0.4, hex(0xb98a3c)),
                        (0.75, hex(0x8a6430)),
                        (1.0, hex(0xd2a552)),
                    ],
                ),
                0.0,
                none,
                glow(
                    hex(0xffd68c).scale_alpha(if hot { 0.6 } else { 0.2 }),
                    if hot { 44.0 } else { 26.0 },
                ),
            );
            quad(r, inset(b, 5.0), 0.0, hex(0x1a0609));
            photo(r, art, inset(b, 6.0), 0.0);
            let up = if tagged { 30.0 } else { 0.0 };
            meter_at = rect(b.x + 6.0, b.y + b.height - 10.0 - up, b.width - 12.0, 4.0);
        }
        Look::Neon => {
            backed(r, b, radius.into(), drop_shadow(6.0, 16.0, 0.5));
            photo(r, art, b, radius);
            if hot {
                over_all(r, b, |r| tube(r, b, radius, n % 2 == 0));
            } else {
                over_all(r, b, |r| edged(r, b, radius, none, 1.0, line_color()));
            }
        }
        Look::MangaNight => {
            let (by, c) = if hot {
                (9.0, accent())
            } else {
                (6.0, hex(0x4a4a4a))
            };
            shaded(
                r,
                b,
                0.0,
                Color::WHITE,
                0.0,
                none,
                Shadow {
                    color: c,
                    offset: Vector::new(by, by),
                    blur_radius: 0.0,
                },
            );
            photo(r, art, inset(b, 4.0), 0.0);
            meter_at = rect(b.x + 4.0, b.y + b.height - 11.0, b.width - 8.0, 7.0);
        }
        Look::Cockpit => {
            cut_photo(r, art, b, 1.0, cornerless(12.0, b));
            let c = if hot { accent() } else { progress() };
            over_all(r, b, |r| {
                let c = c.scale_alpha(if hot { 1.0 } else { 0.75 });
                let long = if hot { 28.0 } else { 20.0 };
                let (right, bottom) = (b.x + b.width + 5.0, b.y + b.height + 5.0);
                quad(r, rect(right - long, b.y - 5.0, long, 2.0), 0.0, c);
                quad(r, rect(right - 2.0, b.y - 5.0, 2.0, long), 0.0, c);
                quad(r, rect(b.x - 5.0, bottom - 2.0, long, 2.0), 0.0, c);
                quad(r, rect(b.x - 5.0, bottom - long, 2.0, long), 0.0, c);
            });
            meter_at = rect(b.x + 12.0, b.y + b.height - 15.0, b.width - 32.0, 7.0);
        }
        Look::Quest => {
            quad(r, b, 0.0, hex(0x0a0c24));
            quad(
                r,
                inset(b, 2.0),
                0.0,
                if hot { accent() } else { Color::WHITE },
            );
            quad(r, inset(b, 5.0), 0.0, hex(0x0a0c24));
            photo(r, art, inset(b, 6.0), 0.0);
            meter_at = rect(b.x + 11.0, b.y + b.height - 21.0, b.width - 22.0, 10.0);
        }
        Look::Study => {
            // A book: its pages' edge to the right, its spine to the left.
            let front = rect(b.x, b.y, b.width - 6.0, b.height);
            let corners = Radius {
                top_left: 2.0,
                top_right: 4.0,
                bottom_right: 4.0,
                bottom_left: 2.0,
            };
            shaded(
                r,
                rect(b.x, b.y, b.width - 1.0, b.height),
                corners,
                hex(0x6b5c42),
                0.0,
                none,
                drop_shadow(4.0, 14.0, if hot { 0.75 } else { 0.5 }),
            );
            for (x, c) in [(5.0, 0xe9dcc0), (3.0, 0xa8997a), (2.0, 0xe9dcc0)] {
                let pages = rect(b.x, b.y + 1.0, b.width - 6.0 + x, b.height - 2.0);
                quad(r, pages, corners, hex(c));
            }
            photo(r, art, front, corners);
            over_all(r, b, |r| {
                quad(
                    r,
                    rect(front.x, front.y, 20.0, front.height),
                    corners,
                    across(&[
                        (0.0, black(0.55)),
                        (0.28, white(0.28)),
                        (0.45, black(0.08)),
                        (0.65, black(0.42)),
                        (1.0, black(0.0)),
                    ]),
                );
                if hot {
                    edged(r, front, corners, none, 2.0, accent());
                }
            });
            meter_at.width -= 6.0;
        }
        Look::Hifi => {
            quad(r, rect(b.x, b.y + 1.0, b.width, b.height), 5.0, white(0.14));
            quad(r, b, 5.0, if hot { hex(0x3a2206) } else { hex(0x111213) });
            photo(r, art, inset(b, 7.0), 2.0);
            over_all(r, b, |r| {
                let lip = rect(b.x + 7.0, b.y + 7.0, b.width - 14.0, 12.0);
                quad(r, lip, 0.0, down(&[(0.0, black(0.7)), (1.0, black(0.0))]));
                if hot {
                    edged(r, inset(b, 5.0), 3.0, none, 2.0, accent());
                }
            });
            meter_at = rect(b.x + 9.0, b.y + b.height - 18.0, b.width - 18.0, 9.0);
        }
        Look::Vhs => {
            shaded(
                r,
                b,
                2.0,
                hex(0x111119),
                1.0,
                if hot { accent() } else { hex(0x34344a) },
                drop_shadow(12.0, 18.0, 0.5),
            );
            let bands: &[(f32, u32)] = match n % 3 {
                0 => &[
                    (0.2, 0xe63946),
                    (0.4, 0xf3812f),
                    (0.6, 0xf7c52d),
                    (0.8, 0x35b56a),
                    (1.0, 0x2b6fe0),
                ],
                1 => &[(0.12, 0x111111), (0.78, 0xf3f3f8), (1.0, 0xe63946)],
                _ => &[(0.3, 0x2b6fe0), (1.0, 0x0c1f4d)],
            };
            let mut from = 0.0;
            for (to, c) in bands {
                let band = rect(
                    b.x + 1.0,
                    b.y + 1.0 + (b.height - 2.0) * from,
                    13.0,
                    (b.height - 2.0) * (to - from),
                );
                quad(r, band, 0.0, hex(*c));
                from = *to;
            }
            let front = rect(b.x + 14.0, b.y + 1.0, b.width - 15.0, b.height - 2.0);
            photo(r, art, front, 1.0);
            // (How far: over the label.)
            meter_at = rect(b.x + 22.0, b.y + b.height - 40.0, b.width - 32.0, 5.0);
        }
        Look::Mochi => {
            shaded(
                r,
                b,
                24.0,
                if hot { accent() } else { hex(0xfff5f0) },
                0.0,
                none,
                drop_shadow(10.0, 18.0, 0.42),
            );
            photo(r, art, inset(b, 6.0), 18.0);
            meter_at = rect(b.x + 18.0, b.y + b.height - 21.0, b.width - 36.0, 8.0);
        }
        Look::Sakura => {
            let corners = if hot {
                petal_corners(6.0, 34.0)
            } else {
                petal_corners(34.0, 6.0)
            };
            let corners = if compact() {
                petal_corners(20.0, 5.0)
            } else {
                corners
            };
            backed(r, b, corners, drop_shadow(14.0, 28.0, 0.42));
            photo(r, art, b, corners);
            if hot {
                over_all(r, b, |r| {
                    shaded(
                        r,
                        b.expand(2.0),
                        corners,
                        none,
                        2.0,
                        hex(0xffc3d8),
                        glow(hex(0xff8cbe).scale_alpha(0.45), 34.0),
                    );
                });
            }
            meter_at = rect(b.x + 14.0, b.y + b.height - 13.0, b.width - 40.0, 4.0);
        }
        Look::Festival => {
            shaded(
                r,
                b,
                9.0,
                hex(0x15101a),
                0.0,
                none,
                glow(
                    hex(0xff8c3c).scale_alpha(if hot { 0.65 } else { 0.2 }),
                    if hot { 44.0 } else { 22.0 },
                ),
            );
            let paper = rect(b.x, b.y + 9.0, b.width, b.height - 18.0);
            photo(r, art, paper, 3.0);
            over_all(r, b, |r| {
                let c = hex(0xff9a3c).scale_alpha(if hot { 1.0 } else { 0.35 });
                edged(r, b, 9.0, none, 1.0, c);
            });
            meter_at = rect(b.x + 12.0, b.y + b.height - 19.0, b.width - 24.0, 4.0);
        }
        Look::BigType => {
            photo(r, art, b, 0.0);
            meter_at = rect(b.x, b.y + b.height - 8.0, b.width, 8.0);
        }
        Look::Magazine | Look::LightsOut => {
            photo(r, art, b, radius);
            if hot {
                over_all(r, b, |r| edged(r, b.expand(4.0), 0.0, none, 1.0, ink()));
            }
            meter_at = rect(b.x, b.y + b.height - 3.0, b.width, 3.0);
        }
        look => {
            backed(r, b, radius.into(), shadow);
            photo(r, art, b, radius);
            if hot {
                over_all(r, b, |r| match look {
                    Look::Console => ring(r, b, radius, 4.0, 5.0, accent()),
                    Look::Aurora => ring(r, b, radius, 0.0, 3.0, accent()),
                    Look::Billboard => edged(r, b.expand(3.0), radius + 3.0, none, 3.0, ink()),
                    _ => edged(r, b, radius, none, 2.0, white(0.7)),
                });
            }
            if look == Look::Aurora {
                meter_at = rect(b.x + 24.0, b.y + b.height - 13.0, b.width - 48.0, 4.0);
            }
        }
    }
    if done > 0.0 {
        over_all(r, b, |r| meter(r, meter_at, done, progress()));
    }
}

/// Terminal's list: a line each, two side by side.
fn terminal_row(p: Poster<'_>) -> Element<'_, Message> {
    let two = room() > 760.0;
    let w = if two {
        ((room() - desk().gaps.0) / 2.0).floor() - 1.0
    } else {
        room()
    };
    let art = p.art.clone();
    let done = p.progress;
    let thumb = dressed(space().width(44).height(62)).under(move |r, b, _| {
        photo(r, art.as_ref(), b, 0.0);
    });
    let mut facts: Vec<String> = Vec::new();
    // (Without lists to pick from, its status in words.)
    if p.under.is_none() || compact() {
        facts.extend(p.tags.iter().map(|t| t.0.to_lowercase()));
    }
    facts.extend(p.marks.iter().map(|m| m.0.clone()));
    facts.extend(
        p.lines
            .iter()
            .filter(|l| !l.0.is_empty())
            .map(|l| l.0.clone()),
    );
    let beside = if p.under.is_some() && !compact() {
        210.0
    } else {
        0.0
    };
    let words = w - 44.0 - 14.0 - beside - 14.0;
    let fits = (words / 8.4) as usize;
    let mut lines = column![
        text(clip(p.title, fits.max(8)))
            .size(14)
            .font(bold())
            .color(ink())
            .wrapping(text::Wrapping::None),
        text(clip(&facts.join(" · "), (words / 7.3) as usize))
            .size(12)
            .color(muted())
            .wrapping(text::Wrapping::None),
    ]
    .spacing(3)
    .width(Fill);
    if done > 0.0 {
        lines = lines.push(
            container(meter_bar(done, progress(), 9.0))
                .max_width(240)
                .padding(Padding {
                    top: 3.0,
                    ..Padding::ZERO
                }),
        );
    }
    let open = nav::tap(
        row![thumb, lines]
            .spacing(14)
            .align_y(Alignment::Center)
            .width(Fill),
        p.open,
    )
    .radius(0.0);
    let mut line = row![container(open).width(Fill)]
        .spacing(14)
        .align_y(Alignment::Center);
    if let Some(u) = p.under
        && !compact()
    {
        line = line.push(container(u).width(beside));
    }
    dressed(container(line).padding([7, 0]).width(w))
        .under(|r, b, hot| {
            if hot {
                quad(r, b, 0.0, surface2());
            }
            quad(r, rect(b.x, b.y, b.width, 1.0), 0.0, hex(0x353945));
        })
        .layered()
        .into()
}

// ── Continue watching ─────────────────────────────────────────────────

/// What's next of a series being watched.
pub(super) struct Next<'a> {
    pub title: &'a str,
    /// "Resume episode 5 from 12:04 · The Lamp".
    pub line: String,
    /// Wide art, and its poster.
    pub wide: Option<Handle>,
    pub tall: Option<Handle>,
    pub progress: f32,
    pub open: Message,
    pub play: Message,
    /// "Play episode 5", for the controller's hints.
    pub play_name: String,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Size {
    Big,
    Small,
}

/// "Continue watching", heading and all.
pub(super) fn shelf(list: Vec<Next<'_>>) -> Element<'_, Message> {
    let room = room();
    let d = desk();
    let gap_x = match now() {
        Look::BigType => 0.0,
        Look::Magazine => 30.0,
        Look::Neon | Look::Sumi | Look::Quest => 24.0,
        Look::MangaNight => 0.0,
        _ => 18.0,
    };
    let count = list.len();
    let third = ((room - 2.0 * gap_x) / 3.0).floor();
    let small_w = if room > 760.0 {
        third
    } else {
        (room * 0.8).min(330.0)
    };
    let mut cards = list.into_iter().enumerate();
    // A row of the same size, scrolled sideways (with room around them for
    // what glows).
    fn along<'a>(cards: Vec<Element<'a, Message>>, gap_x: f32) -> Element<'a, Message> {
        let air = match now() {
            Look::Neon | Look::Console => 14.0,
            Look::Quest | Look::Mochi | Look::Festival | Look::Glass => 8.0,
            _ => 2.0,
        };
        scrollable(
            container(Row::with_children(cards).spacing(gap_x)).padding(Padding {
                top: air,
                right: 2.0,
                bottom: air + 14.0,
                left: if air > 8.0 { 10.0 } else { 2.0 },
            }),
        )
        .direction(scrollable::Direction::Horizontal(
            scrollable::Scrollbar::new().width(4).scroller_width(4),
        ))
        .style(scroll_style)
        .into()
    }
    // (With a controller, the focus starts on the first.)
    fn start<'a>(n: usize, e: Element<'a, Message>) -> Element<'a, Message> {
        if n == 0 { nav::start(e) } else { e }
    }
    let shape = if compact() {
        // One row, on a phone's width: each nearly as wide as it.
        let (w, h) = match d.shelf {
            Shelf::Row(w, h) => (w, h),
            Shelf::Columns(h) => (360.0, h),
            _ => (360.0, 180.0),
        };
        if d.shelf == Shelf::Lines {
            Shelf::Lines
        } else {
            let fit = (window_width() - 2.0 * side() - 24.0).min(w);
            Shelf::Row(
                fit,
                (h * fit / w).max(if h > 200.0 { 200.0 } else { 160.0 }),
            )
        }
    } else {
        d.shelf
    };
    let body: Element<'_, Message> = match shape {
        Shelf::Row(w, h) => along(
            cards
                .map(|(n, c)| start(n, card(c, w, h, Size::Small, n)))
                .collect(),
            gap_x,
        ),
        Shelf::Columns(h) => {
            // (One or two: as wide as they'd be with three, but Manga's and
            // Big type's fill the page.)
            let filled = matches!(now(), Look::MangaNight | Look::BigType);
            let w = if filled && count < 3 {
                room / count.max(1) as f32
            } else {
                small_w
            };
            let boxed = now() == Look::Hifi;
            let w = if boxed { w - 11.0 } else { w };
            along(
                cards
                    .map(|(n, c)| start(n, card(c, w, h, Size::Small, n)))
                    .collect(),
                gap_x,
            )
        }
        Shelf::Lines => {
            let two = room > 760.0;
            let w = if two {
                ((room - 28.0 - 24.0) / 2.0).floor() - 1.0
            } else {
                room - 28.0
            };
            Row::with_children(cards.map(|(n, c)| start(n, card(c, w, 74.0, Size::Small, n))))
                .spacing(24)
                .wrap()
                .vertical_spacing(4)
                .into()
        }
        Shelf::Stage | Shelf::Banner | Shelf::Feature => {
            let (big_h, small_h) = match shape {
                Shelf::Stage => (290.0, 96.0),
                Shelf::Banner => (430.0, 112.0),
                _ => (330.0, 96.0),
            };
            let mut c = Column::new().spacing(18);
            if let Some((n, next)) = cards.next() {
                let w = if shape == Shelf::Banner {
                    room + 2.0 * side()
                } else {
                    room
                };
                c = c.push(start(n, card(next, w, big_h, Size::Big, n)));
            }
            if count > 1 {
                let rest = along(
                    cards
                        .map(|(n, c)| card(c, small_w, small_h, Size::Small, n))
                        .collect(),
                    gap_x,
                );
                c = c.push(if shape == Shelf::Banner {
                    container(rest).padding([0.0, side()]).into()
                } else {
                    rest
                });
            }
            c.into()
        }
        Shelf::Beside => {
            let (gap_y, big_h) = (12.0, 330.0);
            let lone = count == 1;
            let right = ((room - 24.0) * 0.36).floor();
            let left = if lone { room } else { room - 24.0 - right };
            let mut r = Row::new().spacing(24);
            if let Some((n, next)) = cards.next() {
                r = r.push(start(n, card(next, left, big_h, Size::Big, n)));
            }
            let mut c = Column::new().spacing(gap_y);
            for (n, next) in cards.by_ref().take(3) {
                c = c.push(card(
                    next,
                    right,
                    ((big_h - 2.0 * gap_y) / 3.0).floor(),
                    Size::Small,
                    n,
                ));
            }
            if !lone {
                r = r.push(c);
            }
            let rest: Vec<_> = cards
                .map(|(n, c)| card(c, small_w, 100.0, Size::Small, n))
                .collect();
            let mut all = column![r].spacing(16);
            if !rest.is_empty() {
                all = all.push(along(rest, gap_x));
            }
            all.into()
        }
    };
    let boxed = matches!(now(), Look::Hifi | Look::Terminal);
    let mut heading = section("Continue watching", None);
    if now() == Look::Theatre && !compact() {
        // (Over the stage's middle.)
        heading = container(heading).center_x(Fill).into();
    }
    if boxed {
        let inside = container(body)
            .padding(if now() == Look::Hifi { 14 } else { 12 })
            .width(Fill);
        return column![
            heading,
            dressed(inside)
                .under(|r, b, _| skin::shelf_box(r, b))
                .layered()
        ]
        .into();
    }
    // (Billboard's runs to the window's edges, its heading over the art.)
    if matches!(shape, Shelf::Banner) {
        return body;
    }
    column![heading, body].into()
}

/// The button that plays it.
fn play_button<'a>(n: &Next<'a>, size: Size) -> Element<'a, Message> {
    let word = if n.progress > 0.0 { "Resume" } else { "Play" };
    let big = size == Size::Big;
    let label = match now() {
        Look::Terminal => format!("[▶ {}]", word.to_lowercase()),
        _ => format!("▶  {word}"),
    };
    let bare = matches!(now(), Look::Terminal) || (now() == Look::LightsOut && size == Size::Small);
    // (Billboard's and Cockpit's small ones don't compete with the big one.)
    let quiet = size == Size::Small && matches!(now(), Look::Billboard | Look::Cockpit);
    let part = if quiet { Part::Plain } else { Part::Play };
    let c = if bare { accent() } else { skin::part_ink(part) };
    let b = button(
        text(label)
            .size(if big { 16 } else { 13 })
            .font(if now() == Look::Quest {
                regular()
            } else {
                bold()
            })
            .color(c)
            .wrapping(text::Wrapping::None),
    )
    .padding(if bare {
        [2, 0]
    } else if big {
        [13, 28]
    } else {
        [8, 14]
    })
    .on_press(n.play.clone());
    if bare {
        return b
            .style(|_, _| button::Style {
                background: None,
                ..button::Style::default()
            })
            .into();
    }
    shaped(b, part, true)
}

/// How a title's set on a card.
fn next_title<'a>(n: &Next<'a>, size: f32, w: f32, lines: f32) -> Element<'a, Message> {
    let (font, wide) = match now() {
        Look::Theatre | Look::Festival | Look::Sumi | Look::Sakura => (display(), 0.58),
        Look::Neon => (display(), 0.55),
        Look::MangaNight => (display(), 0.74),
        Look::Study | Look::Magazine | Look::BigType => (display(), 0.43),
        Look::Vhs => (display(), 0.42),
        Look::Quest => (regular(), 0.56),
        Look::Hifi => (
            iced::Font {
                weight: iced::font::Weight::Black,
                ..iced::Font::with_name("Doto")
            },
            0.62,
        ),
        Look::Billboard if size > 30.0 => (
            iced::Font {
                weight: iced::font::Weight::Bold,
                ..iced::Font::with_name("Archivo Narrow")
            },
            0.47,
        ),
        Look::LightsOut => (if size > 30.0 { display() } else { regular() }, 0.5),
        Look::Terminal => (bold(), 0.61),
        Look::Aurora => (medium(), 0.54),
        _ => (bold(), 0.58),
    };
    let fits = ((lines * w / (size * wide)) * if lines > 1.0 { 0.86 } else { 0.97 }) as usize;
    let c = match now() {
        Look::Hifi => hex(0xffb84d),
        _ => ink(),
    };
    let t = iced::widget::text(clip(n.title, fits.max(8)))
        .size(size)
        .font(font)
        .color(c)
        .line_height(iced::widget::text::LineHeight::Relative(if size > 30.0 {
            1.02
        } else {
            1.2
        }))
        .wrapping(if lines > 1.0 {
            text::Wrapping::Word
        } else {
            text::Wrapping::None
        });
    t.into()
}

fn next_line<'a>(n: &Next<'a>, size: f32, w: f32, c: Color) -> Element<'a, Message> {
    let wide = match now() {
        Look::Terminal => 0.56,
        Look::Quest => 0.62,
        _ => 0.53,
    };
    let fits = (w / (size * wide)) as usize;
    text(clip(&n.line, fits.max(10)))
        .size(size)
        .color(c)
        .wrapping(text::Wrapping::None)
        .into()
}

/// Words at the bottom left, the button to their right.
fn foot<'a>(
    words: [Element<'a, Message>; 2],
    button: Element<'a, Message>,
    (w, h): (f32, f32),
    pad: Padding,
) -> Element<'a, Message> {
    let [title, line] = words;
    container(
        row![column![title, line].spacing(3).width(Fill), button]
            .spacing(10)
            .align_y(Alignment::End),
    )
    .width(w)
    .height(h)
    .align_y(Alignment::End)
    .padding(pad)
    .into()
}

/// One of them, `w` by `h`.
fn card<'a>(n: Next<'a>, w: f32, h: f32, size: Size, at: usize) -> Element<'a, Message> {
    let look = now();
    let big = size == Size::Big;
    let done = n.progress;
    let (open, play, play_name) = (n.open.clone(), n.play.clone(), n.play_name.clone());
    let pale = Color {
        a: 0.86,
        ..Color::WHITE
    };
    let button = play_button(&n, size);
    // How much of the right the button takes from the words.
    let taken = if big { 170.0 } else { 104.0 };
    let space_h = || space().width(Fill);
    let pad = |top: f32, right: f32, bottom: f32, left: f32| Padding {
        top,
        right,
        bottom,
        left,
    };
    let content: Element<'a, Message> = match (look, size) {
        (Look::Billboard, Size::Big) => {
            let head = section("Continue watching", None);
            let words = column![
                head,
                next_title(&n, 68.0, (w * 0.62).min(620.0), 2.0),
                next_line(&n, 16.0, w * 0.6, pale),
                space().height(8),
                container(meter_bar(done, progress(), 5.0)).width(if done > 0.0 { 260 } else { 0 }),
            ]
            .spacing(10)
            .width(Fill);
            container(row![words, button].spacing(20).align_y(Alignment::End))
                .width(w)
                .height(h)
                .align_y(Alignment::End)
                .padding(pad(0.0, side(), 34.0, side()))
                .into()
        }
        (Look::Magazine, Size::Big) => {
            let left = (w * 0.58).floor();
            let ww = w - left - 34.0;
            let mut words = column![
                next_title(&n, 56.0, ww, 3.0),
                next_line(&n, 16.0, ww, muted()),
                space::vertical(),
            ]
            .spacing(14)
            .width(ww);
            words = words.push(row![button, space_h()]);
            row![space().width(left + 34.0), words]
                .height(h)
                .width(w)
                .into()
        }
        (Look::Magazine, Size::Small) => {
            let ww = w - 134.0;
            container(
                column![
                    next_title(&n, 21.0, ww, 1.0),
                    next_line(&n, 13.0, ww, muted()),
                    button,
                ]
                .spacing(4),
            )
            .width(w)
            .height(h)
            .padding(pad(10.0, 0.0, 0.0, 134.0))
            .into()
        }
        (Look::LightsOut, Size::Small) => {
            let ww = w - 90.0;
            container(
                row![
                    column![
                        next_title(&n, 20.0, ww, 1.0),
                        next_line(&n, 14.0, ww, muted())
                    ]
                    .spacing(4)
                    .width(Fill),
                    button,
                ]
                .spacing(10),
            )
            .width(w)
            .height(h)
            .padding(pad(16.0, 0.0, 0.0, 0.0))
            .into()
        }
        (Look::Terminal, _) => {
            let ww = w - 134.0 - 16.0 - 96.0;
            container(
                row![
                    space().width(134),
                    column![
                        next_title(&n, 13.0, ww, 1.0),
                        next_line(&n, 13.0, ww, muted()),
                        container(meter_bar(done, progress(), 9.0)).width(if done > 0.0 {
                            200
                        } else {
                            0
                        }),
                    ]
                    .spacing(4)
                    .width(Fill),
                    button,
                ]
                .spacing(16)
                .align_y(Alignment::Center),
            )
            .width(w)
            .height(h)
            .align_y(Alignment::Center)
            .into()
        }
        (Look::Sumi, _) => foot(
            [
                next_title(&n, 19.0, w - taken, 1.0),
                next_line(&n, 13.0, w - taken, muted()),
            ],
            button,
            (w, h),
            pad(0.0, 0.0, 14.0, 2.0),
        ),
        (Look::Quest, _) => foot(
            [
                next_title(&n, 18.0, w - taken - 32.0, 1.0),
                next_line(&n, 13.0, w - taken - 32.0, muted()),
            ],
            button,
            (w, h),
            pad(0.0, 20.0, 32.0, 20.0),
        ),
        (Look::Hifi, _) => {
            let ww = w - 28.0;
            let words = column![
                next_title(&n, 19.0, ww, 1.0),
                row![
                    container(next_line(&n, 13.0, ww - taken, hex(0xffb84d))).width(Fill),
                    button
                ]
                .spacing(10)
                .align_y(Alignment::Center),
            ]
            .spacing(4);
            container(words)
                .width(w)
                .height(h)
                .align_y(Alignment::End)
                .padding(pad(0.0, 14.0, 26.0, 14.0))
                .into()
        }
        (Look::BigType, _) => {
            let ww = w - 40.0;
            let words = column![
                row![space_h(), button],
                space().height(12),
                next_title(&n, 24.0, ww, 1.0),
                next_line(&n, 14.0, ww, muted()),
            ]
            .spacing(2);
            container(words)
                .width(w)
                .height(h)
                .align_y(Alignment::End)
                .padding(pad(0.0, 16.0, 14.0, 20.0))
                .into()
        }
        (Look::MangaNight, _) => {
            let size = if w > 420.0 { 25.0 } else { 18.0 };
            let words = column![
                next_title(&n, size, w - 100.0, 2.0),
                next_line(&n, 13.0, w - 90.0, pale),
                space().height(4),
                button
            ]
            .spacing(4);
            container(words)
                .width(w)
                .height(h)
                .align_y(Alignment::End)
                .padding(pad(0.0, 50.0, 18.0, if at == 0 { 22.0 } else { 34.0 }))
                .into()
        }
        (Look::Console, _) => {
            let words = column![
                row![space_h(), button],
                space::vertical(),
                next_title(&n, 18.0, w - 32.0, 2.0),
                next_line(&n, 12.0, w - 32.0, pale),
            ]
            .spacing(3);
            container(words)
                .width(w)
                .height(h)
                .padding(pad(12.0, 12.0, 24.0, 16.0))
                .into()
        }
        _ => {
            // Over its art: how far in from the frame, and how big.
            let (frame, size_of, line) = match (look, size) {
                (Look::Glass, _) => (22.0, 16.0, 13.0),
                (Look::Theatre, Size::Big) => (36.0, 36.0, 15.0),
                (Look::Theatre, _) => (14.0, 15.0, 12.0),
                (Look::LightsOut, _) => (0.0, 42.0, 15.0),
                (Look::Cockpit, Size::Big) => (26.0, 32.0, 15.0),
                (Look::Study, _) => (24.0, 21.0, 13.0),
                (Look::Vhs, _) => (18.0, 26.0, 13.0),
                (Look::Festival, _) => (18.0, 20.0, 13.0),
                (Look::Neon | Look::Aurora | Look::Mochi | Look::Sakura, _) => (20.0, 19.0, 13.0),
                _ => (16.0, 15.0, 12.0),
            };
            let ww = w - 2.0 * frame - taken;
            let tall = h > 150.0 && look != Look::Glass;
            let up = if done > 0.0 { 12.0 } else { 0.0 };
            foot(
                [
                    next_title(&n, size_of, ww, if tall { 2.0 } else { 1.0 }),
                    next_line(&n, line, ww, pale),
                ],
                button,
                (w, h),
                pad(0.0, frame.max(12.0), frame.max(12.0) + up, frame),
            )
        }
    };
    let (wide, tall) = (n.wide.clone(), n.tall.clone());
    let content = dressed(content)
        .under(move |r, b, hot| {
            let art = if look == Look::Console {
                tall.as_ref().or(wide.as_ref())
            } else {
                wide.as_ref()
            };
            next_art(r, b, hot, big, art, done, at);
        })
        .layered();
    let radius = match look {
        Look::Studio | Look::Billboard | Look::BigType => 0.0,
        Look::Glass | Look::Aurora | Look::Mochi => 30.0,
        _ => desk().cover,
    };
    nav::tap(content, open)
        .radius(radius)
        .also(play_name, play)
        .into()
}

/// A card's frame and picture.
fn next_art(
    r: &mut iced::Renderer,
    b: Rectangle,
    hot: bool,
    big: bool,
    art: Option<&Handle>,
    done: f32,
    n: usize,
) {
    let none = Color::TRANSPARENT;
    let dark = Color { a: 1.0, ..bg() };
    let mut meter_at = Some(rect(b.x + 16.0, b.y + b.height - 12.0, b.width - 32.0, 4.0));
    match now() {
        Look::Glass => {
            shaded(
                r,
                b,
                26.0,
                surface2(),
                0.0,
                none,
                drop_shadow(8.0, 20.0, 0.32),
            );
            photo(r, art, b, 26.0);
            over_all(r, b, |r| {
                edged(r, b, 26.0, none, 1.0, white(if hot { 0.6 } else { 0.3 }));
                let strip = rect(b.x + 8.0, b.y + b.height - 82.0, b.width - 16.0, 74.0);
                quad(r, strip, 19.0, hex(0x141a28).scale_alpha(0.74));
                pane(r, strip, 19.0);
            });
            meter_at = Some(rect(b.x + 22.0, b.y + b.height - 17.0, b.width - 44.0, 3.0));
        }
        Look::Theatre if big => {
            // A lit screen, in the dark.
            light(
                r,
                rect(
                    b.x - b.width * 0.12,
                    b.y - 90.0,
                    b.width * 1.24,
                    b.height + 200.0,
                ),
                b.expand(120.0),
                hex(0xffe2aa).scale_alpha(0.42),
            );
            over_all(r, b, |r| {
                quad(r, b, 0.0, hex(0xc9973f));
                quad(r, inset(b, 2.0), 0.0, hex(0x070203));
                let screen = inset(b, 13.0);
                photo(r, art, screen, 0.0);
                over_all(r, b, |r| {
                    shade(r, screen, 0.0, 0.35, dark);
                    if hot {
                        edged(r, screen, 0.0, none, 2.0, hex(0xf3d48b));
                    }
                });
            });
            meter_at = Some(rect(b.x + 13.0, b.y + b.height - 19.0, b.width - 26.0, 6.0));
        }
        Look::Theatre => {
            quad(r, b, 0.0, if hot { hex(0xf3d48b) } else { hex(0x8a6430) });
            quad(r, inset(b, 1.0), 0.0, hex(0x0a0304));
            let screen = inset(b, 4.0);
            photo(r, art, screen, 0.0);
            over_all(r, b, |r| {
                quad(
                    r,
                    screen,
                    0.0,
                    across(&[(0.0, black(0.8)), (1.0, black(0.35))]),
                );
            });
            meter_at = Some(rect(b.x + 4.0, b.y + b.height - 8.0, b.width - 8.0, 4.0));
        }
        Look::Billboard if big => {
            photo(r, art, b, 0.0);
            over_all(r, b, |r| {
                quad(
                    r,
                    b,
                    0.0,
                    down(&[
                        (0.0, dark.scale_alpha(0.45)),
                        (0.3, dark.scale_alpha(0.1)),
                        (0.6, dark.scale_alpha(0.35)),
                        (1.0, dark),
                    ]),
                );
                quad(
                    r,
                    b,
                    0.0,
                    across(&[(0.0, dark.scale_alpha(0.85)), (0.7, dark.scale_alpha(0.0))]),
                );
            });
            meter_at = None;
        }
        Look::Billboard => {
            photo(r, art, b, 6.0);
            over_all(r, b, |r| {
                quad(r, b, 6.0, down(&[(0.0, black(0.2)), (1.0, black(0.86))]));
                if hot {
                    edged(r, b, 6.0, none, 2.0, Color::WHITE);
                }
            });
        }
        Look::LightsOut if big => {
            photo(r, art, b, 0.0);
            // (Out of the dark on every side.)
            over_all(r, b, |r| {
                quad(
                    r,
                    b,
                    0.0,
                    across(&[
                        (0.0, black(1.0)),
                        (0.35, black(0.15)),
                        (0.75, black(0.0)),
                        (1.0, black(1.0)),
                    ]),
                );
                quad(
                    r,
                    b,
                    0.0,
                    down(&[
                        (0.0, black(1.0)),
                        (0.25, black(0.0)),
                        (0.45, black(0.1)),
                        (1.0, black(1.0)),
                    ]),
                );
            });
            meter_at = Some(rect(b.x, b.y + b.height - 2.0, b.width, 1.0));
        }
        Look::LightsOut => {
            let c = if hot { Color::WHITE } else { line_color() };
            quad(r, rect(b.x, b.y, b.width, 1.0), 0.0, c);
            meter_at = None;
        }
        Look::Neon => {
            quad(r, b, 14.0, surface2());
            photo(r, art, b, 14.0);
            over_all(r, b, |r| {
                shade(r, b, 14.0, 0.25, dark);
                tube(r, b, 14.0, n % 2 == 0);
                if hot {
                    quad(r, b, 14.0, white(0.06));
                }
            });
        }
        Look::Terminal => {
            if hot {
                quad(r, b, 0.0, surface2());
            }
            photo(r, art, rect(b.x, b.y + 4.0, 134.0, b.height - 8.0), 0.0);
            meter_at = None;
        }
        Look::Sumi => {
            // Torn paper.
            let print = rect(b.x, b.y, b.width, b.height - 76.0);
            let w = print.width;
            let h = print.height;
            cut_photo(r, art, print, 2.0, |y| {
                let i = (y / 2.0) as usize;
                let rough = |k: usize| {
                    chance(i / 5, k) * 7.0
                        + chance(i, k + 1) * 2.5
                        + (3.0 - y.min(h - y)).max(0.0) * 8.0 * chance(i, k + 2)
                };
                (rough(n * 7), w - rough(n * 7 + 3))
            });
            meter_at = Some(rect(b.x, b.y + b.height - 3.0, b.width, 2.0));
            if hot {
                over_all(r, b, |r| {
                    let line = rect(b.x, b.y + b.height - 70.0, b.width, 2.0);
                    quad(r, line, 0.0, accent());
                });
            }
        }
        Look::MangaNight => {
            // A panel, its sides slanted: the next one fits against it.
            let lean = 34.0;
            let (w, h) = (b.width, b.height);
            let start = if n == 0 { 0.0 } else { lean };
            let left = move |y: f32| start * (1.0 - y / h);
            let right = move |y: f32| w + lean - 9.0 - lean * (y / h);
            // (It reaches over the next one's corner.)
            let line = if hot { accent() } else { Color::WHITE };
            let mut y = 0.0;
            while y < h {
                let (a, z) = (left(y), right(y));
                quad(r, rect(b.x + a, b.y + y, z - a, 2.0), 0.0, line);
                y += 2.0;
            }
            let ink = rect(b.x, b.y + 4.0, w + lean, h - 8.0);
            cut_photo(r, art, ink, 2.0, |y| {
                let y = y + 4.0;
                (left(y) + 5.0, right(y) - 5.0)
            });
            over_all(r, b, |r| {
                // (In rows, as the picture is.)
                let from = h * 0.3;
                let mut y = from;
                while y < h - 4.0 {
                    let (a, z) = (left(y) + 5.0, right(y) - 5.0);
                    let dark = ((y - from) / (h - from)).powf(0.8) * 0.93;
                    quad(r, rect(b.x + a, b.y + y, z - a, 2.0), 0.0, black(dark));
                    y += 2.0;
                }
            });
            meter_at = Some(rect(b.x + 22.0, b.y + b.height - 12.0, w * 0.6, 5.0));
        }
        Look::Cockpit => {
            cut_photo(r, art, b, 1.0, cornerless(12.0, b));
            over_all(r, b, |r| {
                shade(r, inset(b, 1.0), 0.0, 0.2, dark);
                over_all(r, b, |r| {
                    let c = progress().scale_alpha(if hot { 1.0 } else { 0.55 });
                    cut_line(r, b, 12.0, if hot { 2.0 } else { 1.0 }, c);
                });
            });
            meter_at = Some(rect(b.x + 14.0, b.y + b.height - 14.0, b.width - 40.0, 7.0));
        }
        Look::Quest => {
            window(r, b, if hot { accent() } else { Color::WHITE });
            let pic = rect(b.x + 7.0, b.y + 7.0, b.width - 14.0, b.height - 106.0);
            photo(r, art, pic, 0.0);
            let line = rect(pic.x, pic.y + pic.height, pic.width, 3.0);
            over_all(r, b, |r| quad(r, line, 0.0, Color::WHITE));
            meter_at = Some(rect(
                b.x + 20.0,
                b.y + b.height - 24.0,
                b.width - 40.0,
                10.0,
            ));
        }
        Look::Aurora => {
            quad(r, b, 34.0, surface2());
            photo(r, art, b, 34.0);
            over_all(r, b, |r| {
                shade(r, b, 34.0, 0.2, hex(0x061226));
                if hot {
                    ring(r, b, 34.0, 0.0, 3.0, accent());
                }
            });
            meter_at = Some(rect(b.x + 26.0, b.y + b.height - 14.0, b.width - 52.0, 4.0));
        }
        Look::Study => {
            // In a wooden frame, a brass line inside it.
            shaded(
                r,
                b,
                4.0,
                linear(
                    2.2,
                    &[
                        (0.0, hex(0x7a4a26)),
                        (0.5, hex(0x5d3519)),
                        (1.0, hex(0x45260f)),
                    ],
                ),
                1.0,
                hex(0x2b1609),
                drop_shadow(10.0, 18.0, 0.5),
            );
            quad(
                r,
                inset(b, 8.0),
                0.0,
                if hot { hex(0xfff2c9) } else { accent() },
            );
            let pic = inset(b, 10.0);
            photo(r, art, pic, 0.0);
            over_all(r, b, |r| shade(r, pic, 0.0, 0.2, dark));
            meter_at = Some(rect(b.x + 22.0, b.y + b.height - 21.0, b.width - 44.0, 4.0));
        }
        Look::Hifi => {
            // The stereo's display.
            quad(r, b, 6.0, Color::BLACK);
            let glass = inset(b, 1.0);
            quad(r, glass, 5.0, hex(0x1c0f03));
            light(
                r,
                rect(b.x, b.y + b.height * 0.3, b.width, b.height * 0.9),
                glass,
                hex(0x6b3d08).scale_alpha(0.55),
            );
            let pic = rect(b.x + 1.0, b.y + 1.0, b.width - 2.0, b.height - 108.0);
            photo(r, art, pic, iced::border::top(5.0));
            over_all(r, b, |r| {
                quad(
                    r,
                    pic,
                    iced::border::top(5.0),
                    down(&[(0.0, black(0.35)), (0.4, black(0.0)), (1.0, hex(0x1c0f03))]),
                );
                if hot {
                    edged(r, b, 6.0, none, 2.0, accent());
                }
            });
            meter_at = Some(rect(b.x + 14.0, b.y + b.height - 19.0, b.width - 28.0, 9.0));
        }
        Look::Vhs => {
            quad(r, b, 14.0, if hot { accent() } else { hex(0x26263a) });
            let tube = inset(b, 3.0);
            photo(r, art, tube, 11.0);
            over_all(r, b, |r| {
                shade(r, tube, 11.0, 0.2, black(1.0));
                for i in 0..(tube.height / 3.0) as usize {
                    let line = rect(tube.x, tube.y + i as f32 * 3.0, tube.width, 1.0);
                    quad(r, line, 0.0, black(0.2));
                }
            });
            // (What a tape says it's doing.)
            let words = rect(b.x + 18.0, b.y + 12.0, 140.0, 28.0);
            let s = if done > 0.0 { "PAUSE ||" } else { "PLAY >" };
            over_all(r, b, |r| {
                write(r, s, words, (2.0, 2.0), 24.0, display(), Color::BLACK);
                write(r, s, words, (0.0, 0.0), 24.0, display(), Color::WHITE);
            });
        }
        Look::Mochi => {
            shaded(
                r,
                b,
                32.0,
                if hot { accent() } else { hex(0xfff5f0) },
                0.0,
                none,
                drop_shadow(10.0, 18.0, 0.42),
            );
            let pic = inset(b, 6.0);
            photo(r, art, pic, 26.0);
            over_all(r, b, |r| shade(r, pic, 26.0, 0.2, hex(0x1c1027)));
            meter_at = Some(rect(b.x + 24.0, b.y + b.height - 21.0, b.width - 48.0, 7.0));
        }
        Look::BigType => {
            quad(r, b, 0.0, if hot { surface2() } else { bg() });
            let pic = rect(b.x, b.y, b.width, b.height - 76.0);
            photo(r, art, pic, 0.0);
            over_all(r, b, |r| {
                quad(r, rect(b.x, b.y - 2.0, b.width, 2.0), 0.0, line_color());
                let foot = b.y + b.height;
                quad(r, rect(b.x, foot, b.width, 2.0), 0.0, line_color());
                let end = rect(b.x + b.width - 2.0, b.y, 2.0, b.height);
                quad(r, end, 0.0, line_color());
                if n == 0 {
                    quad(r, rect(b.x, b.y, 2.0, b.height), 0.0, line_color());
                }
            });
            meter_at = Some(rect(b.x, pic.y + pic.height - 6.0, b.width, 6.0));
        }
        Look::Magazine if big => {
            let left = (b.width * 0.58).floor();
            photo(r, art, rect(b.x, b.y, left, b.height), 0.0);
            meter_at = Some(rect(b.x, b.y + b.height - 3.0, left, 3.0));
        }
        Look::Magazine => {
            let c = if hot { accent() } else { line_color() };
            quad(r, rect(b.x, b.y, b.width, 1.0), 0.0, c);
            photo(r, art, rect(b.x, b.y + 12.0, 118.0, b.height - 14.0), 0.0);
            meter_at = Some(rect(b.x, b.y + b.height - 5.0, 118.0, 3.0));
        }
        Look::Console => {
            quad(r, b, 18.0, surface2());
            photo(r, art, b, 18.0);
            over_all(r, b, |r| {
                shade(r, b, 18.0, 0.3, black(1.0));
                if hot {
                    ring(r, b, 18.0, 4.0, 5.0, accent());
                }
            });
        }
        Look::Sakura => {
            let corners = petal_corners(34.0, 8.0);
            quad(r, b, corners, surface2());
            photo(r, art, b, corners);
            over_all(r, b, |r| {
                shade(r, b, corners, 0.2, dark);
                let c = hex(0xffdceb).scale_alpha(if hot { 1.0 } else { 0.35 });
                edged(r, b, corners, none, if hot { 2.0 } else { 1.0 }, c);
            });
            if let Some(m) = &mut meter_at {
                m.width -= 14.0;
            }
        }
        Look::Festival => {
            shaded(
                r,
                b,
                6.0,
                hex(0x15101a),
                0.0,
                none,
                glow(
                    hex(0xff8c3c).scale_alpha(if hot { 0.7 } else { 0.32 }),
                    34.0,
                ),
            );
            let paper = rect(b.x, b.y + 10.0, b.width, b.height - 20.0);
            photo(r, art, paper, 0.0);
            over_all(r, b, |r| {
                shade(r, paper, 0.0, 0.2, dark);
                edged(r, b, 6.0, none, 1.0, hex(0xff9a3c).scale_alpha(0.45));
            });
            meter_at = Some(rect(b.x + 16.0, b.y + b.height - 20.0, b.width - 32.0, 4.0));
        }
        Look::Studio => photo(r, art, b, 14.0),
    }
    if let Some(at) = meter_at
        && done > 0.0
    {
        over_all(r, b, |r| meter(r, at, done, progress()));
    }
}

// ── The library's page ────────────────────────────────────────────────

/// What to show (All, Watching, …), as the theme sets it out.
pub(super) fn choices<'a>(chips: Row<'a, Message>) -> Element<'a, Message> {
    let joined = now() == Look::BigType;
    let row = chips
        .spacing(match now() {
            Look::BigType => 0,
            Look::Billboard | Look::LightsOut | Look::Sumi | Look::Magazine => 18,
            Look::Terminal => 10,
            _ => 9,
        })
        .wrap()
        .vertical_spacing(if joined { 0 } else { 9 });
    if now() == Look::Theatre && !compact() {
        return dressed(container(row).center_x(Fill).padding([10, 0]))
            .under(|r, b, _| {
                quad(r, rect(b.x, b.y, b.width, 1.0), 0.0, line_color());
                let foot = rect(b.x, b.y + b.height - 1.0, b.width, 1.0);
                quad(r, foot, 0.0, line_color());
            })
            .into();
    }
    row.into()
}

/// A series' banner across the top of its page, `h` high, gone by its
/// bottom edge (whatever's behind the page shows through).
pub(super) fn hero_art<'a>(art: Option<Handle>, h: f32) -> Element<'a, Message> {
    let art = move |r: &mut iced::Renderer, b: Rectangle, _: bool| {
        let Some(art) = &art else { return };
        let Some(at) = filling(r, art, b, 0.35) else {
            return;
        };
        // (What's behind the page doesn't show through its top.)
        let c = bg();
        quad(
            r,
            b,
            0.0,
            down(&[(0.0, c), (0.35, c), (1.0, c.scale_alpha(0.0))]),
        );
        // (iced can't fade a picture out: in rows, each a little fainter.)
        const ROW: f32 = 4.0;
        for i in 0..(b.height / ROW).ceil() as usize {
            let y = i as f32 * ROW;
            let row = rect(b.x, b.y + y, b.width, ROW.min(b.height - y));
            let left = 1.0 - y / b.height;
            let a = 0.74 * left * left * (3.0 - 2.0 * left);
            draw(r, art.clone(), at, row, 0.0, a, FilterMethod::Linear);
        }
        // (Darker where the words go.)
        over_all(r, b, |r| {
            let c = bg();
            quad(
                r,
                b,
                0.0,
                down(&[
                    (0.0, Color { a: 0.16, ..c }),
                    (0.6, Color { a: 0.5, ..c }),
                    (1.0, Color { a: 0.0, ..c }),
                ]),
            );
        });
    };
    dressed(space().width(Fill).height(h))
        .under(art)
        .layered()
        .into()
}

/// Its cover, framed as covers are.
pub(super) fn hero_cover<'a>(art: Option<Handle>, w: f32, h: f32) -> Element<'a, Message> {
    dressed(space().width(w).height(h))
        .under(move |r, b, _| cover_art(r, b, false, art.as_ref(), 0.0, false, 0))
        .layered()
        .into()
}

/// The library: its title and tools, what's next, what to show, and it.
pub(super) fn library<'a>(
    header: Element<'a, Message>,
    shelf: Option<Element<'a, Message>>,
    chips: Option<Element<'a, Message>>,
    grid: Element<'a, Message>,
) -> Element<'a, Message> {
    let look = now();
    let header = dressed(container(header).padding(skin::head_padding()).width(Fill))
        .under(|r, b, _| {
            if !compact() {
                skin::head(r, b);
            }
        })
        .layered();
    let after = |e: Element<'a, Message>, h: f32| column![e, gap(h)];
    // (Billboard's art runs to the window's edges: the margins are each
    // part's own.)
    let edge = if compact() || look != Look::Billboard {
        0.0
    } else {
        side()
    };
    let within = |e: Element<'a, Message>| container(e).padding([0.0, edge]).width(Fill);
    let mut body = Column::new();
    body = body.push(after(within(header.into()).into(), 24.0));
    if let Some(s) = shelf {
        body = body.push(after(s, 26.0));
    }
    if let Some(c) = chips {
        body = body.push(after(within(c).into(), 20.0));
    }
    body = body.push(within(grid));
    if edge > 0.0 {
        return scrollable(container(body).padding([26, 0]).width(Fill))
            .height(Fill)
            .style(scroll_style)
            .into();
    }
    page(body)
}
