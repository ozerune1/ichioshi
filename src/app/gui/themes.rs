//! Picking a theme: a dialog of them, each shown as the app itself, small,
//! with your own library in it. Clicking one changes the app at once.

use iced::advanced::widget::{Tree, tree};
use iced::advanced::{Layout, Renderer as _, Widget, layout, mouse, renderer};
use iced::widget::{Column, Row, column, container, row, space, stack};
use iced::{Alignment, Element, Fill, Length, Rectangle, Size, Transformation};

use super::look::{self, Look};
use super::style::*;
use super::tiles::{self, Next, Poster};
use super::{Gui, Message, act, backdrop, edit, nav};
use crate::app::Action;

/// The window a theme's shown in, before it's made small.
const WINDOW: Size = Size::new(1240.0, 780.0);

/// What's in it, when your library is empty.
const MADE_UP: [&str; 6] = [
    "Lamp Street",
    "Night Tide",
    "The Paper Garden",
    "Copper Sky",
    "Seven Lanterns",
    "Hollow Harbor",
];

/// The whole app, drawn small: `content` as it'd be in [`WINDOW`], in
/// `look`. Only to look at: nothing in it can be clicked, or found by a
/// controller.
struct Miniature<'a> {
    content: Element<'a, Message>,
    look: Look,
    theme: iced::Theme,
    width: f32,
}

impl Miniature<'_> {
    fn scale(&self) -> f32 {
        self.width / WINDOW.width
    }
}

/// Does `f` as if the app were in `look`, its window [`WINDOW`].
fn in_window<T>(look: Look, f: impl FnOnce() -> T) -> T {
    let before = (
        look::now(),
        look::beside_sidebar(),
        window_width(),
        window_height(),
    );
    look::set(look);
    look::set_beside_sidebar(true);
    look::set_miniature(true);
    set_width(WINDOW.width);
    set_height(WINDOW.height);
    let made = f();
    look::set(before.0);
    look::set_beside_sidebar(before.1);
    look::set_miniature(false);
    set_width(before.2);
    set_height(before.3);
    made
}

impl Widget<Message, iced::Theme, iced::Renderer> for Miniature<'_> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::stateless()
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Shrink, Length::Shrink)
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        _: &layout::Limits,
    ) -> layout::Node {
        let limits = layout::Limits::new(Size::ZERO, WINDOW);
        let content = in_window(self.look, || {
            self.content
                .as_widget_mut()
                .layout(&mut tree.children[0], renderer, &limits)
        });
        let k = self.scale();
        layout::Node::with_children(
            Size::new(self.width, (WINDOW.height * k).round()),
            vec![content],
        )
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
        let b = layout.bounds();
        let Some(seen) = b.intersection(viewport) else {
            return;
        };
        let content = layout.children().next().expect("it's laid out with one");
        // Made small towards its top left corner.
        let k = self.scale();
        let (x, y) = (b.x * (1.0 - k), b.y * (1.0 - k));
        let small = Transformation::translate(x, y) * Transformation::scale(k);
        let within = Rectangle {
            x: (seen.x - x) / k,
            y: (seen.y - y) / k,
            width: seen.width / k,
            height: seen.height / k,
        };
        let style = renderer::Style {
            text_color: look::color(self.look.colors().text),
        };
        r.with_layer(seen, |r| {
            r.with_transformation(small, |r| {
                in_window(self.look, || {
                    self.content.as_widget().draw(
                        &tree.children[0],
                        r,
                        &self.theme,
                        &style,
                        content,
                        mouse::Cursor::Unavailable,
                        &within,
                    );
                });
            });
        });
    }
}

