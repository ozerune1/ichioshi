//! More: how things are, the playlist, and the settings' groups (each a
//! page of its own on the phone).

use serde_json::{Value, json};

use super::form::{
    Change, boxed, buttons, check, chips, copy, field, heading, lang_menus, link, said, select,
    text,
};
use super::ui::Ui;
use crate::app::servers_ui::{ServersAction, ago};
use crate::app::storage_ui::StorageAction;
use crate::app::tracking_ui::TrackingAction;
use crate::app::{Action, App, EngineState};
use crate::debrid::Provider as DebridProvider;
use crate::prefs::LangPrefs;
use crate::servers::LibraryMode;
use crate::servers::arr::Kind;
use crate::tracking::Service;

pub(super) fn page(ui: &mut Ui) -> Value {
    let app = ui.app;
    let lists = signed_in_as(app);
    let sections = vec![
        section(
            "theme",
            "◐",
            "Theme",
            app.settings.theme.name().to_owned(),
            themes(ui),
        ),
        section(
            "library",
            "▦",
            "Library",
            if app.servers_mode() {
                "Jellyfin, Sonarr and Radarr".to_owned()
            } else {
                app.library_dir().display().to_string()
            },
            library(ui),
        ),
        section(
            "languages",
            "A",
            "Languages",
            app.settings.prefs.summary(),
            languages(ui),
        ),
        section(
            "downloading",
            "↓",
            "Downloading",
            match (app.debrid.service(), app.usenet.active()) {
                (Some(s), true) => format!("Usenet first, then {s}"),
                (Some(s), false) => format!("Via {s}"),
                (None, true) => "Usenet first, then BitTorrent".to_owned(),
                (None, false) => "BitTorrent, not seeded except in a watch party".to_owned(),
            },
            downloading(ui),
        ),
        section(
            "usenet",
            "≡",
            "Usenet",
            if app.usenet.active() {
                "On".to_owned()
            } else {
                "Providers".to_owned()
            },
            usenet(ui),
        ),
        section(
            "lists",
            "✓",
            "Lists",
            if lists.is_empty() {
                "AniList, MyAnimeList, VNDB, Steam, GOG".to_owned()
            } else {
                lists.join(", ")
            },
            list_settings(ui),
        ),
        section(
            "party",
            "◎",
            "Watch party",
            match (app.party_size(), app.party_host_name()) {
                (Some(n), Some(host)) => format!("In {host}'s party · {n} people"),
                (Some(1), None) => "Hosting · waiting for friends".to_owned(),
                (Some(n), None) => format!("Hosting · {n} people"),
                (None, _) => "Watch or read together".to_owned(),
            },
            party(ui),
        ),
        section(
            "devices",
            "↔",
            "Other devices",
            super::devices::note(ui),
            super::devices::items(ui),
        ),
        section(
            "drive",
            "☁\u{fe0e}",
            "Google Drive",
            match (super::drive::running(app), &app.drive.account.email) {
                (Some(run), _) => super::drive::uploading(run),
                (None, Some(email)) if app.drive.drive.is_some() => format!("Signed in as {email}"),
                _ => "Upload your playlist's episodes".to_owned(),
            },
            super::drive::items(ui, false),
        ),
        section(
            "player",
            "▶",
            "Player",
            "Skip openings, autoplay, Windows games".to_owned(),
            player(ui),
        ),
        section(
            "updates",
            "⬆",
            "Updates",
            match app.update.release() {
                Some(r) if r.is_newer() => format!("{} is available", r.name),
                _ => format!("Ichioshi {}", crate::update::Version::current()),
            },
            updates(ui),
        ),
    ];
    let playlist = app.playlist.items.len();
    json!({
        "kind": "more",
        "status": status(app),
        "playlist": {
            "note": match playlist {
                0 => "Episodes to watch in order, upload to Google Drive, or export".to_owned(),
                1 => "1 episode".to_owned(),
                n => format!("{n} episodes"),
            },
            "id": ui.act(Action::OpenPlaylist),
        },
        "storage": {
            "note": "What's stored on this phone to watch, read or play offline",
            "id": ui.act(Action::Storage(StorageAction::Open)),
        },
        "sections": sections,
    })
}

/// How the app looks: every theme (the app has a picture of each), the
/// one it's in marked.
fn themes(ui: &mut Ui) -> Vec<Value> {
    let now = ui.app.settings.theme;
    let options: Vec<Value> = crate::look::Look::ALL
        .iter()
        .map(|look| {
            json!({
                "key": look.key(),
                "name": look.name(),
                "about": look.about(),
                "on": *look == now,
                "id": ui.act(Action::SetTheme(*look)),
            })
        })
        .collect();
    vec![
        said(
            "Changes how Ichioshi looks. The layout stays the same.",
            "muted",
        ),
        json!({"t": "themes", "options": options}),
    ]
}

fn section(key: &str, icon: &str, name: &str, note: String, items: Vec<Value>) -> Value {
    json!({"key": key, "icon": icon, "name": name, "note": note, "items": items})
}

