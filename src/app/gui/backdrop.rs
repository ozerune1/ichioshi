//! What's behind the themes' pages: curtains, bricks, a night sky, a desk
//! lamp's light. And the film over VHS's.

use std::f32::consts::PI;

use iced::advanced::svg as vector;
use iced::advanced::widget::{Tree, tree};
use iced::advanced::{Clipboard, Layout, Renderer as _, Shell, Widget, layout, mouse, renderer};
use iced::widget::image::{FilterMethod, Handle};
use iced::{Color, Element, Event, Length, Rectangle, Size};

use super::Message;
use super::look::{Look, beside_sidebar, desk, now};
use super::paint::*;
use super::style::*;

/// The strip along the top of every page that a theme draws in (curtains,
/// lanterns): how high.
pub(super) fn crown() -> f32 {
    match now() {
        Look::Theatre => 58.0,
        Look::Festival => 78.0,
        _ => 0.0,
    }
}

/// Whether the theme has something hanging from the top of its pages.
pub(super) fn hangs() -> bool {
    crown() > 0.0 || now() == Look::Sakura
}

/// The picture behind Glass's panels: softened a little, to be behind
/// things, and a lot, for what's seen through them.
#[derive(Debug, Clone)]
pub(super) struct Lit {
    pub soft: Handle,
    pub frost: Handle,
    /// Their shape: width by height.
    pub ratio: f32,
}

/// `ratio` (width by height) filling `b`, its middle in the middle.
fn cover(b: Rectangle, ratio: f32) -> Rectangle {
    let (w, h) = if b.width / b.height > ratio {
        (b.width, b.width / ratio)
    } else {
        (b.height * ratio, b.height)
    };
    rect(b.x + (b.width - w) / 2.0, b.y + (b.height - h) / 2.0, w, h)
}

/// What's behind the whole window.
pub(super) struct Backdrop {
    pub lit: Option<Lit>,
    /// Whether what moves in it moves.
    pub motion: bool,
}

/// Since when what moves has been moving.
struct Clock(iced::time::Instant);

impl Backdrop {
    fn moves(&self) -> bool {
        self.motion && moves()
    }
}

/// Whether the theme has something that moves.
pub(super) fn moves() -> bool {
    matches!(now(), Look::Aurora | Look::Sakura | Look::Vhs)
}

/// How often what moves is drawn again.
const FRAME: std::time::Duration = std::time::Duration::from_millis(40);

impl Widget<Message, iced::Theme, iced::Renderer> for Backdrop {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Clock>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Clock(iced::time::Instant::now()))
    }

    fn size(&self) -> Size<Length> {
        Size::new(iced::Fill, iced::Fill)
    }

    fn layout(
        &mut self,
        _: &mut Tree,
        _: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        layout::Node::new(limits.max())
    }

    fn update(
        &mut self,
        _: &mut Tree,
        event: &Event,
        _: Layout<'_>,
        _: mouse::Cursor,
        _: &iced::Renderer,
        _: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        _: &Rectangle,
    ) {
        if let Event::Window(iced::window::Event::RedrawRequested(at)) = event
            && self.moves()
        {
            shell.request_redraw_at(*at + FRAME);
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        r: &mut iced::Renderer,
        _: &iced::Theme,
        _: &renderer::Style,
        layout: Layout<'_>,
        _: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let since = tree.state.downcast_ref::<Clock>().0;
        // (Still, it's as it is a while in.)
        let t = if self.moves() {
            40.0 + since.elapsed().as_secs_f32()
        } else {
            40.0
        };
        let b = layout.bounds();
        if let Some(seen) = b.intersection(viewport) {
            backdrop(r, b, seen, self.lit.as_ref(), t);
        }
    }
}

impl From<Backdrop> for Element<'_, Message> {
    fn from(b: Backdrop) -> Self {
        Element::new(b)
    }
}

