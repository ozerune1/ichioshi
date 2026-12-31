//! The watch party page: host one or join one; then its waiting room: who's
//! there, what's watched now and next (and whether everyone has it), what's
//! being read together, and the chat, which is beside the player too.

use iced::widget::{Column, Row, column, container, row, scrollable, space};
use iced::{Alignment, Element, Fill};

use super::series::with_tip;
use super::style::*;
use super::{Gui, Message, act, edit};
use crate::app::Action;
use crate::app::calendar_do::Doing;
use crate::app::party_room::{QueueRow, going};
use crate::app::party_ui::{PartyAction, Role, have_text};
use crate::media::MediaKind;
use crate::party::Have;

/// The chat's width, beside the page and the player.
pub(super) const CHAT: f32 = 340.0;
/// The narrowest window with the chat beside the page (else it's on it).
const BESIDE: f32 = 1100.0;
/// The chat's height on the page, and under a phone's player.
pub(super) const CHAT_BOX: f32 = 380.0;
/// Where it's typed.
pub(super) const TYPED: &str = "party-chat";

fn party(a: PartyAction) -> Message {
    act(Action::Party(a))
}

impl Gui {
    pub(super) fn party_page(&self) -> Element<'_, Message> {
        let p = &self.app.party;
        let mut c = column![page_title(
            "Watch party",
            "Watch episodes together (everyone needs a copy), or read a manga or novel \
             together. Chat while you wait, and queue what's next so everyone can download it \
             beforehand. The host controls playback and turns the pages for everyone."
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
                        "You'll get a code to send your friends. They wait here with you: chat, \
                         and choose what to watch. An episode starts once everyone has it, and \
                         your player controls theirs."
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
                c = self.party_room_cards(c);
            }
            Some(Role::Member(m)) => {
                let host = self.app.party_host_name().unwrap_or("the host".into());
                let mut top = column![
                    box_title(format!("You're in {host}'s party")),
                    weak(format!(
                        "{host} is hosting. Your player and reader follow theirs. If you pause, \
                         {host} is asked to pause for everyone."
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
                c = self.party_room_cards(c);
            }
        }
        if !self.chat_beside() {
            return page(c);
        }
        // Wide enough: the chat beside it, as high as the window.
        row![page(c), self.chat_panel(None)].into()
    }

    /// Whether the chat's beside the party's page (not on it).
    pub(super) fn chat_beside(&self) -> bool {
        self.app.party_has_room() && window_width() >= BESIDE
    }

    /// The waiting room, under the code (or whose party it is).
    fn party_room_cards<'a>(&'a self, mut c: Column<'a, Message>) -> Column<'a, Message> {
        let room = self.app.party_has_room();
        c = c.push(self.party_episode_card());
        if room {
            c = c.push(self.party_queue_card());
            if !self.chat_beside() {
                let chat = column![box_title("Chat"), self.chat(CHAT_BOX.into())].spacing(12);
                c = c.push(card(chat));
            }
        } else {
            let host = self.app.party_host_name().unwrap_or("The host".into());
            c = c.push(card(weak(format!(
                "{host} is on an older version of Ichioshi, without the chat and the queue. \
                 They're here once {host} updates it."
            ))));
        }
        c.push(self.party_people_card())
            .push(self.party_reading_card())
    }

    // ── The chat ──────────────────────────────────────────────────────

    /// The chat down the window's right side: beside the page, or the
    /// player (`close`: what hides it).
    pub(super) fn chat_panel(&self, close: Option<Message>) -> Element<'_, Message> {
        let people = self.app.party_size().unwrap_or(1);
        let here = weak(format!(
            "{people} {}",
            if people == 1 { "person" } else { "people" }
        ));
        let mut head = row![box_title("Chat"), here, space::horizontal()]
            .spacing(10)
            .align_y(Alignment::Center);
        if close.is_some() {
            head = head.push(small("Close", close));
        }
        let inside = column![head, self.chat(Fill)].spacing(14);
        container(inside)
            .width(if compact() { Fill } else { CHAT.into() })
            .height(if compact() { CHAT_BOX.into() } else { Fill })
            .padding(16)
            .style(|_| fill(surface()))
            .into()
    }

    /// What's been said, the newest at the bottom, and what you're saying.
    fn chat(&self, height: iced::Length) -> Element<'_, Message> {
        let rows = self.app.chat_rows();
        let mut said = Column::new().spacing(3).width(Fill).padding(
            // (Clear of the scrollbar.)
            iced::Padding::ZERO.right(12),
        );
        for r in rows {
            let time = text(r.time).size(11).color(faint());
            if r.news {
                let news = text(r.text).size(12).color(muted()).width(Fill);
                said = said.push(gap(4.0)).push(
                    row![news.wrapping(text::Wrapping::WordOrGlyph), time]
                        .spacing(8)
                        .align_y(Alignment::Start),
                );
                continue;
            }
            if let Some(name) = r.name {
                let color = if r.you { accent() } else { ink() };
                let name = text(name).size(13).font(semi()).color(color).width(Fill);
                said = said
                    .push(gap(6.0))
                    .push(row![name, time].spacing(8).align_y(Alignment::Center));
            }
            let words = text(r.text).size(14).color(ink()).width(Fill);
            said = said.push(words.wrapping(text::Wrapping::WordOrGlyph));
        }
        let draft = &self.app.party.room.draft;
        let say = party(PartyAction::Say);
        let typed = field("Say something…", draft)
            .id(TYPED)
            .on_input(|s| party(PartyAction::SetDraft(s)))
            .on_submit(say.clone());
        let send = primary("Send", (!draft.trim().is_empty()).then_some(say));
        column![
            scrollable(said)
                .width(Fill)
                .height(Fill)
                .anchor_bottom()
                .style(scroll_style),
            row![typed, send].spacing(8).align_y(Alignment::Center),
        ]
        .spacing(12)
        .height(height)
        .into()
    }

