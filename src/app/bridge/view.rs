//! The phone app's view of the core (each page, as JSON), and the commands
//! its UI sends.

use serde::Deserialize;
use serde_json::{Value, json};

use super::ui::{Handler, Handles, Ui};
use super::{
    Core, browse, calendar, dialogs, discussion, downloads, drive, library, manga, pages, party,
    play, series, settings,
};
use crate::app::watching::PlayerAction;
use crate::app::{Action, App, Origin, Page};

/// What the UI asks the app to do.
#[derive(Debug, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum Command {
    /// A button (its handle).
    Press {
        id: String,
    },
    /// Text typed into a field (its handle).
    Input {
        id: String,
        value: String,
    },
    /// One of the tabs along the bottom.
    Tab {
        tab: Tab,
    },
    /// Android's back button (the UI's own sheets and groups first).
    Back,
    DismissNote,
    /// How far the player got: saved, and told to your lists and servers.
    Played {
        id: u64,
        episode: u32,
        position: f64,
        duration: f64,
        /// What next: "next", "prev", "auto" (it ended).
        #[serde(default)]
        then: Option<String>,
        /// It was played to its end.
        #[serde(default)]
        ended: bool,
    },
    /// Files the phone's picker put in a series' folder (its "Add
    /// files…"): how many, and what couldn't be, or wasn't of its kind.
    Picked {
        id: u64,
        #[serde(default)]
        added: usize,
        #[serde(default)]
        failed: Vec<String>,
        #[serde(default)]
        other: Vec<String>,
    },
    /// A visual novel's file the phone's picker copied into its folder's
    /// .import (its game's or a patch's): set up from there.
    VnPicked {
        id: u32,
        what: crate::app::vn_ui::FileUse,
        #[serde(default)]
        added: usize,
        #[serde(default)]
        failed: Vec<String>,
        #[serde(default)]
        other: Vec<String>,
    },
    /// Signed in to a store on its own page (the phone's): its session,
    /// cookies by address.
    WebSignedIn {
        store: String,
        #[serde(default)]
        session: Value,
    },
    /// Signed in to Steam on the phone (its sign-in screen): the account,
    /// and the apps its licences give.
    SteamSignedIn {
        account: String,
        #[serde(default)]
        apps: Vec<u32>,
    },
    /// The runtime's game screen closed (its game's saves are synced),
    /// the game having run this many seconds; where its Windows' drive
    /// C: is (what a game's installer installed is looked for there).
    GameClosed {
        #[serde(default)]
        played: u64,
        #[serde(default)]
        drive_c: String,
    },
    /// Google Drive's OAuth client file, which the phone's picker copied in
    /// (or what it couldn't, or what wasn't a JSON file).
    DriveClientPicked {
        #[serde(default)]
        failed: Vec<String>,
        #[serde(default)]
        other: Vec<String>,
    },
}

#[derive(Debug, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Tab {
    Library,
    Discover,
    Downloads,
    More,
}

pub(super) fn command(app: &mut App, core: &mut Core, command: Command) -> Value {
    match command {
        Command::Press { id } => match core.handles.get(&id) {
            Some(Handler::Act(a)) => {
                let a = a.clone();
                act(app, core, a);
            }
            Some(Handler::Edit(f)) => f(app),
            Some(Handler::Input(_)) | None => {}
        },
        Command::Input { id, value } => {
            if let Some(Handler::Input(f)) = core.handles.get(&id) {
                f(app, value);
            }
        }
        Command::Tab { tab } => match tab {
            Tab::Library => app.perform(Action::GoLibrary),
            Tab::Discover => app.perform(Action::GoDiscover),
            Tab::Downloads => app.perform(Action::GoDownloads),
            Tab::More => {
                app.cancel_listing();
                app.page = Page::Settings;
            }
        },
        Command::Back => {
            if app.close_any_dialog() {
                return Value::Null;
            }
            match &app.page {
                Page::Home => return json!({"exit": true}),
                Page::Anime(_) | Page::Manga(_) | Page::Vn(_) | Page::Files(_) | Page::Remux(_) => {
                    app.perform(Action::Back)
                }
                Page::Playlist(_) | Page::Storage(_) | Page::Party => app.page = Page::Settings,
                _ => app.perform(Action::GoLibrary),
            }
        }
        Command::DismissNote => app.status = None,
        Command::Played {
            id,
            episode,
            position,
            duration,
            then,
            ended,
        } => play::played(
            app,
            core,
            id,
            episode,
            position,
            duration,
            then.as_deref(),
            ended,
        ),
        Command::Picked {
            id,
            added,
            failed,
            other,
        } => app.files_added(id, added, failed, other),
        Command::VnPicked {
            id,
            what,
            added,
            failed,
            other,
        } => app.vn_picked(id, what, added, failed, other),
        Command::WebSignedIn { store, session } => {
            if let Some(shop) = crate::vn::shop::Shop::of_key(&store) {
                app.shop_signed_in(shop, Ok(crate::web_sign_in::Session::from_said(&session)));
            }
        }
        Command::SteamSignedIn { account, apps } => app.steam_phone_signed_in(account, apps),
        Command::GameClosed { played, drive_c } => app.vn_game_closed(played, &drive_c),
        Command::DriveClientPicked { failed, other } => drive::client_picked(app, failed, other),
    }
    // (Whatever it did, the watch party's chat may be on screen now, or not.)
    party::look(app, false);
    Value::Null
}

/// An action, as the desktop GUI does it (playing is the phone app's).
fn act(app: &mut App, core: &mut Core, action: Action) {
    match action {
        Action::Player(PlayerAction::Play { id, episode }) => {
            // (What played from the Storage page is done with.)
            app.aside = None;
            play::play(app, core, id, episode)
        }
        Action::Player(PlayerAction::Kept { held, episode }) => {
            if let Some(id) = app.play_aside(&held) {
                play::play(app, core, id, episode);
            }
        }
        Action::Player(PlayerAction::Trailer { id, video }) => {
            app.choose_trailer(id, &video);
            play::trailer(app, core, id)
        }
        // The phone's installer installs the downloaded APK.
        Action::Update(crate::app::update_ui::UpdateAction::Install) => {
            if let crate::app::update_ui::Status::Ready { path, .. } = &app.update.status {
                (core.emit)("install", json!({"path": path}));
            }
        }
        // The phone's own picker chooses the files, and copies them in.
        Action::Manga(crate::app::manga_ui::MangaAction::AddFiles(id)) => {
            if let Some(s) = app.manga.library.find(id) {
                let takes = app.importable(id);
                (core.emit)(
                    "pick",
                    json!({
                        "id": id,
                        "folder": s.folder,
                        "title": takes.title,
                        "mimes": takes.mimes,
                        "extensions": takes.extensions,
                    }),
                );
            }
        }
        // Google Drive's client file: the phone's own picker copies it in.
        Action::DriveLoadClient => drive::pick_client(app, core),
        // A store's own sign-in page (MangaGamer, Johren, DLsite, Denpasoft): the
        // phone's; its session comes back (web_signed_in).
        Action::Vn(crate::app::vn_ui::VnAction::ShopSignIn(shop)) => {
            (core.emit)(
                "web_sign_in",
                json!({"store": shop.key(),
                    "page": shop.page().with_session(app.vn.accounts.shops.get(&shop))}),
            );
        }
        // A visual novel's game or patch from a file: the phone's own picker
        // copies it into the visual novel's folder (then it's set up).
        Action::Vn(crate::app::vn_ui::VnAction::FromFile(id, what)) => {
            let folder = match app.vn.library.find(id) {
                Some(e) => e.folder.clone(),
                None => {
                    // (Into the library first: it has its folder then.)
                    let Some(v) = app.vn.vn(id).cloned() else {
                        return;
                    };
                    let releases = app.vn.releases(id).to_vec();
                    let root = app.vn_root();
                    let folder = app.vn.library.add(&v, releases, &root).folder.clone();
                    app.vn.save_library();
                    folder
                }
            };
            let _ = std::fs::remove_dir_all(folder.join(".import"));
            (core.emit)(
                "pick",
                json!({
                    "id": id,
                    "folder": folder.join(".import"),
                    "then": "vn_picked",
                    "what": what,
                    "mimes": ["application/zip", "application/x-7z-compressed",
                              "application/vnd.rar", "application/x-rar-compressed",
                              "application/x-msdownload", "application/vnd.microsoft.portable-executable"],
                    "extensions": ["zip", "7z", "rar", "exe"],
                }),
            );
        }
        // Steam on the phone: its own sign-in screen; signing out there too.
        Action::Vn(crate::app::vn_ui::VnAction::SteamPhoneSignIn) => {
            (core.emit)("steam_sign_in", Value::Null);
        }
        // (Signing out of Steam on the phone: of both its sign-ins, the
        // account's and a profile's from before.)
        Action::Vn(crate::app::vn_ui::VnAction::SteamPhoneSignOut) => {
            app.perform(Action::Vn(crate::app::vn_ui::VnAction::SteamPhoneSignOut));
            if app.vn.accounts.steam.is_some() {
                app.perform(Action::Vn(crate::app::vn_ui::VnAction::SteamSignOut));
            }
            (core.emit)("steam_sign_out", Value::Null);
        }
        // The phone's own runtime starts a Windows game (or a Steam game, to
        // sync its saves only).
        Action::Vn(
            a @ (crate::app::vn_ui::VnAction::Play(_) | crate::app::vn_ui::VnAction::SteamSync(_)),
        ) => {
            app.perform(Action::Vn(a));
            if let Some(launch) = app.vn.launch.take() {
                (core.emit)("run_game", json!(launch));
            }
        }
        other => app.perform(other),
    }
}

/// Is something moving on its own (downloads, an upload to Google Drive),
/// so the view changes?
pub(super) fn moving(app: &App) -> bool {
    app.active_downloads() > 0 || app.update.downloading() || drive::running(app).is_some()
}

/// The tab a page is under.
fn tab(app: &App) -> Tab {
    let in_library = |id: u64| app.library.find(id).is_some();
    match &app.page {
        Page::Home | Page::Calendar | Page::Remux(_) => Tab::Library,
        Page::Discover | Page::Results | Page::Files(_) => Tab::Discover,
        Page::Anime(ap) => {
            let found = matches!(ap.origin, Origin::Discover | Origin::Results);
            if found && !in_library(ap.anime.anilist_id) {
                Tab::Discover
            } else {
                Tab::Library
            }
        }
        Page::Manga(mp) => {
            let found = matches!(mp.origin, Origin::Discover | Origin::Results);
            if found && app.manga.library.find(mp.media.id).is_none() {
                Tab::Discover
            } else {
                Tab::Library
            }
        }
        Page::Vn(p) => {
            let found = !matches!(p.origin, Origin::Library | Origin::Calendar);
            if found && app.vn.library.find(p.vn.id).is_none() {
                Tab::Discover
            } else {
                Tab::Library
            }
        }
        Page::Downloads => Tab::Downloads,
        Page::Playlist(_) | Page::Storage(_) | Page::Settings | Page::Party => Tab::More,
    }
}