/// An ellipse's box, `w` by `h` around a point given as parts of `b`.
fn around(b: Rectangle, x: f32, y: f32, w: f32, h: f32) -> Rectangle {
    rect(
        b.x + b.width * x - w / 2.0,
        b.y + b.height * y - h / 2.0,
        w,
        h,
    )
}

fn backdrop(r: &mut iced::Renderer, b: Rectangle, view: Rectangle, lit: Option<&Lit>, t: f32) {
    let d = desk();
    let page_x = if beside_sidebar() {
        b.x + d.sidebar + d.float
    } else {
        b.x
    };
    quad(r, b, 0.0, bg());
    match now() {
        Look::Studio
        | Look::Billboard
        | Look::LightsOut
        | Look::Terminal
        | Look::BigType
        | Look::Magazine
        | Look::Console => {}
        Look::Glass => glass_backdrop(r, b, view, lit),
        Look::Theatre => {
            light(
                r,
                around(b, 0.6, 0.44, b.width * 1.5, b.height * 1.3),
                b,
                hex(0x5a1a26),
            );
            for (x, lean) in [(0.4, 0.24), (0.8, -0.24)] {
                let beam = rect(b.x + b.width * x - 280.0, b.y - 36.0, 560.0, 720.0);
                art(
                    r,
                    beam,
                    &format!("beam{lean}"),
                    Some(hex(0xffe9bd).scale_alpha(0.3)),
                    || {
                        let far = 280.0 + lean * 720.0;
                        doc(
                            560.0,
                            720.0,
                            &format!(
                                "<defs><linearGradient id='g' x1='0' y1='0' x2='0' y2='1'>\
                         <stop offset='0' stop-color='#fff'/>\
                         <stop offset='1' stop-color='#fff' stop-opacity='0'/></linearGradient></defs>\
                         <path fill='url(#g)' d='M264 0H296L{} 720H{}Z'/>",
                                far + 170.0,
                                far - 170.0
                            ),
                        )
                    },
                );
            }
            curtain(r, rect(b.x + b.width - 26.0, b.y, 26.0, b.height));
            if !beside_sidebar() {
                curtain(r, rect(b.x, b.y, 26.0, b.height));
            }
            r.with_layer(view, |r| {
                quad(
                    r,
                    rect(page_x, b.y, b.width, 46.0),
                    0.0,
                    down(&[(0.0, black(0.6)), (1.0, black(0.0))]),
                );
                r.with_layer(view, |r| {
                    for i in 0..((b.x + b.width - page_x) / 150.0).ceil() as usize {
                        art(
                            r,
                            rect(page_x + i as f32 * 150.0, b.y, 150.0, 58.0),
                            "swag",
                            None,
                            || SWAG.into(),
                        );
                    }
                });
            });
        }
        Look::Neon => {
            for tile in tiles(b, 352.0, 192.0) {
                art(r, tile, "bricks", None, bricks);
            }
            r.with_layer(view, |r| {
                light(
                    r,
                    around(b, 0.34, 0.24, b.width * 0.8, b.height * 1.1),
                    b,
                    hex(0xff3db4).scale_alpha(0.3),
                );
                light(
                    r,
                    around(b, 0.8, 0.78, b.width * 0.8, b.height * 1.1),
                    b,
                    hex(0x1fd9f5).scale_alpha(0.24),
                );
            });
        }
        Look::Sumi => {
            let grain = texture("paper", 256, 256, |_, _, x, y| {
                let n =
                    chance((y * 256 + x) as usize, 3) * chance((y / 2 * 256 + x / 3) as usize, 5);
                [1.0, 0.92, 0.8, n * 0.07]
            });
            for tile in tiles(b, 256.0, 256.0) {
                draw(
                    r,
                    grain.clone(),
                    tile,
                    tile,
                    0.0,
                    1.0,
                    FilterMethod::Nearest,
                );
            }
            let at = rect(b.x + b.width - 690.0, b.y - 90.0, 820.0, 820.0);
            art(r, at, "enso", Some(hex(0xefe6d2).scale_alpha(0.1)), || {
                ENSO.into()
            });
        }
        Look::MangaNight => {
            let at = rect(b.x + b.width - 960.0, b.y, 960.0, 600.0);
            art(r, at, "tone", Some(hex(0x5c5c5c)), || {
                doc(
                    960.0,
                    600.0,
                    "<defs><pattern id='p' width='9' height='9' patternUnits='userSpaceOnUse'>\
                 <circle cx='4.5' cy='4.5' r='2.4' fill='#fff'/></pattern>\
                 <linearGradient id='g' x1='1' y1='0' x2='.55' y2='1'><stop offset='0' stop-color='#fff'/>\
                 <stop offset='1' stop-color='#000'/></linearGradient>\
                 <mask id='m'><rect width='960' height='600' fill='url(#g)'/></mask></defs>\
                 <rect width='960' height='600' fill='url(#p)' mask='url(#m)'/>",
                )
            });
        }
        Look::Cockpit => {
            let line = hex(0x16262b);
            for i in 0..(b.width / 44.0) as usize + 1 {
                quad(
                    r,
                    rect(b.x + i as f32 * 44.0, b.y, 1.0, b.height),
                    0.0,
                    line,
                );
            }
            for i in 0..(b.height / 44.0) as usize + 1 {
                quad(r, rect(b.x, b.y + i as f32 * 44.0, b.width, 1.0), 0.0, line);
            }
            quad(
                r,
                b,
                0.0,
                down(&[(0.0, bg().scale_alpha(0.0)), (1.0, bg())]),
            );
        }
        Look::Quest => {
            if let Some(lit) = lit {
                draw(
                    r,
                    lit.frost.clone(),
                    cover(b, lit.ratio),
                    b,
                    0.0,
                    0.16,
                    FilterMethod::Nearest,
                );
            }
        }
        Look::Aurora => {
            quad(
                r,
                b,
                0.0,
                down(&[
                    (0.0, hex(0x050d20)),
                    (0.6, hex(0x0b2342)),
                    (1.0, hex(0x123a55)),
                ]),
            );
            for i in 0..70 {
                let s = 1.0 + chance(i, 3) * 1.6;
                let star = rect(
                    b.x + chance(i, 1) * b.width,
                    b.y + chance(i, 2) * b.height * 0.6,
                    s,
                    s,
                );
                quad(r, star, s, white(0.25 + chance(i, 4) * 0.6));
            }
            let sway = |rate: f32, k: f32| (t * rate + k).sin();
            r.with_layer(view, |r| {
                for (x, y, w, h, c, a, k) in [
                    (0.36, 0.22, 1.1, 0.62, 0x48f0b0, 0.5, 0.0),
                    (0.68, 0.14, 0.9, 0.5, 0x3cdec8, 0.38, 1.7),
                    (0.62, 0.32, 1.0, 0.4, 0x786eff, 0.42, 3.1),
                    (0.3, 0.1, 0.5, 0.9, 0x6cd3ff, 0.16, 4.4),
                ] {
                    let at = around(
                        b,
                        x + 0.05 * sway(0.12, k),
                        y + 0.03 * sway(0.09, k * 2.0),
                        b.width * w,
                        b.height * h * (1.0 + 0.12 * sway(0.15, k * 3.0)),
                    );
                    light(r, at, b, hex(c).scale_alpha(a));
                }
                let hills = rect(b.x, b.y + b.height - 190.0, b.width, 190.0);
                for (i, c) in [(0, 0x0b2233), (1, 0x071824)] {
                    art(
                        r,
                        hills,
                        &format!("hills{i} {}", b.width.round()),
                        Some(hex(c)),
                        || hills_art(b.width.round(), i),
                    );
                }
            });
        }
        Look::Study => {
            for tile in tiles(b, 176.0, 176.0) {
                art(r, tile, "damask", Some(hex(0x213c2c)), || {
                    let mut dots = String::new();
                    for y in 0..16 {
                        for x in 0..8 {
                            let shift = if y % 2 == 0 { 5.5 } else { 16.5 };
                            dots += &format!(
                                "<circle cx='{}' cy='{}' r='3'/>",
                                f64::from(x) * 22.0 + shift,
                                f64::from(y) * 11.0 + 5.5
                            );
                        }
                    }
                    doc(176.0, 176.0, &dots)
                });
            }
            r.with_layer(view, |r| {
                light(
                    r,
                    around(b, 0.62, 0.06, b.width * 0.9, b.height * 1.2),
                    b,
                    hex(0xffce78).scale_alpha(0.26),
                );
            });
        }
        Look::Hifi => {
            quad(
                r,
                b,
                0.0,
                down(&[
                    (0.0, hex(0x37393c)),
                    (0.4, hex(0x26282a)),
                    (1.0, hex(0x1b1c1e)),
                ]),
            );
            // (Brushed: a grain drawn out up and down.)
            let brushed = texture("brushed", 512, 2, |_, _, x, _| {
                let n = chance(x as usize, 1) - 0.5;
                let v = if n > 0.0 { 1.0 } else { 0.0 };
                [v, v, v, n.abs() * 0.07]
            });
            for tile in tiles(b, 512.0, b.height) {
                draw(
                    r,
                    brushed.clone(),
                    tile,
                    tile,
                    0.0,
                    1.0,
                    FilterMethod::Nearest,
                );
            }
        }
        Look::Vhs => {
            light(
                r,
                around(b, 0.6, 0.0, b.width * 1.7, b.height * 1.4),
                b,
                hex(0x24244a),
            );
        }
        Look::Mochi => {
            for (x, y, w, h, c) in [
                (1.0, 0.06, 440.0, 390.0, 0x4a2f63),
                (0.42, 1.04, 320.0, 300.0, 0x50325f),
                (0.72, 0.52, 190.0, 180.0, 0x38264a),
            ] {
                let blob = around(b, x, y, w, h);
                quad(r, blob, h.min(w) / 2.0, hex(c));
            }
        }
        Look::Sakura => sakura_backdrop(r, b, view, t),
        Look::Festival => {
            quad(
                r,
                b,
                0.0,
                down(&[
                    (0.0, hex(0x1a1a3a)),
                    (0.6, hex(0x13173a)),
                    (1.0, hex(0x0c1024)),
                ]),
            );
            light(
                r,
                around(b, 0.6, 0.0, b.width * 1.4, b.height * 1.1),
                b,
                hex(0x5a2a48),
            );
            r.with_layer(view, |r| {
                let n = ((b.x + b.width - page_x) / 124.0).ceil() as usize;
                for i in 0..n {
                    let at = rect(page_x + i as f32 * 124.0, b.y - 12.0, 124.0, 104.0);
                    light(
                        r,
                        around(at, 0.5, 0.52, 116.0, 116.0),
                        b,
                        hex(0xff9a3c).scale_alpha(0.4),
                    );
                    art(r, at, "lantern", None, || LANTERN.into());
                }
            });
        }
    }
}

