//! The themes' buttons, chips, sidebar entries, boxes and tags: what's
//! drawn behind their labels, and what color the labels are.

use iced::border::Radius;
use iced::{Background, Color, Rectangle, Shadow, Vector};

use super::backdrop::{Lit, curtain, frosted, lit_edge, pane};
use super::look::{Look, now};
use super::paint::*;
use super::style::*;

/// What something is, for the theme to draw.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Part {
    /// The main thing to do; everything else there is.
    Primary,
    Plain,
    /// A choice: picked, or not; or ruled out.
    Chip(bool),
    Refused,
    /// A page in the sidebar: the open one, or not.
    Nav(bool),
    /// The switch between anime, manga and novels; one of its sides.
    Switch,
    Side(bool),
    /// A box around things that go together.
    Card,
    /// The button that plays what's next.
    Play,
}

/// A part's color, line, corners and shadow.
struct Skin {
    fill: Background,
    line: (f32, Color),
    radius: Radius,
    shadow: Shadow,
}

impl Skin {
    fn new(fill: impl Into<Background>, radius: f32) -> Self {
        Self {
            fill: fill.into(),
            line: (0.0, Color::TRANSPARENT),
            radius: radius.into(),
            shadow: Shadow::default(),
        }
    }

    fn line(mut self, width: f32, c: Color) -> Self {
        self.line = (width, c);
        self
    }

    fn corners(mut self, radius: Radius) -> Self {
        self.radius = radius;
        self
    }

    fn shadow(mut self, shadow: Shadow) -> Self {
        self.shadow = shadow;
        self
    }

    fn put(self, r: &mut iced::Renderer, b: Rectangle) {
        shaded(
            r,
            b,
            self.radius,
            self.fill,
            self.line.0,
            self.line.1,
            self.shadow,
        );
    }
}

/// Two corners round, two nearly square (Sakura's petals).
pub(super) fn petal_corners(big: f32, small: f32) -> Radius {
    Radius {
        top_left: big,
        top_right: small,
        bottom_right: big,
        bottom_left: small,
    }
}

const NONE: Color = Color::TRANSPARENT;

/// The accent, top to bottom.
fn gold_leaf() -> Background {
    match now() {
        Look::Theatre => down(&[(0.0, hex(0xf3d48b)), (1.0, hex(0xc9973f))]),
        Look::Study => down(&[
            (0.0, hex(0xfff2c9)),
            (0.05, hex(0xefcd86)),
            (1.0, hex(0xb8842f)),
        ]),
        Look::Festival => down(&[(0.0, hex(0xffb75c)), (1.0, hex(0xf0641f))]),
        Look::Hifi => down(&[(0.0, hex(0xffc15e)), (1.0, hex(0xf08a0c))]),
        Look::Aurora => across(&[(0.0, hex(0x6ff2c0)), (1.0, hex(0x6cd3ff))]),
        Look::Sakura => across(&[(0.0, hex(0xff9cc3)), (1.0, hex(0xffc3d8))]),
        _ => Background::Color(accent()),
    }
}

/// A slanted end on each side.
fn slant(r: &mut iced::Renderer, b: Rectangle, by: f32, c: Color) {
    shape(r, b, "slant", c, |w, h| {
        format!("M{by} 0H{w}L{} {h}H0Z", w - by)
    });
}

/// Puffed up: lit from above, shaded below.
pub(super) fn puff(r: &mut iced::Renderer, b: Rectangle, radius: f32, c: Color) {
    let radius = radius.min(b.height / 2.0);
    shaded(
        r,
        b,
        radius,
        c,
        0.0,
        NONE,
        Shadow {
            color: hex(0x10051c).scale_alpha(0.42),
            offset: Vector::new(0.0, 7.0),
            blur_radius: 14.0,
        },
    );
    quad(
        r,
        b,
        radius,
        down(&[
            (0.0, white(0.26)),
            (0.18, white(0.03)),
            (0.72, hex(0x140622).scale_alpha(0.0)),
            (1.0, hex(0x140622).scale_alpha(0.34)),
        ]),
    );
}

/// A key on a stereo: raised, or pushed in.
pub(super) fn key(r: &mut iced::Renderer, b: Rectangle, radius: f32, pushed: bool, hot: bool) {
    if pushed {
        quad(r, b, radius, hex(0x0c0d0e));
        quad(
            r,
            inset(b, 1.0),
            radius,
            down(&[
                (0.0, hex(0x0f1011)),
                (0.3, hex(0x1f2123)),
                (1.0, hex(0x2a2c2e)),
            ]),
        );
        return;
    }
    let under = rect(b.x, b.y + 2.0, b.width, b.height);
    shaded(
        r,
        under,
        radius,
        hex(0x0c0d0e),
        0.0,
        NONE,
        drop_shadow(2.0, 8.0, 0.5),
    );
    quad(r, b, radius, hex(0x62666a));
    let face = rect(b.x, b.y + 1.0, b.width, b.height - 1.0);
    let (top, bottom) = if hot {
        (0x45484b, 0x2c2e31)
    } else {
        (0x3b3e41, 0x26282a)
    };
    quad(
        r,
        face,
        radius,
        down(&[(0.0, hex(top)), (1.0, hex(bottom))]),
    );
}

