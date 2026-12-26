//! The player in the themes besides Studio (whose player is drawn by
//! `player_view` alone): its panel, menus and buttons over the picture, and
//! its timeline. The same things in the same places; each theme's shapes,
//! frames and colors, solid enough to be read over any frame.

use iced::border::Radius;
use iced::{Color, Rectangle};

use super::backdrop::pane;
use super::look::{Look, color, now};
use super::paint::*;
use super::skin::{self, Part, petal_corners, puff, tube, window};
use super::style::*;

/// A part of the player, for the theme to draw.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Bit {
    /// What the controls are on.
    Panel,
    /// A menu over the picture; a tip.
    Menu,
    Tip,
    /// A small button with an icon: its menu's open, or not.
    Tool(bool),
    /// A button on the bare picture (Back, Discuss, the speed).
    Over,
    /// Play and pause; the sign that it's paused.
    Play,
    Paused,
    /// "Skip opening", "Next episode".
    Skip,
    /// A track in a list.
    Row,
}

const NONE: Color = Color::TRANSPARENT;
const ROUND: f32 = 999.0;

// ── Panels and buttons ────────────────────────────────────────────────

/// Draws `bit` behind its label or icon; `hot` when the pointer's over it.
pub(super) fn put(r: &mut iced::Renderer, b: Rectangle, bit: Bit, hot: bool) {
    match bit {
        Bit::Panel => board(r, b, 0.9),
        Bit::Menu => board(r, b, 0.97),
        Bit::Tip => tip(r, b),
        Bit::Tool(on) => tool(r, b, on, hot),
        Bit::Over => {
            under_glass(r, b, 0.62);
            skin::part(r, b, Part::Plain, hot);
        }
        Bit::Play => play(r, b, hot),
        Bit::Paused => paused(r, b),
        Bit::Skip => skip(r, b, hot),
        Bit::Row => {
            if hot {
                quad(r, b, round(8.0), ink().scale_alpha(0.09));
            }
        }
    }
}

/// Its label's (or icon's) color.
pub(super) fn bit_ink(bit: Bit) -> Color {
    match (now(), bit) {
        (Look::LightsOut, Bit::Play) => ink(),
        (_, Bit::Play) => skin::part_ink(Part::Play),
        (Look::MangaNight, Bit::Tool(true)) => Color::BLACK,
        (Look::Terminal | Look::BigType | Look::Quest, Bit::Tool(true)) => on_accent(),
        (Look::Glass, Bit::Tool(true)) => on_accent(),
        (_, Bit::Tool(true)) => accent(),
        _ => ink(),
    }
}

