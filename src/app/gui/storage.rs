//! Storage: what's kept here to watch, read or play offline, a row each
//! (biggest first, or untouched longest), to play or read, open, find in its
//! folder, or delete.

use iced::widget::{Column, Row, column, container, row};
use iced::{Alignment, Color, Element, Fill};

use super::{Gui, Message, act};
use crate::app::storage_ui::{Held, Kept, Sort, StorageAction, StoragePage, about};
use crate::app::{Action, fmt_bytes};
use crate::media::MediaKind;

use super::style::*;

fn storage(a: StorageAction) -> Message {
    act(Action::Storage(a))
}

/// A kind's color, for its tag.
fn color(k: &Kept) -> Color {
    match (&k.held, k.kind) {
        (Held::Remuxed(_) | Held::Copies(_), _) => muted(),
        (_, MediaKind::Anime) => accent(),
        (_, MediaKind::Manga) => blue(),
        (_, MediaKind::Novel) => green(),
        (_, MediaKind::VisualNovel) => gold(),
    }
}

impl Gui {
    pub(super) fn storage_page<'a>(&'a self, sp: &'a StoragePage) -> Element<'a, Message> {
        let now = chrono::Utc::now().timestamp();
        let mut c = column![page_title("Storage", sp.summary()), weak(about(HERE))].spacing(12);

        // Its order, and one kind or all.
        let mut sorts = Row::new().spacing(6);
        for s in Sort::ALL {
            sorts = sorts.push(chip(
                s.name(),
                sp.sort == s,
                Some(storage(StorageAction::Sort(s))),
            ));
        }
        let mut choices: Vec<Element<'_, Message>> = vec![sorts.into()];
        let kinds = sp.kinds();
        if kinds.len() > 1 {
            let mut r = Row::new().spacing(6).push(chip(
                "All",
                sp.kind.is_none(),
                Some(storage(StorageAction::Kind(None))),
            ));
            for k in kinds {
                r = r.push(chip(
                    k.name(),
                    sp.kind == Some(k),
                    Some(storage(StorageAction::Kind(Some(k)))),
                ));
            }
            choices.push(r.into());
        }
        c = c.push(line(choices));

        if sp.kept.is_none() {
            c = c.push(weak("Calculating…"));
        }
        if sp.nothing() {
            c = c.push(weak(format!(
                "Nothing is stored on {HERE} yet. Your downloads will show up here."
            )));
        }
        if let Some(line) = sp.hidden_said("Settings › Library") {
            c = c.push(weak(line));
        }
        let mut list = Column::new().spacing(8);
        for k in sp.shown() {
            list = list.push(self.kept_row(k, now));
        }
        page(c.push(list))
    }

    fn kept_row<'a>(&'a self, k: &'a Kept, now: i64) -> Element<'a, Message> {
        let cover = self.images.get(k.cover.as_deref());
        let why = self.app.storage_why_not(&k.held);
        let mut info = column![
            row![
                badge(k.label(), color(k)),
                text(k.title.as_str()).size(15).font(semi()).color(ink()),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
            row![
                text(fmt_bytes(k.bytes)).size(13).font(semi()).color(ink()),
                text(k.what.as_str()).size(13).color(muted()),
            ]
            .spacing(8),
        ]
        .spacing(6)
        .width(Fill);
        let when = k.when(now);
        if !when.is_empty() {
            info = info.push(text(when).size(12).color(faint()));
        }
        if let Some(w) = &why {
            info = info.push(text(w.clone()).size(12).color(gold()));
        }
        let folder = k.dirs.first().cloned();
        let open = (k.held.has_page())
            .then(|| small("Open", Some(storage(StorageAction::Show(k.held.clone())))));
        // The next of what's here, started.
        let start = (self.app.kept_start(k)).map(|(label, a)| small(label, Some(act(a))));
        info = info.push(
            row![
                start,
                open,
                desktop_only(small(
                    "Show folder",
                    folder.map(|f| act(Action::OpenFolder(f)))
                )),
                small(
                    "Delete…",
                    why.is_none()
                        .then(|| storage(StorageAction::AskDelete(k.held.clone())))
                ),
            ]
            .spacing(6)
            .align_y(Alignment::Center)
            .wrap()
            .vertical_spacing(6),
        );
        container(
            row![picture(cover, 40.0, 56.0, 6.0), info]
                .spacing(14)
                .align_y(Alignment::Start),
        )
        .padding(14)
        .width(Fill)
        .style(|_| card_style(surface()))
        .into()
    }
}
