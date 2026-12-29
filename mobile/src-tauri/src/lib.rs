//! Ichioshi for phones: the app's core (ichioshi, without its
//! desktop GUI) behind a web UI. The UI asks for the view and sends
//! commands; the core tells it things as events ("changed": ask for the
//! view again; "play": a video to play).

use ichioshi::{Bridge, Command};
use tauri::{Emitter, Manager};

/// What to show: the page and what's around it.
#[tauri::command]
async fn view(bridge: tauri::State<'_, Bridge>) -> Result<serde_json::Value, String> {
    bridge.view().await
}

/// Play a video in the app's player (Android): what the player says when
/// it's closed (how far it got, what next).
#[tauri::command]
async fn play(
    app: tauri::AppHandle,
    request: serde_json::Value,
) -> Result<serde_json::Value, String> {
    #[cfg(target_os = "android")]
    {
        let player = app.state::<Player>();
        player
            .0
            .run_mobile_plugin_async("play", request)
            .await
            .map_err(|e| e.to_string())
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, request);
        Err("The player is only available on the phone".into())
    }
}

/// A Windows game (a visual novel's, from GOG), run by the phone's own
/// runtime.
#[tauri::command]
async fn run_game(
    app: tauri::AppHandle,
    request: serde_json::Value,
) -> Result<serde_json::Value, String> {
    #[cfg(target_os = "android")]
    {
        let player = app.state::<Player>();
        player
            .0
            .run_mobile_plugin_async("runGame", request)
            .await
            .map_err(|e| e.to_string())
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, request);
        Err("Playing games here is only available on the phone".into())
    }
}

/// Steam on the phone: its sign-in screen (the account and its games), or
/// signing out.
#[tauri::command]
async fn steam_sign_in(app: tauri::AppHandle) -> Result<serde_json::Value, String> {
    #[cfg(target_os = "android")]
    {
        let player = app.state::<Player>();
        player
            .0
            .run_mobile_plugin_async("steamSignIn", ())
            .await
            .map_err(|e| e.to_string())
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        Err("Steam games run through the Steam app here".into())
    }
}

/// A store's own sign-in page, on the phone (MangaGamer, Johren, DLsite):
/// its session (cookies by address), or cancelled.
#[tauri::command]
async fn web_sign_in(
    app: tauri::AppHandle,
    request: serde_json::Value,
) -> Result<serde_json::Value, String> {
    #[cfg(target_os = "android")]
    {
        let player = app.state::<Player>();
        player
            .0
            .run_mobile_plugin_async("webSignIn", request)
            .await
            .map_err(|e| e.to_string())
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, request);
        Err("Signing in on a store's page is only available on the phone".into())
    }
}

#[tauri::command]
async fn steam_sign_out(app: tauri::AppHandle) -> Result<serde_json::Value, String> {
    #[cfg(target_os = "android")]
    {
        let player = app.state::<Player>();
        player
            .0
            .run_mobile_plugin_async("steamSignOut", ())
            .await
            .map_err(|e| e.to_string())
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        Ok(serde_json::Value::Null)
    }
}

/// The phone's file picker, for a series' "Add files…": what's picked is
/// copied into its folder (and said how many).
#[tauri::command]
async fn pick_files(
    app: tauri::AppHandle,
    request: serde_json::Value,
) -> Result<serde_json::Value, String> {
    #[cfg(target_os = "android")]
    {
        let player = app.state::<Player>();
        player
            .0
            .run_mobile_plugin_async("pickFiles", request)
            .await
            .map_err(|e| e.to_string())
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, request);
        Err("Choosing files is only available on the phone".into())
    }
}

/// Read a QR code with the phone's camera (Google's code scanner, which
/// needs no camera permission of the app's own): another device's pairing
/// code. `{"code": …}`, or `{"cancelled": true}`.
#[tauri::command]
async fn scan_code(app: tauri::AppHandle) -> Result<serde_json::Value, String> {
    #[cfg(target_os = "android")]
    {
        let player = app.state::<Player>();
        player
            .0
            .run_mobile_plugin_async("scanCode", ())
            .await
            .map_err(|e| e.to_string())
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        Err("Scanning is only available on the phone. Type the code instead".into())
    }
}

