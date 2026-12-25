//! What the themes draw that iced's widgets can't by themselves: a page's
//! background, the sidebar's panel, frames around posters, shapes behind
//! buttons. All of it is drawn with quads, small textures and vector art
//! made here, so a theme costs nothing until it's picked.

use std::cell::RefCell;
use std::collections::HashMap;
use std::f32::consts::{FRAC_PI_2, PI};

use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{
    Clipboard, Layout, Renderer as _, Shell, Widget, image as raster, layout, mouse, overlay,
    renderer, svg as vector,
};
use iced::border::Radius;
use iced::widget::image::{FilterMethod, Handle};
use iced::{
    Background, Border, Color, Element, Event, Length, Point, Rectangle, Shadow, Size, Vector,
    gradient,
};

use super::Message;
use super::look::{Look, color, desk, now};

// ── Dressed ───────────────────────────────────────────────────────────

/// Draws in a rectangle; whether the pointer's over it.
type Paint<'a> = Box<dyn Fn(&mut iced::Renderer, Rectangle, bool) + 'a>;

/// `content` with something drawn under it, over it, or both. It's laid
/// out, clicked and focused exactly as it would be by itself.
pub(super) struct Dressed<'a> {
    content: Element<'a, Message>,
    under: Option<Paint<'a>>,
    over: Option<Paint<'a>>,
    layered: bool,
}

pub(super) fn dressed<'a>(content: impl Into<Element<'a, Message>>) -> Dressed<'a> {
    Dressed {
        content: content.into(),
        under: None,
        over: None,
        layered: false,
    }
}

impl<'a> Dressed<'a> {
    pub(super) fn under(
        mut self,
        paint: impl Fn(&mut iced::Renderer, Rectangle, bool) + 'a,
    ) -> Self {
        self.under = Some(Box::new(paint));
        self
    }

    /// What's under is drawn before any of `content`: needed when `content`
    /// has more than text and icons (within a layer, iced draws all boxes,
    /// then all pictures, then all text, whatever order they came in).
    pub(super) fn layered(mut self) -> Self {
        self.layered = true;
        self
    }

    pub(super) fn over(
        mut self,
        paint: impl Fn(&mut iced::Renderer, Rectangle, bool) + 'a,
    ) -> Self {
        self.over = Some(Box::new(paint));
        self
    }
}

/// Is the pointer over it (as last drawn)?
#[derive(Default)]
struct Hovered(bool);