/// How downloading is (the engine, a debrid service), as the desktop's
/// sidebar says.
fn status(app: &App) -> Vec<Value> {
    let (tone, line) = if !app.party.share.seeding.is_empty() {
        // The one time anything's seeded: to a watch party's members.
        ("good", "Sharing the episode with your party".to_owned())
    } else if let Some(service) = app.debrid.service() {
        ("good", format!("Downloads via {service}"))
    } else {
        match &app.engine {
            EngineState::Off => ("muted", "Ready · not seeding".into()),
            EngineState::WaitingForVpn(_) => ("warn", "Connecting to the VPN…".into()),
            EngineState::Starting => ("warn", "Starting the torrent engine…".into()),
            EngineState::Ready(_) => ("good", "Ready · not seeding".into()),
            EngineState::Failed(_) => ("error", "The torrent engine failed".into()),
        }
    };
    let (episodes, _) = app.shown_episodes();
    let mut lines = vec![json!({"text": line, "tone": tone})];
    if let Some(run) = super::drive::running(app) {
        lines.push(json!({
            "text": format!(
                "{} to Google Drive · {:.0}%",
                super::drive::uploading(run),
                run.progress * 100.0
            ),
            "tone": "muted",
        }));
    }
    lines.push(json!({"text": format!("{} in your library", crate::app::counted(episodes, "episode")), "tone": "faint"}));
    lines
}

fn signed_in_as(app: &App) -> Vec<String> {
    let c = &app.tracking.config;
    let mut names = Vec::new();
    if let Some(u) = &c.anilist.user {
        names.push(format!("AniList · {}", u.name));
    }
    if let Some(u) = &c.mal.user {
        names.push(format!("MyAnimeList · {u}"));
    }
    names
}

fn library(ui: &mut Ui) -> Vec<Value> {
    let mut items = library_items(ui);
    let app = ui.app;
    items.push(heading("Once you've finished", None));
    items.push(check(
        ui,
        "Delete episodes, chapters and volumes after you finish them",
        app.settings.delete_finished,
        |app, on| app.settings.delete_finished = on,
    ));
    items.push(said(crate::app::DELETE_FINISHED_NOTE, "muted"));
    items.push(heading("18+", Some(crate::app::ADULT_NOTE.into())));
    items.push(check(ui, "Show 18+", app.settings.adult, |app, on| {
        app.set_adult(on)
    }));
    items.push(check(
        ui,
        "Put 18+ titles on your AniList and MyAnimeList lists",
        app.settings.adult_lists,
        |app, on| app.settings.adult_lists = on,
    ));
    items.push(said(
        "When off, watching or reading them doesn't change your lists.",
        "muted",
    ));
    items
}

fn library_items(ui: &mut Ui) -> Vec<Value> {
    let app = ui.app;
    let on_servers = app.servers_mode();
    let mode = chips(
        ui,
        vec![
            (
                "On this phone".into(),
                !on_servers,
                Box::new(|app: &mut App| {
                    app.perform(Action::Servers(ServersAction::SetMode(LibraryMode::Local)))
                }),
            ),
            (
                "Jellyfin, Sonarr and Radarr".into(),
                on_servers,
                Box::new(|app: &mut App| {
                    app.perform(Action::Servers(ServersAction::SetMode(
                        LibraryMode::Servers,
                    )))
                }),
            ),
        ],
    );
    if !on_servers {
        return vec![
            said(
                "Each series has a separate folder here, and downloads go straight into it.",
                "muted",
            ),
            mode,
            field(
                ui,
                "Library folder",
                "",
                &app.settings.library_dir.display().to_string(),
                false,
                |app, t| app.settings.library_dir = t.into(),
            ),
            check(
                ui,
                "Prefer dual-audio releases",
                app.settings.prefer_dual_audio,
                |app, on| app.settings.prefer_dual_audio = on,
            ),
        ];
    }
    let s = &app.servers;
    let mut items = vec![
        said(
            "Sonarr and Radarr manage and download your anime. Jellyfin streams it and remembers \
             what you've watched. The library on this phone stays as it is for when you switch \
             back.",
            "muted",
        ),
        mode,
    ];
    // Jellyfin.
    let j = &s.config.jellyfin;
    let mut jellyfin = vec![heading(
        "Jellyfin",
        Some("Plays your library and remembers where you left off.".into()),
    )];
    if j.signed_in() {
        jellyfin.push(said(
            format!(
                "Signed in as {} on {} ({})",
                j.username,
                j.server_name.as_deref().unwrap_or("Jellyfin"),
                crate::servers::base(&j.url)
            ),
            "good",
        ));
        let out = ui.button("Sign out", Some(Action::Servers(ServersAction::SignOut)));
        jellyfin.push(buttons(vec![out], false));
    } else {
        jellyfin.push(field(
            ui,
            "Address",
            "https://jellyfin.example.com",
            &j.url,
            false,
            |app, v| app.servers.config.jellyfin.url = v,
        ));
        jellyfin.push(field(ui, "Username", "", &j.username, false, |app, v| {
            app.servers.config.jellyfin.username = v
        }));
        jellyfin.push(field(ui, "Password", "", &s.password, true, |app, v| {
            app.servers.password = v
        }));
        let sign_in = ui.button(
            if s.signing_in {
                "Signing in…"
            } else {
                "Sign in"
            },
            (!s.signing_in).then_some(Action::Servers(ServersAction::SignIn)),
        );
        jellyfin.push(buttons(vec![sign_in], true));
        jellyfin.push(said(
            "Your password isn't saved. Jellyfin gives Ichioshi an access token instead.",
            "faint",
        ));
    }
    if let Some(e) = &s.jellyfin_error {
        jellyfin.push(said(e.clone(), "error"));
    }
    jellyfin.push(said(
        format!(
            "Episodes saved from Jellyfin to watch offline go to {}",
            app.library_dir().join("Offline").display()
        ),
        "faint",
    ));
    items.push(boxed(jellyfin));
    for kind in [Kind::Sonarr, Kind::Radarr] {
        items.push(boxed(arr(ui, kind)));
    }
    let when = if s.refreshing {
        "Loading from your servers…".to_owned()
    } else if let Some(t) = s.refreshed {
        format!("Updated {}", ago(t))
    } else if s.config.any() {
        "Not loaded yet".to_owned()
    } else {
        "Set up Sonarr or Radarr to see your library".to_owned()
    };
    items.push(said(when, "muted"));
    let again = ui.button(
        "Refresh",
        (s.config.any() && !s.refreshing).then_some(Action::Servers(ServersAction::Refresh)),
    );
    items.push(buttons(vec![again], false));
    for p in &s.problems {
        items.push(said(p.clone(), "error"));
    }
    items
}