fn glass_backdrop(r: &mut iced::Renderer, b: Rectangle, view: Rectangle, lit: Option<&Lit>) {
    match lit {
        Some(lit) => draw(
            r,
            lit.soft.clone(),
            cover(b, lit.ratio),
            b,
            0.0,
            1.0,
            FilterMethod::Linear,
        ),
        // (Nothing to be lit by yet: a sky of its own.)
        None => {
            quad(
                r,
                b,
                0.0,
                down(&[(0.0, hex(0x1b2340)), (1.0, hex(0x0f141f))]),
            );
            for (x, y, c) in [
                (0.25, 0.2, 0x5b6cff),
                (0.75, 0.35, 0xb04bd8),
                (0.55, 0.9, 0x1fa8a0),
            ] {
                light(
                    r,
                    around(b, x, y, b.width * 0.9, b.height * 1.1),
                    b,
                    hex(c).scale_alpha(0.5),
                );
            }
        }
    }
    r.with_layer(view, |r| {
        quad(
            r,
            b,
            0.0,
            linear(
                PI * 0.7,
                &[
                    (0.0, hex(0x080c16).scale_alpha(0.52)),
                    (1.0, hex(0x080c16).scale_alpha(0.7)),
                ],
            ),
        );
    });
}

/// Glass: what's behind the window, blurred, seen through `b`; its edges
/// catch the light.
pub(super) fn frosted(
    r: &mut iced::Renderer,
    b: Rectangle,
    window: Rectangle,
    radius: f32,
    lit: Option<&Lit>,
) {
    if let Some(lit) = lit {
        draw(
            r,
            lit.frost.clone(),
            cover(window, lit.ratio),
            b,
            radius,
            1.0,
            FilterMethod::Linear,
        );
    }
    over_all(r, b, |r| {
        quad(r, b, radius, hex(0x0a0f1a).scale_alpha(0.34));
        pane(r, b, radius);
    });
}