/// What the controls and the menus are on: the theme's own panel, `solid`
/// enough to read on over a white frame.
fn board(r: &mut iced::Renderer, b: Rectangle, solid: f32) {
    let at = |c: u32| hex(c).scale_alpha(solid);
    let shadow = drop_shadow(12.0, 40.0, 0.5);
    let plain = |r: &mut iced::Renderer, radius: Radius, c: Color, width: f32, line: Color| {
        shaded(r, b, radius, c, width, line, shadow);
    };
    match now() {
        Look::Glass => {
            quad(
                r,
                b,
                26.0,
                hex(0x151b27).scale_alpha((solid - 0.02).max(0.88)),
            );
            pane(r, b, 26.0);
        }
        Look::Theatre => {
            plain(r, 4.0.into(), at(0x1b080d), 1.5, hex(0xc9973f));
            edged(
                r,
                inset(b, 5.0),
                2.0,
                NONE,
                1.0,
                hex(0xc9973f).scale_alpha(0.4),
            );
        }
        Look::Billboard => plain(r, 8.0.into(), at(0x0d0d0f), 0.0, NONE),
        // (No boxes: only the picture's foot is darker. A menu needs one.)
        Look::LightsOut => {
            if solid > 0.95 {
                plain(r, 0.0.into(), at(0x000000), 1.0, hex(0x3a3a3a));
            }
        }
        Look::Neon => {
            // (Its light falls outside it.)
            tube(r, b, 18.0, false);
            quad(r, b, 18.0, hex(0x0d0819));
        }
        Look::Terminal => plain(r, 0.0.into(), at(0x16181d), 1.0, line_color()),
        Look::Sumi => {
            plain(r, 2.0.into(), at(0x17150f), 0.0, NONE);
            quad(r, rect(b.x, b.y, b.width, 3.0), 0.0, accent());
        }
        Look::MangaNight => {
            quad(
                r,
                rect(b.x + 6.0, b.y + 6.0, b.width, b.height),
                0.0,
                black(0.75),
            );
            edged(r, b, 0.0, at(0x0a0a0a), 3.0, Color::WHITE);
        }
        Look::Cockpit => {
            cut(r, b, 16.0, at(0x0d1518));
            cut_line(r, b, 16.0, 1.5, progress().scale_alpha(0.65));
        }
        Look::Quest => window(r, b, Color::WHITE),
        Look::Aurora => {
            quad(
                r,
                b,
                30.0,
                across(&[
                    (0.0, at(0x0b1c3b)),
                    (0.6, at(0x0c2a45)),
                    (1.0, at(0x10394a)),
                ]),
            );
            plain(r, 30.0.into(), NONE, 1.0, line_color());
        }
        // Leather, stitched with brass.
        Look::Study => {
            plain(r, 6.0.into(), at(0x3a1812), 0.0, NONE);
            let seam = inset(b, 7.0);
            let c = hex(0xb98a56).scale_alpha(0.8);
            let (long, step) = (8.0, 14.0);
            for i in 0..(seam.width / step) as usize {
                let x = seam.x + i as f32 * step;
                quad(r, rect(x, seam.y, long, 1.5), 1.0, c);
                quad(r, rect(x, seam.y + seam.height - 1.5, long, 1.5), 1.0, c);
            }
        }
        // A stereo's face: brushed, its edges catching the light.
        Look::Hifi => {
            plain(r, 9.0.into(), at(0x0c0d0e), 0.0, NONE);
            quad(
                r,
                inset(b, 1.0),
                8.0,
                down(&[
                    (0.0, at(0x54585c)),
                    (0.03, at(0x35383b)),
                    (1.0, at(0x202224)),
                ]),
            );
        }
        Look::Vhs => {
            plain(r, 4.0.into(), at(0x0e0e17), 0.0, NONE);
            stripes(r, rect(b.x, b.y, b.width, 4.0));
        }
        Look::Mochi => puff(r, b, 28.0, at(0x432e58)),
        Look::BigType => plain(r, 0.0.into(), at(0x0b0b0b), 2.0, line_color()),
        Look::Magazine => {
            plain(r, 0.0.into(), at(0x141112), 0.0, NONE);
            quad(r, rect(b.x, b.y, b.width, 1.5), 0.0, ink());
        }
        Look::Console => plain(r, 20.0.into(), at(0x2c2f35), 0.0, NONE),
        Look::Sakura => {
            plain(r, petal_corners(30.0, 9.0), at(0x241638), 1.0, line_color());
        }
        Look::Festival => {
            plain(r, 10.0.into(), at(0x1a2558), 0.0, NONE);
            quad(
                r,
                rect(b.x, b.y, b.width, 7.0),
                iced::border::top(10.0),
                down(&[(0.0, hex(0xa5693a)), (1.0, hex(0x5a3318))]),
            );
        }
        Look::Studio => {}
    }
}

/// A tape sleeve's bands.
fn stripes(r: &mut iced::Renderer, b: Rectangle) {
    let each = b.width / 4.0;
    for (i, c) in [0xff3b52, 0xf7c52d, 0x4fd08a, 0x3d7bff]
        .into_iter()
        .enumerate()
    {
        quad(
            r,
            rect(b.x + each * i as f32, b.y, each + 0.5, b.height),
            0.0,
            hex(c),
        );
    }
}

