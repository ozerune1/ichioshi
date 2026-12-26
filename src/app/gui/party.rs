//! The watch party page: host one or join one; who's there, whether they
//! have the episode, and starting it; what's being read together.

use iced::widget::{Column, column, row, space};
use iced::{Alignment, Element, Fill};

use super::style::*;
use super::{Gui, Message, act, edit};
use crate::app::Action;
use crate::app::party_ui::{PartyAction, Role, have_text};
use crate::party::Have;

fn party(a: PartyAction) -> Message {
    act(Action::Party(a))
}

impl Gui {
    pub(super) fn party_page(&self) -> Element<'_, Message> {
        let p = &self.app.party;
        let mut c = column![page_title(
            "Watch party",
            "Watch an episode together (everyone needs a copy), or read a manga or novel together. \
             The host controls playback, and everyone's reader follows the host's."
                .into()
        )]
        .spacing(18)
        .max_width(820);
        match &p.role {
            None => {
                let name = column![
                    label("Your name"),
                    field(&self.app.party_name(), &self.app.settings.party_name)
                        .id("party-name")
                        .on_input(|s| party(PartyAction::SetName(s))),
                ]
                .spacing(6);
                let host = column![
                    box_title("Host a party"),
                    weak(
                        "You'll get a code to send your friends. Then play an episode. It starts \
                         once everyone has it, and your player controls theirs."
                    ),
                    primary(
                        if p.busy {
                            "Starting…"
                        } else {
                            "Start a party"
                        },
                        (!p.busy).then(|| party(PartyAction::Host))
                    ),
                ]
                .spacing(10);
                let code = field("4 letters and numbers", &p.code)
                    .id("party-code")
                    .on_input(|s| party(PartyAction::SetCode(s)))
                    .on_submit(party(PartyAction::Join));
                let join = column![
                    box_title("Join a party"),
                    pasteable(code, |s| party(PartyAction::SetCode(s))),
                    primary(
                        if p.busy { "Joining…" } else { "Join" },
                        (!p.busy && !p.code.trim().is_empty()).then(|| party(PartyAction::Join))
                    ),
                ]
                .spacing(10);
                c = c.push(card(name)).push(card(host)).push(card(join));
                if let Some(e) = &p.error {
                    c = c.push(error_text(e.clone()));
                }
            }
            Some(Role::Host(h)) => {
                let code = h.code.clone();
                c = c.push(card(
                    column![
                        box_title("Your party's code"),
                        text(code.chars().map(String::from).collect::<Vec<_>>().join(" "))
                            .size(44)
                            .font(bold())
                            .color(ink()),
                        weak(
                            "Share this code with your friends. Anyone with it can join from their \
                             Watch party page."
                        ),
                        row![
                            primary(
                                "Copy the code",
                                Some(edit(move |g| g.copy = Some(code.clone())))
                            ),
                            danger("End the party", Some(party(PartyAction::Leave))),
                        ]
                        .spacing(12),
                    ]
                    .spacing(10),
                ));
                c = c.push(self.party_episode_card());
                c = c.push(self.party_reading_card());
                c = c.push(self.party_people_card());
            }
            Some(Role::Member(m)) => {
                let host = self.app.party_host_name().unwrap_or("the host".into());
                let mut top = column![
                    box_title(format!("You're in {host}'s party")),
                    weak(format!(
                        "{host} is hosting. Your player opens, pauses and seeks with theirs \
                         (pausing asks {host} to pause), and your reader follows theirs."
                    )),
                ]
                .spacing(10);
                if !m.following && m.host_playing() {
                    top = top.push(primary("Watch along", Some(party(PartyAction::Follow))));
                }
                if !m.read_following && m.reading.is_some() {
                    top = top.push(primary("Read along", Some(party(PartyAction::Follow))));
                }
                top = top.push(secondary(
                    "Leave the party",
                    Some(party(PartyAction::Leave)),
                ));
                c = c.push(card(top));
                c = c.push(self.party_episode_card());
                c = c.push(self.party_reading_card());
                c = c.push(self.party_people_card());
            }
        }
        page(c)
    }

    /// What's read together: the host's place; who hasn't got it.
    fn party_reading_card(&self) -> Element<'_, Message> {
        let app = &self.app;
        let host = matches!(app.party.role, Some(Role::Host(_)));
        let mut c = column![box_title("Reading")].spacing(10);
        let Some(label) = app.party_reading_label() else {
            c = c.push(weak(if host {
                "Nothing yet. Open a manga chapter or a novel, and everyone's reader follows \
                 yours."
            } else {
                "Nothing yet. When the host reads, your reader follows theirs."
            }));
            return card(c);
        };
        c = c.push(body(label));
        let without = app.party_reading_without();
        if !without.is_empty() {
            c = c.push(weak(format!(
                "Not available for {}. This is a saved chapter or volume, so everyone needs a copy",
                without.join(", ")
            )));
        }
        card(c)
    }

    /// The episode chosen, and (the host) starting it.
    fn party_episode_card(&self) -> Element<'_, Message> {
        let app = &self.app;
        let host = matches!(app.party.role, Some(Role::Host(_)));
        let mut c = column![box_title("Watching")].spacing(10);
        let Some(e) = app.party_episode() else {
            c = c.push(weak(if host {
                "Nothing yet. Play an episode from your library, and it starts once everyone has \
                 it."
            } else {
                "Nothing yet. The host chooses what to watch."
            }));
            return card(c);
        };
        c = c.push(body(app.episode_label(e)));
        match &app.party.role {
            Some(Role::Host(h)) => {
                let waiting = app.party_waiting_for();
                if h.starting {
                    c = c.push(
                        row![
                            weak(format!(
                                "Starts once {} {} it",
                                waiting.join(", "),
                                if waiting.len() == 1 { "has" } else { "have" }
                            )),
                            space::horizontal(),
                            small("Don't start", Some(party(PartyAction::Cancel))),
                        ]
                        .align_y(Alignment::Center),
                    );
                } else if self.player.is_none() {
                    let note = if waiting.is_empty() {
                        "Everyone has it.".to_owned()
                    } else {
                        format!("Waiting for {}.", waiting.join(", "))
                    };
                    c = c.push(
                        row![
                            weak(note),
                            space::horizontal(),
                            primary("Start for everyone", Some(party(PartyAction::Start))),
                        ]
                        .spacing(12)
                        .align_y(Alignment::Center),
                    );
                }
            }
            Some(Role::Member(m)) => match m.me {
                Have::Ready => {
                    c = c.push(weak(if m.host_playing() {
                        "You have it, and it's playing."
                    } else {
                        "You have it. It starts when the host starts it."
                    }))
                }
                Have::Downloading(_) => c = c.push(weak(have_text(m.me))),
                // (A trailer: got by yt-dlp, on a computer.)
                Have::Missing if e.episode == crate::app::TRAILER => {
                    let id = e.series;
                    c = c.push(if crate::app::trailer_ui::in_app() {
                        Element::from(
                            row![
                                weak("You don't have the trailer yet."),
                                space::horizontal(),
                                small(
                                    "Download it",
                                    Some(act(Action::Trailer(
                                        crate::app::trailer_ui::TrailerAction::Get(id)
                                    )))
                                ),
                            ]
                            .spacing(12)
                            .align_y(Alignment::Center),
                        )
                    } else {
                        weak("Trailers can only be played in a watch party on a computer.").into()
                    });
                }
                Have::Missing => {
                    let in_library = app.library.find(e.series).is_some();
                    let id = e.series;
                    c = c.push(
                        row![
                            weak("You don't have it yet. Download it from its page."),
                            space::horizontal(),
                            small("Open page", in_library.then(|| act(Action::OpenSeries(id)))),
                        ]
                        .spacing(12)
                        .align_y(Alignment::Center),
                    );
                }
            },
            None => {}
        }
        for line in app.share_lines() {
            c = c.push(weak(line));
        }
        card(c)
    }

    /// Who's there, and whether they have the episode.
    fn party_people_card(&self) -> Element<'_, Message> {
        let people = self.app.party_people();
        let chosen = self.app.party_episode().is_some();
        let rows = people.into_iter().map(|(id, name, have, you)| {
            let color = match have {
                Have::Ready => green(),
                Have::Downloading(_) => accent(),
                Have::Missing => muted(),
            };
            let who = match (you, id == crate::party::HOST) {
                (true, true) => format!("{name} (you, hosting)"),
                (true, false) => format!("{name} (you)"),
                (false, true) => format!("{name} (hosting)"),
                (false, false) => name,
            };
            let mut r = row![dot(color), body(who), space::horizontal()]
                .spacing(10)
                .align_y(Alignment::Center);
            if chosen {
                r = r.push(weak(have_text(have)));
            }
            r.width(Fill).into()
        });
        card(
            column![
                box_title(format!("People ({})", self.app.party_size().unwrap_or(1))),
                Column::with_children(rows).spacing(10),
            ]
            .spacing(12),
        )
    }
}