/// Sonarr's or Radarr's address and key, and what anime are added with.
fn arr(ui: &mut Ui, kind: Kind) -> Vec<Value> {
    use crate::app::discover_ui::Loaded;
    let s = &ui.app.servers;
    let account = match kind {
        Kind::Sonarr => &s.config.sonarr,
        Kind::Radarr => &s.config.radarr,
    };
    let (what, port) = match kind {
        Kind::Sonarr => ("Manages and downloads series.", 8989),
        Kind::Radarr => ("Manages and downloads movies.", 7878),
    };
    fn account_of(app: &mut App, kind: Kind) -> &mut crate::servers::ArrAccount {
        match kind {
            Kind::Sonarr => &mut app.servers.config.sonarr,
            Kind::Radarr => &mut app.servers.config.radarr,
        }
    }
    let about = s.about.get(&kind);
    let mut items = vec![
        heading(kind.name(), Some(what.into())),
        field(
            ui,
            "Address",
            &format!("http://nas:{port}"),
            &account.url,
            false,
            move |app, v| account_of(app, kind).url = v,
        ),
        field(
            ui,
            "API key",
            "In its Settings › General",
            &account.api_key,
            true,
            move |app, v| account_of(app, kind).api_key = v,
        ),
    ];
    let checking = matches!(about, Some(Loaded::Loading));
    let check_it = ui.button(
        if checking { "Checking…" } else { "Check" },
        (!checking).then_some(Action::Servers(ServersAction::Check(kind))),
    );
    items.push(buttons(vec![check_it], false));
    match about {
        Some(Loaded::Failed(e)) => items.push(said(e.clone(), "error")),
        Some(Loaded::Ready(about)) => {
            items.push(said(format!("{} {}", kind.name(), about.version), "good"));
            let profiles = about
                .profiles
                .iter()
                .map(|p| {
                    let id = p.id;
                    (
                        p.name.clone(),
                        account.quality_profile == Some(id),
                        Box::new(move |app: &mut App| {
                            account_of(app, kind).quality_profile = Some(id);
                        }) as Change,
                    )
                })
                .collect();
            items.push(select(ui, "Quality profile for new anime", profiles));
            let folders = about
                .folders
                .iter()
                .map(|f| {
                    let path = f.path.clone();
                    (
                        f.to_string(),
                        account.root_folder.as_ref() == Some(&f.path),
                        Box::new(move |app: &mut App| {
                            account_of(app, kind).root_folder = Some(path.clone());
                        }) as Change,
                    )
                })
                .collect();
            items.push(select(ui, "Folder for new anime", folders));
        }
        _ if account.is_set() => items.push(said(
            "Check the connection to choose the settings for new anime.",
            "muted",
        )),
        _ => {}
    }
    items
}

fn languages(ui: &mut Ui) -> Vec<Value> {
    let prefs = ui.app.settings.prefs.clone();
    let set = |prefs: LangPrefs| -> Change {
        Box::new(move |app: &mut App| {
            app.settings.prefs = prefs.clone();
            app.recheck_defaults();
            app.pages.last_stats = None;
        })
    };
    let mut items = vec![said(
        "The default audio and subtitles for the player and your library files (every track is \
         kept). You can set different languages on a series' page.",
        "muted",
    )];
    items.extend(lang_menus(ui, &prefs, set));
    items
}