fn tip(r: &mut iced::Renderer, b: Rectangle) {
    let radius = match now() {
        Look::Cockpit | Look::Quest => 0.0,
        Look::Sakura => 10.0,
        _ => round(8.0).min(14.0),
    };
    shaded(
        r,
        b,
        radius,
        raised(),
        1.0,
        line_color(),
        drop_shadow(4.0, 16.0, 0.4),
    );
}

/// What's see-through in a theme's buttons, darkened, so they can be read
/// on the bare picture.
fn under_glass(r: &mut iced::Renderer, b: Rectangle, a: f32) {
    let c = bg().scale_alpha(a);
    match now() {
        Look::Glass => quad(r, b, 14.0_f32.min(b.height / 2.0), c),
        Look::Aurora | Look::Magazine => quad(r, b, b.height / 2.0, c),
        Look::Sakura => quad(r, b, petal_corners(15.0, 5.0), c),
        Look::LightsOut => quad(r, b, 0.0, c),
        _ => {}
    }
}

fn tool(r: &mut iced::Renderer, b: Rectangle, on: bool, hot: bool) {
    let lit = ink().scale_alpha(0.13);
    match now() {
        // A stereo's buttons are always there to press.
        Look::Hifi => skin::key(r, inset(b, 1.5), 6.0, on, hot),
        Look::Cockpit => {
            if on || hot {
                let c = if on { accent().scale_alpha(0.22) } else { lit };
                cut(r, b, 7.0, c);
            }
            if on {
                cut_line(r, b, 7.0, 1.0, accent());
            }
        }
        Look::Sakura => {
            if on || hot {
                let c = if on { accent().scale_alpha(0.24) } else { lit };
                quad(r, b, petal_corners(b.height / 2.0, 5.0), c);
            }
        }
        Look::LightsOut => {
            if on || hot {
                let line = rect(b.x + 7.0, b.y + b.height - 4.0, b.width - 14.0, 1.0);
                quad(r, line, 0.0, white(if on { 1.0 } else { 0.5 }));
            }
        }
        Look::Quest => {
            if on {
                quad(r, inset(b, 2.0), 0.0, accent());
            } else if hot {
                edged(r, inset(b, 2.0), 0.0, hex(0x0d1244), 2.0, Color::WHITE);
            }
        }
        l => {
            let radius = match l {
                Look::Terminal | Look::MangaNight | Look::BigType => 0.0,
                Look::Theatre | Look::Vhs | Look::Study | Look::Billboard => round(9.0),
                _ => b.height / 2.0,
            };
            if on {
                let c = match l {
                    Look::MangaNight => Color::WHITE,
                    Look::Terminal | Look::BigType | Look::Glass => accent(),
                    _ => accent().scale_alpha(0.2),
                };
                quad(r, b, radius, c);
            } else if hot {
                quad(r, b, radius, lit);
            }
        }
    }
}

fn play(r: &mut iced::Renderer, b: Rectangle, hot: bool) {
    match now() {
        // (No box: a bigger icon.)
        Look::LightsOut => {
            if hot {
                quad(r, b, b.height / 2.0, white(0.12));
            }
        }
        _ => skin::part(r, b, Part::Play, hot),
    }
}

/// A dark shade with no edge, behind a sign that has no box.
fn shade(r: &mut iced::Renderer, b: Rectangle) {
    let dot = Rectangle {
        x: b.center_x() - 6.0,
        y: b.center_y() - 6.0,
        width: 12.0,
        height: 12.0,
    };
    shaded(
        r,
        dot,
        6.0,
        Color::BLACK.scale_alpha(0.6),
        0.0,
        NONE,
        glow(Color::BLACK.scale_alpha(0.75), 46.0),
    );
}

