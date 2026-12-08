//! Google Drive on the phone, as on the desktop: the OAuth client (the
//! build's own; or yours, its file chosen with the phone's own picker, or
//! its ID and secret typed in), signing in (in the phone's browser), the
//! folder uploads go to (a sheet), and uploading the playlist's episodes,
//! each as a file of its own in a new folder named after the date and
//! time, never zipped.

use std::path::PathBuf;
use std::time::Instant;

use serde_json::{Value, json};

use super::Core;
use super::dialogs::sheet;
use super::form::{boxed, buttons, field, link, said, text};
use super::ui::Ui;
use crate::app::drive_ui::{SETUP_STEPS, UploadRun, short_client_id};
use crate::app::{Action, App, Msg};
use crate::gdrive::{OAuthClient, Place};

fn plural(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}

fn small(list: Vec<Value>) -> Value {
    json!({"t": "buttons", "buttons": list, "primary": false, "small": true})
}

/// Where the phone's picker copies the client's file to (read, then
/// deleted: it holds the client's secret).
fn client_dir(app: &App) -> PathBuf {
    app.state_dir.join("drive-client")
}

/// The upload going on, if one is.
pub(super) fn running(app: &App) -> Option<&UploadRun> {
    app.drive.upload.as_ref().filter(|u| u.running())
}

/// "Uploading 2 of 5", for the notification and the More page.
pub(super) fn uploading(run: &UploadRun) -> String {
    format!("Uploading {} of {}", run.current + 1, run.items.len())
}

/// Google Drive's items: on the playlist page (`playlist`), with the
/// upload of its episodes; in the settings, the sign-in and folder (and an
/// upload going on).
pub(super) fn items(ui: &mut Ui, playlist: bool) -> Vec<Value> {
    let app = ui.app;
    let d = &app.drive;
    let Some(client) = d.client().filter(|_| !d.needs_setup()) else {
        return setup(ui);
    };
    if let Some(job) = &d.signing_in {
        let cancel = ui.button("Cancel", Some(Action::DriveCancelSignIn));
        let mut items = vec![
            said(
                "Finish signing in in your browser, then come back to Ichioshi…",
                "muted",
            ),
            buttons(vec![cancel], false),
        ];
        if let Some(url) = job.url.clone() {
            items.push(link(ui, "Open the sign-in page again ↗", url));
        }
        return items;
    }
    let Some(email) = d.account.email.as_ref().filter(|_| d.drive.is_some()) else {
        let sign_in = ui.button("Sign in with Google", Some(Action::DriveSignIn));
        // The build's own client: nothing to set up.
        if d.account.client.is_none() {
            let own = ui.edit(|app| app.drive.own_client = true);
            return vec![
                buttons(vec![sign_in], true),
                small(vec![
                    json!({"label": "Use your own Google client", "id": own}),
                ]),
            ];
        }
        let change = ui.button("Change client file…", Some(Action::DriveLoadClient));
        let mut tools = vec![change];
        if d.built_in.is_some() {
            tools.push(back_to_built_in(ui));
        }
        return vec![
            buttons(vec![sign_in], true),
            said(format!("Client {}", short_client_id(&client.id)), "faint"),
            small(tools),
        ];
    };
    let upload = d.upload.as_ref();
    let busy = upload.is_some_and(UploadRun::running);
    let out = ui.button("Sign out", (!busy).then_some(Action::DriveSignOut));
    let choose = ui.button(
        if d.account.folder.is_some() {
            "Change folder…"
        } else {
            "Choose folder…"
        },
        (!busy).then_some(Action::DriveChooseFolder),
    );
    let mut items = vec![
        said(format!("Signed in as {email}"), "good"),
        small(vec![out]),
        match &d.account.folder {
            Some(f) => text(format!("Upload to: {}", f.path)),
            None => said("Upload to: no folder chosen yet", "warn"),
        },
        small(vec![choose]),
    ];
    if let Some(run) = upload.filter(|r| r.running()) {
        items.push(text(format!("{} · {}", uploading(run), run.current_name())));
        items.push(json!({"t": "progress", "value": run.progress}));
        items.push(said(
            format!(
                "{:.0}% · {}",
                run.progress * 100.0,
                run.time_left(Instant::now())
            ),
            "muted",
        ));
        let cancel = ui.button("Cancel", Some(Action::DriveCancelUpload));
        items.push(buttons(vec![cancel], false));
        return items;
    }
    let list = &app.playlist.items;
    // This playlist, just as it is, is already up.
    let already = upload.is_some_and(|r| matches!(r.result, Some(Ok(_))) && r.items == *list);
    if playlist && !list.is_empty() && !already {
        items.push(said(
            "Each episode goes up as a file of its own, numbered “1) title” in playlist \
             order, in a new folder named after the date and time. Nothing is zipped.",
            "faint",
        ));
        let why = if d.account.folder.is_none() {
            Some("Choose the folder to upload to first")
        } else if list.iter().any(|i| !i.path.is_file()) {
            Some("A file is missing: remove or re-add it")
        } else {
            None
        };
        let go = ui.button_why(
            format!(
                "Upload {} episode{} to Drive",
                list.len(),
                plural(list.len())
            ),
            why.is_none().then_some(Action::DriveUploadPlaylist),
            why.map(str::to_owned),
        );
        items.push(buttons(vec![go], true));
    }
    match upload.and_then(|run| run.result.as_ref().map(|res| (run, res))) {
        Some((run, Ok(folder))) => {
            let n = run.items.len();
            items.push(said(
                format!("Uploaded {n} episode{} to “{}”", plural(n), folder.name),
                "good",
            ));
            if let Some(l) = folder.link.clone() {
                items.push(link(ui, "Open in Drive ↗", l));
            }
        }
        Some((_, Err(e))) if e != "cancelled" => {
            items.push(said(format!("Upload failed: {e}"), "error"));
        }
        _ => {}
    }
    items
}

