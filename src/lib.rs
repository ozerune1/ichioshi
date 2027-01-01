//! Ichioshi (イチオシ, "top pick"): find the best releases of anime (SeaDex, Nyaa), download them
//! (BitTorrent, debrid services, Usenet) into a library on this computer or
//! on your own servers (Sonarr, Radarr, Jellyfin), and watch them.
//!
//! The desktop app (the `gui` feature, iced) runs `desktop_main`. The phone
//! app (mobile/, Tauri) builds this without the GUI and runs the core
//! through [`Bridge`].

// Android has no player of its own (videos open in a player app): the
// player's messages and settings go unused there; and without the GUI
// (the phone app, mobile/, has its own), parts of the core it alone uses.
#![cfg_attr(
    any(target_os = "android", not(feature = "gui")),
    allow(dead_code, unused_imports)
)]

mod aniskip;
mod app;

pub use app::bridge::{Bridge, Command};
pub use web_sign_in::{Browse, Browsed, set_browser};
mod browse;
/// Controllers: the controller UI's settings, and what kind each is.
mod controller;
mod covers;
/// MPEG-DASH manifests (hstream.moe's).
mod dash;
mod ddl;
mod debrid;
mod discuss;
mod engine;
mod fallback;
/// Joining fragmented MP4 video and audio into one file.
mod fmp4;
mod fsutil;
mod gdrive;
/// The graphics card's driver: NVIDIA's, updated and not yet running.
mod gpu;
#[cfg(all(feature = "gui", not(target_os = "android")))]
mod gst_video;
/// HLS streams downloaded into one file (MPEG-TS remuxed into MP4).
mod hls;
/// hstream.moe: 18+ anime as DASH video and audio, joined into one file.
mod hstream;
mod library;
#[cfg(test)]
mod live_tests;
mod look;
mod manga;
mod mangadex;
mod media;
mod mkv;
#[cfg(test)]
mod mock_http;
mod net;
mod numbering;
mod nyaa;
/// 18+ anime as single MP4s (a fallback source).
mod ohentai;
mod pairing;
mod party;
mod party_seed;
pub mod phone_storage;
mod pick;
mod player;
mod playlist;
mod prefs;
mod reanime;
mod remux;
mod seadex;
mod sealed;
mod servers;
/// Subtitle files beside a video, read as tracks.
mod sidecar;
/// More 18+ streaming sites: hanime.tv, oppai.stream, hentaihaven.com,
/// hentaimama.io, hanime.red (as the hanime-plugin for yt-dlp reads them).
mod sites;
mod storage;
/// Downloading 18+ anime from streaming sites (hstream.moe, ohentai.org, and
/// [`sites`]).
mod streams;
mod sub_size;
mod subs;
#[cfg(test)]
mod subs_check;
mod tiers;
mod title;
/// TokyoTosho's "Hentai (Anime)" torrents (with Sukebei, for 18+ anime).
mod tokyotosho;
mod tracking;
mod update;
mod usenet;
mod vn;
mod vpn;
/// Signing in to a store on its own page (its session's cookies).
mod web_sign_in;
mod ytdlp;

#[cfg(feature = "gui")]
use std::time::Duration;

#[cfg(feature = "gui")]
use tracing_subscriber::EnvFilter;

#[cfg(all(feature = "gui", target_os = "android"))]
mod android;