/// "Paused", in the middle of the picture: the play button's shape, dark.
fn paused(r: &mut iced::Renderer, b: Rectangle) {
    let fill = bg().scale_alpha(0.62);
    match now() {
        // (No box, only a soft shade: seen on a white picture too.)
        Look::LightsOut => shade(r, b),
        Look::Cockpit => {
            cut(r, b, 18.0, fill);
            cut_line(r, b, 18.0, 2.0, accent());
        }
        Look::Quest => {
            edged(r, b, 0.0, hex(0x0a0c24).scale_alpha(0.8), 3.0, Color::WHITE);
        }
        Look::Neon => {
            tube(r, b, b.height / 2.0, true);
            quad(r, b, b.height / 2.0, hex(0x1a0b1f));
        }
        Look::Sakura => {
            edged(
                r,
                b,
                petal_corners(b.height / 2.0, 12.0),
                fill,
                1.5,
                accent(),
            );
        }
        Look::Terminal => edged(r, b, 0.0, fill, 1.0, accent()),
        Look::MangaNight => edged(r, b, 0.0, fill, 4.0, Color::WHITE),
        Look::BigType => edged(r, b, 0.0, fill, 3.0, accent()),
        Look::Glass => {
            quad(r, b, ROUND, hex(0x151b27).scale_alpha(0.66));
            pane(r, b, b.height / 2.0);
        }
        Look::Mochi => {
            puff(r, b, b.height / 2.0, surface().scale_alpha(0.85));
        }
        l => {
            let line = if matches!(l, Look::Billboard | Look::Console) {
                white(0.5)
            } else {
                accent()
            };
            edged(r, b, b.height / 2.0, fill, 1.5, line);
        }
    }
}

fn skip(r: &mut iced::Renderer, b: Rectangle, hot: bool) {
    let fill = if hot { surface2() } else { surface() };
    let dark = bg().scale_alpha(if hot { 0.95 } else { 0.84 });
    match now() {
        Look::Glass => {
            quad(
                r,
                b,
                ROUND,
                hex(0x151b27).scale_alpha(if hot { 0.72 } else { 0.86 }),
            );
            pane(r, b, b.height / 2.0);
        }
        Look::LightsOut => {
            quad(r, b, 0.0, black(if hot { 0.9 } else { 0.7 }));
            quad(
                r,
                rect(b.x, b.y + b.height - 1.0, b.width, 1.0),
                0.0,
                Color::WHITE,
            );
        }
        Look::Neon => {
            tube(r, b, 12.0, false);
            quad(r, b, 12.0, if hot { hex(0x123242) } else { hex(0x0b1826) });
        }
        Look::MangaNight => {
            quad(
                r,
                rect(b.x + 4.0, b.y + 4.0, b.width, b.height),
                0.0,
                black(0.75),
            );
            edged(
                r,
                b,
                0.0,
                if hot { surface2() } else { bg() },
                3.0,
                Color::WHITE,
            );
        }
        Look::Cockpit => {
            cut(r, b, 11.0, dark);
            cut_line(r, b, 11.0, 2.0, accent());
        }
        Look::Quest => edged(
            r,
            b,
            0.0,
            hex(if hot { 0x26349a } else { 0x0d1244 }),
            3.0,
            Color::WHITE,
        ),
        Look::Hifi => skin::key(r, b, 8.0, false, hot),
        Look::Mochi => puff(r, b, b.height / 2.0, fill),
        Look::Sakura => edged(r, b, petal_corners(17.0, 6.0), dark, 1.5, accent()),
        Look::Terminal => edged(r, b, 0.0, dark, 1.0, accent()),
        Look::Sumi => {
            quad(r, b, 2.0, dark);
            quad(
                r,
                rect(b.x, b.y + b.height - 3.0, b.width, 3.0),
                0.0,
                accent(),
            );
        }
        Look::BigType => edged(r, b, 0.0, dark, 2.0, ink()),
        Look::Magazine | Look::Aurora => edged(r, b, b.height / 2.0, dark, 1.5, ink()),
        Look::Console => quad(r, b, b.height / 2.0, fill),
        Look::Festival => skin::part(r, b, Part::Chip(false), hot),
        _ => edged(r, b, round(8.0), dark, 1.5, accent()),
    }
}

// ── The timeline ──────────────────────────────────────────────────────