/// The one-time setup: the client file (or its ID and secret).
fn setup(ui: &mut Ui) -> Vec<Value> {
    let app = ui.app;
    let typed = app.drive.typed.clone();
    let steps = SETUP_STEPS
        .iter()
        .map(|s| said(phone_step(s), "muted"))
        .collect();
    let choose = ui.button("Choose the client file…", Some(Action::DriveLoadClient));
    let can = !typed.id.trim().is_empty() && !typed.secret.trim().is_empty();
    let use_typed = can.then(|| ui.edit(use_typed_client));
    let mut items = vec![
        text(
            "To upload, Ichioshi needs an OAuth client from your own Google Cloud project \
             (a one-time setup).",
        ),
        link(
            ui,
            "Google Cloud Console ↗",
            "https://console.cloud.google.com/apis/credentials".into(),
        ),
        boxed(steps),
        said(
            "Steps 1–5 are easier on a computer: then put the JSON file on the phone, or \
             type its ID and secret below.",
            "faint",
        ),
        buttons(vec![choose], true),
        said("Or type the client's ID and secret:", "faint"),
        field(
            ui,
            "Client ID",
            "….apps.googleusercontent.com",
            &typed.id,
            false,
            |app, v| app.drive.typed.id = v,
        ),
        field(
            ui,
            "Client secret",
            "Client secret",
            &typed.secret,
            true,
            |app, v| app.drive.typed.secret = v,
        ),
        buttons(
            vec![json!({"label": "Use this client", "id": use_typed})],
            false,
        ),
    ];
    if app.drive.built_in.is_some() {
        items.push(small(vec![back_to_built_in(ui)]));
    }
    items
}

/// "Use Ichioshi's client instead" (yours forgotten).
fn back_to_built_in(ui: &mut Ui) -> Value {
    let id = ui.edit(|app| app.drive.use_built_in());
    json!({"label": "Use Ichioshi's client instead", "id": id})
}

/// A setup step as it's done on the phone.
fn phone_step(step: &str) -> String {
    if step.starts_with("6.") {
        return "6. Tap “Choose the client file…” below and choose that JSON file (your \
                browser saves it in Download), then sign in."
            .to_owned();
    }
    step.replace("click", "tap").replace("Click", "Tap")
}

