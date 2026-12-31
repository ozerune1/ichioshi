//! The sidebar and the library page: your series as posters, with what's
//! next to watch.

use iced::widget::{Column, Row, button, column, container, row, scrollable, space, stack};
use iced::{Alignment, Background, Border, Color, Element, Fill, Shadow, Vector, gradient};

use super::{Filter, Gui, Message, act, edit, nav};
use crate::app::storage_ui::StorageAction;
use crate::app::watching::{PlayerAction, clock, up_next};
use crate::app::{Action, EngineState, Origin, Page, fmt_bytes};
use crate::library::Series;
use crate::media::MediaKind;
use crate::tracking::{Change, Status};

use super::look::Look;
use super::skin::{self, Part};
use super::style::*;
use super::tiles::{self, Next, Poster};

/// A list status to pick (or "Add to list"), named for its kind ("Plan
/// to read"); or taking it off the lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum StatusChoice {
    Add,
    Is(Status, MediaKind),
    Remove(&'static str),
}

impl std::fmt::Display for StatusChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Add => "Add to list",
            Self::Is(s, kind) => s.label(*kind),
            Self::Remove(label) => label,
        })
    }
}

/// A score to pick (0: none); `short` leaves out its word.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ScoreChoice {
    pub n: u8,
    pub short: bool,
}

impl std::fmt::Display for ScoreChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match (self.n, self.short) {
            (0, true) => f.write_str("★ –"),
            (0, false) => f.write_str("No score"),
            (n, true) => write!(f, "★ {n}"),
            (n, false) => write!(f, "★ {n} · {}", crate::tracking::score_word(u32::from(n))),
        }
    }
}

pub(super) fn change(id: u64, change: Change) -> Message {
    act(Action::Tracking(
        crate::app::tracking_ui::TrackingAction::Change { id, change },
    ))
}

/// A type to show in the library (or all), as its menu lists it.
#[derive(Debug, Clone, PartialEq)]
struct TypePick {
    value: Option<String>,
    label: String,
}

impl std::fmt::Display for TypePick {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.label)
    }
}

impl Gui {
    // ── Sidebar ───────────────────────────────────────────────────────

    /// The sidebar's pages. (In a theme's small picture, the library's open.)
    fn sidebar_places(&self) -> Vec<(&'static str, &'static str, Option<String>, bool, Message)> {
        let mut places = self.places();
        if super::look::miniature() {
            for (_, name, _, open, _) in &mut places {
                *open = *name == "Library";
            }
        }
        places
    }

    /// Where the app's pages are: (icon, name, badge, is it this one, go).
    pub(super) fn places(
        &self,
    ) -> Vec<(&'static str, &'static str, Option<String>, bool, Message)> {
        let page = &self.app.page;
        let in_library = |id: u64| self.app.library.find(id).is_some();
        let came_from = |o: Origin| matches!(page, Page::Anime(ap) if ap.origin == o);
        let manga_from = |o: Origin| matches!(page, Page::Manga(mp) if mp.origin == o);
        let manga_saved = |id: u64| self.app.manga.library.find(id).is_some();
        // (The library's calendar, and what's opened from it, too.)
        let on_library = match page {
            Page::Home | Page::Calendar => true,
            Page::Anime(ap) => {
                ap.opened_from_library()
                    || ap.origin == Origin::Calendar
                    || (ap.origin == Origin::Results && in_library(ap.anime.anilist_id))
            }
            Page::Manga(mp) => {
                matches!(mp.origin, Origin::Library | Origin::Calendar)
                    || (mp.origin == Origin::Results && manga_saved(mp.media.id))
            }
            Page::Vn(p) => matches!(p.origin, Origin::Library | Origin::Calendar),
            _ => false,
        };
        let on_discover = matches!(page, Page::Discover)
            || came_from(Origin::Discover)
            || manga_from(Origin::Discover)
            || matches!(page, Page::Vn(p) if !matches!(p.origin, Origin::Library | Origin::Calendar));
        let on_search = match page {
            Page::Results | Page::Files(_) => true,
            Page::Anime(ap) => ap.origin == Origin::Results && !in_library(ap.anime.anilist_id),
            Page::Manga(mp) => mp.origin == Origin::Results && !manga_saved(mp.media.id),
            _ => false,
        };
        let active = self.app.active_downloads();
        let playlist = self.app.playlist.items.len();
        let anime = self.app.kind() == MediaKind::Anime;
        let mut places = vec![
            (
                "▦",
                "Library",
                anime.then(|| self.app.shown_series().count().to_string()),
                on_library,
                act(Action::GoLibrary),
            ),
            ("✦", "Discover", None, on_discover, act(Action::GoDiscover)),
            (
                "↓",
                "Downloads",
                (active > 0).then(|| active.to_string()),
                matches!(page, Page::Downloads),
                act(Action::GoDownloads),
            ),
            (
                "⌕",
                "Search",
                None,
                on_search,
                edit(|g| {
                    g.app.cancel_listing();
                    g.app.page = Page::Results;
                }),
            ),
            (
                "◎",
                "Watch party",
                // (How many are in it; or what's been said since you looked.)
                match self.app.party_unread() {
                    0 => self.app.party_size().map(|n| n.to_string()),
                    n => Some(format!("{n} new")),
                },
                matches!(page, Page::Party),
                edit(|g| {
                    g.app.cancel_listing();
                    g.app.page = Page::Party;
                }),
            ),
            (
                "≡",
                "Playlist",
                (playlist > 0).then(|| playlist.to_string()),
                matches!(page, Page::Playlist(_)),
                act(Action::OpenPlaylist),
            ),
            (
                "⬒",
                "Storage",
                None,
                matches!(page, Page::Storage(_)),
                act(Action::Storage(StorageAction::Open)),
            ),
            (
                "⚙",
                "Settings",
                None,
                matches!(page, Page::Settings),
                edit(|g| {
                    g.app.cancel_listing();
                    g.app.page = Page::Settings;
                }),
            ),
        ];
        // The playlist is anime's (a watch party reads manga and novels
        // too; the calendar's in the library).
        if !anime {
            places.retain(|p| p.1 != "Playlist");
        }
        places
    }