/// How a theme draws how far the episode is.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Track {
    /// A line, its ends round or square.
    Line { round: bool },
    /// Little blocks: this wide, this far apart.
    Blocks(f32, f32),
    /// In a white frame.
    Framed,
    /// Lit gas.
    Tube,
    /// Puffed up.
    Puffy,
}

/// Where it is.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Knob {
    Dot,
    /// A dot with a ring around it.
    Ringed,
    /// An upright line, this wide.
    Tick(f32),
    /// A block, this wide and high.
    Block(f32, f32),
    Diamond,
    /// A stereo's slider.
    Fader,
    Blossom,
    Lantern,
}

/// The theme's track, how thick it is, and its knob.
fn rail() -> (Track, f32, Knob) {
    let line = |round| Track::Line { round };
    match now() {
        Look::Studio | Look::Glass | Look::Aurora => (line(true), 6.0, Knob::Dot),
        Look::Theatre => (line(true), 4.0, Knob::Diamond),
        Look::Billboard => (line(false), 5.0, Knob::Dot),
        Look::LightsOut => (line(false), 2.0, Knob::Tick(2.0)),
        Look::Neon => (Track::Tube, 5.0, Knob::Dot),
        Look::Terminal => (Track::Blocks(6.0, 2.0), 10.0, Knob::Block(8.0, 18.0)),
        Look::Sumi => (line(false), 4.0, Knob::Block(12.0, 12.0)),
        Look::MangaNight => (line(false), 7.0, Knob::Block(9.0, 18.0)),
        Look::Cockpit => (Track::Blocks(7.0, 3.0), 7.0, Knob::Tick(3.0)),
        Look::Quest => (Track::Framed, 12.0, Knob::Block(8.0, 18.0)),
        Look::Study => (line(true), 5.0, Knob::Ringed),
        Look::Hifi => (Track::Blocks(5.0, 2.0), 9.0, Knob::Fader),
        Look::Vhs => (line(false), 5.0, Knob::Tick(4.0)),
        Look::Mochi => (Track::Puffy, 9.0, Knob::Dot),
        Look::BigType => (line(false), 9.0, Knob::Block(6.0, 18.0)),
        Look::Magazine => (line(false), 2.0, Knob::Dot),
        Look::Console => (line(true), 6.0, Knob::Ringed),
        Look::Sakura => (line(true), 5.0, Knob::Blossom),
        Look::Festival => (line(true), 5.0, Knob::Lantern),
    }
}

/// A stretch of the timeline: from, to (0 to 1), and whether it's an
/// opening or an ending.
pub(super) type Stretch = (f32, f32, bool);

/// The color of an opening or an ending on the timeline.
fn marked() -> Color {
    color(now().marked())
}