impl Gui {
    /// `look`'s library page, `width` wide.
    fn miniature(&self, look: Look, width: f32) -> Element<'_, Message> {
        let content = in_window(look, || {
            let page = container(self.sample_page())
                .width(Fill)
                .height(Fill)
                .padding(iced::Padding::ZERO.top(backdrop::crown()));
            if studio() {
                return container(row![self.sidebar(), page])
                    .width(Fill)
                    .height(Fill)
                    .style(|_| fill(bg()))
                    .into();
            }
            let behind = backdrop::Backdrop {
                lit: self.lit(),
                motion: false,
            };
            let mut all = stack![behind, row![self.sidebar(), page]];
            if look == Look::Vhs {
                all = all.push(backdrop::Film { motion: false });
            }
            Element::from(all)
        });
        Element::new(Miniature {
            content,
            look,
            theme: look::iced_theme(look),
            width,
        })
    }

    /// A library page with a few of your own series on it (or made-up ones).
    fn sample_page(&self) -> Element<'_, Message> {
        let nothing = || edit(|_| {});
        let own: Vec<&crate::library::Series> = (self.app.library.series.iter())
            .filter(|s| !s.is_adult() && (s.cover.is_some() || s.details.is_some()))
            .take(8)
            .collect();
        let states = ["Watching", "Completed", "Plan to watch"];
        let mut posters = Vec::new();
        let mut next = Vec::new();
        let sample = |title, art: [Option<iced::widget::image::Handle>; 2], n: usize| {
            let [tall, wide] = art;
            let poster = Poster {
                art: tall.clone(),
                title,
                native: None,
                tags: vec![(states[n % 3].to_owned(), [blue(), green(), gold()][n % 3])],
                marks: Vec::new(),
                progress: [0.6, 1.0, 0.0][n % 3],
                lines: vec![("12 episodes".to_owned(), muted())],
                under: None,
                open: nothing(),
            };
            let next = Next {
                title,
                line: format!("Resume episode {} from 12:04", n + 3),
                wide,
                tall,
                progress: 0.55 - 0.15 * n as f32,
                open: nothing(),
                play: nothing(),
                play_name: String::new(),
            };
            (poster, next)
        };
        if own.len() < 3 {
            for (n, title) in MADE_UP.into_iter().enumerate() {
                let (p, c) = sample(title, [None, None], n);
                posters.push(p);
                next.extend((n < 3).then_some(c));
            }
        } else {
            for (n, s) in own.iter().enumerate() {
                let d = s.details.as_ref();
                let cover = (s.cover.as_deref()).or(d.and_then(|d| d.cover.as_deref()));
                let banner = d.and_then(|d| d.banner.as_deref()).or(cover);
                let art = [self.images.get(cover), self.images.get(banner)];
                let (mut p, c) = sample(s.title(), art, n);
                p.native = d.and_then(|d| d.native.as_deref());
                posters.push(p);
                next.extend((n < 3).then_some(c));
            }
        }
        let header = page_title("Library", "24 series · 312 episodes".to_owned());
        let chips = Row::with_children(
            [("All", true), ("Watching", false), ("Completed", false)]
                .map(|(name, on)| chip(name, on, Some(nothing()))),
        )
        .spacing(8);
        tiles::library(
            header,
            Some(tiles::shelf(next)),
            Some(tiles::choices(chips)),
            tiles::posters(posters, true),
        )
    }

    /// One of them, to click: how it looks, its name and what it's like.
    fn theme_card(&self, look: Look, width: f32) -> Element<'_, Message> {
        let chosen = self.app.settings.theme == look;
        let (name, about) = (look.name(), look.about());
        let words = column![
            row![text(name).size(15).font(semi()).color(ink())]
                .push(chosen.then(|| text("✓").size(14).color(accent())))
                .spacing(8),
            text(about).size(12).color(muted()),
        ]
        .spacing(2);
        let press = act(Action::SetTheme(look));
        nav::tap(
            column![self.framed(look, width, chosen), words].spacing(9),
            press,
        )
        .radius(12.0)
        .into()
    }

    /// The app in `look`, in a frame (its corners rounded by it).
    fn framed(&self, look: Look, width: f32, chosen: bool) -> Element<'_, Message> {
        const EDGE: f32 = 5.0;
        super::paint::dressed(container(self.miniature(look, width - 2.0 * EDGE)).padding(EDGE))
            .over(move |r, b, hot| {
                let c = if chosen {
                    accent()
                } else if hot {
                    faint()
                } else {
                    raised()
                };
                // (Iced can't cut a picture's corners off: they're covered.)
                let c = iced::Color { a: 1.0, ..c };
                super::paint::edged(r, b, 14.0, iced::Color::TRANSPARENT, EDGE, c);
            })
            .into()
    }

    /// Settings' "Theme": the one there is, and a way to the others.
    pub(super) fn theme_settings(&self) -> Element<'_, Message> {
        let look = self.app.settings.theme;
        let words = column![
            text(look.name()).size(18).font(semi()).color(ink()),
            weak(look.about()),
            gap(6.0),
            primary("Choose a theme…", Some(act(Action::OpenThemes))),
        ]
        .spacing(4);
        let picture = self.framed(look, if compact() { 280.0 } else { 300.0 }, false);
        if compact() {
            return column![picture, words].spacing(14).into();
        }
        row![picture, words]
            .spacing(22)
            .align_y(Alignment::Center)
            .into()
    }

    /// All of them, over the page.
    pub(super) fn theme_dialog<'a>(&'a self, base: Element<'a, Message>) -> Element<'a, Message> {
        const GAP: f32 = 22.0;
        let room = (window_width() - if compact() { 32.0 } else { 110.0 }).min(1010.0);
        let across = ((room + GAP) / (290.0 + GAP)).floor().max(1.0);
        let width = ((room - (across - 1.0) * GAP) / across).floor() - 1.0;
        let grid = Row::with_children(Look::ALL.iter().map(|l| self.theme_card(*l, width)))
            .spacing(GAP)
            .wrap()
            .vertical_spacing(24);
        let content: Column<'_, Message> = column![
            row![
                column![
                    title_or(text("Theme").size(22).font(bold()).color(ink()).into()),
                    weak("Changes how Ichioshi looks. The layout stays the same."),
                ]
                .spacing(4)
                .width(Fill),
                primary("Done", Some(edit(|g| g.app.pages.themes = false))),
            ]
            .align_y(Alignment::Center),
            space().height(20),
            grid,
        ];
        dialog(
            base,
            // (Its scrollbar's room.)
            container(content)
                .padding(iced::Padding::ZERO.right(14))
                .into(),
            room + 62.0,
            edit(|g| g.app.pages.themes = false),
        )
    }
}

/// The dialog's title in the theme's letters; Studio's as given.
fn title_or(plain: Element<'_, Message>) -> Element<'_, Message> {
    if studio() || compact() {
        return plain;
    }
    title_text("Theme", 30.0, false)
}
