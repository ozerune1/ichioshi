//! Your notes on a title (reactions, anything to remember), written here
//! and kept on your lists: AniList's notes, MyAnimeList's comments, VNDB's
//! notes.
//!
//! What's on a list already is never replaced unseen. Two lists with
//! different notes are shown and changed apart, and a note that changed on
//! its site while you were writing is shown before yours replaces it.

use super::App;
use crate::tracking::{Change, Service};

/// What a note is on: a title on your AniList and MyAnimeList lists (by
/// AniList's ID), or a visual novel on VNDB's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum NoteOf {
    Listed(u64),
    Vn(u32),
}

#[derive(Clone, Debug)]
pub(super) enum NoteAction {
    /// Write it: on these lists (a visual novel's: VNDB's, none named).
    Edit(NoteOf, Vec<Service>),
    Save,
    Cancel,
}

/// The note being written.
#[derive(Debug)]
pub(super) struct NoteEdit {
    pub of: NoteOf,
    pub on: Vec<Service>,
    pub text: String,
    /// What the lists said when it was opened (or when you last saw).
    was: String,
    /// It's something else there now: that.
    pub changed: Option<String>,
    /// On its way to VNDB (your lists' are queued).
    pub saving: bool,
    /// Which one this is: the desktop's editor starts over when its text
    /// is set from here.
    pub seq: u64,
}

/// A title's note, as its page has it.
#[derive(Debug, PartialEq)]
pub(super) struct NoteBox {
    /// "Your notes", or whose when the lists' differ.
    pub title: String,
    pub text: String,
    pub on: Vec<Service>,
    /// It can be written now.
    pub ready: bool,
    pub editing: bool,
}

/// Shown where a note is written.
pub(super) const HINT: &str = "Your reactions, or anything to remember";

/// The same note, however a site ends its lines.
fn plain(note: &str) -> String {
    note.replace("\r\n", "\n").trim().to_owned()
}

/// What to say of a note that isn't what it was when it was opened.
pub(super) fn changed(now: &str) -> String {
    match now {
        "" => "This note was deleted on your list since you opened it. Save again to put yours \
               there."
            .to_owned(),
        now => format!(
            "This note was changed on your list since you opened it. Save again to replace it. It \
             says now:\n{now}"
        ),
    }
}

impl App {
    /// A title's note on a list, if it's on that list.
    fn listed_note(&self, service: Service, id: u64) -> Option<String> {
        let e = self.tracking.entry_of(self.kind_of(id), service, id)?;
        Some(plain(&e.notes))
    }

    /// What some of your lists say of a title: the note, or each one's if
    /// they differ.
    fn note_now(&self, of: NoteOf, on: &[Service]) -> String {
        let id = match of {
            NoteOf::Vn(id) => {
                return (self.vn.list.get(&id))
                    .and_then(|e| e.notes.as_deref())
                    .map(plain)
                    .unwrap_or_default();
            }
            NoteOf::Listed(id) => id,
        };
        let notes: Vec<(Service, String)> = (on.iter())
            .filter_map(|s| Some((*s, self.listed_note(*s, id)?)))
            .filter(|(_, n)| !n.is_empty())
            .collect();
        match notes.as_slice() {
            [] => String::new(),
            [(_, n), rest @ ..] if rest.iter().all(|(_, m)| m == n) => n.clone(),
            _ => (notes.iter())
                .map(|(s, n)| format!("{}: {n}", s.name()))
                .collect::<Vec<_>>()
                .join("\n"),
        }
    }

