//! The manga reader: a chapter's pages over everything, a page at a time,
//! two side by side, or down the page; turned with the arrow keys (as the
//! manga reads: right to left or left to right), clicks on the page's
//! sides, and the bar along the top.
//!
//! Pages are decoded away from the window's thread, made at most 1600
//! wide, and cut into strips no taller than a graphics card takes (long
//! webtoon pages are); only the pages around the one shown are kept.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use iced::widget::image::Handle;
use iced::widget::{Column, Row, button, column, container, mouse_area, row, scrollable, space};
use iced::{Alignment, Color, Element, Fill, Task};

use super::{Gui, Message, act, edit, nav};
use crate::app::Action;
use crate::app::discover_ui::Loaded;
use crate::app::reader_ui::{ReaderAction, Reading};
use crate::manga::ReadMode;
use crate::manga::pages::PageStore;

use super::style::*;

/// Pages made no wider than this.
const MAX_WIDTH: u32 = 1600;
/// Strips no taller than this (graphics cards' textures have a limit).
const STRIP: u32 = 4096;
/// Decoded pages kept.
const KEEP: usize = 16;
/// The bar along the top.
const BAR: f32 = 52.0;
/// Pages down the page are no wider than this.
const COLUMN: f32 = 900.0;
/// The column of pages down the page.
const COLUMN_ID: &str = "reader-column";

/// A page, decoded: its strips, top to bottom, and its size.
pub(crate) struct Decoded {
    strips: Vec<(Handle, u32)>,
    width: u32,
    height: u32,
}

pub(super) enum PageImage {
    Loading,
    Ready(Arc<Decoded>),
    Failed(String),
}

/// A page decoded (or why not), sent back from its thread.
type Done = (String, usize, Result<Arc<Decoded>, String>);

/// Pages decoded, the newest kept.
pub(super) struct ReaderImages {
    pages: HashMap<(String, usize), PageImage>,
    order: VecDeque<(String, usize)>,
    tx: std::sync::mpsc::Sender<Done>,
    rx: std::sync::mpsc::Receiver<Done>,
    /// Down the page: how far it's scrolled.
    pub(super) offset: f32,
    /// The chapter they're for (another: down the page starts again).
    last: Option<String>,
    /// The watch party's moves of it, as last followed.
    moves: u64,
}

impl Default for ReaderImages {
    fn default() -> Self {
        let (tx, rx) = std::sync::mpsc::channel();
        Self {
            pages: HashMap::new(),
            order: VecDeque::new(),
            tx,
            rx,
            offset: 0.0,
            last: None,
            moves: 0,
        }
    }
}

impl ReaderImages {
    /// Pages decoded since last time, taken in.
    pub(super) fn take_done(&mut self) {
        while let Ok((token, n, result)) = self.rx.try_recv() {
            self.loaded(token, n, result);
        }
    }

    pub(super) fn get(&self, token: &str, n: usize) -> Option<&PageImage> {
        self.pages.get(&(token.to_owned(), n))
    }

    fn loaded(&mut self, token: String, n: usize, result: Result<Arc<Decoded>, String>) {
        let key = (token, n);
        self.pages.insert(
            key.clone(),
            match result {
                Ok(d) => PageImage::Ready(d),
                Err(e) => PageImage::Failed(e),
            },
        );
        self.order.retain(|k| *k != key);
        self.order.push_back(key);
        while self.order.len() > KEEP {
            if let Some(old) = self.order.pop_front() {
                self.pages.remove(&old);
            }
        }
    }
}

/// A page: fetched, decoded and cut (on a thread of its own).
async fn fetch_page(
    store: Arc<PageStore>,
    token: String,
    n: usize,
) -> Result<Arc<Decoded>, String> {
    let bytes = store.get(&token, n).await.map_err(|e| format!("{e:#}"))?;
    tokio::task::spawn_blocking(move || decode(&bytes))
        .await
        .map_err(|e| e.to_string())?
}

fn decode(bytes: &[u8]) -> Result<Arc<Decoded>, String> {
    let img = image::load_from_memory(bytes).map_err(|e| format!("couldn't read the page: {e}"))?;
    let img = if img.width() > MAX_WIDTH {
        img.resize(MAX_WIDTH, u32::MAX, image::imageops::FilterType::Triangle)
    } else {
        img
    };
    let rgba = img.to_rgba8();
    let (width, height) = rgba.dimensions();
    let mut strips = Vec::new();
    let mut y = 0;
    while y < height {
        let h = STRIP.min(height - y);
        let part = image::imageops::crop_imm(&rgba, 0, y, width, h).to_image();
        strips.push((Handle::from_rgba(width, h, part.into_raw()), h));
        y += h;
    }
    Ok(Arc::new(Decoded {
        strips,
        width,
        height,
    }))
}