fn use_typed_client(app: &mut App) {
    let id = app.drive.typed.id.trim().to_owned();
    let secret = app.drive.typed.secret.trim().to_owned();
    if !id.ends_with(".apps.googleusercontent.com") {
        app.set_error("That isn't a Google client ID: it ends in “.apps.googleusercontent.com”");
        return;
    }
    app.drive.typed = OAuthClient::default();
    app.handle_drive_msg(Msg::DriveClientFile(Ok(OAuthClient { id, secret })));
}

/// "Choose the client file…": the phone's own picker copies the JSON file
/// in, and says so (`client_picked`).
pub(super) fn pick_client(app: &App, core: &Core) {
    let dir = client_dir(app);
    let _ = std::fs::remove_dir_all(&dir);
    (core.emit)(
        "pick",
        json!({
            "id": 0,
            "folder": dir,
            "then": "drive_client_picked",
            "mimes": ["application/json", "text/plain"],
            "extensions": ["json"],
        }),
    );
}

/// The client's file the phone's picker copied in (or what it couldn't,
/// or what wasn't a JSON file): read, then deleted.
pub(super) fn client_picked(app: &mut App, failed: Vec<String>, other: Vec<String>) {
    let dir = client_dir(app);
    let file = std::fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .find(|p| {
            p.extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("json"))
        });
    let result = match file {
        Some(f) => std::fs::read_to_string(&f)
            .map_err(|e| e.to_string())
            .and_then(|t| OAuthClient::from_json(&t).map_err(|e| format!("{e:#}"))),
        None if !failed.is_empty() => Err(failed.join("; ")),
        None if !other.is_empty() => Err(format!(
            "“{}” isn't a JSON file; choose the client's .json file",
            other.join("”, “")
        )),
        None => Err("no file chosen".to_owned()),
    };
    let _ = std::fs::remove_dir_all(&dir);
    app.handle_drive_msg(Msg::DriveClientFile(result));
}

