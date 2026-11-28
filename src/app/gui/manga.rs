//! Manga: a manga's page (what it is, your lists, the library, what
//! AniList's users recommend) and the manga library.

use iced::widget::{Column, Row, column, container, mouse_area, row, space, stack, text};
use iced::{Alignment, Background, Color, Element, Fill, gradient};

use super::series::open_url;
use super::{Gui, Message, act, edit};
use crate::app::Action;
use crate::app::manga_ui::{MangaAction, MangaPage, facts};
use crate::manga::MangaSeries;
use crate::media::MediaKind;
use crate::tracking::Status;

use super::style::*;

/// A manga action, as a message.
fn manga(a: MangaAction) -> Message {
    act(Action::Manga(a))
}

/// Which manga the library shows: a list status, or 18+ ones (kept off
/// your lists).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum MangaFilter {
    All,
    Only(Status),
    Adult,
}

/// A type to show (or all), as its menu lists it.
#[derive(Debug, Clone, PartialEq)]
struct TypePick {
    value: Option<&'static str>,
    label: String,
}

impl std::fmt::Display for TypePick {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.label)
    }
}

impl Gui {
    pub(super) fn manga_page<'a>(&'a self, mp: &'a MangaPage) -> Element<'a, Message> {
        let id = mp.media.id;
        let side = if compact() { 14 } else { 36 };
        let mut rest = Column::new().spacing(28).padding([8, side]);
        rest = rest.push(self.manga_actions(mp));
        if let Some(d) = self.app.details(id) {
            if let Some(desc) = d.description.clone() {
                rest = rest.push(
                    container(text(desc).size(14).line_height(1.55).color(MUTED)).max_width(920),
                );
            }
            if !d.staff.is_empty() {
                let mut staff = Column::new().spacing(4);
                for (name, role) in &d.staff {
                    staff = staff.push(
                        row![
                            text(name.clone()).size(13).font(SEMI).color(TEXT),
                            text(role.clone()).size(13).color(MUTED),
                        ]
                        .spacing(10),
                    );
                }
                rest = rest.push(column![section("Made by", None), staff].spacing(8));
            }
        }
        rest = rest.push(
            container(
                column![
                    text("Chapters").size(15).font(SEMI).color(TEXT),
                    weak(
                        "Reading here, and saving chapters to read offline, come next. Until \
                         then, AniList's page has where to read it."
                    ),
                ]
                .spacing(6),
            )
            .padding(16)
            .width(Fill)
            .style(|_| card_style(SURFACE)),
        );
        if let Some(recommended) = self.recommended(id) {
            rest = rest.push(recommended);
        }
        rest = rest.push(gap(20.0));
        iced::widget::scrollable(column![self.manga_hero(mp), rest])
            .height(Fill)
            .style(scroll_style)
            .into()
    }

