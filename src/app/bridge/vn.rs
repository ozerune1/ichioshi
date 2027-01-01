//! Visual novels on the phone: Discover (VNDB's), a visual novel's page,
//! the library, and Settings › Lists' accounts (VNDB, Steam, GOG).

use serde_json::{Value, json};

use super::form::{Change, buttons, check, field, heading, link, said, select};
use super::ui::Ui;
use crate::app::discover_ui::Loaded;
use crate::app::notes_ui::NoteOf;
use crate::app::vn_ui::{FileUse, LANGUAGES, VnAction, VnPage};
use crate::app::{Action, Origin, fmt_bytes};
use crate::vn::shop::Shop;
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
            (Some(_), Some(s)) => format!("Default ({s})"),
            (Some(_), None) => format!("Default (automatic: {auto})"),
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
            "Display language (Windows)",
            |l| &mut l.display,
            own.display,
            settings.display,
        ),
    ];
    let mut items = Vec::new();
    for (label, field, now, settings_now) in parts {
        let first = match (game, settings_now) {
            (None, _) => format!("Automatic ({automatic})"),
            (Some(_), Some(s)) => format!("Default ({})", name(&s)),
            (Some(_), None) => format!("Default (automatic: {automatic})"),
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
        "Games often start in the system locale's language. Japanese games may need a Japanese \
         locale to show their text correctly.",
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
    // (Played: how long, first.)
    if let Some((secs, _)) = ui.app.playtime(v.id, false) {
        facts.insert(
            0,
            format!("{} played", crate::app::vn_ui::playtime_short(secs)),
        );
    }
    // (Only its demo: said first.)
    if s.only_demo(v.id) {
        facts.insert(0, "Demo".to_owned());
    }
    // (On sale: how much off, where.)
    let sale = (ui.app.vn_sale(v.id))
        .and_then(|(store, p)| Some(format!("-{}% · {store} · {}", p.off?, p.now_said())));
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
        "airing": s.downloads.get(&v.id).map(|d| format!("Downloading · {:.0}%", d.progress.fraction() * 100.0)).or(sale),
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
    // (On sale: what is, found at the stores first.)
    let sales = match &s.sales {
        _ if !s.ask.on_sale => None,
        None if !s.catalogue_read() => Some(json!({"text": format!(
            "Loading Steam and GOG visual novels from VNDB. This takes a few minutes the first \
             time ({} so far)…",
            s.catalogue_count()
        )})),
        None | Some((Loaded::Loading, _)) => Some(json!({"text": s.sales_finding()})),
        Some((Loaded::Failed(e), _)) => Some(json!({
            "text": format!("Couldn't load sales: {e}. Trying again in a minute."),
            "error": true,
        })),
        Some((Loaded::Ready(_), _)) => None,
    };
    let (list, state) = match s.cache.get(&ask).map(|(l, _)| l) {
        _ if sales.is_some() => (Vec::new(), sales.unwrap_or_default()),
        None | Some(Loaded::Loading) => (Vec::new(), json!({"text": "Loading from VNDB…"})),
        Some(Loaded::Failed(e)) => (
            Vec::new(),
            json!({
                "text": format!("Couldn't load VNDB: {e}"),
                "error": true,
                "retry": ui.act(vn(VnAction::Retry)),
            }),
        ),
        Some(Loaded::Ready(shelf)) if shelf.items.is_empty() => (
            Vec::new(),
            json!({"text": if s.ask.on_sale { "Nothing on sale matches your search." } else { "No results \
                                                                                      on \
                                                                                      VNDB." }}),
        ),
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
        "nh": true,
        "hint": "Search VNDB by title, in any language",
        "sources": Value::Null,
        "sorts": sorts,
        "languages": languages,
        "nh_query": ui.field(&s.typed, |app, q| app.vn.typed = q),
        "nh_go": json!({"label": "Search", "id": ui.act(vn(VnAction::Search))}),
        "vn": narrowing(ui),
        "formats": [], "genres": [], "tags": [], "lists": [],
        "list": list,
        "state": state,
        "more": more,
    })
}