pub(super) fn view(app: &App, handles: &mut Handles) -> Value {
    let mut ui = Ui::new(app, handles);
    let mut page = match &app.page {
        Page::Home => {
            let page = library::page(&mut ui);
            calendar::with_switch(&mut ui, page)
        }
        Page::Downloads => downloads::page(&mut ui),
        Page::Settings => settings::page(&mut ui),
        Page::Party => party::page(&mut ui),
        Page::Discover => browse::discover(&mut ui),
        Page::Calendar => calendar::page(&mut ui),
        Page::Anime(ap) => series::page(&mut ui, ap),
        Page::Manga(mp) => manga::page(&mut ui, mp),
        Page::Vn(p) => super::vn::page(&mut ui, p),
        Page::Results => browse::search(&mut ui),
        Page::Files(fp) => browse::files(&mut ui, fp),
        Page::Remux(rp) => pages::remux(&mut ui, rp),
        Page::Playlist(pp) => pages::playlist(&mut ui, pp),
        Page::Storage(sp) => pages::storage(&mut ui, sp),
    };
    app.cover_swaps().apply(&mut page);
    let dialog = dialogs::dialog(&mut ui);
    let discussion = discussion::view(&mut ui);
    let search = ui.edit(|app| {
        app.cancel_listing();
        app.page = Page::Results;
    });
    // Anime or manga: what Library, Discover and Search show.
    let now = app.kind();
    let kinds: Vec<Value> = crate::media::MediaKind::ALL
        .into_iter()
        .map(|k| {
            json!({
                "key": k.key(),
                "name": k.name(),
                "on": k == now,
                "id": ui.act(Action::SetKind(k)),
            })
        })
        .collect();
    let reader = super::manga::reader(&mut ui);
    let novel = super::manga::novel(&mut ui);
    json!({
        "theme": app.settings.theme.css(),
        "page": page,
        "reader": reader,
        "novel": novel,
        "kind": {"key": now.key(), "name": now.name(), "choices": kinds},
        "dialog": dialog,
        "discussion": discussion,
        "search": search,
        "tab": match tab(app) {
            Tab::Library => "library",
            Tab::Discover => "discover",
            Tab::Downloads => "downloads",
            Tab::More => "more",
        },
        "servers": app.servers_mode(),
        "downloading": app.active_downloads(),
        // (Said in the watch party's chat, since you looked.)
        "said": app.party_unread(),
        // (Settings are under More here.)
        "note": app.status.as_ref().map(|s| {
            json!({"text": s.text.replace("Settings › ", "More › "), "error": s.error})
        }),
    })
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::app::manga_ui::MangaAction;

    /// A novel's "Add files…" on the phone: the phone's own picker is asked
    /// (for e-books, into its folder); what it put there is looked at and
    /// said.
    #[test]
    fn adding_files_asks_the_phones_picker() {
        let dir = tempfile::tempdir().unwrap();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let mut app = App::create(
            rt.handle().clone(),
            dir.path().join("state"),
            crate::app::Waker::new(|| {}, |_| {}),
        );
        let media = crate::browse::Media {
            id: 40002,
            english: Some("Plum Lantern".into()),
            format: Some("NOVEL".into()),
            ..Default::default()
        };
        let folder = app
            .manga
            .library
            .add(&media, &dir.path().join("Novels"))
            .folder
            .clone();
        let sent: Arc<Mutex<Vec<(String, Value)>>> = Arc::default();
        let into = sent.clone();
        let mut core = Core {
            handles: Handles::default(),
            emit: Arc::new(move |name, v| into.lock().unwrap().push((name.to_owned(), v))),
            rt: rt.handle().clone(),
        };
        act(
            &mut app,
            &mut core,
            Action::Manga(MangaAction::AddFiles(40002)),
        );
        let sent = sent.lock().unwrap().clone();
        let [(name, ask)] = &sent[..] else {
            panic!("{sent:?}")
        };
        assert_eq!(name, "pick");
        assert_eq!(ask["id"], 40002);
        assert_eq!(ask["folder"], json!(folder));
        assert!(
            ask["mimes"]
                .as_array()
                .unwrap()
                .contains(&json!("application/epub+zip"))
        );
        assert!(
            ask["extensions"]
                .as_array()
                .unwrap()
                .contains(&json!("epub"))
        );

        // The picker copied one in.
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("Plum Lantern Vol. 1.epub"), b"a book").unwrap();
        command(
            &mut app,
            &mut core,
            serde_json::from_value(json!({"do": "picked", "id": 40002, "added": 1})).unwrap(),
        );
        assert_eq!(
            app.status.as_ref().map(|s| s.text.clone()),
            Some(format!("Added 1 to {}", folder.display()))
        );
        let keys: Vec<String> = (app.listed_chapters(40002).iter())
            .map(|l| l.chapter.key())
            .collect();
        assert_eq!(keys, ["v1"]);
    }

    /// A visual novel's game from a file on the phone: the phone's own
    /// picker is asked (archives and installers, into its folder's
    /// .import); what it copied there is set up.
    #[test]
    fn a_visual_novels_file_from_the_phones_picker() {
        use crate::app::vn_ui::{FileUse, VnAction};
        let dir = tempfile::tempdir().unwrap();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let mut app = App::create(
            rt.handle().clone(),
            dir.path().join("state"),
            crate::app::Waker::new(|| {}, |_| {}),
        );
        let vn = crate::vn::vndb::Vn {
            id: 17,
            title: "Lamp Street".into(),
            ..Default::default()
        };
        let folder = (app.vn.library)
            .add(&vn, vec![], &dir.path().join("Visual novels"))
            .folder
            .clone();
        let sent: Arc<Mutex<Vec<(String, Value)>>> = Arc::default();
        let into = sent.clone();
        let mut core = Core {
            handles: Handles::default(),
            emit: Arc::new(move |name, v| into.lock().unwrap().push((name.to_owned(), v))),
            rt: rt.handle().clone(),
        };
        act(
            &mut app,
            &mut core,
            Action::Vn(VnAction::FromFile(17, FileUse::Game)),
        );
        let asked = std::mem::take(&mut *sent.lock().unwrap());
        let [(name, ask)] = &asked[..] else {
            panic!("{asked:?}")
        };
        assert_eq!(name, "pick");
        assert_eq!(ask["folder"], json!(folder.join(".import")));
        assert_eq!(
            (ask["then"].as_str(), ask["what"].as_str()),
            (Some("vn_picked"), Some("game"))
        );
        assert!(ask["extensions"].as_array().unwrap().contains(&json!("7z")));
        // The picker copied one in: it's being set up.
        std::fs::create_dir_all(folder.join(".import")).unwrap();
        std::fs::write(folder.join(".import/lamp.zip"), b"PK\x03\x04").unwrap();
        command(
            &mut app,
            &mut core,
            serde_json::from_value(
                json!({"do": "vn_picked", "id": 17, "what": "game", "added": 1}),
            )
            .unwrap(),
        );
        assert!(app.vn.downloads.contains_key(&17));
        // Its game downloading: on the Downloads page (its store, its
        // progress, Cancel), and counted.
        assert!(app.vn.downloads.contains_key(&17));
        app.page = Page::Downloads;
        let page = view(&app, &mut core.handles)["page"].to_string();
        assert!(
            page.contains("Lamp Street")
                && page.contains("\"source\":\"a file\"")
                && page.contains("Cancel"),
            "{page}"
        );
        assert_eq!(app.download_summary().0, 1);
        // A store's own sign-in page: the phone's is asked (its page);
        // the session it sends back is kept.
        act(
            &mut app,
            &mut core,
            Action::Vn(VnAction::ShopSignIn(crate::vn::shop::Shop::Dlsite)),
        );
        let asked = std::mem::take(&mut *sent.lock().unwrap());
        let [(name, ask)] = &asked[..] else {
            panic!("{asked:?}")
        };
        assert_eq!(name, "web_sign_in");
        assert_eq!(ask["store"], "dlsite");
        assert_eq!(ask["page"]["start"], "https://play.dlsite.com/login/");
        assert!(ask["page"]["cookieUrls"].as_array().unwrap().len() >= 2);
        command(
            &mut app,
            &mut core,
            serde_json::from_value(json!({"do": "web_signed_in", "store": "dlsite",
                "session": {"https://play.dlsite.com/": "play_session=p; __cf_bm=x"}}))
            .unwrap(),
        );
        assert_eq!(
            app.vn.accounts.shops[&crate::vn::shop::Shop::Dlsite]
                .header_for("https://play.dlsite.com/api")
                .as_deref(),
            Some("play_session=p; __cf_bm=x")
        );
        // (Not one it takes: said.)
        command(
            &mut app,
            &mut core,
            serde_json::from_value(
                json!({"do": "vn_picked", "id": 17, "what": "patch", "added": 0, "other": ["notes.txt"]}),
            )
            .unwrap(),
        );
        assert_eq!(
            app.status.as_ref().map(|s| s.text.clone()),
            Some("notes.txt isn't a zip, 7z, RAR or installer".into())
        );
    }

    /// Your lists on the phone: a change that hasn't got to MyAnimeList says
    /// so on the title's page, in the library and in More › Lists, where it's
    /// sent again; titles the two lists disagree on are put right; and a
    /// title comes off them.
    #[test]
    fn list_changes_are_said_retried_and_removed() {
        use crate::tracking::pretend;
        use crate::tracking::{Change, Status};
        let dir = tempfile::tempdir().unwrap();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let sites = pretend::Shared::new(std::sync::Mutex::new(pretend::Sites {
            titles: vec![(1, 11, "Lamp Street", 12), (2, 22, "Night Tide", 24)],
            anilist: [
                (1, ("CURRENT".into(), 10, 8.0)),
                (2, ("COMPLETED".into(), 24, 0.0)),
            ]
            .into(),
            mal: [
                (11, ("watching".into(), 10, 8)),
                (22, ("watching".into(), 23, 0)),
            ]
            .into(),
            mal_down: Some(503),
            ..Default::default()
        }));
        let server = rt.block_on(pretend::serve(sites.clone()));
        let _offline = pretend::offline(&server);
        let mut app = App::create(
            rt.handle().clone(),
            dir.path().join("state"),
            crate::app::Waker::new(|| {}, |_| {}),
        );
        (app.tracking.config, app.tracking.endpoints) = pretend::signed_in(&server);
        app.settings.library_dir = dir.path().join("Anime");
        let root = app.library_dir();
        for (id, title, episodes) in [(1, "Lamp Street", 12), (2, "Night Tide", 24)] {
            let new = crate::library::NewSeries {
                anilist_id: id,
                english: Some(title.into()),
                episodes: Some(episodes),
                ..Default::default()
            };
            app.library.add(&new, &root);
        }
        let mut core = Core {
            handles: Handles::default(),
            emit: Arc::new(|_, _| {}),
            rt: rt.handle().clone(),
        };
        let until = |app: &mut App, what: &str, done: &dyn Fn(&App) -> bool| {
            let start = std::time::Instant::now();
            while !done(app) {
                assert!(start.elapsed().as_secs() < 20, "waiting for {what}");
                // (Sent again without the wait.)
                app.tracking
                    .queue
                    .jobs
                    .iter_mut()
                    .for_each(|j| j.again_at = None);
                app.tracking.hold.clear();
                app.duties();
                std::thread::sleep(std::time::Duration::from_millis(4));
            }
        };
        let press = |app: &mut App, core: &mut Core, button: &Value| {
            let id = button["id"].clone();
            assert!(
                id.is_string() || id.is_number(),
                "can't be pressed: {button}"
            );
            command(
                app,
                core,
                serde_json::from_value(json!({"do": "press", "id": id})).unwrap(),
            );
        };
        let all_text = |v: &Value| v.to_string();
        until(&mut app, "the lists", &|a| a.tracking.lists.len() == 2);

        // The library says nothing while all's well.
        app.page = Page::Home;
        let v = view(&app, &mut core.handles);
        assert_eq!(v["page"]["trouble"], Value::Null);

        app.change_list_entry(1, Change::Status(Status::Completed));
        until(&mut app, "being told", &|a| {
            a.tracking.queue.jobs.iter().any(|j| j.told)
        });
        let v = view(&app, &mut core.handles);
        let trouble = v["page"]["trouble"].clone();
        assert_eq!(
            trouble["text"],
            "Lamp Street isn't up to date on MyAnimeList. MyAnimeList is having trouble (HTTP 503)"
        );
        app.open_series(1);
        let v = view(&app, &mut core.handles);
        let lists = v["page"]["lists"].clone();
        assert_eq!(lists["says"][0]["missing"], false);
        assert_eq!(lists["says"][1]["missing"], true);
        assert_eq!(lists["fixes"][0]["label"], "Try again");
        assert_eq!(lists["remove"]["label"], "Remove from my lists");

        // More › Lists has it too, and the one that was lost before.
        app.page = Page::Settings;
        let v = view(&app, &mut core.handles);
        if let Some(d) = std::env::var_os("LIVE_TEST_DIR") {
            let file = std::path::Path::new(&d).join("lists-page.json");
            std::fs::write(file, v.to_string()).unwrap();
        }
        let more = all_text(&v["page"]);
        for said in [
            "Changes not saved yet",
            "1 title to check on your lists",
            "Night Tide",
            "Update MyAnimeList",
        ] {
            assert!(more.contains(said), "{said}: {more}");
        }

        // The site's back: sent again.
        sites.lock().unwrap().mal_down = None;
        app.open_series(1);
        let v = view(&app, &mut core.handles);
        press(&mut app, &mut core, &v["page"]["lists"]["fixes"][0]);
        until(&mut app, "it to be saved", &|a| {
            a.tracking.queue.jobs.is_empty()
        });
        assert_eq!(sites.lock().unwrap().mal[&11].0, "completed");

        // The other, from its page.
        app.open_series(2);
        let v = view(&app, &mut core.handles);
        let lists = v["page"]["lists"].clone();
        assert_eq!(lists["warning"], "Your lists don't match");
        assert_eq!(lists["fixes"][0]["label"], "Update MyAnimeList");
        press(&mut app, &mut core, &lists["fixes"][0]);
        until(&mut app, "it to be saved", &|a| {
            a.tracking.queue.jobs.is_empty()
        });
        assert_eq!(sites.lock().unwrap().mal[&22], ("completed".into(), 24, 0));

        // Off the lists, asked first.
        let v = view(&app, &mut core.handles);
        press(&mut app, &mut core, &v["page"]["lists"]["remove"]);
        let v = view(&app, &mut core.handles);
        let asked = all_text(&v["dialog"]);
        assert!(asked.contains("Remove Night Tide from your lists?"), "{v}");
        let buttons = v["dialog"]["buttons"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let yes = (buttons.iter())
            .find(|b| b["label"] == "Remove")
            .unwrap_or_else(|| panic!("{}", v["dialog"]));
        press(&mut app, &mut core, yes);
        until(&mut app, "it to be off", &|a| {
            a.tracking.queue.jobs.is_empty()
        });
        assert!(!sites.lock().unwrap().mal.contains_key(&22));
        assert!(!sites.lock().unwrap().anilist.contains_key(&2));
        let v = view(&app, &mut core.handles);
        let lists = &v["page"]["lists"];
        assert_eq!(
            lists["note"],
            "Kept off your lists. Watching it won't add it."
        );
        assert_eq!(lists["remove"]["label"], "Allow on my lists");
    }

    /// Discover's scores on the phone (and visual novels' ratings): each
    /// picked, the other's choices those that go with it, both let go.
    #[test]
    fn discovers_scores_on_the_phone() {
        use crate::browse::Scores;
        let dir = tempfile::tempdir().unwrap();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let mut app = App::create(
            rt.handle().clone(),
            dir.path().join("state"),
            crate::app::Waker::new(|| {}, |_| {}),
        );
        let mut core = Core {
            handles: Handles::default(),
            emit: Arc::new(|_, _| {}),
            rt: rt.handle().clone(),
        };
        app.page = Page::Discover;
        for kind in [
            crate::media::MediaKind::Anime,
            crate::media::MediaKind::Manga,
            crate::media::MediaKind::VisualNovel,
        ] {
            let vns = kind == crate::media::MediaKind::VisualNovel;
            app.settings.kind = kind;
            app.discover.set_kind(kind);
            let at = |v: &Value| {
                if vns {
                    (
                        v["page"]["vn"]["ratings"].clone(),
                        v["page"]["vn"]["clear"].clone(),
                    )
                } else {
                    (v["page"]["scores"].clone(), v["page"]["clear"].clone())
                }
            };
            let now = |app: &App| {
                if vns {
                    app.vn.ask.ratings
                } else {
                    app.discover.filter.scores
                }
            };
            let labels = |menu: &Value| -> Vec<String> {
                (menu.as_array().unwrap().iter())
                    .map(|o| o["label"].as_str().unwrap().to_owned())
                    .collect()
            };
            let press = |app: &mut App, core: &mut Core, id: &Value| {
                let c = serde_json::from_value(json!({"do": "press", "id": id})).unwrap();
                command(app, core, c);
            };
            for (menu, label) in [("max", "80%"), ("min", "65%")] {
                let (scores, _) = at(&view(&app, &mut core.handles));
                let i = labels(&scores[menu]).iter().position(|l| l == label);
                press(&mut app, &mut core, &scores[menu][i.unwrap()]["id"]);
            }
            let both = Scores {
                min: Some(65),
                max: Some(80),
            };
            assert_eq!(now(&app), both, "{kind:?}");
            let (scores, clear) = at(&view(&app, &mut core.handles));
            assert_eq!(scores["picked"], 2);
            assert_eq!(labels(&scores["min"])[..3], ["Any", "80%", "75%"]);
            assert_eq!(labels(&scores["max"]).last().unwrap(), "65%");
            let on = |menu: &Value| -> Vec<String> {
                (menu.as_array().unwrap().iter())
                    .filter(|o| o["on"] == true)
                    .map(|o| o["label"].as_str().unwrap().to_owned())
                    .collect()
            };
            assert_eq!(
                (on(&scores["min"]), on(&scores["max"])),
                (vec!["65%".into()], vec!["80%".into()])
            );
            press(&mut app, &mut core, &clear);
            assert_eq!(now(&app), Scores::default());
        }
    }

    /// A game whose copy protection doesn't run under Wine (as the phone's
    /// runtime is), on its page on the phone: no Play, why said, its files
    /// to be deleted.
    #[cfg(not(windows))]
    #[test]
    fn a_protected_game_on_the_phone() {
        use crate::vn::library::Installed;
        use crate::vn::vndb::Vn;
        let dir = tempfile::tempdir().unwrap();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let mut app = App::create(
            rt.handle().clone(),
            dir.path().join("state"),
            crate::app::Waker::new(|| {}, |_| {}),
        );
        app.settings.kind = crate::media::MediaKind::VisualNovel;
        let vn = Vn {
            id: 17,
            title: "Lamp Street".into(),
            ..Default::default()
        };
        app.vn.known.insert(17, vn.clone());
        let e = app
            .vn
            .library
            .add(&vn, vec![], &dir.path().join("Visual novels"));
        e.installed = Some(Installed {
            store: Some("ryuugames:lamp-street".into()),
            os: "windows".into(),
            dir: e.folder.join("Game"),
            exe: "LAMPsetup.exe".into(),
            installer: true,
            protection: "SoftDenchi".into(),
            bytes: 7 << 30,
            ..Default::default()
        });
        app.page = Page::Vn(crate::app::vn_ui::VnPage {
            vn: vn.clone(),
            origin: Origin::Library,
        });
        let mut handles = Handles::default();
        let v = view(&app, &mut handles);
        let first = &v["page"]["game"][0];
        let text = first["text"].as_str().unwrap();
        assert!(
            text.starts_with(
                "From Ryuugames · 7.0 GiB · can't be played here: this game uses \
                 SoftDenchi"
            ) && text.ends_with("Delete the files to download a different version."),
            "{text}"
        );
        let buttons = first["buttons"].to_string();
        assert!(
            !buttons.contains("Play") && !buttons.contains("installer"),
            "{buttons}"
        );
        assert!(buttons.contains("Delete files"), "{buttons}");
    }

    /// Visual novels on the phone: Discover, the library and a page are
    /// drawn (as nhentai's Discover is: sorts, languages, words), and Play
    /// hands the game to the phone's own runtime.
    #[test]
    fn visual_novels_on_the_phone() {
        use crate::app::discover_ui::{Loaded, Paged};
        use crate::app::vn_ui::{Launch, VnAction};
        use crate::vn::vndb::Vn;
        let dir = tempfile::tempdir().unwrap();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let mut app = App::create(
            rt.handle().clone(),
            dir.path().join("state"),
            crate::app::Waker::new(|| {}, |_| {}),
        );
        app.settings.kind = crate::media::MediaKind::VisualNovel;
        let vn = Vn {
            id: 17,
            title: "Lamp Street".into(),
            released: Some("2012-03-01".into()),
            length_minutes: Some(1800),
            ..Default::default()
        };
        let ask = app.vn_ask();
        app.vn.cache.insert(
            ask,
            (
                Loaded::Ready(Paged::first(vec![vn.clone()], false)),
                std::time::Instant::now(),
            ),
        );
        app.page = Page::Discover;
        let mut handles = Handles::default();
        let v = view(&app, &mut handles);
        assert_eq!(v["page"]["nh"], true);
        assert_eq!(v["page"]["list"][0]["title"], "Lamp Street");
        // (Its narrowing: as anime's, tags and all.)
        let narrowing = v["page"]["vn"].to_string();
        assert!(
            narrowing.contains("Romance")
                && narrowing.contains("Very long (> 50 h)")
                && narrowing.contains("From any year"),
            "{narrowing}"
        );
        assert_eq!(v["kind"]["key"], "vn");
        assert_eq!(v["kind"]["choices"].as_array().unwrap().len(), 4);

        // Steam in Lists: one sign-in, Steam's account itself (Steam's
        // page's, the computer's, isn't offered); one from before shown, to
        // sign out of, with the account's offered.
        app.page = Page::Settings;
        let lists = view(&app, &mut handles).to_string();
        assert!(lists.contains("Sign in to Steam"), "{lists}");
        assert!(!lists.contains("Sign in with Steam"), "{lists}");
        assert!(!lists.contains("Steam on this phone"), "{lists}");
        // (JAST: its own sign-in, email and password.)
        assert!(
            lists.contains("Your JAST store account") && lists.contains("\"Password\""),
            "{lists}"
        );
        app.vn.accounts.steam = Some(crate::app::vn_ui::SteamAccount {
            id: 7,
            name: "reader".into(),
            key: None,
            session: None,
        });
        let lists = view(&app, &mut handles).to_string();
        assert!(
            lists.contains("Signed in as reader · 0 games (from your profile)")
                && lists.contains("Sign in to Steam"),
            "{lists}"
        );
        app.vn.accounts.steam = None;

        app.vn
            .library
            .add(&vn, vec![], &dir.path().join("Visual novels"));
        app.page = Page::Home;
        let v = view(&app, &mut handles);
        assert_eq!(v["page"]["kind"], "vn_library");
        assert_eq!(v["page"]["list"][0]["facts"], "2012 · 30 h");

        app.perform(Action::Vn(VnAction::OpenSaved(17)));
        let v = view(&app, &mut handles);
        assert_eq!(v["page"]["kind"], "vn");
        assert_eq!(v["page"]["library"]["in"], true);

        // The runtime's asked to start it.
        let sent: Arc<Mutex<Vec<(String, Value)>>> = Arc::default();
        let into = sent.clone();
        let mut core = Core {
            handles: Handles::default(),
            emit: Arc::new(move |name, v| into.lock().unwrap().push((name.to_owned(), v))),
            rt: rt.handle().clone(),
        };
        let lamp = Launch {
            title: "Lamp Street".into(),
            dir: dir.path().join("game"),
            exe: "Lamp.exe".into(),
            args: String::new(),
            working_dir: Default::default(),
            prefix: dir.path().join("wine-prefixes/1207"),
            locale: crate::vn::windows_locale::phone(&Default::default(), Some("ja")),
            proton: "proton-9.0".into(),
            driver: "system".into(),
            dxvk: String::new(),
            resolution: "1080".into(),
            fullscreen: false,
            steam_app: 0,
            sync_only: false,
            installing: false,
        };
        app.vn.launch = Some(lamp.clone());
        act(&mut app, &mut core, Action::Vn(VnAction::Play(17)));
        let got = sent.lock().unwrap().clone();
        let [(name, game)] = &got[..] else {
            panic!("{got:?}")
        };
        assert_eq!(name, "run_game");
        assert_eq!(game["exe"], "Lamp.exe");
        assert!(game["prefix"].as_str().unwrap().ends_with("1207"));
        // (A Japanese game: in English, unless picked otherwise.)
        assert_eq!(game["locale"], "en_US.UTF-8");
        // (What runs it: as picked; empty, automatic.)
        assert_eq!(game["proton"], "proton-9.0");
        assert_eq!(game["driver"], "system");
        assert_eq!(game["dxvk"], "");
        assert_eq!(game["resolution"], "1080");
        assert_eq!(game["fullscreen"], false);
        assert_eq!(game["sync_only"], false);

        // A Steam game's saves synced, not played: the same launch, said so.
        sent.lock().unwrap().clear();
        app.vn.launch = Some(Launch {
            steam_app: 4242,
            ..lamp.clone()
        });
        act(&mut app, &mut core, Action::Vn(VnAction::SteamSync(17)));
        let synced = sent.lock().unwrap().clone();
        let [(name, game)] = &synced[..] else {
            panic!("{synced:?}")
        };
        assert_eq!(name, "run_game");
        assert_eq!(game["steam_app"], 4242);
        assert_eq!(game["sync_only"], true);
        // (Not a Steam game: nothing started.)
        sent.lock().unwrap().clear();
        app.vn.launch = Some(Launch {
            steam_app: 0,
            ..lamp
        });
        act(&mut app, &mut core, Action::Vn(VnAction::SteamSync(17)));
        assert!(sent.lock().unwrap().is_empty());

        // A GOG game: what its page says of its saves.
        app.vn.accounts.gog = Some(crate::app::vn_ui::GogAccount {
            name: "Reader".into(),
            ..Default::default()
        });
        if let Some(e) = app.vn.library.find_mut(17) {
            e.installed = Some(crate::vn::library::Installed {
                gog: 1207,
                os: "windows".into(),
                dir: dir.path().join("Visual novels/Lamp Street/Game"),
                exe: "Lamp.exe".into(),
                ..Default::default()
            });
        }
        let saves_text = |app: &App, handles: &mut Handles| {
            let v = view(app, handles);
            let game = v["page"]["game"].as_array().unwrap().clone();
            let item = game
                .iter()
                .find(|g| g["text"].as_str().unwrap_or_default().contains("ave"))
                .cloned();
            item.map(|i| {
                (
                    i["text"].as_str().unwrap().to_owned(),
                    i["buttons"].as_array().map_or(0, Vec::len),
                )
            })
        };
        assert_eq!(
            saves_text(&app, &mut handles),
            Some((
                "Saves will sync with GOG if it supports this game".into(),
                0
            ))
        );
        let mut state = crate::vn::saves::State {
            asked: 1,
            gog: Some(vec![("saves".into(), "<?SAVED_GAMES?>/Lamp".into())]),
            ..Default::default()
        };
        app.vn.saves.insert(
            17,
            crate::app::vn_saves::SaveSync {
                state: state.clone(),
                busy: false,
            },
        );
        assert_eq!(
            saves_text(&app, &mut handles),
            Some(("Saves synced with GOG".into(), 0))
        );
        // GOG doesn't sync it: Ichioshi can.
        state.gog = None;
        app.vn
            .saves
            .insert(17, crate::app::vn_saves::SaveSync { state, busy: false });
        let (text, buttons) = saves_text(&app, &mut handles).unwrap();
        assert!(text.starts_with("GOG doesn't sync"), "{text}");
        assert_eq!(buttons, 1);
        app.vn
            .library
            .find_mut(17)
            .unwrap()
            .installed
            .as_mut()
            .unwrap()
            .sync_anyway = true;
        let (text, _) = saves_text(&app, &mut handles).unwrap();
        assert_eq!(text, "Saves synced with GOG by Ichioshi");
        // Syncing turned off.
        app.vn.accounts.gog.as_mut().unwrap().no_save_sync = true;
        assert!(
            saves_text(&app, &mut handles)
                .unwrap()
                .0
                .contains("syncing is off")
        );

        // How the runtime runs it: picked on its page (Proton), and in
        // Settings for all games (DXVK), as the phone presses them.
        let select_on = |v: &Value, label: &str| -> Value {
            fn find(v: &Value, label: &str) -> Option<Value> {
                match v {
                    Value::Object(m)
                        if m.get("t") == Some(&json!("select"))
                            && m.get("label") == Some(&json!(label)) =>
                    {
                        Some(v.clone())
                    }
                    Value::Object(m) => m.values().find_map(|x| find(x, label)),
                    Value::Array(a) => a.iter().find_map(|x| find(x, label)),
                    _ => None,
                }
            }
            find(v, label).unwrap_or_else(|| panic!("no {label} in {v}"))
        };
        let pick = |app: &mut App,
                    core: &mut Core,
                    handles: &mut Handles,
                    page: Page,
                    label: &str,
                    option: &str| {
            app.page = page;
            let v = view(app, handles);
            let s = select_on(&v["page"], label);
            let o = (s["options"].as_array().unwrap().iter())
                .find(|o| o["label"] == option)
                .unwrap_or_else(|| panic!("no {option} in {s}"))
                .clone();
            core.handles = std::mem::take(handles);
            command(
                app,
                core,
                serde_json::from_value(json!({"do": "press", "id": o["id"]})).unwrap(),
            );
            *handles = std::mem::take(&mut core.handles);
            s
        };
        let game_page = || {
            Page::Vn(crate::app::vn_ui::VnPage {
                vn: vn.clone(),
                origin: Origin::Library,
            })
        };
        let first = pick(
            &mut app,
            &mut core,
            &mut handles,
            game_page(),
            "Proton",
            "Proton 9.0",
        );
        assert_eq!(
            first["options"][0]["label"],
            "Default (automatic: Proton 11.0-3)"
        );
        assert_eq!(
            app.vn.library.find(17).unwrap().phone.proton.as_deref(),
            Some("proton-9.0")
        );
        let first = pick(
            &mut app,
            &mut core,
            &mut handles,
            Page::Settings,
            "DXVK (Direct3D)",
            "DXVK 2.7.1",
        );
        assert_eq!(
            first["options"][0]["label"],
            "Automatic (based on the phone's GPU)"
        );
        assert_eq!(app.vn.settings.phone.dxvk.as_deref(), Some("2.7.1"));
        // Windows' locale: its system locale the visual novel's own.
        let first = pick(
            &mut app,
            &mut core,
            &mut handles,
            game_page(),
            "System locale (text encoding, region)",
            "Same as the visual novel",
        );
        assert_eq!(first["options"][0]["label"], "Default (automatic: English)");
        assert_eq!(
            app.vn.library.find(17).unwrap().locale.system.as_deref(),
            Some("vn")
        );
        app.page = game_page();
        let v = view(&app, &mut handles);
        let dxvk = select_on(&v["page"], "DXVK (Direct3D)");
        assert_eq!(dxvk["options"][0]["label"], "Default (DXVK 2.7.1)");
        assert_eq!(dxvk["options"][0]["on"], true);
        // (Kept.)
        let saved: serde_json::Value = serde_json::from_slice(
            &std::fs::read(dir.path().join("state/vn-settings.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(saved["phone"]["dxvk"], "2.7.1");

        // Its DLC (one yours, in the game; one not) and patches.
        app.vn.dlcs.insert(
            1207,
            (
                Loaded::Ready(vec![
                    crate::vn::gog::Dlc {
                        id: 1300,
                        title: "Lamp Street Extra".into(),
                        slug: "lamp_street_extra".into(),
                    },
                    crate::vn::gog::Dlc {
                        id: 1400,
                        title: "Lamp Street Other".into(),
                        slug: "lamp_street_other".into(),
                    },
                ]),
                std::time::Instant::now(),
            ),
        );
        app.vn.gog_owned_ids = [1207, 1300].into();
        if let Some(g) = app
            .vn
            .library
            .find_mut(17)
            .and_then(|e| e.installed.as_mut())
        {
            g.dlc = vec![1300];
        }
        if let Some(e) = app.vn.library.find_mut(17) {
            e.releases.push(crate::vn::vndb::Release {
                id: 9,
                title: "Lamp Street Fixes".into(),
                patch: true,
                languages: vec!["en".into()],
                links: vec![(
                    "Official website".into(),
                    "https://fixes.example/lamp".into(),
                )],
                ..Default::default()
            });
        }
        // (A store it's sold at.)
        if let Some(e) = app.vn.library.find_mut(17) {
            e.releases.push(crate::vn::vndb::Release {
                id: 11,
                title: "Lamp Street".into(),
                official: true,
                platforms: vec!["win".into()],
                languages: vec!["en".into()],
                links: vec![("MangaGamer".into(), "https://store.example/mg/lamp".into())],
                ..Default::default()
            });
        }
        app.page = game_page();
        let v = view(&app, &mut handles);
        let text = v["page"].to_string();
        assert!(text.contains("Lamp Street Other · not owned"), "{text}");
        let stores = v["page"]["stores"].to_string();
        assert!(stores.contains("MangaGamer ↗ · English"), "{stores}");
        // (Its price there, on sale.)
        app.vn.prices.insert(
            "https://store.example/mg/lamp".into(),
            (
                Loaded::Ready(Some(crate::vn::prices::Price::of(
                    449,
                    Some(1499),
                    Some(70.0),
                ))),
                std::time::Instant::now(),
            ),
        );
        let stores = view(&app, &mut handles)["page"]["stores"].to_string();
        assert!(
            stores.contains(r#""price":{"now":"$4.49","off":"-70%","was":"$14.99"}"#),
            "{stores}"
        );
        // Its patch at JAST (found by its name), to put in the game.
        app.vn.accounts.jast = Some(crate::app::vn_ui::JastAccount::default());
        app.vn.jast_owned = vec![crate::vn::jast::Product {
            code: "lamp001_patch".into(),
            name: "Lamp Street 18+ Patch".into(),
            game_id: 80,
            translations: vec![("en_US".into(), 12)],
        }];
        app.vn.jast_vns = [("lamp001_patch".to_owned(), 17)].into();
        app.vn.jast_files.insert(
            "lamp001_patch".into(),
            (
                Loaded::Ready(vec![crate::vn::jast::File {
                    kind: crate::vn::jast::Kind::Patch,
                    game_id: 80,
                    link_id: 601,
                    label: "18+ Patch".into(),
                    platforms: vec!["windows".into()],
                    version: String::new(),
                }]),
                std::time::Instant::now(),
            ),
        );
        let jast = view(&app, &mut handles)["page"]["shops"].to_string();
        assert!(
            jast.contains("From JAST")
                && jast.contains("Lamp Street 18+ Patch ↗")
                && jast.contains("18+ Patch · Windows (patch)")
                && jast.contains("Add to the game"),
            "{jast}"
        );
        app.vn.accounts.jast = None;
        app.vn.jast_owned.clear();
        assert!(
            v["page"]["patches"]
                .to_string()
                .contains("Lamp Street Fixes")
        );
        // An 18+ one, with 18+ off: left out, and said; with it on, listed.
        if let Some(e) = app.vn.library.find_mut(17) {
            e.releases.push(crate::vn::vndb::Release {
                id: 10,
                title: "Lamp Street Restoration".into(),
                patch: true,
                minage: Some(18),
                ..Default::default()
            });
        }
        app.settings.adult = false;
        let patches = view(&app, &mut handles)["page"]["patches"].to_string();
        assert!(!patches.contains("Restoration"), "{patches}");
        assert!(
            patches.contains("1 patch is 18+. Turn on Show 18+ (More › Library) to see it."),
            "{patches}"
        );
        app.settings.adult = true;
        let patches = view(&app, &mut handles)["page"]["patches"].to_string();
        assert!(
            patches.contains("Restoration") && !patches.contains("is 18+"),
            "{patches}"
        );
        app.settings.adult = false;
        let v = view(&app, &mut handles);
        fn check_of(v: &Value, label: &str) -> Option<Value> {
            match v {
                Value::Object(m)
                    if m.get("t") == Some(&json!("check"))
                        && m.get("label") == Some(&json!(label)) =>
                {
                    Some(v.clone())
                }
                Value::Object(m) => m.values().find_map(|x| check_of(x, label)),
                Value::Array(a) => a.iter().find_map(|x| check_of(x, label)),
                _ => None,
            }
        }
        let extra =
            check_of(&v["page"], "Lamp Street Extra (in the game)").expect("its DLC's switch");
        assert_eq!(extra["on"], true);
        core.handles = std::mem::take(&mut handles);
        command(
            &mut app,
            &mut core,
            serde_json::from_value(json!({"do": "press", "id": extra["id"]})).unwrap(),
        );
        assert_eq!(app.vn.library.find(17).unwrap().dlc_off, [1300]);

        // The game's screen closed: the game it was isn't playing any more.
        let closed: Command = serde_json::from_value(json!({"do": "game_closed"})).unwrap();
        assert!(matches!(closed, Command::GameClosed { played: 0, .. }));
        app.vn.playing = Some(17);
        app.vn_game_closed(0, "");
        assert_eq!(app.vn.playing, None);
    }

    /// A Japanese novel's episodes from Kakuyomu on the phone: its page says
    /// where they are and that they're in Japanese (you reading English);
    /// one tapped is read in the phone's novel reader.
    #[test]
    fn a_japanese_novels_episodes_on_the_phone() {
        use crate::mock_http::{Resp, mock};
        let _net = crate::mock_http::mocked();
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                *crate::manga::webnovel::BASE.lock().unwrap() = None;
                *crate::manga::kakuyomu::BASE.lock().unwrap() = None;
                *crate::seadex::ANILIST_BASE.lock().unwrap() = None;
                *crate::nyaa::SEARCH_BASE.lock().unwrap() = None;
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let data = |store: Value| {
            format!(
                r#"<script id="__NEXT_DATA__" type="application/json">{}</script>"#,
                json!({"props": {"pageProps": {"__APOLLO_STATE__": store}}})
            )
        };
        let server = rt.block_on(mock(move |req| {
            let path = req.target.split('?').next().unwrap();
            match path {
                "/" | "/graphql" => {
                    let body: Value = serde_json::from_slice(&req.body).unwrap_or_default();
                    let q = body["query"].as_str().unwrap_or_default();
                    if q.contains("Media(id: $id)") {
                        return crate::mock_http::reply(
                            200,
                            json!({"data": {"Media": {"id": 40006, "type": "MANGA",
                                "format": "NOVEL", "countryOfOrigin": "JP",
                                "title": {"english": "Night Tide", "native": "夜の潮"}}}}),
                        );
                    }
                    crate::mock_http::reply(200, json!({"data": {}}))
                }
                "/ajax/searchLive" => Resp::html(200, r#"{"data":[]}"#),
                "/search" => Resp::html(
                    200,
                    &data(json!({
                        "ROOT_QUERY": {"searchWorks({})": {"nodes": [{"__ref": "Work:500"}]}},
                        "Work:500": {"id": "500", "title": "夜の潮（web版）",
                            "hasPublication": true, "fanFictionSource": null},
                    })),
                ),
                "/works/500" => Resp::html(
                    200,
                    &data(json!({
                        "Work:500": {"id": "500",
                            "tableOfContentsV2": [{"__ref": "TableOfContentsChapter:1"}]},
                        "TableOfContentsChapter:1": {"episodeUnions": [{"__ref": "Episode:501"}]},
                        "Episode:501": {"id": "501", "title": "第1話　満ち潮"},
                    })),
                ),
                "/works/500/episodes/501" => Resp::html(
                    200,
                    r#"<div class="widget-episodeBody js-episode-body"><p id="p1">　潮が<ruby><rb>満</rb><rp>（</rp><rt>み</rt><rp>）</rp></ruby>ちた。</p></div>"#,
                ),
                _ => Resp::html(404, "not here"),
            }
        }));
        *crate::manga::webnovel::BASE.lock().unwrap() = Some(server.clone());
        *crate::manga::kakuyomu::BASE.lock().unwrap() = Some(server.clone());
        *crate::seadex::ANILIST_BASE.lock().unwrap() = Some(server.clone());
        *crate::nyaa::SEARCH_BASE.lock().unwrap() = Some(format!("{server}/nyaa"));
        let _reset = Reset;
        let mut app = App::create(
            rt.handle().clone(),
            dir.path().join("state"),
            crate::app::Waker::new(|| {}, |_| {}),
        );
        app.settings.manga_dir = dir.path().join("Manga");
        app.settings.prefs.subtitles = Some("eng".into());
        let media = crate::browse::Media {
            id: 40006,
            english: Some("Night Tide".into()),
            format: Some("NOVEL".into()),
            kind: crate::media::MediaKind::Novel,
            country: Some("JP".into()),
            ..Default::default()
        };
        let root = app.book_root(crate::media::MediaKind::Novel);
        app.manga.library.add(&media, &root);
        let mut core = Core {
            handles: Handles::default(),
            emit: Arc::new(|_, _| {}),
            rt: rt.handle().clone(),
        };
        act(
            &mut app,
            &mut core,
            Action::Manga(MangaAction::OpenSaved(40006)),
        );
        let settle = |app: &mut App, what: &str, done: &dyn Fn(&App) -> bool| {
            for _ in 0..400 {
                app.duties();
                if done(app) {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            panic!("never: {what}");
        };
        settle(&mut app, "its episodes listed", &|a| {
            a.reader.online_list(40006).is_some_and(|l| !l.is_empty())
        });
        let v = view(&app, &mut core.handles);
        let chapters = &v["page"]["chapters"];
        assert_eq!(
            chapters["note"]
                .as_str()
                .map(|n| n.split(" · ").next().unwrap()),
            Some("1 chapter on Kakuyomu (in Japanese)"),
            "{chapters}"
        );
        let row = &chapters["list"][0];
        assert_eq!(row["label"], "Chapter 1 · 第1話　満ち潮");
        assert_eq!(row["by"], "Kakuyomu");

        // Tapped: got, and read in the phone's reader (the reading left out).
        let open = row["open"].as_str().unwrap().to_owned();
        command(&mut app, &mut core, Command::Press { id: open });
        settle(&mut app, "episode 1 open", &|a| a.reader.novel.is_some());
        let v = view(&app, &mut core.handles);
        assert_eq!(v["novel"]["title"], "Night Tide · Chapter 1: 第1話　満ち潮");
        let text = v["novel"]["blocks"].to_string();
        assert!(text.contains("潮が満ちた。"), "{text}");
    }

    /// The calendar on the phone: the library's (its switch on the
    /// library's page, under the Library tab, Back back to the library),
    /// each thing marked seen, out and not seen, or still to come; novels
    /// have none.
    #[test]
    fn the_calendar_is_the_librarys() {
        use crate::app::discover_ui::Loaded;
        use crate::browse::{Airing, Media};
        use crate::tracking::{Entry, Status};
        use chrono::Days;
        let dir = tempfile::tempdir().unwrap();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let mut app = App::create(
            rt.handle().clone(),
            dir.path().join("state"),
            crate::app::Waker::new(|| {}, |_| {}),
        );
        let mut core = Core {
            handles: Handles::default(),
            emit: Arc::new(|_, _| {}),
            rt: rt.handle().clone(),
        };
        let press = |app: &mut App, core: &mut Core, id: &Value| {
            let c = serde_json::from_value(json!({"do": "press", "id": id})).unwrap();
            command(app, core, c);
        };
        // On your list at episode 2: the 2nd seen, the 3rd not yet.
        app.tracking
            .pretend_lists(std::collections::HashMap::from([(
                5,
                Entry {
                    status: Status::Watching,
                    score: 0.0,
                    progress: 2,
                    ..Default::default()
                },
            )]));
        let last = app.calendar.week - Days::new(7);
        let at = |n: u64| crate::app::calendar_ui::midnight(last + Days::new(n)) + 12 * 3600;
        let show = Media {
            id: 5,
            english: Some("Lamp Street".into()),
            ..Default::default()
        };
        app.calendar.weeks.insert(
            last,
            (
                Loaded::Ready(vec![
                    Airing {
                        at: at(1),
                        episode: 2,
                        media: show.clone(),
                    },
                    Airing {
                        at: at(1) + 60,
                        episode: 3,
                        media: show,
                    },
                ]),
                std::time::Instant::now(),
            ),
        );

        app.page = Page::Home;
        let v = view(&app, &mut core.handles);
        assert_eq!(v["page"]["kind"], "library");
        let to = v["page"]["to_calendar"].clone();
        assert!(to.is_string(), "{to}");
        press(&mut app, &mut core, &to);
        assert!(matches!(app.page, Page::Calendar));
        let v = view(&app, &mut core.handles);
        assert_eq!(
            (&v["page"]["kind"], &v["tab"]),
            (&json!("calendar"), &json!("library"))
        );
        press(&mut app, &mut core, &v["page"]["previous"]);
        let v = view(&app, &mut core.handles);
        let page = &v["page"];
        let day = &page["days"][1];
        let marks: Vec<(&Value, &Value)> = (day["items"].as_array().unwrap().iter())
            .map(|i| (&i["mark"], &i["badge"]))
            .collect();
        assert_eq!(
            marks,
            [
                (&json!("seen"), &json!("✓ Watched")),
                (&json!("new"), &json!("Not watched"))
            ],
            "{page}"
        );
        assert_eq!(page["legend"].as_array().unwrap().len(), 3);
        assert!(page["this_week"].is_string());
        assert_eq!(page["full"]["label"], "Full schedule");
        assert!(page["days"][1]["items"][0]["open"].is_string());

        // Back: to the library.
        command(&mut app, &mut core, Command::Back);
        assert!(matches!(app.page, Page::Home));

        // Novels: no calendar, and no switch to one.
        app.settings.kind = crate::media::MediaKind::Novel;
        let v = view(&app, &mut core.handles);
        assert_eq!(v["page"]["kind"], "manga_library");
        assert!(v["page"].get("to_calendar").is_none());
        app.perform(Action::GoCalendar);
        assert!(matches!(app.page, Page::Home));
    }

    /// The calendar's entries, once out, play, stream, download, read and
    /// save from the phone's calendar: an episode here played by its file.
    #[test]
    fn the_calendar_plays_and_downloads() {
        let dir = tempfile::tempdir().unwrap();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let mut app = App::create(
            rt.handle().clone(),
            dir.path().join("state"),
            crate::app::Waker::new(|| {}, |_| {}),
        );
        app.settings.library_dir = dir.path().join("Anime");
        app.settings.manga_dir = dir.path().join("Manga");
        let (past, ahead) = crate::app::calendar_ui::pretend_calendars(&mut app, dir.path());
        // Its third episode's here.
        let street = dir.path().join("Anime/Lamp Street");
        std::fs::create_dir_all(&street).unwrap();
        let third = street.join("Lamp Street - 03.mkv");
        std::fs::write(&third, b"episode").unwrap();
        app.library.find_mut(1).unwrap().folder = street;
        app.refresh_library_stats();
        app.calendar.week = past;
        app.page = Page::Calendar;

        let (tx, rx) = std::sync::mpsc::channel::<Value>();
        let mut core = Core {
            handles: Handles::default(),
            emit: Arc::new(move |what, v| {
                if what == "play" {
                    let _ = tx.send(v);
                }
            }),
            rt: rt.handle().clone(),
        };
        let items = |app: &App, core: &mut Core| -> Vec<Value> {
            let page = view(app, &mut core.handles)["page"].clone();
            (page["days"].as_array().unwrap().iter())
                .flat_map(|d| d["items"].as_array().unwrap().clone())
                .collect()
        };
        let label = |e: &Value, b: &str| e[b]["label"].as_str().map(str::to_owned);
        let labels = |app: &App, core: &mut Core| -> Vec<(Option<String>, Option<String>)> {
            (items(app, core).iter())
                .map(|e| (label(e, "play"), label(e, "get")))
                .collect()
        };
        let said = |p: Option<&str>, g: Option<&str>| (p.map(str::to_owned), g.map(str::to_owned));
        let stream = said(Some("▶ Stream"), Some("↓ Download"));
        assert_eq!(
            labels(&app, &mut core),
            [
                said(Some("▶ Play"), None),
                stream.clone(),
                stream.clone(),
                stream.clone()
            ]
        );
        let play = items(&app, &mut core)[0]["play"]["id"].clone();
        command(
            &mut app,
            &mut core,
            serde_json::from_value(json!({"do": "press", "id": play})).unwrap(),
        );
        let p = rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap();
        assert_eq!((&p["url"], &p["episode"]), (&json!(third), &json!(3)));

        // One downloading, and one that couldn't be: said, and why.
        use crate::app::calendar_do::Quick;
        let getting = &mut app.calendar.getting;
        getting.insert((1, 4), Quick::Finding { servers: false });
        getting.insert((2, 3), Quick::Failed("no release has it yet".into()));
        let list = items(&app, &mut core);
        assert_eq!(list[1]["state"]["text"], "Finding a release…");
        assert!(list[1]["get"].is_null());
        assert_eq!(list[3]["state"]["why"], "no release has it yet");
        assert_eq!(label(&list[3], "get").as_deref(), Some("↻ Try again"));

        // Still to air: neither.
        app.calendar.week = ahead;
        assert_eq!(labels(&app, &mut core), [said(None, None)]);

        // Manga: read from the first not read, and saved.
        app.calendar.week = past;
        app.settings.kind = crate::media::MediaKind::Manga;
        assert_eq!(
            labels(&app, &mut core),
            [
                said(Some("▶ Read"), Some("↓ Save")),
                said(Some("▶ Read Ch 10"), Some("↓ Save 2"))
            ]
        );
    }

    /// Episodes saved from Jellyfin, with the phone's library shown: the
    /// calendar and the show's page play them instead of streaming, the
    /// player goes on to the next, and how far it got is kept in both
    /// libraries. So do copies neither library knows of any more. The
    /// other way round: the phone's episodes, with the servers' shown.
    #[test]
    fn plays_what_the_other_library_has_here() {
        use crate::app::servers_ui::ServersAction;
        use crate::library::{ArrRef, NewSeries, Remote};
        use crate::servers::LibraryMode;
        let dir = tempfile::tempdir().unwrap();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let mut app = App::create(
            rt.handle().clone(),
            dir.path().join("state"),
            crate::app::Waker::new(|| {}, |_| {}),
        );
        app.settings.library_dir = dir.path().join("Anime");
        app.settings.manga_dir = dir.path().join("Manga");
        let mode = |app: &mut App, m| app.perform(Action::Servers(ServersAction::SetMode(m)));

        // Saved from the servers: Lamp Street's fourth and fifth, and Paper
        // Moon's first (which the phone's library hasn't got).
        mode(&mut app, LibraryMode::Servers);
        let copies = |app: &App, title: &str, n: u32| {
            let dir = app.offline_dir(title);
            std::fs::create_dir_all(&dir).unwrap();
            let file = dir.join(format!("{title} - 0{n}.mkv"));
            std::fs::write(&file, b"episode").unwrap();
            file
        };
        for (id, title, saved) in [(1, "Lamp Street", vec![4, 5]), (3, "Paper Moon", vec![1])] {
            let new = NewSeries {
                anilist_id: id,
                english: Some(title.into()),
                episodes: Some(12),
                ..Default::default()
            };
            let root = app.library_dir();
            app.library.add(&new, &root);
            for n in saved {
                let file = copies(&app, title, n);
                let s = app.library.find_mut(id).unwrap();
                s.offline.insert(n, file);
                s.folder = Default::default();
                s.remote = Some(Remote {
                    arr: ArrRef::Radarr { id: 1, tmdb: 1 },
                    path: "/tv/it".into(),
                    slug: "it".into(),
                    monitored: true,
                    jellyfin: None,
                    episodes: Default::default(),
                });
            }
        }
        app.library.save_or_warn();
        // Night Tide's third: from servers it's no longer on.
        let left = copies(&app, "Night Tide", 3);

        mode(&mut app, LibraryMode::Local);
        let (past, _) = crate::app::calendar_ui::pretend_calendars(&mut app, dir.path());
        app.library.find_mut(1).unwrap().folder = dir.path().join("Anime/Lamp Street");
        app.library.find_mut(1).unwrap().english = Some("Lamp Street".into());
        app.calendar.week = past;
        app.page = Page::Calendar;

        let played = Arc::new(std::sync::Mutex::new(Vec::<Value>::new()));
        let sent = played.clone();
        let mut core = Core {
            handles: Handles::default(),
            emit: Arc::new(move |what, v| {
                if what == "play" {
                    sent.lock().unwrap().push(v);
                }
            }),
            rt: rt.handle().clone(),
        };
        let until = |app: &mut App, what: &str, done: &dyn Fn(&App) -> bool| {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while !done(app) {
                app.duties();
                assert!(std::time::Instant::now() < deadline, "never: {what}");
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        };
        let items = |app: &App, core: &mut Core| -> Vec<Value> {
            let page = view(app, &mut core.handles)["page"].clone();
            (page["days"].as_array().unwrap().iter())
                .flat_map(|d| d["items"].as_array().unwrap().clone())
                .collect()
        };
        let labels = |app: &App, core: &mut Core| -> Vec<(Value, Value)> {
            (items(app, core).iter())
                .map(|e| (e["play"]["label"].clone(), e["get"]["label"].clone()))
                .collect()
        };
        let press = |app: &mut App, core: &mut Core, b: &Value| {
            let id = b["id"].as_str().expect("it can be pressed").to_owned();
            played.lock().unwrap().clear();
            let press = json!({"do": "press", "id": id});
            command(app, core, serde_json::from_value(press).unwrap());
        };
        let went = |app: &mut App, core: &mut Core, id: u64, n: u32, at: f64, then: Value| {
            played.lock().unwrap().clear();
            command(
                app,
                core,
                serde_json::from_value(json!({
                    "do": "played", "id": id, "episode": n,
                    "position": at, "duration": 1420.0, "then": then,
                }))
                .unwrap(),
            );
        };
        let playing = || -> Value {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            loop {
                if let Some(v) = played.lock().unwrap().pop() {
                    return v;
                }
                assert!(std::time::Instant::now() < deadline, "nothing played");
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        };

        // The calendar: those here play. (The third's nowhere: streamed.)
        until(&mut app, "the copies found", &|a| a.others_have(1, 5));
        let play = (json!("▶ Play"), Value::Null);
        let stream = (json!("▶ Stream"), json!("↓ Download"));
        assert_eq!(
            labels(&app, &mut core),
            [stream, play.clone(), play.clone(), play]
        );
        let b = items(&app, &mut core)[1]["play"].clone();
        press(&mut app, &mut core, &b);
        let p = playing();
        let fourth = app.offline_dir("Lamp Street").join("Lamp Street - 04.mkv");
        assert_eq!((&p["url"], &p["kind"]), (&json!(fourth), &json!("file")));
        assert_eq!(p["hasNext"], true);
        // Left part way: resumed, and the servers' library knows too.
        went(&mut app, &mut core, 1, 4, 600.0, Value::Null);
        assert_eq!(items(&app, &mut core)[1]["play"]["label"], "▶ Resume");
        let half = |s: &crate::library::Series| s.watched[&4].position;
        assert_eq!(half(app.library.find(1).unwrap()), 600.0);
        assert_eq!(half(app.other_library().find(1).unwrap()), 600.0);
        // To its end, and on to the next.
        went(&mut app, &mut core, 1, 4, 1410.0, json!("next"));
        let p = playing();
        let fifth = app.offline_dir("Lamp Street").join("Lamp Street - 05.mkv");
        assert_eq!((&p["url"], &p["episode"]), (&json!(fifth), &json!(5)));
        assert!(app.other_library().find(1).unwrap().watched[&4].done);

        // What neither library knows: played, and in this library since.
        let b = items(&app, &mut core)[3]["play"].clone();
        press(&mut app, &mut core, &b);
        assert_eq!(playing()["url"], json!(left));
        assert!(app.library.find(2).is_some());

        // One only the servers' library has: played as theirs. Everything's
        // page says where it's from.
        assert!(app.library.find(3).is_none());
        app.calendar.full = true;
        let moon = crate::browse::Media {
            id: 3,
            english: Some("Paper Moon".into()),
            episodes: Some(12),
            ..Default::default()
        };
        app.perform(Action::OpenMedia(Box::new(moon), Origin::Calendar));
        let page = view(&app, &mut core.handles)["page"].clone();
        let row = page["episodes"]["rows"][0].clone();
        assert_eq!(row["play"]["label"], "▶ Play", "{row}");
        assert!(row["tags"].to_string().contains("Saved from Jellyfin"));
        assert_eq!(page["actions"][0]["label"], "▶  Play episode 1", "{page}");
        let b = page["actions"][0].clone();
        press(&mut app, &mut core, &b);
        assert_eq!(playing()["title"], "Paper Moon");
        went(&mut app, &mut core, 3, 1, 1410.0, Value::Null);
        assert!(app.other_library().find(3).unwrap().watched[&1].done);
        assert!(app.library.find(3).is_none() && app.episode_seen(3, 1));

        // The other way round: the phone's own, with the servers' shown.
        let folder = app.library.find(1).unwrap().folder.clone();
        std::fs::create_dir_all(&folder).unwrap();
        let sixth = folder.join("Lamp Street - 06.mkv");
        std::fs::write(&sixth, b"episode").unwrap();
        app.library.save_or_warn();
        mode(&mut app, LibraryMode::Servers);
        assert!(!app.others_have(1, 4), "not mixed up");
        until(&mut app, "the phone's found", &|a| a.others_have(1, 6));
        assert!(!app.others_have(1, 5), "it has its own");
        assert_eq!(app.others_said(), "In your local library");
        assert_eq!(app.play_others(1, 6), Some(sixth.clone()));
        // Gone since: not played.
        std::fs::remove_file(&sixth).unwrap();
        assert_eq!(app.play_others(1, 6), None);
    }

    /// Played straight from the Storage page, whichever library it's from:
    /// an episode saved from the servers with the phone's library shown (in
    /// which it is too), from where it was left, the next one ready, and
    /// how far it got kept in both; a remuxed copy; one no library knows;
    /// and a manga's chapter here.
    #[test]
    fn storage_plays_and_reads_whats_kept() {
        use crate::app::servers_ui::ServersAction;
        use crate::app::storage_ui::{Held, StorageAction};
        use crate::library::{ArrRef, NewSeries, Remote};
        use crate::servers::LibraryMode;
        const LAMP: u64 = 990_311;
        const TIDE: u64 = 990_312;
        let dir = tempfile::tempdir().unwrap();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let mut app = App::create(
            rt.handle().clone(),
            dir.path().join("state"),
            crate::app::Waker::new(|| {}, |_| {}),
        );
        app.settings.library_dir = dir.path().join("Anime");
        app.settings.manga_dir = dir.path().join("Manga");
        let root = app.library_dir();
        let add = |app: &mut App, id: u64, title: &str, files: &[&str]| {
            let new = NewSeries {
                anilist_id: id,
                english: Some(title.into()),
                episodes: Some(12),
                ..Default::default()
            };
            let folder = app.library.add(&new, &root).folder.clone();
            std::fs::create_dir_all(&folder).unwrap();
            for f in files {
                std::fs::write(folder.join(f), vec![0u8; 100]).unwrap();
            }
            app.library.save_or_warn();
        };
        let mode = |app: &mut App, m| app.perform(Action::Servers(ServersAction::SetMode(m)));

        // Saved from the servers: episodes 1 to 3, the first watched.
        mode(&mut app, LibraryMode::Servers);
        add(&mut app, LAMP, "Lamp Street", &[]);
        let copies = app.offline_dir("Lamp Street");
        std::fs::create_dir_all(&copies).unwrap();
        let s = app.library.find_mut(LAMP).unwrap();
        s.folder = Default::default();
        s.remote = Some(Remote {
            arr: ArrRef::Radarr { id: 1, tmdb: 1 },
            path: "/tv/lamp".into(),
            slug: "lamp".into(),
            monitored: true,
            jellyfin: None,
            episodes: Default::default(),
        });
        for n in 1..=3 {
            let copy = copies.join(format!("Lamp Street - 0{n}.mkv"));
            std::fs::write(&copy, vec![0u8; 5000]).unwrap();
            s.offline.insert(n, copy);
        }
        app.save_watch(LAMP, 1, 1400.0, 1420.0, true);
        // On the phone: Lamp Street's fifth, Night Tide and its remux.
        mode(&mut app, LibraryMode::Local);
        add(&mut app, LAMP, "Lamp Street", &["Lamp Street - 05.mkv"]);
        add(&mut app, TIDE, "Night Tide", &["Night Tide - 01.mkv"]);
        app.save_watch(TIDE, 1, 1400.0, 1420.0, true);
        for (series, file) in [
            ("Night Tide", "Night Tide - 01.mkv"),
            ("Night Tide", "Night Tide - 02.mkv"),
            ("Wisteria Gate", "Wisteria Gate.mkv"),
        ] {
            let to = app.remux_root().join(series);
            std::fs::create_dir_all(&to).unwrap();
            std::fs::write(to.join(file), vec![0u8; 200]).unwrap();
        }
        // A manga, its first chapter read.
        let ink = crate::browse::Media {
            id: 990_313,
            kind: crate::media::MediaKind::Manga,
            english: Some("Ink Road".into()),
            ..Default::default()
        };
        let folder = app.manga.library.add(&ink, &app.settings.manga_dir.clone());
        let folder = folder.folder.clone();
        std::fs::create_dir_all(&folder).unwrap();
        for n in [1, 2] {
            crate::manga::files::write_cbz(
                &folder.join(format!("Ink Road - Ch. 00{n}.cbz")),
                &[(b"page".to_vec(), "png"), (b"page".to_vec(), "png")],
                &crate::manga::files::ComicInfo {
                    number: Some(n.to_string()),
                    ..Default::default()
                },
            )
            .unwrap();
        }
        let read = crate::manga::ReadMark {
            done: true,
            ..Default::default()
        };
        let s = app.manga.library.find_mut(ink.id).unwrap();
        s.read.insert("1".into(), read);

        let played = Arc::new(std::sync::Mutex::new(Vec::<Value>::new()));
        let sent = played.clone();
        let mut core = Core {
            handles: Handles::default(),
            emit: Arc::new(move |what, v| {
                if what == "play" {
                    sent.lock().unwrap().push(v);
                }
            }),
            rt: rt.handle().clone(),
        };
        let measured = |app: &mut App| {
            app.measure_storage();
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            loop {
                app.duties();
                if matches!(&app.page, Page::Storage(sp) if sp.kept.is_some() && !sp.measuring) {
                    return;
                }
                assert!(std::time::Instant::now() < deadline, "never measured");
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        };
        // A row's button (by its key), as the phone shows it.
        let start = |app: &App, core: &mut Core, key: &str| -> Value {
            let page = view(app, &mut core.handles)["page"].clone();
            (page["rows"].as_array().unwrap().iter())
                .find(|r| r["key"].as_str().unwrap().contains(key))
                .unwrap_or_else(|| panic!("no {key} in {page}"))["start"]
                .clone()
        };
        let press = |app: &mut App, core: &mut Core, b: &Value| -> Value {
            let id = b["id"].as_str().expect("it can be pressed").to_owned();
            played.lock().unwrap().clear();
            command(
                app,
                core,
                serde_json::from_value(json!({"do": "press", "id": id})).unwrap(),
            );
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            loop {
                if let Some(v) = played.lock().unwrap().pop() {
                    return v;
                }
                assert!(std::time::Instant::now() < deadline, "nothing played");
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        };
        app.perform(Action::Storage(StorageAction::Open));
        measured(&mut app);

        // The servers' copies: the one after what's watched there.
        let elsewhere = format!("Elsewhere({LAMP})");
        let b = start(&app, &mut core, &elsewhere);
        assert_eq!(b["label"], "▶ Play episode 2");
        let p = press(&mut app, &mut core, &b);
        assert_eq!(p["url"], json!(copies.join("Lamp Street - 02.mkv")));
        assert_eq!(
            (&p["id"], &p["episode"], &p["title"], &p["kind"]),
            (
                &json!(LAMP),
                &json!(2),
                &json!("Lamp Street"),
                &json!("file")
            )
        );
        assert_eq!((&p["hasPrev"], &p["hasNext"]), (&json!(true), &json!(true)));
        let went = |app: &mut App, core: &mut Core, id: u64, n: u32, at: f64, then: Value| {
            command(
                app,
                core,
                serde_json::from_value(json!({
                    "do": "played", "id": id, "episode": n,
                    "position": at, "duration": 1420.0, "then": then,
                }))
                .unwrap(),
            );
        };
        // Left part way: resumed from there.
        went(&mut app, &mut core, LAMP, 2, 600.0, Value::Null);
        let b = start(&app, &mut core, &elsewhere);
        assert_eq!(b["label"], "▶ Resume episode 2");
        let p = press(&mut app, &mut core, &b);
        assert!(p["start"].as_f64().unwrap() > 500.0, "{p}");
        // To its end, and on to the next: the servers' third, though the
        // phone's library has a fifth.
        played.lock().unwrap().clear();
        went(&mut app, &mut core, LAMP, 2, 1410.0, json!("next"));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while played.lock().unwrap().is_empty() {
            assert!(
                std::time::Instant::now() < deadline,
                "the next never played"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let p = played.lock().unwrap().pop().unwrap();
        assert_eq!(p["url"], json!(copies.join("Lamp Street - 03.mkv")));
        assert_eq!(p["hasNext"], false);
        let servers = app.other_library();
        let watched = &servers.find(LAMP).unwrap().watched;
        assert!(watched[&1].done && watched[&2].done);
        // (And in the phone's library, which has it too.)
        assert!(app.library.find(LAMP).unwrap().watched[&2].done);

        // The phone's Lamp Street: its own file, and its own progress.
        let b = start(&app, &mut core, &format!("Anime({LAMP})"));
        assert_eq!(b["label"], "▶ Play episode 5");
        let p = press(&mut app, &mut core, &b);
        assert!(p["url"].as_str().unwrap().ends_with("Lamp Street - 05.mkv"));
        went(&mut app, &mut core, LAMP, 5, 1410.0, Value::Null);
        assert!(app.library.find(LAMP).unwrap().watched[&5].done);
        let servers = app.other_library();
        assert!(!servers.find(LAMP).unwrap().watched.contains_key(&5));

        // A remuxed copy: the episode after what's been watched of it.
        let b = start(&app, &mut core, "Night Tide\")");
        assert_eq!(b["label"], "▶ Play episode 2");
        let p = press(&mut app, &mut core, &b);
        let remuxed = app.remux_root().join("Night Tide/Night Tide - 02.mkv");
        assert_eq!((&p["url"], &p["id"]), (&json!(remuxed), &json!(TIDE)));
        // It's playing: not deleted meanwhile (its episodes can be).
        app.playing = Some((TIDE, 2));
        let held = Held::Remuxed(app.remux_root().join("Night Tide"));
        assert!(app.storage_why_not(&held).unwrap().contains("playing"));
        assert_eq!(app.storage_why_not(&Held::Anime(TIDE)), None);
        app.playing = None;

        // One no library knows: played all the same, and resumed.
        let b = start(&app, &mut core, "Wisteria Gate\")");
        assert_eq!(b["label"], "▶ Play");
        let p = press(&mut app, &mut core, &b);
        assert_eq!(
            (&p["title"], &p["id"]),
            (&json!("Wisteria Gate"), &json!(0))
        );
        went(&mut app, &mut core, 0, 1, 600.0, Value::Null);
        let b = start(&app, &mut core, "Wisteria Gate\")");
        assert_eq!(b["label"], "▶ Resume");
        let p = press(&mut app, &mut core, &b);
        assert!(p["start"].as_f64().unwrap() > 500.0, "{p}");

        // The manga: its next chapter here, opened in the reader.
        let b = start(&app, &mut core, &format!("Book({})", ink.id));
        assert_eq!(b["label"], "▶ Read Chapter 2");
        let id = b["id"].as_str().unwrap().to_owned();
        command(
            &mut app,
            &mut core,
            serde_json::from_value(json!({"do": "press", "id": id})).unwrap(),
        );
        let r = app.reader.reading.as_ref().expect("the reader's open");
        assert_eq!((r.id, r.chapter.key()), (ink.id, "2".to_owned()));
    }

    /// Storage, from More: what's kept on the phone, a card each with its
    /// size and when it was last watched; Delete… asks, then takes its
    /// files, and it stays in the library with what's been watched. Back
    /// goes to More.
    #[test]
    fn storage_lists_whats_kept_and_deletes_it() {
        let dir = tempfile::tempdir().unwrap();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let mut app = App::create(
            rt.handle().clone(),
            dir.path().join("state"),
            crate::app::Waker::new(|| {}, |_| {}),
        );
        app.settings.library_dir = dir.path().join("Anime");
        let new = crate::library::NewSeries {
            anilist_id: 990_301,
            english: Some("Lamp Street".into()),
            episodes: Some(3),
            ..Default::default()
        };
        let root = app.library_dir();
        let folder = app.library.add(&new, &root).folder.clone();
        std::fs::create_dir_all(&folder).unwrap();
        let episode = folder.join("Lamp Street - 01.mkv");
        std::fs::write(&episode, vec![0u8; 2048]).unwrap();
        app.save_watch(990_301, 1, 1400.0, 1420.0, true);
        let mut core = Core {
            handles: Handles::default(),
            emit: Arc::new(|_, _| {}),
            rt: rt.handle().clone(),
        };
        let press = |app: &mut App, core: &mut Core, id: &Value| {
            let id = id
                .as_str()
                .expect("a button that can be pressed")
                .to_owned();
            command(
                app,
                core,
                serde_json::from_value(json!({"do": "press", "id": id})).unwrap(),
            );
        };
        let measured = |app: &mut App| {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            loop {
                app.duties();
                if matches!(&app.page, Page::Storage(sp) if sp.kept.is_some() && !sp.measuring) {
                    return;
                }
                assert!(std::time::Instant::now() < deadline, "never measured");
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        };

        app.page = Page::Settings;
        let more = view(&app, &mut core.handles);
        press(&mut app, &mut core, &more["page"]["storage"]["id"]);
        assert!(matches!(app.page, Page::Storage(_)));
        assert_eq!(view(&app, &mut core.handles)["tab"], "more");
        measured(&mut app);
        let page = view(&app, &mut core.handles)["page"].clone();
        assert_eq!(page["kind"], "storage");
        assert!(
            page["summary"]
                .as_str()
                .unwrap()
                .starts_with("2.0 KiB used by 1 item"),
            "{page}"
        );
        let row = &page["rows"][0];
        assert_eq!(
            (
                &row["title"],
                &row["label"],
                &row["size"],
                &row["what"],
                &row["when"]
            ),
            (
                &json!("Lamp Street"),
                &json!("Anime"),
                &json!("2.0 KiB"),
                &json!("1 episode"),
                &json!("Last watched today")
            ),
        );

        // Asked first.
        press(&mut app, &mut core, &row["delete"]["id"]);
        let dialog = view(&app, &mut core.handles)["dialog"].clone();
        assert_eq!(dialog["title"], "Delete Lamp Street's files?");
        assert!(
            dialog["note"]
                .as_str()
                .unwrap()
                .contains("It stays in your library"),
            "{dialog}"
        );
        let delete = (dialog["buttons"].as_array().unwrap().iter())
            .find(|b| b["label"] == "Delete")
            .unwrap()["id"]
            .clone();
        press(&mut app, &mut core, &delete);
        assert!(!episode.exists());
        assert!(folder.is_dir(), "its folder stays");
        let s = app.library.find(990_301).expect("still in the library");
        assert!(s.watched.get(&1).is_some_and(|w| w.done));
        assert_eq!(
            app.status.as_ref().map(|s| s.text.as_str()),
            Some("Deleted Lamp Street's files (2.0 KiB). It's still in your library")
        );
        measured(&mut app);
        let page = view(&app, &mut core.handles)["page"].clone();
        assert_eq!(page["rows"], json!([]));
        assert!(page["empty"].is_string());

        command(&mut app, &mut core, Command::Back);
        assert!(matches!(app.page, Page::Settings));
    }

    /// An 18+ cover found uncensored is the one the phone's drawn, on its
    /// page and in the library.
    #[test]
    fn pages_have_uncensored_covers() {
        let dir = tempfile::tempdir().unwrap();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let mut app = App::create(
            rt.handle().clone(),
            dir.path().join("state"),
            crate::app::Waker::new(|| {}, |_| {}),
        );
        app.settings.adult = true;
        let own = "https://s4.anilist.co/file/anilistcdn/media/anime/cover/large/bx990312-a.jpg";
        let full = "https://covers.example/plum.png";
        let new = crate::library::NewSeries {
            anilist_id: 990_312,
            english: Some("Plum Lantern".into()),
            cover: Some(own.into()),
            adult: true,
            ..Default::default()
        };
        app.library.add(&new, &dir.path().join("Anime"));
        let covers = |app: &App| {
            let page = view(app, &mut Handles::default())["page"].clone();
            (page["series"][0]["cover"].clone(), page["cover"].clone())
        };
        assert_eq!(covers(&app).0, own);
        let key = crate::covers::Key {
            book: false,
            id: 990_312,
        };
        app.covers.put(key, full);
        assert_eq!(covers(&app).0, full);
        app.open_series(990_312);
        assert_eq!(covers(&app).1, full);
        app.settings.adult = false;
        assert_eq!(covers(&app).1, own);
    }

    /// With 18+ off, the phone's libraries leave out what's 18+ (their
    /// counts and tabs too), and Storage says only how much it takes; with
    /// it on, it's back.
    #[test]
    fn libraries_hide_adult_titles_when_theyre_off() {
        use crate::app::storage_ui::StorageAction;
        use crate::media::MediaKind;
        let dir = tempfile::tempdir().unwrap();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let mut app = App::create(
            rt.handle().clone(),
            dir.path().join("state"),
            crate::app::Waker::new(|| {}, |_| {}),
        );
        app.settings.library_dir = dir.path().join("Anime");
        app.settings.manga_dir = dir.path().join("Manga");
        // One of each kind that's 18+, one that isn't (the 18+ anime half
        // watched, and an episode of each here).
        let root = app.library_dir();
        for (id, title, adult) in [
            (990_311, "Lamp Street", false),
            (990_312, "Plum Lantern", true),
        ] {
            let new = crate::library::NewSeries {
                anilist_id: id,
                english: Some(title.into()),
                adult,
                ..Default::default()
            };
            let folder = app.library.add(&new, &root).folder.clone();
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join(format!("{title} - 01.mkv")), [0u8; 2048]).unwrap();
        }
        app.save_watch(990_312, 1, 300.0, 1420.0, false);
        for (id, title, adult) in [(30_311, "Ink Road", false), (30_312, "Silk Road", true)] {
            let media = crate::browse::Media {
                id,
                kind: MediaKind::Manga,
                english: Some(title.into()),
                adult,
                ..Default::default()
            };
            let root = app.book_root(MediaKind::Manga);
            app.manga.library.add(&media, &root);
        }
        let root = app.vn_root();
        for (id, title, adult) in [(311, "Wisteria Gate", false), (312, "Crimson Gate", true)] {
            let vn = crate::vn::vndb::Vn {
                id,
                title: title.into(),
                adults_only: Some(adult),
                ..Default::default()
            };
            app.vn.library.add(&vn, Vec::new(), &root);
        }
        let mut handles = Handles::default();
        let titles = |list: &Value| -> Vec<String> {
            let mut t: Vec<String> = (list.as_array().unwrap().iter())
                .map(|x| x["title"].as_str().unwrap().to_owned())
                .collect();
            t.sort();
            t
        };
        for adult in [false, true] {
            app.set_adult(adult);
            let all = |plain: &str, other: &str| -> Vec<String> {
                let mut t = vec![plain.to_owned()];
                t.extend(adult.then(|| other.to_owned()));
                t.sort();
                t
            };
            let mut page = |app: &mut App, kind| {
                app.settings.kind = kind;
                app.page = Page::Home;
                view(app, &mut handles)["page"].clone()
            };
            let p = page(&mut app, MediaKind::Anime);
            assert_eq!(titles(&p["series"]), all("Lamp Street", "Plum Lantern"));
            assert_eq!(p["continue"].as_array().unwrap().len(), adult as usize);
            assert_eq!(p["adult_tab"], adult);
            let n = if adult { "2 series" } else { "1 series" };
            assert!(p["summary"].as_str().unwrap().starts_with(n), "{p}");
            let p = page(&mut app, MediaKind::Manga);
            assert_eq!(titles(&p["series"]), all("Ink Road", "Silk Road"));
            assert_eq!(p["adult_tab"], adult);
            let p = page(&mut app, MediaKind::VisualNovel);
            assert_eq!(titles(&p["list"]), all("Wisteria Gate", "Crimson Gate"));

            app.settings.kind = MediaKind::Anime;
            app.perform(Action::Storage(StorageAction::Open));
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while !matches!(&app.page, Page::Storage(sp) if sp.kept.is_some() && !sp.measuring) {
                app.duties();
                assert!(std::time::Instant::now() < deadline, "never measured");
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            let p = view(&app, &mut handles)["page"].clone();
            assert_eq!(titles(&p["rows"]), all("Lamp Street", "Plum Lantern"));
            let said = "18+ titles use 2.0 KiB and are hidden. Turn on Show 18+ (More › Library) \
                        to see them.";
            assert_eq!(p["hidden"], if adult { Value::Null } else { json!(said) });
        }
        // Only an 18+ one: an empty library, and not nothing in Storage.
        app.set_adult(false);
        app.library.series.retain(|s| s.adult);
        app.page = Page::Home;
        let p = view(&app, &mut handles)["page"].clone();
        assert_eq!((&p["empty"], &p["series"]), (&json!(true), &json!([])));
    }

    /// `LIVE_TEST_DIR=<folder>`: the themes' colours as the phone app gets
    /// them (looks.json: scripts/theme-pictures.mjs draws with them), and
    /// with `DEMO_DIR=<demo library>` what it's shown on a few pages, to
    /// draw them in a browser.
    #[test]
    #[ignore = "writes files, to LIVE_TEST_DIR"]
    fn phone_views() {
        let Some(out) = std::env::var_os("LIVE_TEST_DIR").map(std::path::PathBuf::from) else {
            return;
        };
        std::fs::create_dir_all(&out).unwrap();
        let looks: Vec<Value> = (crate::look::Look::ALL.iter()).map(|l| l.css()).collect();
        std::fs::write(out.join("looks.json"), json!(looks).to_string()).unwrap();
        let Some(demo) = std::env::var_os("DEMO_DIR").map(std::path::PathBuf::from) else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        for name in ["library.json", "lists-cache.json"] {
            std::fs::copy(demo.join("state").join(name), dir.path().join(name)).unwrap();
        }
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let mut app = App::create(
            rt.handle().clone(),
            dir.path().to_owned(),
            crate::app::Waker::new(|| {}, |_| {}),
        );
        let lists = std::fs::read(dir.path().join("lists-cache.json")).unwrap();
        (app.tracking).pretend_lists(serde_json::from_slice(&lists).unwrap());
        let mut handles = Handles::default();
        let mut save = |app: &App, name: &str| {
            let json = view(app, &mut handles).to_string();
            std::fs::write(out.join(format!("{name}.json")), json).unwrap();
        };
        save(&app, "library");
        let id = app.library.series[0].anilist_id;
        app.open_series(id);
        save(&app, "series");
        for (page, name) in [
            (Page::Discover, "discover"),
            (Page::Downloads, "downloads"),
            (Page::Calendar, "calendar"),
            (Page::Settings, "more"),
        ] {
            app.page = page;
            save(&app, name);
        }
        app.pages.languages = Some(app.settings.prefs.clone());
        save(&app, "dialog");
        app.pages.languages = None;
        app.settings.kind = crate::media::MediaKind::VisualNovel;
        app.page = Page::Discover;
        save(&app, "discover-vn");
    }
}
