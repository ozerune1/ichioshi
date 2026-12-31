//! Dialogs over the page: confirming deletes, the library's languages,
//! Usenet providers, and choosing a Google Drive folder.

use iced::widget::{Column, Row, column, container, row, space, stack};
use iced::{Alignment, Element, Fill};

use super::library::rule;
use super::series::lang_editor;
use super::{Gui, Message, act, edit, nav};
use crate::app::usenet_ui::{Check, Dialog};
use crate::app::{Action, DeleteTarget};
use crate::gdrive::Place;
use crate::usenet::Provider;

use super::style::*;

/// Change the provider being edited.
fn on_form(f: impl Fn(&mut Provider) + Send + Sync + 'static) -> Message {
    edit(move |g| {
        if let Some(Dialog {
            editing: Some((p, _)),
            ..
        }) = &mut g.app.usenet.dialog
        {
            f(p);
        }
    })
}

/// Change the provider list (and save it).
fn on_providers(f: impl Fn(&mut Vec<Provider>) + Send + Sync + 'static) -> Message {
    edit(move |g| {
        f(&mut g.app.usenet.config.providers);
        g.app.usenet.save();
    })
}

fn buttons<'a>(items: Vec<Element<'a, Message>>) -> Element<'a, Message> {
    // A phone's sheet: as many to a line as fit.
    if compact() {
        return Row::with_children(items)
            .spacing(10)
            .wrap()
            .vertical_spacing(8)
            .into();
    }
    let mut r = Row::new().spacing(10).push(space::horizontal());
    for i in items {
        r = r.push(i);
    }
    r.into()
}

impl Gui {
    /// The open dialog, if any, over `base`.
    pub(super) fn dialogs<'a>(&'a self, base: Element<'a, Message>) -> Element<'a, Message> {
        let a = &self.app;
        if let Some((target, name)) = &a.confirm_delete {
            return self.confirm_delete(base, target.clone(), name);
        }
        if let Some(d) = &a.discussion {
            return self.discussion(base, d);
        }
        if let Some(i) = &a.import {
            return self.import_dialog(base, i);
        }
        if a.pages.themes {
            return self.theme_dialog(base);
        }
        if let Some(prefs) = &a.pages.languages {
            let content = column![
                dialog_title(
                    "Languages".into(),
                    Some(
                        "The default audio and subtitles for every series, unless you choose \
                         others on a series' page. Your files keep all of their tracks."
                            .into()
                    )
                ),
                gap(16.0),
                lang_editor(prefs, |p| edit(
                    move |g| g.app.pages.languages = Some(p.clone())
                )),
                gap(20.0),
                buttons(vec![
                    secondary("Cancel", Some(edit(|g| g.app.pages.languages = None))),
                    primary(
                        "Save",
                        Some(edit(|g| {
                            if let Some(p) = g.app.pages.languages.take() {
                                g.app.settings.prefs = p;
                                g.app.recheck_defaults();
                                g.app.pages.last_stats = None;
                            }
                        }))
                    ),
                ]),
            ];
            return dialog(
                base,
                content.into(),
                520.0,
                edit(|g| g.app.pages.languages = None),
            );
        }
        if let Some(d) = &a.usenet.dialog {
            return dialog(
                base,
                self.usenet_dialog(d),
                640.0,
                edit(|g| g.app.usenet.dialog = None),
            );
        }
        if a.drive.browser.is_some() {
            return dialog(
                base,
                self.drive_browser(),
                580.0,
                act(Action::DriveCloseBrowser),
            );
        }
        // (As a dialog has it, so the page is in the same place in the tree
        // of widgets with one and without: else how far it's scrolled and
        // the controller's focus would be lost as one opened or closed.)
        stack![base].into()
    }

