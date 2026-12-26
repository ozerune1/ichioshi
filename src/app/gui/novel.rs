//! A novel's volume, read: a part of it down the window in the app's own
//! type (a serif, at the size you choose; the book's styles left out), its
//! pictures, its contents to go to a part. Where you scroll to is kept.

use std::collections::HashMap;

use iced::widget::{
    Column, button, column, container, image, rich_text, row, scrollable, space, span,
};
use iced::{Alignment, Element, Fill, Font, Task, font};

use super::style::*;
use super::{Gui, Message, act, nav};
use crate::app::Action;
use crate::app::novel_reader_ui::{NovelAction, NovelReading};
use crate::app::reader_ui::ReaderAction;
use crate::manga::epub::{Block, Span};

/// The text's scrollable.
const TEXT_ID: &str = "novel-text";
/// How wide the text is at most (a line of reading).
const MEASURE: f32 = 720.0;

/// The part's pictures, as images (made once a part), and their sizes.
#[derive(Default)]
pub(super) struct NovelImages {
    token: Option<String>,
    images: HashMap<String, (image::Handle, (u32, u32))>,
}

fn novel(a: NovelAction) -> Message {
    act(Action::Reader(ReaderAction::Novel(a)))
}

/// A picture's size, as its header says.
fn size_of(bytes: &[u8]) -> Option<(u32, u32)> {
    ::image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?
        .into_dimensions()
        .ok()
}

impl Gui {
    /// After each message: the part's pictures as images (another part:
    /// made anew), and the text put where you were (opened, another part,
    /// another size).
    pub(super) fn novel_update(&mut self) -> Task<Message> {
        let Some(r) = &mut self.app.reader.novel else {
            self.novel_images = NovelImages::default();
            return Task::none();
        };
        if self.novel_images.token.as_deref() != Some(r.token.as_str()) {
            self.novel_images.token = Some(r.token.clone());
            self.novel_images.images = (r.bytes.iter())
                .filter_map(|(entry, b)| {
                    let size = size_of(b)?;
                    Some((
                        entry.clone(),
                        (image::Handle::from_bytes(b.as_ref().clone()), size),
                    ))
                })
                .collect();
        }
        match r.snap.take() {
            Some(y) => iced::widget::operation::snap_to(
                TEXT_ID,
                iced::widget::operation::RelativeOffset {
                    x: None,
                    y: Some(y),
                },
            ),
            None => Task::none(),
        }
    }

    /// The novel's keys: parts on and back, contents, the text's size,
    /// Escape to leave.
    pub(super) fn novel_key(&mut self, key: &iced::keyboard::Key) -> Option<Task<Message>> {
        use iced::keyboard::Key;
        use iced::keyboard::key::Named;
        self.app.reader.novel.as_ref()?;
        let action = match key.as_ref() {
            Key::Named(Named::ArrowRight) | Key::Character("n") => NovelAction::Next,
            Key::Named(Named::ArrowLeft) | Key::Character("p") => NovelAction::Prev,
            Key::Character("c") => NovelAction::Contents,
            Key::Character("+" | "=") => NovelAction::Font(1),
            Key::Character("-") => NovelAction::Font(-1),
            Key::Named(Named::Escape) => {
                self.app.perform(Action::Reader(ReaderAction::Close));
                return Some(Task::none());
            }
            _ => return Some(Task::none()),
        };
        self.app
            .perform(Action::Reader(ReaderAction::Novel(action)));
        Some(self.novel_update())
    }

