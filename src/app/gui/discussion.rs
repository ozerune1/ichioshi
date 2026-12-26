//! An episode's discussion, read here: its AniList thread and its
//! MyAnimeList topic, with spoilers hidden until asked for.

use iced::widget::{Column, Row, column, container, row, space};
use iced::{Alignment, Element, Fill};

use super::discover::when;
use super::series::open_url;
use super::{Gui, Message, act, edit};
use crate::app::Action;
use crate::app::discover_ui::Loaded;
use crate::app::discuss_ui::Discussion;
use crate::discuss::{Piece, Post, Site, Thread};

use super::style::*;

impl Gui {
    /// The discussion open, if any, over `base`.
    pub(super) fn discussion<'a>(
        &'a self,
        base: Element<'a, Message>,
        d: &'a Discussion,
    ) -> Element<'a, Message> {
        let close = edit(|g| g.app.discussion = None);
        let mut tabs = Row::new().spacing(8);
        for site in [Site::AniList, Site::Mal] {
            let label = match d.threads.get(&site) {
                Some(Loaded::Ready(Some(t))) => format!(
                    "{} · {} {}",
                    site.name(),
                    t.replies,
                    if t.replies == 1 { "reply" } else { "replies" }
                ),
                Some(Loaded::Ready(None)) => format!("{} · no thread", site.name()),
                _ => site.name().to_owned(),
            };
            tabs = tabs.push(chip(
                label,
                d.site == site,
                Some(edit(move |g| {
                    if let Some(d) = &mut g.app.discussion {
                        d.site = site;
                    }
                })),
            ));
        }
        let head = column![
            row![
                column![
                    text(format!("Episode {} discussion", d.episode))
                        .size(20)
                        .font(bold())
                        .color(ink()),
                    weak(d.title.clone()),
                ]
                .spacing(4)
                .width(Fill),
                secondary("Close", Some(close.clone())),
            ]
            .align_y(Alignment::Center),
            tabs,
        ]
        .spacing(14);
        let body: Element<'_, Message> = match d.threads.get(&d.site) {
            None | Some(Loaded::Loading) => weak(format!(
                "Finding the episode {} thread on {}…",
                d.episode,
                d.site.name()
            ))
            .into(),
            Some(Loaded::Failed(e)) => error_text(format!("Couldn't load it: {e}")).into(),
            Some(Loaded::Ready(None)) => column![
                body(format!(
                    "{} doesn't have a thread for episode {}.",
                    d.site.name(),
                    d.episode
                )),
                link(
                    format!("Search on {} ↗", d.site.name()),
                    Some(open_url(match d.site {
                        Site::AniList => format!("https://anilist.co/anime/{}", d.anilist_id),
                        Site::Mal => match self.app.mal_id(d.anilist_id) {
                            Some(m) =>
                                format!("https://myanimelist.net/forum/?animeid={m}&topic=episode"),
                            None => "https://myanimelist.net/forum/".into(),
                        },
                    }))
                ),
            ]
            .spacing(10)
            .into(),
            Some(Loaded::Ready(Some(thread))) => self.thread(d, thread),
        };
        dialog(base, column![head, gap(16.0), body].into(), 980.0, close)
    }

    /// Writing a comment on AniList (or a reply to a post), with your
    /// AniList sign-in.
    fn composer<'a>(&'a self, d: &'a Discussion) -> Element<'a, Message> {
        if self.app.tracking.anilist.is_none() {
            return weak("Sign in to AniList in Settings to comment here.").into();
        }
        let mut c = Column::new().spacing(8);
        if let Some((_, who)) = &d.reply_to {
            c = c.push(
                row![
                    text(format!("Replying to {who}"))
                        .size(12)
                        .font(semi())
                        .color(accent()),
                    link(
                        "Cancel",
                        Some(edit(|g| {
                            if let Some(d) = &mut g.app.discussion {
                                d.reply_to = None;
                            }
                        }))
                    ),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
            );
        }
        let can = !d.draft.trim().is_empty() && !d.posting;
        c = c.push(
            row![
                field(
                    if d.reply_to.is_some() {
                        "Your reply (supports Markdown; ~!spoiler!~ hides spoilers)"
                    } else {
                        "Add a comment (supports Markdown; ~!spoiler!~ hides spoilers)"
                    },
                    &d.draft
                )
                .id("discussion-draft")
                .on_input(|v| edit(move |g| {
                    if let Some(d) = &mut g.app.discussion {
                        d.draft = v.clone();
                    }
                }))
                .on_submit(act(Action::DiscussionPost))
                .width(Fill),
                primary(
                    if d.posting { "Posting…" } else { "Post" },
                    can.then(|| act(Action::DiscussionPost))
                ),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        );
        c.into()
    }

    fn thread<'a>(&'a self, d: &'a Discussion, t: &'a Thread) -> Element<'a, Message> {
        let mut c = Column::new().spacing(12).push(
            row![
                text(t.title.clone())
                    .size(15)
                    .font(semi())
                    .color(ink())
                    .width(Fill),
                link(
                    format!("Reply on {} ↗", t.site.name()),
                    Some(open_url(t.url.clone()))
                ),
            ]
            .spacing(12)
            .align_y(Alignment::Center),
        );
        if t.site == Site::AniList {
            c = c.push(self.composer(d));
        }
        for p in &t.posts {
            c = c.push(post(&self.images, d, t, p, 0));
        }
        if t.next.is_some() {
            c = c.push(secondary(
                if d.more.contains(&t.site) {
                    "Loading…"
                } else {
                    "Load more"
                },
                (!d.more.contains(&t.site)).then(|| act(Action::DiscussionMore)),
            ));
        }
        c.into()
    }
}