/// Where GStreamer's plugins are when the app is bundled with them:
/// `lib/gstreamer-1.0` and its plugin scanner next to the executable
/// (Windows), or in the app bundle's Contents/Resources/GStreamer (macOS:
/// the parts of GStreamer.framework's Versions/1.0 it uses); its plugin
/// cache goes in the app's own folder.
#[cfg(all(feature = "gui", not(target_os = "android")))]
fn use_bundled_gstreamer(state_dir: &std::path::Path) {
    let Some(exe_dir) = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(std::path::Path::to_path_buf))
    else {
        return;
    };
    let framework = exe_dir
        .parent()
        .map(|contents| contents.join("Resources").join("GStreamer"));
    let Some(dir) = [Some(exe_dir), framework]
        .into_iter()
        .flatten()
        .find(|d| d.join("lib").join("gstreamer-1.0").is_dir())
    else {
        return;
    };
    let plugins = dir.join("lib").join("gstreamer-1.0");
    // SAFETY: still single-threaded: nothing else reads the environment yet.
    unsafe {
        std::env::set_var("GST_PLUGIN_SYSTEM_PATH_1_0", &plugins);
        std::env::set_var("GST_PLUGIN_PATH_1_0", &plugins);
        let scanner = dir
            .join("libexec")
            .join("gstreamer-1.0")
            .join(if cfg!(windows) {
                "gst-plugin-scanner.exe"
            } else {
                "gst-plugin-scanner"
            });
        if scanner.is_file() {
            std::env::set_var("GST_PLUGIN_SCANNER_1_0", scanner);
        }
        std::env::set_var("GST_REGISTRY_1_0", state_dir.join("gstreamer-registry.bin"));
        // HTTPS for streams (GLib's TLS module), and fonts for libass.
        let gio = dir.join("lib").join("gio").join("modules");
        if gio.is_dir() {
            std::env::set_var("GIO_MODULE_DIR", gio);
        }
        let fonts = dir.join("etc").join("fonts");
        if fonts.is_dir() {
            std::env::set_var("FONTCONFIG_PATH", fonts);
        }
    }
}

/// Play a video (a file, or an http:// or https:// address, as streams
/// from a server play) to its end through playbin, showing and sounding
/// nothing.
#[cfg(all(feature = "gui", not(target_os = "android")))]
fn play_through(video: &std::path::Path) -> Result<(), String> {
    use gstreamer::prelude::*;
    let named = video.to_string_lossy();
    let uri = if named.starts_with("http://") || named.starts_with("https://") {
        named.into_owned()
    } else {
        gst_video::file_uri(video).map_err(|e| e.to_string())?
    };
    let sink = |name| {
        gstreamer::ElementFactory::make("fakesink")
            .property("sync", false)
            .name(name)
            .build()
            .map_err(|e| e.to_string())
    };
    let playbin = gstreamer::ElementFactory::make("playbin")
        .property("uri", uri)
        .property("video-sink", sink("v")?)
        .property("audio-sink", sink("a")?)
        .build()
        .map_err(|e| e.to_string())?;
    playbin
        .set_state(gstreamer::State::Playing)
        .map_err(|e| e.to_string())?;
    let bus = playbin.bus().ok_or("no bus")?;
    let result = match bus.timed_pop_filtered(
        gstreamer::ClockTime::from_seconds(30),
        &[gstreamer::MessageType::Eos, gstreamer::MessageType::Error],
    ) {
        Some(m) => match m.view() {
            gstreamer::MessageView::Eos(_) => Ok(()),
            gstreamer::MessageView::Error(e) => Err(e.error().to_string()),
            _ => Err("?".into()),
        },
        None => Err("it didn't finish in 30 s".into()),
    };
    let _ = playbin.set_state(gstreamer::State::Null);
    result
}