/// A well something sits in: darker at the top edge.
pub(super) fn well(r: &mut iced::Renderer, b: Rectangle, radius: f32, c: Color) {
    let lip = rect(b.x, b.y + 1.0, b.width, b.height);
    quad(r, lip, radius, white(0.12));
    quad(r, b, radius, c);
    quad(
        r,
        rect(b.x, b.y, b.width, b.height.min(12.0)),
        iced::border::top(radius),
        down(&[(0.0, black(0.6)), (1.0, black(0.0))]),
    );
}

/// A window in an old game: a white line inside a dark one.
pub(super) fn window(r: &mut iced::Renderer, b: Rectangle, line: Color) {
    quad(r, b, 5.0, hex(0x0a0c24));
    quad(r, inset(b, 3.0), 3.0, line);
    quad(r, inset(b, 6.0), 1.0, hex(0x0a0c24));
    quad(
        r,
        inset(b, 8.0),
        0.0,
        down(&[(0.0, hex(0x2b3cab)), (1.0, hex(0x131a5c))]),
    );
}

/// A neon tube bent around `b`: white-hot, in its own light.
pub(super) fn tube(r: &mut iced::Renderer, b: Rectangle, radius: f32, pink: bool) {
    let (hot, c) = if pink {
        (0xffd9f1, 0xff3db4)
    } else {
        (0xdffcff, 0x1fd9f5)
    };
    // (A shadow falls off faster than light does: two of them.)
    let ring = b.expand(2.0);
    for (blur, a) in [(34.0, 0.32), (12.0, 0.85)] {
        shaded(
            r,
            ring,
            radius + 2.0,
            NONE,
            2.0,
            hex(hot),
            glow(hex(c).scale_alpha(a), blur),
        );
    }
}