/// A pane of glass over whatever's there.
pub(super) fn pane(r: &mut iced::Renderer, b: Rectangle, radius: f32) {
    let radius = radius.min(b.height / 2.0);
    shaded(
        r,
        b,
        radius,
        linear(
            PI * 0.78,
            &[(0.0, white(0.22)), (0.45, white(0.07)), (1.0, white(0.12))],
        ),
        1.0,
        white(0.2),
        drop_shadow(14.0, 30.0, 0.26),
    );
    lit_edge(r, b, radius);
}

/// The light along a pane's top edge, gone by its corners.
pub(super) fn lit_edge(r: &mut iced::Renderer, b: Rectangle, radius: f32) {
    let edge = rect(b.x + radius, b.y, b.width - 2.0 * radius, 1.0);
    let ends = (20.0 / edge.width.max(1.0)).min(0.5);
    quad(
        r,
        edge,
        0.0,
        across(&[
            (0.0, white(0.1)),
            (ends, white(0.5)),
            (1.0 - ends, white(0.5)),
            (1.0, white(0.1)),
        ]),
    );
}

/// A theatre's curtain: folds side by side.
pub(super) fn curtain(r: &mut iced::Renderer, b: Rectangle) {
    let fold = 38.0;
    for i in 0..(b.width / fold).ceil() as usize {
        let x = b.x + i as f32 * fold;
        let w = fold.min(b.x + b.width - x);
        quad(
            r,
            rect(x, b.y, w, b.height),
            0.0,
            across(&[
                (0.0, hex(0x3d060d)),
                (0.24, hex(0x7d1420)),
                (0.45, hex(0xa92533)),
                (0.71, hex(0x6b0f1a)),
                (1.0, hex(0x3d060d)),
            ]),
        );
    }
}

