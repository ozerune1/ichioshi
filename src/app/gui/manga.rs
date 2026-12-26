//! Manga: a manga's page (what it is, your lists, the library, what
//! AniList's users recommend) and the manga library.

use iced::widget::{Column, Row, column, container, mouse_area, row, space, stack};
use iced::{Alignment, Background, Color, Element, Fill, gradient};

use super::series::open_url;
use super::{Gui, Message, act, edit, nav};
use crate::app::discover_ui::Loaded;
use crate::app::manga_ui::{MangaAction, MangaPage, facts};
use crate::app::reader_ui::ReaderAction;
use crate::app::{Action, Page};
use crate::manga::MangaSeries;
use crate::media::MediaKind;
use crate::tracking::Status;

use super::style::*;
use super::tiles::{self, Poster};

/// A manga action, as a message.
fn manga(a: MangaAction) -> Message {
    act(Action::Manga(a))
}

fn reader(a: ReaderAction) -> Message {
    act(Action::Reader(a))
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
        let side = if compact() {
            14.0
        } else {
            super::style::side()
        };
        let mut rest = Column::new().spacing(28).padding([8.0, side]);
        rest = rest.push(self.manga_actions(mp));
        if let Some(d) = self.app.details(id) {
            if let Some(desc) = d.description.clone() {
                rest = rest.push(
                    container(text(desc).size(14).line_height(1.55).color(muted())).max_width(920),
                );
            }
            if !d.staff.is_empty() {
                let mut staff = Column::new().spacing(4);
                for (name, role) in &d.staff {
                    staff = staff.push(
                        row![
                            text(name.clone()).size(13).font(semi()).color(ink()),
                            text(role.clone()).size(13).color(muted()),
                        ]
                        .spacing(10),
                    );
                }
                rest = rest.push(column![section("Staff", None), staff].spacing(8));
            }
        }
        rest = rest.push(self.chapters(id));
        // A gallery's one book: no torrents of volumes.
        if crate::manga::online::nhentai_gallery_of(id).is_none() {
            rest = rest.push(self.volumes(mp));
        }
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
            art if !studio() => tiles::hero_art(art, hero),
            Some(h) => iced::widget::image(h)
                .width(Fill)
                .height(hero)
                .content_fit(iced::ContentFit::Cover)
                .into(),
            None => container(space())
                .width(Fill)
                .height(hero)
                .style(|_| fill(surface()))
                .into(),
        };
        let shade = container(space())
            .width(Fill)
            .height(hero)
            .style(|_| container::Style {
                background: studio().then(|| {
                    Background::Gradient(
                        gradient::Linear::new(std::f32::consts::PI)
                            .add_stop(0.0, Color { a: 0.35, ..bg() })
                            .add_stop(0.55, Color { a: 0.75, ..bg() })
                            .add_stop(1.0, bg())
                            .into(),
                    )
                }),
                ..Default::default()
            });
        let back_to = match &mp.back {
            Some(to) => clip(to.media.title(), 32),
            None => mp.origin.name().to_owned(),
        };
        let back = iced::widget::button(
            row![text("←").size(14), text(back_to).size(13).font(medium())].spacing(6),
        )
        .padding([7, 12])
        .on_press(act(Action::Back))
        .style(|_, _| iced::widget::button::Style {
            background: Some(fill_color(Color { a: 0.6, ..bg() })),
            text_color: ink(),
            border: rounded(8.0),
            ..Default::default()
        });
        let back = nav::target(back, Some(act(Action::Back))).radius(8.0);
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
                container(text(g.clone()).size(12).font(medium()).color(ink()))
                    .padding([4, 10])
                    .style(|_| genre_style()),
            );
        }
        // A gallery's page is nhentai's.
        let links = row![match crate::manga::online::nhentai_gallery_of(m.id) {
            Some(g) => link(
                "nhentai ↗",
                Some(open_url(crate::manga::online::nhentai_url(g)))
            ),
            None => link(
                "AniList ↗",
                Some(open_url(MediaKind::Manga.anilist_url(m.id)))
            ),
        }];
        let mut titles = column![hero_title(m.title().to_owned(), tiles::room() - 200.0),]
            .spacing(2)
            .width(Fill);
        if let Some(alt) = m
            .romaji
            .clone()
            .filter(|r| r != m.title())
            .or(m.native.clone())
            .or(details.and_then(|d| d.native.clone()))
        {
            titles = titles.push(text(alt).size(14).color(muted()));
        }
        let facts = text(facts(m, details))
            .size(13)
            .font(medium())
            .color(if studio() {
                Color::from_rgb8(0xc9, 0xce, 0xda)
            } else {
                ink()
            });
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
                row![
                    if studio() {
                        picture(cover, 170.0, 242.0, 14.0)
                    } else {
                        tiles::hero_cover(cover, 170.0, 242.0)
                    },
                    titles
                ]
                .spacing(26)
                .align_y(Alignment::End)
            ]
            .padding([22.0, super::style::side()])
            .height(hero),
        ]
        .into()
    }

    /// Into the library (or out); your lists.
    fn manga_actions<'a>(&'a self, mp: &'a MangaPage) -> Element<'a, Message> {
        let id = mp.media.id;
        let mut buttons = Row::new().spacing(10).align_y(Alignment::Center);
        match self.app.manga.library.find(id) {
            Some(_) => {
                buttons = buttons
                    .push(badge("In your manga library", green()))
                    .push(secondary("Remove", Some(manga(MangaAction::AskRemove(id)))));
            }
            None => {
                buttons = buttons.push(primary("+  Add to library", Some(manga(MangaAction::Add))));
            }
        }
        let gallery = crate::manga::online::nhentai_gallery_of(id).is_some();
        let lists: Element<'_, Message> = if self.app.tracking.any() && !gallery {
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

    /// Its chapters (MangaDex's, and those saved here), to read: carry on
    /// where you were, or any; saved to read offline.
    fn chapters(&self, id: u64) -> Element<'_, Message> {
        use crate::manga::jobs::Phase;
        let a = &self.app;
        let in_library = a.manga.library.find(id);
        let chapters = a.shown_chapters(id);
        let saved_here = |key: &str| a.manga.local_book(id, key).is_some();
        // How MangaDex answered, when it's worth saying.
        let mut notes: Vec<Element<'_, Message>> = Vec::new();
        let mut note = String::new();
        // (MangaDex has neither nhentai's galleries nor novels.)
        let gallery = crate::manga::online::nhentai_gallery_of(id).is_some()
            || a.book_kind(id) == MediaKind::Novel;
        match a.reader.chapters.get(&id).map(|(l, _)| l) {
            _ if gallery => {}
            None | Some(Loaded::Loading) => notes.push(weak("Checking MangaDex…").into()),
            Some(Loaded::Failed(e)) => {
                notes.push(error_text(format!("Couldn't load MangaDex: {e}")).into())
            }
            Some(Loaded::Ready(list)) if list.title.is_none() => notes.push(
                weak(
                    "MangaDex doesn't have this, or hasn't linked it to AniList. See its AniList \
                     page for where it's published.",
                )
                .into(),
            ),
            Some(Loaded::Ready(list)) if list.chapters.is_empty() => notes.push(
                weak(
                    "MangaDex has no chapters to read for this. Licensed manga often aren't \
                     available there.",
                )
                .into(),
            ),
            Some(Loaded::Ready(list)) => {
                note = format!(
                    "{} on MangaDex, in {}",
                    list.chapters.len(),
                    crate::mangadex::language_name(&list.lang)
                );
                if list.fallback {
                    note += " (none in your language)";
                }
            }
        }
        // A novel's chapters online (a web novel's).
        match a.web_chapters_note(id) {
            Some((e, true)) => notes.push(error_text(e).into()),
            Some((n, false)) => note = n,
            None => {}
        }
        let saved = a.manga.local(id).len();
        if saved > 0 {
            if !note.is_empty() {
                note += " · ";
            }
            note += &format!("{saved} saved");
        }
        let (from_torrents, nowhere) = a.torrent_notes(id);
        if let Some(t) = from_torrents {
            if !note.is_empty() {
                note += " · ";
            }
            note += &t;
        }
        // What's being saved, by MangaDex's chapter ID.
        let jobs: std::collections::HashMap<String, crate::manga::jobs::Live> = a
            .manga
            .jobs
            .views()
            .into_iter()
            .filter(|v| v.job.anilist == id)
            .map(|v| (v.job.chapter.id.clone(), v.live))
            .collect();
        // What torrents are getting.
        let coming = a.coming_wants(id);
        let saveable = |c: &crate::mangadex::Chapter| {
            c.external.is_none()
                && !c.id.starts_with(crate::app::manga_ui::LOCAL)
                && !saved_here(&c.key())
                && !a.in_saved_volume(id, c)
                && !coming.iter().any(|w| w.covers(c))
                && !jobs
                    .get(&c.id)
                    .is_some_and(|l| l.active() || l.phase == Phase::Done)
        };
        let torrents = matches!(&a.page, Page::Manga(mp)
            if mp.media.id == id && !mp.volumes.results.is_empty());

        let mut top = Row::new().spacing(12).align_y(Alignment::Center);
        if let Some(next) = a.next_to_read(id) {
            let mark = a
                .read_mark(id, &next.key())
                .filter(|m| !m.done && m.page > 0);
            let label = match mark {
                Some(m) => format!("▶  Continue {} · page {}", next.label(), m.page + 1),
                None if in_library.is_some_and(|s| !s.read.is_empty()) => {
                    format!("▶  Read {}", next.label())
                }
                None => format!("▶  Start reading · {}", next.label()),
            };
            // (With a controller, the focus starts on it.)
            top = top.push(nav::start(primary(
                label,
                Some(reader(ReaderAction::Open {
                    id,
                    key: next.key(),
                })),
            )));
        }
        // Read or not, it can be saved; or just what's not read yet.
        if chapters.iter().any(saveable) || torrents {
            top = top.push(secondary(
                "↓  Save all",
                Some(manga(MangaAction::SaveAll(id))),
            ));
            if a.anything_read(id) && a.book_kind(id) != MediaKind::Novel {
                top = top.push(secondary(
                    "↓  Save unread",
                    Some(manga(MangaAction::SaveUnread(id))),
                ));
            }
        }
        if DESKTOP && in_library.is_some() {
            top = top.push(secondary(
                "Add files…",
                Some(manga(MangaAction::AddFiles(id))),
            ));
        }
        top = top.push(link("Check again", Some(reader(ReaderAction::Refresh(id)))));

        use crate::app::reader_ui::ListedKind;
        let listed = a.listed_chapters(id);
        let mut rows = Column::new().spacing(4);
        for item in &listed {
            let c = &item.chapter;
            let child = matches!(item.kind, ListedKind::InVolume);
            let key = c.key();
            let mark = a.read_mark(id, &key);
            let here = saved_here(&key);
            // Read: as you marked it; else read here (a chapter of a
            // volume: once the volume's read past it), or on your lists.
            let read = a.chapter_read(id, c, &chapters);
            let mut right = Row::new().spacing(10).align_y(Alignment::Center);
            match mark {
                _ if read => right = right.push(text("✓ Read").size(12).color(green())),
                Some(m) if m.page > 0 => {
                    right = right.push(
                        text(format!("Page {} of {}", m.page + 1, m.pages))
                            .size(12)
                            .color(gold()),
                    )
                }
                _ => {}
            }
            if here && !child {
                right = right.push(badge("Saved", green()));
            } else if child {
            } else if a.in_saved_volume(id, c) {
                right = right.push(badge(
                    format!(
                        "In volume {} · saved",
                        c.volume.as_deref().unwrap_or_default()
                    ),
                    green(),
                ));
            } else if coming.iter().any(|w| w.covers(c)) {
                right = right.push(text("Downloading as a torrent").size(12).color(muted()));
            } else if let Some(l) = jobs.get(&c.id) {
                right = right.push(
                    text(match &l.phase {
                        Phase::Queued => "Waiting to save".to_owned(),
                        Phase::Starting => "Saving…".to_owned(),
                        Phase::Downloading => {
                            format!("Saving {:.0}%", l.fraction() * 100.0)
                        }
                        Phase::Paused => "Saving paused".to_owned(),
                        Phase::Failed(_) => "Couldn't save".to_owned(),
                        Phase::Done => "Saved".to_owned(),
                    })
                    .size(12)
                    .color(muted()),
                );
            }
            if c.external.is_some() && !here && !a.in_saved_volume(id, c) {
                right = right.push(
                    text("Read on the publisher's site ↗")
                        .size(12)
                        .color(accent()),
                );
            } else if saveable(c) {
                right = right.push(small(
                    "Save",
                    Some(manga(MangaAction::Save {
                        id,
                        key: key.clone(),
                    })),
                ));
            }
            // Saved here: deleted, to make room (what's read of it stays).
            if here && !child && in_library.is_some() {
                right = right.push(super::series::with_tip(
                    small(
                        "Delete…",
                        Some(manga(MangaAction::AskDelete {
                            id,
                            key: key.clone(),
                        })),
                    ),
                    "Delete the saved copy (keeps your reading progress)".into(),
                ));
            }
            let mut what = c.label();
            if c.number.is_none() && c.volume.is_some() {
                what = format!("Volume {}", c.volume.as_deref().unwrap_or_default());
            }
            if let Some(t) = &c.title {
                what = format!("{what} · {t}");
            }
            let mut by = Vec::new();
            if let Some(v) = c.volume.as_ref().filter(|_| c.number.is_some() && !child) {
                by.push(format!("Vol. {v}"));
            }
            if let Some(g) = &c.group {
                by.push(g.clone());
            }
            if let Some(d) = &c.published {
                by.push(d.chars().take(10).collect());
            }
            // A volume opens out to its chapters.
            if let ListedKind::Volume { open, holds } = item.kind
                && holds > 0
            {
                right = right.push(small(
                    if open {
                        "Hide chapters".to_owned()
                    } else if holds == 1 {
                        "Show chapter".to_owned()
                    } else {
                        format!("Show {holds} chapters")
                    },
                    Some(manga(MangaAction::ToggleVolume {
                        id,
                        key: key.clone(),
                    })),
                ));
            }
            let seen = seen_toggle(
                read,
                manga(MangaAction::MarkRead {
                    id,
                    key: key.clone(),
                    read: !read,
                }),
                if read {
                    "Mark as unread"
                } else {
                    "Mark as read"
                },
            );
            // (With a controller: its name opens it, beside its buttons.)
            let open = reader(ReaderAction::Open {
                id,
                key: key.clone(),
            });
            let line = row![
                seen,
                nav::target(
                    column![
                        text(clip(&what, 80))
                            .size(14)
                            .font(medium())
                            .color(if read { muted() } else { ink() }),
                        text(by.join(" · ")).size(12).color(faint()),
                    ]
                    .spacing(2)
                    .width(Fill),
                    Some(open)
                )
                .radius(6.0),
                right,
            ]
            .spacing(12)
            .align_y(Alignment::Center);
            let entry = mouse_area(
                container(line)
                    .padding([8, 12])
                    .width(Fill)
                    .style(|_| card_style(surface())),
            )
            .on_press(reader(ReaderAction::Open { id, key }))
            .interaction(iced::mouse::Interaction::Pointer);
            // A volume's chapters, under it.
            rows = rows.push(if child {
                row![space().width(28), entry].into()
            } else {
                Element::from(entry)
            });
        }
        let mut c = column![section(
            a.book_list_title(id),
            (!note.is_empty()).then_some(note),
        )]
        .spacing(12);
        for n in notes {
            c = c.push(n);
        }
        c = c.push(top.wrap().vertical_spacing(8)).push(rows);
        if let Some(n) = nowhere {
            c = c.push(weak(n));
        }
        if let Some(s) = in_library {
            c = c.push(weak(a.folder_hint(id, &s.folder)));
        }
        c.into()
    }

    /// Its volumes as torrents (Nyaa's literature; Sukebei's for 18+ ones),
    /// to choose files from.
    fn volumes<'a>(&'a self, mp: &'a MangaPage) -> Element<'a, Message> {
        let v = &mp.volumes;
        let site = if mp.media.adult { "Sukebei" } else { "Nyaa" };
        let search = row![
            field("Search for volumes", &v.query)
                .on_input(|q| edit(move |g| {
                    if let Page::Manga(mp) = &mut g.app.page {
                        mp.volumes.query = q.clone();
                    }
                }))
                .on_submit(manga(MangaAction::SearchVolumes))
                .width(if compact() {
                    Fill
                } else {
                    iced::Length::Fixed(420.0)
                }),
            secondary(
                if v.loading { "Searching…" } else { "Search" },
                (!v.loading).then(|| manga(MangaAction::SearchVolumes)),
            ),
        ]
        .spacing(10)
        .align_y(Alignment::Center);
        let mut c = column![
            section("Volumes", Some(format!("torrents on {site} · not seeded"))),
            search
        ]
        .spacing(12);
        let (shown, said) = self.app.volume_rows(mp);
        if let Some(e) = &v.error {
            c = c.push(error_text(format!("Couldn't search {site}: {e}")));
        } else if v.searched && !v.loading && v.results.is_empty() {
            c = c.push(weak(format!("No results on {site} for “{}”.", v.query)));
        } else if let Some(said) = said {
            c = c.push(weak(said));
        }
        let mut rows = Column::new().spacing(4);
        for row in shown {
            let (i, item, facts) = (row.index, row.item, row.facts);
            rows = rows.push(
                container(
                    row![
                        column![
                            text(clip(&item.title, 110))
                                .size(14)
                                .font(medium())
                                .color(ink()),
                            text(facts).size(12).color(faint()),
                        ]
                        .spacing(2)
                        .width(Fill),
                        small("Choose files…", Some(manga(MangaAction::ChooseVolume(i)))),
                    ]
                    .spacing(12)
                    .align_y(Alignment::Center),
                )
                .padding([8, 12])
                .width(Fill)
                .style(|_| card_style(surface())),
            );
        }
        c.push(rows).into()
    }

    // ── The manga library ─────────────────────────────────────────────

    pub(super) fn manga_library_page(&self) -> Element<'_, Message> {
        let a = &self.app;
        // Manga, or novels: each its own of the library.
        let kind = a.kind();
        let noun = kind.name().to_lowercase();
        let mut order: Vec<&MangaSeries> = (a.manga.library.series.iter())
            .filter(|s| s.kind() == kind)
            .collect();
        order.sort_by(|x, y| y.added.cmp(&x.added).then(x.title().cmp(y.title())));
        let title = page_title("Library", format!("{} {noun}", order.len()));
        if order.is_empty() {
            let empty = column![
                text(format!("Your {noun} library is empty"))
                    .size(22)
                    .font(bold())
                    .color(ink()),
                weak(if kind == MediaKind::Novel {
                    "Find light novels and web novels in Discover or Search, then add them to your \
                     library."
                } else {
                    "Find manga, manhwa and manhua in Discover or Search, then add them to your \
                     library."
                }),
                gap(8.0),
                primary(format!("✦  Discover {noun}"), Some(act(Action::GoDiscover))),
            ]
            .spacing(8)
            .align_x(Alignment::Center);
            return page(column![
                title,
                container(empty).center_x(Fill).padding([120, 0])
            ]);
        }
        let search = field(
            if kind == MediaKind::Novel {
                "Search your novels"
            } else {
                "Search your manga"
            },
            &self.lib_search,
        )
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
            .filter(|s| search.is_empty() || s.title().to_lowercase().contains(&search));
        if !studio() {
            let grid = tiles::posters(cards.map(|s| self.manga_poster(s)), true);
            let chips = (a.tracking.any() || adult_tab || typed).then(|| tiles::choices(chips));
            return tiles::library(header, None, chips, grid);
        }
        let grid = Row::with_children(cards.map(|s| self.manga_card(s)))
            .spacing(if compact() { POSTER_GAP } else { 24.0 })
            .wrap()
            .vertical_spacing(if compact() { 18 } else { 28 });
        let mut body = column![header, gap(24.0)];
        if a.tracking.any() || adult_tab || typed {
            body = body.push(chips.wrap().vertical_spacing(8)).push(gap(18.0));
        }
        page(body.push(grid))
    }

    /// The same as [`Gui::manga_card`], for a theme to draw.
    fn manga_poster<'a>(&'a self, s: &'a MangaSeries) -> Poster<'a> {
        let a = &self.app;
        let id = s.anilist_id;
        let details = s.details.as_ref();
        let entry = a.tracking.shown_of(MediaKind::Manga, id);
        let read = entry.map_or(0, |e| e.progress);
        let total = s.chapter_count();
        let meta = match total {
            Some(t) if read > 0 => format!("{read} of {} read", crate::app::counted(t, "chapter")),
            None if read > 0 => format!("{} read", crate::app::counted(read, "chapter")),
            Some(t) => format!("{} · {}", s.kind_name(), crate::app::counted(t, "chapter")),
            None => s.kind_name().to_owned(),
        };
        Poster {
            art: self.images.get(
                s.cover
                    .as_deref()
                    .or(details.and_then(|d| d.cover.as_deref())),
            ),
            title: s.title(),
            native: details.and_then(|d| d.native.as_deref()),
            tags: entry
                .map(|e| {
                    let name = e.status.label(MediaKind::Manga).to_owned();
                    (name, status_color(e.status))
                })
                .into_iter()
                .collect(),
            marks: Vec::new(),
            progress: match total {
                Some(t) if t > 0 => read as f32 / t as f32,
                _ => 0.0,
            },
            lines: vec![(meta, muted())],
            under: (a.tracking.any() && !compact()).then(|| self.list_pickers(id, true)),
            open: manga(MangaAction::OpenSaved(id)),
        }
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
                        .font(semi())
                        .color(Color::WHITE),
                )
                .padding([3, 9])
                .style(move |_| pill(color.scale_alpha(0.92))),
            );
        }
        let total = s.chapter_count();
        let meta = match (entry.map(|e| e.progress), total) {
            (Some(p), Some(t)) if p > 0 => {
                format!("{p} of {} read", crate::app::counted(t, "chapter"))
            }
            (Some(p), None) if p > 0 => format!("{} read", crate::app::counted(p, "chapter")),
            (_, Some(t)) => format!("{} · {}", s.kind_name(), crate::app::counted(t, "chapter")),
            (_, None) => s.kind_name().to_owned(),
        };
        let mut card = column![
            nav::tap(
                column![
                    stack![picture(cover, w, h, 12.0), over],
                    space().height(10),
                    text(clip(s.title(), if small { 28 } else { 34 }))
                        .size(if small { 13 } else { 14 })
                        .font(semi())
                        .color(ink())
                        .height(if small { 34 } else { 38 }),
                    text(meta).size(if small { 11 } else { 12 }).color(muted()),
                ],
                manga(MangaAction::OpenSaved(id))
            )
            .radius(12.0),
        ]
        .width(w)
        .spacing(6);
        if a.tracking.any() && !small {
            card = card.push(self.list_pickers(id, true));
        }
        card.into()
    }
}