/// Choosing the folder uploads go to: a sheet.
pub(super) fn browser(ui: &mut Ui) -> Value {
    let app = ui.app;
    let Some(b) = &app.drive.browser else {
        return Value::Null;
    };
    let path = b
        .trail
        .iter()
        .map(|(name, _)| name.as_str())
        .collect::<Vec<_>>()
        .join(" › ");
    let mut items = vec![said(path, "muted")];
    if b.trail.len() > 1 {
        let up = b.trail.len() - 2;
        let id = ui.act(Action::DriveBrowseBack(up));
        items.push(json!({"t": "link", "label": format!("‹ Back to {}", b.trail[up].0), "id": id}));
    }
    match &b.entries {
        None => items.push(said("Loading…", "muted")),
        Some(Err(e)) => items.push(said(e.clone(), "error")),
        Some(Ok(list)) if list.is_empty() => items.push(said("No folders in here.", "muted")),
        Some(Ok(list)) => {
            for entry in list {
                let id = ui.act(Action::DriveBrowseInto(entry.clone()));
                items.push(json!({"t": "link", "label": format!("▸ {}", entry.name), "id": id}));
            }
        }
    }
    items.push(said(
        "Or paste a folder's link (e.g. one shared with you):",
        "faint",
    ));
    items.push(field(
        ui,
        "Folder link",
        "https://drive.google.com/drive/folders/…",
        &b.link,
        false,
        |app, t| {
            if let Some(b) = &mut app.drive.browser {
                b.link = t;
            }
        },
    ));
    let use_link = ui.button(
        if b.checking_link {
            "Checking…"
        } else {
            "Use link"
        },
        (!b.checking_link && !b.link.trim().is_empty()).then_some(Action::DriveUseLink),
    );
    items.push(buttons(vec![use_link], false));
    if let Some(e) = &b.link_error {
        items.push(said(e.clone(), "error"));
    }
    let (label, here) = match b.trail.last() {
        Some((name, Place::Folder(_))) => (format!("Upload to “{name}”"), true),
        _ => ("Open a folder to upload to it".to_owned(), false),
    };
    let cancel = ui.button("Cancel", Some(Action::DriveCloseBrowser));
    let mut go = ui.button(label, here.then_some(Action::DriveUseFolder));
    go["kind"] = json!("primary");
    sheet(
        ui,
        "Choose the upload folder".to_owned(),
        None,
        items,
        vec![cancel, go],
        |app| app.drive.browser = None,
    )
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use serde_json::{Value, json};

    use super::super::Core;
    use super::super::ui::Handles;
    use super::super::view::{Command, command, moving, view};
    use crate::app::drive_ui::{browser_for_test, signed_in_for_test};
    use crate::app::{Action, App, Page, Waker};
    use crate::gdrive::{Entry, Folder, OAuthClient, Place};
    use crate::playlist::Item;

    /// The first thing in `v` (a button, link or field) labelled `label`.
    fn find(v: &Value, label: &str) -> Option<Value> {
        match v {
            Value::Object(m) if m.get("label") == Some(&json!(label)) => Some(v.clone()),
            Value::Object(m) => m.values().find_map(|x| find(x, label)),
            Value::Array(a) => a.iter().find_map(|x| find(x, label)),
            _ => None,
        }
    }

    /// Tap `label`, as the phone does, on the view as it is now.
    fn press(app: &mut App, core: &mut Core, label: &str) {
        let v = view(app, &mut core.handles);
        let b = find(&v, label).unwrap_or_else(|| panic!("no {label} in {v}"));
        let id = b["id"]
            .as_str()
            .unwrap_or_else(|| panic!("{label} is greyed out: {b}"))
            .to_owned();
        command(app, core, Command::Press { id });
    }

    /// Type `text` into the field labelled `label`.
    fn typing(app: &mut App, core: &mut Core, label: &str, text: &str) {
        let v = view(app, &mut core.handles);
        let f = find(&v, label).unwrap_or_else(|| panic!("no {label} in {v}"));
        let id = f["id"].as_str().unwrap().to_owned();
        command(
            app,
            core,
            Command::Input {
                id,
                value: text.to_owned(),
            },
        );
    }

    fn said(app: &App) -> (String, bool) {
        let s = app.status.as_ref().expect("something said");
        (s.text.clone(), s.error)
    }

    fn picked(app: &mut App, core: &mut Core, other: &[&str]) {
        let c = json!({"do": "drive_client_picked", "id": 0, "added": 1, "other": other});
        command(app, core, serde_json::from_value(c).unwrap());
    }

    /// Setting Google Drive up on the phone: on the playlist's page (and in
    /// Settings), its steps worded for a phone; the client's file through
    /// the phone's own picker (read, then deleted: it holds the secret), or
    /// its ID and secret typed in; then the folder, on a sheet.
    #[test]
    fn setting_up_google_drive_on_the_phone() {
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
        let sent: Arc<Mutex<Vec<(String, Value)>>> = Arc::default();
        let into = sent.clone();
        let mut core = Core {
            handles: Handles::default(),
            emit: Arc::new(move |name, v| into.lock().unwrap().push((name.to_owned(), v))),
            rt: rt.handle().clone(),
        };
        // (A build without Ichioshi's own client.)
        app.drive.built_in = None;
        app.page = Page::Settings;
        let v = view(&app, &mut core.handles);
        let drive = (v["page"]["sections"].as_array().unwrap().iter())
            .find(|s| s["key"] == "drive")
            .expect("Google Drive in Settings")
            .clone();
        assert_eq!(drive["name"], "Google Drive");
        assert!(find(&drive, "Choose the client file…").is_some(), "{drive}");

        app.perform(Action::OpenPlaylist);
        let v = view(&app, &mut core.handles);
        assert_eq!(v["page"]["sections"][1]["title"], "Google Drive");
        let page = v["page"].to_string();
        assert!(
            page.contains("6. Tap “Choose the client file…” below"),
            "{page}"
        );
        assert!(!page.contains("Click") && !page.contains("click"), "{page}");

        // The phone's picker, asked for a JSON file into the app's own folder.
        press(&mut app, &mut core, "Choose the client file…");
        let (name, ask) = sent.lock().unwrap().pop().expect("the picker asked");
        assert_eq!(name, "pick");
        assert_eq!(ask["then"], "drive_client_picked");
        assert_eq!(ask["extensions"], json!(["json"]));
        let folder = PathBuf::from(ask["folder"].as_str().unwrap());
        assert!(folder.starts_with(dir.path().join("state")), "{folder:?}");

        // Something else picked: said.
        picked(&mut app, &mut core, &["notes.txt"]);
        assert!(app.drive.account.client.is_none());
        let (text, error) = said(&app);
        assert!(
            error && text.contains("“notes.txt” isn't a JSON file"),
            "{text}"
        );

        // A web application's client: said what to make instead.
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(
            folder.join("client_secret_web.json"),
            r#"{"web":{"client_id":"w.apps.googleusercontent.com","client_secret":"x"}}"#,
        )
        .unwrap();
        picked(&mut app, &mut core, &[]);
        assert!(app.drive.account.client.is_none());
        let (text, error) = said(&app);
        assert!(error && text.contains("“Desktop app”"), "{text}");
        assert!(!folder.exists(), "deleted once read");

        // The client's file: used, and deleted.
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(
            folder.join("client_secret_1234-abc.apps.googleusercontent.com.json"),
            r#"{"installed":{"client_id":"1234-abc.apps.googleusercontent.com",
                "client_secret":"shh","redirect_uris":["http://localhost"]}}"#,
        )
        .unwrap();
        picked(&mut app, &mut core, &[]);
        let client = app.drive.account.client.clone().expect("the client");
        assert_eq!(client.id, "1234-abc.apps.googleusercontent.com");
        assert_eq!(client.secret, "shh");
        assert!(!folder.exists(), "the secret isn't left lying about");
        let v = view(&app, &mut core.handles);
        assert!(find(&v, "Sign in with Google").is_some_and(|b| b["id"].is_string()));
        assert!(v["page"].to_string().contains("Client 1234-abc.app…"));

        // Or typed: a wrong ID is said, a right one used.
        app.drive.account.client = None;
        let v = view(&app, &mut core.handles);
        assert!(find(&v, "Use this client").unwrap()["id"].is_null());
        typing(&mut app, &mut core, "Client ID", "1234-abc");
        typing(&mut app, &mut core, "Client secret", "shh");
        press(&mut app, &mut core, "Use this client");
        assert!(app.drive.account.client.is_none());
        let (text, error) = said(&app);
        assert!(error && text.contains("isn't a Google client ID"), "{text}");
        typing(
            &mut app,
            &mut core,
            "Client ID",
            " 99-x.apps.googleusercontent.com ",
        );
        press(&mut app, &mut core, "Use this client");
        let client = app.drive.account.client.clone().expect("the typed client");
        assert_eq!(client.id, "99-x.apps.googleusercontent.com");
        assert!(app.drive.typed.id.is_empty() && app.drive.typed.secret.is_empty());

        // Signed in, an episode in the playlist, no folder yet: the upload
        // waits for one, and says so.
        signed_in_for_test(&mut app.drive, "me@example.com", None);
        let episode = dir.path().join("Lamp Street - 01.mkv");
        std::fs::write(&episode, b"episode").unwrap();
        app.playlist.add([Item {
            path: episode,
            title: "Lamp Street - 01".into(),
        }]);
        let v = view(&app, &mut core.handles);
        let page = v["page"].to_string();
        assert!(page.contains("Signed in as me@example.com"), "{page}");
        assert!(page.contains("Upload to: no folder chosen yet"), "{page}");
        let up = find(&v, "Upload 1 episode to Drive").expect("the upload's button");
        assert!(up["id"].is_null());
        assert_eq!(up["why"], "Choose the folder to upload to first");

        // The folder, on a sheet; Back closes it.
        let my_drive = [
            ("Google Drive", Place::Top),
            ("My Drive", Place::Folder("root".into())),
        ];
        let anime = Entry {
            name: "Anime".into(),
            place: Place::Folder("anime".into()),
        };
        browser_for_test(&mut app.drive, &my_drive, vec![anime.clone()]);
        let v = view(&app, &mut core.handles);
        let sheet = &v["dialog"];
        assert_eq!(sheet["title"], "Choose the upload folder");
        assert!(find(sheet, "▸ Anime").is_some_and(|l| l["id"].is_string()));
        assert!(find(sheet, "‹ Back to Google Drive").is_some());
        assert_eq!(
            find(sheet, "Upload to “My Drive”").unwrap()["kind"],
            "primary"
        );
        assert!(find(sheet, "Use link").unwrap()["id"].is_null());
        command(&mut app, &mut core, Command::Back);
        assert!(app.drive.browser.is_none());
        assert!(
            matches!(app.page, Page::Playlist(_)),
            "still on the playlist"
        );

        let in_anime = [
            my_drive[0].clone(),
            my_drive[1].clone(),
            ("Anime", anime.place.clone()),
        ];
        browser_for_test(&mut app.drive, &in_anime, Vec::new());
        let v = view(&app, &mut core.handles);
        assert!(v["dialog"].to_string().contains("No folders in here."));
        press(&mut app, &mut core, "Upload to “Anime”");
        assert!(app.drive.browser.is_none());
        assert_eq!(
            app.drive.account.folder,
            Some(Folder {
                id: "anime".into(),
                path: "My Drive / Anime".into()
            })
        );
        let v = view(&app, &mut core.handles);
        assert!(
            v["page"]
                .to_string()
                .contains("Upload to: My Drive / Anime")
        );
        assert!(find(&v, "Upload 1 episode to Drive").is_some_and(|b| b["id"].is_string()));
    }

    /// With Ichioshi's own Google client built in, Google Drive on the phone
    /// is one button: signing in uses that client, nothing to set up. Your
    /// own can still be set up instead, and the build's gone back to.
    #[test]
    fn the_builds_google_client_on_the_phone() {
        let dir = tempfile::tempdir().unwrap();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let opened: Arc<Mutex<Vec<String>>> = Arc::default();
        let into = opened.clone();
        let mut app = App::create(
            rt.handle().clone(),
            dir.path().join("state"),
            Waker::new(|| {}, move |url| into.lock().unwrap().push(url.to_owned())),
        );
        app.drive.built_in = Some(OAuthClient {
            id: "42-built.apps.googleusercontent.com".into(),
            secret: "b".into(),
        });
        let mut core = Core {
            handles: Handles::default(),
            emit: Arc::new(|_, _| {}),
            rt: rt.handle().clone(),
        };
        app.perform(Action::OpenPlaylist);
        let v = view(&app, &mut core.handles);
        let drive = v["page"]["sections"][1].to_string();
        assert!(
            !drive.contains("Choose the client file…") && !drive.contains("Google Cloud"),
            "nothing to set up: {drive}"
        );
        assert!(find(&v, "Use your own Google client").is_some(), "{drive}");

        // Signing in: the browser opens Google's page for the build's client.
        press(&mut app, &mut core, "Sign in with Google");
        for _ in 0..400 {
            app.duties();
            if !opened.lock().unwrap().is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        let url = opened
            .lock()
            .unwrap()
            .first()
            .cloned()
            .expect("Google's page opened");
        let url = url::Url::parse(&url).unwrap();
        let q: std::collections::HashMap<_, _> = url.query_pairs().into_owned().collect();
        assert_eq!(q["client_id"], "42-built.apps.googleusercontent.com");
        assert!(q["redirect_uri"].starts_with("http://127.0.0.1:"), "{url}");
        let v = view(&app, &mut core.handles);
        assert!(
            v["page"]
                .to_string()
                .contains("Finish signing in in your browser")
        );
        press(&mut app, &mut core, "Cancel");
        assert!(app.drive.signing_in.is_none());

        // Your own instead: the setup, with the way back.
        press(&mut app, &mut core, "Use your own Google client");
        let v = view(&app, &mut core.handles);
        assert!(find(&v, "Choose the client file…").is_some());
        assert!(find(&v, "Use Ichioshi's client instead").is_some());
        typing(
            &mut app,
            &mut core,
            "Client ID",
            "7-mine.apps.googleusercontent.com",
        );
        typing(&mut app, &mut core, "Client secret", "m");
        press(&mut app, &mut core, "Use this client");
        assert_eq!(
            app.drive.client().map(|c| c.id.as_str()),
            Some("7-mine.apps.googleusercontent.com")
        );
        let v = view(&app, &mut core.handles);
        assert!(v["page"].to_string().contains("Client 7-mine.apps.…"));
        assert!(find(&v, "Change client file…").is_some());

        // And back to the build's.
        press(&mut app, &mut core, "Use Ichioshi's client instead");
        assert_eq!(app.drive.account.client, None);
        assert_eq!(
            app.drive.client().map(|c| c.id.as_str()),
            Some("42-built.apps.googleusercontent.com")
        );
        let v = view(&app, &mut core.handles);
        assert!(find(&v, "Use your own Google client").is_some());
    }

    /// The playlist goes up from the phone as it does from a computer: each
    /// episode a file of its own in a new dated folder, nothing zipped. While
    /// it goes, the page says which episode and how far, the More page says
    /// so, and the downloads' service is told to keep Ichioshi running (its
    /// notification saying it's uploading).
    #[test]
    fn the_playlist_goes_up_to_drive_from_the_phone() {
        use crate::gdrive::tests::endpoints;
        use crate::mock_http::{Resp, mock, reply};

        // Made first, dropped last: the mock is let go before it stops.
        let mock_rt = tokio::runtime::Runtime::new().unwrap();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let contents: Vec<Vec<u8>> = (1..=2u32)
            .map(|n| (0..300_000u32).map(|i| (i % 251 + n) as u8).collect())
            .collect();
        // Drive holds the episodes' bytes until `release` (also if the test
        // fails, so the runtime can stop).
        let release = Arc::new(AtomicBool::new(false));
        struct ReleaseOnDrop(Arc<AtomicBool>);
        impl Drop for ReleaseOnDrop {
            fn drop(&mut self) {
                self.0.store(true, Ordering::Relaxed);
            }
        }
        let _release = ReleaseOnDrop(release.clone());
        let stored = Arc::new(Mutex::new(Vec::<(Value, Vec<u8>)>::new()));
        let folders = Arc::new(Mutex::new(Vec::<Value>::new()));
        let at = Arc::new(Mutex::new(String::new()));
        let server = {
            let (release, stored, folders, at) =
                (release.clone(), stored.clone(), folders.clone(), at.clone());
            mock_rt.block_on(mock(move |req| {
                match (req.method.as_str(), req.target.split('?').next().unwrap()) {
                    ("POST", "/token") => {
                        reply(200, json!({"access_token": "at", "expires_in": 3600}))
                    }
                    ("POST", "/drive/v3/files") => {
                        let meta: Value = serde_json::from_slice(&req.body).unwrap();
                        assert_eq!(meta["parents"], json!(["anime"]));
                        let name = meta["name"].clone();
                        folders.lock().unwrap().push(meta);
                        reply(
                            200,
                            json!({"id": "dated", "name": name,
                                "webViewLink": "https://drive.google.com/drive/folders/dated"}),
                        )
                    }
                    ("POST", "/upload/drive/v3/files") => {
                        let meta: Value = serde_json::from_slice(&req.body).unwrap();
                        assert_eq!(meta["parents"], json!(["dated"]));
                        let mut stored = stored.lock().unwrap();
                        let n = stored.len();
                        stored.push((meta, Vec::new()));
                        Resp {
                            status: 200,
                            headers: vec![(
                                "Location".into(),
                                format!("{}/session/{n}", at.lock().unwrap()),
                            )],
                            body: Vec::new(),
                        }
                    }
                    ("PUT", p) if p.starts_with("/session/") => {
                        while !release.load(Ordering::Relaxed) {
                            std::thread::sleep(Duration::from_millis(20));
                        }
                        let n: usize = p["/session/".len()..].parse().unwrap();
                        let mut stored = stored.lock().unwrap();
                        stored[n].1.extend_from_slice(&req.body);
                        let name = stored[n].0["name"].clone();
                        reply(200, json!({"id": format!("f{n}"), "name": name}))
                    }
                    other => panic!("unexpected {other:?}"),
                }
            }))
        };
        *at.lock().unwrap() = server.clone();

        let mut app = App::create(
            rt.handle().clone(),
            dir.path().join("state"),
            Waker::new(|| {}, |_| {}),
        );
        let folder = Folder {
            id: "anime".into(),
            path: "My Drive / Anime".into(),
        };
        signed_in_for_test(&mut app.drive, "me@example.com", Some(folder));
        app.drive.use_endpoints_for_test(endpoints(&server));
        let episodes = dir.path().join("Episodes");
        std::fs::create_dir_all(&episodes).unwrap();
        app.playlist
            .add(contents.iter().enumerate().map(|(i, bytes)| {
                let path = episodes.join(format!("Lamp Street - 0{}.mkv", i + 1));
                std::fs::write(&path, bytes).unwrap();
                Item {
                    path,
                    title: format!("Lamp Street - 0{}", i + 1),
                }
            }));
        let mut core = Core {
            handles: Handles::default(),
            emit: Arc::new(|_, _| {}),
            rt: rt.handle().clone(),
        };
        let settle = |app: &mut App, what: &str, done: &dyn Fn(&App) -> bool| {
            for _ in 0..400 {
                app.duties();
                if done(app) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            panic!("never: {what}");
        };
        assert_eq!(super::super::downloading(&app)["active"], false);

        app.perform(Action::OpenPlaylist);
        press(&mut app, &mut core, "Upload 2 episodes to Drive");
        let going = stored.clone();
        settle(&mut app, "the first episode on its way", &|_| {
            going.lock().unwrap().len() == 1
        });
        let v = view(&app, &mut core.handles);
        let page = v["page"].to_string();
        assert!(
            page.contains("Uploading 1 of 2 · 1) Lamp Street - 01.mkv"),
            "{page}"
        );
        assert!(page.contains(r#""t":"progress""#), "{page}");
        assert!(find(&v, "Cancel").is_some_and(|b| b["id"].is_string()));
        assert!(
            find(&v, "Sign out").unwrap()["id"].is_null(),
            "not while uploading"
        );
        // Ichioshi kept running, and the notification says why.
        let told = super::super::downloading(&app);
        assert_eq!(told["active"], true);
        assert_eq!(told["upload"], true);
        assert_eq!(told["text"], "Uploading 1 of 2 to Google Drive");
        assert!(moving(&app), "the page follows it");
        // The More page says so.
        app.page = Page::Settings;
        let v = view(&app, &mut core.handles);
        let status = v["page"]["status"].to_string();
        assert!(
            status.contains("Uploading 1 of 2 to Google Drive · "),
            "{status}"
        );

        release.store(true, Ordering::Relaxed);
        settle(&mut app, "the upload done", &|a| {
            a.drive.upload_result_for_test().is_some()
        });
        let result = app.drive.upload_result_for_test().unwrap().clone();
        assert_eq!(result.map(|u| u.id), Ok("dated".to_owned()));
        let folders = folders.lock().unwrap();
        assert_eq!(folders.len(), 1, "one dated folder");
        let stamp = folders[0]["name"].as_str().unwrap();
        assert!(
            stamp.len() == 19 && stamp.as_bytes()[10] == b' ',
            "named after the date and time: {stamp}"
        );
        let stored = stored.lock().unwrap();
        let names: Vec<&str> = (stored.iter())
            .map(|f| f.0["name"].as_str().unwrap())
            .collect();
        assert_eq!(
            names,
            ["1) Lamp Street - 01.mkv", "2) Lamp Street - 02.mkv"]
        );
        for (n, (_, bytes)) in stored.iter().enumerate() {
            assert!(*bytes == contents[n], "episode {n} must arrive as itself");
        }
        let zips = walkdir(dir.path())
            .into_iter()
            .filter(|p| p.extension().is_some_and(|e| e == "zip"))
            .count();
        assert_eq!(zips, 0, "nothing is zipped");
        assert_eq!(super::super::downloading(&app)["active"], false);

        app.perform(Action::OpenPlaylist);
        let v = view(&app, &mut core.handles);
        let page = v["page"].to_string();
        assert!(page.contains("Uploaded 2 episodes to “"), "{page}");
        assert!(find(&v, "Open in Drive ↗").is_some());
        assert!(
            find(&v, "Upload 2 episodes to Drive").is_none(),
            "already up"
        );
        assert!(find(&v, "Sign out").is_some_and(|b| b["id"].is_string()));
    }

    /// Every file under `dir`.
    fn walkdir(dir: &std::path::Path) -> Vec<PathBuf> {
        let mut out = Vec::new();
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                out.extend(walkdir(&p));
            } else {
                out.push(p);
            }
        }
        out
    }
}
