//! The library's calendar: a week of what comes out (anime's episodes
//! airing, manga's chapters, visual novels' releases), each shown seen,
//! out and not seen yet, or still to come; reached from the library by the
//! switch on top of both.

use chrono::{Days, Local};
use iced::widget::{Column, Row, button, column, container, row, space};
use iced::{Alignment, Color, Element, Fill, Length};

use super::{Gui, Message, act, edit, nav};
use crate::app::Action;
use crate::app::calendar_do::Doing;
use crate::app::calendar_ui::{CalendarView, Entry, Mark, monday_of};

use super::paint::dressed;
use super::series::with_tip;
use super::skin::{self, Part};
use super::style::*;

/// How a mark's badge (and its legend) is colored.
fn mark_color(m: Mark) -> Color {
    match m {
        Mark::Seen => green(),
        Mark::New => gold(),
        Mark::Coming => accent(),
        Mark::Out => muted(),
    }
}

impl Gui {
    /// The library's two halves, side by side: what's in it, and its
    /// calendar.
    fn library_switch(&self, calendar: bool) -> Element<'_, Message> {
        let half = |name: &'static str, on: bool, to: Message| -> Element<'_, Message> {
            if !studio() {
                let part = Part::Side(on);
                let b = button(
                    container(text(name).size(14).font(semi()).color(skin::part_ink(part)))
                        .center_x(Fill),
                )
                .width(Fill)
                .padding([7, 0])
                .on_press(to.clone());
                return nav::target(shaped(b, part, true), Some(to))
                    .radius(9.0)
                    .into();
            }
            let b = button(
                container(
                    text(name)
                        .size(14)
                        .font(semi())
                        .color(if on { ink() } else { muted() }),
                )
                .center_x(Fill),
            )
            .width(Fill)
            .padding([8, 0])
            .on_press(to.clone())
            .style(move |_, status| button::Style {
                background: if on {
                    Some(fill_color(accent().scale_alpha(0.22)))
                } else if matches!(status, button::Status::Hovered) {
                    Some(fill_color(surface2()))
                } else {
                    None
                },
                text_color: ink(),
                border: rounded(9.0),
                ..button::Style::default()
            });
            nav::target(b, Some(to)).radius(9.0).into()
        };
        let halves = container(
            row![
                half("Library", !calendar, act(Action::GoLibrary)),
                half("Calendar", calendar, act(Action::GoCalendar)),
            ]
            .spacing(4),
        )
        .padding(4)
        .width(if compact() {
            Fill
        } else {
            Length::Fixed(280.0)
        });
        if !studio() {
            return dressed(halves)
                .under(|r, b, _| skin::part(r, b, Part::Switch, false))
                .layered()
                .into();
        }
        halves
            .style(|_| container::Style {
                background: Some(fill_color(surface())),
                border: rounded(12.0),
                ..Default::default()
            })
            .into()
    }

    /// A library page, or its calendar, under the switch between them
    /// (kept in place as the page scrolls); a kind without a calendar's
    /// library as it is.
    pub(super) fn under_library_switch<'a>(
        &'a self,
        page: Element<'a, Message>,
        calendar: bool,
    ) -> Element<'a, Message> {
        if !self.app.kind().has_calendar() {
            return page;
        }
        let margin = iced::Padding {
            top: if compact() { 12.0 } else { 22.0 },
            right: side(),
            bottom: 0.0,
            left: side(),
        };
        column![
            container(self.library_switch(calendar))
                .padding(margin)
                .width(Fill),
            page
        ]
        .into()
    }

    pub(super) fn calendar_page(&self) -> Element<'_, Message> {
        let body = if compact() {
            self.calendar_phone(self.app.calendar_view())
        } else {
            self.calendar_desktop(self.app.calendar_view())
        };
        self.under_library_switch(body, true)
    }

    /// What each look means.
    fn legend<'a>(v: &CalendarView) -> Element<'a, Message> {
        Row::with_children(
            v.legend
                .iter()
                .map(|(m, said)| badge(*said, mark_color(*m))),
        )
        .spacing(6)
        .align_y(Alignment::Center)
        .wrap()
        .vertical_spacing(6)
        .into()
    }

    /// Why there's nothing (reading, or it couldn't be), or what's still
    /// being read and what couldn't be, under the days.
    fn calendar_notes<'a>(v: &CalendarView) -> Element<'a, Message> {
        let mut c = Column::new().spacing(6);
        for n in &v.notes {
            c = c.push(weak(n.clone()));
        }
        if v.retry {
            c = c.push(secondary(
                "Try again",
                Some(edit(|g| g.app.calendar_retry())),
            ));
        }
        c.into()
    }

    fn calendar_state<'a>(state: &(String, bool)) -> Element<'a, Message> {
        let (said, retry) = state;
        if *retry {
            column![
                error_text(said.clone()),
                secondary("Try again", Some(edit(|g| g.app.calendar_retry()))),
            ]
            .spacing(10)
            .into()
        } else {
            weak(said.clone()).into()
        }
    }

    fn calendar_desktop(&self, v: CalendarView) -> Element<'_, Message> {
        let today = Local::now().date_naive();
        let week = v.week;
        let mut controls = row![
            small("← Previous week", Some(edit(|g| g.app.calendar_shift(-1)))),
            small(
                "This week",
                (week != monday_of(today)).then(|| edit(|g| g.app.calendar_this_week()))
            ),
            small("Next week →", Some(edit(|g| g.app.calendar_shift(1)))),
            iced::widget::space::horizontal(),
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        if let Some((on, said, _)) = v.full {
            controls = controls.push(check(said, on, |on| {
                edit(move |g| g.app.set_calendar_full(on))
            }));
        }
        let head = column![
            page_title("Calendar", format!("{} · {}", v.range, v.whose)),
            controls.wrap().vertical_spacing(8),
            Self::legend(&v),
        ]
        .spacing(14);
        let body: Element<'_, Message> = match &v.state {
            Some(state) => Self::calendar_state(state),
            None => {
                let mut c = Column::new().spacing(16);
                if v.empty() {
                    c = c.push(weak(v.empty_week));
                }
                c = c.push(Self::calendar_notes(&v));
                let days = Row::with_children(
                    v.days
                        .into_iter()
                        .map(|d| self.day_column(d.date, d.today, d.entries)),
                )
                .spacing(10);
                column![days, c].spacing(16).into()
            }
        };
        page(column![head, gap(20.0), body])
    }

    /// A phone's calendar: the week's days in a strip, one day's under it.
    fn calendar_phone(&self, v: CalendarView) -> Element<'_, Message> {
        let today = Local::now().date_naive();
        let week = v.week;
        let last = week + Days::new(6);
        let day = self.cal_day.filter(|d| *d >= week && *d <= last).unwrap_or(
            if today >= week && today <= last {
                today
            } else {
                week
            },
        );
        let weeks = row![
            small(
                "‹",
                Some(edit(|g| {
                    g.app.calendar_shift(-1);
                    g.cal_day = None;
                }))
            ),
            text(v.range.clone())
                .size(14)
                .font(semi())
                .color(ink())
                .width(Fill)
                .center(),
            small(
                "›",
                Some(edit(|g| {
                    g.app.calendar_shift(1);
                    g.cal_day = None;
                }))
            ),
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        let mut options = Row::new().spacing(12).align_y(Alignment::Center);
        if let Some((on, _, said)) = v.full {
            options = options.push(check(said, on, |on| {
                edit(move |g| g.app.set_calendar_full(on))
            }));
        }
        if week != monday_of(today) {
            options = options.push(space::horizontal()).push(link(
                "This week",
                Some(edit(|g| {
                    g.app.calendar_this_week();
                    g.cal_day = None;
                })),
            ));
        }
        let strip = Row::with_children(v.days.iter().map(|d| {
            let date = d.date;
            let picked = date == day;
            // A dot: gold with something out you haven't seen.
            let dot_color = if d.entries.iter().any(|e| e.mark == Mark::New) {
                Some(gold())
            } else if d.entries.is_empty() {
                None
            } else {
                Some(accent())
            };
            let color = if d.today { accent() } else { ink() };
            let to = edit(move |g| g.cal_day = Some(date));
            let b = button(
                column![
                    text(date.format("%a").to_string()).size(11).color(muted()),
                    text(date.format("%-d").to_string())
                        .size(16)
                        .font(semi())
                        .color(color),
                    container(space().width(5).height(5)).style(move |_| match dot_color {
                        Some(c) => pill(c),
                        None => container::Style::default(),
                    }),
                ]
                .spacing(3)
                .align_x(Alignment::Center),
            )
            .width(Fill)
            .padding([8, 0])
            .on_press(to.clone())
            .style(move |_, _| button::Style {
                background: picked.then(|| fill_color(accent().scale_alpha(0.18))),
                text_color: ink(),
                border: iced::Border {
                    color: if picked {
                        accent().scale_alpha(0.5)
                    } else {
                        Color::TRANSPARENT
                    },
                    width: 1.0,
                    radius: round(10.0).into(),
                },
                ..Default::default()
            });
            nav::target(b, Some(to)).into()
        }))
        .spacing(4);
        let legend = Self::legend(&v);
        let whose = text(format!("Showing {}", v.whose)).size(11).color(faint());
        let body: Element<'_, Message> = match &v.state {
            Some(state) => Self::calendar_state(state),
            None => {
                let notes = Self::calendar_notes(&v);
                let empty_day = v.empty_day;
                let entries = (v.days.into_iter())
                    .find(|d| d.date == day)
                    .map(|d| d.entries)
                    .unwrap_or_default();
                let list: Element<'_, Message> = if entries.is_empty() {
                    weak(empty_day).into()
                } else {
                    Column::with_children(entries.into_iter().map(|e| self.entry_card(e)))
                        .spacing(8)
                        .into()
                };
                column![list, notes].spacing(12).into()
            }
        };
        page(column![
            weeks,
            gap(10.0),
            strip,
            gap(10.0),
            options,
            gap(4.0),
            whose,
            gap(8.0),
            legend,
            gap(14.0),
            text(CalendarView::long_day(day))
                .size(16)
                .font(semi())
                .color(ink()),
            gap(8.0),
            body,
        ])
    }

    fn day_column<'a>(
        &'a self,
        day: chrono::NaiveDate,
        today: bool,
        entries: Vec<Entry>,
    ) -> Element<'a, Message> {
        let mut head = row![
            text(day.format("%a").to_string())
                .size(13)
                .font(semi())
                .color(if today { accent() } else { ink() }),
            text(day.format("%-d").to_string())
                .size(13)
                .color(if today { accent() } else { muted() }),
        ]
        .spacing(6)
        .align_y(Alignment::Center);
        if today {
            head = head.push(badge("Today", accent()));
        }
        let list =
            Column::with_children(entries.into_iter().map(|e| self.entry_card(e))).spacing(8);
        container(column![head, list].spacing(10))
            .padding(10)
            .width(Length::FillPortion(1))
            .height(Length::Shrink)
            .style(move |_| container::Style {
                background: Some(fill_color(if today {
                    accent().scale_alpha(0.06)
                } else {
                    surface().scale_alpha(0.5)
                })),
                border: iced::Border {
                    color: if today {
                        accent().scale_alpha(0.4)
                    } else {
                        line_color()
                    },
                    width: 1.0,
                    radius: round(12.0).into(),
                },
                ..Default::default()
            })
            .into()
    }

    /// What's out: played or read, and downloaded, from here; how what's
    /// been started is going.
    fn entry_buttons<'a>(d: Doing) -> Element<'a, Message> {
        let mut c = Column::new().spacing(6).width(Fill);
        if let Some(said) = d.state {
            let color = if d.failed.is_some() { red() } else { muted() };
            let line = text(said).size(11).color(color);
            c = c.push(match d.failed {
                Some(why) => with_tip(line.into(), why),
                None => line.into(),
            });
        }
        let mut buttons = Row::new().spacing(6);
        let any = d.play.is_some() || d.get.is_some();
        if let Some((label, action)) = d.play {
            buttons = buttons.push(tiny(label, Some(act(action)), accent()));
        }
        if let Some(get) = d.get {
            let b = tiny(get.label, get.action.map(act), ink());
            buttons = buttons.push(match get.why {
                Some(why) => with_tip(b, why),
                None => b,
            });
        }
        if any {
            c = c.push(buttons.wrap().vertical_spacing(6));
        }
        c.into()
    }

    /// Something coming out: when, what, of which series, and whether
    /// you've seen it (seen ones dimmed and ticked; out and unseen ones
    /// edged in gold; those to come with their time in the accent).
    fn entry_card<'a>(&'a self, e: Entry) -> Element<'a, Message> {
        let mark = e.mark;
        let quiet = matches!(mark, Mark::Seen | Mark::Out);
        let mut info = Column::new().spacing(2).width(Fill);
        if let Some(t) = e.time {
            info = info.push(text(t).size(11).font(semi()).color(match mark {
                Mark::Coming => accent(),
                Mark::New => gold(),
                _ => faint(),
            }));
        }
        info = info.push(
            text(clip(&e.title, 40))
                .size(12)
                .font(medium())
                .color(if quiet { muted() } else { ink() }),
        );
        let mut line = row![text(clip(&e.what, 48)).size(11).color(faint())]
            .spacing(6)
            .align_y(Alignment::Center);
        if let Some((s, _)) = e.status {
            line = line.push(dot(status_color(s)));
        }
        info = info.push(line);
        if let Some(d) = e.detail {
            info = info.push(text(d).size(10).color(faint()));
        }
        // Seen or not: beside the words on a phone (a day's as wide as it
        // is); under the cover too in a week's narrow columns, so it isn't
        // broken in two.
        let seen = e.badge.map(|b| badge(b, mark_color(mark)));
        let (beside, under) = if compact() {
            (seen, None)
        } else {
            (None, seen)
        };
        if let Some(b) = beside {
            info = info.push(b);
        }
        let mut body = Column::new().spacing(6).push(
            row![
                picture(self.images.get(e.cover.as_deref()), 36.0, 52.0, 6.0),
                info
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        );
        if let Some(b) = under {
            body = body.push(b);
        }
        // Its buttons under it (pressed by themselves; the rest opens its
        // page).
        let open = act(e.open);
        let buttons = (!e.doing.is_empty()).then(|| {
            // (On a phone, under the words: past the cover.)
            let left = if compact() { 44.0 } else { 0.0 };
            container(Self::entry_buttons(e.doing)).padding(iced::Padding::ZERO.left(left))
        });
        let (inside, whole): (Element<'a, Message>, _) = match buttons {
            Some(buttons) => {
                let body = nav::tap(body.width(Fill), open).radius(6.0);
                (column![body, buttons].spacing(8).into(), None)
            }
            None => (body.into(), Some(open)),
        };
        let card = container(inside)
            .padding(6)
            .width(Fill)
            .style(move |_| container::Style {
                background: Some(fill_color(if quiet {
                    Color::TRANSPARENT
                } else {
                    surface()
                })),
                border: iced::Border {
                    color: if mark == Mark::New {
                        gold().scale_alpha(0.45)
                    } else {
                        Color::TRANSPARENT
                    },
                    width: 1.0,
                    radius: round(8.0).into(),
                },
                ..Default::default()
            });
        match whole {
            Some(open) => nav::tap(card, open).radius(8.0).into(),
            None => card.into(),
        }
    }
}