/// The episode's stretches across `b`, played as far as `at` (0 to 1).
pub(super) fn timeline(
    r: &mut iced::Renderer,
    b: Rectangle,
    parts: &[Stretch],
    at: f32,
    hot: bool,
) {
    let at = at.clamp(0.0, 1.0);
    let (track, thick, knob) = rail();
    let thick = if hot && thick < 7.0 {
        thick + 1.0
    } else {
        thick
    };
    let cy = b.y + b.height / 2.0;
    let bar = rect(b.x, (cy - thick / 2.0).round(), b.width, thick);
    let x = |share: f32| b.x + b.width * share;
    let (played, rest) = (progress(), white(0.24));
    // A stretch's color: played, or not yet.
    let shade = |mark: bool, done: bool| match (mark, done) {
        (true, true) => marked(),
        (true, false) => marked().scale_alpha(0.64),
        (false, true) => played,
        (false, false) => rest,
    };
    match track {
        Track::Blocks(on, off) => {
            let n = ((b.width + off) / (on + off)).floor() as usize;
            for i in 0..n {
                let left = b.x + i as f32 * (on + off);
                let mid = (left + on / 2.0 - b.x) / b.width;
                let mark = parts.iter().any(|p| p.2 && mid >= p.0 && mid < p.1);
                quad(
                    r,
                    rect(left, bar.y, on, bar.height),
                    0.0,
                    shade(mark, mid <= at),
                );
            }
        }
        Track::Framed => {
            edged(r, bar, 0.0, hex(0x0a0c24), 2.0, Color::WHITE);
            let inside = inset(bar, 2.0);
            let x = |share: f32| inside.x + inside.width * share;
            for (from, to, mark) in parts {
                let done = at.clamp(*from, *to);
                if *mark {
                    let rest = rect(x(done), inside.y, x(*to) - x(done), inside.height);
                    quad(r, rest, 0.0, shade(true, false));
                }
                let done = rect(x(*from), inside.y, x(done) - x(*from), inside.height);
                let c = shade(*mark, true);
                quad(
                    r,
                    done,
                    0.0,
                    down(&[(0.0, white(0.9)), (0.35, c), (1.0, c)]),
                );
            }
        }
        _ => {
            let radius = match track {
                Track::Line { round: false } => 0.0,
                _ => thick / 2.0,
            };
            for (i, (from, to, mark)) in parts.iter().enumerate() {
                let (mut left, mut right) = (x(*from), x(*to));
                // (A gap between chapters, unless there's no room for one.)
                if right - left > 6.0 {
                    left += if i > 0 { 1.5 } else { 0.0 };
                    right -= if i + 1 < parts.len() { 1.5 } else { 0.0 };
                }
                let whole = rect(left, bar.y, right - left, thick);
                quad(r, whole, radius, shade(*mark, false));
                let done = rect(left, bar.y, x(at).min(right) - left, thick);
                if done.width <= 0.0 {
                    continue;
                }
                let c = shade(*mark, true);
                match track {
                    Track::Tube => {
                        let light = glow(c.scale_alpha(0.8), 10.0);
                        shaded(r, done, radius, c, 0.0, NONE, light);
                    }
                    Track::Puffy => {
                        let puffed = down(&[(0.0, white(0.75)), (0.4, c), (1.0, c)]);
                        quad(r, done, radius, puffed);
                    }
                    _ => quad(r, done, radius, c),
                }
            }
        }
    }
    draw_knob(r, x(at), cy, knob, hot);
}