fn reader(a: ReaderAction) -> Message {
    act(Action::Reader(a))
}

impl Gui {
    /// The pages around the one shown, asked for (those not decoded yet):
    /// fetched and decoded on the app's runtime, sent back when done.
    pub(super) fn reader_fetch(&mut self) -> Task<Message> {
        self.reader_images.take_done();
        let Some(r) = &self.app.reader.reading else {
            return Task::none();
        };
        let Some(n) = r.pages() else {
            return Task::none();
        };
        let token = r.token().to_owned();
        let mut tasks = Vec::new();
        // Another chapter: from its top, or (down the page) the page it was
        // left on; or a watch party moved it.
        let moved = self.reader_images.moves != r.moves;
        if self.reader_images.last.as_deref() != Some(token.as_str()) || moved {
            self.reader_images.last = Some(token.clone());
            self.reader_images.moves = r.moves;
            self.reader_images.offset = 0.0;
            if r.mode == ReadMode::Vertical && (r.at > 0 || moved) {
                let y: f32 = self.column_heights(r, n).iter().take(r.at).sum();
                self.reader_images.offset = y;
                tasks.push(iced::widget::operation::scroll_to(
                    COLUMN_ID,
                    iced::widget::operation::AbsoluteOffset {
                        x: None,
                        y: Some(y),
                    },
                ));
            }
        }
        let at = match r.mode {
            ReadMode::Vertical => self.vertical_index(r, n),
            _ => r.at,
        };
        let wanted = at.saturating_sub(1)..(at + r.step() + 3).min(n);
        for i in wanted {
            let key = (token.clone(), i);
            if self.reader_images.pages.contains_key(&key) {
                continue;
            }
            self.reader_images.pages.insert(key, PageImage::Loading);
            let (store, token) = (self.app.reader.store.clone(), token.clone());
            let (tx, wake) = (self.reader_images.tx.clone(), self.app.ctx.clone());
            self.app.rt.spawn(async move {
                let result = fetch_page(store, token.clone(), i).await;
                let _ = tx.send((token, i, result));
                wake.request_repaint();
            });
        }
        Task::batch(tasks)
    }

    /// Down the page: how tall each page is shown (decoded ones as they
    /// are, the rest guessed).
    fn column_heights(&self, r: &Reading, n: usize) -> Vec<f32> {
        let width = (self.window.width - 32.0).min(COLUMN);
        (0..n)
            .map(|i| match self.reader_images.get(r.token(), i) {
                Some(PageImage::Ready(d)) => width * d.height as f32 / d.width.max(1) as f32,
                _ => width * 1.45,
            })
            .collect()
    }

    /// Down the page: the page at the window's middle.
    fn vertical_index(&self, r: &Reading, n: usize) -> usize {
        let middle = self.reader_images.offset + (self.window.height - BAR) / 2.0;
        let mut y = 0.0;
        for (i, h) in self.column_heights(r, n).into_iter().enumerate() {
            y += h;
            if y > middle {
                return i;
            }
        }
        n.saturating_sub(1)
    }

    /// The key pressed while reading, done (none it doesn't take).
    pub(super) fn reader_key(&mut self, key: &iced::keyboard::Key) -> Option<Task<Message>> {
        use iced::keyboard::Key;
        use iced::keyboard::key::Named;
        let r = self.app.reader.reading.as_ref()?;
        let on = |by: i32| Action::Reader(ReaderAction::Turn(by));
        let (left, right) = if r.rtl {
            (on(1), on(-1))
        } else {
            (on(-1), on(1))
        };
        let paged = r.mode != ReadMode::Vertical;
        let action = match key.as_ref() {
            Key::Named(Named::ArrowLeft) if paged => left,
            Key::Named(Named::ArrowRight) if paged => right,
            Key::Named(Named::Space | Named::PageDown | Named::ArrowDown) if paged => on(1),
            Key::Named(Named::PageUp | Named::ArrowUp | Named::Backspace) if paged => on(-1),
            Key::Named(Named::Home) if paged => Action::Reader(ReaderAction::Go(0)),
            Key::Named(Named::End) if paged => {
                Action::Reader(ReaderAction::Go(r.pages().unwrap_or(1).saturating_sub(1)))
            }
            Key::Character("n") => Action::Reader(ReaderAction::Next),
            Key::Character("p") => Action::Reader(ReaderAction::Prev),
            Key::Character("d") => Action::Reader(ReaderAction::Flip),
            Key::Character("m") => {
                let i = ReadMode::ALL.iter().position(|m| *m == r.mode).unwrap_or(0);
                Action::Reader(ReaderAction::Mode(
                    ReadMode::ALL[(i + 1) % ReadMode::ALL.len()],
                ))
            }
            Key::Character("f") => return Some(self.reader_fullscreen()),
            Key::Named(Named::Escape) if self.fullscreen => return Some(self.reader_fullscreen()),
            Key::Named(Named::Escape) => Action::Reader(ReaderAction::Close),
            _ => return Some(Task::none()),
        };
        self.app.perform(action);
        Some(Task::none())
    }

