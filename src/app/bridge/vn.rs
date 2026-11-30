//! Visual novels on the phone: Discover (VNDB's), a visual novel's page,
//! the library, and Settings › Lists' accounts (VNDB, Steam, GOG).

use serde_json::{Value, json};

use super::form::{Change, buttons, check, field, heading, link, said, select};
use super::ui::Ui;
use crate::app::discover_ui::Loaded;
use crate::app::vn_ui::{LANGUAGES, VnAction, VnPage};
use crate::app::{Action, Origin, fmt_bytes};
use crate::vn::vndb::{Label, Sort, Vn};
use crate::vn::{gog, play};

/// How the phone's runtime runs Windows games: Settings' choices (`game`
/// none: each automatic unless picked), or a game's own (each not picked:
/// Settings').
pub(super) fn runtime_options(ui: &mut Ui, game: Option<u32>) -> Vec<Value> {
    use crate::vn::phone_runtime::{self as pr, Options};
    fn target(app: &mut crate::app::App, game: Option<u32>) -> Option<&mut Options> {
        match game {
            None => Some(&mut app.vn.settings.phone),
            Some(id) => app.vn.library.find_mut(id).map(|e| &mut e.phone),
        }
    }
    fn change(game: Option<u32>, f: impl Fn(&mut Options) + 'static) -> Change {
        Box::new(move |app| {
            if let Some(o) = target(app, game) {
                f(o);
            }
            if game.is_some() {
                app.vn.save_library();
            } else {
                app.vn.save_settings();
            }
        })
    }
    let settings = ui.app.vn.settings.phone.clone();
    let own = match game {
        None => settings.clone(),
        Some(id) => (ui.app.vn.library.find(id))
            .map(|e| e.phone.clone())
            .unwrap_or_default(),
    };
    // The first choice: automatic (Settings), or Settings' (a game).
    let first = |what: &str, settings_says: Option<String>| -> String {
        let auto = pr::automatic_name(what);
        match (game, settings_says) {
            (None, _) => format!("Automatic ({auto})"),
            (Some(_), Some(s)) => format!("Settings' choice ({s})"),
            (Some(_), None) => format!("Settings' choice (automatic: {auto})"),
        }
    };
    type Field = fn(&mut Options) -> &mut Option<String>;
    let mut items = Vec::new();
    let lists: [(
        &str,
        &str,
        &[(&str, &str)],
        Field,
        Option<String>,
        Option<String>,
    ); 4] = [
        (
            "Proton",
            "proton",
            pr::PROTONS,
            |o| &mut o.proton,
            own.proton.clone(),
            settings.proton.clone(),
        ),
        (
            "Graphics driver",
            "driver",
            pr::DRIVERS,
            |o| &mut o.driver,
            own.driver.clone(),
            settings.driver.clone(),
        ),
        (
            "DXVK (Direct3D)",
            "dxvk",
            pr::DXVKS,
            |o| &mut o.dxvk,
            own.dxvk.clone(),
            settings.dxvk.clone(),
        ),
        (
            "Resolution",
            "resolution",
            pr::RESOLUTIONS,
            |o| &mut o.resolution,
            own.resolution.clone(),
            settings.resolution.clone(),
        ),
    ];
    for (label, what, list, field, now, settings_now) in lists {
        let mut options: Vec<(String, bool, Change)> = vec![(
            first(what, settings_now.map(|s| pr::name_of(list, &s))),
            now.is_none(),
            change(game, move |o| *field(o) = None),
        )];
        for (id, name) in list {
            let id = (*id).to_owned();
            let on = now.as_deref() == Some(id.as_str());
            options.push((
                (*name).to_owned(),
                on,
                change(game, move |o| *field(o) = Some(id.clone())),
            ));
        }
        items.push(select(ui, label, options));
    }
    let on_off = |b: bool| if b { "On" } else { "Off" };
    let mut full: Vec<(String, bool, Change)> = vec![(
        first(
            "fullscreen",
            settings.fullscreen.map(|b| on_off(b).to_owned()),
        ),
        own.fullscreen.is_none(),
        change(game, |o| o.fullscreen = None),
    )];
    for b in [true, false] {
        full.push((
            on_off(b).into(),
            own.fullscreen == Some(b),
            change(game, move |o| o.fullscreen = Some(b)),
        ));
    }
    items.push(select(
        ui,
        "Full screen (Alt+Enter for a game in a window)",
        full,
    ));
    // Windows' locale: its system locale (text encoding) and display
    // language, each English unless picked.
    items.extend(locale_options(ui, game, "English"));
    items
}