impl Widget<Message, iced::Theme, iced::Renderer> for Dressed<'_> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Hovered>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Hovered::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        self.content
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
        if matches!(event, Event::Mouse(_)) {
            let hovered = tree.state.downcast_mut::<Hovered>();
            let over = cursor.is_over(layout.bounds());
            if hovered.0 != over {
                hovered.0 = over;
                shell.request_redraw();
            }
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        // (Off the screen, but for a glow around it.)
        if !viewport.intersects(&bounds.expand(60.0)) {
            return;
        }
        let hovered = tree.state.downcast_ref::<Hovered>().0;
        let before = SEEN.replace(*viewport);
        let content = &self.content;
        let draw = |renderer: &mut iced::Renderer| {
            content.as_widget().draw(
                &tree.children[0],
                renderer,
                theme,
                style,
                layout,
                cursor,
                viewport,
            );
        };
        if let Some(under) = &self.under {
            under(renderer, bounds, hovered);
        }
        if self.layered {
            renderer.with_layer(*viewport, draw);
        } else {
            draw(renderer);
        }
        if let Some(over) = &self.over {
            renderer.with_layer(*viewport, |r| over(r, bounds, hovered));
        }
        SEEN.set(before);
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, iced::Theme, iced::Renderer>> {
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

impl<'a> From<Dressed<'a>> for Element<'a, Message> {
    fn from(d: Dressed<'a>) -> Self {
        Element::new(d)
    }
}

// ── Drawing ───────────────────────────────────────────────────────────

pub(super) fn hex(c: u32) -> Color {
    color((c << 8) | 0xff)
}

pub(super) fn white(a: f32) -> Color {
    Color::WHITE.scale_alpha(a)
}

pub(super) fn black(a: f32) -> Color {
    Color::BLACK.scale_alpha(a)
}

pub(super) fn rect(x: f32, y: f32, width: f32, height: f32) -> Rectangle {
    Rectangle {
        x,
        y,
        width,
        height,
    }
}

/// `b` less this much on each side.
pub(super) fn inset(b: Rectangle, by: f32) -> Rectangle {
    rect(
        b.x + by,
        b.y + by,
        (b.width - 2.0 * by).max(0.0),
        (b.height - 2.0 * by).max(0.0),
    )
}

/// Top to bottom.
pub(super) fn down(stops: &[(f32, Color)]) -> Background {
    linear(PI, stops)
}

/// Left to right.
pub(super) fn across(stops: &[(f32, Color)]) -> Background {
    linear(FRAC_PI_2, stops)
}

pub(super) fn linear(angle: f32, stops: &[(f32, Color)]) -> Background {
    let g = stops
        .iter()
        .fold(gradient::Linear::new(angle), |g, (at, c)| {
            g.add_stop(*at, *c)
        });
    Background::Gradient(g.into())
}

pub(super) fn quad(
    r: &mut iced::Renderer,
    bounds: Rectangle,
    radius: impl Into<Radius>,
    background: impl Into<Background>,
) {
    edged(r, bounds, radius, background, 0.0, Color::TRANSPARENT);
}

/// A quad with a line around it, drawn inside its edge.
pub(super) fn edged(
    r: &mut iced::Renderer,
    bounds: Rectangle,
    radius: impl Into<Radius>,
    background: impl Into<Background>,
    width: f32,
    line: Color,
) {
    shaded(
        r,
        bounds,
        radius,
        background,
        width,
        line,
        Shadow::default(),
    );
}

pub(super) fn shaded(
    r: &mut iced::Renderer,
    bounds: Rectangle,
    radius: impl Into<Radius>,
    background: impl Into<Background>,
    width: f32,
    line: Color,
    shadow: Shadow,
) {
    if bounds.width <= 0.0 || bounds.height <= 0.0 {
        return;
    }
    let (radius, background) = (radius.into(), background.into());
    let mut put = |background: Background, line, width, shadow| {
        r.fill_quad(
            renderer::Quad {
                bounds,
                border: Border {
                    color: line,
                    width,
                    radius,
                },
                shadow,
                snap: true,
            },
            background,
        );
    };
    // (Iced draws no shadow for a gradient.)
    if shadow.color.a > 0.0 && matches!(background, Background::Gradient(_)) {
        let none = Background::Color(Color::TRANSPARENT);
        put(none, Color::TRANSPARENT, 0.0, shadow);
        put(background, line, width, Shadow::default());
    } else {
        put(background, line, width, shadow);
    }
}

pub(super) fn drop_shadow(y: f32, blur: f32, a: f32) -> Shadow {
    Shadow {
        color: black(a),
        offset: Vector::new(0.0, y),
        blur_radius: blur,
    }
}

pub(super) fn glow(c: Color, blur: f32) -> Shadow {
    Shadow {
        color: c,
        offset: Vector::ZERO,
        blur_radius: blur,
    }
}

thread_local! {
    /// What's in sight of what's being drawn (iced's layers don't keep to
    /// the ones they're in: a card scrolled half out of a shelf would be
    /// drawn past its end).
    static SEEN: std::cell::Cell<Rectangle> = const {
        std::cell::Cell::new(Rectangle {
            x: -1e6,
            y: -1e6,
            width: 2e6,
            height: 2e6,
        })
    };
}

/// Draws over all that's been drawn so far in and around `b`.
pub(super) fn over_all(
    r: &mut iced::Renderer,
    b: Rectangle,
    paint: impl FnOnce(&mut iced::Renderer),
) {
    if let Some(seen) = b.expand(70.0).intersection(&SEEN.get()) {
        r.with_layer(seen, paint);
    }
}

thread_local! {
    pub(super) static ART: RefCell<HashMap<String, vector::Handle>> = RefCell::default();
    static TEXTURES: RefCell<HashMap<String, Handle>> = RefCell::default();
}

/// How many made pictures are kept (a window resized makes new ones as it
/// goes).
const KEPT: usize = 400;

/// Vector art, made once per `key`; painted all in one colour if `tint`.
pub(super) fn art(
    r: &mut iced::Renderer,
    bounds: Rectangle,
    key: &str,
    tint: Option<Color>,
    make: impl FnOnce() -> String,
) {
    use iced::advanced::svg::Renderer as _;
    if bounds.width < 1.0 || bounds.height < 1.0 {
        return;
    }
    let handle = ART.with_borrow_mut(|kept| {
        if let Some(h) = kept.get(key) {
            return h.clone();
        }
        if kept.len() > KEPT {
            kept.clear();
        }
        let h = vector::Handle::from_memory(make().into_bytes());
        kept.insert(key.to_owned(), h.clone());
        h
    });
    let mut svg = vector::Svg::new(handle);
    if let Some(c) = tint {
        svg = svg.color(Color { a: 1.0, ..c }).opacity(c.a);
    }
    r.draw_svg(svg, bounds, bounds);
}

/// An SVG document `w` by `h` with `inside` in it.
pub(super) fn doc(w: f32, h: f32, inside: &str) -> String {
    format!(
        "<svg xmlns='http://www.w3.org/2000/svg' width='{w}' height='{h}' viewBox='0 0 {w} {h}'>\
         {inside}</svg>"
    )
}

/// A shape of whole pixels `(w, h)`, in one colour: `path` for its size.
pub(super) fn shape(
    r: &mut iced::Renderer,
    b: Rectangle,
    name: &str,
    c: Color,
    path: impl FnOnce(f32, f32) -> String,
) {
    let b = rect(b.x.round(), b.y.round(), b.width.round(), b.height.round());
    let (w, h) = (b.width, b.height);
    art(r, b, &format!("{name} {w} {h}"), Some(c), || {
        doc(w, h, &format!("<path d='{}'/>", path(w, h)))
    });
}

/// A rectangle with its top left and bottom right corners cut off.
pub(super) fn cut(r: &mut iced::Renderer, b: Rectangle, by: f32, c: Color) {
    shape(r, b, &format!("cut{by}"), c, |w, h| {
        format!(
            "M{by} 0H{w}V{}L{} {h}H0V{by}Z",
            (h - by).max(0.0),
            (w - by).max(0.0)
        )
    });
}

/// The line around [`cut`].
pub(super) fn cut_line(r: &mut iced::Renderer, b: Rectangle, by: f32, width: f32, c: Color) {
    let b = rect(b.x.round(), b.y.round(), b.width.round(), b.height.round());
    let (w, h, i) = (b.width, b.height, width / 2.0);
    art(
        r,
        b,
        &format!("cutline{by} {width} {w} {h}"),
        Some(c),
        || {
            doc(
                w,
                h,
                &format!(
                    "<path fill='none' stroke='#fff' stroke-width='{width}' \
                     d='M{} {i}H{}V{}L{} {}H{i}V{}Z'/>",
                    by + i,
                    w - i,
                    h - by - i,
                    w - by - i,
                    h - i,
                    by + i,
                ),
            )
        },
    );
}

/// A picture made here once per `key`: its size, and each pixel (red,
/// green, blue, how solid; 0 to 1) from where it is (0 to 1, both ways).
pub(super) fn texture(
    key: &str,
    w: u32,
    h: u32,
    pixel: impl Fn(f32, f32, u32, u32) -> [f32; 4],
) -> Handle {
    TEXTURES.with_borrow_mut(|kept| {
        if let Some(h) = kept.get(key) {
            return h.clone();
        }
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                let at = |n: u32, of: u32| (n as f32 + 0.5) / of as f32;
                out.extend(
                    pixel(at(x, w), at(y, h), x, y).map(|v| (v.clamp(0.0, 1.0) * 255.0) as u8),
                );
            }
        }
        let handle = Handle::from_rgba(w, h, out);
        kept.insert(key.to_owned(), handle.clone());
        handle
    })
}

