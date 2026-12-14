//! Settings: other devices, on the phone. Bringing the linked accounts to
//! (or from) another device with a code (shown with its QR code, or typed
//! in or scanned), and syncing them through your own Google Drive.

use serde_json::{Value, json};

use super::form::{big_code, buttons, check, field, heading, link, said};
use super::ui::Ui;
use crate::app::Action;
use crate::app::devices_ui::{DevicesAction as D, MIN_PASSPHRASE};
use crate::pairing::Role;

fn act(a: D) -> Option<Action> {
    Some(Action::Devices(a))
}

/// The section's note, on More.
pub(super) fn note(ui: &Ui) -> String {
    if ui.app.devices.sync.on() {
        "Syncing through Google Drive".to_owned()
    } else {
        "Bring your accounts to another device".to_owned()
    }
}

pub(super) fn items(ui: &mut Ui) -> Vec<Value> {
    let mut items = vec![said(
        "Bring your linked accounts (lists, debrid, Usenet, servers, stores) to another \
         device, so each needn't be signed in to everything again.",
        "muted",
    )];
    items.extend(pairing(ui));
    items.extend(sync(ui));
    items
}

fn pairing(ui: &mut Ui) -> Vec<Value> {
    let d = &ui.app.devices;
    let mut items = vec![heading(
        "With a code",
        Some(
            "Both devices need Ichioshi open and the internet. Show a code on one; type it \
             in or scan it on the other. It works once."
                .to_owned(),
        ),
    )];
    match &d.pairing {
        Some(p) if !p.typed => {
            match &p.shown {
                Some((code, qr)) => {
                    items.push(json!({"t": "qr", "svg": qr}));
                    items.push(big_code(code.clone()));
                    items.push(said(
                        match p.role {
                            Role::Send => "This phone's accounts go to the device that enters it.",
                            Role::Get => "The accounts of the device that enters it come here.",
                        },
                        "",
                    ));
                    items.push(said(
                        "Waiting for the other device (for 10 minutes)…",
                        "muted",
                    ));
                }
                None => items.push(said("Getting a code…", "muted")),
            }
            let cancel = ui.button("Cancel", act(D::Cancel));
            items.push(buttons(vec![cancel], false));
        }
        Some(_) => {
            items.push(said("Connecting to the other device…", "muted"));
            let cancel = ui.button("Cancel", act(D::Cancel));
            items.push(buttons(vec![cancel], false));
        }
        None => {
            let send = ui.button("Show a code to copy from here", act(D::Show(Role::Send)));
            let get = ui.button("Show a code to get accounts here", act(D::Show(Role::Get)));
            items.push(buttons(vec![send, get], false));
            let typed = !d.code.trim().is_empty();
            items.push(field(
                ui,
                "Or the other device's code",
                "ABCD-1234",
                &d.code,
                false,
                |app, v| app.devices.code = v,
            ));
            let get = ui.button(
                "Get its accounts",
                typed.then_some(Action::Devices(D::Enter(Role::Get))),
            );
            let send = ui.button(
                "Copy accounts to it",
                typed.then_some(Action::Devices(D::Enter(Role::Send))),
            );
            items.push(buttons(vec![get, send], true));
            // Scanning the other device's QR code: it fills in the code,
            // then does as the button says.
            for (label, role) in [
                ("Scan it to get its accounts", Role::Get),
                ("Scan it to copy accounts to it", Role::Send),
            ] {
                let set = ui.input(|app, v| app.devices.code = v);
                let then = ui.act(Action::Devices(D::Enter(role)));
                items.push(json!({"t": "scan", "label": label, "set": set, "then": then}));
            }
        }
    }
    let d = &ui.app.devices;
    match &d.said {
        Some(Ok(s)) => items.push(said(s.clone(), "good")),
        Some(Err(e)) => items.push(said(e.clone(), "error")),
        None => {}
    }
    items
}

