//! Settings: other devices. Bringing this device's linked accounts to
//! another (a code to show or type in, with its QR code), and syncing them
//! through an encrypted file in your own Google Drive.

use iced::widget::{column, container, row, svg};
use iced::{Alignment, Element, Fill};

use super::library::rule;
use super::series::open_url;
use super::style::*;
use super::{Gui, Message, act};
use crate::app::Action;
use crate::app::devices_ui::{DevicesAction, MIN_PASSPHRASE};
use crate::app::servers_ui::ago;
use crate::pairing::Role;

fn dev(a: DevicesAction) -> Message {
    act(Action::Devices(a))
}

impl Gui {
    pub(super) fn devices_section(&self) -> Element<'_, Message> {
        column![self.pairing_section(), rule(), self.sync_section()]
            .spacing(16)
            .into()
    }

    /// A code, shown or typed in.
    fn pairing_section(&self) -> Element<'_, Message> {
        let d = &self.app.devices;
        let mut c = column![
            text("With a code").size(15).font(semi()).color(ink()),
            weak(
                "Both devices need Ichioshi open and the internet. On one, show a code; on the \
                 other, type it in (or, on a phone, scan it). The code works once."
            ),
        ]
        .spacing(10);
        match &d.pairing {
            Some(p) if !p.typed => {
                let what = match p.role {
                    Role::Send => "This device's accounts go to the device that enters it.",
                    Role::Get => "The accounts of the device that enters it come here.",
                };
                c = c.push(match &p.shown {
                    Some((code, qr)) => row![
                        container(
                            svg(svg::Handle::from_memory(qr.clone().into_bytes()))
                                .width(180.0)
                                .height(180.0)
                        )
                        .padding(8)
                        .style(|_| container::Style {
                            background: Some(iced::Color::WHITE.into()),
                            border: rounded(8.0),
                            ..Default::default()
                        }),
                        column![
                            text(code.clone()).size(28).font(bold()).color(ink()),
                            body(what),
                            weak("Waiting for the other device (for 10 minutes)…"),
                            small("Cancel", Some(dev(DevicesAction::Cancel))),
                        ]
                        .spacing(10),
                    ]
                    .spacing(18)
                    .align_y(Alignment::Center)
                    .into(),
                    None => Element::from(
                        row![
                            weak("Getting a code…"),
                            small("Cancel", Some(dev(DevicesAction::Cancel))),
                        ]
                        .spacing(10)
                        .align_y(Alignment::Center),
                    ),
                });
            }
            Some(_) => {
                c = c.push(
                    row![
                        weak("Connecting to the other device…"),
                        small("Cancel", Some(dev(DevicesAction::Cancel))),
                    ]
                    .spacing(10)
                    .align_y(Alignment::Center),
                );
            }
            None => {
                c = c
                    .push(
                        row![
                            secondary(
                                "Show a code to copy accounts from here",
                                Some(dev(DevicesAction::Show(Role::Send)))
                            ),
                            secondary(
                                "Show a code to get accounts here",
                                Some(dev(DevicesAction::Show(Role::Get)))
                            ),
                        ]
                        .spacing(10)
                        .wrap()
                        .vertical_spacing(8),
                    )
                    .push(
                        row![
                            field("The other device's code", &d.code)
                                .on_input(|t| dev(DevicesAction::SetCode(t)))
                                .width(220.0),
                            small(
                                "Get its accounts",
                                (!d.code.trim().is_empty())
                                    .then(|| dev(DevicesAction::Enter(Role::Get)))
                            ),
                            small(
                                "Copy accounts to it",
                                (!d.code.trim().is_empty())
                                    .then(|| dev(DevicesAction::Enter(Role::Send)))
                            ),
                        ]
                        .spacing(10)
                        .align_y(Alignment::Center)
                        .wrap()
                        .vertical_spacing(8),
                    );
            }
        }
        match &d.said {
            Some(Ok(s)) => c = c.push(text(s.clone()).size(13).color(green())),
            Some(Err(e)) => c = c.push(error_text(e.clone())),
            None => {}
        }
        c.into()
    }

    /// Syncing through Google Drive.
    fn sync_section(&self) -> Element<'_, Message> {
        let s = &self.app.devices.sync;
        let mut c = column![
            text("Through your Google Drive")
                .size(15)
                .font(semi())
                .color(ink()),
            weak(
                "The accounts stay in step on every device signed in here, in a file in your \
                 Drive's hidden app folder, encrypted with a passphrase only you know (never \
                 sent or saved). Signing out on one device doesn't sign the others out. (Usenet providers, signed in to with a password, go only with a code.)"
            ),
        ]
        .spacing(10);
        if let Some(job) = &s.signing_in {
            let mut r = row![
                weak("Finish signing in in your browser…"),
                small("Cancel", Some(dev(DevicesAction::SyncCancelSignIn))),
            ]
            .spacing(10)
            .align_y(Alignment::Center);
            if let Some(url) = &job.url {
                r = r.push(link(
                    "Open the sign-in page again ↗",
                    Some(open_url(url.clone())),
                ));
            }
            c = c.push(r);
        } else if !s.signed_in() {
            let client = self.app.sync_client().is_some();
            c = c.push(primary(
                "Sign in with Google to sync",
                client.then(|| dev(DevicesAction::SyncSignIn)),
            ));
            if !client {
                c = c.push(weak(
                    "Syncing signs in with your own Google client: load it under Google Drive \
                     (in Settings on a computer) first.",
                ));
            }
        } else {
            let email = s.config.email.clone().unwrap_or_default();
            let mut top = row![
                dot(if s.on() { green() } else { gold() }),
                body(if s.on() {
                    format!("Syncing as {email}")
                } else {
                    format!("Signed in as {email}")
                }),
            ]
            .spacing(10)
            .align_y(Alignment::Center);
            if s.on() {
                if let Some((t, what)) = &s.last {
                    top = top.push(weak(format!("{what} {}", ago(*t))));
                }
                top = top.push(small(
                    "Sync now",
                    (!s.busy).then(|| dev(DevicesAction::SyncNow)),
                ));
            }
            top = top.push(link("Turn off", Some(dev(DevicesAction::SyncOff))));
            c = c.push(top.wrap().vertical_spacing(8));
            if !s.on() {
                c = c.push(self.passphrase_box());
            }
            c = c.push(check(
                "Sync visual novels' saves too (before a game starts and after it closes; \
                 not Steam's or those GOG syncs)",
                !s.config.saves_off,
                |on| dev(DevicesAction::SyncSaves(on)),
            ));
        }
        if let Some(e) = &s.error {
            c = c.push(error_text(e.clone()));
        }
        c.into()
    }

    /// The passphrase: to open the file there is, or to start one.
    fn passphrase_box(&self) -> Element<'_, Message> {
        let s = &self.app.devices.sync;
        let (note, button) = match s.file_found() {
            None if s.busy => return weak("Looking in your Drive…").into(),
            None => return weak("Couldn't look in your Drive yet; trying again soon.").into(),
            Some(true) => (
                "Another device already syncs: enter the passphrase you chose there.",
                "Unlock",
            ),
            Some(false) => (
                "Choose a passphrase (at least 8 characters). Every device that syncs needs it; \
                 if it's lost, the file can only be started over.",
                "Start syncing",
            ),
        };
        let typed = !s.passphrase.is_empty() && !s.busy;
        let mut c = column![
            body(note),
            row![
                field("Passphrase", &s.passphrase)
                    .secure(true)
                    .on_input(|t| dev(DevicesAction::SetPassphrase(t)))
                    .on_submit_maybe(typed.then(|| dev(DevicesAction::SyncUnlock)))
                    .width(Fill),
                primary(button, typed.then(|| dev(DevicesAction::SyncUnlock))),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        ]
        .spacing(10);
        if s.busy {
            c = c.push(weak("Working out the key (a few seconds)…"));
        } else if s.file_found() == Some(true) {
            c = c.push(
                row![
                    weak("Forgot it?"),
                    link(
                        "Start over with the passphrase typed",
                        (s.passphrase.chars().count() >= MIN_PASSPHRASE)
                            .then(|| dev(DevicesAction::SyncStartOver)),
                    ),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            );
        }
        c.into()
    }
}