fn downloading(ui: &mut Ui) -> Vec<Value> {
    let torrents = ui.app.settings.torrents;
    let use_torrents = check(ui, "Use torrents", torrents, |app, on| {
        app.settings.torrents = on
    });
    let d = &ui.app.debrid;
    let enabled = d.config.enabled;
    let mut items = vec![
        use_torrents,
        said(
            "When on, Ichioshi tries torrents first, then direct downloads. When off, it only \
             uses direct downloads (original release files first).",
            "muted",
        ),
        chips(
            ui,
            vec![
                (
                    "BitTorrent, on this phone".into(),
                    !enabled,
                    Box::new(|app: &mut App| app.perform(Action::DebridSetEnabled(false))),
                ),
                (
                    "A debrid service".into(),
                    enabled,
                    Box::new(|app: &mut App| app.perform(Action::DebridSetEnabled(true))),
                ),
            ],
        ),
    ];
    if !enabled {
        items.push(said(
            "Uploading is off: torrents aren't seeded, and each one stops as soon as the files \
             you chose are complete. The one exception is a watch party, where the episode is \
             shared with members who can only download with BitTorrent, until they have it.",
            "muted",
        ));
        return items;
    }
    let provider = d.config.provider;
    let providers = DebridProvider::ALL
        .into_iter()
        .map(|p| {
            (
                p.name().to_owned(),
                p == provider,
                Box::new(move |app: &mut App| {
                    app.debrid.config.provider = p;
                    app.debrid.save();
                    app.debrid.account = None;
                    app.perform(Action::DebridCheck);
                }) as Change,
            )
        })
        .collect();
    items.push(chips(ui, providers));
    let key = d.config.keys.get(&provider).cloned().unwrap_or_default();
    items.push(field(ui, "API key", "", &key, true, move |app, k| {
        app.debrid.config.keys.insert(provider, k);
        app.debrid.save();
        app.debrid.account = None;
    }));
    let check_it = ui.button(
        "Check",
        d.config
            .key(provider)
            .is_some()
            .then_some(Action::DebridCheck),
    );
    items.push(buttons(vec![check_it], false));
    items.push(link(
        ui,
        &format!("Get your {} API key ↗", provider.name()),
        provider.key_page().to_owned(),
    ));
    match &d.account {
        _ if d.checking => items.push(said("Checking…", "muted")),
        Some((p, Ok(a))) if *p == provider => {
            let until = a
                .until
                .as_deref()
                .map(|u| format!(" until {u}"))
                .unwrap_or_default();
            items.push(if a.premium {
                said(format!("✓ {} · premium{until}", a.name), "good")
            } else {
                said(
                    format!("{} · not premium: downloads may not work", a.name),
                    "warn",
                )
            });
        }
        Some((p, Err(e))) if *p == provider => items.push(said(e.clone(), "error")),
        _ if d.config.key(provider).is_none() => {
            items.push(said("Add your API key to download.", "warn"))
        }
        _ => {}
    }
    items.push(said(
        format!(
            "{} downloads each torrent on its servers, then this phone downloads just the files \
             you pick over HTTPS. No BitTorrent traffic comes from this phone.",
            provider.name()
        ),
        "faint",
    ));
    items
}

fn usenet(ui: &mut Ui) -> Vec<Value> {
    let app = ui.app;
    let mut items = vec![said(
        "Releases on Usenet (AnimeTosho, TsukiHime) download from there. The rest download as \
         torrents.",
        "muted",
    )];
    let providers: Vec<_> = app
        .usenet
        .config
        .providers
        .iter()
        .filter(|p| p.usable())
        .collect();
    if providers.is_empty() {
        items.push(text("No providers yet."));
    }
    for p in providers {
        items.push(said(
            format!(
                "{} · {}{}",
                p.label(),
                crate::app::counted(p.connections, "connection"),
                if p.backup { " · backup" } else { "" }
            ),
            "good",
        ));
    }
    let open = ui.button("Providers…", Some(Action::UsenetOpenProviders));
    items.push(buttons(vec![open], false));
    items
}

fn list_settings(ui: &mut Ui) -> Vec<Value> {
    let mut items = vec![said(
        "Sign in to update your lists from Ichioshi. Changes go to every list you're signed in to.",
        "muted",
    )];
    items.push(boxed(account(ui, Service::AniList)));
    items.push(boxed(account(ui, Service::Mal)));
    items.extend(lists_health(ui));
    let on = ui.app.tracking.config.sync_watched;
    items.push(check(
        ui,
        "Update my progress when I finish an episode in the player",
        on,
        |app, on| {
            app.tracking.config.sync_watched = on;
            app.tracking.save();
        },
    ));
    // Visual novels: VNDB, Steam, GOG.
    for b in super::vn::settings(ui) {
        items.push(boxed(b));
    }
    items
}