/// Discover's narrowing for visual novels (as anime's): dropdowns
/// (original language, years, rating, development) and chips tapped round
/// (length, platforms, tags, your VNDB list's labels).
fn narrowing(ui: &mut Ui) -> Value {
    use crate::app::vn_ui::{DEVSTATUS, Narrow, ORIGINAL_LANGUAGES, vn_years};
    use crate::vn::vndb::{ADULT_TAGS, COMMON_TAGS, Choice, LENGTHS, PLATFORMS};
    let a = ui.app.vn.ask.clone();
    let adult = ui.app.adult_on();
    let signed_in = ui.app.vn.accounts.vndb.is_some();
    let narrow = |n: Narrow| vn(VnAction::Narrow(n));
    let tri = |ui: &mut Ui, label: &str, state: Option<Choice>, n: Narrow| {
        json!({
            "label": label,
            "state": match state {
                None => Value::Null,
                Some(Choice::Include) => json!("in"),
                Some(Choice::Exclude) => json!("out"),
            },
            "id": ui.act(narrow(n)),
        })
    };
    let select = |ui: &mut Ui, items: Vec<(String, bool, Narrow)>| -> Vec<Value> {
        items
            .into_iter()
            .map(|(label, on, n)| json!({"label": label, "on": on, "id": ui.act(narrow(n))}))
            .collect()
    };
    let years = vn_years();
    let year_items = |any: &str, now: Option<u16>, make: fn(Option<u16>) -> Narrow| {
        std::iter::once((any.to_owned(), now.is_none(), make(None)))
            .chain(
                years
                    .iter()
                    .map(|y| (y.to_string(), now == Some(*y), make(Some(*y)))),
            )
            .collect::<Vec<_>>()
    };
    let olang = select(
        ui,
        ORIGINAL_LANGUAGES
            .iter()
            .map(|(l, c)| {
                (
                    (*l).to_owned(),
                    *c == a.olang.as_deref(),
                    Narrow::Olang(c.map(str::to_owned)),
                )
            })
            .collect(),
    );
    let from = select(
        ui,
        year_items("From any year", a.from_year, Narrow::FromYear),
    );
    let to = select(ui, year_items("To any year", a.to_year, Narrow::ToYear));
    let ratings = super::browse::scores(ui, a.ratings, |app, r| {
        app.vn_action(VnAction::Narrow(Narrow::Ratings(r)))
    });
    let dev = select(
        ui,
        DEVSTATUS
            .iter()
            .map(|(l, d)| ((*l).to_owned(), *d == a.devstatus, Narrow::Devstatus(*d)))
            .collect(),
    );
    let state = |list: &[(u8, Choice)], k: u8| list.iter().find(|(x, _)| *x == k).map(|(_, c)| *c);
    let lengths: Vec<Value> = LENGTHS
        .iter()
        .map(|(n, name)| tri(ui, name, state(&a.lengths, *n), Narrow::Length(*n)))
        .collect();
    let platforms: Vec<Value> = PLATFORMS
        .iter()
        .map(|(code, name)| {
            let st = a.platforms.iter().find(|(p, _)| p == code).map(|(_, c)| *c);
            tri(ui, name, st, Narrow::Platform((*code).into()))
        })
        .collect();
    let common: Vec<(&str, &str)> = (COMMON_TAGS.iter().copied())
        .chain(adult.then_some(ADULT_TAGS[0]))
        .collect();
    let tag_state = |id: &str| a.tags.iter().find(|(t, _, _)| t == id).map(|(_, _, c)| *c);
    let mut tags: Vec<Value> = common
        .iter()
        .map(|(id, name)| {
            tri(
                ui,
                name,
                tag_state(id),
                Narrow::Tag((*id).into(), (*name).into()),
            )
        })
        .collect();
    for (id, name, c) in a
        .tags
        .iter()
        .filter(|(t, _, _)| !common.iter().any(|(i, _)| i == t))
    {
        tags.push(tri(
            ui,
            name,
            Some(*c),
            Narrow::Tag(id.clone(), name.clone()),
        ));
    }
    let mut found = Vec::new();
    let typed = ui.app.vn.tag_query.clone();
    let found_list: Vec<(String, String)> = match &ui.app.vn.tags_found {
        Some((_, Loaded::Ready(list))) if !typed.trim().is_empty() => list.clone(),
        _ => Vec::new(),
    };
    {
        for (id, name) in found_list
            .into_iter()
            .filter(|(id, _)| tag_state(id).is_none())
        {
            let (i, n) = (id.clone(), name.clone());
            found.push(json!({
                "label": name,
                "state": Value::Null,
                "id": ui.edit(move |app| {
                    app.vn_action(VnAction::Narrow(Narrow::Tag(i.clone(), n.clone())));
                    app.vn.tag_query.clear();
                }),
            }));
        }
    }
    let labels: Vec<Value> = if signed_in {
        Label::ALL
            .iter()
            .map(|l| {
                tri(
                    ui,
                    l.name(),
                    state(&a.labels, l.id() as u8),
                    Narrow::Label(l.id() as u8),
                )
            })
            .collect()
    } else {
        Vec::new()
    };
    let chosen = a.lengths.len()
        + a.platforms.len()
        + a.tags.len()
        + a.labels.len()
        + a.ratings.picked()
        + [
            a.olang.is_some(),
            a.from_year.is_some(),
            a.to_year.is_some(),
            a.devstatus.is_some(),
            a.on_sale,
        ]
        .iter()
        .filter(|b| **b)
        .count();
    let on_sale = json!({"on": a.on_sale, "id": ui.act(narrow(Narrow::OnSale))});
    json!({
        "on_sale": on_sale,
        "olang": olang,
        "from": from,
        "to": to,
        "ratings": ratings,
        "dev": dev,
        "lengths": lengths,
        "platforms": platforms,
        "tags": tags,
        "tag_query": ui.field(&typed, |app, q| app.vn.tag_query = q),
        "found_tags": found,
        "labels": labels,
        "chosen": chosen,
        "clear": a.narrowed().then(|| ui.act(narrow(Narrow::Clear))),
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
    let library = match s.library.find(id) {
        Some(_) => {
            json!({"in": true, "remove": ui.button("Remove", Some(vn(VnAction::AskRemove(id))))})
        }
        None => {
            json!({"in": false, "add": ui.button("+  Add to library", Some(vn(VnAction::Add)))})
        }
    };
    // Your VNDB list.
    let list = match &s.accounts.vndb {
        None => json!({"note": "Sign in to VNDB (More › Lists) to add this to your list."}),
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
                "days": entry.as_ref().and_then(|e| {
                    crate::tracking::days_text(e.started.as_deref(), e.finished.as_deref())
                }),
                "notes": super::series::notes(ui, NoteOf::Vn(id)),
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
        // (Its release's installer, not yet run: run first, by Play.)
        let play = if g.installer {
            "▶  Run installer"
        } else {
            "▶  Play"
        };
        // (Its copy protection doesn't run under Wine: no Play, why said.)
        let unplayable = g.unplayable_here();
        let mut buttons = Vec::new();
        if unplayable.is_none() {
            buttons.push(ui.button(play, Some(vn(VnAction::Play(id)))));
        }
        // (A Steam game's saves synced with Steam Cloud without playing.)
        if g.steam.is_some() {
            buttons.push(ui.button(
                "⇅  Sync saves with Steam",
                Some(vn(VnAction::SteamSync(id))),
            ));
        }
        buttons.push(ui.button("Delete files", Some(vn(VnAction::Uninstall(id)))));
        game.push(json!({
            "buttons": buttons,
            "text": if let Some(why) = &unplayable {
                format!("From {} · {} · can't be played here: {why}. Delete the files to download \
                         a different version.", g.source_said(), fmt_bytes(g.bytes))
            } else if g.installer {
                format!("From {} · {} · an installer. Run it to install the game, then press Play", g.source_said(), fmt_bytes(g.bytes))
            } else {
                format!("From {} · {}{}", g.source_said(), fmt_bytes(g.bytes),
                    if windows { " · runs in Ichioshi's Windows runtime" } else { "" })
            },
        }));
        // How the runtime runs it (each not picked: Settings').
        if windows {
            let mut items = vec![heading(
                "Compatibility",
                Some("Anything you don't change here uses the default from Settings".into()),
            )];
            items.extend(runtime_options(ui, Some(id)));
            game.push(json!({"items": items}));
        }
    } else if s.gog_owned_product(id).is_some() {
        game.push(json!({
            "buttons": [ui.button("↓  Download from GOG", Some(vn(VnAction::Download(id))))],
            "text": "You own it on GOG.",
        }));
    } else if s.phone_steam_app(id).is_some() {
        game.push(json!({
            "buttons": [ui.button("↓  Download from Steam", Some(vn(VnAction::SteamPhoneDownload(id))))],
            "text": "You own it on Steam.",
        }));
    }
    // Files you downloaded yourself (from a store Ichioshi doesn't sign in
    // to): the game set up from one, a patch put in from one.
    {
        let busy = ui.app.vn.downloads.contains_key(&id);
        let installed = (ui.app.vn.library.find(id)).is_some_and(|e| e.installed.is_some());
        let target = ui.app.patch_target(id).is_some();
        let from_files: Vec<String> = (ui.app.vn.library.find(id).iter())
            .flat_map(|e| e.patches.iter())
            .filter_map(|k| k.strip_prefix("file:").map(str::to_owned))
            .collect();
        let mut own = Vec::new();
        if !installed {
            own.push(ui.button(
                "Add the game from a file",
                (!busy).then(|| vn(VnAction::FromFile(id, FileUse::Game))),
            ));
        }
        if target {
            own.push(ui.button(
                "Add a patch from a file",
                (!busy).then(|| vn(VnAction::FromFile(id, FileUse::Patch))),
            ));
        }
        let text = if from_files.is_empty() {
            "A game or patch you downloaded from a store (zip, 7z or RAR).".to_owned()
        } else {
            format!("Patches added from files: {}", from_files.join(", "))
        };
        game.push(json!({"buttons": own, "text": text}));
    }
    // Its saves, synced with GOG (or how to have them synced).
    if let Some((text, button)) = ui.app.saves_line(id) {
        let buttons: Vec<Value> = button
            .map(|(label, a)| ui.button(label, Some(vn(a))))
            .into_iter()
            .collect();
        game.push(json!({"buttons": buttons, "text": text}));
    }
    // Or through Google Drive.
    if let Some((text, buttons)) = ui.app.drive_saves_line(id) {
        let buttons: Vec<Value> = buttons
            .into_iter()
            .map(|(label, a)| ui.button(label, Some(vn(a))))
            .collect();
        game.push(json!({"buttons": buttons, "text": text}));
    }
    let s = &ui.app.vn;
    let entry = s.library.find(id);
    let apps = s.steam_apps(id);
    let installed = entry.is_some_and(|e| e.installed.is_some());
    if let Some(app_id) = apps.first().copied() {
        let owned = s.steam_owned.contains(&app_id);
        let store = crate::vn::steam::store_url(app_id);
        let open = ui.edit(move |app| app.ctx.open_url(&store));
        let text = if s.phone_steam_app(id).is_some() || installed {
            ""
        } else if s.accounts.steam_phone.is_none() {
            if owned {
                "You own this on Steam. Sign in to Steam (More › Lists) to download and play it \
                 here."
            } else {
                "Own it on Steam? Sign in to Steam (More › Lists) to download and play it here."
            }
        } else {
            "The Steam account on this phone doesn't own this."
        };
        game.push(json!({
            "buttons": [{"label": "On Steam ↗", "id": open}],
            "text": text,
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
            Some((Loaded::Loading, _)) | None => "Looking for releases…",
            _ => "VNDB doesn't list a release on Steam or GOG.",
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
                items.push(said(format!("{title} · not owned"), "muted"));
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
    // Its games at the stores Ichioshi downloads from: their files (the
    // game, patches, extras).
    let mut shops: Vec<Value> = Vec::new();
    for b in ui.app.vn_store_boxes(id) {
        shops.push(heading(b.heading(), None));
        shops.push(link(ui, &format!("{} ↗", b.name), b.url));
        if let Some(note) = b.note {
            shops.push(said(note, "muted"));
        }
        for r in b.rows {
            shops.push(said(r.text, ""));
            if let Some(label) = r.button {
                let go = ui.button(&label, r.action.map(vn));
                shops.push(buttons(vec![go], false));
            }
        }
    }
    // Where it's sold (VNDB's store links).
    let mut stores: Vec<Value> = Vec::new();
    let (found, _) = ui.app.vn_stores(id);
    if !found.is_empty() {
        stores.push(said(
            "Stores that sell the computer version, according to VNDB.",
            "muted",
        ));
    }
    for store in found {
        let what = store.said();
        let label = if what.is_empty() {
            format!("{} ↗", store.name)
        } else {
            format!("{} ↗ · {what}", store.name)
        };
        // (Its price: now, and on sale before and how much off.)
        let price = ui.app.store_price(&store.url).map(|p| {
            let sale = p.sale_said();
            json!({
                "now": p.now_said(),
                "was": sale.as_ref().map(|s| s.0.clone()),
                "off": sale.map(|s| s.1),
            })
        });
        let mut item = link(ui, &label, store.url);
        item["price"] = price.unwrap_or(Value::Null);
        stores.push(item);
    }
    if let Some(line) = ui.app.vn_stores_18_said(id, "More › Library") {
        stores.push(said(line, "muted"));
    }
    // Its patches (VNDB's): each said, with its pages.
    let mut patches: Vec<Value> = Vec::new();
    let found = ui.app.vn_patches(id);
    if !found.is_empty() {
        patches.push(said(
            "From VNDB. Patches are made and hosted by their creators, and each installs \
             differently. Download one from its page, then follow its instructions.",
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
        "alt": Some(
            [v.romaji.clone(), v.alttitle.clone()]
                .into_iter()
                .flatten()
                .filter(|a| *a != v.title)
                .collect::<Vec<_>>()
                .join(" · "),
        )
        .filter(|a| !a.is_empty()),
        "cover": (v.cover_safe() || app.adult_on()).then(|| v.cover.clone()).flatten(),
        "facts": facts.join(" · "),
        "genres": v.tags.iter().take(8).cloned().collect::<Vec<_>>(),
        "links": [{"label": "VNDB ↗", "id": vndb_link}],
        "description": v.description,
        "library": library,
        "list": list,
        "game": game,
        "played": ui.app.playtime(id, true).map(|(secs, last)| crate::app::vn_ui::playtime_said(secs, last)),
        "shops": shops,
        "stores": stores,
        "patches": patches,
    })
}

/// The library: yours, your VNDB list's and your games'.
pub(super) fn library(ui: &mut Ui) -> Value {
    let app = ui.app;
    let s = &app.vn;
    // (Its groups as chips; the chosen one's choices, when it has several,
    // to pick from beside them.)
    let filters: Vec<Value> = (s.library_filters(app.adult_on()).into_iter())
        .map(|g| {
            let choices: Vec<Value> = (g.choices.iter())
                .map(|(label, f)| {
                    json!({
                        "label": label,
                        "on": s.filter == *f,
                        "id": ui.act(vn(VnAction::SetFilter(*f))),
                    })
                })
                .collect();
            json!({
                "label": g.name,
                "on": g.on(s.filter),
                "id": ui.act(vn(VnAction::SetFilter(g.chosen(s.filter)))),
                "choices": choices,
            })
        })
        .collect();
    let shown: Vec<(u32, Vn)> = s
        .shown(app.adult_on())
        .into_iter()
        .map(|(id, v)| (id, v.clone()))
        .collect();
    let list: Vec<Value> = shown
        .iter()
        .map(|(id, v)| poster(ui, v, vn(VnAction::OpenSaved(*id))))
        .collect();
    let empty = s.library_empty("More › Lists");
    let errors: Vec<String> = (s
        .list_error
        .iter()
        .map(|e| format!("Couldn't load your VNDB list: {e}")))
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
                    if acc.can_write { "" } else { " (read-only)" }
                ),
                "good",
            ));
            let out = ui.button("Sign out", Some(vn(VnAction::VndbSignOut)));
            vndb.push(buttons(vec![out], false));
        }
        None => {
            vndb.push(said(
                "Create a token with list access on VNDB (your profile › Applications), then paste \
                 it here.",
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
    // Steam: one sign-in, to Steam's account itself (its password, then
    // Steam Guard), for what you own and to download and play it here.
    // (Steam's page's sign-in, the computer's, isn't offered: it learns
    // less. One from before is shown, to sign out of.)
    let mut steam = vec![heading(
        "Steam",
        Some("Your games, downloaded and played here".into()),
    )];
    let how = "Signs in to your Steam account with your password and Steam Guard. Ichioshi keeps \
               Steam's sign-in token, not your password.";
    match (&a.steam_phone, &a.steam) {
        (Some(p), _) => {
            steam.push(said(
                format!(
                    "Signed in as {} · {}",
                    p.account,
                    crate::app::counted(s.steam_owned.len(), "game")
                ),
                "good",
            ));
            let out = ui.button("Sign out", Some(vn(VnAction::SteamPhoneSignOut)));
            steam.push(buttons(vec![out], false));
        }
        (None, Some(acc)) => {
            steam.push(said(
                format!(
                    "Signed in as {} · {} (from your profile)",
                    acc.name,
                    crate::app::counted(s.steam_owned.len(), "game")
                ),
                "good",
            ));
            steam.push(said(
                format!("To download and play them here, sign in to your Steam account. {how}"),
                "muted",
            ));
            let go = ui.button("Sign in to Steam", Some(vn(VnAction::SteamPhoneSignIn)));
            let out = ui.button("Sign out", Some(vn(VnAction::SteamSignOut)));
            steam.push(buttons(vec![go, out], true));
        }
        (None, None) => {
            steam.push(said(how, "muted"));
            let go = ui.button("Sign in to Steam", Some(vn(VnAction::SteamPhoneSignIn)));
            steam.push(buttons(vec![go], true));
        }
    }
    let mut gog_items = vec![heading(
        "GOG",
        Some("Games are downloaded and played in Ichioshi".into()),
    )];
    match &a.gog {
        Some(acc) => {
            gog_items.push(said(
                format!(
                    "Signed in as {} · {}",
                    acc.name,
                    crate::app::counted(s.gog_owned.len(), "game")
                ),
                "good",
            ));
            gog_items.push(check(
                ui,
                "Sync game saves with GOG",
                !acc.no_save_sync,
                |app, on| app.vn_action(VnAction::SyncSaves(on)),
            ));
            gog_items.push(said(
                "Before a game starts and after it closes. For games GOG doesn't sync, you can \
                 sync saves with Google Drive on the game's page.",
                "muted",
            ));
            let out = ui.button("Sign out", Some(vn(VnAction::GogSignOut)));
            gog_items.push(buttons(vec![out], false));
        }
        None => {
            gog_items.push(said(
                "Sign in on GOG's page. You'll land on a blank page. Copy its address (it contains \
                 \"code=\") and paste it here.",
                "muted",
            ));
            let open = ui.button("Open GOG's sign-in", Some(vn(VnAction::GogOpenSignIn)));
            gog_items.push(buttons(vec![open], false));
            let typed = s.typed_gog.clone();
            gog_items.push(field(
                ui,
                "Address of the blank page",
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
    // JAST: its games downloaded and set up here; their patches put in
    // games from any store.
    let mut jast_items = vec![heading(
        "JAST",
        Some("Games and patches, downloaded and set up here".into()),
    )];
    match &a.jast {
        Some(acc) => {
            jast_items.push(said(
                format!(
                    "Signed in as {} · {}",
                    acc.email,
                    crate::app::counted(s.jast_owned.len(), "game")
                ),
                "good",
            ));
            let out = ui.button("Sign out", Some(vn(VnAction::JastSignOut)));
            jast_items.push(buttons(vec![out], false));
        }
        None => {
            jast_items.push(said(
                "Your JAST store account (jaststore.com). Ichioshi keeps JAST's sign-in token, not \
                 your password.",
                "muted",
            ));
            let email = s.typed_jast_email.clone();
            jast_items.push(field(
                ui,
                "Email",
                "you@example.com",
                &email,
                false,
                |app, v| app.vn.typed_jast_email = v,
            ));
            let password = s.typed_jast_password.clone();
            jast_items.push(field(ui, "Password", "", &password, true, |app, v| {
                app.vn.typed_jast_password = v
            }));
            let ready = !s.signing_in_jast && !email.trim().is_empty() && !password.is_empty();
            let go = ui.button(
                if s.signing_in_jast {
                    "Signing in…"
                } else {
                    "Sign in"
                },
                ready.then_some(vn(VnAction::JastSignIn)),
            );
            jast_items.push(buttons(vec![go], true));
        }
    }
    // itch.io: an API key of yours (its official API).
    let mut itch_items = vec![heading(
        "itch.io",
        Some("Games and patches, downloaded and set up here".into()),
    )];
    match &a.itch {
        Some(acc) => {
            itch_items.push(said(
                format!(
                    "Signed in as {} · {}",
                    acc.name,
                    crate::app::counted(s.itch_owned.len(), "game")
                ),
                "good",
            ));
            let out = ui.button("Sign out", Some(vn(VnAction::ItchSignOut)));
            itch_items.push(buttons(vec![out], false));
        }
        None => {
            itch_items.push(said(
                "Create an API key for Ichioshi on itch.io's API keys page, then paste it here.",
                "muted",
            ));
            itch_items.push(link(
                ui,
                "API keys ↗",
                crate::vn::itch::KEYS_PAGE.to_owned(),
            ));
            let key = s.typed_itch_key.clone();
            itch_items.push(field(ui, "API key", "", &key, true, |app, v| {
                app.vn.typed_itch_key = v
            }));
            let ready = !s.signing_in_itch && !key.trim().is_empty();
            let go = ui.button(
                if s.signing_in_itch {
                    "Signing in…"
                } else {
                    "Sign in"
                },
                ready.then_some(vn(VnAction::ItchSignIn)),
            );
            itch_items.push(buttons(vec![go], true));
        }
    }
    let mut out = vec![vndb, steam, gog_items, jast_items, itch_items];
    // The stores signed in to on their own pages (MangaGamer, Johren,
    // DLsite): the phone's own sign-in page.
    for shop in Shop::ALL {
        if shop.adult() && !ui.app.adult_on() {
            continue;
        }
        let mut items = vec![heading(shop.name(), Some(shop.about().into()))];
        if ui.app.vn.accounts.shops.contains_key(&shop) {
            let n = ui.app.vn.shop_items.get(&shop).map_or(0, Vec::len);
            items.push(said(
                format!("Signed in · {}", crate::app::counted(n, "game")),
                "good",
            ));
            let again = ui.button("Sign in again", Some(vn(VnAction::ShopSignIn(shop))));
            let out = ui.button("Sign out", Some(vn(VnAction::ShopSignOut(shop))));
            items.push(buttons(vec![again, out], false));
        } else {
            items.push(said(
                "You sign in on the store's page. Ichioshi keeps that session, not your password.",
                "muted",
            ));
            let go = ui.button(
                format!("Sign in on {}'s page", shop.name()),
                Some(vn(VnAction::ShopSignIn(shop))),
            );
            items.push(buttons(vec![go], true));
        }
        out.push(items);
    }
    if let Some(e) = &s.store_error {
        out.push(vec![said(e.clone(), "error")]);
    }
    out
}