    /// Into full screen, or out.
    pub(super) fn reader_fullscreen(&mut self) -> Task<Message> {
        self.fullscreen = !self.fullscreen;
        self.set_fullscreen(self.fullscreen)
    }

    pub(super) fn reader_view<'a>(&'a self, r: &'a Reading) -> Element<'a, Message> {
        let n = r.pages();
        let mut bar = Row::new().spacing(8).align_y(Alignment::Center);
        let close = button(
            row![
                text("←").size(14),
                text(clip(&r.title, 28)).size(13).font(medium())
            ]
            .spacing(6),
        )
        .padding([7, 12])
        .on_press(reader(ReaderAction::Close))
        .style(|_, _| button::Style {
            background: Some(fill_color(surface())),
            text_color: ink(),
            border: rounded(8.0),
            ..Default::default()
        });
        bar = bar.push(nav::target(close, Some(reader(ReaderAction::Close))).radius(8.0));
        let mut label = r.chapter.label();
        if let Some(t) = &r.chapter.title {
            label = format!("{label} · {t}");
        }
        bar = bar.push(text(clip(&label, 48)).size(14).font(semi()).color(ink()));
        if r.saved {
            bar = bar.push(text("saved here").size(12).color(green()));
        }
        bar = bar.push(space::horizontal());
        if let Some(n) = n {
            let shown = match r.mode {
                ReadMode::Vertical => self.vertical_index(r, n) + 1,
                _ => (r.at + 1).min(n),
            };
            bar = bar.push(text(format!("{shown} / {n}")).size(13).color(muted()));
        }
        for mode in ReadMode::ALL {
            bar = bar.push(chip(
                mode.name(),
                r.mode == mode,
                Some(reader(ReaderAction::Mode(mode))),
            ));
        }
        if r.mode != ReadMode::Vertical {
            bar = bar.push(small(
                if r.rtl {
                    "Right to left"
                } else {
                    "Left to right"
                },
                Some(reader(ReaderAction::Flip)),
            ));
        }
        bar = bar
            .push(small("‹ Chapter", Some(reader(ReaderAction::Prev))))
            .push(small("Chapter ›", Some(reader(ReaderAction::Next))))
            .push(small(
                if self.fullscreen {
                    "Leave full screen"
                } else {
                    "Full screen"
                },
                Some(Message::ReaderFullscreen),
            ));
        let bar = container(bar)
            .padding([8, 14])
            .height(BAR)
            .width(Fill)
            .style(|_| fill(bars()));

        let area = iced::Size::new(self.window.width, self.window.height - BAR);
        let body: Element<'_, Message> = match &r.count {
            Loaded::Loading => center(
                weak(
                    r.note
                        .clone()
                        .unwrap_or_else(|| "Finding the pages on MangaDex…".into()),
                )
                .into(),
            ),
            Loaded::Failed(e) => center(
                column![
                    error_text(format!("Couldn't get the pages: {e}")),
                    secondary("Try again", Some(reader(ReaderAction::Retry))),
                ]
                .spacing(10)
                .align_x(Alignment::Center)
                .into(),
            ),
            Loaded::Ready(n) if r.at >= *n && r.mode != ReadMode::Vertical => self.chapter_end(r),
            Loaded::Ready(n) => match r.mode {
                ReadMode::Vertical => self.down_the_page(r, *n),
                ReadMode::Single => self.spread(r, &[r.at], area),
                ReadMode::Double => {
                    let pages: Vec<usize> =
                        [r.at, r.at + 1].into_iter().filter(|i| i < n).collect();
                    let pages: Vec<usize> = if r.rtl {
                        pages.into_iter().rev().collect()
                    } else {
                        pages
                    };
                    self.spread(r, &pages, area)
                }
            },
        };
        container(column![bar, body])
            .width(Fill)
            .height(Fill)
            .style(|_| fill(Color::BLACK))
            .into()
    }

    /// Pages side by side, as large as fit; a click on the left or right
    /// turns the page (as the manga reads).
    fn spread<'a>(
        &'a self,
        r: &'a Reading,
        pages: &[usize],
        area: iced::Size,
    ) -> Element<'a, Message> {
        let each = iced::Size::new(area.width / pages.len().max(1) as f32, area.height);
        let mut shown = Row::new().align_y(Alignment::Center);
        for &i in pages {
            shown = shown.push(self.page_image(r, i, each, false));
        }
        let (left, right) = if r.rtl { (1, -1) } else { (-1, 1) };
        let side = |by: i32| {
            mouse_area(container(space()).width(Fill).height(Fill))
                .on_press(reader(ReaderAction::Turn(by)))
                .interaction(iced::mouse::Interaction::Pointer)
        };
        iced::widget::stack![
            container(shown).center(Fill),
            row![
                side(left),
                container(space()).width(Fill).height(Fill),
                side(right)
            ],
        ]
        .into()
    }

    /// A page, as large as fits `room` (or as wide as it, down the page).
    fn page_image<'a>(
        &'a self,
        r: &'a Reading,
        i: usize,
        room: iced::Size,
        by_width: bool,
    ) -> Element<'a, Message> {
        match self.reader_images.get(r.token(), i) {
            Some(PageImage::Ready(d)) => {
                let (w, h) = (d.width as f32, d.height as f32);
                let scale = if by_width {
                    room.width / w
                } else {
                    (room.width / w).min(room.height / h)
                };
                Column::with_children(d.strips.iter().map(|(handle, sh)| {
                    iced::widget::image(handle.clone())
                        .width(w * scale)
                        .height(*sh as f32 * scale)
                        .into()
                }))
                .into()
            }
            Some(PageImage::Failed(e)) => container(error_text(format!("Page {}: {e}", i + 1)))
                .center_x(room.width)
                .center_y(if by_width {
                    room.width * 1.45
                } else {
                    room.height
                })
                .into(),
            _ => container(text(format!("Page {}…", i + 1)).size(13).color(faint()))
                .center_x(if by_width {
                    room.width
                } else {
                    room.height / 1.45
                })
                .center_y(if by_width {
                    room.width * 1.45
                } else {
                    room.height
                })
                .into(),
        }
    }

    /// Every page, one after another, as wide as the column.
    fn down_the_page<'a>(&'a self, r: &'a Reading, n: usize) -> Element<'a, Message> {
        let width = (self.window.width - 32.0).min(COLUMN);
        let room = iced::Size::new(width, f32::MAX);
        let mut pages = Column::new().align_x(Alignment::Center);
        for i in 0..n {
            pages = pages.push(self.page_image(r, i, room, true));
        }
        pages = pages.push(self.chapter_end(r));
        scrollable(container(pages).center_x(Fill))
            .id(COLUMN_ID)
            .on_scroll(|v| {
                let y = v.absolute_offset().y;
                edit(move |g| {
                    g.reader_images.offset = y;
                    let Some(r) = &g.app.reader.reading else {
                        return;
                    };
                    let Some(n) = r.pages() else { return };
                    let at = g.vertical_index(r, n);
                    if at != r.at {
                        g.app.perform(Action::Reader(ReaderAction::Go(at)));
                    }
                })
            })
            .height(Fill)
            .style(scroll_style)
            .into()
    }

    /// Past the last page: the next chapter, or back to the manga.
    fn chapter_end<'a>(&'a self, r: &'a Reading) -> Element<'a, Message> {
        let next = self.app.reader.list(r.id).and_then(|l| {
            let i = l.chapters.iter().position(|c| c.key() == r.chapter.key())?;
            l.chapters.get(i + 1)
        });
        let mut c = column![
            text(format!("End of {}", r.chapter.label()))
                .size(22)
                .font(bold())
                .color(ink()),
        ]
        .spacing(12)
        .align_x(Alignment::Center);
        match next {
            Some(next) => {
                c = c.push(primary(
                    format!("{}  →", next.label()),
                    Some(reader(ReaderAction::Next)),
                ))
            }
            None => c = c.push(weak("That's the last chapter there is.")),
        }
        c = c.push(link("Back to the manga", Some(reader(ReaderAction::Close))));
        container(c).center_x(Fill).padding([80, 20]).into()
    }
}

/// Something in the middle of the reader.
fn center(e: Element<'_, Message>) -> Element<'_, Message> {
    container(e).center(Fill).into()
}