/// Windows' locale for games: Settings' (`game` none; each not picked:
/// `automatic`) or a game's own (each not picked: Settings').
pub(super) fn locale_options(ui: &mut Ui, game: Option<u32>, automatic: &str) -> Vec<Value> {
    use crate::vn::windows_locale::{LOCALES, Locale};
    fn target(app: &mut crate::app::App, game: Option<u32>) -> Option<&mut Locale> {
        match game {
            None => Some(&mut app.vn.settings.locale),
            Some(id) => app.vn.library.find_mut(id).map(|e| &mut e.locale),
        }
    }
    let settings = ui.app.vn.settings.locale.clone();
    let own = match game {
        None => settings.clone(),
        Some(id) => (ui.app.vn.library.find(id))
            .map(|e| e.locale.clone())
            .unwrap_or_default(),
    };
    let name = |id: &str| crate::vn::phone_runtime::name_of(LOCALES, id);
    type Field = fn(&mut Locale) -> &mut Option<String>;
    let parts: [(&str, Field, Option<String>, Option<String>); 2] = [
        (
            "System locale (text encoding, region)",
            |l| &mut l.system,
            own.system,
            settings.system,
        ),
        (
            "Display language (Windows' own)",
            |l| &mut l.display,
            own.display,
            settings.display,
        ),
    ];
    let mut items = Vec::new();
    for (label, field, now, settings_now) in parts {
        let first = match (game, settings_now) {
            (None, _) => format!("Automatic ({automatic})"),
            (Some(_), Some(s)) => format!("Settings' choice ({})", name(&s)),
            (Some(_), None) => format!("Settings' choice (automatic: {automatic})"),
        };
        let set = move |v: Option<String>| -> Change {
            Box::new(move |app| {
                if let Some(l) = target(app, game) {
                    *field(l) = v.clone();
                }
                if game.is_some() {
                    app.vn.save_library();
                } else {
                    app.vn.save_settings();
                }
            })
        };
        let mut options: Vec<(String, bool, Change)> = vec![(first, now.is_none(), set(None))];
        for (id, n) in LOCALES {
            let on = now.as_deref() == Some(*id);
            options.push(((*n).to_owned(), on, set(Some((*id).to_owned()))));
        }
        items.push(select(ui, label, options));
    }
    items.push(said(
        "A game often starts in the system locale's language; a Japanese game's text may need Japanese's.",
        "muted",
    ));
    items
}

fn vn(a: VnAction) -> Action {
    Action::Vn(a)
}

fn label(l: Label) -> Value {
    use crate::tracking::Status;
    let status = match l {
        Label::Playing => Status::Watching,
        Label::Finished => Status::Completed,
        Label::Stalled => Status::Paused,
        Label::Dropped => Status::Dropped,
        Label::Wishlist => Status::Planning,
    };
    json!({"name": l.name(), "key": format!("{status:?}").to_lowercase()})
}

/// A poster (as Discover's others are).
fn poster(ui: &mut Ui, v: &Vn, open: Action) -> Value {
    let s = &ui.app.vn;
    let mut facts = Vec::new();
    if let Some(y) = v.year() {
        facts.push(y.to_owned());
    }
    if let Some(l) = v.length_label() {
        facts.push(l);
    }
    if let Some(d) = v.developers.first() {
        facts.push(d.clone());
    }
    let installed = s.library.find(v.id).is_some_and(|e| e.installed.is_some());
    let cover = (v.cover_safe() || ui.app.adult_on())
        .then(|| v.cover.clone())
        .flatten();
    json!({
        "id": v.id,
        "title": v.title,
        "cover": cover,
        "score": v.rating.map(|r| r.round() as u32),
        "facts": facts.join(" · "),
        "airing": s.downloads.get(&v.id).map(|d| format!("Downloading · {:.0}%", d.progress.fraction() * 100.0)),
        "genres": v.tags.iter().take(3).cloned().collect::<Vec<_>>().join(" · "),
        "status": s.list.get(&v.id).and_then(|e| e.label).map(label),
        "in_library": installed || s.library.find(v.id).is_some(),
        "open": ui.act(open),
    })
}