/// Install a downloaded update (Android): the system's installer asks, and
/// takes over.
#[tauri::command]
async fn install_update(app: tauri::AppHandle, path: String) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        let player = app.state::<Player>();
        player
            .0
            .run_mobile_plugin_async::<serde_json::Value>(
                "installApk",
                serde_json::json!({ "path": path }),
            )
            .await
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, path);
        Err("Installing updates is only available on the phone".into())
    }
}

/// Back from the first page: the app goes to the background (Android).
#[tauri::command]
async fn to_background(app: tauri::AppHandle) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        let player = app.state::<Player>();
        player
            .0
            .run_mobile_plugin_async::<serde_json::Value>("toBackground", ())
            .await
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        Ok(())
    }
}

/// A theme's bar colour ("#rrggbb"): what's behind the phone's own bars
/// (Android).
#[tauri::command]
async fn bars_color(app: tauri::AppHandle, color: String) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        let player = app.state::<Player>();
        player
            .0
            .run_mobile_plugin_async::<serde_json::Value>(
                "barsColor",
                serde_json::json!({ "color": color }),
            )
            .await
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, color);
        Ok(())
    }
}

/// The page went in or out of fullscreen (YouTube's player): on Android,
/// the whole screen (the system bars hidden, sideways), or as it was.
#[tauri::command]
async fn fullscreen(app: tauri::AppHandle, on: bool) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        let player = app.state::<Player>();
        player
            .0
            .run_mobile_plugin_async::<serde_json::Value>(
                "fullscreen",
                serde_json::json!({ "on": on }),
            )
            .await
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, on);
        Ok(())
    }
}

/// The watch party and the player, a few times a second while there's a
/// party (else now and then): what the player's doing, to the core; what
/// the party wants it to do, to the player. Not through the web UI, which
/// sleeps while the player's open.
#[cfg(target_os = "android")]
fn party_poll(app: tauri::AppHandle, bridge: Bridge) {
    use std::time::Duration;
    std::thread::Builder::new()
        .name("party-poll".into())
        .spawn(move || {
            let mut active = false;
            loop {
                std::thread::sleep(Duration::from_millis(if active { 300 } else { 1500 }));
                let player = app.state::<Player>();
                let state = if active {
                    tauri::async_runtime::block_on(
                        player
                            .0
                            .run_mobile_plugin_async::<serde_json::Value>("partyState", ()),
                    )
                    .ok()
                } else {
                    None
                };
                let Ok(said) = tauri::async_runtime::block_on(bridge.party(state)) else {
                    continue;
                };
                active = said["active"] == true;
                // The party's episode: the player opens; how far it got goes
                // to the core when it closes.
                if said["play"].is_object() {
                    play_now(app.clone(), bridge.clone(), said["play"].clone());
                }
                let control = &said["control"];
                if !control.is_null() {
                    let _ = tauri::async_runtime::block_on(
                        player.0.run_mobile_plugin_async::<serde_json::Value>(
                            "partyControl",
                            control.clone(),
                        ),
                    );
                }
            }
        })
        .expect("failed to start the party's poll");
}