/// `--self-test <file> [video]`: whether what playing needs is there (GStreamer,
/// its plugins, libass), written to the file; for checking a build where
/// no window can open (Windows builds, under Wine). The video may be an
/// http:// address, as streams from a server are.
#[cfg(all(feature = "gui", not(target_os = "android")))]
fn self_test(out: &std::path::Path, video: Option<&std::path::Path>) -> bool {
    let mut lines = Vec::new();
    let mut ok = true;
    match gstreamer::init() {
        Ok(()) => lines.push(format!("gstreamer {}", gstreamer::version_string())),
        Err(e) => {
            lines.push(format!("gstreamer FAILED: {e}"));
            ok = false;
        }
    }
    for element in [
        "playbin",
        "appsink",
        "matroskademux",
        "qtdemux",
        "souphttpsrc",
        "avdec_h264",
        "avdec_h265",
        "avdec_aac",
        "avdec_flac",
        "opusdec",
        "videoconvert",
        "videoscale",
        "audioconvert",
        "audioresample",
        "autoaudiosink",
        // Draws image subtitles (PGS, VobSub).
        "dvdspu",
        // Keeps voices' pitch at other speeds.
        "scaletempo",
    ] {
        let found = gstreamer::ElementFactory::find(element).is_some();
        ok &= found;
        lines.push(format!(
            "{element} {}",
            if found { "ok" } else { "MISSING" }
        ));
    }
    let ass = subs::available();
    ok &= ass;
    lines.push(format!("libass {}", if ass { "ok" } else { "MISSING" }));
    // libass draws a line (in the app's own font).
    if ass {
        let drawn = (|| {
            let fonts = mkv::TextSubtitles {
                tracks: Default::default(),
                fonts: vec![("Inter-Regular.ttf".into(), app::gui::FONTS[0].to_vec())],
            };
            let mut r = subs::Renderer::new(&fonts).ok()?;
            let track = mkv::SubTrack {
                codec_id: "S_TEXT/UTF8".into(),
                codec_private: Vec::new(),
                events: vec![mkv::SubEvent {
                    start_ms: 0,
                    duration_ms: 5000,
                    data: b"Subtitles work".to_vec(),
                }],
            };
            r.set_track(Some(&track), (1280, 720), subs::VideoMatrix::Bt709);
            match r.draw(1000, (1280, 720), 0.0) {
                subs::Drawn::Image(rgba) => Some(rgba.chunks(4).filter(|p| p[3] > 0).count()),
                _ => None,
            }
        })();
        let drew = drawn.is_some_and(|n| n > 500);
        ok &= drew;
        lines.push(match drawn {
            Some(n) if drew => format!("libass draws ok ({n} pixels)"),
            _ => "libass draws NOTHING".into(),
        });
    }
    // The watch party's connection (iroh), between two ends on this machine.
    // SAFETY: before any other thread is started.
    unsafe { std::env::set_var("ICHIOSHI_PARTY_LOCAL", "1") };
    let party = tokio::runtime::Runtime::new()
        .map_err(anyhow::Error::from)
        .and_then(|rt| rt.block_on(party::loopback()));
    ok &= party.is_ok();
    lines.push(match party {
        Ok(()) => "watch party connection ok".into(),
        Err(e) => format!("watch party connection FAILED: {e:#}"),
    });
    // yt-dlp, which comes with it (anime trailers): it runs.
    let ytdlp = ytdlp::bundled()
        .ok_or_else(|| format!("{} isn't beside the program", ytdlp::BUNDLED))
        .and_then(|exe| {
            let out = std::process::Command::new(&exe)
                .arg("--version")
                .output()
                .map_err(|e| e.to_string())?;
            let said = String::from_utf8_lossy(&out.stdout).trim().to_owned();
            if out.status.success() && !said.is_empty() {
                Ok(said)
            } else {
                Err(format!("it stopped ({})", out.status))
            }
        });
    ok &= ytdlp.is_ok();
    lines.push(match ytdlp {
        Ok(v) => format!("yt-dlp {v} ok"),
        Err(e) => format!("yt-dlp FAILED: {e}"),
    });
    // A video plays through (to nowhere).
    if let Some(video) = video {
        let played = play_through(video);
        ok &= played.is_ok();
        lines.push(match played {
            Ok(()) => format!("played {} ok", video.display()),
            Err(e) => format!("playing {} FAILED: {e}", video.display()),
        });
    }
    lines.push(if ok {
        "all ok".into()
    } else {
        "PROBLEMS".into()
    });
    let _ = std::fs::write(out, lines.join("\n") + "\n");
    ok
}