/// Discover (and Search): as nhentai's is drawn (sort, language, words).
pub(super) fn discover(ui: &mut Ui) -> Value {
    let app = ui.app;
    let s = &app.vn;
    let sorts: Vec<Value> = Sort::ALL
        .into_iter()
        .map(|sort| {
            json!({
                "label": sort.name(),
                "on": s.ask.sort == sort,
                "id": ui.act(vn(VnAction::SetSort(sort))),
            })
        })
        .collect();
    let languages: Vec<Value> = LANGUAGES
        .into_iter()
        .map(|(name, code)| {
            json!({
                "label": name,
                "on": s.ask.language.as_deref() == code,
                "id": ui.act(vn(VnAction::SetLanguage(code.map(str::to_owned)))),
            })
        })
        .collect();
    let ask = app.vn_ask();
    let (list, state) = match s.cache.get(&ask).map(|(l, _)| l) {
        None | Some(Loaded::Loading) => (Vec::new(), json!({"text": "Asking VNDB…"})),
        Some(Loaded::Failed(e)) => (
            Vec::new(),
            json!({
                "text": format!("Couldn't read VNDB: {e}"),
                "error": true,
                "retry": ui.act(vn(VnAction::Retry)),
            }),
        ),
        Some(Loaded::Ready(shelf)) if shelf.items.is_empty() => {
            (Vec::new(), json!({"text": "Nothing on VNDB for that."}))
        }
        Some(Loaded::Ready(shelf)) => (
            shelf
                .items
                .iter()
                .map(|v| {
                    poster(
                        ui,
                        v,
                        vn(VnAction::Open(Box::new(v.clone()), Origin::Discover)),
                    )
                })
                .collect(),
            Value::Null,
        ),
    };
    let more = match s.cache.get(&ask).map(|(l, _)| l) {
        Some(Loaded::Ready(shelf)) => {
            super::browse::list_end(ui, &shelf.more, shelf.next.is_some(), vn(VnAction::More))
        }
        _ => Value::Null,
    };
    json!({
        "kind": "discover",
        "calendar": false,
        "nh": true,
        "hint": "Search VNDB: a title, in any script",
        "sources": Value::Null,
        "sorts": sorts,
        "languages": languages,
        "nh_query": ui.field(&s.typed, |app, q| app.vn.typed = q),
        "nh_go": json!({"label": "Search", "id": ui.act(vn(VnAction::Search))}),
        "formats": [], "genres": [], "tags": [], "lists": [],
        "list": list,
        "state": state,
        "more": more,
    })
}