    /// Anime or manga: side by side, the one shown standing out.
    fn kind_switch(&self) -> Element<'_, Message> {
        let now = self.app.kind();
        let mut r = Row::new().spacing(4);
        for kind in MediaKind::ALL {
            let on = kind == now;
            if !studio() {
                let part = Part::Side(on);
                let b = button(
                    container(
                        text(kind.short_name())
                            .size(13)
                            .font(semi())
                            .color(skin::part_ink(part))
                            .wrapping(text::Wrapping::None),
                    )
                    .center_x(Fill),
                )
                .width(Fill)
                .padding([7, 0])
                .on_press(act(Action::SetKind(kind)));
                r = r.push(shaped(b, part, true));
                continue;
            }
            r = r.push(
                button(
                    container(text(kind.short_name()).size(13).font(semi()).color(if on {
                        ink()
                    } else {
                        muted()
                    }))
                    .center_x(Fill),
                )
                .width(Fill)
                .padding([6, 0])
                .on_press(act(Action::SetKind(kind)))
                .style(move |_, status| {
                    let hover = matches!(status, button::Status::Hovered);
                    button::Style {
                        background: Some(fill_color(if on {
                            accent().scale_alpha(0.22)
                        } else if hover {
                            surface2()
                        } else {
                            Color::TRANSPARENT
                        })),
                        text_color: ink(),
                        border: rounded(7.0),
                        ..button::Style::default()
                    }
                }),
            );
        }
        if !studio() {
            // (Joined up, where they aren't in a box.)
            let joined = matches!(
                super::look::now(),
                Look::Terminal | Look::BigType | Look::MangaNight
            );
            let r = r.spacing(if joined { 0 } else { 3 });
            return super::paint::dressed(container(r).padding(if joined { 3 } else { 4 }))
                .under(|r, b, _| skin::part(r, b, Part::Switch, false))
                .layered()
                .into();
        }
        container(r)
            .padding(3)
            .width(Fill)
            .style(|_| container::Style {
                background: Some(fill_color(surface())),
                border: rounded(10.0),
                ..Default::default()
            })
            .into()
    }

    pub(super) fn sidebar(&self) -> Element<'_, Message> {
        if !studio() {
            return self.themed_sidebar();
        }
        let nav = |icon: &'static str,
                   label: &'static str,
                   badge: Option<String>,
                   active: bool,
                   to: Message| {
            let mut r = row![
                text(icon)
                    .size(15)
                    .width(20)
                    .color(if active { accent() } else { muted() }),
                text(label)
                    .size(14)
                    .font(if active { semi() } else { medium() })
                    .color(if active { ink() } else { muted() }),
                space::horizontal(),
            ]
            .spacing(10)
            .align_y(Alignment::Center);
            if let Some(b) = badge {
                r = r.push(
                    container(text(b).size(11).font(semi()).color(ink()))
                        .padding([1, 7])
                        .style(|_| pill(surface2())),
                );
            }
            button(r)
                .width(Fill)
                .padding([9, 12])
                .on_press(to)
                .style(move |_, status| {
                    let hover = matches!(status, button::Status::Hovered | button::Status::Pressed);
                    button::Style {
                        background: Some(fill_color(if active {
                            accent().scale_alpha(0.14)
                        } else if hover {
                            surface()
                        } else {
                            Color::TRANSPARENT
                        })),
                        text_color: ink(),
                        border: rounded(8.0),
                        ..button::Style::default()
                    }
                })
        };
        let logo = row![
            iced::widget::svg(iced::widget::svg::Handle::from_memory(super::ICON_SVG))
                .width(30)
                .height(30),
            column![
                text("Ichioshi").size(16).font(bold()).color(ink()),
                text(match self.app.kind() {
                    MediaKind::VisualNovel => "visual novel library".to_owned(),
                    k => format!("{} library", k.key()),
                })
                .size(11)
                .color(faint())
            ],
        ]
        .spacing(10)
        .align_y(Alignment::Center);

        let (accounts, status) = self.status_box();
        // A newer Ichioshi: to Settings, where it's installed.
        let update: Element<'_, Message> = match self.app.update.release() {
            Some(r) if r.is_newer() => column![
                space().height(12),
                small(
                    format!("⬆  Update to {}", r.version),
                    Some(edit(|g| {
                        g.app.cancel_listing();
                        g.app.page = Page::Settings;
                    }))
                ),
            ]
            .into(),
            _ => space().into(),
        };

        let content =
            column![
                logo,
                update,
                space().height(18),
                self.kind_switch(),
                space().height(18),
                label("Browse"),
                space().height(4),
                Column::with_children(self.sidebar_places().into_iter().map(
                    |(icon, name, badge, active, to)| nav(icon, name, badge, active, to).into()
                ))
                .spacing(2),
                space::vertical(),
                accounts,
                space().height(14),
                status,
            ]
            .spacing(2)
            .padding([20, 16]);
        container(content)
            .width(236)
            .height(Fill)
            .style(|_| fill(bars()))
            .into()
    }

    /// The sidebar, a theme's way: the same things in the same places.
    fn themed_sidebar(&self) -> Element<'_, Message> {
        let look = super::look::now();
        let couch = look == Look::Console;
        let iconless = matches!(
            look,
            Look::LightsOut | Look::Terminal | Look::BigType | Look::Magazine
        );
        let roomy = window_height() > 780.0;
        // A name's size, and the room above and below it.
        let (size, pad) = match look {
            Look::Magazine => (22, 6),
            Look::BigType => (23, 9),
            Look::LightsOut | Look::Study => (16, 9),
            Look::Festival => (18, 8),
            Look::Terminal => (14, 8),
            Look::Sumi | Look::Quest => (16, 9),
            _ => (15, 10),
        };
        let pad = if roomy { pad } else { (pad - 3).max(4) };
        let item = |icon: &'static str,
                    name: &'static str,
                    badge: Option<String>,
                    active: bool,
                    to: Message| {
            let part = Part::Nav(active);
            let c = skin::part_ink(part);
            let font = match look {
                Look::Sumi | Look::BigType | Look::Magazine | Look::Festival => display(),
                Look::Quest => regular(),
                _ if active => semi(),
                _ => medium(),
            };
            if couch {
                let label = container(
                    column![
                        text(icon).size(22).color(c),
                        text(name).size(12).font(font).color(c)
                    ]
                    .spacing(2)
                    .align_x(Alignment::Center),
                )
                .center_x(Fill);
                // (How many, on its corner.)
                let label: Element<'_, Message> = match badge.filter(|_| name != "Library") {
                    Some(b) => stack![
                        label,
                        container(
                            container(text(b).size(11).font(bold()).color(Color::WHITE))
                                .padding([1, 7])
                                .style(|_| pill(Color::from_rgb8(0xc9, 0x26, 0x40)))
                        )
                        .align_x(Alignment::End)
                        .width(Fill)
                        .padding([0, 14])
                    ]
                    .into(),
                    None => label.into(),
                };
                return shaped(
                    button(label).width(Fill).padding([pad, 0]).on_press(to),
                    part,
                    true,
                );
            }
            // (Room for a mark in front, where a theme draws one.)
            let before = match look {
                Look::Quest => 20,
                Look::LightsOut => 10,
                Look::Magazine if active => 12,
                _ => 0,
            };
            let mut r = Row::new().spacing(11).align_y(Alignment::Center);
            if before > 0 {
                r = r.push(space().width(before));
            }
            if !iconless && look != Look::Quest {
                let c = if active || look == Look::Hifi {
                    c
                } else {
                    c.scale_alpha(0.8)
                };
                r = r.push(text(icon).size(15).width(20).color(c));
            }
            // (Terminal's prompt, before the one that's open.)
            if look == Look::Terminal {
                let mark = if active { ">" } else { " " };
                r = r.push(text(mark).size(size).font(font).color(c));
            }
            r = r
                .push(
                    text(name)
                        .size(size)
                        .font(font)
                        .color(c)
                        .wrapping(text::Wrapping::None),
                )
                .push(space::horizontal());
            if let Some(b) = badge {
                r = r.push(text(b).size(13).font(semi()).color(c));
            }
            // (Hi-fi's lamp.)
            if look == Look::Hifi {
                r = r.push(space().width(16));
            }
            shaped(
                button(r).width(Fill).padding([pad, 12]).on_press(to),
                part,
                true,
            )
        };
        let name_size = match look {
            Look::Magazine => 34.0,
            Look::BigType | Look::Vhs | Look::Study => 25.0,
            Look::Quest | Look::Neon | Look::Festival => 23.0,
            Look::Terminal => 15.0,
            _ => 20.0,
        };
        let mark = || {
            iced::widget::svg(iced::widget::svg::Handle::from_memory(super::ICON_SVG))
                .width(if couch { 44 } else { 32 })
                .height(if couch { 44 } else { 32 })
        };
        let quiet = Color {
            a: 0.8,
            ..skin::part_ink(Part::Nav(false))
        };
        let kind = match self.app.kind() {
            MediaKind::VisualNovel => "visual novel library".to_owned(),
            k => format!("{} library", k.key()),
        };
        let logo: Element<'_, Message> = if couch {
            container(mark()).center_x(Fill).into()
        } else {
            let name = if look == Look::Terminal {
                text("ichioshi ~/library")
                    .size(name_size)
                    .font(bold())
                    .color(accent())
                    .into()
            } else {
                title_text("Ichioshi", name_size, false)
            };
            let words = column![name]
                .push((look != Look::Terminal).then(|| text(kind).size(12).color(quiet)));
            if iconless {
                words.into()
            } else {
                row![mark(), words]
                    .spacing(11)
                    .align_y(Alignment::Center)
                    .into()
            }
        };
        let (accounts, status) = self.status_box();
        let update = self.app.update.release().filter(|r| r.is_newer()).map(|r| {
            small(
                format!("⬆  Update to {}", r.version),
                Some(edit(|g| {
                    g.app.cancel_listing();
                    g.app.page = Page::Settings;
                })),
            )
        });
        let between = match look {
            Look::Hifi => 7,
            Look::Neon => 5,
            Look::Cockpit | Look::Mochi => 4,
            Look::BigType | Look::Terminal => 0,
            _ => 2,
        };
        let places = Column::with_children(
            self.sidebar_places()
                .into_iter()
                .map(|(icon, name, badge, active, to)| item(icon, name, badge, active, to)),
        )
        .spacing(between);
        let mut c = column![logo].push(update).spacing(16);
        c = c.push(if couch {
            // (Four don't fit side by side in it: one under another.)
            self.kind_stack()
        } else {
            self.kind_switch()
        });
        c = c.push(places).push(space::vertical());
        c = if couch {
            c.push(self.narrow_status())
        } else {
            c.push(accounts).push(status)
        };
        let d = desk();
        let pad = match look {
            Look::Quest => [24, 22],
            Look::Study => [28, 24],
            Look::Festival => [44, 18],
            Look::Magazine | Look::LightsOut => [28, 24],
            Look::Console => [16, 8],
            Look::Glass | Look::Mochi => [24, 18],
            Look::BigType => [18, 14],
            _ => [22, 18],
        };
        // (Its own height, scrolled in a window too low for all of it.)
        let inside = container(c.padding(pad)).width(d.sidebar).height(Fill);
        let lit = self.lit();
        let height = window_height();
        let panel = super::paint::dressed(inside)
            .under(move |r, b, _| {
                // (The window it's in: not at 0, 0 in a theme's small picture.)
                let float = desk().float;
                let outer = super::paint::rect(b.x - float, b.y - float, window_width(), height);
                skin::sidebar(r, b, outer, lit.as_ref());
            })
            .layered();
        container(panel)
            .padding(iced::Padding {
                top: d.float,
                right: 0.0,
                bottom: d.float,
                left: d.float,
            })
            .height(Fill)
            .into()
    }

    /// The kinds, one under another (for a narrow sidebar).
    fn kind_stack(&self) -> Element<'_, Message> {
        let now = self.app.kind();
        let list = MediaKind::ALL.into_iter().map(|kind| {
            let part = Part::Side(kind == now);
            shaped(
                button(
                    container(
                        text(kind.short_name())
                            .size(12)
                            .font(bold())
                            .color(skin::part_ink(part)),
                    )
                    .center_x(Fill),
                )
                .width(Fill)
                .padding([5, 0])
                .on_press(act(Action::SetKind(kind))),
                part,
                true,
            )
        });
        Column::with_children(list).spacing(2).into()
    }

    /// The lists you're signed in to, and how downloading is (the torrent
    /// engine, the VPN, a Drive upload, the library's size).
    pub(super) fn status_box(&self) -> (Element<'_, Message>, Element<'_, Message>) {
        let mut accounts = Column::new().spacing(6);
        let names = signed_in_as(&self.app.tracking.config);
        if !names.is_empty() {
            accounts = accounts.push(label("Lists"));
            for a in names {
                accounts = accounts.push(
                    row![dot(green()), text(a).size(12).color(muted())]
                        .spacing(8)
                        .align_y(Alignment::Center),
                );
            }
        }
        let (episodes, _) = self.app.shown_episodes();
        let (color, state) = self.engine_line();
        let mut lines = column![
            row![dot(color), text(state).size(12).color(muted())]
                .spacing(8)
                .align_y(Alignment::Center),
        ]
        .spacing(4);
        // Torrents here, over the VPN: how it is.
        let a = &self.app;
        if !a.debrid.config.enabled && a.vpn.config.enabled && !matches!(a.engine, EngineState::Off)
        {
            use crate::vpn::{Port, Status};
            let (color, line) = match a.vpn.monitor.status() {
                Status::Off => (muted(), String::new()),
                Status::Checking => (muted(), "VPN: checking…".to_owned()),
                Status::Down { .. } => (gold(), "VPN: not connected".to_owned()),
                Status::Up {
                    interface,
                    port: Port::Open(p),
                    ..
                } => (green(), format!("VPN: {interface} · port {p}")),
                Status::Up { interface, .. } => (green(), format!("VPN: {interface}")),
            };
            if !line.is_empty() {
                lines = lines.push(
                    row![dot(color), text(line).size(12).color(muted())]
                        .spacing(8)
                        .align_y(Alignment::Center),
                );
            }
        }
        // An upload to Google Drive keeps going on every page.
        if let Some(p) = self.app.drive.upload_progress() {
            let left = self.app.drive.upload_time_left().unwrap_or_default();
            lines = lines.push(
                column![
                    text(format!("Uploading to Drive · {:.0}%", p * 100.0))
                        .size(12)
                        .color(ink()),
                    bar(p, accent(), 4.0),
                    text(left).size(11).color(faint()),
                ]
                .spacing(4),
            );
        }
        lines = lines.push(
            text(format!(
                "{} in your library",
                crate::app::counted(episodes, "episode")
            ))
            .size(11)
            .color(faint()),
        );
        let status = container(lines)
            .padding(12)
            .width(Fill)
            .style(|_| card_style(surface()));
        (accounts.into(), status.into())
    }

    /// How downloading is, for a sidebar too narrow for the box of it.
    fn narrow_status(&self) -> Element<'_, Message> {
        let (color, state) = self.engine_line();
        let line = |s: String, c: Color| text(s).size(11).color(c).width(Fill).center();
        let mut lines = column![dot(color), line(state, muted())]
            .spacing(5)
            .align_x(Alignment::Center);
        if let Some(p) = self.app.drive.upload_progress() {
            let done = format!("Uploading to Drive · {:.0}%", p * 100.0);
            let left = self.app.drive.upload_time_left().unwrap_or_default();
            lines = lines
                .push(line(done, ink()))
                .push(bar(p, accent(), 4.0))
                .push(line(left, faint()));
        }
        lines.into()
    }

    /// How downloading is: the torrent engine, the VPN, a debrid service.
    fn engine_line(&self) -> (Color, String) {
        let a = &self.app;
        // The one time anything's seeded: to a watch party's members.
        if !a.party.share.seeding.is_empty() {
            return (accent(), "Sharing the episode with your party".into());
        }
        if let Some(service) = a.debrid.service() {
            return (accent(), format!("Downloads via {service}"));
        }
        let local = !a.debrid.config.enabled;
        match &a.engine {
            EngineState::Off => (muted(), "Ready · not seeding".into()),
            EngineState::WaitingForVpn(_) => (gold(), "Connecting to the VPN…".into()),
            EngineState::Ready(_) if local && a.vpn.waiting.is_some() => {
                (gold(), "Torrents are waiting for the VPN".into())
            }
            EngineState::Starting => (gold(), "Starting the torrent engine…".into()),
            EngineState::Ready(_) if a.vpn.config.enabled => {
                (green(), "Ready · using the VPN".into())
            }
            EngineState::Ready(_) => (green(), "Ready · not seeding".into()),
            EngineState::Failed(_) => (red(), "The torrent engine failed".into()),
        }
    }

    // ── Library ───────────────────────────────────────────────────────

    /// The library of the kind shown, under the switch to its calendar.
    pub(super) fn library_page(&self) -> Element<'_, Message> {
        let library = match self.app.kind() {
            MediaKind::VisualNovel => self.vn_library_page(),
            MediaKind::Manga | MediaKind::Novel => self.manga_library_page(),
            MediaKind::Anime => self.anime_library_page(),
        };
        let library = match self.list_trouble_line() {
            Some(line) if self.app.kind() != MediaKind::VisualNovel => {
                let margin = iced::Padding {
                    top: 12.0,
                    right: side(),
                    bottom: 0.0,
                    left: side(),
                };
                column![container(line).padding(margin).width(Fill), library].into()
            }
            _ => library,
        };
        self.under_library_switch(library, false)
    }

    /// Changes that haven't got to your lists: what's wrong, and trying
    /// again.
    fn list_trouble_line(&self) -> Option<Element<'_, Message>> {
        let said = self.app.list_trouble()?;
        let buttons = row![
            small(
                "Try again",
                Some(act(Action::Tracking(
                    crate::app::tracking_ui::TrackingAction::Retry(None)
                )))
            ),
            link(
                "Details",
                Some(edit(|g| {
                    g.app.page = Page::Settings;
                    g.settings_section = Some(super::phone::Section::Lists);
                }))
            ),
        ]
        .spacing(10)
        .align_y(Alignment::Center);
        let said = text(format!("⚠ {said}")).size(13).color(gold());
        Some(if compact() {
            column![said, buttons].spacing(8).into()
        } else {
            row![said, buttons]
                .spacing(14)
                .align_y(Alignment::Center)
                .into()
        })
    }

    fn anime_library_page(&self) -> Element<'_, Message> {
        let a = &self.app;
        let mut order: Vec<&Series> = a.shown_series().collect();
        let (episodes, bytes) = a.shown_episodes();
        let top_line: Element<'_, Message> = if a.servers_mode() {
            self.servers_line()
        } else {
            row![
                weak("Languages"),
                text(a.settings.prefs.summary())
                    .size(13)
                    .font(semi())
                    .color(ink()),
                link("Change…", Some(act(Action::OpenLanguages))),
            ]
            .spacing(8)
            .align_y(Alignment::Center)
            .into()
        };
        let title = page_title(
            "Library",
            format!(
                "{} series · {} · {}",
                order.len(),
                crate::app::counted(episodes, "episode"),
                fmt_bytes(bytes)
            ),
        );
        let search = field("Search your library", &self.lib_search)
            .on_input(|s| edit(move |g| g.lib_search = s.clone()));
        // A phone's: one above the other.
        let header: Element<'_, Message> = if compact() {
            column![title, top_line, search].spacing(10).into()
        } else {
            row![
                title,
                space::horizontal(),
                column![top_line, search.width(320)]
                    .spacing(8)
                    .align_x(Alignment::End),
            ]
            .align_y(Alignment::End)
            .into()
        };

        if order.is_empty() && a.servers_mode() {
            return page(column![
                header,
                iced::widget::container(self.servers_empty())
                    .center_x(Fill)
                    .padding([120, 0])
            ]);
        }
        if order.is_empty() {
            let empty = column![
                text("Your library is empty")
                    .size(22)
                    .font(bold())
                    .color(ink()),
                weak("Search for an anime, then add it or download episodes."),
                weak(
                    "Ichioshi uses SeaDex's top picks (releases.moe), or the best-ranked release \
                     group on Nyaa for anime SeaDex doesn't cover."
                ),
                gap(8.0),
                primary(
                    "⌕  Search for an anime",
                    Some(edit(|g| g.app.page = Page::Results))
                ),
            ]
            .spacing(8)
            .align_x(Alignment::Center);
            return page(column![
                header,
                container(empty).center_x(Fill).padding([120, 0])
            ]);
        }

        order.sort_by(|x, y| y.added.cmp(&x.added).then(x.title().cmp(y.title())));

        // Filters by list status, when there are lists; 18+ series, when
        // they're kept off them; and by type.
        let adult_tab =
            a.adult_on() && !a.settings.adult_lists && order.iter().any(|s| s.is_adult());
        let filter = match self.filter {
            Filter::Adult if !adult_tab => Filter::All,
            Filter::Only(_) if !a.tracking.any() => Filter::All,
            f => f,
        };
        let type_of = |s: &Series| {
            s.format
                .clone()
                .or_else(|| s.details.as_ref().and_then(|d| d.format.clone()))
        };
        let mut types: Vec<(String, usize)> = Vec::new();
        for s in &order {
            if let Some(t) = type_of(s) {
                match types.iter_mut().find(|(x, _)| *x == t) {
                    Some((_, n)) => *n += 1,
                    None => types.push((t, 1)),
                }
            }
        }
        let at = |t: &str| {
            crate::browse::FORMATS
                .iter()
                .position(|(_, f)| *f == t)
                .unwrap_or(usize::MAX)
        };
        types.sort_by_key(|(t, _)| at(t));
        let lib_type = self
            .lib_type
            .clone()
            .filter(|t| types.iter().any(|(x, _)| x == t));
        let mut chips = Row::new().spacing(8).align_y(Alignment::Center);
        if a.tracking.any() || adult_tab {
            chips = chips.push(chip(
                format!("All  {}", order.len()),
                filter == Filter::All,
                Some(edit(|g| g.filter = Filter::All)),
            ));
        }
        if a.tracking.any() {
            let status_of = |s: &Series| a.tracking.shown(s.anilist_id).map(|e| e.status);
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
                    format!("{}  {n}", st.name()),
                    filter == Filter::Only(st),
                    Some(edit(move |g| g.filter = Filter::Only(st))),
                ));
            }
        }
        if adult_tab {
            let n = order.iter().filter(|s| s.is_adult()).count();
            chips = chips.push(chip(
                format!("Hentai  {n}"),
                filter == Filter::Adult,
                Some(edit(|g| g.filter = Filter::Adult)),
            ));
        }
        let typed = types.len() > 1;
        if typed {
            let mut picks = vec![TypePick {
                value: None,
                label: "All types".into(),
            }];
            picks.extend(types.iter().map(|(t, n)| TypePick {
                value: Some(t.clone()),
                label: format!("{}  {n}", crate::browse::format_name(t)),
            }));
            let now = picks.iter().find(|p| p.value == lib_type).cloned();
            chips = chips.push(dropdown(picks, now, |p: TypePick| {
                edit(move |g| g.lib_type = p.value.clone())
            }));
        }

        // Continue watching: series being watched, with what's next.
        let mut shelf = Row::new().spacing(16);
        let mut themed = Vec::new();
        let mut shelved = 0;
        for s in &order {
            let watching = a
                .tracking
                .shown(s.anilist_id)
                .is_some_and(|e| matches!(e.status, Status::Watching | Status::Rewatching))
                || (!a.tracking.any() && s.watched.values().any(|w| !w.done));
            if !watching {
                continue;
            }
            let disk = a.all_here(s.anilist_id);
            if let Some(next) = up_next(s, disk.iter().copied(), a.list_progress(s.anilist_id)) {
                if !studio() {
                    themed.push(self.next_up(s, next));
                    continue;
                }
                // (With a controller, the focus starts on the first.)
                let card = self.continue_card(s, next);
                shelf = shelf.push(if shelved == 0 { nav::start(card) } else { card });
                shelved += 1;
            }
        }

        let search = self.lib_search.to_lowercase();
        let cards = order
            .into_iter()
            .filter(|s| match filter {
                Filter::All => true,
                Filter::Only(st) => a.tracking.shown(s.anilist_id).map(|e| e.status) == Some(st),
                Filter::Adult => s.is_adult(),
            })
            .filter(|s| lib_type.is_none() || type_of(s) == lib_type)
            .filter(|s| search.is_empty() || s.title().to_lowercase().contains(&search));
        if !studio() {
            let grid = tiles::posters(cards.map(|s| self.library_poster(s)), true);
            let chips = (a.tracking.any() || adult_tab || typed).then(|| tiles::choices(chips));
            let shelf = (!themed.is_empty()).then(|| tiles::shelf(themed));
            return tiles::library(header, shelf, chips, grid);
        }
        let grid = Row::with_children(cards.map(|s| self.cover_card(s)))
            .spacing(if compact() { POSTER_GAP } else { 24.0 })
            .wrap()
            .vertical_spacing(if compact() { 18 } else { 28 });

        let mut body = column![header, gap(24.0)];
        if shelved > 0 {
            body = body
                .push(section("Continue watching", None))
                .push(
                    scrollable(shelf).direction(scrollable::Direction::Horizontal(
                        scrollable::Scrollbar::new().width(4).scroller_width(4),
                    )),
                );
            body = body.push(gap(26.0));
        }
        if a.tracking.any() || adult_tab || typed {
            body = body.push(chips.wrap().vertical_spacing(8)).push(gap(18.0));
        }
        page(body.push(grid))
    }

    /// The same as [`Gui::cover_card`], for a theme to draw.
    fn library_poster<'a>(&'a self, s: &'a Series) -> Poster<'a> {
        let a = &self.app;
        let id = s.anilist_id;
        let details = s.details.as_ref();
        let stats = a.pages.stats.get(&id);
        let have = stats.map_or(0, |s| s.files.len());
        let total = s.episodes.or(details.and_then(|d| d.episodes));
        let done = s.seen_here() as f32;
        let downloading = stats.filter(|s| s.downloading);
        Poster {
            art: self.images.get(
                s.cover
                    .as_deref()
                    .or(details.and_then(|d| d.cover.as_deref())),
            ),
            title: s.title(),
            native: details.and_then(|d| d.native.as_deref()),
            tags: a
                .tracking
                .shown(id)
                .map(|e| (e.status.name().to_owned(), status_color(e.status)))
                .into_iter()
                .collect(),
            marks: downloading
                .map(|s| {
                    let n = s.progress.len().max(1) as f32;
                    let part = s.progress.values().sum::<f32>() / n;
                    (format!("↓ {:.0}%", part * 100.0), ink())
                })
                .into_iter()
                .collect(),
            progress: match total {
                Some(t) if t > 0 => done / t as f32,
                _ if have > 0 => done / have as f32,
                _ => 0.0,
            },
            lines: vec![
                (
                    match (have, total) {
                        (0, _) => "No episodes yet".to_owned(),
                        (n, Some(t)) => format!("{n} of {}", crate::app::counted(t, "episode")),
                        (n, None) => crate::app::counted(n, "episode"),
                    },
                    muted(),
                ),
                if downloading.is_some() {
                    ("Downloading".to_owned(), green())
                } else {
                    let airing = details.and_then(crate::app::library_ui::airing_short);
                    (airing.unwrap_or_default(), faint())
                },
            ],
            under: (a.tracking.any() && !compact()).then(|| self.list_pickers(id, true)),
            open: act(Action::OpenSeries(id)),
        }
    }

    /// What's next of a series: the same as [`Gui::continue_card`], for a
    /// theme to draw.
    fn next_up<'a>(&'a self, s: &'a Series, next: u32) -> Next<'a> {
        let id = s.anilist_id;
        let details = s.details.as_ref();
        let cover = s
            .cover
            .as_deref()
            .or(details.and_then(|d| d.cover.as_deref()));
        let watch = s.watched.get(&next);
        let resume = watch.and_then(crate::library::Watch::resume_at);
        let mut line = match resume {
            Some(at) => format!("Resume episode {next} from {}", clock(at)),
            None => format!("Up next · Episode {next}"),
        };
        if let Some(name) = details
            .and_then(|d| d.episode(next))
            .and_then(|e| e.title.as_deref())
            .filter(|t| !t.starts_with("Episode "))
        {
            line = format!("{line} · {name}");
        }
        Next {
            title: s.title(),
            line,
            wide: self
                .images
                .get(details.and_then(|d| d.banner.as_deref()).or(cover)),
            tall: self.images.get(cover),
            progress: watch
                .filter(|_| resume.is_some())
                .map_or(0.0, |w| (w.position / w.duration.max(1.0)) as f32),
            open: act(Action::OpenSeries(id)),
            play: act(Action::Player(PlayerAction::Play { id, episode: next })),
            play_name: format!("Play episode {next}"),
        }
    }

    /// A poster: list status, how much is watched, downloading; with the
    /// status and score to change under it.
    fn cover_card<'a>(&'a self, s: &'a Series) -> Element<'a, Message> {
        let (w, h) = poster_size((176.0, 250.0));
        let small = compact();
        let a = &self.app;
        let id = s.anilist_id;
        let details = s.details.as_ref();
        let stats = a.pages.stats.get(&id);
        let cover = self.images.get(
            s.cover
                .as_deref()
                .or(details.and_then(|d| d.cover.as_deref())),
        );
        let entry = a.tracking.shown(id);
        let have = stats.map_or(0, |s| s.files.len());
        let total = s.episodes.or(details.and_then(|d| d.episodes));
        let done = s.seen_here();
        let watched = match total {
            Some(t) if t > 0 => done as f32 / t as f32,
            _ if have > 0 => done as f32 / have as f32,
            _ => 0.0,
        };

        let mut over = column![].padding(10).width(w).height(h);
        if let Some(e) = entry {
            let color = status_color(e.status);
            over = over.push(
                container(
                    text(e.status.name())
                        .size(11)
                        .font(semi())
                        .color(Color::WHITE),
                )
                .padding([3, 9])
                .style(move |_| container::Style {
                    background: Some(fill_color(color.scale_alpha(0.92))),
                    border: rounded(999.0),
                    ..Default::default()
                }),
            );
        }
        if stats.is_some_and(|s| s.downloading) {
            let progress = stats
                .map(|s| {
                    let n = s.progress.len().max(1) as f32;
                    s.progress.values().sum::<f32>() / n
                })
                .unwrap_or(0.0);
            over = over.push(space::vertical()).push(
                container(
                    text(format!("↓ {:.0}%", progress * 100.0))
                        .size(11)
                        .font(semi())
                        .color(ink()),
                )
                .padding([3, 8])
                .style(|_| pill(Color { a: 0.85, ..bg() })),
            );
        }
        let watched_bar = container(bar_over(watched, green(), 4.0, 0.15))
            .padding(iced::Padding {
                top: h - 10.0,
                right: 12.0,
                bottom: 6.0,
                left: 12.0,
            })
            .width(w);
        let poster: Element<'_, Message> = if watched > 0.0 {
            stack![picture(cover, w, h, 12.0), over, watched_bar].into()
        } else {
            stack![picture(cover, w, h, 12.0), over].into()
        };
        let meta = match (have, total) {
            (0, _) => "No episodes yet".to_owned(),
            (n, Some(t)) => format!("{n} of {}", crate::app::counted(t, "episode")),
            (n, None) => crate::app::counted(n, "episode"),
        };
        let state = if stats.is_some_and(|s| s.downloading) {
            text("Downloading").size(12).color(green())
        } else {
            text(
                details
                    .and_then(crate::app::library_ui::airing_line)
                    .unwrap_or_default(),
            )
            .size(12)
            .color(faint())
        };
        let mut card = column![
            nav::tap(
                column![
                    poster,
                    space().height(10),
                    text(clip(s.title(), if small { 28 } else { 34 }))
                        .size(if small { 13 } else { 14 })
                        .font(semi())
                        .color(ink())
                        .height(if small { 34 } else { 38 }),
                    text(meta).size(if small { 11 } else { 12 }).color(muted()),
                    state,
                ],
                act(Action::OpenSeries(id))
            )
            .radius(12.0),
        ]
        .width(w)
        .spacing(6);
        // (A phone's are on the series' page: three posters to a row
        // leave no room for them.)
        if a.tracking.any() && !small {
            card = card.push(self.list_pickers(id, true));
        }
        card.into()
    }

    /// Status and score on your lists, to change (grayed while the lists
    /// are being read).
    pub(super) fn list_pickers(&self, id: u64, compact: bool) -> Element<'_, Message> {
        let t = &self.app.tracking;
        let kind = self.app.kind_of(id);
        let shown = t.shown_of(kind, id);
        let ready = !t.pending_of(kind, id);
        // (A page has a button for taking it off.)
        let removal = self.app.list_removal(id).filter(|_| compact);
        let statuses: Vec<StatusChoice> = Status::ALL
            .into_iter()
            .map(|s| StatusChoice::Is(s, kind))
            .chain(removal.iter().map(|(label, _)| StatusChoice::Remove(label)))
            .collect();
        let removal = removal.map(|(_, action)| act(Action::Tracking(action)));
        let pick = move |c: StatusChoice| match (c, &removal) {
            (StatusChoice::Is(s, _), _) if ready => change(id, Change::Status(s)),
            (StatusChoice::Remove(_), Some(m)) => m.clone(),
            _ => Message::Wake,
        };
        let now = shown.map_or(StatusChoice::Add, |e| StatusChoice::Is(e.status, kind));
        let status_choices = statuses.iter().map(|c| (c.to_string(), pick(*c))).collect();
        let status_now = statuses.iter().position(|c| *c == now);
        let status = iced::widget::pick_list(statuses, Some(now), pick)
            .font(regular())
            .text_size(12.0 * desk().scale)
            .padding([5, 8])
            .style(pick_style)
            .menu_style(menu_style);
        let mut r = Row::new().spacing(6).align_y(Alignment::Center);
        let status = if compact {
            status.width(iced::Length::FillPortion(3))
        } else {
            status
        };
        r = r.push(nav::choice(status, status_choices, status_now).radius(8.0));
        if let Some(e) = shown {
            let scores: Vec<ScoreChoice> = (0..=10)
                .rev()
                .map(|n| ScoreChoice { n, short: compact })
                .collect();
            let now = ScoreChoice {
                n: e.score.round().clamp(0.0, 10.0) as u8,
                short: compact,
            };
            let pick = move |c: ScoreChoice| change(id, Change::Score(f32::from(c.n)));
            let score_choices = scores.iter().map(|c| (c.to_string(), pick(*c))).collect();
            let score_now = scores.iter().position(|c| *c == now);
            let score = iced::widget::pick_list(scores, Some(now), pick)
                .font(regular())
                .text_size(12.0 * desk().scale)
                .padding([5, 8])
                .style(pick_style)
                .menu_style(menu_style);
            let score = if compact {
                score.width(iced::Length::FillPortion(2))
            } else {
                score
            };
            r = r.push(nav::choice(score, score_choices, score_now).radius(8.0));
        }
        r.into()
    }

    /// A wide card on the "continue watching" shelf.
    fn continue_card<'a>(&'a self, s: &'a Series, next: u32) -> Element<'a, Message> {
        let id = s.anilist_id;
        let details = s.details.as_ref();
        // A phone's: as wide as the screen allows.
        let cw = if compact() {
            (window_width() - 2.0 * side() - 24.0).min(360.0)
        } else {
            360.0
        };
        let ch = (cw * 170.0 / 360.0).round();
        let art = self.images.get(
            details
                .and_then(|d| d.banner.as_deref())
                .or(s.cover.as_deref())
                .or(details.and_then(|d| d.cover.as_deref())),
        );
        let picture = picture(art, cw, ch, 14.0);
        let shade = container(space())
            .width(cw)
            .height(ch)
            .style(|_| container::Style {
                background: Some(Background::Gradient(
                    gradient::Linear::new(std::f32::consts::PI)
                        .add_stop(0.2, Color::TRANSPARENT)
                        .add_stop(1.0, Color { a: 0.92, ..bg() })
                        .into(),
                )),
                border: rounded(14.0),
                ..Default::default()
            });
        let watch = s.watched.get(&next);
        let resume = watch.and_then(crate::library::Watch::resume_at);
        let name = details
            .and_then(|d| d.episode(next))
            .and_then(|e| e.title.clone())
            .filter(|t| !t.starts_with("Episode "));
        let label = match resume {
            Some(at) => format!("Resume episode {next} from {}", clock(at)),
            None => format!("Up next · Episode {next}"),
        };
        let progress = watch.map_or(0.0, |w| (w.position / w.duration.max(1.0)) as f32);
        let mut caption = column![
            space::vertical(),
            text(clip(s.title(), 34))
                .size(16)
                .font(bold())
                .color(Color::WHITE),
            text(match name {
                Some(n) => format!("{label} · {}", clip(&n, 26)),
                None => label,
            })
            .size(12)
            .color(Color::from_rgb8(0xd0, 0xd5, 0xe0)),
        ]
        .spacing(2)
        .padding(16)
        .width(cw)
        .height(ch);
        if progress > 0.0 {
            caption = caption
                .push(space().height(6))
                .push(bar_over(progress, accent(), 4.0, 0.2));
        }
        let play = container(
            button(container(text("▶").size(16).color(Color::WHITE)).center(44))
                .padding(0)
                .on_press(act(Action::Player(PlayerAction::Play {
                    id,
                    episode: next,
                })))
                .style(|_, _| button::Style {
                    text_color: Color::WHITE,
                    background: Some(accent_gradient()),
                    border: rounded(999.0),
                    shadow: Shadow {
                        color: Color::BLACK.scale_alpha(0.4),
                        offset: Vector::new(0.0, 4.0),
                        blur_radius: 12.0,
                    },
                    ..Default::default()
                }),
        )
        .padding(iced::Padding {
            top: 14.0,
            left: 300.0,
            ..Default::default()
        });
        // (With a controller: X plays it.)
        let play_next = act(Action::Player(PlayerAction::Play { id, episode: next }));
        nav::tap(
            stack![picture, shade, caption, play],
            act(Action::OpenSeries(id)),
        )
        .radius(14.0)
        .also(format!("Play episode {next}"), play_next)
        .into()
    }
}

/// "AniList · jake", "MyAnimeList · jake": the lists signed in to.
pub(super) fn signed_in_as(tracking: &crate::tracking::Config) -> Vec<String> {
    let mut accounts = Vec::new();
    if let Some(u) = &tracking.anilist.user {
        accounts.push(format!("AniList · {}", u.name));
    }
    if let Some(u) = &tracking.mal.user {
        accounts.push(format!("MyAnimeList · {u}"));
    }
    accounts
}

/// A thin line between things.
pub(super) fn rule<'a>() -> Element<'a, Message> {
    container(space())
        .width(Fill)
        .height(1)
        .style(|_| container::Style {
            background: Some(fill_color(line_color())),
            border: Border::default(),
            ..Default::default()
        })
        .into()
}