    fn manga_hero<'a>(&'a self, mp: &'a MangaPage) -> Element<'a, Message> {
        let small = compact();
        let hero: f32 = if small { 360.0 } else { 380.0 };
        let m = &mp.media;
        let details = self.app.details(m.id);
        let banner = self.images.get(
            m.banner
                .as_deref()
                .or(details.and_then(|d| d.banner.as_deref())),
        );
        let backdrop: Element<'_, Message> = match banner {
            Some(h) => iced::widget::image(h)
                .width(Fill)
                .height(hero)
                .content_fit(iced::ContentFit::Cover)
                .into(),
            None => container(space())
                .width(Fill)
                .height(hero)
                .style(|_| fill(SURFACE))
                .into(),
        };
        let shade = container(space())
            .width(Fill)
            .height(hero)
            .style(|_| container::Style {
                background: Some(Background::Gradient(
                    gradient::Linear::new(std::f32::consts::PI)
                        .add_stop(0.0, Color { a: 0.35, ..BG })
                        .add_stop(0.55, Color { a: 0.75, ..BG })
                        .add_stop(1.0, BG)
                        .into(),
                )),
                ..Default::default()
            });
        let back_to = match &mp.back {
            Some(to) => clip(to.media.title(), 32),
            None => mp.origin.name().to_owned(),
        };
        let back = iced::widget::button(
            row![text("←").size(14), text(back_to).size(13).font(MEDIUM)].spacing(6),
        )
        .padding([7, 12])
        .on_press(act(Action::Back))
        .style(|_, _| iced::widget::button::Style {
            background: Some(fill_color(Color { a: 0.6, ..BG })),
            text_color: TEXT,
            border: rounded(8.0),
            ..Default::default()
        });
        let cover = self.images.get(
            m.cover
                .as_deref()
                .or(details.and_then(|d| d.cover.as_deref())),
        );
        let genres_of = if m.genres.is_empty() {
            details.map(|d| d.genres.as_slice()).unwrap_or_default()
        } else {
            m.genres.as_slice()
        };
        let mut genres = Row::new().spacing(6);
        for g in genres_of.iter().take(6) {
            genres = genres.push(
                container(text(g.clone()).size(12).font(MEDIUM).color(TEXT))
                    .padding([4, 10])
                    .style(|_| pill(Color::WHITE.scale_alpha(0.1))),
            );
        }
        let links = row![link(
            "AniList ↗",
            Some(open_url(MediaKind::Manga.anilist_url(m.id)))
        )];
        let mut titles = column![
            text(m.title().to_owned())
                .size(if small { 24 } else { 34 })
                .font(BOLD)
                .color(Color::WHITE),
        ]
        .spacing(2)
        .width(Fill);
        if let Some(alt) = m
            .romaji
            .clone()
            .filter(|r| r != m.title())
            .or(m.native.clone())
            .or(details.and_then(|d| d.native.clone()))
        {
            titles = titles.push(text(alt).size(14).color(MUTED));
        }
        let facts = text(facts(m, details))
            .size(13)
            .font(MEDIUM)
            .color(Color::from_rgb8(0xc9, 0xce, 0xda));
        if small {
            let tags = genres.push(links).wrap().vertical_spacing(6);
            return stack![
                backdrop,
                shade,
                column![
                    space::vertical(),
                    row![picture(cover, 100.0, 142.0, 10.0), titles]
                        .spacing(14)
                        .align_y(Alignment::End),
                    facts,
                    tags,
                ]
                .spacing(10)
                .padding([16, 14])
                .height(hero),
            ]
            .into();
        }
        titles = titles
            .push(space().height(8))
            .push(facts)
            .push(space().height(8))
            .push(row![genres, links].spacing(14).align_y(Alignment::Center));
        stack![
            backdrop,
            shade,
            column![
                back,
                space::vertical(),
                row![picture(cover, 170.0, 242.0, 14.0), titles]
                    .spacing(26)
                    .align_y(Alignment::End)
            ]
            .padding([22, 36])
            .height(hero),
        ]
        .into()
    }

    /// Into the library (or out); your lists.
    fn manga_actions<'a>(&'a self, mp: &'a MangaPage) -> Element<'a, Message> {
        let id = mp.media.id;
        let mut buttons = Row::new().spacing(10).align_y(Alignment::Center);
        match self.app.manga.library.find(id) {
            Some(s) => {
                buttons = buttons
                    .push(badge("In your manga library", GREEN))
                    .push(secondary("Remove", Some(manga(MangaAction::Remove(id)))));
                buttons = buttons.push(weak(s.folder.display().to_string()));
            }
            None => {
                buttons = buttons.push(primary("+  Add to library", Some(manga(MangaAction::Add))));
            }
        }
        let lists: Element<'_, Message> = if self.app.tracking.any() {
            self.lists_panel(id)
        } else {
            space().into()
        };
        if compact() {
            column![buttons.wrap().vertical_spacing(8), lists]
                .spacing(14)
                .into()
        } else {
            row![buttons, space::horizontal(), lists]
                .spacing(14)
                .align_y(Alignment::Center)
                .into()
        }
    }

    // ── The manga library ─────────────────────────────────────────────

    pub(super) fn manga_library_page(&self) -> Element<'_, Message> {
        let a = &self.app;
        let kind = MediaKind::Manga;
        let mut order: Vec<&MangaSeries> = a.manga.library.series.iter().collect();
        order.sort_by(|x, y| y.added.cmp(&x.added).then(x.title().cmp(y.title())));
        let title = page_title("Library", format!("{} manga", order.len()));
        if order.is_empty() {
            let empty = column![
                text("Your manga library is empty")
                    .size(22)
                    .font(BOLD)
                    .color(TEXT),
                weak(
                    "Find manga, manhwa and manhua in Discover or Search, then add them to \
                     keep them here."
                ),
                gap(8.0),
                primary("✦  Discover manga", Some(act(Action::GoDiscover))),
            ]
            .spacing(8)
            .align_x(Alignment::Center);
            return page(column![
                title,
                container(empty).center_x(Fill).padding([120, 0])
            ]);
        }
        let search = field("Search your manga", &self.lib_search)
            .on_input(|s| edit(move |g| g.lib_search = s.clone()));
        let header: Element<'_, Message> = if compact() {
            column![title, search].spacing(10).into()
        } else {
            row![title, space::horizontal(), search.width(320)]
                .align_y(Alignment::End)
                .into()
        };

        // Your lists' statuses; 18+ manga, kept off them; a type.
        let status_of = |s: &MangaSeries| a.tracking.shown_of(kind, s.anilist_id).map(|e| e.status);
        let adult_tab = a.adult_on() && !a.settings.adult_lists && order.iter().any(|s| s.adult);
        let filter = match self.manga_filter {
            MangaFilter::Adult if !adult_tab => MangaFilter::All,
            MangaFilter::Only(_) if !a.tracking.any() => MangaFilter::All,
            f => f,
        };
        let mut types: Vec<(&'static str, usize)> = Vec::new();
        for s in &order {
            let t = s.kind_name();
            match types.iter_mut().find(|(x, _)| *x == t) {
                Some((_, n)) => *n += 1,
                None => types.push((t, 1)),
            }
        }
        let manga_type = self
            .manga_type
            .filter(|t| types.iter().any(|(x, _)| x == t));
        let mut chips = Row::new().spacing(8).align_y(Alignment::Center);
        if a.tracking.any() || adult_tab {
            chips = chips.push(chip(
                format!("All  {}", order.len()),
                filter == MangaFilter::All,
                Some(edit(|g| g.manga_filter = MangaFilter::All)),
            ));
        }
        if a.tracking.any() {
            for st in [
                Status::Watching,
                Status::Completed,
                Status::Planning,
                Status::Paused,
                Status::Dropped,
            ] {
                let n = order.iter().filter(|s| status_of(s) == Some(st)).count();
                if n == 0 && st == Status::Dropped {
                    continue;
                }
                chips = chips.push(chip(
                    format!("{}  {n}", st.label(kind)),
                    filter == MangaFilter::Only(st),
                    Some(edit(move |g| g.manga_filter = MangaFilter::Only(st))),
                ));
            }
        }
        if adult_tab {
            let n = order.iter().filter(|s| s.adult).count();
            chips = chips.push(chip(
                format!("Hentai  {n}"),
                filter == MangaFilter::Adult,
                Some(edit(|g| g.manga_filter = MangaFilter::Adult)),
            ));
        }
        let typed = types.len() > 1;
        if typed {
            let mut picks = vec![TypePick {
                value: None,
                label: "All types".into(),
            }];
            picks.extend(types.iter().map(|(t, n)| TypePick {
                value: Some(*t),
                label: format!("{t}  {n}"),
            }));
            let now = picks.iter().find(|p| p.value == manga_type).cloned();
            chips = chips.push(dropdown(picks, now, |p: TypePick| {
                edit(move |g| g.manga_type = p.value)
            }));
        }

        let search = self.lib_search.to_lowercase();
        let cards = order
            .into_iter()
            .filter(|s| match filter {
                MangaFilter::All => true,
                MangaFilter::Only(st) => status_of(s) == Some(st),
                MangaFilter::Adult => s.adult,
            })
            .filter(|s| manga_type.is_none() || Some(s.kind_name()) == manga_type)
            .filter(|s| search.is_empty() || s.title().to_lowercase().contains(&search))
            .map(|s| self.manga_card(s));
        let grid = Row::with_children(cards)
            .spacing(if compact() { POSTER_GAP } else { 24.0 })
            .wrap()
            .vertical_spacing(if compact() { 18 } else { 28 });
        let mut body = column![header, gap(24.0)];
        if a.tracking.any() || adult_tab || typed {
            body = body.push(chips.wrap().vertical_spacing(8)).push(gap(18.0));
        }
        page(body.push(grid))
    }

    /// A manga's poster: its list status, how much is read.
    fn manga_card<'a>(&'a self, s: &'a MangaSeries) -> Element<'a, Message> {
        let (w, h) = poster_size((176.0, 250.0));
        let small = compact();
        let a = &self.app;
        let id = s.anilist_id;
        let details = s.details.as_ref();
        let cover = self.images.get(
            s.cover
                .as_deref()
                .or(details.and_then(|d| d.cover.as_deref())),
        );
        let entry = a.tracking.shown_of(MediaKind::Manga, id);
        let mut over = column![].padding(10).width(w).height(h);
        if let Some(e) = entry {
            let color = status_color(e.status);
            over = over.push(
                container(
                    text(e.status.label(MediaKind::Manga))
                        .size(11)
                        .font(SEMI)
                        .color(Color::WHITE),
                )
                .padding([3, 9])
                .style(move |_| pill(color.scale_alpha(0.92))),
            );
        }
        let total = s.chapter_count();
        let meta = match (entry.map(|e| e.progress), total) {
            (Some(p), Some(t)) if p > 0 => format!("{p} of {t} chapters read"),
            (Some(p), None) if p > 0 => format!("{p} chapters read"),
            (_, Some(t)) => format!("{} · {t} chapters", s.kind_name()),
            (_, None) => s.kind_name().to_owned(),
        };
        let mut card = column![
            mouse_area(column![
                stack![picture(cover, w, h, 12.0), over],
                space().height(10),
                text(clip(s.title(), if small { 28 } else { 34 }))
                    .size(if small { 13 } else { 14 })
                    .font(SEMI)
                    .color(TEXT)
                    .height(if small { 34 } else { 38 }),
                text(meta).size(if small { 11 } else { 12 }).color(MUTED),
            ])
            .on_press(manga(MangaAction::OpenSaved(id)))
            .interaction(iced::mouse::Interaction::Pointer),
        ]
        .width(w)
        .spacing(6);
        if a.tracking.any() && !small {
            card = card.push(self.list_pickers(id, true));
        }
        card.into()
    }
}