    fn confirm_delete<'a>(
        &'a self,
        base: Element<'a, Message>,
        target: DeleteTarget,
        name: &str,
    ) -> Element<'a, Message> {
        let cancel = edit(|g| g.app.confirm_delete = None);
        // A series (manga, visual novel) leaving its library, with what it
        // has here.
        let removing = match target {
            DeleteTarget::Series(id) => Some(Action::RemoveSeries(id)),
            DeleteTarget::Manga(id) => {
                Some(Action::Manga(crate::app::manga_ui::MangaAction::Remove(id)))
            }
            DeleteTarget::Vn(id) => Some(Action::Vn(crate::app::vn_ui::VnAction::Remove(id))),
            _ => None,
        };
        if let Some(confirm) = removing {
            let note = self.app.removal_note(&target, name);
            let content = column![
                dialog_title(format!("Remove {name}?"), Some(note)),
                gap(20.0),
                buttons(vec![
                    secondary("Cancel", Some(cancel.clone())),
                    danger("Remove and delete", Some(act(confirm))),
                ]),
            ];
            return dialog(base, content.into(), 520.0, cancel);
        }
        // A title leaving your lists, or one list copied to the other.
        if let Some((title, note, label, confirm)) = self.app.lists_question(&target, name) {
            let confirm = Some(act(Action::Tracking(confirm)));
            let content = column![
                dialog_title(title, Some(note)),
                gap(20.0),
                buttons(vec![
                    secondary("Cancel", Some(cancel.clone())),
                    danger(label, confirm),
                ]),
            ];
            return dialog(base, content.into(), 520.0, cancel);
        }
        // One episode, chapter or volume: its files.
        let one = match &target {
            DeleteTarget::Episode(id, episode) => Some(Action::DeleteEpisode {
                id: *id,
                episode: *episode,
            }),
            DeleteTarget::Book(id, key) => {
                Some(Action::Manga(crate::app::manga_ui::MangaAction::Delete {
                    id: *id,
                    key: key.clone(),
                }))
            }
            // Everything something has here (from Storage).
            DeleteTarget::Stored(held) => Some(Action::Storage(
                crate::app::storage_ui::StorageAction::Delete(held.clone()),
            )),
            _ => None,
        };
        if let Some(confirm) = one {
            let (title, note) = self
                .app
                .delete_one_question(&target)
                .unwrap_or_else(|| (format!("Delete {name}?"), "This can't be undone.".into()));
            let content = column![
                dialog_title(title, Some(note)),
                gap(20.0),
                buttons(vec![
                    secondary("Cancel", Some(cancel.clone())),
                    danger("Delete", Some(act(confirm))),
                ]),
            ];
            return dialog(base, content.into(), 520.0, cancel);
        }
        // Sonarr's or Radarr's queue: removing it, maybe for good.
        if let DeleteTarget::Queued(kind, id) = target {
            use crate::app::servers_ui::ServersAction;
            let n = kind.name();
            let remove = |blocklist| {
                act(Action::Servers(ServersAction::RemoveQueued {
                    kind,
                    id,
                    blocklist,
                }))
            };
            let content = column![
                dialog_title(
                    format!("Remove from {n}'s queue?"),
                    Some(format!(
                        "This stops downloading “{name}” and removes it, along with anything \
                         downloaded so far, from {n}'s download client. Blocklisting the release \
                         also stops {n} from grabbing it again (it looks for another one)."
                    ))
                ),
                gap(20.0),
                buttons(vec![
                    secondary("Cancel", Some(cancel.clone())),
                    secondary("Remove and blocklist", Some(remove(true))),
                    danger("Remove", Some(remove(false))),
                ]),
            ];
            return dialog(base, content.into(), 520.0, cancel);
        }
        // Sonarr's (or Radarr's) files, or the series itself.
        if let DeleteTarget::ArrFiles(ids) = &target {
            use crate::app::manage_ui::ManageAction;
            let content = column![
                dialog_title(
                    format!("Delete {name}?"),
                    Some("The files are deleted from the server. This can't be undone.".into())
                ),
                gap(20.0),
                buttons(vec![
                    secondary("Cancel", Some(cancel.clone())),
                    danger(
                        "Delete",
                        Some(act(Action::Manage(ManageAction::DeleteFiles(ids.clone()))))
                    ),
                ]),
            ];
            return dialog(base, content.into(), 480.0, cancel);
        }
        if let DeleteTarget::ArrOwner = &target {
            use crate::app::manage_ui::ManageAction;
            let (kind, others) = match &self.app.manage {
                Some(m) => {
                    // Other anime that are seasons of the same series.
                    let others: Vec<&str> = self
                        .app
                        .library
                        .series
                        .iter()
                        .filter(|s| s.anilist_id != m.anilist)
                        .filter(|s| {
                            s.remote.as_ref().is_some_and(|r| match r.arr {
                                crate::library::ArrRef::Sonarr { id, .. } => {
                                    m.kind == crate::servers::arr::Kind::Sonarr && id == m.owner
                                }
                                crate::library::ArrRef::Radarr { id, .. } => {
                                    m.kind == crate::servers::arr::Kind::Radarr && id == m.owner
                                }
                            })
                        })
                        .map(|s| s.title())
                        .collect();
                    (m.kind.name(), others)
                }
                None => ("Sonarr", Vec::new()),
            };
            let mut note =
                format!("This removes “{name}” from {kind}, so it's no longer monitored.");
            if !others.is_empty() {
                note += &format!(
                    " This is the whole series in Sonarr, so these are removed too: {}.",
                    others.join(", ")
                );
            }
            note += " If you also delete the files, that can't be undone.";
            let exclude = self.app.manage.as_ref().is_some_and(|m| m.exclude);
            let delete = |delete_files| {
                act(Action::Manage(ManageAction::Delete {
                    delete_files,
                    exclude,
                }))
            };
            let content = column![
                dialog_title(format!("Delete from {kind}?"), Some(note)),
                gap(14.0),
                check("Don't let import lists add it back", exclude, |on| act(
                    Action::Manage(ManageAction::SetExclude(on))
                )),
                gap(20.0),
                buttons(vec![
                    secondary("Cancel", Some(cancel.clone())),
                    secondary("Delete, keep files", Some(delete(false))),
                    danger("Delete with files", Some(delete(true))),
                ]),
            ];
            return dialog(base, content.into(), 560.0, cancel);
        }
        // Several at once: queue items (remove, maybe blocklisting) or
        // downloads here (deleting their files).
        if let DeleteTarget::Many(items) = &target {
            let queued = items
                .iter()
                .all(|p| matches!(p, crate::app::Picked::Queued(..)));
            let remove = |delete_files: bool, blocklist: bool| {
                act(Action::RemoveMany {
                    items: items.clone(),
                    delete_files,
                    blocklist,
                })
            };
            let (title, note, buttons_row) = if queued {
                (
                    format!("Remove {name} from the queue?"),
                    "This stops the downloads and removes them, along with anything downloaded so \
                     far, from the download client. Blocklisting the releases also stops Sonarr and \
                     Radarr from grabbing them again."
                        .to_owned(),
                    vec![
                        secondary("Cancel", Some(cancel.clone())),
                        secondary("Remove and blocklist", Some(remove(false, true))),
                        danger("Remove", Some(remove(false, false))),
                    ],
                )
            } else {
                (
                    format!("Delete {name}?"),
                    "This removes them and deletes their files from disk. This can't be undone."
                        .to_owned(),
                    vec![
                        secondary("Cancel", Some(cancel.clone())),
                        danger("Delete", Some(remove(true, false))),
                    ],
                )
            };
            let content = column![
                dialog_title(title, Some(note)),
                gap(20.0),
                buttons(buttons_row),
            ];
            return dialog(base, content.into(), 520.0, cancel);
        }
        let note = match target {
            DeleteTarget::Remux(ref path) if path.is_dir() => format!(
                "This deletes the remuxed copies of “{name}” ({}). The episodes in your library \
                 are kept. This can't be undone.",
                path.display()
            ),
            DeleteTarget::Remux(_) => format!(
                "This deletes the remuxed copy “{name}”. The episode in your library is kept. This \
                 can't be undone."
            ),
            _ => format!(
                "This removes “{name}” and deletes its files from disk. This can't be undone."
            ),
        };
        let title = if matches!(target, DeleteTarget::Remux(_)) {
            "Delete remuxed copies?"
        } else {
            "Delete downloaded files?"
        };
        let confirm = match target {
            DeleteTarget::Torrent(id) => Action::Remove {
                id,
                delete_files: true,
            },
            DeleteTarget::Debrid(id) => Action::DebridRemove {
                id,
                delete_files: true,
            },
            DeleteTarget::Usenet(id) => Action::UsenetRemove {
                id,
                delete_files: true,
            },
            DeleteTarget::Remux(path) => Action::DeleteRemux(path),
            DeleteTarget::Series(_)
            | DeleteTarget::Vn(_)
            | DeleteTarget::Manga(_)
            | DeleteTarget::Episode(..)
            | DeleteTarget::Book(..)
            | DeleteTarget::Queued(..)
            | DeleteTarget::Many(_)
            | DeleteTarget::ArrFiles(_)
            | DeleteTarget::ArrOwner
            | DeleteTarget::Stored(_)
            | DeleteTarget::Listed(_)
            | DeleteTarget::ListCopies(_) => unreachable!("asked above"),
        };
        let content = column![
            dialog_title(title.into(), Some(note)),
            gap(20.0),
            buttons(vec![
                secondary("Cancel", Some(cancel.clone())),
                danger("Delete", Some(act(confirm))),
            ]),
        ];
        dialog(base, content.into(), 480.0, cancel)
    }

    /// Importing files into Sonarr or Radarr by hand.
    fn import_dialog<'a>(
        &'a self,
        base: Element<'a, Message>,
        i: &'a crate::app::import_ui::Importing,
    ) -> Element<'a, Message> {
        use crate::app::discover_ui::Loaded;
        use crate::app::import_ui::ImportAction;
        let imp = |a: ImportAction| act(Action::Import(a));
        let name = i.kind.name();
        let close = imp(ImportAction::Close);
        let mut c = column![dialog_title(
            "Manual import".into(),
            Some(match &i.download {
                Some(_) => format!(
                    "The files in this download, and what {name} matched each one to. Choose what \
                     to import, and set the episode for any it couldn't match."
                ),
                None => format!(
                    "Files in a folder on the server (the path as {name} sees it, such as \
                     /downloads/complete/…), and what {name} matched each one to."
                ),
            })
        )]
        .spacing(14);
        if i.download.is_none() {
            c = c.push(
                row![
                    field("Folder on the server", &i.folder)
                        .id("import-folder")
                        .on_input(move |v| imp(ImportAction::Folder(v)))
                        .on_submit(imp(ImportAction::Scan))
                        .width(Fill),
                    secondary(
                        "Find files",
                        (!i.folder.trim().is_empty()).then(|| imp(ImportAction::Scan))
                    ),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
            );
        }
        let choices = self.app.import_choices();
        match &i.candidates {
            None => {}
            Some(Loaded::Loading) => c = c.push(weak(format!("Checking the folder with {name}…"))),
            Some(Loaded::Failed(e)) => {
                c = c.push(error_text(format!("Couldn't check the folder: {e}")))
            }
            Some(Loaded::Ready(list)) if list.is_empty() => {
                c = c.push(weak("There's nothing to import in this folder."));
            }
            Some(Loaded::Ready(list)) => {
                let mut rows = Column::new().spacing(8);
                for (n, cand) in list.iter().enumerate() {
                    let on = i.picked.contains(&n);
                    let mut facts = vec![crate::app::fmt_bytes(cand.size)];
                    facts.extend(cand.quality.clone());
                    facts.extend(cand.group.clone());
                    let which: Element<'_, Message> = if i.kind == crate::servers::arr::Kind::Radarr
                    {
                        text("The movie").size(12).color(muted()).into()
                    } else if !cand.labels.is_empty() && !i.assigned.contains_key(&n) {
                        text(cand.labels.join(", "))
                            .size(12)
                            .font(semi())
                            .color(ink())
                            .into()
                    } else if choices.is_empty() {
                        text("Unknown episode").size(12).color(gold()).into()
                    } else {
                        #[derive(Clone, PartialEq)]
                        struct Choice(u64, String);
                        impl std::fmt::Display for Choice {
                            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                                f.write_str(&self.1)
                            }
                        }
                        let options: Vec<Choice> = choices
                            .iter()
                            .map(|(id, l)| Choice(*id, l.clone()))
                            .collect();
                        let picked = i
                            .assigned
                            .get(&n)
                            .and_then(|id| options.iter().find(|o| o.0 == *id).cloned());
                        dropdown(options, picked, move |ch: Choice| {
                            imp(ImportAction::Assign(n, ch.0))
                        })
                    };
                    let mut info = column![
                        text(clip(&cand.name, 90)).size(13).color(ink()),
                        text(facts.join(" · ")).size(12).color(faint()),
                    ]
                    .spacing(2)
                    .width(Fill);
                    if !cand.rejections.is_empty() {
                        info = info.push(text(cand.rejections.join(" · ")).size(12).color(gold()));
                    }
                    rows = rows.push(
                        row![
                            check("", on, move |v| imp(ImportAction::Pick(n, v))),
                            info,
                            which
                        ]
                        .spacing(10)
                        .align_y(Alignment::Center),
                    );
                }
                c = c.push(iced::widget::scrollable(rows).height(iced::Length::Shrink));
                c = c.push(
                    row![
                        chip("Move", !i.copy, Some(imp(ImportAction::Copy(false)))),
                        chip("Copy", i.copy, Some(imp(ImportAction::Copy(true)))),
                        weak(if i.copy {
                            "The originals stay where they are (files are copied or hard linked)."
                        } else {
                            "The files move into the series' folder."
                        }),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                );
            }
        }
        let n = i.picked.len();
        c = c.push(buttons(vec![
            secondary("Cancel", Some(close.clone())),
            primary(
                format!("Import {n} file{}", if n == 1 { "" } else { "s" }),
                (n > 0 && !i.busy).then(|| imp(ImportAction::Import)),
            ),
        ]));
        dialog(base, c.into(), 760.0, close)
    }

    /// Usenet providers: add, edit, check, order.
    fn usenet_dialog<'a>(&'a self, d: &'a Dialog) -> Element<'a, Message> {
        let title = dialog_title(
            "Usenet providers".into(),
            Some(
                "Articles are downloaded from your main providers in this order. Backup (block) \
                 accounts are only used for articles your main providers are missing."
                    .into(),
            ),
        );
        if let Some((p, new)) = &d.editing {
            return column![title, gap(16.0), provider_form(p, *new)].into();
        }
        let providers = &self.app.usenet.config.providers;
        let count = providers.len();
        let mut list = Column::new().spacing(10);
        if providers.is_empty() {
            list = list.push(weak("No providers yet."));
        }
        for (i, p) in providers.iter().enumerate() {
            let id = p.id;
            let security = if p.tls { "TLS" } else { "no encryption" };
            let role = if p.backup { " · backup" } else { "" };
            let check_state: Element<'_, Message> = match d.checks.get(&id) {
                Some(Check::Running(_)) => weak("Connecting…").into(),
                Some(Check::Done(Ok(()))) => text("✓ Connected and logged in")
                    .size(13)
                    .color(green())
                    .into(),
                Some(Check::Done(Err(e))) => error_text(e.clone()).into(),
                None => small("Check", Some(act(Action::UsenetCheck(id)))),
            };
            let editing = p.clone();
            list = list.push(
                container(
                    column![
                        row![
                            check(p.label().to_owned(), p.enabled, move |on| on_providers(
                                move |ps| {
                                    if let Some(x) = ps.iter_mut().find(|x| x.id == id) {
                                        x.enabled = on;
                                    }
                                }
                            )),
                            weak(format!(
                                "{}:{} · {security} · {}{role}",
                                p.host,
                                p.port,
                                crate::app::counted(p.connections, "connection")
                            )),
                        ]
                        .spacing(12)
                        .align_y(Alignment::Center),
                        row![
                            check_state,
                            space::horizontal(),
                            small(
                                "Move up",
                                (i > 0).then(|| on_providers(move |ps| ps.swap(i, i - 1)))
                            ),
                            small(
                                "Move down",
                                (i + 1 < count).then(|| on_providers(move |ps| ps.swap(i, i + 1)))
                            ),
                            small(
                                "Edit",
                                Some(edit(move |g| {
                                    if let Some(d) = &mut g.app.usenet.dialog {
                                        d.editing = Some((editing.clone(), false));
                                    }
                                }))
                            ),
                            small(
                                "Remove",
                                Some(on_providers(move |ps| ps.retain(|x| x.id != id)))
                            ),
                        ]
                        .spacing(6)
                        .align_y(Alignment::Center),
                    ]
                    .spacing(10),
                )
                .padding(14)
                .width(Fill)
                .style(|_| card_style(surface2().scale_alpha(0.5))),
            );
        }
        column![
            title,
            gap(16.0),
            list,
            gap(16.0),
            row![
                secondary(
                    "Add provider",
                    Some(edit(|g| {
                        if let Some(d) = &mut g.app.usenet.dialog {
                            d.editing = Some((Provider::default(), true));
                        }
                    }))
                ),
                space::horizontal(),
                primary("Done", Some(edit(|g| g.app.usenet.dialog = None))),
            ],
        ]
        .into()
    }

    /// Choosing the Google Drive folder uploads go to.
    fn drive_browser(&self) -> Element<'_, Message> {
        let Some(b) = &self.app.drive.browser else {
            return space().into();
        };
        let mut trail = Row::new().spacing(6).align_y(Alignment::Center);
        let last = b.trail.len().saturating_sub(1);
        for (depth, (name, _)) in b.trail.iter().enumerate() {
            if depth == last {
                trail = trail.push(text(name.clone()).size(14).font(semi()).color(ink()));
            } else {
                trail = trail
                    .push(link(
                        name.clone(),
                        Some(act(Action::DriveBrowseBack(depth))),
                    ))
                    .push(text("›").size(14).color(faint()));
            }
        }
        let mut entries = Column::new().spacing(2);
        match &b.entries {
            None => entries = entries.push(weak("Loading…")),
            Some(Err(e)) => entries = entries.push(error_text(e.clone())),
            Some(Ok(list)) if list.is_empty() => entries = entries.push(weak("No folders here.")),
            Some(Ok(list)) => {
                for entry in list {
                    let into = act(Action::DriveBrowseInto(entry.clone()));
                    let b = iced::widget::button(
                        row![
                            text("▸").size(13).color(accent()),
                            text(entry.name.clone()).size(14).color(ink())
                        ]
                        .spacing(10),
                    )
                    .width(Fill)
                    .padding([8, 10])
                    .on_press(into.clone())
                    .style(|_, status| iced::widget::button::Style {
                        background: Some(fill_color(
                            if matches!(status, iced::widget::button::Status::Hovered) {
                                surface2()
                            } else {
                                iced::Color::TRANSPARENT
                            },
                        )),
                        text_color: ink(),
                        border: rounded(8.0),
                        ..Default::default()
                    });
                    entries = entries.push(nav::target(b, Some(into)).radius(8.0));
                }
            }
        }
        let here = matches!(b.trail.last(), Some((_, Place::Folder(_))));
        let use_label = match b.trail.last() {
            Some((name, Place::Folder(_))) => format!("Upload to “{name}”"),
            _ => "Open a folder to upload to it".to_owned(),
        };
        let mut c = column![
            dialog_title("Choose the upload folder".into(), None),
            gap(10.0),
            trail,
            gap(8.0),
            rule(),
            container(iced::widget::scrollable(entries).style(scroll_style)).height(300),
            rule(),
            gap(10.0),
            buttons(vec![
                secondary("Cancel", Some(act(Action::DriveCloseBrowser))),
                primary(use_label, here.then(|| act(Action::DriveUseFolder))),
            ]),
            gap(16.0),
            weak("Or paste a folder link (such as one shared with you):"),
            row![
                field("https://drive.google.com/drive/folders/…", &b.link)
                    .on_input(|l| edit(move |g| {
                        if let Some(b) = &mut g.app.drive.browser {
                            b.link = l.clone();
                        }
                    }))
                    .on_submit(act(Action::DriveUseLink))
                    .width(Fill),
                secondary(
                    if b.checking_link {
                        "Checking…"
                    } else {
                        "Use link"
                    },
                    (!b.checking_link && !b.link.trim().is_empty())
                        .then(|| act(Action::DriveUseLink))
                ),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        ]
        .spacing(0);
        if let Some(e) = &b.link_error {
            c = c.push(gap(6.0)).push(error_text(e.clone()));
        }
        c.into()
    }
}