/// Draws a part of the page behind its label; `hot` when the pointer's
/// over it (and it can be pressed).
pub(super) fn part(r: &mut iced::Renderer, b: Rectangle, part: Part, hot: bool) {
    let l = now();
    // What's the same for most themes.
    let plain = |r: &mut iced::Renderer| {
        Skin::new(if hot { surface2() } else { surface() }, round(9.0))
            .line(1.0, line_color())
            .put(r, b);
    };
    let accented = |r: &mut iced::Renderer, radius: f32| {
        Skin::new(gold_leaf(), radius)
            .shadow(drop_shadow(3.0, 10.0, 0.35))
            .put(r, b);
    };
    let underlined = |r: &mut iced::Renderer, c: Color, thick: f32| {
        quad(r, rect(b.x, b.y + b.height - thick, b.width, thick), 0.0, c);
    };
    match (l, part) {
        // ── Glass ──
        (Look::Glass, Part::Primary | Part::Play | Part::Chip(true) | Part::Side(true)) => {
            Skin::new(white(if hot { 0.86 } else { 1.0 }), ROUND)
                .shadow(drop_shadow(3.0, 12.0, 0.25))
                .put(r, b);
        }
        (Look::Glass, Part::Switch) => quad(r, b, 15.0, black(0.24)),
        (Look::Glass, Part::Nav(on)) => {
            let a = if on {
                0.24
            } else if hot {
                0.12
            } else {
                return;
            };
            quad(r, b, 14.0, white(a));
            if on {
                lit_edge(r, b, 14.0);
            }
        }
        (Look::Glass, Part::Side(false)) => {
            if hot {
                quad(r, b, 12.0, white(0.1));
            }
        }
        (Look::Glass, Part::Plain | Part::Chip(false) | Part::Refused | Part::Card) => {
            let radius = match part {
                Part::Card => 22.0,
                Part::Plain => 14.0,
                _ => ROUND,
            };
            pane(r, b, radius);
            if part == Part::Refused {
                quad(r, b, radius.min(b.height / 2.0), red().scale_alpha(0.2));
            } else if hot {
                quad(r, b, radius.min(b.height / 2.0), white(0.1));
            }
        }
        // ── Theatre ──
        (Look::Theatre, Part::Nav(true) | Part::Side(true) | Part::Chip(true)) => {
            accented(r, 3.0);
        }
        (Look::Theatre, Part::Nav(false) | Part::Side(false)) => {
            if hot {
                quad(r, b, 3.0, hex(0x140306).scale_alpha(0.5));
            }
        }
        (Look::Theatre, Part::Switch) => {
            Skin::new(hex(0x140306).scale_alpha(0.75), 5.0)
                .line(1.0, hex(0xc9973f))
                .put(r, b);
        }
        (Look::Theatre, Part::Chip(false)) => {
            if hot {
                quad(r, b, 3.0, surface2());
            }
        }
        // ── Billboard ──
        (Look::Billboard, Part::Chip(true)) => underlined(r, progress(), 3.0),
        (Look::Billboard, Part::Chip(false)) => {
            if hot {
                underlined(r, white(0.35), 3.0);
            }
        }
        (Look::Billboard, Part::Nav(_)) => {
            if hot {
                quad(r, b, 6.0, white(0.08));
            }
        }
        (Look::Billboard, Part::Switch) => quad(r, b, 8.0, white(0.12)),
        (Look::Billboard, Part::Plain) => {
            Skin::new(white(if hot { 0.24 } else { 0.14 }), 6.0).put(r, b);
        }
        // ── Lights out ──
        (Look::LightsOut, Part::Nav(on)) => {
            if on {
                let dot = rect(b.x + 2.0, b.y + b.height / 2.0 - 3.0, 6.0, 6.0);
                quad(r, dot, 3.0, Color::WHITE);
            }
        }
        (Look::LightsOut, Part::Side(on) | Part::Chip(on)) => {
            if on || hot {
                underlined(r, white(if on { 1.0 } else { 0.4 }), 1.0);
            }
        }
        (Look::LightsOut, Part::Switch) => {}
        (Look::LightsOut, Part::Plain) => {
            Skin::new(if hot { surface2() } else { NONE }, 0.0)
                .line(1.0, hex(0x555555))
                .put(r, b);
        }
        // ── Neon ──
        (Look::Neon, Part::Primary | Part::Play) => {
            let radius = if part == Part::Play {
                b.height / 2.0
            } else {
                round(10.0)
            };
            quad(
                r,
                b,
                radius,
                if hot { hex(0x5c1547) } else { hex(0x22071f) },
            );
            tube(r, b, radius, true);
        }
        (Look::Neon, Part::Chip(on)) => {
            let radius = b.height / 2.0;
            if on {
                quad(r, b, radius, hex(0x3a1140));
                tube(r, b, radius, true);
            } else {
                Skin::new(if hot { surface2() } else { surface() }, radius)
                    .line(1.0, line_color())
                    .put(r, b);
            }
        }
        (Look::Neon, Part::Nav(on)) => {
            if on {
                quad(r, inset(b, 2.0), 10.0, hex(0x0e2434));
                tube(r, inset(b, 2.0), 10.0, false);
            } else if hot {
                quad(r, b, 10.0, hex(0xff5fc4).scale_alpha(0.14));
            }
        }
        (Look::Neon, Part::Switch) => {
            Skin::new(NONE, 11.0).line(1.0, line_color()).put(r, b);
        }
        // ── Terminal ──
        (Look::Terminal, Part::Nav(on) | Part::Side(on)) => {
            let c = if on {
                if matches!(part, Part::Nav(_)) {
                    accent()
                } else {
                    ink()
                }
            } else if hot {
                surface2()
            } else {
                return;
            };
            quad(r, b, 0.0, c);
        }
        (Look::Terminal, Part::Chip(on)) => {
            if on || hot {
                let c = if on { accent() } else { faint() };
                let under = rect(b.x + 6.0, b.y + b.height - 3.0, b.width - 12.0, 2.0);
                quad(r, under, 0.0, c);
            }
        }
        (Look::Terminal, Part::Switch) => {}
        // ── Sumi ──
        (Look::Sumi, Part::Nav(true)) => {
            art(r, b, "brush", None, || {
                "<svg xmlns='http://www.w3.org/2000/svg' width='200' height='38' viewBox='0 0 200 38'>\
                 <path d='M3 10C40 4 120 3 192 7l5 3-6 3 7 4-9 4 6 5-10 3c-60 5-120 5-178 3l6-4-9-3 5-5-7-4z' fill='#c93a24'/></svg>"
                    .into()
            });
        }
        (Look::Sumi, Part::Nav(false)) => {
            if hot {
                quad(r, b, 2.0, white(0.05));
            }
        }
        (Look::Sumi, Part::Chip(on) | Part::Side(on)) => {
            if on || hot {
                underlined(r, if on { accent() } else { line_color() }, 2.0);
            }
        }
        (Look::Sumi, Part::Switch) => underlined(r, line_color(), 1.0),
        // ── Manga night ──
        (Look::MangaNight, Part::Nav(on)) => {
            if on {
                shape(r, b, "flag", Color::WHITE, |w, h| {
                    format!("M0 0H{w}L{} {h}H0Z", w - 13.0)
                });
            } else if hot {
                quad(r, b, 0.0, white(0.15));
            }
        }
        (Look::MangaNight, Part::Side(on)) => {
            if on {
                quad(r, b, 0.0, Color::WHITE);
            } else if hot {
                quad(r, b, 0.0, white(0.15));
            }
        }
        (Look::MangaNight, Part::Switch) => {
            Skin::new(bg(), 0.0).line(3.0, Color::WHITE).put(r, b);
        }
        (Look::MangaNight, Part::Primary | Part::Play | Part::Chip(true)) => {
            Skin::new(if hot { Color::WHITE } else { accent() }, 0.0)
                .shadow(Shadow {
                    color: hex(0x4a4a4a),
                    offset: Vector::new(3.0, 3.0),
                    blur_radius: 0.0,
                })
                .put(r, b);
        }
        (Look::MangaNight, Part::Plain | Part::Chip(false) | Part::Card) => {
            let width = if part == Part::Plain { 2.0 } else { 3.0 };
            Skin::new(if hot { surface2() } else { bg() }, 0.0)
                .line(width, Color::WHITE)
                .put(r, b);
        }
        // ── Cockpit ──
        (Look::Cockpit, Part::Primary | Part::Play) => {
            let by = (b.height * 0.24).min(10.0);
            cut(r, b, by, if hot { hex(0xffa566) } else { accent() });
        }
        (Look::Cockpit, Part::Plain | Part::Card) => {
            let by = if part == Part::Card {
                14.0
            } else {
                (b.height * 0.24).min(9.0)
            };
            cut(r, b, by, if hot { surface2() } else { surface() });
            cut_line(r, b, by, 1.0, if hot { progress() } else { line_color() });
        }
        (Look::Cockpit, Part::Chip(on)) => {
            let c = if on {
                accent()
            } else if hot {
                hex(0x21353d)
            } else {
                surface2()
            };
            slant(r, b, 8.0, c);
        }
        (Look::Cockpit, Part::Side(on)) => {
            let c = if on {
                accent()
            } else if hot {
                hex(0x21353d)
            } else {
                surface2()
            };
            slant(r, b, 6.0, c);
        }
        (Look::Cockpit, Part::Switch) => {}
        (Look::Cockpit, Part::Nav(on)) => {
            let c = if on {
                hex(0x4a3020)
            } else if hot {
                surface2()
            } else {
                surface()
            };
            shape(r, b, "corner", c, |w, h| {
                format!("M0 0H{w}V{}L{} {h}H0Z", h - 10.0, w - 10.0)
            });
            if on {
                art(
                    r,
                    rect(b.x, b.y, 4.0, b.height),
                    "bar",
                    Some(accent()),
                    || doc(4.0, 40.0, "<path d='M0 0H4V40H0Z'/>"),
                );
            }
        }
        // ── Quest ──
        (Look::Quest, Part::Primary | Part::Play) => {
            quad(
                r,
                rect(b.x, b.y + 3.0, b.width, b.height),
                0.0,
                hex(0xa87a10),
            );
            quad(r, b, 0.0, if hot { hex(0xffe58a) } else { accent() });
        }
        (Look::Quest, Part::Plain | Part::Chip(_) | Part::Switch | Part::Card | Part::Refused) => {
            let line = if part == Part::Refused {
                red()
            } else if hot || part == Part::Chip(true) || part == Part::Card {
                Color::WHITE
            } else {
                hex(0x7f8fe8)
            };
            let fill = if part == Part::Chip(true) {
                accent()
            } else {
                hex(0x0d1244)
            };
            Skin::new(fill, 0.0).line(2.0, line).put(r, b);
        }
        (Look::Quest, Part::Side(on)) => {
            if on || hot {
                quad(
                    r,
                    inset(b, 1.0),
                    0.0,
                    if on { accent() } else { surface2() },
                );
            }
        }
        (Look::Quest, Part::Nav(on)) => {
            if on || hot {
                let at = rect(b.x + 8.0, b.y + b.height / 2.0 - 8.0, 12.0, 16.0);
                let c = if on { accent() } else { white(0.4) };
                art(r, at, "hand", Some(c), || {
                    doc(12.0, 16.0, "<path d='M0 0H4V4H8V6H12V10H8V12H4V16H0Z'/>")
                });
            }
        }
        // ── Aurora ──
        (Look::Aurora, Part::Nav(on)) => {
            let fill = if on {
                across(&[
                    (0.0, hex(0x6ff2c0).scale_alpha(0.34)),
                    (1.0, hex(0x8c82ff).scale_alpha(0.3)),
                ])
            } else if hot {
                surface().into()
            } else {
                return;
            };
            quad(r, b, b.height / 2.0, fill);
        }
        (Look::Aurora, Part::Side(true) | Part::Chip(true) | Part::Primary | Part::Play) => {
            quad(r, b, b.height / 2.0, gold_leaf());
            if hot {
                quad(r, b, b.height / 2.0, white(0.25));
            }
        }
        (Look::Aurora, Part::Plain) => {
            Skin::new(if hot { surface2() } else { surface() }, b.height / 2.0)
                .line(1.0, line_color())
                .put(r, b);
        }
        // ── Study ──
        (
            Look::Study,
            Part::Nav(true) | Part::Side(true) | Part::Chip(true) | Part::Primary | Part::Play,
        ) => {
            let radius = if part == Part::Play {
                b.height / 2.0
            } else {
                4.0
            };
            accented(r, radius);
            if hot {
                quad(r, b, radius, white(0.18));
            }
        }
        (Look::Study, Part::Nav(false) | Part::Side(false)) => {
            if hot {
                quad(r, b, 4.0, black(0.22));
            }
        }
        (Look::Study, Part::Switch) => quad(r, b, 6.0, black(0.34)),
        // ── Hi-fi ──
        (Look::Hifi, Part::Primary) => {
            key(r, b, 6.0, false, false);
            let face = rect(b.x, b.y + 1.0, b.width, b.height - 1.0);
            quad(r, face, 6.0, gold_leaf());
            if hot {
                quad(r, face, 6.0, white(0.2));
            }
        }
        (Look::Hifi, Part::Play) => key(r, b, b.height / 2.0, false, hot),
        (Look::Hifi, Part::Plain | Part::Side(true)) => key(r, b, 6.0, false, hot),
        (Look::Hifi, Part::Side(false)) => {
            if hot {
                quad(r, b, 6.0, white(0.07));
            }
        }
        (Look::Hifi, Part::Chip(on)) => key(r, b, 7.0, on, hot),
        (Look::Hifi, Part::Switch) => well(r, b, 8.0, hex(0x101112)),
        (Look::Hifi, Part::Nav(on)) => {
            key(r, b, 7.0, on, hot);
            let lamp = rect(b.x + b.width - 18.0, b.y + b.height / 2.0 - 4.0, 8.0, 8.0);
            if on {
                shaded(
                    r,
                    lamp,
                    4.0,
                    hex(0xffc46a),
                    0.0,
                    NONE,
                    glow(hex(0xff9a1f).scale_alpha(0.9), 12.0),
                );
            } else {
                edged(r, lamp, 4.0, hex(0x141516), 1.0, black(0.6));
            }
        }
        // ── VHS ──
        (Look::Vhs, Part::Nav(true) | Part::Side(true) | Part::Chip(true)) => {
            quad(r, b, 3.0, accent());
        }
        (Look::Vhs, Part::Switch) => quad(r, b, 4.0, hex(0x07070c)),
        // ── Mochi ──
        (Look::Mochi, Part::Nav(on) | Part::Side(on)) => {
            if on {
                puff(r, b, 21.0, accent());
            } else if hot {
                quad(r, b, b.height / 2.0, white(0.09));
            }
        }
        (Look::Mochi, Part::Switch) => quad(r, b, 20.0, hex(0x231630)),
        (Look::Mochi, Part::Primary | Part::Play | Part::Chip(true)) => {
            puff(
                r,
                b,
                b.height / 2.0,
                if hot { hex(0xffb8d4) } else { accent() },
            );
        }
        (Look::Mochi, Part::Plain | Part::Chip(false)) => {
            puff(
                r,
                b,
                b.height / 2.0,
                if hot { surface2() } else { surface() },
            );
        }
        (Look::Mochi, Part::Card) => puff(r, b, 24.0, surface()),
        // ── Big type ──
        (Look::BigType, Part::Nav(on)) => {
            if on || hot {
                quad(r, b, 0.0, if on { accent() } else { surface2() });
            }
            underlined(r, hex(0x4a4a46), 1.0);
        }
        (Look::BigType, Part::Side(on)) => {
            if on || hot {
                quad(r, b, 0.0, if on { accent() } else { surface2() });
            }
        }
        (Look::BigType, Part::Switch) => underlined(r, line_color(), 2.0),
        (Look::BigType, Part::Chip(on)) => {
            Skin::new(
                if on {
                    accent()
                } else if hot {
                    surface2()
                } else {
                    bg()
                },
                0.0,
            )
            .line(2.0, line_color())
            .put(r, b);
        }
        (Look::BigType, Part::Plain | Part::Card) => {
            Skin::new(if hot { surface2() } else { bg() }, 0.0)
                .line(2.0, line_color())
                .put(r, b);
        }
        (Look::BigType, Part::Primary | Part::Play) => {
            quad(r, b, 0.0, if hot { ink() } else { accent() });
        }
        // ── Magazine ──
        (Look::Magazine, Part::Nav(on)) => {
            if on {
                let rule = rect(b.x, b.y + b.height / 2.0 - 0.5, 14.0, 1.5);
                quad(r, rule, 0.0, accent());
            }
        }
        (Look::Magazine, Part::Side(_) | Part::Switch) => {}
        (Look::Magazine, Part::Chip(on)) => {
            if on || hot {
                underlined(r, if on { accent() } else { line_color() }, 1.5);
            }
        }
        (Look::Magazine, Part::Plain) => {
            Skin::new(if hot { surface2() } else { NONE }, b.height / 2.0)
                .line(1.0, faint())
                .put(r, b);
        }
        (Look::Magazine, Part::Primary | Part::Play) => {
            quad(
                r,
                b,
                b.height / 2.0,
                if hot { hex(0xff957c) } else { accent() },
            );
        }
        // ── Console ──
        (Look::Console, Part::Nav(on)) => {
            if on || hot {
                quad(
                    r,
                    b,
                    14.0,
                    if on {
                        surface2()
                    } else {
                        surface().scale_alpha(0.6)
                    },
                );
            }
        }
        (Look::Console, Part::Primary | Part::Play | Part::Chip(true) | Part::Side(true)) => {
            quad(
                r,
                b,
                b.height / 2.0,
                if hot { hex(0x7ae7fb) } else { accent() },
            );
        }
        (Look::Console, Part::Plain | Part::Chip(false)) => {
            quad(
                r,
                b,
                b.height / 2.0,
                if hot { surface2() } else { surface() },
            );
        }
        (Look::Console, Part::Switch) => quad(r, b, b.height / 2.0, surface()),
        (Look::Console, Part::Side(false)) => {
            if hot {
                quad(r, b, b.height / 2.0, surface2());
            }
        }
        // ── Sakura ──
        (
            Look::Sakura,
            Part::Nav(true) | Part::Chip(true) | Part::Primary | Part::Play | Part::Side(true),
        ) => {
            Skin::new(gold_leaf(), 0.0)
                .corners(petal_corners(15.0, 5.0))
                .put(r, b);
            if hot {
                quad(r, b, petal_corners(15.0, 5.0), white(0.22));
            }
        }
        (Look::Sakura, Part::Nav(false) | Part::Side(false)) => {
            if hot {
                quad(r, b, petal_corners(15.0, 5.0), surface());
            }
        }
        (Look::Sakura, Part::Switch) => quad(r, b, petal_corners(17.0, 6.0), surface()),
        (Look::Sakura, Part::Plain | Part::Chip(false) | Part::Card) => {
            let fill = if hot {
                hex(0x4a2f55).scale_alpha(0.9)
            } else {
                hex(0x1d1330).scale_alpha(0.62)
            };
            Skin::new(fill, 0.0)
                .corners(if part == Part::Card {
                    petal_corners(24.0, 8.0)
                } else {
                    petal_corners(15.0, 5.0)
                })
                .line(1.0, line_color())
                .put(r, b);
        }
        // ── Festival ──
        (Look::Festival, Part::Chip(on)) => {
            let band = 4.0;
            if on {
                shaded(
                    r,
                    b,
                    14.0,
                    hex(0x15101a),
                    0.0,
                    NONE,
                    glow(hex(0xff963c).scale_alpha(0.55), 24.0),
                );
            } else {
                quad(r, b, 14.0, hex(0x15101a));
            }
            let paper = rect(b.x, b.y + band, b.width, b.height - 2.0 * band);
            let fill = if on {
                down(&[
                    (0.0, hex(0xff9a3c)),
                    (0.5, hex(0xffe9a8)),
                    (1.0, hex(0xff9a3c)),
                ])
            } else if hot {
                hex(0x3b4685).into()
            } else {
                hex(0x2c3566).into()
            };
            quad(r, paper, 10.0, fill);
            if on {
                for i in 1..(paper.height / 7.0) as usize {
                    let rib = rect(paper.x, paper.y + i as f32 * 7.0, paper.width, 1.0);
                    quad(r, rib, 0.0, hex(0x96280f).scale_alpha(0.25));
                }
            }
        }
        (Look::Festival, Part::Nav(on)) => {
            if on {
                quad(r, b, 4.0, hex(0xfff4e0));
            } else if hot {
                quad(r, b, 4.0, hex(0x090d2a).scale_alpha(0.45));
            }
        }
        (Look::Festival, Part::Switch) => quad(r, b, 8.0, hex(0x090d2a).scale_alpha(0.6)),
        // ── Everything else ──
        (_, Part::Primary | Part::Play) => {
            let radius = if part == Part::Play && round(10.0) > 0.0 && l != Look::Terminal {
                b.height / 2.0
            } else {
                round(10.0)
            };
            accented(r, radius);
            if hot {
                quad(r, b, radius, white(0.2));
            }
        }
        (_, Part::Plain) => plain(r),
        (_, Part::Refused) => {
            Skin::new(red().scale_alpha(0.14), round(ROUND))
                .line(1.0, red().scale_alpha(0.6))
                .put(r, b);
        }
        (_, Part::Chip(on)) => {
            if on {
                accented(r, round(ROUND));
            } else {
                Skin::new(if hot { surface2() } else { surface() }, round(ROUND))
                    .line(1.0, line_color())
                    .put(r, b);
            }
        }
        (_, Part::Nav(on)) => {
            if on || hot {
                quad(r, b, round(8.0), if on { surface2() } else { surface() });
            }
        }
        (_, Part::Switch) => quad(r, b, round(10.0), surface()),
        (_, Part::Side(on)) => {
            if on || hot {
                quad(
                    r,
                    b,
                    round(7.0),
                    if on { gold_leaf() } else { surface2().into() },
                );
            }
        }
        (_, Part::Card) => {
            Skin::new(surface(), round(12.0))
                .line(1.0, line_color())
                .put(r, b);
        }
    }
}