    // ── What's next ───────────────────────────────────────────────────

    /// The queue: what's next, and what's been asked for.
    fn party_queue_card(&self) -> Element<'_, Message> {
        let app = &self.app;
        let host = matches!(app.party.role, Some(Role::Host(_)));
        let mut head = row![box_title("Up next"), space::horizontal()]
            .spacing(10)
            .align_y(Alignment::Center);
        if let Some(n) = app.queue_to_get() {
            head = head.push(small(
                format!("↓ Download all ({n})"),
                Some(party(PartyAction::GetQueued)),
            ));
        }
        let library = edit(|g| {
            g.app.set_kind(MediaKind::Anime);
            g.app.page = super::Page::Home;
        });
        head = head.push(small("Find episodes", Some(library)));
        let (asked, queued): (Vec<QueueRow>, Vec<QueueRow>) =
            app.queue_rows().into_iter().partition(|r| r.asked);
        let mut c = column![head].spacing(12);
        if queued.is_empty() {
            c = c.push(weak(if host {
                "Nothing yet. Press \"+ Queue\" beside an episode on its anime's page. Everyone \
                 sees what's coming, can download it beforehand, and can ask for more."
            } else {
                "Nothing yet. To ask for an episode, press \"+ Queue\" beside it on its anime's \
                 page. Once the host adds it, everyone can download it beforehand."
            }));
        }
        let last = queued.len().saturating_sub(1);
        for (i, r) in queued.into_iter().enumerate() {
            let ends = (i == 0, i == last);
            c = c.push(self.queue_row(r, host, ends));
        }
        if !asked.is_empty() {
            let mut title = row![label("Asked for"), space::horizontal()]
                .spacing(10)
                .align_y(Alignment::Center);
            if host && asked.len() > 1 {
                title = title.push(small("Add all", Some(party(PartyAction::AcceptAll))));
            }
            c = c.push(gap(2.0)).push(title);
            for r in asked {
                c = c.push(self.queue_row(r, host, (true, true)));
            }
        }
        let auto = check(
            "Download what's queued automatically",
            app.settings.party_auto_get,
            |on| party(PartyAction::AutoGet(on)),
        );
        card(c.push(auto))
    }

    /// Something queued (`ends`: it's the first, the last): what it is, who
    /// has it, getting it; and the host's to order, start and take off.
    fn queue_row(
        &self,
        r: QueueRow,
        host: bool,
        (first, last): (bool, bool),
    ) -> Element<'_, Message> {
        let id = r.id;
        let mut what = column![text(r.title).size(14).font(medium()).color(ink())].spacing(3);
        if let Some(which) = r.which {
            what = what.push(text(which).size(13).color(muted()));
        }
        let who = text(r.who.clone())
            .size(12)
            .color(if r.ready { green() } else { muted() });
        let mut small_print = Row::new()
            .spacing(8)
            .push(text(r.by).size(12).color(faint()));
        if !r.who.is_empty() {
            small_print = small_print.push(who);
        }
        what = what.push(small_print.wrap());
        let cover = picture(self.images.get(r.cover.as_deref()), 40.0, 58.0, 6.0);
        let mut buttons = Row::new().spacing(8).align_y(Alignment::Center);
        for b in getting(r.have, r.doing) {
            buttons = buttons.push(b);
        }
        let off = party(PartyAction::Unqueue(id));
        if host && r.asked {
            buttons = buttons
                .push(small("Add", Some(party(PartyAction::Accept(id)))))
                .push(small("Decline", Some(off)));
        } else if host {
            let to = |up| party(PartyAction::Move { id, up });
            buttons = buttons
                .push(tiny("↑", (!first).then(|| to(true)), ink()))
                .push(tiny("↓", (!last).then(|| to(false)), ink()))
                .push(small("Start", Some(party(PartyAction::StartQueued(id)))))
                .push(small("Remove", Some(off)));
        } else if r.yours {
            buttons = buttons.push(small("Take back", Some(off)));
        }
        // A phone's: the buttons under it.
        if compact() {
            let top = row![cover, what.width(Fill)]
                .spacing(12)
                .align_y(Alignment::Center);
            return column![top, buttons.wrap().vertical_spacing(6)]
                .spacing(8)
                .into();
        }
        row![cover, what.width(Fill), buttons]
            .spacing(14)
            .align_y(Alignment::Center)
            .into()
    }

    /// What's read together: the host's place; who hasn't got it.
    fn party_reading_card(&self) -> Element<'_, Message> {
        let app = &self.app;
        let host = matches!(app.party.role, Some(Role::Host(_)));
        let mut c = column![box_title("Reading")].spacing(10);
        let Some(label) = app.party_reading_label() else {
            c = c.push(weak(if host {
                "Nothing yet. Open a manga chapter or a novel, and everyone will follow along."
            } else {
                "Nothing yet. When the host opens something to read, you'll follow along."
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
                "Nothing yet. Play an episode from your library, or start one that's queued: it \
                 starts once everyone has it."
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
                            weak(format!("Starts {}", app.party_once())),
                            space::horizontal(),
                            small("Cancel", Some(party(PartyAction::Cancel))),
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
                        "Playing now."
                    } else {
                        "You have this. It'll play when the host starts it."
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
                    let id = e.series;
                    let mut line = row![weak("You don't have this yet."), space::horizontal()]
                        .spacing(12)
                        .align_y(Alignment::Center);
                    for b in getting(m.me, app.party_doing(id, e.episode)) {
                        line = line.push(b);
                    }
                    if app.library.find(id).is_some() {
                        line = line.push(small("Open page", Some(act(Action::OpenSeries(id)))));
                    }
                    c = c.push(line);
                }
            },
            None => {}
        }
        // (The host's own, queued and not here yet.)
        if let Some(Role::Host(h)) = &app.party.role
            && h.me != Have::Ready
            && e.episode != crate::app::TRAILER
        {
            let mut line = Row::new().spacing(12).align_y(Alignment::Center);
            for b in getting(h.me, app.party_doing(e.series, e.episode)) {
                line = line.push(b);
            }
            c = c.push(line);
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
        let mut c = column![
            box_title(format!("People ({})", self.app.party_size().unwrap_or(1))),
            Column::with_children(rows).spacing(10),
        ]
        .spacing(12);
        let old = self.app.party_without_room();
        if !old.is_empty() {
            c = c.push(weak(format!(
                "Without the chat and the queue, on an older version of Ichioshi: {}",
                old.join(", ")
            )));
        }
        card(c)
    }
}

/// Getting something the party's to watch: how that's going, and the
/// button for it.
fn getting<'a>(have: Have, doing: Doing) -> Vec<Element<'a, Message>> {
    let mut all = Vec::new();
    if let Some((said, tone)) = going(have, &doing) {
        let color = match tone {
            "good" => green(),
            "accent" => accent(),
            "error" => red(),
            _ => muted(),
        };
        let said: Element<'a, Message> = text(said).size(12).font(semi()).color(color).into();
        all.push(match doing.failed {
            Some(why) => with_tip(said, why),
            None => said,
        });
    }
    if have == Have::Missing
        && let Some(get) = doing.get
    {
        let b = small(get.label, get.action.map(act));
        all.push(match get.why {
            Some(why) => with_tip(b, why),
            None => b,
        });
    }
    all
}