pub(super) fn draw(
    r: &mut iced::Renderer,
    handle: Handle,
    at: Rectangle,
    clip: Rectangle,
    radius: impl Into<Radius>,
    opacity: f32,
    filter: FilterMethod,
) {
    use iced::advanced::image::Renderer as _;
    r.draw_image(
        raster::Image {
            handle,
            filter_method: filter,
            rotation: iced::Radians(0.0),
            border_radius: radius.into(),
            opacity,
            snap: true,
        },
        at,
        clip,
    );
}

/// A soft light of one colour, filling an ellipse in `b`.
pub(super) fn light(r: &mut iced::Renderer, b: Rectangle, clip: Rectangle, c: Color) {
    let [red, green, blue, _] = c.into_rgba8();
    let handle = texture(
        &format!("light {red} {green} {blue}"),
        128,
        128,
        |x, y, _, _| {
            let d = ((x - 0.5).hypot(y - 0.5) * 2.0).min(1.0);
            let a = (1.0 - d) * (1.0 - d) * (1.0 + 2.0 * d);
            [c.r, c.g, c.b, a]
        },
    );
    if let Some(clip) = clip.intersection(&b) {
        draw(r, handle, b, clip, 0.0, c.a, FilterMethod::Linear);
    }
}

/// The same, over and over, across `b` (each `w` by `h`).
pub(super) fn tiles(b: Rectangle, w: f32, h: f32) -> impl Iterator<Item = Rectangle> {
    let across = (b.width / w).ceil() as usize;
    let rows = (b.height / h).ceil() as usize;
    (0..rows).flat_map(move |y| {
        (0..across).map(move |x| rect(b.x + x as f32 * w, b.y + y as f32 * h, w, h))
    })
}