    pub(super) fn novel_view<'a>(&'a self, r: &'a NovelReading) -> Element<'a, Message> {
        let size = self.app.novel_font();
        let close = button(
            row![
                text("←").size(14),
                text(clip(&r.title, 40)).size(13).font(medium())
            ]
            .spacing(6),
        )
        .padding([7, 12])
        .on_press(act(Action::Reader(ReaderAction::Close)))
        .style(|_, _| button::Style {
            background: Some(fill_color(surface())),
            text_color: ink(),
            border: rounded(8.0),
            ..Default::default()
        });
        let close = nav::target(close, Some(act(Action::Reader(ReaderAction::Close)))).radius(8.0);
        let bar = row![
            close,
            text(clip(&r.part_title(), 48))
                .size(14)
                .font(semi())
                .color(ink()),
            space::horizontal(),
            text({
                let (at, of) = r.place();
                format!("{at} / {of}")
            })
            .size(13)
            .color(muted()),
            small("A−", Some(novel(NovelAction::Font(-1)))),
            small("A+", Some(novel(NovelAction::Font(1)))),
            small(
                if r.contents {
                    "Back to the text"
                } else {
                    "Contents"
                },
                Some(novel(NovelAction::Contents))
            ),
            small("‹ Previous", r.has_prev().then(|| novel(NovelAction::Prev))),
            small(
                if r.ends_here() { "Finish" } else { "Next ›" },
                Some(novel(NovelAction::Next))
            ),
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        let bar = container(bar)
            .padding([10, 16])
            .width(Fill)
            .style(|_| container::Style {
                background: Some(fill_color(bars())),
                ..Default::default()
            });
        let body: Element<'_, Message> = if r.contents {
            self.novel_contents(r)
        } else {
            self.novel_text(r, size)
        };
        container(column![bar, body])
            .width(Fill)
            .height(Fill)
            .style(|_| container::Style {
                background: Some(fill_color(bg())),
                ..Default::default()
            })
            .into()
    }

    fn novel_contents<'a>(&'a self, r: &'a NovelReading) -> Element<'a, Message> {
        let mut list = Column::new().spacing(4).max_width(MEASURE);
        let here = (r.book.contents().iter().rev())
            .find(|(i, _)| *i <= r.part)
            .map(|(i, _)| *i);
        for (i, name) in r.book.contents() {
            let on = Some(i) == here;
            let item = button(
                text(name)
                    .size(15)
                    .font(if on { semi() } else { regular() })
                    .color(if on { accent() } else { ink() }),
            )
            .width(Fill)
            .padding([8, 12])
            .on_press(novel(NovelAction::Part(i)))
            .style(move |_, status| button::Style {
                background: Some(fill_color(
                    if on || matches!(status, button::Status::Hovered) {
                        surface2()
                    } else {
                        surface()
                    },
                )),
                text_color: ink(),
                border: rounded(8.0),
                ..Default::default()
            });
            // (The part you're in first in the controller's focus.)
            let item = nav::target(item, Some(novel(NovelAction::Part(i)))).radius(8.0);
            list = list.push(if on { nav::start(item) } else { item.into() });
        }
        if r.book.contents().is_empty() {
            list = list.push(weak("This book has no table of contents."));
        }
        scrollable(container(list).padding([24, 16]).center_x(Fill))
            .height(Fill)
            .into()
    }

    fn novel_text<'a>(&'a self, r: &'a NovelReading, size: f32) -> Element<'a, Message> {
        let mut col = Column::new().spacing(size * 0.9).max_width(MEASURE);
        if let Some(e) = &r.error {
            col = col.push(error_text(format!("Couldn't load this part: {e}")));
        }
        for b in &r.blocks {
            col = col.push(self.novel_block(b, size));
        }
        // On, at the end.
        col = col.push(space().height(size * 2.0)).push(
            container(primary(
                clip(&r.next_label(), 60),
                Some(novel(NovelAction::Next)),
            ))
            .center_x(Fill),
        );
        scrollable(container(col).padding([32, 24]).center_x(Fill))
            .id(TEXT_ID)
            .height(Fill)
            .on_scroll(|v| {
                let y = v.relative_offset().y;
                novel(NovelAction::Spot(if y.is_finite() { y } else { 1.0 }))
            })
            .into()
    }