/// The app's folder in `data` (settings, sign-ins, caches): `ichioshi`.
/// The app was called SeaDex Downloader before, and kept it in
/// `seadex-downloader`: that folder is moved here the first time.
#[cfg(all(feature = "gui", not(target_os = "android")))]
fn state_dir_moved(data: &std::path::Path) -> std::path::PathBuf {
    let dir = data.join("ichioshi");
    let old = data.join("seadex-downloader");
    if !dir.exists()
        && old.is_dir()
        && let Err(e) = std::fs::rename(&old, &dir)
    {
        eprintln!("couldn't move {} to {}: {e}", old.display(), dir.display());
        return old;
    }
    dir
}

/// The desktop app (Linux, Windows). `--self-test` checks a build,
/// `--version` says which this is, and `--update` updates it without the
/// window; `--install-update <folder>` is how an update (Windows) puts
/// itself in place once the app has closed, and `--install-package <file>`
/// how one installed by a Linux package does. `--play-vn <id>`: a visual
/// novel's game played, Ichioshi closing after (how Steam starts one added
/// to its library).
#[cfg(all(feature = "gui", not(target_os = "android")))]
pub fn desktop_main() {
    let args: Vec<String> = std::env::args().collect();
    let flag = |name: &str| args.iter().any(|a| a == name);
    if flag("--version") {
        println!("Ichioshi {}", update::Version::current());
        return;
    }
    if let Some(i) = args.iter().position(|a| a == "--self-test") {
        let out = args.get(i + 1).map_or("self-test.txt", String::as_str);
        let video = args.get(i + 2).map(std::path::Path::new);
        let state = std::env::temp_dir().join("ichioshi-self-test");
        use_bundled_gstreamer(&state);
        let ok = self_test(std::path::Path::new(out), video);
        std::process::exit(if ok { 0 } else { 1 });
    }
    let state_dir = std::env::var_os("ICHIOSHI_STATE_DIR").map_or_else(
        || state_dir_moved(&dirs::data_dir().unwrap_or_else(std::env::temp_dir)),
        std::path::PathBuf::from,
    );
    if let Some(i) = args.iter().position(|a| a == "--install-update") {
        let Some(folder) = args.get(i + 1).map(std::path::Path::new) else {
            std::process::exit(2);
        };
        let start = !flag("--no-start");
        let pid = args
            .iter()
            .position(|a| a == "--wait-pid")
            .and_then(|i| args.get(i + 1))
            .and_then(|p| p.parse().ok());
        if let Err(e) = update::finish_install(folder, start, pid) {
            // The app says why when it next starts.
            let why = format!("{e:#}");
            eprintln!("{why}");
            let _ = std::fs::write(state_dir.join("update").join(update::FAILED), why);
            if start {
                let _ = std::process::Command::new(update::program_in(folder)).spawn();
            }
            std::process::exit(1);
        }
        return;
    }
    if let Some(i) = args.iter().position(|a| a == "--install-package") {
        let Some(file) = args.get(i + 1).map(std::path::Path::new) else {
            std::process::exit(2);
        };
        // Where the program is, before the package manager replaces it.
        let exe = std::env::current_exe();
        let installed = update::install_package(file);
        if let Err(e) = &installed {
            // The app says why when it starts again.
            let why = format!("{e:#}");
            eprintln!("{why}");
            let _ = std::fs::write(state_dir.join("update").join(update::FAILED), why);
        }
        if !flag("--no-start")
            && let Ok(exe) = exe
        {
            let _ = std::process::Command::new(exe).spawn();
        }
        std::process::exit(if installed.is_ok() { 0 } else { 1 });
    }
    if flag("--update") {
        if let Err(e) = update::update_now(&state_dir) {
            eprintln!("Couldn't update: {e:#}");
            std::process::exit(1);
        }
        return;
    }
    // Before any other thread starts.
    use_bundled_gstreamer(&state_dir);
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("warn")),
        )
        .init();

    // librqbit and the HTTP requests run here; the GUI owns the main thread.
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("failed to start the tokio runtime");
    let play_vn = args
        .iter()
        .position(|a| a == "--play-vn")
        .and_then(|i| args.get(i + 1))
        .and_then(|id| id.parse().ok());
    if let Err(e) = app::gui::run(runtime.handle().clone(), state_dir, play_vn) {
        eprintln!("{e}");
    }
    runtime.shutdown_timeout(Duration::from_secs(2));
    // An update put in place starts now, with this one gone.
    let start = update::AFTER_EXIT.lock().ok().and_then(|mut s| s.take());
    if let Some(mut start) = start
        && let Err(e) = start.spawn()
    {
        eprintln!("couldn't start the update: {e}");
    }
}