/// Its label's color.
pub(super) fn part_ink(part: Part) -> Color {
    let l = now();
    match part {
        Part::Primary | Part::Play => match l {
            Look::Neon => hex(0xffd9f1),
            Look::Hifi if part == Part::Play => Color::WHITE,
            _ => on_accent(),
        },
        Part::Refused => red(),
        Part::Plain | Part::Card | Part::Switch => ink(),
        Part::Chip(true) => match l {
            Look::Billboard | Look::LightsOut | Look::Neon | Look::Sumi => ink(),
            Look::Terminal | Look::Magazine | Look::Hifi => accent(),
            _ => on_accent(),
        },
        Part::Chip(false) => match l {
            Look::MangaNight | Look::Quest | Look::BigType | Look::Festival => ink(),
            _ => muted(),
        },
        Part::Side(true) => match l {
            Look::LightsOut | Look::Sumi => ink(),
            Look::Magazine | Look::Hifi => accent(),
            Look::Terminal | Look::MangaNight => bg(),
            _ => on_accent(),
        },
        Part::Side(false) => match l {
            Look::Theatre => hex(0xfbe6c4),
            Look::Study => hex(0xf0dcb8),
            Look::BigType | Look::MangaNight => ink(),
            _ => muted(),
        },
        Part::Nav(true) => match l {
            Look::Theatre | Look::Terminal | Look::Study | Look::Mochi => on_accent(),
            Look::BigType | Look::Sakura | Look::Sumi | Look::Vhs => on_accent(),
            Look::MangaNight => Color::BLACK,
            Look::Quest => accent(),
            Look::Festival => hex(0x22307c),
            _ => ink(),
        },
        Part::Nav(false) => match l {
            Look::Theatre => hex(0xfbe6c4),
            Look::Study => hex(0xf0dcb8),
            Look::Festival => hex(0xe8e6f5),
            Look::Quest | Look::BigType | Look::MangaNight => ink(),
            Look::Hifi => hex(0xdedcd5),
            _ => muted(),
        },
    }
}