    fn novel_block<'a>(&'a self, b: &'a Block, size: f32) -> Element<'a, Message> {
        let serif = Font {
            family: font::Family::Serif,
            ..Font::DEFAULT
        };
        let spans = |list: &'a [Span], bold_all: bool, italic_all: bool| {
            let set: Vec<iced::widget::text::Span<'a, (), Font>> = list
                .iter()
                .map(|s| {
                    span(s.text.as_str()).font(Font {
                        weight: if s.bold || bold_all {
                            font::Weight::Bold
                        } else {
                            font::Weight::Normal
                        },
                        style: if s.italic || italic_all {
                            font::Style::Italic
                        } else {
                            font::Style::Normal
                        },
                        ..serif
                    })
                })
                .collect();
            set
        };
        // A paragraph with a symbol in it (a picture: "♪"): its words and the
        // symbol, wrapped as text is (a line of text holds no pictures).
        let flowing = |list: &'a [Span], scale: f32, bold_all: bool, color: iced::Color| {
            let font = |s: &Span| Font {
                weight: if s.bold || bold_all {
                    font::Weight::Bold
                } else {
                    font::Weight::Normal
                },
                style: if s.italic {
                    font::Style::Italic
                } else {
                    font::Style::Normal
                },
                ..serif
            };
            let mut row = iced::widget::Row::new().align_y(Alignment::Center);
            for s in list {
                match &s.image {
                    Some(e) => {
                        if let Some((handle, (w, h))) = self.novel_images.images.get(e) {
                            let tall = size * scale;
                            row = row.push(
                                image(handle.clone())
                                    .height(tall)
                                    .width(tall * *w as f32 / (*h).max(1) as f32),
                            );
                        }
                    }
                    None => {
                        for word in s.text.split_inclusive([' ', '\n']) {
                            row = row.push(
                                text(word.replace('\n', " "))
                                    .font(font(s))
                                    .size(size * scale)
                                    .line_height(1.6)
                                    .color(color),
                            );
                        }
                    }
                }
            }
            Element::from(row.wrap())
        };
        let has_symbol = |s: &[Span]| s.iter().any(|x| x.image.is_some());
        match b {
            Block::Para(s) if has_symbol(s) => flowing(s, 1.0, false, ink()),
            Block::Quote(s) if has_symbol(s) => container(flowing(s, 1.0, false, muted()))
                .padding(iced::Padding {
                    left: size,
                    ..Default::default()
                })
                .into(),
            Block::Heading(_, s) if has_symbol(s) => flowing(s, 1.25, true, ink()),
            Block::Para(s) => rich_text(spans(s, false, false))
                .size(size)
                .line_height(1.6)
                .color(ink())
                .into(),
            Block::Heading(level, s) => {
                let scale = match level {
                    1 => 1.6,
                    2 => 1.4,
                    3 => 1.25,
                    _ => 1.1,
                };
                container(
                    rich_text(spans(s, true, false))
                        .size(size * scale)
                        .line_height(1.3)
                        .color(ink()),
                )
                .padding(iced::Padding {
                    top: size * 0.6,
                    ..Default::default()
                })
                .into()
            }
            Block::Quote(s) => container(
                rich_text(spans(s, false, false))
                    .size(size)
                    .line_height(1.6)
                    .color(muted()),
            )
            .padding(iced::Padding {
                left: size,
                ..Default::default()
            })
            .into(),
            Block::Rule => container(text("⁂").size(size).color(faint()))
                .center_x(Fill)
                .into(),
            Block::Image(entry) => match self.novel_images.images.get(entry) {
                Some((handle, (w, h))) => {
                    // As big as it is, at most the text's width and most of
                    // the window's height.
                    let most_h = (self.window.height - 160.0).max(200.0);
                    let scale = (MEASURE / *w as f32).min(most_h / *h as f32).min(1.0);
                    container(
                        image(handle.clone())
                            .width(*w as f32 * scale)
                            .height(*h as f32 * scale),
                    )
                    .center_x(Fill)
                    .into()
                }
                None => space().height(0).into(),
            },
        }
    }
}