/// Changes that haven't got to your lists, and what the lists say
/// differently.
fn lists_health(ui: &mut Ui) -> Vec<Value> {
    use crate::app::list_changes::{CHECKS_NOTE, checks_title, copy_all};
    const SHOWN: usize = 25;
    let mut out = Vec::new();
    let waiting = ui.app.waiting_changes();
    if !waiting.is_empty() {
        out.push(heading("Changes not saved yet", None));
        out.push(said(
            "Kept on this phone until each site has them.",
            "muted",
        ));
        for j in waiting {
            let mut items = vec![
                heading(j.title, None),
                text(j.change),
                said(j.why, if j.late { "warn" } else { "muted" }),
            ];
            if j.late {
                let (again, forget) = (
                    TrackingAction::Retry(Some(j.id)),
                    TrackingAction::Discard(j.id),
                );
                let list = vec![
                    ui.button("Try again", Some(Action::Tracking(again))),
                    ui.button("Discard", Some(Action::Tracking(forget))),
                ];
                items.push(buttons(list, false));
            }
            out.push(boxed(items));
        }
    }
    let checks = ui.app.list_checks();
    if checks.is_empty() {
        return out;
    }
    out.push(heading(checks_title(checks.len()), None));
    out.push(said(CHECKS_NOTE, "muted"));
    let mut press = |list: Vec<(String, TrackingAction)>| {
        let list = (list.into_iter())
            .map(|(label, action)| ui.button(label, Some(Action::Tracking(action))))
            .collect();
        buttons(list, false)
    };
    let all = copy_all(&checks);
    if !all.is_empty() {
        out.push(press(all));
    }
    let more = checks.len().saturating_sub(SHOWN);
    for c in checks.into_iter().take(SHOWN) {
        let mut items = vec![heading(c.title, None)];
        items.extend(c.says.into_iter().map(|s| said(s, "muted")));
        items.push(press(c.fixes));
        out.push(boxed(items));
    }
    if more > 0 {
        out.push(said(format!("And {more} more."), "muted"));
    }
    out
}

/// Signed in, signing in, or how to.
fn account(ui: &mut Ui, service: Service) -> Vec<Value> {
    let t = &ui.app.tracking;
    let mut items = vec![heading(service.name(), None)];
    if let Some(e) = t.errors.get(&service) {
        items.push(said(e.clone(), "error"));
    }
    if t.signed_in(service) {
        let who = match service {
            Service::AniList => t.config.anilist.user.as_ref().map(|u| u.name.clone()),
            Service::Mal => t.config.mal.user.clone(),
        }
        .unwrap_or_default();
        items.push(said(format!("Signed in as {who}"), "good"));
        let out = ui.button(
            "Sign out",
            Some(Action::Tracking(TrackingAction::SignOut(service))),
        );
        items.push(buttons(vec![out], false));
        return items;
    }
    if let Some(job) = t.signing_in.as_ref().filter(|j| j.service == service) {
        items.push(said("Finish signing in using your browser…", "muted"));
        let cancel = ui.button(
            "Cancel",
            Some(Action::Tracking(TrackingAction::CancelSignIn)),
        );
        items.push(buttons(vec![cancel], false));
        if let Some(url) = job.url.clone() {
            items.push(link(ui, "Open the sign-in page again ↗", url));
        }
        return items;
    }
    let sign_in = ui.button(
        format!("Sign in with {}", service.name()),
        t.signing_in
            .is_none()
            .then_some(Action::Tracking(TrackingAction::SignIn(service))),
    );
    // A client's built in: one button (your own, if you'd rather).
    if t.just_sign_in(service) {
        items.push(buttons(vec![sign_in], true));
        let own = ui.edit(move |app| {
            app.tracking.own_client.insert(service);
        });
        items.push(buttons(
            vec![json!({"label": "Use a custom API client", "id": own})],
            false,
        ));
        return items;
    }
    let built_in = t.built_in.contains_key(&service);
    let (site, site_url, kind) = match service {
        Service::AniList => (
            "anilist.co/settings/developer",
            "https://anilist.co/settings/developer",
            "any name",
        ),
        Service::Mal => (
            "myanimelist.net/apiconfig",
            "https://myanimelist.net/apiconfig",
            "App Type \"other\", any name and description",
        ),
    };
    items.push(text(format!("1. Create an API client ({kind}):")));
    items.push(link(ui, &format!("{site} ↗"), site_url.to_owned()));
    items.push(text("2. Set its redirect URL"));
    items.push(copy("Redirect URL", crate::tracking::redirect_url(service)));
    let (id, secret) = match service {
        Service::AniList => (&t.config.anilist.client_id, &t.config.anilist.client_secret),
        Service::Mal => (&t.config.mal.client_id, &t.config.mal.client_secret),
    };
    items.push(field(
        ui,
        "3. Enter the client ID",
        "Client ID",
        id,
        false,
        move |app, v| {
            let c = &mut app.tracking.config;
            match service {
                Service::AniList => c.anilist.client_id = v,
                Service::Mal => c.mal.client_id = v,
            }
        },
    ));
    items.push(field(
        ui,
        match service {
            Service::AniList => "and the client secret",
            Service::Mal => "and the client secret, if it shows one",
        },
        "Client secret",
        secret,
        true,
        move |app, v| {
            let c = &mut app.tracking.config;
            match service {
                Service::AniList => c.anilist.client_secret = v,
                Service::Mal => c.mal.client_secret = v,
            }
        },
    ));
    items.push(buttons(vec![sign_in], true));
    if built_in {
        let back = ui.edit(move |app| app.tracking.use_built_in(service));
        items.push(buttons(
            vec![json!({"label": "Use Ichioshi's client instead", "id": back})],
            false,
        ));
    }
    items
}