// ── The sidebar ───────────────────────────────────────────────────────

/// The sidebar's panel: `b` is its place, all the way up and down; `outer`
/// the window.
pub(super) fn sidebar(r: &mut iced::Renderer, b: Rectangle, outer: Rectangle, lit: Option<&Lit>) {
    let edge = |r: &mut iced::Renderer, w: f32, c: Color| {
        quad(r, rect(b.x + b.width - w, b.y, w, b.height), 0.0, c);
    };
    match now() {
        Look::Glass => frosted(r, b, outer, 28.0, lit),
        Look::Theatre => {
            curtain(r, b);
            shaded(
                r,
                b,
                0.0,
                black(0.0),
                0.0,
                NONE,
                Shadow {
                    color: black(0.7),
                    offset: Vector::new(8.0, 0.0),
                    blur_radius: 26.0,
                },
            );
            quad(r, b, 0.0, hex(0x120205).scale_alpha(0.52));
            edge(r, 3.0, hex(0xc9973f));
        }
        Look::Billboard => quad(r, b, 0.0, bg()),
        Look::LightsOut | Look::Console => {
            quad(r, b, 0.0, bars());
        }
        Look::Neon => quad(r, b, 0.0, hex(0x090514).scale_alpha(0.74)),
        Look::Terminal => {
            Skin::new(bg(), 0.0).line(1.0, line_color()).put(r, b);
        }
        Look::MangaNight => {
            quad(r, b, 0.0, bg());
            edge(r, 5.0, Color::WHITE);
        }
        Look::Cockpit => {
            quad(r, b, 0.0, bars());
            edge(r, 1.0, line_color());
            quad(
                r,
                rect(b.x + b.width - 6.0, b.y, 1.0, b.height),
                0.0,
                line_color(),
            );
        }
        Look::Quest => window(r, b, Color::WHITE),
        Look::Aurora => quad(
            r,
            b,
            0.0,
            across(&[
                (0.0, hex(0x050d20).scale_alpha(0.78)),
                (1.0, hex(0x050d20).scale_alpha(0.3)),
            ]),
        ),
        Look::Study => {
            shaded(
                r,
                b,
                0.0,
                hex(0x4a1f17),
                0.0,
                NONE,
                Shadow {
                    color: black(0.5),
                    offset: Vector::new(8.0, 0.0),
                    blur_radius: 22.0,
                },
            );
            quad(
                r,
                b,
                0.0,
                down(&[
                    (0.0, hex(0xffbe78).scale_alpha(0.14)),
                    (0.5, black(0.0)),
                    (1.0, black(0.3)),
                ]),
            );
            // Stitched leather.
            let seam = inset(b, 9.0);
            let c = hex(0xb98a56);
            let (long, step) = (8.0, 14.0);
            for i in 0..(seam.height / step) as usize {
                let y = seam.y + i as f32 * step;
                quad(r, rect(seam.x, y, 2.0, long), 1.0, c);
                quad(r, rect(seam.x + seam.width - 2.0, y, 2.0, long), 1.0, c);
            }
            for i in 0..(seam.width / step) as usize {
                let x = seam.x + i as f32 * step;
                quad(r, rect(x, seam.y, long, 2.0), 1.0, c);
                quad(r, rect(x, seam.y + seam.height - 2.0, long, 2.0), 1.0, c);
            }
        }
        Look::Hifi => {
            edge(r, 1.0, hex(0x0c0d0e));
            quad(r, rect(b.x + b.width, b.y, 1.0, b.height), 0.0, white(0.1));
        }
        Look::Mochi => puff(r, b, 34.0, hex(0x3d2a50)),
        Look::BigType => {
            quad(r, b, 0.0, bg());
            edge(r, 2.0, line_color());
        }
        Look::Sakura => {
            quad(r, b, 0.0, hex(0x150d26).scale_alpha(0.68));
            edge(r, 1.0, line_color());
        }
        Look::Festival => {
            // A banner hung from a pole, split at the bottom.
            let cloth = rect(b.x, b.y + 14.0, b.width, b.height - 28.0);
            shape(r, cloth, "noren", hex(0x22307c), |w, h| {
                let mut d = format!("M0 0H{w}V{h}");
                for i in (1..4).rev() {
                    let x = w * i as f32 / 4.0;
                    d += &format!("H{:.1}L{x:.1} {:.1}L{:.1} {h}", x + 1.5, h - 34.0, x - 1.5);
                }
                d + "H0Z"
            });
            let (w, h) = (60.0, 30.0);
            let waves = rect(cloth.x, cloth.y, cloth.width, cloth.height - 44.0);
            for y in 0..(waves.height / h) as usize {
                for x in 0..(waves.width / w).ceil() as usize {
                    let at = rect(waves.x + x as f32 * w, waves.y + y as f32 * h, w, h);
                    if at.x + w <= waves.x + waves.width + w * 0.2 {
                        art(r, at, "waves", None, || {
                            doc(
                                60.0,
                                30.0,
                                "<g fill='none' stroke='#5a6bb0' stroke-opacity='.3' stroke-width='1.500'>\
                                 <circle cx='30' cy='30' r='28'/><circle cx='30' cy='30' r='20'/>\
                                 <circle cx='30' cy='30' r='12'/></g>",
                            )
                        });
                    }
                }
            }
            over_all(r, b, |r| {
                quad(
                    r,
                    rect(b.x, b.y + 8.0, b.width + 6.0, 9.0),
                    4.0,
                    down(&[(0.0, hex(0xa5693a)), (1.0, hex(0x5a3318))]),
                );
            });
        }
        _ => {
            quad(r, b, 0.0, bars());
            if now() != Look::Sumi {
                edge(r, 1.0, line_color());
            }
        }
    }
}