/// A Usenet provider's server, account and connections.
fn provider_form<'a>(p: &Provider, new: bool) -> Element<'a, Message> {
    let line = |name: &'static str, input: Element<'a, Message>| -> Element<'a, Message> {
        if compact() {
            if name.is_empty() {
                return input;
            }
            return column![text(name).size(13).color(muted()), input]
                .spacing(4)
                .into();
        }
        row![text(name).size(13).color(muted()).width(110), input]
            .spacing(10)
            .align_y(Alignment::Center)
            .into()
    };
    let number = |n: u16| if n == 0 { String::new() } else { n.to_string() };
    let digits = |s: &str| -> u16 {
        s.chars()
            .filter(char::is_ascii_digit)
            .collect::<String>()
            .parse()
            .unwrap_or(0)
    };
    let set_host = |v: String| on_form(move |p| p.host = v.clone());
    let set_user = |v: String| on_form(move |p| p.username = v.clone());
    let set_password = |v: String| on_form(move |p| p.password = v.clone());
    let tls = p.tls;
    let save_ok = !p.host.trim().is_empty() && p.port > 0 && p.connections > 0;
    column![
        text(if new {
            "Add a provider"
        } else {
            "Edit provider"
        })
        .size(16)
        .font(semi())
        .color(ink()),
        line(
            "Name",
            field("e.g. Eweka", &p.name)
                .on_input(|v| on_form(move |p| p.name = v.clone()))
                .into()
        ),
        line(
            "Server",
            pasteable(
                field("news.example.com", &p.host).on_input(set_host),
                set_host
            )
        ),
        line(
            "Port",
            row![
                field("563", &number(p.port))
                    .on_input(move |v| {
                        let port = digits(&v);
                        on_form(move |p| p.port = port)
                    })
                    .width(100),
                check("Encrypted (TLS)", tls, |on| on_form(move |p| {
                    p.tls = on;
                    p.port = match (on, p.port) {
                        (true, 119) => 563,
                        (false, 563) => 119,
                        (_, port) => port,
                    };
                })),
            ]
            .spacing(14)
            .align_y(Alignment::Center)
            .into()
        ),
        line(
            "Username",
            pasteable(field("", &p.username).on_input(set_user), set_user)
        ),
        line(
            "Password",
            pasteable(
                field("", &p.password).secure(true).on_input(set_password),
                set_password
            )
        ),
        line(
            "Connections",
            row![
                field("20", &number(p.connections))
                    .on_input(move |v| {
                        let n = digits(&v).min(100);
                        on_form(move |p| p.connections = n)
                    })
                    .width(100),
                weak("How many your plan allows (often 20–60). More is faster."),
            ]
            .spacing(14)
            .align_y(Alignment::Center)
            .into()
        ),
        line(
            "",
            check(
                "Backup (block) account: only used for articles your other providers don't have",
                p.backup,
                |on| on_form(move |p| p.backup = on)
            )
        ),
        gap(8.0),
        buttons(vec![
            secondary(
                "Cancel",
                Some(edit(|g| {
                    if let Some(d) = &mut g.app.usenet.dialog {
                        d.editing = None;
                    }
                }))
            ),
            primary(
                "Save",
                save_ok.then(|| edit(|g| {
                    let Some(d) = &mut g.app.usenet.dialog else {
                        return;
                    };
                    let Some((mut p, new)) = d.editing.take() else {
                        return;
                    };
                    p.host = p.host.trim().to_owned();
                    let config = &mut g.app.usenet.config;
                    if new {
                        config.add(p);
                    } else if let Some(slot) = config.providers.iter_mut().find(|x| x.id == p.id) {
                        d.checks.remove(&p.id);
                        *slot = p;
                    }
                    g.app.usenet.save();
                }))
            ),
        ]),
    ]
    .spacing(12)
    .into()
}