/// A newer Ichioshi: checking, downloading, and handing it to the phone's
/// installer.
fn updates(ui: &mut Ui) -> Vec<Value> {
    use crate::app::update_ui::{Status as U, UpdateAction as A};
    use crate::app::{fmt_bytes, servers_ui::ago};
    let u = &ui.app.update;
    let checked = u
        .checked
        .map(|t| format!(" · checked {}", ago(t)))
        .unwrap_or_default();
    let on = ui.app.settings.check_updates;
    // What's new in a release: its name, notes and page.
    let whats_new = |ui: &mut Ui, r: &crate::update::Release| {
        vec![
            heading(r.name.clone(), None),
            said(r.summary(8), "muted"),
            link(ui, "What's new", r.page.clone()),
        ]
    };
    let mut items = vec![text(format!(
        "This is Ichioshi {}.",
        crate::update::Version::current()
    ))];
    match &u.status {
        U::Idle => items.push(buttons(
            vec![ui.button("Check for updates", Some(Action::Update(A::Check)))],
            false,
        )),
        U::Checking => items.push(said("Checking GitHub…", "muted")),
        U::UpToDate => {
            items.push(said(format!("✓ Up to date{checked}"), "good"));
            items.push(buttons(
                vec![ui.button("Check again", Some(Action::Update(A::Check)))],
                false,
            ));
        }
        U::Available(r) => {
            let r = r.clone();
            items.extend(whats_new(ui, &r));
            items.push(match &r.asset {
                Some(a) => buttons(
                    vec![ui.button(
                        format!("Download ({})", fmt_bytes(a.size)),
                        Some(Action::Update(A::Download)),
                    )],
                    true,
                ),
                None => said(
                    "There's no download for this phone. Get it from the release page.",
                    "muted",
                ),
            });
        }
        U::Downloading { release, .. } => {
            let (r, p) = (release.clone(), u.progress().unwrap_or(0.0));
            let size = r.asset.as_ref().map_or(0, |a| a.size);
            items.extend(whats_new(ui, &r));
            items.push(said(
                format!("Downloading… {:.0}% of {}", p * 100.0, fmt_bytes(size)),
                "muted",
            ));
            items.push(json!({"t": "progress", "value": p}));
            items.push(buttons(
                vec![ui.button("Cancel", Some(Action::Update(A::Cancel)))],
                false,
            ));
        }
        U::Ready { release, .. } => {
            let r = release.clone();
            items.extend(whats_new(ui, &r));
            items.push(said(
                "Downloaded and verified. Android will ask before installing it. The first time, \
                 it'll also ask you to let Ichioshi install apps.",
                "muted",
            ));
            items.push(buttons(
                vec![ui.button("Install", Some(Action::Update(A::Install)))],
                true,
            ));
        }
        U::Failed { release, error } => {
            let (r, error) = (release.clone(), error.clone());
            if let Some(r) = &r {
                items.extend(whats_new(ui, r));
            }
            items.push(said(error, "error"));
            let again = if r.is_some() { A::Download } else { A::Check };
            items.push(buttons(
                vec![ui.button("Try again", Some(Action::Update(again)))],
                false,
            ));
        }
    }
    items.push(check(
        ui,
        "Check for updates when Ichioshi starts",
        on,
        |app, on| app.settings.check_updates = on,
    ));
    items.push(said(
        "New versions come from Ichioshi's releases on GitHub. Each download is checked against \
         GitHub's SHA-256 checksum.",
        "faint",
    ));
    items
}

fn player(ui: &mut Ui) -> Vec<Value> {
    let p = &ui.app.settings.player;
    let (openings, endings, autoplay) = (p.skip_openings, p.skip_endings, p.autoplay);
    let official_first = p.official_first;
    let mut items = vec![
        check(ui, "Skip openings automatically", openings, |app, on| {
            app.settings.player.skip_openings = on
        }),
        check(ui, "Skip endings automatically", endings, |app, on| {
            app.settings.player.skip_endings = on
        }),
        check(
            ui,
            "Play the next episode automatically",
            autoplay,
            |app, on| app.settings.player.autoplay = on,
        ),
        check(
            ui,
            "Stream from official services first (Pluto TV, Tubi, TVer, Niconico, Bilibili TV and \
             YouTube, all free)",
            official_first,
            |app, on| app.settings.player.official_first = on,
        ),
    ];
    // Visual novels' Windows games, in the phone's runtime.
    items.push(heading(
        "Windows games",
        Some("How Windows games run on this phone. You can change this on a game's page.".into()),
    ));
    items.extend(super::vn::runtime_options(ui, None));
    items
}