/// Numbers that look random and are always the same (0 to 1).
pub(super) fn chance(i: usize, k: usize) -> f32 {
    let v = (i as f32 * 127.1 + k as f32 * 311.7).sin() * 43758.547;
    v - v.floor()
}

// ── Progress ──────────────────────────────────────────────────────────

/// How far something is (0 to 1), the theme's way.
pub(super) fn meter(r: &mut iced::Renderer, b: Rectangle, value: f32, c: Color) {
    let value = value.clamp(0.0, 1.0);
    let done = rect(b.x, b.y, b.width * value, b.height);
    // Blocks: this wide, this far apart.
    let blocks = |r: &mut iced::Renderer, on: f32, off: f32, empty: Color| {
        let n = ((b.width + off) / (on + off)).floor() as usize;
        let lit = (n as f32 * value).round() as usize;
        for i in 0..n {
            quad(
                r,
                rect(b.x + i as f32 * (on + off), b.y, on, b.height),
                0.0,
                if i < lit { c } else { empty },
            );
        }
    };
    match now() {
        Look::Terminal => blocks(r, 6.0, 2.0, hex(0x3a3f4a)),
        Look::Cockpit => blocks(r, 7.0, 3.0, hex(0x29424a)),
        Look::Hifi => blocks(r, 5.0, 2.0, hex(0x3a2a12)),
        Look::Quest if b.height >= 6.0 => {
            edged(r, b, 0.0, hex(0x0a0c24), 2.0, Color::WHITE);
            let done = rect(
                b.x + 2.0,
                b.y + 2.0,
                (b.width - 4.0) * value,
                b.height - 4.0,
            );
            quad(
                r,
                done,
                0.0,
                down(&[(0.0, white(0.6)), (0.35, c), (1.0, c)]),
            );
        }
        Look::Neon => {
            quad(r, b, ROUND_END, white(0.16));
            shaded(
                r,
                done,
                ROUND_END,
                c,
                0.0,
                Color::TRANSPARENT,
                glow(c.scale_alpha(0.8), 8.0),
            );
        }
        Look::Mochi => {
            quad(r, b, ROUND_END, hex(0x1c1027).scale_alpha(0.75));
            quad(
                r,
                done,
                ROUND_END,
                down(&[(0.0, white(0.7)), (0.4, c), (1.0, c)]),
            );
        }
        l => {
            let end = if matches!(
                l,
                Look::MangaNight
                    | Look::BigType
                    | Look::LightsOut
                    | Look::Sumi
                    | Look::Magazine
                    | Look::Vhs
            ) {
                0.0
            } else {
                ROUND_END
            };
            quad(r, b, end, white(0.2));
            quad(r, done, end, c);
        }
    }
}

const ROUND_END: f32 = 999.0;

/// A meter as an element, `girth` high.
pub(super) fn meter_bar<'a>(value: f32, c: Color, girth: f32) -> Element<'a, Message> {
    // (The themes with drawn meters need a little height for them.)
    let girth = match now() {
        Look::Quest => girth.max(9.0),
        Look::Terminal | Look::Hifi => girth.max(8.0),
        Look::Cockpit | Look::Mochi => girth.max(6.0),
        Look::LightsOut => girth.min(2.0),
        _ => girth,
    };
    dressed(
        iced::widget::space()
            .width(iced::Fill)
            .height(Length::Fixed(girth)),
    )
    .under(move |r, b, _| meter(r, b, value, c))
    .into()
}

/// A line of text, as `iced::widget::text` would put it in `b`, moved by
/// `by`: for shadows behind a title.
pub(super) fn write(
    r: &mut iced::Renderer,
    s: &str,
    b: Rectangle,
    by: (f32, f32),
    size: f32,
    font: iced::Font,
    c: Color,
) {
    use iced::advanced::text::{self, Renderer as _};
    r.fill_text(
        iced::advanced::Text {
            content: s.to_owned(),
            bounds: Size::new(b.width + 1.0, b.height + 1.0),
            size: size.into(),
            line_height: text::LineHeight::Relative(desk().leading),
            font,
            align_x: text::Alignment::Default,
            align_y: iced::alignment::Vertical::Top,
            shaping: text::Shaping::Advanced,
            wrapping: text::Wrapping::Word,
        },
        Point::new(b.x + by.0, b.y + by.1),
        c,
        b.expand(12.0),
    );
}
