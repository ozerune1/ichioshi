//! Your notes on a title, under its lists: read there, and written there.

use iced::widget::{Column, column, row, text_editor};
use iced::{Alignment, Border, Element, Theme};

use super::{Gui, Message, act, edit};
use crate::app::Action;
use crate::app::notes_ui::{HINT, NoteAction, NoteEdit, NoteOf, changed};

use super::style::*;

/// The note being written, as the editor has it (and which one it is).
#[derive(Default)]
pub(super) struct Editor {
    seq: u64,
    content: text_editor::Content,
}

fn style(_: &Theme, status: text_editor::Status) -> text_editor::Style {
    let focused = matches!(status, text_editor::Status::Focused { .. });
    text_editor::Style {
        background: fill_color(bg()),
        border: Border {
            color: if focused { accent() } else { line_color() },
            width: 1.0,
            radius: round(10.0).into(),
        },
        placeholder: faint(),
        value: ink(),
        selection: accent().scale_alpha(0.4),
    }
}

impl Gui {
    /// The editor has the note that's open (its text set anew when it's
    /// another, or was read again).
    pub(super) fn sync_note(&mut self) {
        if let Some(n) = &self.app.note
            && n.seq != self.note.seq
        {
            self.note = Editor {
                seq: n.seq,
                content: text_editor::Content::with_text(&n.text),
            };
        }
    }

    /// A title's notes, to read and to write (nothing for one on no list).
    pub(super) fn notes(&self, of: NoteOf) -> Option<Element<'_, Message>> {
        let boxes = self.app.note_boxes(of);
        if boxes.is_empty() {
            return None;
        }
        // (As wide as the page lets it be, up to a line that reads well.)
        let wide = (window_width() - 2.0 * side() - 28.0).clamp(200.0, 560.0);
        let mut c = Column::new().spacing(10);
        for b in boxes {
            if b.editing
                && let Some(n) = &self.app.note
            {
                c = c.push(self.note_editor(b.title, n, wide));
                continue;
            }
            let open = b
                .ready
                .then(|| act(Action::Note(NoteAction::Edit(of, b.on.clone()))));
            if b.text.is_empty() {
                c = c.push(link("+ Add a note", open));
                continue;
            }
            c = c.push(
                column![
                    row![
                        text(b.title).size(12).font(semi()).color(faint()),
                        link("Edit note", open),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                    text(b.text).size(13).color(ink()).width(wide),
                ]
                .spacing(2),
            );
        }
        Some(c.into())
    }

    fn note_editor<'a>(
        &'a self,
        title: String,
        n: &'a NoteEdit,
        wide: f32,
    ) -> Element<'a, Message> {
        let editor = text_editor(&self.note.content)
            .id("note")
            .placeholder(HINT)
            .on_action(|a| {
                edit(move |g| {
                    g.note.content.perform(a.clone());
                    if let Some(n) = &mut g.app.note {
                        n.text = g.note.content.text();
                    }
                })
            })
            .font(regular())
            .size(14.0 * desk().scale)
            .padding([10, 14])
            .width(wide)
            .min_height(90.0)
            .max_height(260.0)
            .style(style);
        let mut c = column![
            text(title).size(12).font(semi()).color(faint()),
            editor,
            text(self.app.note_place(n))
                .size(12)
                .color(faint())
                .width(wide),
        ]
        .spacing(6);
        if let Some(now) = &n.changed {
            c = c.push(text(changed(now)).size(12).color(gold()).width(wide));
        }
        let save = (!n.saving).then(|| act(Action::Note(NoteAction::Save)));
        c.push(
            row![
                primary(if n.saving { "Saving…" } else { "Save note" }, save),
                secondary("Cancel", Some(act(Action::Note(NoteAction::Cancel)))),
            ]
            .spacing(8),
        )
        .into()
    }
}