/// The watch party: host one or join one; who's there, whether they have
/// the episode, and starting it.
fn party(ui: &mut Ui) -> Vec<Value> {
    use crate::app::party_ui::{PartyAction as P, Role, have_text};
    use crate::party::{HOST, Have};
    let app = ui.app;
    let go = |a: P| Some(Action::Party(a));
    let mut items = Vec::new();
    let people = |ui: &mut Ui| -> Value {
        let chosen = ui.app.party_episode().is_some();
        let lines: Vec<Value> = ui
            .app
            .party_people()
            .into_iter()
            .map(|(id, name, have, you)| {
                let who = match (you, id == HOST) {
                    (true, true) => format!("{name} (you, hosting)"),
                    (true, false) => format!("{name} (you)"),
                    (false, true) => format!("{name} (hosting)"),
                    (false, false) => name,
                };
                let tone = match have {
                    Have::Ready => "good",
                    Have::Downloading(_) => "warn",
                    Have::Missing => "muted",
                };
                if chosen {
                    said(format!("● {who} · {}", have_text(have)), tone)
                } else {
                    text(format!("● {who}"))
                }
            })
            .collect();
        let mut all = vec![heading(
            format!("People ({})", ui.app.party_size().unwrap_or(1)),
            None,
        )];
        all.extend(lines);
        boxed(all)
    };
    let watching = |ui: &mut Ui| -> Value {
        let app = ui.app;
        let mut box_items = vec![heading("Watching", None)];
        let host = matches!(app.party.role, Some(Role::Host(_)));
        let Some(e) = app.party_episode().cloned() else {
            box_items.push(said(
                if host {
                    "Nothing yet. Play an episode from your library, and it starts once everyone \
                     has it."
                } else {
                    "Nothing yet. The host chooses what to watch."
                },
                "muted",
            ));
            return boxed(box_items);
        };
        box_items.push(text(app.episode_label(&e)));
        match &app.party.role {
            Some(Role::Host(h)) => {
                let waiting = app.party_waiting_for();
                if h.starting {
                    box_items.push(said(
                        format!(
                            "Starts once {} {} it",
                            waiting.join(", "),
                            if waiting.len() == 1 { "has" } else { "have" }
                        ),
                        "muted",
                    ));
                    box_items.push(buttons(vec![ui.button("Cancel", go(P::Cancel))], false));
                } else {
                    box_items.push(said(
                        if waiting.is_empty() {
                            "Everyone has it.".to_owned()
                        } else {
                            format!("Waiting for {}.", waiting.join(", "))
                        },
                        "muted",
                    ));
                    box_items.push(buttons(
                        vec![ui.button("Start for everyone", go(P::Start))],
                        true,
                    ));
                }
            }
            Some(Role::Member(m)) => match m.me {
                Have::Ready => box_items.push(said(
                    if m.host_playing() {
                        "Playing now."
                    } else {
                        "You have this. It'll play when the host starts it."
                    },
                    "good",
                )),
                Have::Downloading(_) => box_items.push(said(have_text(m.me), "warn")),
                // (A phone can't get a trailer: there's no yt-dlp here.)
                Have::Missing if e.episode == crate::app::TRAILER => box_items.push(said(
                    "Trailers can only be played in a watch party on a computer. You can watch \
                     this one from its page.",
                    "warn",
                )),
                Have::Missing => {
                    box_items.push(said(
                        "You don't have this yet. Download it from its page.",
                        "warn",
                    ));
                    if app.library.find(e.series).is_some() {
                        box_items.push(buttons(
                            vec![ui.button("Open page", Some(Action::OpenSeries(e.series)))],
                            false,
                        ));
                    }
                }
            },
            None => {}
        }
        for line in app.share_lines() {
            box_items.push(said(line, "muted"));
        }
        boxed(box_items)
    };
    // What's read together: the host's place; who hasn't got it.
    let reading = |ui: &mut Ui| -> Value {
        let app = ui.app;
        let host = matches!(app.party.role, Some(Role::Host(_)));
        let mut box_items = vec![heading("Reading", None)];
        match app.party_reading_label() {
            None => box_items.push(said(
                if host {
                    "Nothing yet. Open a manga chapter or a novel, and everyone will follow \
                     along."
                } else {
                    "Nothing yet. When the host opens something to read, you'll follow along."
                },
                "muted",
            )),
            Some(label) => {
                box_items.push(text(label));
                let without = app.party_reading_without();
                if !without.is_empty() {
                    box_items.push(said(
                        format!(
                            "Not available for {}. This is a saved chapter or volume, so everyone \
                             needs a copy",
                            without.join(", ")
                        ),
                        "warn",
                    ));
                }
            }
        }
        let _ = ui;
        boxed(box_items)
    };
    match &app.party.role {
        None => {
            items.push(said(
                "Watch an episode together (everyone needs a copy), or read a manga or novel \
                 together. The host controls playback and turns the pages for everyone.",
                "muted",
            ));
            items.push(field(
                ui,
                "Your name",
                &app.party_name(),
                &app.settings.party_name,
                false,
                |app, v| app.party_action(P::SetName(v)),
            ));
            items.push(boxed(vec![
                heading("Host a party", None),
                said(
                    "You'll get a code to send your friends. Then play an episode. It starts once \
                     everyone has it.",
                    "muted",
                ),
                buttons(
                    vec![ui.button(
                        if app.party.busy {
                            "Starting…"
                        } else {
                            "Start a party"
                        },
                        (!app.party.busy).then_some(Action::Party(P::Host)),
                    )],
                    true,
                ),
            ]));
            let code = app.party.code.clone();
            let busy = app.party.busy;
            items.push(boxed(vec![
                heading("Join a party", None),
                field(
                    ui,
                    "Party code",
                    "4 letters and numbers",
                    &code,
                    false,
                    |app, v| app.party_action(P::SetCode(v)),
                ),
                buttons(
                    vec![ui.button(
                        if busy { "Joining…" } else { "Join" },
                        (!busy && !code.trim().is_empty()).then_some(Action::Party(P::Join)),
                    )],
                    true,
                ),
            ]));
            if let Some(e) = &app.party.error {
                items.push(said(e.clone(), "error"));
            }
        }
        Some(Role::Host(h)) => {
            let code = h.code.clone();
            items.push(boxed(vec![
                heading("Your party's code", None),
                super::form::big_code(code),
                said(
                    "Share this code with your friends. Anyone with it can join under More › Watch \
                     party.",
                    "muted",
                ),
            ]));
            items.push(watching(ui));
            items.push(reading(ui));
            items.push(people(ui));
            items.push(buttons(
                vec![ui.button("End the party", go(P::Leave))],
                false,
            ));
        }
        Some(Role::Member(m)) => {
            let host = app.party_host_name().unwrap_or("the host".into());
            let follow = !m.following && m.host_playing();
            items.push(said(
                format!(
                    "You're in {host}'s party. Your player and reader follow theirs. If you \
                     pause, {host} is asked to pause for everyone."
                ),
                "muted",
            ));
            if follow {
                items.push(buttons(vec![ui.button("Watch along", go(P::Follow))], true));
            }
            if !m.read_following && m.reading.is_some() {
                items.push(buttons(vec![ui.button("Read along", go(P::Follow))], true));
            }
            items.push(watching(ui));
            items.push(reading(ui));
            items.push(people(ui));
            items.push(buttons(
                vec![ui.button("Leave the party", go(P::Leave))],
                false,
            ));
        }
    }
    items
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::super::Core;
    use super::super::ui::Handles;
    use super::super::view::{Command, command, view};
    use super::*;
    use crate::app::{Page, Waker};
    use crate::look::Look;

    /// More › Theme on the phone: every theme, the one worn marked; a tap
    /// wears another, and the view brings its colours.
    #[test]
    fn a_theme_picked_on_the_phone() {
        let dir = tempfile::tempdir().unwrap();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let mut app = App::create(
            rt.handle().clone(),
            dir.path().join("state"),
            Waker::new(|| {}, |_| {}),
        );
        let mut core = Core {
            handles: Handles::default(),
            emit: Arc::new(|_, _| {}),
            rt: rt.handle().clone(),
        };
        app.page = Page::Settings;
        let themes = |v: &Value| -> Vec<Value> {
            let section = (v["page"]["sections"].as_array().unwrap().iter())
                .find(|s| s["key"] == "theme")
                .expect("Theme in Settings");
            let list = (section["items"].as_array().unwrap().iter())
                .find(|i| i["t"] == "themes")
                .expect("the themes");
            list["options"].as_array().unwrap().clone()
        };
        let worn = |v: &Value| -> Vec<String> {
            (themes(v).iter().filter(|t| t["on"] == true))
                .map(|t| t["key"].as_str().unwrap().to_owned())
                .collect()
        };
        let v = view(&app, &mut core.handles);
        assert_eq!(themes(&v).len(), Look::ALL.len());
        assert_eq!(worn(&v), ["studio"]);
        assert_eq!(v["theme"]["key"], "studio");
        let neon = (themes(&v).iter())
            .find(|t| t["key"] == "neon")
            .and_then(|t| t["id"].as_str().map(str::to_owned))
            .unwrap();
        command(&mut app, &mut core, Command::Press { id: neon });
        let v = view(&app, &mut core.handles);
        assert_eq!(worn(&v), ["neon"]);
        assert_eq!(v["theme"], Look::from_key("neon").unwrap().css());
        // Each has its picture and its styles in the phone app.
        let mobile = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("mobile");
        let styles = std::fs::read_to_string(mobile.join("src/themes.css")).unwrap();
        for look in Look::ALL {
            let key = look.key();
            let picture = mobile.join(format!("public/themes/{key}.webp"));
            assert!(picture.is_file(), "no {}", picture.display());
            let named = styles.contains(&format!("html[data-theme=\"{key}\"]"));
            assert_eq!(named, *look != Look::default(), "{key} in themes.css");
        }
    }
}