/// A visual novel's page.
pub(super) fn page(ui: &mut Ui, p: &VnPage) -> Value {
    let app = ui.app;
    let s = &app.vn;
    let v = s.vn(p.vn.id).unwrap_or(&p.vn).clone();
    let id = v.id;
    let mut facts = Vec::new();
    if let Some(r) = &v.released {
        facts.push(r.clone());
    }
    if let Some(l) = v.length_label() {
        facts.push(l);
    }
    if let Some(r) = v.rating {
        facts.push(format!("★ {r:.0}%"));
    }
    if !v.developers.is_empty() {
        facts.push(v.developers.join(", "));
    }
    let url = v.url();
    let vndb_link = ui.edit(move |app| app.ctx.open_url(&url));
    let mut library = match s.library.find(id) {
        Some(_) => {
            json!({"in": true, "remove": ui.button("Remove", Some(vn(VnAction::AskRemove(id))))})
        }
        None => {
            json!({"in": false, "add": ui.button("+  Add to library", Some(vn(VnAction::Add)))})
        }
    };
    // Hidden from the library's lists, or shown again.
    let s = &ui.app.vn;
    if s.library.is_hidden(id) {
        library["hidden"] = json!(true);
        library["hide"] = ui.button("Show in the library", Some(vn(VnAction::Hide(id, false))));
    } else if s.library.find(id).is_some() || s.owned(id) || s.list.contains_key(&id) {
        library["hide"] = ui.button("Hide from the library", Some(vn(VnAction::Hide(id, true))));
    }
    let s = &ui.app.vn;
    // Your VNDB list.
    let list = match &s.accounts.vndb {
        None => json!({"note": "Sign in to VNDB (More › Lists) to keep it on your list."}),
        Some(a) => {
            let writable = a.can_write && !s.saving.contains(&id);
            let entry = s.list.get(&id).cloned();
            let mut labels: Vec<Value> = vec![json!({
                "label": "Not on my list",
                "on": entry.is_none(),
                "id": writable.then(|| ui.act(vn(VnAction::SetLabel(id, None)))),
            })];
            for l in Label::ALL {
                labels.push(json!({
                    "label": l.name(),
                    "on": entry.as_ref().and_then(|e| e.label) == Some(l),
                    "id": writable.then(|| ui.act(vn(VnAction::SetLabel(id, Some(l))))),
                }));
            }
            let vote = entry.as_ref().and_then(|e| e.vote);
            let mut votes: Vec<Value> = vec![json!({
                "label": "No vote",
                "on": vote.is_none(),
                "id": writable.then(|| ui.act(vn(VnAction::Vote(id, 0)))),
            })];
            for n in (1..=10u8).rev() {
                votes.push(json!({
                    "label": format!("{n} / 10"),
                    "on": vote.is_some_and(|v| (v + 5) / 10 == n),
                    "id": writable.then(|| ui.act(vn(VnAction::Vote(id, n * 10)))),
                }));
            }
            json!({
                "labels": labels,
                "votes": votes,
                "note": (!a.can_write).then_some("Your token can only read your list."),
            })
        }
    };
    // Its game.
    let mut game: Vec<Value> = Vec::new();
    let entry = s.library.find(id);
    if let Some(d) = s.downloads.get(&id) {
        game.push(json!({
            "progress": d.progress.fraction(),
            "text": d.said(),
            "cancel": ui.button("Cancel", Some(vn(VnAction::CancelDownload(id)))),
        }));
    } else if let Some(g) = entry.and_then(|e| e.installed.as_ref()) {
        let windows = g.os == "windows" && play::os_here() != "windows";
        game.push(json!({
            "buttons": [
                ui.button("▶  Play", Some(vn(VnAction::Play(id)))),
                ui.button("Delete its files", Some(vn(VnAction::Uninstall(id)))),
            ],
            "text": format!("From {} · {}{}", g.store(), fmt_bytes(g.bytes),
                if windows { " · run by Ichioshi's Windows runtime" } else { "" }),
        }));
        // How the runtime runs it (each not picked: Settings').
        if windows {
            let mut items = vec![heading(
                "How it runs",
                Some("Each one not picked here: Settings' choice".into()),
            )];
            items.extend(runtime_options(ui, Some(id)));
            game.push(json!({"items": items}));
        }
    } else {
        if s.gog_owned_product(id).is_some() {
            game.push(json!({
                "buttons": [ui.button("↓  Download from GOG", Some(vn(VnAction::Download(id))))],
                "text": "You own it on GOG.",
            }));
        }
        // Steam's: downloaded here (signed in with your password).
        let s = &ui.app.vn;
        if ui.app.steam_downloadable(id) {
            if s.accounts.steam.as_ref().is_some_and(|a| a.login.is_some()) {
                game.push(json!({
                    "buttons": [ui.button("↓  Download from Steam", Some(vn(VnAction::SteamDownload(id))))],
                    "text": format!("You own it on Steam. {}", crate::app::vn_ui::STEAM_NOTE),
                }));
            } else {
                game.push(json!({
                    "text": "You own it on Steam: sign in to Steam with your password (More › Lists) to download it here.",
                }));
            }
        }
    }
    // Its saves, synced with GOG (or how to have them synced).
    if let Some((text, button)) = ui.app.saves_line(id) {
        let buttons: Vec<Value> = button
            .map(|(label, a)| ui.button(label, Some(vn(a))))
            .into_iter()
            .collect();
        game.push(json!({"buttons": buttons, "text": text}));
    }
    let s = &ui.app.vn;
    let apps = s.steam_apps(id);
    if let Some(app_id) = apps.first().copied() {
        let store = crate::vn::steam::store_url(app_id);
        let open = ui.edit(move |app| app.ctx.open_url(&store));
        game.push(json!({
            "buttons": [{"label": "On Steam ↗", "id": open}],
            "text": "",
        }));
    }
    if s.gog_owned_product(id).is_none()
        && let Some(store) = s.gog_store(id)
    {
        let open = ui.edit(move |app| app.ctx.open_url(&store));
        game.push(json!({"buttons": [{"label": "On GOG ↗", "id": open}], "text": ""}));
    }
    if apps.is_empty() && s.gog_store(id).is_none() {
        game.push(json!({"text": match s.details.get(&id) {
            Some((Loaded::Loading, _)) | None => "Looking for its releases…",
            _ => "VNDB knows of no release on Steam or GOG.",
        }}));
    }
    // Its DLC on GOG: yours, wanted or not (put in or taken out of the game
    // once it's downloaded); the rest, on GOG.
    let dlcs = ui.app.vn_dlcs(id);
    if !dlcs.is_empty() {
        let busy = ui.app.vn.downloads.contains_key(&id);
        let mut items = vec![heading("DLC", None)];
        for d in dlcs {
            let title = d.dlc.title.clone();
            if !d.owned {
                items.push(said(format!("{title} · not yours"), "muted"));
                items.push(link(ui, "On GOG ↗", d.dlc.store_url()));
                continue;
            }
            let (on, label) = match d.installed {
                Some(inside) => (inside, format!("{title} (in the game)")),
                None => (d.on, format!("{title} (downloaded with the game)")),
            };
            if busy {
                items.push(said(label, "muted"));
            } else {
                let dlc = d.dlc.id;
                items.push(check(ui, &label, on, move |app, on| {
                    app.perform(Action::Vn(VnAction::SetDlc(id, dlc, on)))
                }));
            }
        }
        game.push(json!({"items": items}));
    }
    let s = &ui.app.vn;
    if let Some(e) = s.errors.get(&id) {
        game.push(json!({"text": e, "error": true}));
    }
    // Its patches (VNDB's): each said, with its pages.
    let mut patches: Vec<Value> = Vec::new();
    let found = ui.app.vn_patches(id);
    if !found.is_empty() {
        patches.push(said(
            "From VNDB. Each is made and hosted by its makers, and applied its own way: get one from its page, then put it in the game's folder as it says.",
            "muted",
        ));
    }
    for (line, links) in found {
        patches.push(said(line, ""));
        for (label, url) in links {
            patches.push(link(ui, &format!("{label} ↗"), url));
        }
    }
    // (18+ ones left out with 18+ off: said.)
    if let Some(line) = ui.app.vn_patches_18_said(id, "More › Library") {
        patches.push(said(line, "muted"));
    }
    json!({
        "kind": "vn",
        "id": id,
        "title": v.title,
        "alt": v.alttitle.clone().filter(|a| *a != v.title),
        "cover": (v.cover_safe() || app.adult_on()).then(|| v.cover.clone()).flatten(),
        "facts": facts.join(" · "),
        "genres": v.tags.iter().take(8).cloned().collect::<Vec<_>>(),
        "links": [{"label": "VNDB ↗", "id": vndb_link}],
        "description": v.description,
        "library": library,
        "list": list,
        "game": game,
        "patches": patches,
    })
}