fn draw_knob(r: &mut iced::Renderer, x: f32, cy: f32, knob: Knob, hot: bool) {
    let grow = if hot { 1.25 } else { 1.0 };
    let square = |size: f32| {
        let s = size * grow;
        rect(x - s / 2.0, cy - s / 2.0, s, s)
    };
    let shadow = drop_shadow(1.0, 5.0, 0.5);
    match knob {
        Knob::Dot => {
            let (size, c) = match now() {
                Look::Billboard | Look::Magazine => (12.0, progress()),
                Look::Mochi => (17.0, accent()),
                Look::Aurora => (14.0, Color::WHITE),
                _ => (13.0, Color::WHITE),
            };
            let b = square(size);
            match now() {
                Look::Mochi => puff(r, b, ROUND, c),
                Look::Neon => {
                    let light = glow(progress(), 14.0);
                    shaded(r, b, ROUND, c, 0.0, NONE, light);
                }
                Look::Aurora => {
                    let light = glow(progress().scale_alpha(0.8), 14.0);
                    shaded(r, b, ROUND, c, 0.0, NONE, light);
                }
                _ => shaded(r, b, ROUND, c, 0.0, NONE, shadow),
            }
        }
        Knob::Ringed => {
            let c = if now() == Look::Console {
                Color::WHITE
            } else {
                hex(0x2a1208)
            };
            shaded(r, square(15.0), ROUND, c, 4.0, progress(), shadow);
        }
        Knob::Tick(w) => {
            let h = 17.0;
            let c = match now() {
                Look::Cockpit => accent(),
                Look::Vhs => progress(),
                _ => Color::WHITE,
            };
            let b = rect(x - w / 2.0, cy - h / 2.0, if hot { w + 1.0 } else { w }, h);
            shaded(r, b, 0.0, c, 0.0, NONE, shadow);
        }
        Knob::Block(w, h) => {
            let w = if hot { w + 2.0 } else { w };
            let b = rect(x - w / 2.0, cy - h / 2.0, w, h);
            let (c, width, line) = match now() {
                Look::MangaNight => (Color::WHITE, 2.0, Color::BLACK),
                Look::Quest => (accent(), 2.0, Color::WHITE),
                Look::Sumi => (accent(), 1.5, ink()),
                _ => (ink(), 0.0, NONE),
            };
            shaded(r, b, 0.0, c, width, line, shadow);
        }
        Knob::Diamond => {
            let b = square(17.0);
            art(r, b, "knob diamond", None, || {
                doc(
                    17.0,
                    17.0,
                    "<path d='M8.500 .7 16.300 8.500 8.500 16.300 .7 8.500Z' fill='#f3d48b' \
                     stroke='#3a1206' stroke-width='1.200'/>\
                     <path d='M8.500 4.300 12.700 8.500 8.500 12.700 4.300 8.500Z' fill='#c9973f'/>",
                )
            });
        }
        Knob::Fader => {
            let b = rect(x - 6.0, cy - 9.0, 12.0, 18.0);
            shaded(
                r,
                b,
                3.0,
                hex(if hot { 0xffffff } else { 0xe4e6e8 }),
                0.0,
                NONE,
                drop_shadow(2.0, 5.0, 0.6),
            );
            let metal = down(&[(0.0, hex(0xd3d6d8)), (1.0, hex(0x85898c))]);
            quad(r, rect(b.x, b.y + 1.0, b.width, b.height - 1.0), 3.0, metal);
            quad(r, rect(x - 1.0, cy - 6.0, 2.0, 12.0), 0.0, hex(0x1f2123));
        }
        Knob::Blossom => {
            let b = square(18.0);
            art(r, b, "knob blossom", None, || {
                let petals: String = (0..5)
                    .map(|i| {
                        format!(
                            "<path d='M9 9C5.200 6.600 5.400 2 7.600 .8L9 2.200 10.400 .8C12.600 2 \
                             12.800 6.600 9 9Z' transform='rotate({} 9 9)'/>",
                            i * 72
                        )
                    })
                    .collect();
                doc(
                    18.0,
                    18.0,
                    &format!(
                        "<g fill='#ffd3e3' stroke='#c2497d' stroke-width='.700'>{petals}</g>\
                         <circle cx='9' cy='9' r='1.800' fill='#e2558f'/>"
                    ),
                )
            });
        }
        Knob::Lantern => {
            let s = grow;
            let b = rect(x - 6.5 * s, cy - 9.0 * s, 13.0 * s, 18.0 * s);
            let light = glow(hex(0xff963c).scale_alpha(0.8), 14.0);
            shaded(r, b, 5.5 * s, hex(0x15101a), 0.0, NONE, light);
            let paper = rect(b.x, b.y + 3.0, b.width, b.height - 6.0);
            quad(
                r,
                paper,
                5.0,
                down(&[
                    (0.0, hex(0xff9a3c)),
                    (0.5, hex(0xffe9a8)),
                    (1.0, hex(0xff9a3c)),
                ]),
            );
        }
    }
}

/// The light around what a controller's on: as round as the theme's
/// buttons are.
pub(super) fn tool_radius() -> f32 {
    match now() {
        Look::Studio => ROUND,
        Look::Terminal | Look::MangaNight | Look::BigType | Look::Quest | Look::LightsOut => 0.0,
        Look::Cockpit => 2.0,
        Look::Hifi => 6.0,
        Look::Theatre | Look::Vhs | Look::Study | Look::Billboard => round(9.0),
        _ => ROUND,
    }
}

/// A switch's corners (none said: iced's own round ones).
pub(super) fn switch_corners() -> Option<Radius> {
    matches!(
        now(),
        Look::Terminal
            | Look::MangaNight
            | Look::BigType
            | Look::Quest
            | Look::LightsOut
            | Look::Cockpit
            | Look::Sumi
    )
    .then(|| 0.0.into())
}