/// Steam's downloads on the phone (done by the phone app's side, with
/// JavaSteam): those the core asks for started or cancelled, and how they're
/// going told back to it. Not through the web UI, which sleeps.
#[cfg(target_os = "android")]
fn steam_watch(app: tauri::AppHandle, bridge: Bridge) {
    use std::time::Duration;
    std::thread::Builder::new()
        .name("steam-watch".into())
        .spawn(move || {
            let mut active = false;
            loop {
                std::thread::sleep(Duration::from_millis(if active { 1000 } else { 2000 }));
                let player = app.state::<Player>();
                let state = if active {
                    tauri::async_runtime::block_on(
                        player
                            .0
                            .run_mobile_plugin_async::<serde_json::Value>("steamState", ()),
                    )
                    .ok()
                } else {
                    None
                };
                let Ok(said) = tauri::async_runtime::block_on(bridge.steam(state)) else {
                    continue;
                };
                active = said["active"] == true;
                for start in said["start"].as_array().into_iter().flatten() {
                    let _ = tauri::async_runtime::block_on(
                        player.0.run_mobile_plugin_async::<serde_json::Value>(
                            "steamDownload",
                            start.clone(),
                        ),
                    );
                }
                // (Your Steam playtimes, when the core wants them.)
                if said["playtime"] == true {
                    match tauri::async_runtime::block_on(
                        player
                            .0
                            .run_mobile_plugin_async::<serde_json::Value>("steamPlaytime", ()),
                    ) {
                        Ok(times) => {
                            let _ = tauri::async_runtime::block_on(bridge.steam_playtime(times));
                        }
                        Err(e) => eprintln!("Steam's playtime: {e}"),
                    }
                }
                for id in said["cancel"].as_array().into_iter().flatten() {
                    let _ = tauri::async_runtime::block_on(
                        player.0.run_mobile_plugin_async::<serde_json::Value>(
                            "steamCancel",
                            serde_json::json!({ "id": id }),
                        ),
                    );
                }
            }
        })
        .expect("failed to start Steam's watch");
}

/// While anything downloads (or the playlist goes up to Google Drive): the
/// downloads' service, so Android doesn't freeze Ichioshi once you're in
/// another app (its notification says how it's going); stopped once
/// nothing is. Asked again until it's running (Android won't start it
/// while Ichioshi's out of sight).
#[cfg(target_os = "android")]
fn downloads_watch(app: tauri::AppHandle, bridge: Bridge) {
    use std::time::Duration;
    std::thread::Builder::new()
        .name("downloads-watch".into())
        .spawn(move || {
            // What the service was last told (and it's running).
            let mut told: Option<serde_json::Value> = None;
            loop {
                std::thread::sleep(Duration::from_secs(1));
                let Ok(now) = tauri::async_runtime::block_on(bridge.downloading()) else {
                    continue;
                };
                let active = now["active"] == true;
                let was = told.as_ref().is_some_and(|t| t["active"] == true);
                if (!active && !was) || told.as_ref() == Some(&now) {
                    continue;
                }
                let player = app.state::<Player>();
                let said = tauri::async_runtime::block_on(
                    player
                        .0
                        .run_mobile_plugin_async::<serde_json::Value>("downloads", now.clone()),
                );
                match said {
                    Ok(r) if r["running"] == true || !active => told = Some(now),
                    // Not started: asked again.
                    Ok(_) => told = None,
                    Err(e) => {
                        tracing::warn!("the downloads' service: {e}");
                        told = None;
                    }
                }
            }
        })
        .expect("failed to start the downloads' watch");
}

/// Play in the phone's player; how far it got (and what next) goes
/// straight to the core when it closes. Not through the web UI, which
/// sleeps while the player's open, or while it's in picture in picture
/// over other apps, where the next episode then plays on.
#[cfg(target_os = "android")]
fn play_now(app: tauri::AppHandle, bridge: Bridge, request: serde_json::Value) {
    tauri::async_runtime::spawn(async move {
        let player = app.state::<Player>();
        let r = match player
            .0
            .run_mobile_plugin_async::<serde_json::Value>("play", request.clone())
            .await
        {
            Ok(r) => r,
            Err(e) => {
                let _ = app.emit("note", e.to_string());
                return;
            }
        };
        if let Some(error) = r["error"].as_str() {
            let _ = app.emit("note", error);
        }
        let played = serde_json::json!({
            "do": "played",
            "id": request["id"],
            "episode": request["episode"],
            "position": r["position"].as_f64().unwrap_or(0.0),
            "duration": r["duration"].as_f64().unwrap_or(0.0),
            "then": r["then"],
            "ended": r["ended"] == true,
        });
        if let Ok(c) = serde_json::from_value::<Command>(played) {
            let _ = bridge.command(c).await;
        }
    });
}