/// A post: who and when, its text (spoilers hidden until shown), and the
/// replies to it, indented.
fn post<'a>(
    images: &'a super::images::Images,
    d: &'a Discussion,
    t: &'a Thread,
    p: &'a Post,
    depth: u16,
) -> Element<'a, Message> {
    let site = t.site;
    // The thread's own post (its ID is the thread's) is commented on with
    // the box above; comments can be answered.
    let opening = t
        .url
        .rsplit(['/', '='])
        .find_map(|part| part.parse::<u64>().ok())
        == Some(p.id);
    let shown = d.shown.contains(&(site, p.id));
    let mut meta = row![
        text(p.author.clone()).size(13).font(semi()).color(ink()),
        text(when(p.at, "%-d %b %Y, %H:%M")).size(12).color(faint()),
    ]
    .spacing(10)
    .align_y(Alignment::Center);
    if let Some(likes) = p.likes.filter(|n| *n > 0) {
        meta = meta.push(text(format!("♥ {likes}")).size(12).color(muted()));
    }
    // AniList's comments can be answered here.
    if site == Site::AniList && !opening {
        let (pid, who) = (p.id, p.author.clone());
        meta = meta.push(space::horizontal()).push(small(
            "Reply",
            Some(edit(move |g| {
                if let Some(d) = &mut g.app.discussion {
                    d.reply_to = Some((pid, who.clone()));
                }
            })),
        ));
    }
    let mut c = column![meta].spacing(8);
    let id = p.id;
    for piece in &p.body {
        c = c.push(match piece {
            Piece::Text(t) => text(t.clone())
                .size(14)
                .line_height(1.5)
                .color(ink())
                .into(),
            Piece::Quote(who, t) => {
                let mut q = column![].spacing(4);
                if let Some(who) = who {
                    q = q.push(
                        text(format!("{who} said:"))
                            .size(12)
                            .font(semi())
                            .color(muted()),
                    );
                }
                container(q.push(text(t.clone()).size(13).line_height(1.45).color(muted())))
                    .padding([8, 12])
                    .width(Fill)
                    .style(|_| container::Style {
                        background: Some(fill_color(surface2().scale_alpha(0.6))),
                        border: iced::Border {
                            color: line_color(),
                            width: 1.0,
                            radius: 8.0.into(),
                        },
                        ..Default::default()
                    })
                    .into()
            }
            Piece::Spoiler(t) if shown => {
                container(text(t.clone()).size(14).line_height(1.5).color(gold()))
                    .padding([6, 10])
                    .style(|_| card_style(gold().scale_alpha(0.06)))
                    .into()
            }
            // Pictures at their size, up to the post's width.
            Piece::Image(url) => match images.get_sized(url) {
                Some((h, size)) => {
                    // Its own size, made to fit (never larger).
                    let (w, ht) = size.map_or((560.0, 315.0), |(w, h)| {
                        let scale = (560.0 / w as f32).min(380.0 / h as f32).min(1.0);
                        (w as f32 * scale, h as f32 * scale)
                    });
                    iced::widget::image(h)
                        .width(w)
                        .height(ht)
                        .content_fit(iced::ContentFit::Contain)
                        .border_radius(6.0)
                        .into()
                }
                None if images.failed(url) => link("Image ↗", Some(open_url(url.clone()))),
                None => text("Loading the image…").size(12).color(faint()).into(),
            },
            Piece::Spoiler(_) => small(
                "Show spoiler",
                Some(edit(move |g| {
                    if let Some(d) = &mut g.app.discussion {
                        d.shown.insert((site, id));
                    }
                })),
            ),
        });
    }
    let boxed = container(c)
        .padding([12, 14])
        .width(Fill)
        .style(|_| container::Style {
            background: Some(fill_color(surface())),
            border: iced::Border {
                color: line_color(),
                width: 1.0,
                radius: 10.0.into(),
            },
            ..Default::default()
        });
    let mut all = column![boxed].spacing(8);
    // Deeper replies stop moving in (the panel isn't wide enough for more).
    let indent = if depth < 3 { 24 } else { 0 };
    for r in &p.replies {
        all = all.push(row![
            space().width(indent),
            post(images, d, t, r, depth + 1)
        ]);
    }
    all.into()
}