fn bricks() -> String {
    let mut out = String::from("<rect width='352' height='192' fill='#070410'/>");
    for row in 0..8 {
        for col in 0..9 {
            // (The one cut in two at the tile's edge is one brick.)
            let x = col * 44 - if row % 2 == 0 { 0 } else { 22 };
            let shade = ["#191029", "#1c122e", "#170e26"][((row * 7 + col % 8) % 3) as usize];
            out += &format!(
                "<rect x='{}' y='{}' width='41' height='21' fill='{shade}'/>",
                f64::from(x) + 1.5,
                f64::from(row * 24) + 1.5
            );
        }
    }
    doc(352.0, 192.0, &out)
}

fn hills_art(w: f32, i: usize) -> String {
    let path = if i == 0 {
        "M0 190V114L160 48l120 66L470 19l190 95 130-57 170 76L1090 57l110 67v66z"
    } else {
        "M0 190v-48q300-48 620-10t580-10v68z"
    };
    doc(
        w,
        190.0,
        &format!("<path transform='scale({} 1)' d='{path}'/>", w / 1200.0),
    )
}

fn sakura_backdrop(r: &mut iced::Renderer, b: Rectangle, view: Rectangle, t: f32) {
    quad(
        r,
        b,
        0.0,
        down(&[
            (0.0, hex(0x150e28)),
            (0.55, hex(0x2e1c46)),
            (1.0, hex(0x5a3156)),
        ]),
    );
    // (The moon and the bough over the pages' titles' line, not down in the
    // line under it: words there can be as long as the page.)
    let moon = rect(b.x + b.width - 612.0, b.y - 26.0, 110.0, 110.0);
    shaded(
        r,
        moon,
        55.0,
        linear(PI * 0.75, &[(0.0, hex(0xfff9ec)), (1.0, hex(0xf3d7d0))]),
        0.0,
        Color::TRANSPARENT,
        glow(hex(0xffdce1).scale_alpha(0.4), 90.0),
    );
    r.with_layer(view, |r| {
        let at = rect(b.x + b.width - 770.0, b.y - 46.0, 364.0, 182.0);
        art(r, at, "bough", None, bough);
        for i in 0..18 {
            let speed = 0.05 + chance(i, 3) * 0.04;
            let down = (chance(i, 2) + t * speed) % 1.0;
            let x = chance(i, 1) * 1.15 - down * 0.3 + 0.012 * (t * 0.9 + i as f32).sin();
            let s = 9.0 + chance(i, 4) * 8.0;
            let at = around(b, x, down * 1.1 - 0.05, s, s);
            petal(r, at, t * (0.4 + chance(i, 5)) + i as f32);
        }
        // (Dimmed where pages are read.)
        quad(
            r,
            rect(b.x + b.width * 0.4, b.y, b.width * 0.6, b.height),
            0.0,
            across(&[
                (0.0, hex(0x1d1330).scale_alpha(0.0)),
                (1.0, hex(0x1d1330).scale_alpha(0.3)),
            ]),
        );
    });
}