/// The phone's player (PlayerPlugin, in the Android project).
#[cfg(target_os = "android")]
struct Player(tauri::plugin::PluginHandle<tauri::Wry>);

fn player_plugin() -> tauri::plugin::TauriPlugin<tauri::Wry> {
    tauri::plugin::Builder::new("player")
        .setup(|_app, _api| {
            #[cfg(target_os = "android")]
            {
                let handle = _api.register_android_plugin("app.ichioshi", "PlayerPlugin")?;
                _app.manage(Player(handle));
            }
            Ok(())
        })
        .build()
}

/// Do something; what the app says back.
#[tauri::command]
async fn command(
    bridge: tauri::State<'_, Bridge>,
    command: Command,
) -> Result<serde_json::Value, String> {
    bridge.command(command).await
}

/// Android: the core's log and panics go to logcat (tag "Ichioshi").
#[cfg(target_os = "android")]
fn log_to_logcat() {
    use std::ffi::{CString, c_char, c_int};
    #[link(name = "log")]
    unsafe extern "C" {
        fn __android_log_write(prio: c_int, tag: *const c_char, text: *const c_char) -> c_int;
    }
    fn write(text: &str) {
        if let Ok(text) = CString::new(text.replace('\0', " ")) {
            // SAFETY: both strings are NUL-terminated and outlive the call.
            unsafe {
                __android_log_write(4, c"Ichioshi".as_ptr(), text.as_ptr());
            }
        }
    }
    struct Logcat;
    impl std::io::Write for Logcat {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            write(String::from_utf8_lossy(buf).trim_end());
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let _ = tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::new("warn"))
        .with_ansi(false)
        .without_time()
        .with_writer(|| Logcat)
        .try_init();
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        write(&format!("panic: {info}"));
        default(info);
    }));
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    #[cfg(target_os = "android")]
    log_to_logcat();
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(player_plugin())
        // The manga reader's pages ("pages" addresses: a chapter's page the
        // core registered, nothing else).
        .register_asynchronous_uri_scheme_protocol("pages", |ctx, request, responder| {
            let bridge = ctx
                .app_handle()
                .try_state::<Bridge>()
                .map(|b| b.inner().clone());
            let path = request.uri().path().to_owned();
            tauri::async_runtime::spawn(async move {
                let page = match bridge {
                    Some(b) => b.page(&path).await,
                    None => Err("the app is starting".to_owned()),
                };
                let response = match page {
                    Ok((bytes, mime)) => tauri::http::Response::builder()
                        .header("Content-Type", mime)
                        .header("Cache-Control", "max-age=3600")
                        .body(bytes),
                    Err(e) => tauri::http::Response::builder()
                        .status(404)
                        .header("Content-Type", "text/plain")
                        .body(e.into_bytes()),
                };
                if let Ok(r) = response {
                    responder.respond(r);
                }
            });
        })
        .setup(|app| {
            let state_dir = state_dir(app)?;
            let events = app.handle().clone();
            let opener = app.handle().clone();
            // (The core, once it's started: what to play goes to the player.)
            let core: std::sync::Arc<std::sync::OnceLock<Bridge>> = Default::default();
            let for_play = core.clone();
            let bridge = Bridge::start(
                state_dir,
                move |name, payload| {
                    // Android: what to play goes straight to the player.
                    #[cfg(target_os = "android")]
                    if name == "play"
                        && let Some(bridge) = for_play.get()
                    {
                        play_now(events.clone(), bridge.clone(), payload);
                        return;
                    }
                    let _ = &for_play;
                    let _ = events.emit(name, payload);
                },
                move |url| {
                    use tauri_plugin_opener::OpenerExt;
                    let _ = opener.opener().open_url(url, None::<&str>);
                },
            );
            let _ = core.set(bridge.clone());
            // (Stores whose bot check turns away all but a browser: read in
            // the phone's web view, BrowserRead.)
            #[cfg(target_os = "android")]
            {
                let handle = app.handle().clone();
                ichioshi::set_browser(move |ask| {
                    let handle = handle.clone();
                    Box::pin(async move {
                        let Some(player) = handle.try_state::<Player>() else {
                            return Err("the phone's browser isn't ready".to_owned());
                        };
                        player
                            .0
                            .run_mobile_plugin_async::<ichioshi::Browsed>("webRead", ask)
                            .await
                            .map_err(|e| e.to_string())
                    })
                });
            }
            #[cfg(target_os = "android")]
            party_poll(app.handle().clone(), bridge.clone());
            #[cfg(target_os = "android")]
            downloads_watch(app.handle().clone(), bridge.clone());
            #[cfg(target_os = "android")]
            steam_watch(app.handle().clone(), bridge.clone());
            app.manage(bridge);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            view,
            command,
            play,
            run_game,
            steam_sign_in,
            steam_sign_out,
            install_update,
            pick_files,
            scan_code,
            web_sign_in,
            to_background,
            fullscreen,
            bars_color
        ])
        .run(tauri::generate_context!())
        .expect("error while running Ichioshi");
}