    /// A title's notes: one for all the lists it's on, or each list's when
    /// they say different things. None when it's on no list.
    pub(super) fn note_boxes(&self, of: NoteOf) -> Vec<NoteBox> {
        let editing = |on: &[Service]| {
            (self.note.as_ref()).is_some_and(|n| n.of == of && n.on.as_slice() == on)
        };
        let id = match of {
            NoteOf::Vn(id) => {
                if self.vn.accounts.vndb.is_none() || !self.vn.list.contains_key(&id) {
                    return Vec::new();
                }
                let can = self.vn.accounts.vndb.as_ref().is_some_and(|a| a.can_write);
                return vec![NoteBox {
                    title: "Your notes".into(),
                    text: self.note_now(of, &[]),
                    on: Vec::new(),
                    ready: can && !self.vn.saving.contains(&id),
                    editing: editing(&[]),
                }];
            }
            NoteOf::Listed(id) => id,
        };
        let notes: Vec<(Service, String)> = (self.tracking.services().into_iter())
            .filter_map(|s| Some((s, self.listed_note(s, id)?)))
            .collect();
        if notes.is_empty() {
            return Vec::new();
        }
        let ready = !self.tracking.pending_of(self.kind_of(id), id);
        let mut said = notes.iter().map(|(_, n)| n).filter(|n| !n.is_empty());
        let first = said.next();
        let on: Vec<Service> = notes.iter().map(|(s, _)| *s).collect();
        // (What's being written stays as it was opened.)
        if first.is_none_or(|n| said.all(|m| m == n)) || editing(&on) {
            return vec![NoteBox {
                title: "Your notes".into(),
                text: first.cloned().unwrap_or_default(),
                editing: editing(&on),
                on,
                ready,
            }];
        }
        notes
            .into_iter()
            .map(|(s, text)| NoteBox {
                title: format!("Your notes on {}", s.name()),
                text,
                on: vec![s],
                ready,
                editing: editing(&[s]),
            })
            .collect()
    }

    /// Where a note goes, and who may read it there.
    pub(super) fn note_place(&self, n: &NoteEdit) -> String {
        let place = match (n.of, n.on.as_slice()) {
            (NoteOf::Vn(_), _) => "VNDB".to_owned(),
            (_, on) => (on.iter().map(|s| s.name()))
                .collect::<Vec<_>>()
                .join(" and "),
        };
        format!("Saved on {place}. Anyone who can see your list there may be able to read it.")
    }

    pub(super) fn note_action(&mut self, action: NoteAction) {
        match action {
            NoteAction::Edit(of, on) => {
                let was = self.note_now(of, &on);
                self.note_seq += 1;
                self.note = Some(NoteEdit {
                    of,
                    on,
                    text: was.clone(),
                    was,
                    changed: None,
                    saving: false,
                    seq: self.note_seq,
                });
                // As it is on the sites by now: read again.
                match of {
                    NoteOf::Listed(id) => {
                        let kind = self.kind_of(id).lists();
                        self.tracking.fetched.retain(|(_, k), _| *k != kind);
                    }
                    NoteOf::Vn(_) => self.vn.read_list_again(),
                }
            }
            NoteAction::Cancel => self.note = None,
            NoteAction::Save => self.save_note(),
        }
    }

    fn save_note(&mut self) {
        let Some((of, on)) = (self.note.as_ref())
            .filter(|n| !n.saving)
            .map(|n| (n.of, n.on.clone()))
        else {
            return;
        };
        let now = self.note_now(of, &on);
        let Some(n) = &mut self.note else { return };
        let text = plain(&n.text);
        if text == now {
            self.note = None;
            return;
        }
        if now != n.was {
            n.was = now.clone();
            n.changed = Some(now);
            return;
        }
        match of {
            // (Another change to it is on its way: once that's there.)
            NoteOf::Vn(id) if self.vn.saving.contains(&id) => {}
            NoteOf::Vn(id) => {
                n.saving = true;
                self.save_vn_note(id, text);
            }
            NoteOf::Listed(id) => {
                self.note = None;
                self.change_notes(id, &on, Change::Notes(text));
            }
        }
    }

    /// A list was read again: a note opened and not touched yet is as it's
    /// there now.
    pub(super) fn note_lists_read(&mut self) {
        let Some(n) = &self.note else { return };
        let now = self.note_now(n.of, &n.on);
        if n.saving || plain(&n.text) != n.was || now == n.was {
            return;
        }
        self.note_seq += 1;
        let seq = self.note_seq;
        if let Some(n) = &mut self.note {
            n.text = now.clone();
            n.was = now;
            n.seq = seq;
        }
    }
}