fn petal(r: &mut iced::Renderer, b: Rectangle, turn: f32) {
    use iced::advanced::svg::Renderer as _;
    let handle = ART.with_borrow_mut(|kept| {
        kept.entry("petal".into())
            .or_insert_with(|| {
                vector::Handle::from_memory(
                    doc(
                        20.0,
                        20.0,
                        "<path d='M10 1C17 4 18 13 10 19 2 13 3 4 10 1Z' fill='#ffb7d2'/>",
                    )
                    .into_bytes(),
                )
            })
            .clone()
    });
    let svg = vector::Svg::new(handle).rotation(turn).opacity(0.85_f32);
    r.draw_svg(svg, b, b.expand(6.0));
}

fn bough() -> String {
    let mut out = String::from(
        "<g fill='none' stroke='#1a0d1f' stroke-linecap='round'>\
         <path d='M530 10C420 40 330 60 210 130' stroke-width='13'/>\
         <path d='M400 48C360 100 330 130 300 190M300 82C260 70 210 60 150 74' stroke-width='7'/></g>",
    );
    for i in 0..46 {
        let x = 130.0 + chance(i, 5) * 380.0;
        let y = 20.0 + chance(i, 6) * 170.0 * (1.0 - (x - 130.0) / 900.0);
        let size = 0.7 + chance(i, 8) * 0.7;
        let c = ["#ffb7d2", "#ff9cc0", "#ffd3e3"][i % 3];
        out += &format!(
            "<g transform='translate({x:.0} {y:.0}) rotate({:.0}) scale({size:.2})' fill='{c}'>",
            chance(i, 7) * 72.0
        );
        for a in [0, 72, 144, 216, 288] {
            out += &format!("<ellipse cy='-7' rx='5' ry='7.5' transform='rotate({a})'/>");
        }
        out += "<circle r='2.5' fill='#e0457f'/></g>";
    }
    doc(520.0, 260.0, &out)
}

/// A film over everything (VHS's scan lines); it takes no clicks.
pub(super) struct Film {
    pub motion: bool,
}