/// Where the app keeps its state; on Android, also where the library and
/// downloads go (the Ichioshi folder at the top of the shared storage, kept
/// out of the gallery, given All files access; Download/Ichioshi, where it
/// was, until then) and where
/// servers' certificates are checked against.
fn state_dir(app: &tauri::App) -> Result<std::path::PathBuf, Box<dyn std::error::Error>> {
    let dir = app.path().app_data_dir()?;
    // Android: in the app's files folder, where the earlier app (iced)
    // kept its settings and library, so they carry over.
    #[cfg(target_os = "android")]
    let dir = dir.join("files");
    std::fs::create_dir_all(&dir)?;
    #[cfg(target_os = "android")]
    {
        use ichioshi::phone_storage::{Moved, Prepared, prepare};
        let storage = std::path::PathBuf::from(
            std::env::var_os("EXTERNAL_STORAGE").unwrap_or_else(|| "/storage/emulated/0".into()),
        );
        // (/sdcard is a link: the real path, which MediaStore uses.)
        let storage = std::fs::canonicalize(&storage).unwrap_or(storage);
        let Prepared {
            folders,
            moved,
            rescan,
            needs_access,
        } = prepare(&storage, &dir);
        if needs_access {
            tracing::warn!("no All files access: the library's in Download/Ichioshi");
        }
        match moved {
            Moved::Failed(why) => {
                tracing::warn!("the library stays where it was for now: {why}")
            }
            Moved::Done { state_files } => tracing::warn!(
                "the library moved to {} ({state_files} state files changed)",
                folders.root.display()
            ),
            Moved::Nothing => {}
        }
        // SAFETY: before the core (and its threads) start.
        unsafe {
            std::env::set_var("ICHIOSHI_LIBRARY_DIR", &folders.anime);
            std::env::set_var("ICHIOSHI_MANGA_DIR", &folders.manga);
            std::env::set_var("ICHIOSHI_DOWNLOAD_DIR", &folders.downloads);
            // Android 14 and later keep the CAs in Conscrypt's module.
            std::env::set_var(
                "SSL_CERT_DIR",
                "/apex/com.android.conscrypt/cacerts:/system/etc/security/cacerts",
            );
        }
        // Just hidden (or files just moved in): Android's media store looks
        // again, so the gallery forgets what it showed from there.
        if let Some(root) = rescan {
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let scanned = handle
                    .state::<Player>()
                    .0
                    .run_mobile_plugin_async::<serde_json::Value>(
                        "scanFolder",
                        serde_json::json!({ "path": root.display().to_string() }),
                    )
                    .await;
                if let Err(e) = scanned {
                    tracing::warn!("the media store's look at {}: {e}", root.display());
                }
            });
        }
    }
    Ok(dir)
}