/// The library: yours, your VNDB list's and your games'.
pub(super) fn library(ui: &mut Ui) -> Value {
    let app = ui.app;
    let s = &app.vn;
    let filters: Vec<Value> = s
        .filters()
        .into_iter()
        .map(|(f, name)| {
            json!({
                "label": name,
                "on": s.filter == f,
                "id": ui.act(vn(VnAction::SetFilter(f))),
            })
        })
        .collect();
    let shown: Vec<(u32, Vn)> = s
        .shown()
        .into_iter()
        .map(|(id, v)| (id, v.clone()))
        .collect();
    let list: Vec<Value> = shown
        .iter()
        .map(|(id, v)| poster(ui, v, vn(VnAction::OpenSaved(*id))))
        .collect();
    let empty = s.none_shown("More › Lists");
    let errors: Vec<String> = (s
        .list_error
        .iter()
        .map(|e| format!("Couldn't read your VNDB list: {e}")))
    .chain(s.store_error.iter().cloned())
    .collect();
    json!({
        "kind": "vn_library",
        "filters": filters,
        "list": list,
        "empty": empty,
        "errors": errors,
    })
}

/// Steam, signed in with your password (to download its games here):
/// who, or Steam Guard's code asked for, or the account name and password
/// asked for.
fn steam_login(ui: &mut Ui) -> Vec<Value> {
    let s = &ui.app.vn;
    let mut out = Vec::new();
    if let Some(login) = s.accounts.steam.as_ref().and_then(|a| a.login.clone()) {
        out.push(said(
            format!(
                "Signed in with your password as {}: Steam's games download here.",
                login.account
            ),
            "muted",
        ));
        let forget = ui.button("Forget that sign-in", Some(vn(VnAction::SteamLogOut)));
        out.push(buttons(vec![forget], false));
        return out;
    }
    if let Some(p) = s.steam_login.clone() {
        let state = p.state.lock().unwrap().clone();
        let Some(guard) = state.guard else {
            out.push(said("Signing in to Steam…", "muted"));
            let cancel = ui.button("Cancel", Some(vn(VnAction::SteamLogInCancel)));
            out.push(buttons(vec![cancel], false));
            return out;
        };
        out.push(said(crate::app::vn_ui::guard_said(&guard), ""));
        let mut row = Vec::new();
        if guard.app_code || guard.email_code.is_some() {
            let typed = s.typed_steam_code.clone();
            out.push(field(
                ui,
                "The code",
                "From Steam",
                &typed,
                false,
                |app, v| app.vn.typed_steam_code = v,
            ));
            row.push(ui.button(
                if state.checking {
                    "Checking…"
                } else {
                    "Send"
                },
                (!state.checking && !typed.trim().is_empty()).then_some(vn(VnAction::SteamCode)),
            ));
        }
        if state.wrong_code {
            out.push(said("That code is wrong: try again.", "error"));
        }
        row.push(ui.button("Cancel", Some(vn(VnAction::SteamLogInCancel))));
        out.push(buttons(row, true));
        return out;
    }
    out.push(said(crate::app::vn_ui::STEAM_LOGIN_SAID, "muted"));
    let account = s.typed_steam_account.clone();
    let password = s.typed_steam_password.clone();
    out.push(field(
        ui,
        "Account name",
        "Your Steam account name",
        &account,
        false,
        |app, v| app.vn.typed_steam_account = v,
    ));
    out.push(field(
        ui,
        "Password",
        "Your Steam password",
        &password,
        true,
        |app, v| app.vn.typed_steam_password = v,
    ));
    let go = ui.button(
        "Sign in with password",
        (!account.trim().is_empty() && !password.is_empty()).then_some(vn(VnAction::SteamLogIn)),
    );
    out.push(buttons(vec![go], true));
    out
}