// ── Pages' heads ──────────────────────────────────────────────────────

/// What's drawn behind a page's title and tools.
pub(super) fn head(r: &mut iced::Renderer, b: Rectangle) {
    match now() {
        Look::Quest => window(r, b, Color::WHITE),
        Look::Magazine => quad(
            r,
            rect(b.x, b.y + b.height - 1.0, b.width, 1.0),
            0.0,
            line_color(),
        ),
        Look::BigType => quad(
            r,
            rect(b.x - 200.0, b.y + b.height - 2.0, b.width + 400.0, 2.0),
            0.0,
            line_color(),
        ),
        _ => {}
    }
}

/// The room a page's head needs around its title for what's behind it.
pub(super) fn head_padding() -> iced::Padding {
    let under = |bottom| iced::Padding {
        bottom,
        ..iced::Padding::ZERO
    };
    match now() {
        _ if compact() => iced::Padding::ZERO,
        Look::Quest => iced::Padding::from([20.0, 24.0]),
        Look::Magazine => under(18.0),
        Look::BigType => under(20.0),
        _ => iced::Padding::ZERO,
    }
}

/// How a title's letters are lit: drawn again, behind, in these colors,
/// moved this much.
pub(super) fn echoes(heading: bool) -> &'static [(f32, f32, u32)] {
    match (now(), heading) {
        (Look::MangaNight, false) => &[(4.0, 4.0, 0x6666_66ff)],
        (Look::Vhs, false) => &[(-2.0, 0.0, 0xff2d_55d0), (2.0, 0.0, 0x22d3_ffd0)],
        (Look::Quest, _) => &[(3.0, 3.0, 0x0a0c_24ff)],
        _ => &[],
    }
}

/// What draws the light around a neon title.
pub(super) fn halo(r: &mut iced::Renderer, b: Rectangle, heading: bool) {
    if now() == Look::Neon {
        let c = if heading { 0x1fd9f5 } else { 0xff3db4 };
        let around = rect(
            b.x - 50.0,
            b.y - b.height * 0.55,
            b.width + 100.0,
            b.height * 2.1,
        );
        light(r, around, around, hex(c).scale_alpha(0.42));
    }
}

/// A box around a shelf of what's next to watch.
pub(super) fn shelf_box(r: &mut iced::Renderer, b: Rectangle) {
    match now() {
        Look::Hifi => well(r, b, 12.0, hex(0x0f1011)),
        Look::Terminal => Skin::new(NONE, 0.0).line(1.0, line_color()).put(r, b),
        _ => {}
    }
}