fn sync(ui: &mut Ui) -> Vec<Value> {
    let s = &ui.app.devices.sync;
    let mut items = vec![heading(
        "Through your Google Drive",
        Some(
            "The accounts stay in step on every device signed in here, in a file in your \
             Drive's hidden app folder, encrypted with a passphrase only you know (never sent \
             or saved). Signing out on one device doesn't sign the others out. (Usenet providers, signed in to with a password, go only with a code.)"
                .to_owned(),
        ),
    )];
    let error = s.error.clone();
    if let Some(job) = &s.signing_in {
        let url = job.url.clone();
        items.push(said("Finish signing in in your browser…", "muted"));
        let cancel = ui.button("Cancel", act(D::SyncCancelSignIn));
        items.push(buttons(vec![cancel], false));
        if let Some(url) = url {
            items.push(link(ui, "Open the sign-in page again ↗", url));
        }
    } else if !s.signed_in() {
        let client = ui.app.sync_client().is_some();
        let sign_in = ui.button(
            "Sign in with Google to sync",
            client.then_some(Action::Devices(D::SyncSignIn)),
        );
        items.push(buttons(vec![sign_in], true));
        if !client {
            items.push(said(
                "This build has no Google client of its own: load yours under Google Drive \
                 first.",
                "muted",
            ));
        }
    } else {
        let email = s.config.email.clone().unwrap_or_default();
        let (on, busy, last) = (s.on(), s.busy, s.last.clone());
        let saves = !s.config.saves_off;
        if on {
            items.push(said(format!("Syncing as {email}"), "good"));
            if let Some((t, what)) = last {
                items.push(said(
                    format!("{what} {}", crate::app::servers_ui::ago(t)),
                    "muted",
                ));
            }
            let now = ui.button("Sync now", (!busy).then_some(Action::Devices(D::SyncNow)));
            let off = ui.button("Turn off", act(D::SyncOff));
            items.push(buttons(vec![now, off], false));
        } else {
            items.push(said(format!("Signed in as {email}"), "warn"));
            items.extend(passphrase(ui));
            let off = ui.button("Turn off", act(D::SyncOff));
            items.push(buttons(vec![off], false));
        }
        items.push(check(
            ui,
            "Sync visual novels' saves too",
            saves,
            |app, on| app.devices_action(D::SyncSaves(on)),
        ));
        items.push(said(
            "Before a game starts and after it closes. Not Steam's games, or those GOG syncs.",
            "muted",
        ));
    }
    if let Some(e) = error {
        items.push(said(e, "error"));
    }
    items
}

/// The passphrase: to open the file there is, or to start one.
fn passphrase(ui: &mut Ui) -> Vec<Value> {
    let s = &ui.app.devices.sync;
    let (note, label) = match s.file_found() {
        None if s.busy => return vec![said("Looking in your Drive…", "muted")],
        None => {
            return vec![said(
                "Couldn't look in your Drive yet; trying again soon.",
                "muted",
            )];
        }
        Some(true) => (
            "Another device already syncs: enter the passphrase you chose there.",
            "Unlock",
        ),
        Some(false) => (
            "Choose a passphrase (at least 8 characters). Every device that syncs needs it; if \
             it's lost, the file can only be started over.",
            "Start syncing",
        ),
    };
    let (busy, found, value) = (s.busy, s.file_found() == Some(true), s.passphrase.clone());
    let typed = !value.is_empty() && !busy;
    let long = value.chars().count() >= MIN_PASSPHRASE;
    let mut items = vec![
        said(note, ""),
        field(ui, "Passphrase", "", &value, true, |app, v| {
            app.devices.sync.passphrase = v
        }),
    ];
    let go = ui.button(label, typed.then_some(Action::Devices(D::SyncUnlock)));
    items.push(buttons(vec![go], true));
    if busy {
        items.push(said("Working out the key (a few seconds)…", "muted"));
    } else if found {
        let over = ui.button(
            "Forgot it? Start over with this passphrase",
            (long && !busy).then_some(Action::Devices(D::SyncStartOver)),
        );
        items.push(buttons(vec![over], false));
    }
    items
}