/// Settings › Lists: VNDB, Steam, GOG.
pub(super) fn settings(ui: &mut Ui) -> Vec<Vec<Value>> {
    let s = &ui.app.vn;
    let a = s.accounts.clone();
    let mut vndb = vec![heading("VNDB", Some("Your visual novel list".into()))];
    match &a.vndb {
        Some(acc) => {
            vndb.push(said(
                format!(
                    "Signed in as {}{}",
                    acc.name,
                    if acc.can_write { "" } else { " (reading only)" }
                ),
                "good",
            ));
            let out = ui.button("Sign out", Some(vn(VnAction::VndbSignOut)));
            vndb.push(buttons(vec![out], false));
        }
        None => {
            vndb.push(said(
                "Make a token on VNDB (your profile › Applications) with list access, then paste it here.",
                "muted",
            ));
            vndb.push(link(
                ui,
                "vndb.org/u/tokens ↗",
                "https://vndb.org/u/tokens".into(),
            ));
            let typed = s.typed_token.clone();
            vndb.push(field(
                ui,
                "Token",
                "Your VNDB token",
                &typed,
                true,
                |app, v| app.vn.typed_token = v,
            ));
            let go = ui.button(
                if s.signing_in_vndb {
                    "Checking…"
                } else {
                    "Sign in"
                },
                (!s.signing_in_vndb).then_some(vn(VnAction::VndbSignIn)),
            );
            vndb.push(buttons(vec![go], true));
        }
    }
    let mut steam = vec![heading("Steam", Some("The games you own".into()))];
    match &a.steam {
        Some(acc) => {
            steam.push(said(
                format!("Signed in as {} · {} games", acc.name, s.steam_owned.len()),
                "good",
            ));
            let typed = s.typed_steam_key.clone();
            steam.push(said(
                if acc.key.is_some() {
                    "Your games are read with your Web API key."
                } else {
                    "Your games are read from your profile (its game details must be public), or add a Web API key:"
                },
                "muted",
            ));
            steam.push(field(
                ui,
                "Web API key",
                "Optional",
                &typed,
                true,
                |app, v| app.vn.typed_steam_key = v,
            ));
            let save = ui.button("Save key", Some(vn(VnAction::SteamSetKey)));
            let out = ui.button("Sign out", Some(vn(VnAction::SteamSignOut)));
            steam.push(buttons(vec![save, out], false));
        }
        None if s.signing_in_steam.is_some() => {
            steam.push(said("Sign in on Steam's page in your browser…", "muted"));
            let cancel = ui.button("Cancel", Some(vn(VnAction::SteamCancel)));
            steam.push(buttons(vec![cancel], false));
        }
        None => {
            steam.push(said(
                "On Steam's own page: Ichioshi only learns who you are.",
                "muted",
            ));
            let go = ui.button("Sign in with Steam", Some(vn(VnAction::SteamSignIn)));
            steam.push(buttons(vec![go], true));
        }
    }
    steam.extend(steam_login(ui));
    let s = &ui.app.vn;
    let mut gog_items = vec![heading(
        "GOG",
        Some("Its games are downloaded and played in Ichioshi".into()),
    )];
    match &a.gog {
        Some(acc) => {
            gog_items.push(said(
                format!("Signed in as {} · {} games", acc.name, s.gog_owned.len()),
                "good",
            ));
            gog_items.push(check(
                ui,
                "Sync games' saves with GOG",
                !acc.no_save_sync,
                |app, on| app.vn_action(VnAction::SyncSaves(on)),
            ));
            gog_items.push(said(
                "Before a game starts and after it closes. A game GOG doesn't sync can be synced \
                 by Ichioshi: on its page.",
                "muted",
            ));
            let out = ui.button("Sign out", Some(vn(VnAction::GogSignOut)));
            gog_items.push(buttons(vec![out], false));
        }
        None => {
            gog_items.push(said(
                "Sign in on GOG's page; it ends on a blank page: copy its address (it has \"code=\" in it) and paste it here.",
                "muted",
            ));
            let open = ui.button("Open GOG's sign-in", Some(vn(VnAction::GogOpenSignIn)));
            gog_items.push(buttons(vec![open], false));
            let typed = s.typed_gog.clone();
            gog_items.push(field(
                ui,
                "The address",
                "…on_login_success…code=…",
                &typed,
                false,
                |app, v| app.vn.typed_gog = v,
            ));
            let go = ui.button(
                if s.signing_in_gog {
                    "Signing in…"
                } else {
                    "Sign in"
                },
                (!s.signing_in_gog && gog::code_of(&typed).is_some())
                    .then_some(vn(VnAction::GogSignIn)),
            );
            gog_items.push(buttons(vec![go], true));
        }
    }
    let mut out = vec![vndb, steam, gog_items];
    if let Some(e) = &s.store_error {
        out.push(vec![said(e.clone(), "error")]);
    }
    out
}