/// Android starts the app here (NativeActivity): its state goes in the
/// app's own folder; the window is the activity's.
#[cfg(all(feature = "gui", target_os = "android"))]
#[unsafe(no_mangle)]
fn android_main(app: iced_winit::android::AndroidApp) {
    android::start_logging();
    let state_dir = app
        .internal_data_path()
        .unwrap_or_else(|| std::path::PathBuf::from("/data/local/tmp/ichioshi"));
    // The library and downloads: in the Ichioshi folder at the top of the
    // phone's shared storage, kept out of the gallery (given All files
    // access; until then Download/Ichioshi, where it was). (/sdcard is a
    // link: the real path, which MediaStore uses.)
    let storage = std::env::var_os("EXTERNAL_STORAGE")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| "/storage/emulated/0".into());
    let storage = std::fs::canonicalize(&storage).unwrap_or(storage);
    let phone_storage::Prepared { folders, moved, .. } =
        phone_storage::prepare(&storage, &state_dir);
    if let phone_storage::Moved::Failed(why) = &moved {
        tracing::warn!("the library stays where it was for now: {why}");
    }
    // SAFETY: nothing else runs yet.
    unsafe {
        std::env::set_var("ICHIOSHI_LIBRARY_DIR", &folders.anime);
        std::env::set_var("ICHIOSHI_MANGA_DIR", &folders.manga);
        std::env::set_var("ICHIOSHI_DOWNLOAD_DIR", &folders.downloads);
        // Servers' certificates are checked against the phone's own CAs
        // (Android 14 and later keep them in Conscrypt's module).
        std::env::set_var(
            "SSL_CERT_DIR",
            "/apex/com.android.conscrypt/cacerts:/system/etc/security/cacerts",
        );
    }
    android::keep(&app);
    iced_winit::android::set_app(app);
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("failed to start the tokio runtime");
    if let Err(e) = app::gui::run(runtime.handle().clone(), state_dir, None) {
        tracing::error!("{e}");
    }
    runtime.shutdown_timeout(Duration::from_secs(2));
}

#[cfg(all(test, feature = "gui", not(target_os = "android")))]
mod state_dir_tests {
    use super::state_dir_moved;

    fn temp(name: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("ichioshi-state-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// SeaDex Downloader's folder becomes Ichioshi's, with what's in it.
    #[test]
    fn the_old_folder_is_moved() {
        let data = temp("moved");
        std::fs::create_dir(data.join("seadex-downloader")).unwrap();
        std::fs::write(data.join("seadex-downloader/app.ron"), "()").unwrap();
        let dir = state_dir_moved(&data);
        assert_eq!(dir, data.join("ichioshi"));
        assert_eq!(std::fs::read_to_string(dir.join("app.ron")).unwrap(), "()");
        assert!(!data.join("seadex-downloader").exists());
        // Once moved, it stays put.
        assert_eq!(state_dir_moved(&data), dir);
        std::fs::remove_dir_all(&data).unwrap();
    }

    /// With both folders there, Ichioshi's is used and the old one left be.
    #[test]
    fn the_new_folder_wins() {
        let data = temp("both");
        std::fs::create_dir(data.join("seadex-downloader")).unwrap();
        std::fs::create_dir(data.join("ichioshi")).unwrap();
        assert_eq!(state_dir_moved(&data), data.join("ichioshi"));
        assert!(data.join("seadex-downloader").exists());
        std::fs::remove_dir_all(&data).unwrap();
    }
}