impl Widget<Message, iced::Theme, iced::Renderer> for Film {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Clock>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Clock(iced::time::Instant::now()))
    }

    fn size(&self) -> Size<Length> {
        Size::new(iced::Fill, iced::Fill)
    }

    fn layout(
        &mut self,
        _: &mut Tree,
        _: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        layout::Node::new(limits.max())
    }

    fn draw(
        &self,
        tree: &Tree,
        r: &mut iced::Renderer,
        _: &iced::Theme,
        _: &renderer::Style,
        layout: Layout<'_>,
        _: mouse::Cursor,
        _: &Rectangle,
    ) {
        let b = layout.bounds();
        for i in 0..(b.height / 3.0) as usize {
            quad(
                r,
                rect(b.x, b.y + i as f32 * 3.0, b.width, 1.0),
                0.0,
                black(0.16),
            );
        }
        if self.motion {
            let t = tree.state.downcast_ref::<Clock>().0.elapsed().as_secs_f32();
            let y = b.y + b.height * ((t / 9.0) % 1.2 - 0.1);
            quad(
                r,
                rect(b.x, y, b.width, 60.0),
                0.0,
                down(&[(0.0, white(0.0)), (0.5, white(0.045)), (1.0, white(0.0))]),
            );
        }
    }
}

impl From<Film> for Element<'_, Message> {
    fn from(f: Film) -> Self {
        Element::new(f)
    }
}

const SWAG: &str = "<svg xmlns='http://www.w3.org/2000/svg' width='150' height='58' viewBox='0 0 150 58'>\
<defs><linearGradient id='g' x1='0' y1='0' x2='0' y2='1'><stop offset='0' stop-color='#4d0710'/>\
<stop offset='.7' stop-color='#a81c2a'/><stop offset='1' stop-color='#6d0f19'/></linearGradient></defs>\
<path d='M0 0h150v12Q75 72 0 12z' fill='url(#g)'/>\
<path d='M12 0Q40 40 75 42M138 0Q110 40 75 42M34 0Q52 30 75 32M116 0Q98 30 75 32' stroke='#3c050c' stroke-width='3' fill='none' opacity='.6'/>\
<path d='M0 12Q75 72 150 12' stroke='#e4b866' stroke-width='4' fill='none'/>\
<path d='M0 0h9v30l-4.500 9L0 30zM150 0h-9v30l4.500 9 4.500-9z' fill='#c9973f'/></svg>";

const ENSO: &str = "<svg xmlns='http://www.w3.org/2000/svg' width='600' height='600' viewBox='0 0 600 600'>\
<g fill='none' stroke='#fff' stroke-linecap='round'>\
<path d='M392 92C250 20 80 120 74 296s150 262 290 220 190-190 128-316' stroke-width='44' opacity='.7'/>\
<path d='M400 78C246 4 62 112 58 300s160 280 306 232 206-200 142-330' stroke-width='7'/>\
<path d='M380 110C260 40 98 134 92 296s136 238 266 202' stroke-width='5'/></g></svg>";

const LANTERN: &str = "<svg xmlns='http://www.w3.org/2000/svg' width='124' height='104' viewBox='0 0 124 104'>\
<defs><radialGradient id='g'><stop offset='0' stop-color='#fff0b8'/><stop offset='.55' stop-color='#ff9a3c'/>\
<stop offset='1' stop-color='#d8401f'/></radialGradient></defs>\
<path d='M0 8Q62 34 124 8' stroke='#0a0d1c' stroke-width='3' fill='none'/>\
<rect x='50' y='21' width='24' height='7' rx='2' fill='#15101a'/>\
<ellipse cx='62' cy='52' rx='25' ry='26' fill='url(#g)'/>\
<path d='M41 38q21 5 42 0M37 47q25 6 50 0M37 57q25 6 50 0M41 66q21 5 42 0' stroke='#a52c14' stroke-width='1.500' fill='none' opacity='.7'/>\
<rect x='50' y='76' width='24' height='7' rx='2' fill='#15101a'/>\
<path d='M62 83v8' stroke='#d8401f' stroke-width='3'/></svg>";
