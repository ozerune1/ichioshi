//! The app end to end, through the GUI: searching, downloading (torrents,
//! a debrid service, Usenet, behind a VPN), the library, remuxing, the
//! playlist and Google Drive, and your lists. Background work really runs;
//! the sites it talks to are mocked (or live, where a test says so).
//!
//!     LIVE_TEST_DIR=/some/scratch/dir cargo test flows -- --ignored

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use iced_test::selector::{Candidate, Selector};

use super::tests::*;
use super::*;
use crate::app::{AnimePage, EngineState, Origin};

const FRIEREN: u64 = 154587;

/// The app with its state under `base`, and the library and downloads in
/// `base/downloads` (never the real ones); a tall window, so whole pages
/// can be clicked.
fn app_harness(base: &Path) -> Harness {
    set_size(1440.0, 4000.0);
    let h = harness(base, &base.join("state"));
    let mut h = h;
    h.app.settings.library_dir = base.join("downloads");
    h.app.settings.download_dir = base.join("downloads");
    h
}

/// Wait for `done`, then a few more turns so pages settle.
fn wait_until(h: &mut Harness, what: &str, done: impl Fn(&Gui) -> bool) {
    wait(h, what, done);
    for _ in 0..5 {
        let _ = h.update(Message::Tick);
    }
}

fn save(h: &Harness, dir: &Path, name: &str) {
    snapshot(h, &dir.join(name));
}

fn dir(name: &str) -> (tempfile::TempDir, PathBuf) {
    let base = tempfile::tempdir().unwrap();
    let out = screens_dir(base.path(), name);
    (base, out)
}

/// Nyaa's searches go to a stand-in while it's kept (then back).
struct NyaaAt;

impl NyaaAt {
    fn new(server: &str) -> Self {
        *crate::nyaa::SEARCH_BASE.lock().unwrap() = Some(format!("{server}/nyaa"));
        NyaaAt
    }
}

impl Drop for NyaaAt {
    fn drop(&mut self) {
        *crate::nyaa::SEARCH_BASE.lock().unwrap() = None;
    }
}

/// How many widgets show `label`.
fn count(h: &Gui, label: &str) -> usize {
    let n = Arc::new(AtomicUsize::new(0));
    let (counter, l) = (n.clone(), label.to_owned());
    let _ = simulator(h).find(move |c: Candidate<'_>| -> Option<()> {
        if Selector::select(&mut l.as_str(), c).is_some() {
            counter.fetch_add(1, Ordering::Relaxed);
        }
        None
    });
    n.load(Ordering::Relaxed)
}

/// The anime page has read its release's files.
fn has_release(g: &Gui) -> bool {
    matches!(&g.app.page, Page::Anime(ap)
        if matches!(g.app.coverage(ap), crate::app::library_ui::Coverage::Batch { .. }))
}

/// AniList (details) and Kitsu (episode titles) answers for the mocks:
/// three untitled episodes, finished.
fn details_reply(req: &crate::mock_http::Req) -> Option<crate::mock_http::Resp> {
    use crate::mock_http::reply;
    use serde_json::json;
    let path = req.target.split('?').next().unwrap();
    if path.starts_with("/kitsu") {
        return Some(reply(200, json!({"data": [], "included": []})));
    }
    (path == "/anilist").then(|| {
        reply(
            200,
            json!({"data": {"Media": {"status": "FINISHED", "format": "TV", "episodes": 3,
                "genres": ["Comedy"], "studios": {"nodes": []}, "startDate": {}, "endDate": {}}}}),
        )
    })
}

/// Point AniList and Kitsu at `server` until dropped.
struct DetailsMocked;

impl DetailsMocked {
    fn at(server: &str) -> Self {
        *crate::seadex::ANILIST_BASE.lock().unwrap() = Some(format!("{server}/anilist"));
        *crate::seadex::KITSU_BASE.lock().unwrap() = Some(format!("{server}/kitsu"));
        DetailsMocked
    }
}

impl Drop for DetailsMocked {
    fn drop(&mut self) {
        *crate::seadex::ANILIST_BASE.lock().unwrap() = None;
        *crate::seadex::KITSU_BASE.lock().unwrap() = None;
    }
}

/// Nyaa's downloads go to the real site again when dropped.
struct ResetNyaa;

impl Drop for ResetNyaa {
    fn drop(&mut self) {
        *crate::nyaa::DOWNLOAD_BASE.lock().unwrap() = None;
    }
}

/// An anime on a page, with SeaDex's pick being `release` (or nothing).
fn anime_page(id: u64, episodes: u32, release: Option<crate::seadex::Release>) -> Page {
    use crate::seadex::{Anime, Entry};
    Page::Anime(AnimePage {
        back: None,
        anime: Anime {
            anilist_id: id,
            title: "Show".into(),
            alt_title: None,
            romaji: None,
            english: Some("Show".into()),
            format: Some("TV".into()),
            year: Some(2026),
            episodes: Some(episodes),
            cover_small: None,
            cover_large: None,
            entry: release.map(|r| Entry {
                notes: String::new(),
                incomplete: false,
                theoretical_best: String::new(),
                releases: vec![r],
            }),
            adult: false,
        },
        chosen: Some(0),
        nyaa: None,
        origin: crate::app::Origin::Results,
        entry_loading: false,
    })
}

fn remux_state(g: &Gui) -> Option<(bool, Option<String>, Option<crate::remux::TrackSig>)> {
    match &g.app.page {
        Page::Remux(rp) => Some((
            rp.analysis.is_some(),
            rp.audio_lang.clone(),
            rp.subs.clone(),
        )),
        _ => None,
    }
}

/// Remux three episodes (choosing tracks), add them to the playlist,
/// reorder it and export it as a dated zip.
#[test]
#[ignore = "needs ffmpeg and mkvmerge; renders screenshots"]
fn remuxes_and_exports() {
    let _net = crate::mock_http::real();
    use crate::engine::SeriesFiles;
    use crate::library::AnimeRef;
    use crate::remux::Kind;

    let (base, out) = dir("remux-screens");
    let base = base.path();
    let mut h = app_harness(base);
    wait_until(&mut h, "engine", |g| {
        matches!(g.app.engine, EngineState::Ready(_))
    });
    let files = crate::remux::make_test_series(&base.join("series"), 3);
    let series = SeriesFiles {
        name: "[Group] Show (1080p)".into(),
        files,
        not_ready: 1,
        info_hashes: vec![],
    };
    let anime = AnimeRef {
        anilist_id: FRIEREN,
        english: Some("Frieren: Beyond Journey’s End".into()),
        romaji: Some("Sousou no Frieren".into()),
    };
    h.app.open_remux_series(series, Some(anime));
    wait_until(&mut h, "tracks", |g| {
        remux_state(g).is_some_and(|(loaded, _, _)| loaded)
    });
    wait_until(
        &mut h,
        "subtitle samples",
        |g| matches!(&g.app.page, Page::Remux(rp) if !rp.samples.is_empty()),
    );
    let (_, audio, subs) = remux_state(&h).unwrap();
    assert_eq!(audio.as_deref(), Some("jpn"));
    assert_eq!(subs.unwrap().name, "English (Full)");
    save(&h, &out, "1-remux-defaults");

    // Switching to the English dub suggests signs-only subtitles.
    send(
        &mut h,
        [super::remux::pick_language(Kind::Audio, Some("eng".into()))],
    );
    wait_until(&mut h, "dub defaults", |g| {
        remux_state(g).is_some_and(|(_, l, _)| l.as_deref() == Some("eng"))
    });
    let (_, _, subs) = remux_state(&h).unwrap();
    assert_eq!(subs.unwrap().name, "English (Signs)");
    save(&h, &out, "2-remux-dub");

    // Back to Japanese with full subtitles, and remux.
    if let Page::Remux(rp) = &mut h.app.page {
        let analysis = rp.analysis.clone().unwrap();
        rp.audio_lang = Some("jpn".into());
        rp.audio = analysis.default_candidate(Kind::Audio, "jpn", None);
        rp.subs = analysis.default_candidate(Kind::Subtitles, "eng", Some("jpn"));
    }
    click(&mut h, "Remux 3 episodes");
    wait_until(
        &mut h,
        "remux",
        |g| matches!(&g.app.page, Page::Remux(rp) if rp.run.as_ref().is_some_and(|r| r.finished)),
    );
    save(&h, &out, "3-remux-done");
    let made_dir = base
        .join("downloads")
        .join("Remuxed")
        .join("Frieren: Beyond Journey’s End");
    let mut made: Vec<String> = std::fs::read_dir(&made_dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    made.sort();
    assert_eq!(
        made,
        [
            "Frieren: Beyond Journey’s End - 01.mkv",
            "Frieren: Beyond Journey’s End - 02.mkv",
            "Frieren: Beyond Journey’s End - 03.mkv",
        ]
    );

    // Into the playlist, reorder, export.
    click(&mut h, "Add 3 to playlist");
    assert_eq!(h.app.playlist.items.len(), 3);
    click(&mut h, "Playlist");
    wait_until(&mut h, "playlist page", |g| {
        matches!(g.app.page, Page::Playlist(_))
    });
    // Move episode 3 to the top with its "↑" button (row 3, then row 2).
    for row in [2, 1] {
        click_nth(&mut h, "↑", row);
    }
    let order: Vec<String> = h
        .app
        .playlist
        .items
        .iter()
        .map(|i| i.title.clone())
        .collect();
    assert_eq!(
        order,
        [
            "Frieren: Beyond Journey’s End - 03",
            "Frieren: Beyond Journey’s End - 01",
            "Frieren: Beyond Journey’s End - 02",
        ]
    );
    save(&h, &out, "4-playlist");
    click(&mut h, "Export 3 episodes");
    wait_until(&mut h, "export", |g| {
        matches!(&g.app.page, Page::Playlist(_))
            && g.app
                .status
                .as_ref()
                .is_some_and(|s| s.text.starts_with("Exported"))
    });
    save(&h, &out, "5-playlist-exported");

    let zips: Vec<PathBuf> = std::fs::read_dir(base.join("downloads"))
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "zip"))
        .collect();
    assert_eq!(zips.len(), 1);
    let stem = zips[0].file_stem().unwrap().to_string_lossy().into_owned();
    assert!(
        chrono::NaiveDateTime::parse_from_str(&stem, "%Y-%m-%d %H-%M-%S").is_ok(),
        "zip named after the date and time: {stem}"
    );
    let mut archive = zip::ZipArchive::new(std::fs::File::open(&zips[0]).unwrap()).unwrap();
    let names: Vec<String> = (0..archive.len())
        .map(|i| archive.by_index(i).unwrap().name().unwrap().into_owned())
        .collect();
    assert_eq!(
        names,
        [
            format!("{stem}/"),
            format!("{stem}/1) Frieren: Beyond Journey’s End - 03.mkv"),
            format!("{stem}/2) Frieren: Beyond Journey’s End - 01.mkv"),
            format!("{stem}/3) Frieren: Beyond Journey’s End - 02.mkv"),
        ]
    );
    let mut first = Vec::new();
    std::io::Read::read_to_end(&mut archive.by_index(1).unwrap(), &mut first).unwrap();
    assert_eq!(
        first,
        std::fs::read(made_dir.join("Frieren: Beyond Journey’s End - 03.mkv")).unwrap()
    );

    // The remuxed copies are listed below; done with them, they're deleted
    // (after asking), and leave the playlist too.
    assert!(shows(&h, "Remuxed copies"));
    assert!(shows(&h, "Frieren: Beyond Journey’s End"));
    assert_eq!(count(&h, "Delete…"), 3);
    save(&h, &out, "6-remuxed-copies");
    click_nth(&mut h, "Delete…", 0);
    assert!(shows(&h, "Delete remuxed copies?"));
    save(&h, &out, "7-delete-remux");
    click(&mut h, "Delete");
    assert!(
        !made_dir
            .join("Frieren: Beyond Journey’s End - 01.mkv")
            .exists()
    );
    assert!(
        made_dir
            .join("Frieren: Beyond Journey’s End - 02.mkv")
            .exists()
    );
    assert_eq!(count(&h, "Delete…"), 2);
    assert_eq!(h.app.playlist.items.len(), 2, "out of the playlist too");
    click(&mut h, "Delete all…");
    click(&mut h, "Delete");
    assert!(!made_dir.exists());
    assert!(
        base.join("downloads").join("Remuxed").exists(),
        "only the series' folder"
    );
    assert!(shows_containing(&h, "None yet."));
}

/// Google Drive on the playlist page: the setup steps, choosing a folder,
/// and the playlist's episodes ready to upload.
#[test]
#[ignore = "renders screenshots"]
fn drive_setup_and_folder() {
    let _net = crate::mock_http::real();
    use crate::app::drive_ui::{SETUP_STEPS, browser_for_test, signed_in_for_test};
    use crate::gdrive::{Entry, Place};
    use crate::playlist::Item;

    let (base, out) = dir("drive-screens");
    let base = base.path();
    let mut h = app_harness(base);
    wait_until(&mut h, "engine", |g| {
        matches!(g.app.engine, EngineState::Ready(_))
    });

    // Not set up yet: how to get a client file.
    click(&mut h, "Playlist");
    for step in SETUP_STEPS {
        assert!(shows(&h, step), "{step}");
    }
    let episodes: Vec<Item> = (1..=4)
        .map(|n| {
            let path = base.join(format!("Show - 0{n}.mkv"));
            std::fs::write(&path, [0u8; 1024]).unwrap();
            Item {
                path,
                title: format!("Show - 0{n}"),
            }
        })
        .collect();
    h.app.playlist.add(episodes);
    assert!(shows(&h, "Export 4 episodes"));
    save(&h, &out, "drive-1-setup");
    h.app.playlist.clear();

    // Signed in, choosing a folder.
    signed_in_for_test(&mut h.app.drive, "me@example.com", None);
    browser_for_test(
        &mut h.app.drive,
        &[
            ("Google Drive", Place::Top),
            ("My Drive", Place::Folder("root".into())),
            ("Anime", Place::Folder("anime".into())),
        ],
        vec![
            Entry {
                name: "Playlists".into(),
                place: Place::Folder("p".into()),
            },
            Entry {
                name: "Seasonal".into(),
                place: Place::Folder("s".into()),
            },
        ],
    );
    save(&h, &out, "drive-2-choose-folder");
    click(&mut h, "Upload to “Anime”");
    let folder = h.app.drive.account.folder.clone().unwrap();
    assert_eq!(
        (folder.id.as_str(), folder.path.as_str()),
        ("anime", "My Drive / Anime")
    );
    assert!(h.app.drive.browser.is_none());

    // Ready to upload the episodes; no export needed.
    let mut items = Vec::new();
    for n in 1..=2 {
        let path = base.join(format!("Show - 0{n}.mkv"));
        std::fs::write(&path, vec![0u8; 1 << 20]).unwrap();
        items.push(Item {
            path,
            title: format!("Show - 0{n}"),
        });
    }
    h.app.playlist.add(items);
    save(&h, &out, "drive-3-ready");
    assert!(shows(&h, "Upload 2 episodes to Drive"));
    assert!(!shows_containing(&h, ".zip"), "Drive never gets a zip");
}

/// Uploading the playlist from its page to a mock Google server: a dated
/// folder, then each episode as a file of its own (no zip). The upload keeps
/// going after leaving the page, and what arrives is each episode.
#[test]
#[ignore = "renders screenshots"]
fn uploads_in_the_background() {
    let _net = crate::mock_http::real();
    use crate::app::drive_ui::signed_in_for_test;
    use crate::gdrive::Folder;
    use crate::gdrive::tests::endpoints;
    use crate::mock_http::{Resp, mock, reply};
    use serde_json::json;
    use std::sync::Mutex;
    use std::sync::atomic::AtomicBool;

    // Made first, dropped last: the mock is released before it stops.
    let rt = tokio::runtime::Runtime::new().unwrap();
    let (base, out) = dir("drive-upload-screens");
    let base = base.path();
    // Two episodes of 1.5 MB, different bytes.
    let contents: Vec<Vec<u8>> = (1..=2u32)
        .map(|n| (0..1_500_000u32).map(|i| (i % 253 + n) as u8).collect())
        .collect();
    let total: usize = contents.iter().map(Vec::len).sum();

    // The mock holds the upload until `release` is set (also when the test
    // fails, so the runtime can shut down).
    let release = Arc::new(AtomicBool::new(false));
    struct ReleaseOnDrop(Arc<AtomicBool>);
    impl Drop for ReleaseOnDrop {
        fn drop(&mut self) {
            self.0.store(true, Ordering::Relaxed);
        }
    }
    let _release = ReleaseOnDrop(release.clone());
    // Each file Drive gets: its metadata and bytes.
    let stored = Arc::new(Mutex::new(Vec::<(serde_json::Value, Vec<u8>)>::new()));
    let folders = Arc::new(Mutex::new(Vec::<serde_json::Value>::new()));
    let at = Arc::new(Mutex::new(String::new()));
    let server = {
        let (release, stored, folders, at) =
            (release.clone(), stored.clone(), folders.clone(), at.clone());
        rt.block_on(mock(move |req| {
            match (req.method.as_str(), req.target.split('?').next().unwrap()) {
                ("POST", "/token") => reply(200, json!({"access_token": "at", "expires_in": 3600})),
                ("POST", "/drive/v3/files") => {
                    let meta: serde_json::Value = serde_json::from_slice(&req.body).unwrap();
                    assert_eq!(meta["parents"], json!(["anime"]));
                    assert_eq!(meta["mimeType"], "application/vnd.google-apps.folder");
                    let name = meta["name"].clone();
                    folders.lock().unwrap().push(meta);
                    reply(
                        200,
                        json!({"id": "dated", "name": name,
                            "webViewLink": "https://drive.google.com/drive/folders/dated"}),
                    )
                }
                ("POST", "/upload/drive/v3/files") => {
                    let meta: serde_json::Value = serde_json::from_slice(&req.body).unwrap();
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
                    let n: usize = p["/session/".len()..].parse().unwrap();
                    // The first chunk goes up quickly; the rest wait for `release`.
                    let first = n == 0 && stored.lock().unwrap()[0].1.is_empty();
                    if first {
                        std::thread::sleep(std::time::Duration::from_millis(300));
                    } else {
                        while !release.load(Ordering::Relaxed) {
                            std::thread::sleep(std::time::Duration::from_millis(20));
                        }
                    }
                    let mut stored = stored.lock().unwrap();
                    stored[n].1.extend_from_slice(&req.body);
                    let got = stored[n].1.len();
                    if got < 1_500_000 {
                        let range = format!("bytes=0-{}", got - 1);
                        return Resp {
                            status: 308,
                            headers: vec![("Range".into(), range)],
                            body: Vec::new(),
                        };
                    }
                    let name = stored[n].0["name"].clone();
                    reply(200, json!({"id": format!("f{n}"), "name": name}))
                }
                other => panic!("unexpected {other:?}"),
            }
        }))
    };
    *at.lock().unwrap() = server.clone();

    let mut h = app_harness(base);
    wait_until(&mut h, "engine", |g| {
        matches!(g.app.engine, EngineState::Ready(_))
    });
    let folder = Folder {
        id: "anime".into(),
        path: "My Drive / Anime".into(),
    };
    signed_in_for_test(&mut h.app.drive, "me@example.com", Some(folder));
    h.app.drive.use_endpoints_for_test(endpoints(&server));
    h.app.drive.use_chunk_for_test(1 << 20);
    let items: Vec<crate::playlist::Item> = contents
        .iter()
        .enumerate()
        .map(|(i, content)| {
            let path = base.join(format!("Show - 0{}.mkv", i + 1));
            std::fs::write(&path, content).unwrap();
            crate::playlist::Item {
                path,
                title: format!("Show - 0{}", i + 1),
            }
        })
        .collect();
    h.app.playlist.add(items);
    click(&mut h, "Playlist");
    click(&mut h, "Upload 2 episodes to Drive");
    wait_until(&mut h, "first chunk up", |g| {
        g.app.drive.upload_progress().is_some_and(|p| p > 0.3)
    });
    // After a chunk, the episode and the time left show on the page and in
    // the sidebar.
    assert!(shows(&h, "Uploading 1 of 2 · 1) Show - 01.mkv"));
    assert!(
        shows_containing(&h, "Uploading to Drive · "),
        "in the sidebar"
    );
    assert!(shows_containing(&h, "left"), "time estimate shown");
    save(&h, &out, "upload-0-time-left");

    // Leave the page: the upload carries on, shown in the sidebar.
    click(&mut h, "Library");
    assert!(matches!(h.app.page, Page::Home));
    save(&h, &out, "upload-1-in-background");
    assert!(
        h.app.drive.upload_progress().is_some(),
        "leaving the page must not stop the upload"
    );
    assert!(shows_containing(&h, "Uploading to Drive"));

    release.store(true, Ordering::Relaxed);
    wait_until(&mut h, "upload done", |g| {
        g.app.drive.upload_result_for_test().is_some()
    });
    let result = h.app.drive.upload_result_for_test().unwrap().clone();
    assert_eq!(result.map(|u| u.id), Ok("dated".to_owned()));
    let folders = folders.lock().unwrap();
    assert_eq!(folders.len(), 1, "one dated folder");
    let stamp = folders[0]["name"].as_str().unwrap();
    assert!(
        stamp.len() == 19 && stamp.as_bytes()[10] == b' ',
        "named after the date and time: {stamp}"
    );
    let stored = stored.lock().unwrap();
    let names: Vec<&str> = stored
        .iter()
        .map(|f| f.0["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["1) Show - 01.mkv", "2) Show - 02.mkv"]);
    assert_eq!(stored.iter().map(|f| f.1.len()).sum::<usize>(), total);
    for (n, (_, bytes)) in stored.iter().enumerate() {
        assert!(*bytes == contents[n], "episode {n} must arrive as itself");
    }
    let zips = std::fs::read_dir(base)
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".zip"))
        .count();
    assert_eq!(zips, 0, "nothing is zipped first");
    click(&mut h, "Playlist");
    save(&h, &out, "upload-2-done");
    assert!(shows(&h, "Open in Drive ↗"));
    assert!(shows_containing(&h, "Uploaded 2 episodes to “"));
    assert!(!shows(&h, "Upload 2 episodes to Drive"), "already uploaded");
}

/// Downloading through a debrid service (a mock TorBox): the setting, the
/// file picker, the download card through its stages, and Remux from it.
/// BitTorrent never starts.
#[test]
#[ignore = "renders screenshots"]
fn downloads_through_a_debrid_service() {
    let _net = crate::mock_http::real();
    use crate::app::FilesPage;
    use crate::debrid::jobs::Phase;
    use crate::debrid::jobs::tests::{content, make_torrent, serve};
    use crate::debrid::{Config, Provider};
    use crate::mock_http::{mock, reply};
    use serde_json::json;
    use std::sync::Mutex;
    use std::sync::atomic::AtomicBool;

    let rt = tokio::runtime::Runtime::new().unwrap();
    let (base, out) = dir("debrid-screens");
    let base = base.path();
    let files = [
        ("Show - 01.mkv", 400_000u64),
        ("Show - 02.mkv", 300_000),
        ("Show - 03.mkv", 200_000),
    ];
    let torrent = make_torrent("[Group] Show S01", &files);
    let bodies: Vec<String> = files
        .iter()
        .enumerate()
        .map(|(i, f)| content(i as u8, f.1))
        .collect();

    // TorBox holds the torrent "downloading" until released.
    let release = Arc::new(AtomicBool::new(false));
    let base_cell = Arc::new(Mutex::new(String::new()));
    let server = {
        let (release, base_cell, bodies) = (release.clone(), base_cell.clone(), bodies.clone());
        rt.block_on(mock(move |req| {
            let ok = |data: serde_json::Value| reply(200, json!({"success": true, "data": data}));
            let path = req.target.split('?').next().unwrap();
            match path {
                "/user/me" => ok(json!({"email": "me@example.com", "plan": 2,
                    "premium_expires_at": "2027-03-01T00:00:00Z"})),
                "/torrents/createtorrent" => ok(json!({"torrent_id": 8, "hash": "h"})),
                "/torrents/mylist" => {
                    let ready = release.load(Ordering::SeqCst);
                    let fs: Vec<serde_json::Value> = files
                        .iter()
                        .enumerate()
                        .map(|(i, (p, len))| {
                            json!({"id": i, "name": format!("[Group] Show S01/{p}"), "size": len})
                        })
                        .collect();
                    ok(json!({"id": 8, "download_state": if ready { "cached" } else { "downloading" },
                        "progress": 0.62, "download_speed": 48_000_000, "seeds": 31,
                        "download_finished": ready, "download_present": ready, "files": fs}))
                }
                // Off the service once it's here.
                "/torrents/controltorrent" => ok(json!({})),
                "/torrents/requestdl" => {
                    let file = req.query()["file_id"].clone();
                    ok(json!(format!("{}/cdn/{file}", base_cell.lock().unwrap())))
                }
                p if p.starts_with("/cdn/") => {
                    serve(req, &bodies[p[5..].parse::<usize>().unwrap()])
                }
                other => panic!("unexpected {other}"),
            }
        }))
    };
    *base_cell.lock().unwrap() = server.clone();

    // Debrid is on from the start, with no service set up yet.
    let config_file = base.join("state").join("debrid.json");
    Config {
        enabled: true,
        ..Default::default()
    }
    .save(&config_file)
    .unwrap();
    let mut h = app_harness(base);
    assert!(
        matches!(h.app.engine, EngineState::Off),
        "no BitTorrent in debrid mode"
    );
    h.app
        .debrid
        .manager
        .use_base_for_test(Provider::TorBox, &server);

    // Set it up in Settings.
    click(&mut h, "Settings");
    click(&mut h, "A debrid service");
    click(&mut h, "TorBox");
    type_into(&mut h, "debrid-key", "tb-key", false);
    click(&mut h, "Check");
    wait_until(&mut h, "account check", |g| g.app.debrid.account.is_some());
    save(&h, &out, "debrid-1-settings");
    assert!(shows(&h, "✓ me@example.com · premium until 2027-03-01"));
    let saved = Config::load(&config_file);
    assert_eq!(
        (saved.provider, saved.key(Provider::TorBox)),
        (Provider::TorBox, Some("tb-key"))
    );
    assert!(shows(&h, "Downloads via TorBox"), "in the sidebar");

    // Pick episodes 1 and 3.
    let listing = crate::engine::listing_from_bytes(torrent.clone()).unwrap();
    let mut fp = FilesPage::new(listing, None, "test".into());
    fp.checked = vec![true, false, true];
    h.app.page = Page::Files(fp);
    save(&h, &out, "debrid-2-files");
    click(&mut h, "↓  Download via TorBox");
    wait_until(&mut h, "TorBox fetching", |g| {
        g.app
            .debrid
            .manager
            .views()
            .first()
            .is_some_and(|v| matches!(v.live.phase, Phase::Remote { .. }))
    });
    click(&mut h, "Downloads");
    save(&h, &out, "debrid-3-service-fetching");
    assert!(shows(&h, "62%"));
    assert!(shows_containing(&h, "TorBox is downloading it"));

    // Episodes… reopens the picker with the job's selection.
    click(&mut h, "Episodes…");
    let Page::Files(fp) = &h.app.page else {
        panic!("files page")
    };
    assert_eq!(fp.checked, vec![true, false, true]);
    assert!(shows(&h, "Update download"));
    click(&mut h, "Downloads");

    // Done: off the list, its files where they went.
    release.store(true, Ordering::SeqCst);
    let got = base.join("downloads").join("[Group] Show S01");
    wait_until(&mut h, "done and off the list", |g| {
        g.app.debrid.manager.views().is_empty() && got.join("Show - 03.mkv").exists()
    });
    save(&h, &out, "debrid-4-done");
    assert_eq!(
        std::fs::read_to_string(got.join("Show - 01.mkv")).unwrap(),
        bodies[0]
    );
    assert_eq!(
        std::fs::read_to_string(got.join("Show - 03.mkv")).unwrap(),
        bodies[2]
    );
    assert!(!got.join("Show - 02.mkv").exists());
    assert!(
        matches!(h.app.engine, EngineState::Off),
        "still no BitTorrent"
    );
}

/// An episode plays as soon as it's here, though the rest of its batch is
/// still coming: from its page, the calendar, Downloads (on the phone too)
/// and in a watch party. Until the batch is done its file is left as it is:
/// deleting it is refused, or waits (over a restart too) when it's by
/// itself, once watched.
#[test]
fn plays_an_episode_while_its_batch_downloads() {
    use crate::app::library_ui::DownloadPlan;
    use crate::debrid::jobs::tests::{content, make_torrent, serve};
    use crate::debrid::{Config, Provider};
    use crate::mock_http::{mock, reply};
    use crate::party::Have;
    use serde_json::json;
    use std::sync::Mutex;
    use std::sync::atomic::AtomicBool;

    const LAMP: u64 = 990_201;
    let _net = Nowhere::new();
    let rt = tokio::runtime::Runtime::new().unwrap();
    let (base, out) = dir("early-episode");
    let base = base.path();
    let files = [
        ("Lamp Street - 01.mkv", 40_000u64),
        ("Lamp Street - 02.mkv", 30_000),
        ("Lamp Street - 03.mkv", 20_000),
    ];
    let bodies: Vec<String> = (files.iter().enumerate())
        .map(|(i, f)| content(i as u8, f.1))
        .collect();
    // The service has it all; only episode 1 comes until `release`.
    let release = Arc::new(AtomicBool::new(false));
    let at = Arc::new(Mutex::new(String::new()));
    let server = {
        let (release, at, bodies) = (release.clone(), at.clone(), bodies.clone());
        rt.block_on(mock(move |req| {
            let ok = |data: serde_json::Value| reply(200, json!({"success": true, "data": data}));
            match req.target.split('?').next().unwrap() {
                "/torrents/createtorrent" => ok(json!({"torrent_id": 8, "hash": "h"})),
                "/torrents/mylist" => {
                    let fs: Vec<serde_json::Value> = (files.iter().enumerate())
                        .map(|(i, (p, len))| {
                            json!({"id": i, "name": format!("Lamp Street S01/{p}"), "size": len})
                        })
                        .collect();
                    ok(json!({"id": 8, "download_state": "cached", "progress": 1.0,
                        "download_finished": true, "download_present": true, "files": fs}))
                }
                "/torrents/requestdl" => {
                    let file = req.query()["file_id"].clone();
                    ok(json!(format!("{}/cdn/{file}", at.lock().unwrap())))
                }
                p if p.starts_with("/cdn/") => {
                    let i: usize = p[5..].parse().unwrap();
                    while i > 0 && !release.load(Ordering::SeqCst) {
                        std::thread::sleep(std::time::Duration::from_millis(20));
                    }
                    serve(req, &bodies[i])
                }
                _ => ok(json!({})),
            }
        }))
    };
    *at.lock().unwrap() = server.clone();
    let mut config = Config {
        enabled: true,
        provider: Provider::TorBox,
        ..Default::default()
    };
    config.keys.insert(Provider::TorBox, "tb-key".into());
    config
        .save(&base.join("state").join("debrid.json"))
        .unwrap();
    let mut h = app_harness(base);
    let manager = h.app.debrid.manager.clone();
    manager.use_base_for_test(Provider::TorBox, &server);

    let folder = series_with(&mut h, LAMP, "Lamp Street", &[]);
    let file = |n: usize| folder.join(files[n - 1].0);
    let anime = crate::seadex::Anime {
        anilist_id: LAMP,
        title: "Lamp Street".into(),
        alt_title: None,
        romaji: None,
        english: Some("Lamp Street".into()),
        format: None,
        year: None,
        episodes: Some(3),
        cover_small: None,
        cover_large: None,
        entry: None,
        adult: false,
    };
    let torrent = make_torrent("Lamp Street S01", &files);
    let listing = crate::engine::listing_from_bytes(torrent).unwrap();
    (h.app).begin_download(&anime, DownloadPlan::Files(listing, vec![0, 1, 2]));
    let stats = |g: &Gui| g.app.pages.stats.get(&LAMP).cloned().unwrap_or_default();
    wait_until(&mut h, "episode 1", |g| stats(g).episodes.contains_key(&1));

    // Its page: episode 1 plays, the others are on their way.
    let now = stats(&h);
    assert!(now.downloading && !manager.views().is_empty());
    assert_eq!(now.progress.keys().copied().collect::<Vec<_>>(), [2, 3]);
    assert!(now.overall > 0.3, "the batch's own bar counts it");
    send(&mut h, [act(Action::OpenSeries(LAMP))]);
    assert_eq!(count(&h, "▶ Play"), 1);
    assert!(shows_containing(&h, "1 of 3 in your library"));
    save(&h, &out, "1-page");
    // The calendar, and a watch party.
    let media = crate::browse::Media {
        id: LAMP,
        ..Default::default()
    };
    assert!(h.app.episode_doing(&media, 1).play.is_some());
    assert!(h.app.episode_doing(&media, 2).play.is_none());
    assert_eq!(h.app.party_have(LAMP, 1), Have::Ready);
    assert!(matches!(h.app.party_have(LAMP, 2), Have::Downloading(_)));
    // Downloads: from its card, and its file in it.
    click(&mut h, "Downloads");
    assert!(shows(&h, "▶ Play episode 1"));
    click(&mut h, "Files (3)");
    assert_eq!(count(&h, "▶ Play"), 1);
    save(&h, &out, "2-downloads");
    let phone = crate::app::bridge::view_of(&h.app);
    let card = &phone["page"]["sections"][0]["cards"][0];
    assert_eq!(card["play"]["label"], "▶ Play episode 1", "{phone:#}");
    assert_eq!(card["files"][0]["play"]["label"], "▶ Play");
    assert!(card["files"][1]["play"].is_null());

    // Left as it is until the batch is done: no default tracks set, not
    // deleted by hand, nor by itself once it's watched.
    let s = h.app.library.find(LAMP).unwrap();
    assert!(s.applied.is_empty());
    assert_eq!((stats(&h).pending, stats(&h).waiting), (1, 1));
    let ask = Action::AskDeleteEpisode {
        id: LAMP,
        episode: 1,
    };
    send(&mut h, [act(ask)]);
    assert!(h.app.confirm_delete.is_none());
    let said = status_of(&h).unwrap_or_default();
    assert!(said.starts_with("The rest of this download"), "{said}");
    h.app.settings.delete_finished = true;
    h.app.save_watch(LAMP, 1, 1400.0, 1420.0, true);
    h.app.duties();
    assert!(file(1).exists());
    let later = base.join("state").join("delete-later.json");
    assert!(later.exists(), "remembered, if the app's closed");
    let _ = h.update(Message::Tick);
    assert!(!shows(&h, "▶ Play episode 1"), "it's been watched");

    // The batch done: it goes, the others stay, to be played.
    release.store(true, Ordering::SeqCst);
    wait_until(&mut h, "the batch", |g| {
        g.app.debrid.manager.views().is_empty() && !file(1).exists()
    });
    assert!(file(2).exists() && file(3).exists());
    assert!(!later.exists());
    wait_until(&mut h, "the others", |g| {
        let s = stats(g);
        s.episodes.keys().copied().eq([2, 3]) && s.progress.is_empty() && !s.downloading
    });
}

/// Torrents over a VPN (PIA, through a stand-in `piactl`), with loopback
/// standing in for the VPN's interface: the engine waits while PIA is
/// disconnected, starts bound to the interface and listening on the
/// forwarded port once connected, stops when the VPN drops and restarts
/// when it's back. Turning the VPN off puts torrents back on the normal
/// connection.
#[test]
#[ignore = "renders screenshots"]
fn torrents_wait_for_the_vpn() {
    let _net = crate::mock_http::real();
    use crate::vpn::tests::{FakeProbe, iface};
    use crate::vpn::{Config, Env, Network, Service, pia};
    use std::time::{Duration, Instant};

    let (base, out) = dir("vpn-screens");
    let base = base.path();
    let pia_dir = base.join("pia");
    let piactl = pia::tests::fake_piactl(&pia_dir, "Disconnected", "Inactive", true);
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let listening = || std::net::TcpStream::connect(("127.0.0.1", port)).is_ok();
    let config = Config {
        enabled: true,
        service: Service::Pia,
        interface: Some("lo".into()),
        ..Default::default()
    };
    config.save(&base.join("state").join("vpn.json")).unwrap();
    let mut h = app_harness(base);
    let probe = Arc::new(FakeProbe::default());
    let tunnel = |index| crate::vpn::Interface {
        tunnel: true,
        loopback: false,
        ..iface("lo", index, [127, 0, 0, 1], true)
    };
    *probe.interfaces.lock().unwrap() = vec![tunnel(1)];
    h.app.use_vpn_env_for_test(Env {
        probe: probe.clone(),
        piactl: Some(piactl),
        natpmp: None,
        poll: Duration::from_millis(100),
        port_wait: Duration::from_secs(2),
    });

    // PIA is disconnected: torrents wait, offline (no DHT, no trackers), and
    // the app offers to connect.
    let offline = |g: &Gui| matches!(g.app.engine, EngineState::Ready(_)) && g.app.engine_offline();
    wait_until(&mut h, "waiting", |g| {
        offline(g) && g.app.vpn.waiting.as_deref() == Some("PIA is disconnected")
    });
    assert!(
        h.app.engine().unwrap().session().get_dht().is_none(),
        "no DHT while offline"
    );
    click(&mut h, "Downloads");
    save(&h, &out, "vpn-1-waiting");
    assert!(shows(&h, "Torrents are waiting for the VPN"));
    assert!(
        shows(&h, "Torrents are waiting for the VPN"),
        "in the sidebar"
    );
    assert!(
        h.app
            .download_ready()
            .unwrap_err()
            .contains("waiting for the VPN")
    );
    click(&mut h, "Connect PIA");
    wait_until(&mut h, "connect ran", |_| {
        std::fs::read_to_string(pia_dir.join("calls")).is_ok_and(|c| c == "connect\n")
    });

    // Connected, with a forwarded port.
    pia::tests::set(&pia_dir, "connectionstate", "Connected");
    pia::tests::set(&pia_dir, "portforward", &port.to_string());
    wait_until(&mut h, "engine on the VPN", |g| {
        matches!(g.app.engine, EngineState::Ready(_)) && g.app.vpn.waiting.is_none()
    });
    let on_vpn = Network {
        interface: Some("lo".into()),
        index: 1,
        port: Some(port),
        offline: false,
    };
    wait_until(&mut h, "the forwarded port", |g| {
        g.app.engine_net == Some(on_vpn.clone())
    });
    assert!(listening(), "listens on the forwarded port");
    // The listening socket is bound to the interface (ss shows it as addr%device).
    if let Ok(out) = std::process::Command::new("ss").args(["-Htln"]).output() {
        let ss = String::from_utf8_lossy(&out.stdout);
        assert!(
            ss.contains(&format!("%lo:{port}")),
            "not bound to the interface:\n{ss}"
        );
    }
    assert!(shows(&h, &format!("VPN: lo · port {port}")));
    click(&mut h, "Settings");
    save(&h, &out, "vpn-2-settings");
    assert!(shows(&h, &format!("✓ Port {port} forwarded")));

    // The VPN drops: the engine stops, so nothing goes out.
    pia::tests::set(&pia_dir, "connectionstate", "Reconnecting");
    probe.interfaces.lock().unwrap().clear();
    wait_until(&mut h, "offline", |g| {
        offline(g) && g.app.vpn.waiting.as_deref() == Some("PIA is reconnecting")
    });
    click(&mut h, "Downloads");
    assert!(!shows(&h, "Connect PIA"), "already reconnecting");
    save(&h, &out, "vpn-3-dropped");
    let deadline = Instant::now() + Duration::from_secs(10);
    while listening() {
        assert!(
            Instant::now() < deadline,
            "still listening after the VPN dropped"
        );
        let _ = h.update(Message::Tick);
        std::thread::sleep(Duration::from_millis(100));
    }

    // Back, as a new interface: the engine restarts on it.
    *probe.interfaces.lock().unwrap() = vec![tunnel(7)];
    pia::tests::set(&pia_dir, "connectionstate", "Connected");
    wait_until(&mut h, "restarted", |g| {
        matches!(g.app.engine, EngineState::Ready(_))
            && g.app.engine_net.as_ref().is_some_and(|n| n.index == 7)
    });
    assert!(listening());

    // VPN off: torrents go back to the normal connection.
    click(&mut h, "Settings");
    click(&mut h, "Only download torrents over a VPN");
    wait_until(&mut h, "off the VPN", |g| {
        matches!(g.app.engine, EngineState::Ready(_))
            && g.app.engine_net == Some(Network::default())
    });
    assert!(!h.app.vpn.config.enabled);
    assert!(
        !Config::load(&base.join("state").join("vpn.json")).enabled,
        "saved"
    );
    let deadline = Instant::now() + Duration::from_secs(10);
    while listening() {
        assert!(
            Instant::now() < deadline,
            "the forwarded port stays open without the VPN"
        );
        let _ = h.update(Message::Tick);
        std::thread::sleep(Duration::from_millis(100));
    }

    // Downloading through a debrid service instead: torrents from before wait
    // offline, quietly, and nothing about the VPN is in the way.
    {
        let a = &mut h.app;
        a.debrid.config.enabled = true;
        a.debrid.config.provider = crate::debrid::Provider::TorBox;
        a.debrid
            .config
            .keys
            .insert(crate::debrid::Provider::TorBox, "key".into());
        a.vpn.config.enabled = true;
        a.vpn.monitor.set_config(a.vpn.config.clone());
    }
    pia::tests::set(&pia_dir, "connectionstate", "Disconnected");
    wait_until(&mut h, "offline again", |g| {
        offline(g) && g.app.vpn.waiting.is_some()
    });
    click(&mut h, "Downloads");
    save(&h, &out, "vpn-4-debrid-mode");
    assert!(
        !shows(&h, "Torrents are waiting for the VPN"),
        "no banner without local torrenting"
    );
    assert!(!shows(&h, "Torrents are waiting for the VPN"));
    assert!(!shows_containing(&h, "VPN:"), "no VPN status either");
    assert!(
        h.app.download_ready().is_ok(),
        "the debrid service doesn't need the VPN"
    );
}

/// Downloading from Usenet: a release on SeaDex that both indexers (mocks)
/// have, a fake provider (TLS, with a login) serving its articles, Nyaa (a
/// mock) for its .torrent. The release list shows it's on Usenet, and the
/// picked episodes arrive intact; the providers dialog checks the login.
#[test]
#[ignore = "renders screenshots"]
fn downloads_from_usenet() {
    let _net = crate::mock_http::mocked();
    use crate::debrid::jobs::tests::make_torrent;
    use crate::mock_http::{Resp, mock, reply};
    use crate::usenet::fake::{FakeProvider, Options, upload};
    use crate::usenet::indexers::Indexers;
    use serde_json::json;
    use std::time::{Duration, Instant};

    let rt = tokio::runtime::Runtime::new().unwrap();
    let (base, out) = dir("usenet-screens");
    let base = base.path();
    let episodes = [
        ("Show - 01.mkv", 400_000usize),
        ("Show - 02.mkv", 300_000),
        ("Show - 03.mkv", 200_000),
    ];
    let data: Vec<Vec<u8>> = (0..3)
        .map(|i| {
            (0..episodes[i].1)
                .map(|n| ((n * (i + 5)) % 251) as u8)
                .collect()
        })
        .collect();
    let sizes: Vec<(&str, u64)> = episodes.iter().map(|(n, l)| (*n, *l as u64)).collect();
    let torrent = make_torrent("[Group] Show S01", &sizes);
    let hash = crate::engine::info_hash_of(&torrent).unwrap();
    let posted: Vec<(&str, &[u8])> = episodes
        .iter()
        .zip(&data)
        .map(|((n, _), d)| (*n, d.as_slice()))
        .collect();
    let up = upload("ui", &posted, 48_000, 16_384, 12);
    let fake = rt.block_on(FakeProvider::start(
        up.articles.clone(),
        Options {
            login: Some(("me".to_owned(), "pw".to_owned())),
            tls: true,
            delay: Duration::from_millis(300),
        },
    ));

    // Nyaa and both indexers.
    let nzb = up.nzb().into_bytes();
    let base_url = Arc::new(std::sync::Mutex::new(String::new()));
    let server = {
        let (hash, base_url) = (hash.clone(), base_url.clone());
        rt.block_on(mock(move |req| {
            if let Some(r) = details_reply(req) {
                return r;
            }
            let path = req.target.split('?').next().unwrap().to_owned();
            let url = base_url.lock().unwrap().clone();
            match path.as_str() {
                "/download/777.torrent" => Resp::binary(200, torrent.clone()),
                "/at/json" => reply(
                    200,
                    json!({"id": 1, "info_hash": hash, "status": "complete",
                        "nzb_url": format!("{url}/at/nzb/1")}),
                ),
                "/at/nzb/1" => Resp::binary(200, nzb.clone()),
                p if p == format!("/tk/v1/torrents/btih/{hash}") => reply(
                    200,
                    json!({"id": 5, "btih": hash, "state": "completed", "has_nzb": 1}),
                ),
                p if p.starts_with("/tks/nzbs/5/") => Resp::binary(200, nzb.clone()),
                other => panic!("unexpected {other}"),
            }
        }))
    };
    *base_url.lock().unwrap() = server.clone();
    *crate::nyaa::DOWNLOAD_BASE.lock().unwrap() = Some(server.clone());
    let _reset = ResetNyaa;
    let _details = DetailsMocked::at(&server);

    let mut usenet = crate::usenet::Config::default();
    usenet.add(fake.provider("Fake News"));
    usenet
        .save(&base.join("state").join("usenet.json"))
        .unwrap();
    let mut h = app_harness(base);
    h.app.usenet.use_indexers_for_test(Indexers::with_bases(
        reqwest::Client::new(),
        &format!("{server}/at"),
        &format!("{server}/tk"),
        &format!("{server}/tks"),
    ));

    // An anime whose SeaDex pick is this release.
    let release = crate::seadex::Release {
        group: "Group".into(),
        is_best: true,
        dual_audio: false,
        tracker: "Nyaa".into(),
        url: "https://nyaa.si/view/777".into(),
        info_hash: hash.clone(),
        tags: vec![],
        files: vec![],
    };
    h.app.page = anime_page(1, 3, Some(release));
    // Every episode listed, none downloaded yet; the release (folded) says
    // it's on Usenet.
    wait_until(&mut h, "episodes and NZB lookup", |g| {
        g.app.usenet.links(&hash).is_some_and(|l| l.len() == 2) && has_release(g)
    });
    save(&h, &out, "usenet-1-episodes");
    assert_eq!(count(&h, "↓ Download"), 3, "three episodes to download");
    assert!(shows(&h, "↓  Download 3 missing"));
    click(&mut h, "Change");
    assert!(shows(&h, "NZB"), "the release list says it's on Usenet");
    save(&h, &out, "usenet-2-release");

    // Episode 1 from its row; then episode 3, which joins the same download.
    click_nth(&mut h, "↓ Download", 0);
    let deadline = Instant::now() + Duration::from_secs(30);
    while count(&h, "↓ Download") != 2 {
        assert!(Instant::now() < deadline, "episode 1 never started");
        let _ = h.update(Message::Tick);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(h.app.usenet.manager.views().len(), 1);
    click_nth(&mut h, "↓ Download", 1);
    wait(&mut h, "episodes 1 and 3", |g| {
        g.app
            .usenet
            .manager
            .views()
            .first()
            .is_some_and(|v| v.job.files.iter().filter(|f| f.wanted).count() == 2)
    });
    // Caught part way: progress bars on the episodes.
    let deadline = Instant::now() + Duration::from_secs(60);
    while !h
        .app
        .pages
        .stats
        .get(&1)
        .is_some_and(|s| s.progress.values().any(|p| *p > 0.1))
    {
        assert!(Instant::now() < deadline, "timed out waiting for progress");
        let _ = h.update(Message::Tick);
        std::thread::sleep(Duration::from_millis(10));
    }
    save(&h, &out, "usenet-3-progress");
    assert!(shows_containing(&h, "%"), "progress bars on the episodes");
    assert_eq!(
        count(&h, "↓ Download"),
        1,
        "only episode 2 left to download"
    );

    // Done, it's imported: off the downloads list, in the series' folder.
    let folder = base.join("downloads").join("Show");
    wait_until(&mut h, "imported", |g| {
        g.app.usenet.manager.views().is_empty() && folder.join("Show - 03.mkv").exists()
    });
    wait_until(&mut h, "counted", |g| {
        g.app
            .pages
            .stats
            .get(&1)
            .is_some_and(|s| s.files.len() == 2)
    });
    save(&h, &out, "usenet-4-imported");
    assert!(shows_containing(&h, "2 of 3 in your library"));
    assert!(
        shows(&h, "[Group] Show S01 is in your library"),
        "the note says it's imported"
    );
    assert!(std::fs::read(folder.join("Show - 01.mkv")).unwrap() == data[0]);
    assert!(std::fs::read(folder.join("Show - 03.mkv")).unwrap() == data[2]);
    assert!(!folder.join("Show - 02.mkv").exists());
    assert!(
        h.app.engine().is_none_or(|e| e.torrents().is_empty()),
        "nothing went to BitTorrent"
    );
    let series = h.app.library.find(1).expect("added to the library");
    assert_eq!(series.folder, folder);
    assert!(series.downloads.contains(&hash));

    // The providers dialog: check the login.
    click(&mut h, "Settings");
    assert!(shows(&h, "Fake News") && shows(&h, "4 connections"));
    click(&mut h, "Providers…");
    click(&mut h, "Check");
    wait_until(&mut h, "the login check", |g| {
        shows(g, "✓ Connected and logged in")
    });
    save(&h, &out, "usenet-5-providers");
    click(&mut h, "Done");
    assert!(h.app.usenet.dialog.is_none());
}

/// A release with one torrent per episode, downloading through a debrid
/// service, with a Usenet provider set up: episodes on Usenet come from
/// there, and the picker says so.
#[test]
#[ignore = "renders screenshots"]
fn per_episode_releases_prefer_usenet() {
    let _net = crate::mock_http::mocked();
    use crate::app::FilesPage;
    use crate::debrid::jobs::tests::make_torrent;
    use crate::mock_http::{Resp, mock, reply};
    use crate::nyaa::NyaaItem;
    use crate::usenet::fake::{FakeProvider, Options, upload};
    use crate::usenet::indexers::Indexers;
    use serde_json::json;

    let rt = tokio::runtime::Runtime::new().unwrap();
    let (base, out) = dir("usenet-episodes-screens");
    let base = base.path();
    // Episodes 1 and 2 are on Usenet; 3 isn't.
    let names = ["Show - 01.mkv", "Show - 02.mkv", "Show - 03.mkv"];
    let data: Vec<Vec<u8>> = (0..3)
        .map(|i| {
            (0..150_000usize)
                .map(|n| ((n * (i + 7)) % 249) as u8)
                .collect()
        })
        .collect();
    let torrents: Vec<Vec<u8>> = names
        .iter()
        .map(|n| make_torrent(&n.replace(".mkv", ""), &[(n, 150_000)]))
        .collect();
    let hashes: Vec<String> = torrents
        .iter()
        .map(|t| crate::engine::info_hash_of(t).unwrap())
        .collect();
    let uploads: Vec<_> = (0..2)
        .map(|i| upload(&format!("ep{i}"), &[(names[i], &data[i])], 40_000, 8192, 6))
        .collect();
    let mut articles = uploads[0].articles.clone();
    articles.extend(uploads[1].articles.clone());
    let fake = rt.block_on(FakeProvider::start(articles, Options::default()));

    let nzbs: Vec<Vec<u8>> = uploads.iter().map(|u| u.nzb().into_bytes()).collect();
    let url_cell = Arc::new(std::sync::Mutex::new(String::new()));
    let server = {
        let (hashes, url_cell) = (hashes.clone(), url_cell.clone());
        rt.block_on(mock(move |req| {
            let path = req.target.split('?').next().unwrap().to_owned();
            let url = url_cell.lock().unwrap().clone();
            if let Some(id) = path
                .strip_prefix("/download/")
                .and_then(|p| p.strip_suffix(".torrent"))
            {
                return Resp::binary(200, torrents[id.parse::<usize>().unwrap() - 901].clone());
            }
            match path.as_str() {
                "/at/json" => match hashes.iter().position(|h| *h == req.query()["btih"]) {
                    Some(i) if i < 2 => reply(
                        200,
                        json!({"info_hash": hashes[i], "status": "complete",
                            "nzb_url": format!("{url}/at/nzb/{i}")}),
                    ),
                    _ => reply(200, json!({})),
                },
                p if p.starts_with("/at/nzb/") => {
                    Resp::binary(200, nzbs[p[8..].parse::<usize>().unwrap()].clone())
                }
                p if p.starts_with("/tk/") => reply(404, json!({"detail": "not found"})),
                other => panic!("unexpected {other}"),
            }
        }))
    };
    *url_cell.lock().unwrap() = server.clone();
    *crate::nyaa::DOWNLOAD_BASE.lock().unwrap() = Some(server.clone());
    let _reset = ResetNyaa;

    // TorBox is the download method (no key, so the real TorBox is never
    // asked), and a Usenet provider is set up.
    let state = base.join("state");
    crate::debrid::Config {
        enabled: true,
        provider: crate::debrid::Provider::TorBox,
        ..Default::default()
    }
    .save(&state.join("debrid.json"))
    .unwrap();
    let mut usenet = crate::usenet::Config::default();
    usenet.add(fake.provider("Fake News"));
    usenet.save(&state.join("usenet.json")).unwrap();
    let mut h = app_harness(base);
    h.app.usenet.use_indexers_for_test(Indexers::with_bases(
        reqwest::Client::new(),
        &format!("{server}/at"),
        &format!("{server}/tk"),
        &format!("{server}/tks"),
    ));
    let items: Vec<(u32, NyaaItem)> = (0..3)
        .map(|i| {
            let item = NyaaItem {
                site: crate::nyaa::Site::Nyaa,
                id: 901 + i as u64,
                title: format!("[Group] Show - 0{} [1080p]", i + 1),
                seeders: 50,
                size: 150_000,
                info_hash: hashes[i].clone(),
                trusted: true,
                remake: false,
            };
            (i as u32 + 1, item)
        })
        .collect();
    h.app.page = Page::Files(FilesPage::episodes(
        items,
        "Show · Group".into(),
        "Show [Group]".into(),
        None,
        "Group · per episode".into(),
    ));
    wait_until(&mut h, "lookups", |g| {
        hashes.iter().all(|x| g.app.usenet.links(x).is_some())
    });
    save(&h, &out, "episodes-1-mixed");
    assert!(shows(
        &h,
        "On Usenet (AnimeTosho): 2 of 3 episodes download from your Usenet providers"
    ));
    assert!(shows(&h, "↓  Download: 2 from Usenet, 1 via TorBox"));

    // Just the two on Usenet: all from there.
    if let Page::Files(fp) = &mut h.app.page {
        fp.checked = vec![true, true, false];
    }
    save(&h, &out, "episodes-2-usenet");
    click(&mut h, "↓  Download from Usenet");
    // Done: off the list, their files where they went.
    let folder = base.join("downloads").join("Show [Group]");
    wait_until(&mut h, "both done and off the list", |g| {
        g.app.usenet.manager.views().is_empty()
            && names[..2].iter().all(|n| folder.join(n).exists())
    });
    for i in 0..2 {
        assert!(
            std::fs::read(folder.join(names[i])).unwrap() == data[i],
            "episode {}",
            i + 1
        );
    }
    assert!(
        h.app.debrid.manager.views().is_empty(),
        "nothing went to TorBox"
    );
}

/// A film: its release is one file with no episode number in its name
/// (SeaDex's pick for Sword Art Online Progressive: Scherzo of Deep Night).
/// It's the film's one episode: it can be downloaded, and once it's in the
/// series' folder it plays.
#[test]
#[ignore = "renders screenshots"]
fn downloads_and_plays_a_film() {
    let _net = crate::mock_http::mocked();
    use crate::mock_http::{Resp, mock, reply};
    use serde_json::json;

    let film = "Sword.Art.Online.Progressive.Scherzo.of.Deep.Night.2022.1080p.BluRay.Opus5.1.x265-Legion.mkv";
    let torrent = crate::debrid::jobs::tests::make_torrent(
        "Sword.Art.Online.Progressive.Scherzo.of.Deep.Night.2022.1080p.BluRay.Opus5.1.x265-Legion",
        &[(film, 240_000)],
    );
    let hash = crate::engine::info_hash_of(&torrent).unwrap();
    let rt = tokio::runtime::Runtime::new().unwrap();
    let server = rt.block_on(mock(move |req| {
        let path = req.target.split('?').next().unwrap();
        match path {
            "/download/1892585.torrent" => Resp::binary(200, torrent.clone()),
            p if p.starts_with("/kitsu") => reply(200, json!({"data": [], "included": []})),
            _ => reply(
                200,
                json!({"data": {"Media": {"status": "FINISHED", "format": "MOVIE",
                    "episodes": 1, "duration": 100, "genres": [], "studios": {"nodes": []},
                    "startDate": {}, "endDate": {}}}}),
            ),
        }
    }));
    let _details = DetailsMocked::at(&server);
    *crate::nyaa::DOWNLOAD_BASE.lock().unwrap() = Some(server.clone());
    let _nyaa = ResetNyaa;

    let (base, out) = dir("film-screens");
    let base = base.path();
    let mut h = app_harness(base);
    wait_until(&mut h, "engine", |g| {
        matches!(g.app.engine, EngineState::Ready(_))
    });
    let release = crate::seadex::Release {
        group: "Legion".into(),
        is_best: true,
        dual_audio: true,
        tracker: "Nyaa".into(),
        url: "https://nyaa.si/view/1892585".into(),
        info_hash: hash.clone(),
        tags: vec![],
        files: vec![],
    };
    let mut page = anime_page(140999, 1, Some(release));
    if let Page::Anime(ap) = &mut page {
        ap.anime.format = Some("MOVIE".into());
        ap.anime.title = "Sword Art Online the Movie -Progressive- Scherzo of Deep Night".into();
        ap.anime.english = Some(ap.anime.title.clone());
    }
    h.app.page = page;
    wait_until(
        &mut h,
        "the release's file",
        |g| matches!(&g.app.page, Page::Anime(ap) if g.app.coverage(ap).has(1)),
    );
    save(&h, &out, "film-1-page");
    assert!(shows(&h, "↓  Download 1 missing"));

    // Downloading it adds it to the library, into its own folder.
    click(&mut h, "↓  Download 1 missing");
    wait_until(&mut h, "downloading", |g| {
        g.app.engine().is_some_and(|e| e.torrents().len() == 1)
    });
    let folder = h.app.library.find(140999).unwrap().folder.clone();
    let (_, t) = h
        .app
        .engine()
        .unwrap()
        .torrents()
        .into_iter()
        .next()
        .unwrap();
    assert_eq!(t.only_files(), Some(vec![0]));
    assert_eq!(t.output_folder(), folder);
    wait_until(&mut h, "its progress", |g| {
        g.app
            .pages
            .stats
            .get(&140999)
            .is_some_and(|s| s.progress.contains_key(&1))
    });

    // Once it's there (the torrent stopped; its file put in place), it's
    // the film's episode, and plays.
    // Removed as the Downloads page removes what's picked (keeping its
    // files).
    let (id, _) = h
        .app
        .engine()
        .unwrap()
        .torrents()
        .into_iter()
        .next()
        .unwrap();
    send(
        &mut h,
        [act(Action::RemoveMany {
            items: vec![crate::app::Picked::Torrent(id)],
            delete_files: false,
            blocklist: false,
        })],
    );
    wait_until(&mut h, "removed", |g| {
        g.app.engine().is_some_and(|e| e.torrents().is_empty())
    });
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(
        folder.join(film),
        crate::mkv::tests::with_tracks(&[(1, 1, "und", "Video", None)]),
    )
    .unwrap();
    h.app.pages.last_stats = None;
    wait_until(&mut h, "the film on disk", |g| {
        g.app
            .pages
            .stats
            .get(&140999)
            .is_some_and(|s| s.episodes.contains_key(&1))
    });
    save(&h, &out, "film-2-in-library");
    assert!(shows(&h, "▶  Play"), "the film plays");
    assert!(shows_containing(&h, "1 of 1 in your library"));
    let files = crate::app::watching::episode_files(
        h.app.library.find(140999).unwrap(),
        &Default::default(),
    );
    assert_eq!(files.get(&1), Some(&folder.join(film)));
}

/// The library on your servers (all mocks): set up Jellyfin, Sonarr and
/// Radarr in Settings; the library as they have it; a series' page with
/// what's there, what's downloading and what to search for; handing
/// Sonarr SeaDex's release; adding an anime; streaming an episode from
/// Jellyfin with its subtitles, and telling Jellyfin how far it got; and
/// back to the library on this computer, untouched.
#[test]
#[ignore = "renders screenshots; needs GStreamer and ffmpeg"]
fn library_on_your_servers() {
    let _net = crate::mock_http::mocked();
    use crate::mock_http::{Req, Resp, mock, reply};
    use serde_json::{Value, json};
    use std::sync::Mutex;

    if !crate::gst_video::available() {
        eprintln!("skipping: no GStreamer");
        return;
    }
    let (base, out) = dir("servers-screens");
    let base = base.path();
    let Some(video) = crate::gst_video::tests::typeset_sample(&base.join("sample")) else {
        return;
    };
    let video_bytes = std::fs::read(&video).unwrap();
    let video_bytes2 = video_bytes.clone();
    let ass = std::fs::read(base.join("sample").join("typeset.ass")).unwrap();
    let torrent = crate::debrid::jobs::tests::make_torrent(
        "[Group] Frieren S01",
        &[
            ("Frieren - 01.mkv", 1000),
            ("Frieren - 02.mkv", 1000),
            ("Frieren - 03.mkv", 1000),
        ],
    );
    let seen: Arc<Mutex<Vec<Req>>> = Arc::default();
    let log = seen.clone();
    const LINK_CLICK: u64 = 126403;
    let server = rt_block(mock(move |req| {
        log.lock().unwrap().push(req.clone());
        let path = req.target.split('?').next().unwrap();
        let q = req.query();
        // Watched for: as last told (PUT episode/monitor), else all but
        // episode 2.
        let told = |id: u64| {
            log.lock().unwrap().iter().rev().find_map(|r| {
                if r.method != "PUT" || r.target != "/sonarr/api/v3/episode/monitor" {
                    return None;
                }
                let b: Value = serde_json::from_slice(&r.body).ok()?;
                b["episodeIds"]
                    .as_array()?
                    .contains(&json!(id))
                    .then(|| b["monitored"].as_bool())?
            })
        };
        let ep = |id: u64, n: u32, file: u64| {
            json!({"id": id, "seasonNumber": 1, "episodeNumber": n, "hasFile": file > 0,
                   "monitored": told(id).unwrap_or(n != 2), "episodeFileId": file})
        };
        let v: Value = match (req.method.as_str(), path) {
            ("GET", "/mapping") => json!([
                {"type": "TV", "anilist_id": FRIEREN, "tvdb_id": 424536, "season": {"tvdb": 1}},
                {"type": "TV", "anilist_id": LINK_CLICK, "tvdb_id": 404070, "season": {"tvdb": 1}},
                {"type": "MOVIE", "anilist_id": 112151, "themoviedb_id": {"movie": [635302]}}]),
            ("GET", "/sonarr/api/v3/system/status") => {
                json!({"appName": "Sonarr", "version": "4.0.15"})
            }
            ("GET", "/radarr/api/v3/system/status") => {
                json!({"appName": "Radarr", "version": "5.26.2"})
            }
            ("GET", "/sonarr/api/v3/qualityprofile" | "/radarr/api/v3/qualityprofile") => {
                json!([{"id": 4, "name": "HD-1080p"}, {"id": 6, "name": "Remux"}])
            }
            ("GET", "/sonarr/api/v3/rootfolder") => {
                json!([{"path": "/tv/anime", "freeSpace": 4_000_000_000_000_u64}])
            }
            ("GET", "/radarr/api/v3/rootfolder") => {
                json!([{"path": "/films/anime", "freeSpace": 4_000_000_000_000_u64}])
            }
            ("GET", "/sonarr/api/v3/series") => {
                json!([{"id": 1, "title": "Frieren: Beyond Journey's End",
                "tvdbId": 424536, "titleSlug": "frieren", "path": "/tv/anime/Frieren", "monitored": true,
                "seasons": [{"seasonNumber": 1, "monitored": true}]}])
            }
            ("GET", "/sonarr/api/v3/episode") => {
                json!([ep(11, 1, 100), ep(12, 2, 0), ep(13, 3, 0)])
            }
            ("GET", "/sonarr/api/v3/episodefile") => json!([{"id": 100,
                "relativePath": "Season 01/Frieren - S01E01.mkv", "size": video_bytes.len(),
                "releaseGroup": "Group",
                "sceneName": "[Group] Frieren - 01 (BD 1080p) [Uncensored]",
                "quality": {"quality": {"name": "Bluray-1080p", "source": "bluray"}},
                "mediaInfo": {"videoCodec": "x265", "resolution": "1920x1080",
                              "audioCodec": "FLAC", "audioLanguages": "jpn", "subtitles": "eng"}}]),
            // Managing the series.
            ("GET", "/sonarr/api/v3/series/1") => json!({"id": 1,
                "title": "Frieren: Beyond Journey's End", "titleSlug": "frieren", "monitored": true,
                "qualityProfileId": 4, "seriesType": "anime", "seasonFolder": true,
                "monitorNewItems": "all", "path": "/tv/anime/Frieren", "rootFolderPath": "/tv/anime",
                "seasons": [{"seasonNumber": 1, "monitored": true}]}),
            ("PUT", "/sonarr/api/v3/series/1") => json!({"id": 1}),
            ("GET", "/sonarr/api/v3/release") => {
                if q.contains_key("episodeId") {
                    json!([{"guid": "e2", "indexerId": 1, "title": "[Group] Frieren - 02 (1080p)",
                            "indexer": "Nyaa", "size": 1_400_000_000, "ageHours": 30.0,
                            "seeders": 80, "leechers": 2, "approved": true, "protocol": "torrent",
                            "quality": {"quality": {"name": "WEBDL-1080p"}}}])
                } else {
                    json!([{"guid": "s2", "indexerId": 1, "title": "[Other] Frieren S01 (720p)",
                            "indexer": "Nyaa", "size": 9_000_000_000_u64, "ageHours": 900.0,
                            "seeders": 3, "approved": false, "protocol": "torrent",
                            "rejections": ["720p is not wanted in profile"],
                            "quality": {"quality": {"name": "WEBDL-720p"}}},
                           {"guid": "s1", "indexerId": 1, "title": "[Group] Frieren S01 (BD 1080p)",
                            "indexer": "Nyaa", "size": 30_000_000_000_u64, "ageHours": 2000.0,
                            "seeders": 120, "leechers": 4, "approved": true, "protocol": "torrent",
                            "customFormatScore": 1200, "languages": [{"name": "Japanese"}],
                            "quality": {"quality": {"name": "Bluray-1080p"}}}])
                }
            }
            ("POST", "/sonarr/api/v3/release") => json!({}),
            ("DELETE", "/sonarr/api/v3/episodefile/bulk") => json!({}),
            ("GET", "/sonarr/api/v3/rename") => json!([{"episodeFileId": 100,
                "existingPath": "Season 01/Frieren - S01E01.mkv",
                "newPath": "Season 01/Frieren - S01E01 - The Journey's End.mkv"}]),
            ("GET", "/sonarr/api/v3/history/series") => json!([
                {"eventType": "grabbed", "sourceTitle": "[Group] Frieren - 01", "date": "2026-11-20T10:00:00Z",
                 "episodeId": 11, "data": {"indexer": "Nyaa"}, "quality": {"quality": {"name": "WEBDL-1080p"}}},
                {"eventType": "downloadFolderImported", "sourceTitle": "[Group] Frieren - 01",
                 "date": "2026-11-20T11:00:00Z", "episodeId": 11},
                {"eventType": "grabbed", "sourceTitle": "Some other anime of the series",
                 "date": "2026-11-21T11:00:00Z", "episodeId": 999}]),
            ("DELETE", "/sonarr/api/v3/series/1") => json!({}),
            ("GET", "/sonarr/api/v3/tag") => json!([{"id": 1, "label": "anime"}]),
            ("POST", "/sonarr/api/v3/tag") => {
                let b: Value = serde_json::from_slice(&req.body).unwrap();
                json!({"id": 2, "label": b["label"]})
            }
            ("GET", "/sonarr/api/v3/episode/12") => json!({"id": 12, "seasonNumber": 1,
                "episodeNumber": 2, "title": "It Didn't Have to Be Magic...", "runtime": 24,
                "airDateUtc": "2023-09-29T14:00:00Z",
                "overview": "Frieren and Fern travel to a village to see the sunrise."}),
            ("GET", "/sonarr/api/v3/manualimport") => json!([
                {"path": "/downloads/Show - 01.mkv", "name": "Show - 01.mkv", "size": 1000,
                 "episodes": [{"id": 990, "seasonNumber": 1, "episodeNumber": 1}],
                 "quality": {"quality": {"name": "WEBDL-1080p"}}, "languages": [{"id": 8}],
                 "releaseGroup": "Group", "downloadId": "QB123", "releaseType": "singleEpisode"},
                {"path": "/downloads/Show - NCOP.mkv", "name": "Show - NCOP.mkv", "size": 500,
                 "episodes": [], "rejections": [{"reason": "Unknown episode"}],
                 "quality": {"quality": {"name": "WEBDL-1080p"}}}]),
            ("GET", "/sonarr/api/v3/queue") => json!({"records": [
                {"id": 5, "seriesId": 1, "episodeId": 13, "size": 100.0, "sizeleft": 40.0,
                 "title": "[Group] Frieren - 03 (1080p)", "status": "downloading",
                 "trackedDownloadStatus": "ok", "trackedDownloadState": "downloading",
                 "timeleft": "00:02:10", "downloadClient": "qBittorrent", "protocol": "torrent",
                 "quality": {"quality": {"name": "WEBDL-1080p"}},
                 "episode": {"seasonNumber": 1, "episodeNumber": 3, "title": "Killing Magic"}},
                {"id": 6, "seriesId": 99, "episodeId": 990, "size": 50.0, "sizeleft": 0.0,
                 "title": "Other.Show.S01E01.1080p", "status": "completed", "downloadId": "QB123",
                 "trackedDownloadStatus": "warning", "trackedDownloadState": "importPending",
                 "series": {"title": "Other Show"},
                 "episode": {"seasonNumber": 1, "episodeNumber": 1},
                 "statusMessages": [{"title": "Other.Show.S01E01.1080p.mkv",
                    "messages": ["Not an upgrade for existing episode file(s)"]}]}]}),
            ("DELETE", "/sonarr/api/v3/queue/5") => json!({}),
            ("DELETE", "/sonarr/api/v3/queue/bulk") => json!({}),
            ("GET", "/radarr/api/v3/movie") => json!([]),
            ("GET", "/radarr/api/v3/queue") => json!({"records": []}),
            ("PUT", "/sonarr/api/v3/episode/monitor") => json!([]),
            ("POST", "/sonarr/api/v3/command") => json!({"id": 1}),
            ("POST", "/sonarr/api/v3/release/push") => {
                json!([{"approved": true, "rejections": []}])
            }
            ("GET", "/sonarr/api/v3/series/lookup") => {
                json!([{"title": "Link Click", "tvdbId": 404070,
                "seasons": [{"seasonNumber": 1}, {"seasonNumber": 2}]}])
            }
            ("POST", "/sonarr/api/v3/series") => json!({"id": 2}),
            ("POST", "/jf/Users/AuthenticateByName") => {
                json!({"AccessToken": "jtok", "User": {"Id": "u1"}})
            }
            ("GET", "/jf/System/Info/Public") => json!({"ServerName": "nas"}),
            ("GET", "/jf/Items") => json!({"Items": [{"Id": "js1", "Type": "Series",
                "ProviderIds": {"Tvdb": "424536"}, "Path": "/media/anime/Frieren"}]}),
            ("GET", "/jf/Shows/js1/Episodes") => json!({"Items": [{"Id": "je1",
                "ParentIndexNumber": 1, "IndexNumber": 1,
                "Path": "/media/anime/Frieren/Season 01/Frieren - S01E01.mkv", "RunTimeTicks": 50_000_000,
                "UserData": {"Played": false, "PlaybackPositionTicks": 0}}]}),
            ("GET", "/jf/Items/je1") => json!({"RunTimeTicks": 50_000_000,
                "Chapters": [{"StartPositionTicks": 0, "Name": "Opening"},
                             {"StartPositionTicks": 20_000_000, "Name": "Part A"}],
                "MediaSources": [{"Id": "src1", "Size": video_bytes.len(),
                    "Path": "/media/anime/Frieren/Season 01/Frieren - S01E01.mkv", "MediaStreams": [
                    {"Index": 0, "Type": "Video", "Codec": "h264"},
                    {"Index": 1, "Type": "Audio", "Codec": "flac", "Language": "jpn", "Channels": 1,
                     "IsDefault": true},
                    {"Index": 2, "Type": "Subtitle", "Codec": "ass", "Language": "eng",
                     "Title": "Full Subtitles", "IsDefault": true}]}]}),
            ("GET", "/jf/Videos/je1/stream") => return Resp::binary(200, video_bytes.clone()),
            ("GET", "/jf/Videos/je1/src1/Subtitles/2/Stream.ass") => {
                return Resp::binary(200, ass.clone());
            }
            ("POST", "/jf/UserItems/je1/UserData") => json!({}),
            // Not allowed to download: saved from the stream instead.
            ("GET", "/jf/Items/je1/Download") => return reply(403, json!({})),
            ("GET", "/download/777.torrent") => return Resp::binary(200, torrent.clone()),
            (_, "/seadex") => {
                if q.get("filter")
                    .is_some_and(|f| f.contains(&FRIEREN.to_string()))
                {
                    json!({"items": [{"alID": FRIEREN, "notes": "", "expand": {"trs": [{
                        "releaseGroup": "Group", "isBest": true, "dualAudio": false, "tracker": "Nyaa",
                        "url": "https://nyaa.si/view/777", "infoHash": "a".repeat(40),
                        "files": [{"length": 3000}]}]}}]})
                } else {
                    json!({"items": []})
                }
            }
            (_, p) if p.starts_with("/kitsu") => json!({"data": [], "included": []}),
            ("POST", "/anilist") => {
                let body: Value = serde_json::from_slice(&req.body).unwrap();
                if let Some(ids) = body["variables"]["ids"].as_array() {
                    json!({"data": {"Page": {"media": ids.iter().map(|id| json!({"id": id,
                        "title": {"english": if *id == FRIEREN { "Frieren: Beyond Journey’s End" } else { "Link Click" },
                                  "romaji": "Sousou no Frieren"},
                        "format": "TV", "episodes": 28, "seasonYear": 2023})).collect::<Vec<_>>()}}})
                } else {
                    json!({"data": {"Media": {"status": "FINISHED", "format": "TV", "episodes": 28,
                        "genres": ["Fantasy"], "studios": {"nodes": []}, "startDate": {}, "endDate": {}}}})
                }
            }
            other => panic!("unexpected {other:?}"),
        };
        reply(200, v)
    }));
    *crate::servers::mapping::BASE.lock().unwrap() = Some(format!("{server}/mapping"));
    *crate::seadex::SEADEX_BASE.lock().unwrap() = Some(format!("{server}/seadex"));
    *crate::nyaa::DOWNLOAD_BASE.lock().unwrap() = Some(server.clone());
    let _details = DetailsMocked::at(&server);
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            *crate::servers::mapping::BASE.lock().unwrap() = None;
            *crate::seadex::SEADEX_BASE.lock().unwrap() = None;
            *crate::nyaa::DOWNLOAD_BASE.lock().unwrap() = None;
        }
    }
    let _reset = Reset;
    let sent = |method: &str, path: &str| -> Vec<Value> {
        seen.lock()
            .unwrap()
            .iter()
            .filter(|r| r.method == method && r.target.split('?').next() == Some(path))
            .map(|r| serde_json::from_slice(&r.body).unwrap_or(Value::Null))
            .collect()
    };

    // A series in the library on this computer, which stays as it was.
    let mut h = app_harness(base);
    let local = crate::library::NewSeries {
        anilist_id: 1,
        english: Some("On this computer".into()),
        ..Default::default()
    };
    h.app.library.add(&local, &base.join("downloads"));

    // Settings: the servers.
    click(&mut h, "Settings");
    click(&mut h, "Jellyfin, Sonarr and Radarr");
    assert!(h.app.servers_mode());
    assert!(h.app.library.series.is_empty(), "the servers' own library");
    type_into(&mut h, "sonarr-url", &format!("{server}/sonarr"), false);
    type_into(&mut h, "sonarr-key", "skey", true);
    type_into(&mut h, "radarr-url", &format!("{server}/radarr/"), false);
    type_into(&mut h, "radarr-key", "rkey", true);
    wait_until(&mut h, "Sonarr and Radarr checked", |g| {
        g.app.servers.config.sonarr.root_folder.is_some()
            && g.app.servers.config.radarr.root_folder.is_some()
    });
    assert!(shows(&h, "Sonarr 4.0.15") && shows(&h, "Radarr 5.26.2"));
    assert_eq!(
        h.app.servers.config.sonarr.quality_profile,
        Some(4),
        "the first, until changed"
    );
    type_into(&mut h, "jellyfin-url", &format!("{server}/jf"), false);
    type_into(&mut h, "jellyfin-user", "me", false);
    type_into(&mut h, "jellyfin-password", "secret", true);
    wait_until(&mut h, "signed in to Jellyfin", |g| {
        g.app.servers.config.jellyfin.signed_in()
    });
    assert!(shows(&h, "Signed in as me on nas"));
    assert!(h.app.servers.password.is_empty(), "the password isn't kept");
    let saved = std::fs::read_to_string(base.join("state").join("servers.json")).unwrap();
    assert!(!saved.contains("secret"));
    save(&h, &out, "1-settings");

    // The library, as the servers have it.
    click(&mut h, "Library");
    wait_until(&mut h, "the servers read", |g| {
        g.app
            .library
            .find(FRIEREN)
            .is_some_and(|s| s.remote.is_some())
            && !g.app.pages.stats.is_empty()
    });
    assert!(shows(&h, "Frieren: Beyond Journey’s End"));
    assert!(shows_containing(&h, "Sonarr · Radarr · Jellyfin"));
    save(&h, &out, "2-library");

    // Its page: episode 1 plays from Jellyfin; 2 is missing; 3 downloads.
    click(&mut h, "Frieren: Beyond Journey’s End");
    wait_until(&mut h, "its release read", has_release);
    assert!(shows(&h, "▶ Play"));
    assert!(shows(&h, "60%"), "Sonarr's download of episode 3");
    // Episode 1's release, as Sonarr has it.
    assert!(shows(&h, "From Group · BD · Uncensored"));
    assert!(shows(&h, "Uncensored") && shows(&h, "Japanese only"));
    assert!(
        h.app.manage.as_ref().is_some_and(|m| m.anilist == FRIEREN),
        "its Sonarr panel"
    );
    save(&h, &out, "3-series");
    click_nth(&mut h, "⌕ Search", 0);
    wait_until(&mut h, "Sonarr searching", |g| {
        g.app
            .status
            .as_ref()
            .is_some_and(|s| s.text.contains("searching"))
    });
    assert_eq!(
        sent("POST", "/sonarr/api/v3/command"),
        [json!({"name": "EpisodeSearch", "episodeIds": [12]})]
    );
    assert_eq!(
        sent("PUT", "/sonarr/api/v3/episode/monitor"),
        [json!({"episodeIds": [12], "monitored": true})],
        "watched for, so it's looked for"
    );
    click(&mut h, "↓  Send release to Sonarr");
    wait_until(&mut h, "Sonarr downloading", |g| {
        g.app
            .status
            .as_ref()
            .is_some_and(|s| s.text == "Sonarr is downloading it")
    });
    let pushed = &sent("POST", "/sonarr/api/v3/release/push")[0];
    assert_eq!(pushed["title"], "[Group] Frieren S01");
    // Its own languages, as on a library here (for what the player plays
    // and dual-audio releases).
    assert!(shows_containing(
        &h,
        "For anime on your servers, these set the audio"
    ));
    click(&mut h, "Use different languages for this series");
    let id = match &h.app.page {
        Page::Anime(ap) => ap.anime.anilist_id,
        _ => panic!("not on its page"),
    };
    assert!(h.app.library.find(id).unwrap().prefs.is_some());
    click(&mut h, "Use different languages for this series");
    assert!(h.app.library.find(id).unwrap().prefs.is_none());
    assert_eq!(
        pushed["downloadUrl"],
        format!("{server}/download/777.torrent")
    );

    // Downloads: Sonarr's queue, and Radarr's (empty).
    click(&mut h, "Downloads");
    wait(&mut h, "the queue", |g| {
        shows_containing(g, "Killing Magic")
    });
    assert!(shows_containing(&h, "Episode 3"));
    assert!(shows_containing(&h, "60% · Downloading · 3 min left"));
    assert!(shows_containing(&h, "WEBDL-1080p · qBittorrent (torrent)"));
    assert!(
        shows(&h, "Other Show"),
        "not in the library: as Sonarr calls it"
    );
    assert!(shows(&h, "Not an upgrade for existing episode file(s)"));
    assert!(shows(&h, "Nothing in Radarr's queue."));
    save(&h, &out, "3b-downloads");
    click_nth(&mut h, "Remove…", 0);
    assert!(shows(&h, "Remove from Sonarr's queue?"));
    save(&h, &out, "3c-remove");
    click(&mut h, "Remove and blocklist");
    wait_until(&mut h, "removed", |g| {
        g.app
            .status
            .as_ref()
            .is_some_and(|s| s.text.contains("blocklisted"))
    });
    let removed: Vec<String> = seen
        .lock()
        .unwrap()
        .iter()
        .filter(|r| r.method == "DELETE")
        .map(|r| r.target.clone())
        .collect();
    assert_eq!(
        removed,
        ["/sonarr/api/v3/queue/5?removeFromClient=true&blocklist=true"]
    );
    // The download Sonarr didn't import: imported by hand (what Sonarr
    // can place is picked; the rest isn't).
    click(&mut h, "Import…");
    wait(&mut h, "its files", |g| shows(g, "Show - 01.mkv"));
    assert!(shows(&h, "Import 1 file"));
    click(&mut h, "Import 1 file");
    wait_until(&mut h, "imported", |g| {
        g.app
            .status
            .as_ref()
            .is_some_and(|s| s.text == "Sonarr is importing 1 file")
    });
    let import = sent("POST", "/sonarr/api/v3/command")
        .into_iter()
        .rfind(|c| c["name"] == "ManualImport")
        .unwrap();
    assert_eq!(import["importMode"], "move");
    assert_eq!(import["files"][0]["seriesId"], 99);
    assert_eq!(import["files"][0]["episodeIds"], json!([990]));
    assert_eq!(import["files"][0]["downloadId"], "QB123");
    // Several at once: picked with their boxes (here, all of them).
    click(&mut h, "Select all");
    assert!(shows(&h, "2 selected"));
    save(&h, &out, "3d-picked");
    click(&mut h, "Remove selected…");
    assert!(shows(&h, "Remove 2 downloads from the queue?"));
    click(&mut h, "Remove");
    wait_until(&mut h, "removed both", |g| {
        g.app
            .status
            .as_ref()
            .is_some_and(|s| s.text == "Removed 2 from Sonarr's queue")
    });
    let bulk: Vec<Value> = sent("DELETE", "/sonarr/api/v3/queue/bulk");
    assert_eq!(bulk, [json!({"ids": [5, 6]})]);
    assert!(h.picked.is_empty(), "nothing left picked");
    click(&mut h, "Library");
    click(&mut h, "Frieren: Beyond Journey’s End");
    wait_until(&mut h, "its page again", has_release);

    // Managing it as in Sonarr: its panel reads the series there.
    wait_until(&mut h, "Sonarr's series", |g| {
        g.app
            .manage
            .as_ref()
            .is_some_and(|m| matches!(m.record, crate::app::discover_ui::Loaded::Ready(_)))
    });
    assert!(shows(&h, "Monitor this series"));
    assert!(shows_containing(&h, "Quality: HD-1080p"));
    // (Episode 2 too, since it was searched for.)
    assert!(shows_containing(&h, "3 of 3 episodes monitored"));
    save(&h, &out, "6a-manage");
    // Episode 2 not watched for, from its row's box: unticked at once, not
    // once the servers are read again; and still, once they are.
    let ticked = |g: &Gui| {
        g.app
            .library
            .find(FRIEREN)
            .and_then(|s| s.remote.as_ref()?.episodes.get(&2))
            .map(|e| e.monitored)
    };
    assert_eq!(ticked(&h), Some(true));
    send(
        &mut h,
        [act(Action::Manage(
            crate::app::manage_ui::ManageAction::SetEpisodesMonitored(vec![2], false),
        ))],
    );
    wait(&mut h, "not watching for it", |g| {
        g.app
            .status
            .as_ref()
            .is_some_and(|s| s.text == "No longer monitoring the episode")
    });
    assert_eq!(
        sent("PUT", "/sonarr/api/v3/episode/monitor").last(),
        Some(&json!({"episodeIds": [12], "monitored": false}))
    );
    assert_eq!(
        ticked(&h),
        Some(false),
        "unticked as soon as Sonarr said so"
    );
    assert!(h.app.servers.refreshing, "the servers are being read again");
    wait_until(&mut h, "the servers read again", |g| {
        !g.app.servers.refreshing
    });
    assert_eq!(ticked(&h), Some(false));
    assert!(shows_containing(&h, "2 of 3 episodes monitored"));
    // And ticked again.
    send(
        &mut h,
        [act(Action::Manage(
            crate::app::manage_ui::ManageAction::SetEpisodesMonitored(vec![2], true),
        ))],
    );
    wait_until(&mut h, "watching for it", |g| {
        g.app
            .status
            .as_ref()
            .is_some_and(|s| s.text == "Monitoring the episode")
    });
    assert_eq!(
        sent("PUT", "/sonarr/api/v3/episode/monitor").last(),
        Some(&json!({"episodeIds": [12], "monitored": true}))
    );
    assert_eq!(ticked(&h), Some(true));
    // The series, not watched for (its box).
    click(&mut h, "Monitor this series");
    wait_until(&mut h, "saved", |g| {
        g.app
            .status
            .as_ref()
            .is_some_and(|s| s.text == "Sonarr stopped monitoring it")
    });
    assert_eq!(
        sent("PUT", "/sonarr/api/v3/series/1").last().unwrap()["monitored"],
        false
    );

    // Its indexers' releases for the season, best first; grabbing one.
    click(&mut h, "Releases");
    wait(&mut h, "releases", |g| {
        shows(g, "[Group] Frieren S01 (BD 1080p)")
    });
    assert!(shows(&h, "720p is not wanted in profile"));
    save(&h, &out, "6b-releases");
    click(&mut h, "Grab");
    wait(&mut h, "grabbed", |g| shows(g, "Sent ✓"));
    assert_eq!(
        sent("POST", "/sonarr/api/v3/release").last(),
        Some(&json!({"guid": "s1", "indexerId": 1}))
    );
    // An episode's, from its row.
    click_nth(&mut h, "Releases…", 1);
    wait(&mut h, "episode 2's", |g| {
        shows(g, "[Group] Frieren - 02 (1080p)")
    });
    assert!(
        seen.lock()
            .unwrap()
            .iter()
            .any(|r| r.target.contains("/release?episodeId=12"))
    );

    // Its files: what's in them; deleting one (asking first).
    click(&mut h, "Files");
    wait(&mut h, "files", |g| {
        shows_containing(g, "Bluray-1080p · Group")
    });
    save(&h, &out, "6c-files");
    click(&mut h, "Delete…");
    assert!(shows(&h, "Delete 1 file?"));
    click(&mut h, "Delete");
    wait_until(&mut h, "deleted", |g| {
        g.app
            .status
            .as_ref()
            .is_some_and(|s| s.text == "Deleted 1 file")
    });
    assert_eq!(
        sent("DELETE", "/sonarr/api/v3/episodefile/bulk"),
        [json!({"episodeFileIds": [100]})]
    );

    // What happened to it (only this anime's episodes).
    click(&mut h, "History");
    wait(&mut h, "history", |g| shows(g, "Imported"));
    assert!(!shows(&h, "Some other anime of the series"));
    save(&h, &out, "6d-history");

    // Renaming its files, previewed first.
    click(&mut h, "Overview");
    click(&mut h, "Rename files…");
    wait(&mut h, "the new names", |g| {
        shows_containing(g, "The Journey's End.mkv")
    });
    click(&mut h, "Rename 1 file");
    wait_until(&mut h, "renaming", |g| {
        g.app
            .status
            .as_ref()
            .is_some_and(|s| s.text == "Renaming 1 file")
    });
    assert!(sent("POST", "/sonarr/api/v3/command").contains(&json!(
        {"name": "RenameFiles", "seriesId": 1, "files": [100]}
    )));

    // Its settings: another quality profile.
    click(&mut h, "Edit…");
    wait(&mut h, "the form", |g| shows(g, "Quality profile"));
    save(&h, &out, "6e-edit");
    let mut changed = h.app.manage.as_ref().unwrap().edit.clone().unwrap();
    changed.profile = 6;
    send(
        &mut h,
        [act(Action::Manage(
            crate::app::manage_ui::ManageAction::ChangeEdit(changed),
        ))],
    );
    // A new tag, given to it.
    wait(&mut h, "its tags", |g| shows(g, "anime"));
    type_into(&mut h, "manage-new-tag", "favourite", true);
    wait(&mut h, "the new tag", |g| {
        g.app
            .manage
            .as_ref()
            .and_then(|m| m.edit.as_ref())
            .is_some_and(|e| e.tags == [2])
    });
    assert_eq!(
        sent("POST", "/sonarr/api/v3/tag"),
        [json!({"label": "favourite"})]
    );
    click(&mut h, "Save");
    wait_until(&mut h, "saved", |g| {
        g.app.status.as_ref().is_some_and(|s| s.text == "Saved")
    });
    let saved = sent("PUT", "/sonarr/api/v3/series/1");
    assert_eq!(saved.last().unwrap()["qualityProfileId"], 6);
    assert_eq!(saved.last().unwrap()["tags"], json!([2]));

    // An episode's details: what Sonarr says of it.
    click_nth(&mut h, "Details", 1);
    wait(&mut h, "episode 2's details", |g| {
        shows_containing(g, "travel to a village to see the sunrise")
    });
    assert!(shows_containing(
        &h,
        "S01E02 · It Didn't Have to Be Magic..."
    ));
    save(&h, &out, "6g-episode");
    click(&mut h, "Hide details");

    // Importing by hand from a folder: the file Sonarr can't place is
    // given an episode.
    click(&mut h, "Manual import…");
    type_into(&mut h, "import-folder", "/downloads", true);
    wait(&mut h, "the folder's files", |g| {
        shows(g, "Show - NCOP.mkv")
    });
    assert!(shows(&h, "Unknown episode") && shows(&h, "S01E01"));
    send(
        &mut h,
        [act(Action::Import(
            crate::app::import_ui::ImportAction::Assign(1, 12),
        ))],
    );
    save(&h, &out, "6h-import");
    click(&mut h, "Copy");
    click(&mut h, "Import 2 files");
    wait_until(&mut h, "imported", |g| {
        g.app
            .status
            .as_ref()
            .is_some_and(|s| s.text == "Sonarr is importing 2 files")
    });
    let import = sent("POST", "/sonarr/api/v3/command")
        .into_iter()
        .rfind(|c| c["name"] == "ManualImport")
        .unwrap();
    assert_eq!(import["importMode"], "copy");
    let mut episodes: Vec<Value> = import["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["episodeIds"].clone())
        .collect();
    episodes.sort_by_key(|e| e.to_string());
    assert_eq!(episodes, [json!([12]), json!([990])]);
    assert!(seen.lock().unwrap().iter().any(|r| {
        r.target
            .contains("manualimport?folder=%2Fdownloads&seriesId=1")
    }));

    // Refresh & scan; and deleting it from Sonarr (asking first).
    click(&mut h, "Refresh & scan");
    wait_until(&mut h, "refreshing", |g| {
        g.app
            .status
            .as_ref()
            .is_some_and(|s| s.text.contains("refreshing"))
    });
    assert!(sent("POST", "/sonarr/api/v3/command").contains(&json!(
        {"name": "RefreshSeries", "seriesId": 1}
    )));
    click(&mut h, "Delete…");
    assert!(shows(&h, "Delete from Sonarr?"));
    save(&h, &out, "6f-delete");
    click(&mut h, "Don't let import lists add it back");
    click(&mut h, "Delete, keep files");
    wait_until(&mut h, "deleted from Sonarr", |g| {
        g.app
            .status
            .as_ref()
            .is_some_and(|s| s.text == "Deleted from Sonarr")
    });
    assert!(seen.lock().unwrap().iter().any(|r| r.method == "DELETE"
        && r.target == "/sonarr/api/v3/series/1?deleteFiles=false&addImportListExclusion=true"));

    // Streaming episode 1 from Jellyfin (the simulator doesn't run tasks:
    // what Jellyfin says about the file is read here).
    let jelly = h.app.jellyfin().unwrap();
    let rt = tokio::runtime::Runtime::new().unwrap();
    let playable = rt.block_on(jelly.playable("je1")).unwrap();
    let _ = h.open_stream(FRIEREN, 1, playable.clone());
    assert!(
        h.player.is_some(),
        "{:?}",
        h.app.status.as_ref().map(|s| &s.text)
    );
    let subs = rt.block_on(jelly.text_subtitles(&playable));
    h.player.as_mut().unwrap().subs_loaded(Arc::new(subs));
    let p = h.player.as_ref().unwrap();
    let labels: Vec<String> = p.tracks.iter().map(crate::player::Track::label).collect();
    assert_eq!(labels, ["Japanese · FLAC 1.0", "English · Full Subtitles"]);
    assert_eq!((p.audio, p.subs), (Some(0), Some(0)), "your languages");
    wait(&mut h, "playing", |g| {
        g.player.as_ref().unwrap().position() > 0.5
    });
    send(&mut h, [Message::Player(player::Msg::Frame)]);
    assert!(
        h.player.as_ref().unwrap().overlay.is_some(),
        "Jellyfin's subtitles, by libass"
    );
    save(&h, &out, "4-streaming");
    send(&mut h, [Message::Player(player::Msg::TogglePause)]);
    wait(&mut h, "paused", |g| g.player.as_ref().unwrap().paused());
    send(&mut h, [Message::Player(player::Msg::Back)]);
    wait_until(&mut h, "Jellyfin told", |_| {
        !sent("POST", "/jf/UserItems/je1/UserData").is_empty()
    });
    let told = &sent("POST", "/jf/UserItems/je1/UserData")[0];
    assert!(
        told["PlaybackPositionTicks"].as_i64().unwrap() > 5_000_000,
        "{told}"
    );

    // Saved offline (from its stream: downloads aren't allowed), then
    // played from here, then its copy removed.
    click(&mut h, "↓ Save offline");
    wait_until(&mut h, "saved offline", |g| {
        g.app.offline_copy(FRIEREN, 1).is_some()
    });
    let copy = h.app.offline_copy(FRIEREN, 1).unwrap().clone();
    assert!(
        copy.starts_with(base.join("downloads").join("Offline")),
        "{copy:?}"
    );
    assert_eq!(copy.file_name().unwrap(), "Frieren - S01E01.mkv");
    assert_eq!(std::fs::read(&copy).unwrap(), video_bytes2);
    assert!(shows(&h, "Offline ✓"));
    save(&h, &out, "4b-offline");
    send(
        &mut h,
        [act(Action::Player(PlayerAction::Play {
            id: FRIEREN,
            episode: 1,
        }))],
    );
    assert_eq!(
        h.player.as_ref().map(|p| p.path.clone()),
        Some(copy.clone()),
        "the copy plays"
    );
    send(&mut h, [Message::Player(player::Msg::Back)]);
    click(&mut h, "Remove offline copy");
    assert!(!copy.exists());
    assert!(h.app.offline_copy(FRIEREN, 1).is_none());

    // An anime not on the servers yet.
    let link_click = crate::browse::Media {
        id: LINK_CLICK,
        english: Some("Link Click".into()),
        format: Some("ONA".into()),
        episodes: Some(11),
        ..Default::default()
    };
    send(
        &mut h,
        [act(Action::OpenMedia(
            Box::new(link_click),
            Origin::Discover,
        ))],
    );
    wait_for(&mut h, "+  Add to Sonarr");
    assert!(shows(&h, "Not on your servers"));
    save(&h, &out, "5-not-on-servers");
    click(&mut h, "+  Add to Sonarr");
    wait_until(&mut h, "added", |g| {
        g.app
            .status
            .as_ref()
            .is_some_and(|s| s.text == "Added Link Click to Sonarr")
    });
    let added = &sent("POST", "/sonarr/api/v3/series")[0];
    assert_eq!(added["seriesType"], "anime");
    assert_eq!(added["rootFolderPath"], "/tv/anime");
    assert_eq!(added["seasons"][0]["monitored"], true);
    assert_eq!(
        added["seasons"][1]["monitored"], false,
        "just the anime's season"
    );

    // Back to the library on this computer, as it was.
    click(&mut h, "Settings");
    click(&mut h, "On this computer");
    assert!(!h.app.servers_mode());
    let titles: Vec<&str> = h.app.library.series.iter().map(|s| s.title()).collect();
    assert_eq!(titles, ["On this computer"]);
    assert!(base.join("state").join("servers-library.json").exists());
}

fn rt_block<T>(f: impl std::future::Future<Output = T>) -> T {
    static RT: std::sync::OnceLock<tokio::runtime::Runtime> = std::sync::OnceLock::new();
    RT.get_or_init(|| tokio::runtime::Runtime::new().unwrap())
        .block_on(f)
}

/// Old downloads move into the library: a finished Usenet download in the
/// old download folder, and an old remux folder named after the series.
#[test]
#[ignore = "renders screenshots"]
fn moves_old_downloads_into_the_library() {
    let _net = crate::mock_http::real();
    use crate::debrid::jobs::tests::make_torrent;
    use crate::library::NewSeries;
    use crate::mock_http::{Resp, mock};
    use crate::usenet::fake::{FakeProvider, Options, upload};
    use crate::usenet::indexers::{Indexer, NzbLink};

    let rt = tokio::runtime::Runtime::new().unwrap();
    let (base, out) = dir("library-move-screens");
    let base = base.path();
    let episode: Vec<u8> = (0..120_000u32).map(|i| (i % 241) as u8).collect();
    let torrent = make_torrent("[Group] Show", &[("Show - 01.mkv", 120_000)]);
    let hash = crate::engine::info_hash_of(&torrent).unwrap();
    let listing = crate::engine::listing_from_bytes(torrent).unwrap();
    let up = upload("mv", &[("Show - 01.mkv", &episode)], 40_000, 8192, 4);
    let fake = rt.block_on(FakeProvider::start(up.articles.clone(), Options::default()));
    let nzb = up.nzb().into_bytes();
    let server = rt.block_on(mock(move |_| Resp::binary(200, nzb.clone())));
    let links = vec![NzbLink {
        indexer: Indexer::TsukiHime,
        url: format!("{server}/nzb/0"),
    }];
    let mut usenet = crate::usenet::Config::default();
    usenet.add(fake.provider("Fake News"));
    usenet
        .save(&base.join("state").join("usenet.json"))
        .unwrap();

    let mut h = app_harness(base);
    let downloads = base.join("downloads");
    let library = base.join("Anime");
    {
        let a = &mut h.app;
        a.settings.library_dir = library.clone();
        let new = NewSeries {
            anilist_id: 5,
            english: Some("Show".into()),
            ..Default::default()
        };
        a.library.record([hash.clone()], &new, &library);
        // An old remux, in a folder named after the series.
        std::fs::create_dir_all(downloads.join("Show")).unwrap();
        std::fs::write(
            downloads.join("Show").join("Show - 02.mkv"),
            b"remuxed episode 2",
        )
        .unwrap();
        // An old download, finishing outside the library.
        a.usenet
            .manager
            .add(&listing, &[0], downloads.join("[Group] Show"), links)
            .unwrap();
    }
    let folder = library.join("Show");
    wait_until(&mut h, "moved", |g| {
        g.app.usenet.manager.views().is_empty()
            && folder.join("Show - 01.mkv").exists()
            && folder.join("Show - 02.mkv").exists()
    });
    save(&h, &out, "library-moved");
    assert!(std::fs::read(folder.join("Show - 01.mkv")).unwrap() == episode);
    assert_eq!(
        std::fs::read(folder.join("Show - 02.mkv")).unwrap(),
        b"remuxed episode 2"
    );
    assert!(
        !downloads.join("Show").exists() && !downloads.join("[Group] Show").exists(),
        "emptied folders go"
    );
    assert!(downloads.exists(), "the downloads folder stays");
    assert!(h.app.settings.migrated);
}

/// Episodes in the library get default tracks from the language
/// preferences (the library's, then the series' own), with every track
/// kept; files that aren't Matroska are noted, not retried.
#[test]
#[ignore = "renders screenshots"]
fn library_episodes_get_default_tracks() {
    let _net = crate::mock_http::real();
    use crate::library::NewSeries;
    use crate::prefs::{LangPrefs, SubType};

    let (base, _out) = dir("library-defaults-screens");
    let base = base.path();
    let mut h = app_harness(base);
    let library = base.join("downloads");
    let folder = {
        let new = NewSeries {
            anilist_id: 9,
            english: Some("Show".into()),
            ..Default::default()
        };
        h.app.library.add(&new, &library).folder.clone()
    };
    std::fs::create_dir_all(&folder).unwrap();
    // Like a real WEB-DL: everything "default", languages partly in names.
    let tracks = [
        (1, 1, "und", "Video", None),
        (2, 2, "jpn", "Japanese", None),
        (3, 2, "und", "English", None),
        (4, 17, "und", "English (Full Subtitle)", None),
        (5, 17, "und", "English (Signs)", Some(0)),
        (6, 17, "spa", "Spanish", None),
    ];
    for ep in ["Show - 01.mkv", "Show - 02.mkv"] {
        std::fs::write(folder.join(ep), crate::mkv::tests::with_tracks(&tracks)).unwrap();
    }
    std::fs::write(folder.join("Show - 03.mp4"), b"not matroska").unwrap();
    let defaults = |name: &str| -> Vec<u64> {
        let info = crate::mkv::probe(&folder.join(name)).unwrap();
        assert_eq!(info.tracks.len(), 6, "every track kept");
        info.tracks
            .iter()
            .filter(|t| t.default)
            .map(|t| t.number)
            .collect()
    };
    let done = |g: &Gui| {
        g.app
            .library
            .find(9)
            .is_some_and(|s| g.app.pending_defaults(s, &Default::default()).is_empty())
    };

    // The library's preferences: Japanese audio, full English subtitles.
    wait_until(&mut h, "defaults set", done);
    assert_eq!(defaults("Show - 01.mkv"), [1, 2, 4]);
    assert_eq!(defaults("Show - 02.mkv"), [1, 2, 4]);
    let applied = h.app.library.find(9).unwrap().applied.clone();
    assert!(
        applied["Show - 03.mp4"].error.is_some(),
        "not Matroska: noted"
    );

    // This series as an English dub: English audio, signs only.
    h.app.library.find_mut(9).unwrap().prefs = Some(LangPrefs {
        audio: "eng".into(),
        subtitles: Some("eng".into()),
        sub_type: SubType::Auto,
    });
    h.app.recheck_defaults();
    wait_until(&mut h, "defaults changed", done);
    assert_eq!(defaults("Show - 01.mkv"), [1, 3, 5]);
    assert_eq!(defaults("Show - 02.mkv"), [1, 3, 5]);
}

/// The library as the front page, a series' page with its AniList details
/// (AniList and SeaDex are mocks), its own languages, the library's
/// languages dialog, episodes to the playlist and to download, remuxing
/// one, and taking the series out of the library.
#[test]
#[ignore = "renders screenshots"]
fn library_and_series_pages() {
    let _net = crate::mock_http::mocked();
    use crate::library::NewSeries;
    use crate::mock_http::{mock, reply};
    use serde_json::json;

    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            *crate::seadex::ANILIST_BASE.lock().unwrap() = None;
            *crate::seadex::SEADEX_BASE.lock().unwrap() = None;
            *crate::seadex::KITSU_BASE.lock().unwrap() = None;
            *crate::nyaa::DOWNLOAD_BASE.lock().unwrap() = None;
        }
    }
    let rt = tokio::runtime::Runtime::new().unwrap();
    let (base, out) = dir("library-pages-screens");
    let base = base.path();
    // SeaDex's pick for Frieren: a batch with episodes 1–4.
    let names = [
        "Frieren - 01.mkv",
        "Frieren - 02.mkv",
        "Frieren - 03.mkv",
        "Frieren - 04.mkv",
    ];
    let torrent =
        crate::debrid::jobs::tests::make_torrent("[Group] Frieren", &names.map(|n| (n, 1000u64)));
    let server = rt.block_on(mock(move |req| {
        if req.target.starts_with("/kitsu") {
            return reply(200, json!({"data": [], "included": []}));
        }
        if req.target == "/download/777.torrent" {
            return crate::mock_http::Resp::binary(200, torrent.clone());
        }
        if req.target.starts_with("/seadex") {
            return reply(
                200,
                json!({"items": [{"alID": 1, "notes": "", "expand": {"trs": [{
                "releaseGroup": "Group", "isBest": true, "dualAudio": false, "tracker": "Nyaa",
                "url": "https://nyaa.si/view/777", "infoHash": "a".repeat(40),
                "files": [{"length": 1000}]}]}}]}),
            );
        }
        let body: serde_json::Value = serde_json::from_slice(&req.body).unwrap();
        let airing = body["variables"]["id"] == 1;
        reply(
            200,
            json!({"data": {"Media": {
            "title": {"native": if airing { "葬送のフリーレン" } else { "時光代理人" }},
            "description": "An elf mage outlives her party.<br><br>\n(Source: Crunchyroll)",
            "genres": ["Adventure", "Drama", "Fantasy"], "averageScore": 90,
            "status": if airing { "RELEASING" } else { "FINISHED" }, "format": "TV",
            "episodes": if airing { 28 } else { 11 },
            "duration": 24, "season": "FALL", "seasonYear": 2023, "source": "MANGA",
            "studios": {"nodes": [{"name": "Madhouse"}]},
            "startDate": {"year": 2023, "month": 9, "day": 29},
            "nextAiringEpisode": if airing { json!({"episode": 5, "airingAt": 1_800_000_000}) }
                else { json!(null) }}}}),
        )
    }));
    *crate::seadex::ANILIST_BASE.lock().unwrap() = Some(format!("{server}/anilist"));
    *crate::seadex::SEADEX_BASE.lock().unwrap() = Some(format!("{server}/seadex"));
    *crate::seadex::KITSU_BASE.lock().unwrap() = Some(format!("{server}/kitsu"));
    *crate::nyaa::DOWNLOAD_BASE.lock().unwrap() = Some(server.clone());
    let _reset = Reset;

    let mut h = app_harness(base);
    let library = base.join("downloads");
    let tracks = [
        (1, 1, "und", "Video", None),
        (2, 2, "jpn", "Japanese", None),
        (3, 17, "eng", "English", None),
    ];
    for (id, title, eps) in [(1u64, "Frieren", 2), (2, "Link Click", 1)] {
        let new = NewSeries {
            anilist_id: id,
            english: Some(title.into()),
            format: Some("TV".into()),
            year: Some(2023),
            ..Default::default()
        };
        let folder = h.app.library.add(&new, &library).folder.clone();
        std::fs::create_dir_all(&folder).unwrap();
        for ep in 1..=eps {
            std::fs::write(
                folder.join(format!("{title} - 0{ep}.mkv")),
                crate::mkv::tests::with_tracks(&tracks),
            )
            .unwrap();
        }
    }
    wait_until(&mut h, "details", |g| {
        g.app.library.series.iter().all(|s| s.details.is_some()) && g.app.pages.stats.len() == 2
    });
    save(&h, &out, "library-1-home");
    assert!(shows_containing(&h, "2 series"));
    assert!(shows(&h, "2 of 28 episodes"));
    assert!(shows(&h, "Finished airing"));

    // The library's languages.
    click(&mut h, "Change…");
    save(&h, &out, "library-2-languages");
    assert!(
        !shows(&h, "Signs & songs only, for watching a dub"),
        "only the chosen kind's help shows"
    );
    click(&mut h, "Cancel");
    assert!(h.app.pages.languages.is_none());

    // A series' page: its card is the button.
    click(&mut h, "Frieren");
    wait_until(
        &mut h,
        "series page",
        |g| matches!(&g.app.page, Page::Anime(ap) if ap.opened_from_library() && ap.anime.entry.is_some()),
    );
    save(&h, &out, "library-3-series");
    assert!(shows(&h, "In your library"));
    assert!(shows_containing(&h, "Airing: episode 5"));
    assert!(shows(&h, "Adventure") && shows(&h, "Fantasy"));
    assert!(shows_containing(&h, "An elf mage outlives her party."));

    // Its own languages.
    click(&mut h, "Use different languages for this series");
    assert!(h.app.library.find(1).unwrap().prefs.is_some());
    save(&h, &out, "library-4-own-languages");

    // Every episode is listed: 2 of 28 here; the release has 3 and 4.
    wait_until(
        &mut h,
        "the release's files",
        |g| matches!(&g.app.page, Page::Anime(ap) if g.app.coverage(ap).has(4)),
    );
    assert!(shows_containing(&h, "2 of 28 in your library"));
    assert!(shows(&h, "↓  Download 2 missing"));
    // Each episode's release, read from its file: Japanese audio only.
    wait_until(&mut h, "the episodes' releases", |g| {
        g.app.episode_release(1, 1).is_some() && g.app.episode_release(1, 2).is_some()
    });
    assert_eq!(h.app.episode_release(1, 1).unwrap().dual_audio, Some(false));
    assert_eq!(count(&h, "Japanese only"), 2);
    save(&h, &out, "library-5-episodes");

    // Episodes to the playlist: one from its row, then the rest.
    assert!(h.app.playlist.items.is_empty());
    click_nth(&mut h, "+ Playlist", 0);
    let titles = |g: &Gui| {
        g.app
            .playlist
            .items
            .iter()
            .map(|i| i.title.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(titles(&h), ["Frieren - 01"]);
    assert!(shows(&h, "In playlist"));
    assert!(shows(&h, "Added 1 episode to the playlist"));
    click(&mut h, "+ Playlist (1)");
    assert_eq!(titles(&h), ["Frieren - 01", "Frieren - 02"]);
    assert_eq!(
        h.app.playlist.items[1].path,
        library.join("Frieren").join(names[1])
    );
    assert_eq!(count(&h, "In playlist"), 2);
    assert!(shows(&h, "All in the playlist"), "nothing left to add");
    save(&h, &out, "library-5b-playlist");

    // One episode: a torrent with just that file, into the series' folder.
    click_nth(&mut h, "↓ Download", 0);
    wait_until(&mut h, "episode 3 downloading", |g| {
        g.app.engine().is_some_and(|e| e.torrents().len() == 1)
    });
    let engine = h.app.engine().unwrap();
    let (_, t) = engine.torrents().into_iter().next().unwrap();
    assert_eq!(t.only_files(), Some(vec![2]), "just episode 3");
    assert_eq!(t.output_folder(), library.join("Frieren"));
    wait_until(&mut h, "a progress bar", |g| {
        g.app
            .pages
            .stats
            .get(&1)
            .is_some_and(|s| s.progress.contains_key(&3))
    });
    save(&h, &out, "library-6-downloading");
    assert!(
        shows_containing(&h, "2 of 28 in your library"),
        "a file still downloading isn't in the library yet"
    );
    assert!(shows(&h, "0%"), "its progress instead");
    assert!(shows(&h, "Not out yet"), "episodes 5–28 haven't aired");
    assert_eq!(count(&h, "↓ Download"), 1, "just episode 4 to download");
    // The rest of what the release has joins it.
    click(&mut h, "↓  Download 1 missing");
    wait_until(&mut h, "episodes 3 and 4", |g| {
        g.app
            .engine()
            .unwrap()
            .torrents()
            .first()
            .is_some_and(|(_, t)| t.only_files() == Some(vec![2, 3]))
    });

    // Remux one episode from the library, and come back.
    click_nth(&mut h, "Remux…", 0);
    wait_until(
        &mut h,
        "remux page",
        |g| matches!(&g.app.page, Page::Remux(rp) if rp.analysis.is_some()),
    );
    let Page::Remux(rp) = &h.app.page else {
        panic!("remux page")
    };
    assert_eq!(
        rp.series.files,
        [library.join("Frieren").join("Frieren - 01.mkv")]
    );
    save(&h, &out, "library-7-remux-episode");
    click(&mut h, "← Back");
    assert!(
        matches!(&h.app.page, Page::Anime(ap) if ap.anime.anilist_id == 1),
        "back to the series"
    );

    // Out of the library: asked first, then its files go.
    click(&mut h, "Remove");
    assert!(shows(&h, "Remove Frieren?"));
    save(&h, &out, "library-8-remove");
    click(&mut h, "Remove and delete");
    assert!(h.app.library.find(1).is_none());
    assert!(!library.join("Frieren").exists(), "files deleted");
    assert!(matches!(h.app.page, Page::Home));
}

/// A download that can't finish one way is handed on: Usenet (its NZB is
/// gone) to the debrid service (which rejects the key), then to BitTorrent
/// here, which is started for it.
#[test]
#[ignore = "renders screenshots"]
fn failed_downloads_fall_back_to_torrents() {
    let _net = crate::mock_http::real();
    use crate::debrid::jobs::tests::make_torrent;
    use crate::debrid::{Config, Provider};
    use crate::mock_http::{mock, reply};
    use crate::usenet::fake::{FakeProvider, Options};
    use crate::usenet::indexers::{Indexer, NzbLink};
    use serde_json::json;

    let rt = tokio::runtime::Runtime::new().unwrap();
    let (base, out) = dir("handover-screens");
    let base = base.path();
    let torrent = make_torrent("[Group] Show S01", &[("Show - 01.mkv", 50_000)]);
    let hash = crate::engine::info_hash_of(&torrent).unwrap();
    let listing = crate::engine::listing_from_bytes(torrent).unwrap();
    let server = rt.block_on(mock(|req| match req.target.split('?').next().unwrap() {
        "/nzb/gone" => reply(404, json!({"error": "not found"})),
        _ => reply(
            403,
            json!({"success": false, "error": "BAD_TOKEN", "detail": "The token is invalid.",
                "data": null}),
        ),
    }));
    let fake = rt.block_on(FakeProvider::start(Default::default(), Options::default()));
    let mut usenet = crate::usenet::Config::default();
    usenet.add(fake.provider("Fake News"));
    usenet
        .save(&base.join("state").join("usenet.json"))
        .unwrap();
    // TorBox mode, so BitTorrent isn't running (the key is added below, for the mock).
    Config {
        enabled: true,
        provider: Provider::TorBox,
        ..Default::default()
    }
    .save(&base.join("state").join("debrid.json"))
    .unwrap();

    let mut h = app_harness(base);
    assert!(matches!(h.app.engine, EngineState::Off));
    {
        let a = &mut h.app;
        a.debrid
            .manager
            .use_base_for_test(Provider::TorBox, &server);
        a.debrid.config.keys.insert(Provider::TorBox, "key".into());
        a.debrid.manager.set_keys(a.debrid.config.keys.clone());
        let gone = vec![NzbLink {
            indexer: Indexer::AnimeTosho,
            url: format!("{server}/nzb/gone"),
        }];
        a.usenet
            .manager
            .add(&listing, &[0], base.join("downloads").join("Show"), gone)
            .unwrap();
    }
    wait_until(&mut h, "a torrent here", |g| {
        g.app.usenet.manager.views().is_empty()
            && g.app.debrid.manager.views().is_empty()
            && g.app.engine().is_some_and(|e| {
                e.torrents()
                    .iter()
                    .any(|(_, t)| t.info_hash().as_string() == hash)
            })
    });
    click(&mut h, "Downloads");
    save(&h, &out, "handover");
    let engine = h.app.engine().unwrap();
    let (_, t) = engine.torrents().into_iter().next().unwrap();
    assert_eq!(
        t.output_folder(),
        base.join("downloads").join("Show"),
        "same folder"
    );
    assert_eq!(t.only_files(), Some(vec![0]), "same files");
}

/// Your lists (mock AniList and MyAnimeList): signing in to both from
/// Settings, the entry on the library card, changing the score there and
/// the status on the series page (to both), and a failed save put back.
#[test]
#[ignore = "renders screenshots"]
fn tracks_lists_on_anilist_and_mal() {
    let _net = crate::mock_http::mocked();
    use super::library::change;
    use crate::library::NewSeries;
    use crate::mock_http::{mock, reply};
    use crate::tracking::{Change, Endpoints, Service, Status};
    use serde_json::{Value, json};
    use std::collections::HashMap;
    use std::sync::Mutex;

    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            *crate::seadex::SEADEX_BASE.lock().unwrap() = None;
            *crate::nyaa::DOWNLOAD_BASE.lock().unwrap() = None;
        }
    }
    #[derive(Default)]
    struct Sites {
        anilist_saves: Vec<Value>,
        mal_patches: Vec<HashMap<String, String>>,
        fail_mal: bool,
    }
    let sites: Arc<Mutex<Sites>> = Arc::default();
    let log = sites.clone();
    let rt = tokio::runtime::Runtime::new().unwrap();
    let (base, out) = dir("tracking-screens");
    let base = base.path();
    let server = rt.block_on(mock(move |req| {
        if let Some(r) = details_reply(req) {
            return r;
        }
        let path = req.target.split('?').next().unwrap().to_owned();
        let auth = req
            .headers
            .get("authorization")
            .cloned()
            .unwrap_or_default();
        match (req.method.as_str(), path.as_str()) {
            (_, p) if p.starts_with("/seadex") => reply(
                200,
                json!({"items": [{"alID": 1, "notes": "", "expand": {"trs": [{
                "releaseGroup": "Group", "isBest": true, "dualAudio": false, "tracker": "Nyaa",
                "url": "https://nyaa.si/view/777", "infoHash": "a".repeat(40),
                "files": [{"length": 1000}]}]}}]}),
            ),
            ("POST", "/graphql") => {
                let body: Value = serde_json::from_slice(&req.body).unwrap();
                let (q, vars) = (
                    body["query"].as_str().unwrap().to_owned(),
                    body["variables"].clone(),
                );
                if q.contains("idMal") && !q.contains("MediaListCollection") {
                    return reply(
                        200,
                        json!({"data": {"Page": {"media": [{"id": 1, "idMal": 52991}]}}}),
                    );
                }
                assert_eq!(auth, "Bearer al-token");
                if q.contains("Viewer") {
                    reply(200, json!({"data": {"Viewer": {"id": 77, "name": "jake"}}}))
                } else if q.contains("MediaListCollection") {
                    reply(
                        200,
                        json!({"data": {"MediaListCollection": {"hasNextChunk": false, "lists": [
                        {"entries": [{"mediaId": 1, "status": "CURRENT", "progress": 2,
                            "score": 7.5}]}]}}}),
                    )
                } else {
                    let mut sites = log.lock().unwrap();
                    sites.anilist_saves.push(vars.clone());
                    // (What isn't sent stays.)
                    let last = |k: &str, before: Value| {
                        (sites.anilist_saves.iter().rev())
                            .map(|v| v[k].clone())
                            .find(|v| !v.is_null())
                            .unwrap_or(before)
                    };
                    let score = last("score", json!(75)).as_f64().unwrap() / 10.0;
                    reply(
                        200,
                        json!({"data": {"SaveMediaListEntry": {"mediaId": 1,
                            "status": last("status", json!("CURRENT")),
                            "progress": last("progress", json!(2)), "score": score}}}),
                    )
                }
            }
            ("POST", "/anilist/token") => {
                let body: Value = serde_json::from_slice(&req.body).unwrap();
                assert_eq!(
                    (body["code"].as_str(), body["client_secret"].as_str()),
                    (Some("c0de"), Some("s3cret"))
                );
                reply(
                    200,
                    json!({"access_token": "al-token", "expires_in": 31536000}),
                )
            }
            ("POST", "/mal/token") => reply(
                200,
                json!({"access_token": "mal-token", "refresh_token": "r", "expires_in": 2678400}),
            ),
            ("GET", "/mal/api/users/@me") => reply(200, json!({"name": "jake_mal"})),
            ("GET", "/mal/api/users/@me/animelist") => reply(
                200,
                json!({"data": [{"node": {"id": 52991}, "list_status": {"status": "watching",
                    "score": 8, "num_episodes_watched": 2, "is_rewatching": false}}],
                    "paging": {}}),
            ),
            ("PATCH", "/mal/api/anime/52991/my_list_status") => {
                let f = req.form();
                let mut sites = log.lock().unwrap();
                sites.mal_patches.push(f.clone());
                if sites.fail_mal {
                    return reply(500, json!({"error": "oops"}));
                }
                let last = |k: &str, before: &str| {
                    (sites.mal_patches.iter().rev())
                        .find_map(|f| f.get(k).cloned())
                        .unwrap_or(before.to_owned())
                };
                let number = |k: &str, before: &str| last(k, before).parse::<u32>().unwrap();
                reply(
                    200,
                    json!({"status": last("status", "watching"), "score": number("score", "8"),
                    "num_episodes_watched": number("num_watched_episodes", "2"),
                    "is_rewatching": last("is_rewatching", "false") == "true"}),
                )
            }
            _ => reply(404, json!({})),
        }
    }));
    let _details = DetailsMocked::at(&server);
    *crate::seadex::SEADEX_BASE.lock().unwrap() = Some(format!("{server}/seadex"));
    *crate::nyaa::DOWNLOAD_BASE.lock().unwrap() = Some(server.clone());
    let _reset = Reset;

    let mut h = app_harness(base);
    h.app.tracking.endpoints = Endpoints {
        anilist_auth: format!("{server}/anilist/authorize"),
        anilist_token: format!("{server}/anilist/token"),
        anilist_api: format!("{server}/graphql"),
        mal_auth: format!("{server}/mal/authorize"),
        mal_token: format!("{server}/mal/token"),
        mal_api: format!("{server}/mal/api"),
        port: 0,
    };
    let library = base.join("downloads");
    let new = NewSeries {
        anilist_id: 1,
        english: Some("Lamp Street".into()),
        format: Some("TV".into()),
        episodes: Some(3),
        ..Default::default()
    };
    let folder = h.app.library.add(&new, &library).folder.clone();
    // Its episodes, on disk (none watched here).
    std::fs::create_dir_all(&folder).unwrap();
    for n in 1..=3 {
        std::fs::write(folder.join(format!("Lamp Street - {n:02}.mkv")), b"video").unwrap();
    }
    send(&mut h, [Message::Tick]);
    assert!(!h.app.tracking.any(), "nothing to show before signing in");

    // Sign in to both, the browser played here.
    click(&mut h, "Settings");
    save(&h, &out, "tracking-1-settings");
    let sign_in_url = |h: &mut Harness| {
        wait_until(h, "the sign-in page", |g| {
            g.app
                .tracking
                .signing_in
                .as_ref()
                .is_some_and(|j| j.url.is_some())
        });
        let url = h
            .app
            .tracking
            .signing_in
            .as_ref()
            .unwrap()
            .url
            .clone()
            .unwrap();
        url::Url::parse(&url)
            .unwrap()
            .query_pairs()
            .into_owned()
            .collect::<HashMap<String, String>>()
    };
    h.app.tracking.config.anilist.client_id = "1234".into();
    // No secret: AniList's sign-in needs one.
    click(&mut h, "Sign in with AniList");
    assert!(h.app.tracking.signing_in.is_none());
    assert!(shows(&h, "Paste the AniList client secret too"));
    type_into(&mut h, "anilist-secret", "s3cret", false);
    assert_eq!(h.app.tracking.config.anilist.client_secret, "s3cret");
    click(&mut h, "Sign in with AniList");
    let q = sign_in_url(&mut h);
    assert_eq!(q["response_type"], "code");
    let back = format!("{}?code=c0de", q["redirect_uri"]);
    rt.spawn(async move {
        reqwest::get(&back).await.unwrap();
    });
    wait_until(&mut h, "AniList", |g| {
        g.app.tracking.signed_in(Service::AniList)
    });
    h.app.tracking.config.mal.client_id = "abc".into();
    click(&mut h, "Sign in with MyAnimeList");
    let q = sign_in_url(&mut h);
    let back = format!("{}?code=c1&state={}", q["redirect_uri"], q["state"]);
    rt.spawn(async move {
        reqwest::get(&back).await.unwrap();
    });
    wait_until(&mut h, "MyAnimeList", |g| {
        g.app.tracking.signed_in(Service::Mal)
    });
    save(&h, &out, "tracking-2-signed-in");
    assert!(shows(&h, "Signed in as jake") && shows(&h, "Signed in as jake_mal"));
    let saved = std::fs::read_to_string(base.join("state").join("tracking.json")).unwrap();
    assert!(
        saved.contains("al-token") && saved.contains("mal-token"),
        "kept for next time"
    );

    // The library card: AniList's entry (watching, 7.5).
    let entry = |g: &Gui, s: Service| g.app.tracking.entry(s, 1).cloned();
    wait_until(&mut h, "both lists", |g| {
        entry(g, Service::AniList).is_some() && entry(g, Service::Mal).is_some()
    });
    click(&mut h, "Library");
    wait_until(&mut h, "its episodes on disk", |g| {
        g.app.on_disk(1).len() == 3
    });
    save(&h, &out, "tracking-3-library");
    assert!(shows(&h, "Watching"), "the card's badge");
    // Next: after the 2 episodes the lists say are watched.
    assert!(shows_containing(&h, "Up next · Episode 3"));
    send(&mut h, [change(1, Change::Score(9.0))]);
    wait_until(&mut h, "saved", |g| {
        g.app.tracking.queue.jobs.is_empty()
            && entry(g, Service::Mal).is_some_and(|e| e.score == 9.0)
    });
    assert_eq!(entry(&h, Service::AniList).unwrap().score, 9.0);
    assert_eq!(
        sites.lock().unwrap().anilist_saves.last().unwrap()["score"],
        90
    );
    assert_eq!(
        sites.lock().unwrap().mal_patches.last().unwrap()["score"],
        "9"
    );

    // The series page: episodes 1 and 2 marked watched, as both lists say,
    // and the 3rd plays next (though none were watched here).
    click(&mut h, "Lamp Street");
    wait_until(&mut h, "details", |g| g.app.details(1).is_some());
    assert_eq!(count(&h, "✓ AniList · MAL"), 2);
    assert!(shows(&h, "▶  Play episode 3"));
    // Completed, on both (all 3 episodes watched).
    send(&mut h, [change(1, Change::Status(Status::Completed))]);
    wait_until(&mut h, "completed", |g| {
        g.app.tracking.queue.jobs.is_empty()
            && entry(g, Service::Mal).is_some_and(|e| e.status == Status::Completed)
    });
    let a = entry(&h, Service::AniList).unwrap();
    assert_eq!((a.status, a.progress), (Status::Completed, 3));
    let mal_sent = sites.lock().unwrap().mal_patches.last().unwrap().clone();
    assert_eq!(
        (
            mal_sent["status"].as_str(),
            mal_sent["num_watched_episodes"].as_str()
        ),
        ("completed", "3")
    );
    assert!(shows(&h, "AniList: Completed · ★ 9 · 3/3"));
    assert_eq!(count(&h, "✓ AniList · MAL"), 3);
    save(&h, &out, "tracking-4-series");

    // MyAnimeList fails to save: it says so, here and in the library, and
    // it's sent again when you say so.
    sites.lock().unwrap().fail_mal = true;
    send(&mut h, [change(1, Change::Status(Status::Rewatching))]);
    wait_until(&mut h, "being told it failed", |g| {
        (g.app.tracking.queue.jobs.iter()).any(|j| j.told)
    });
    assert_eq!(
        entry(&h, Service::AniList).unwrap().status,
        Status::Rewatching
    );
    assert!(shows_containing(
        &h,
        "not saved: MyAnimeList is having trouble (HTTP 500)"
    ));
    save(&h, &out, "tracking-5-not-saved");
    click(&mut h, "Library");
    assert!(shows_containing(
        &h,
        "Lamp Street isn't up to date on MyAnimeList"
    ));
    save(&h, &out, "tracking-6-library");
    click(&mut h, "Settings");
    assert!(shows(&h, "Changes not saved yet"));
    assert!(shows(&h, "MyAnimeList: Rewatching · 3/3"));
    save(&h, &out, "tracking-7-settings");
    sites.lock().unwrap().fail_mal = false;
    click(&mut h, "Try again");
    wait_until(&mut h, "saved after all", |g| {
        g.app.tracking.queue.jobs.is_empty()
    });
    assert!(!shows(&h, "Changes not saved yet"));
    assert!(shows(&h, "Your MyAnimeList list is up to date"));
    let sent = sites.lock().unwrap().mal_patches.last().unwrap().clone();
    assert_eq!(sent["is_rewatching"], "true");

    // Off the lists, from the library card's menu or its page.
    click(&mut h, "Library");
    assert!(!shows_containing(&h, "isn't up to date"));
    click(&mut h, "Lamp Street");
    click(&mut h, "Remove from my lists");
    assert!(shows(&h, "Remove Lamp Street from your lists?"));
    save(&h, &out, "tracking-8-remove");
    click(&mut h, "Cancel");
}

/// Episodes finished in the player go on the lists (mock AniList and
/// MyAnimeList): plan to watch becomes watching at episode 1 (the score
/// kept), and the last episode completes it.
#[test]
#[ignore = "needs GStreamer and ffmpeg"]
fn syncs_watched_episodes_to_the_lists() {
    let _net = crate::mock_http::mocked();
    use crate::library::NewSeries;
    use crate::mock_http::{mock, reply};
    use crate::tracking::{Config, Endpoints, Service, Status};
    use serde_json::{Value, json};
    use std::collections::HashMap;
    use std::sync::Mutex;
    if !crate::gst_video::available() {
        eprintln!("skipping: no GStreamer");
        return;
    }
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            *crate::seadex::ANILIST_BASE.lock().unwrap() = None;
            *crate::seadex::SEADEX_BASE.lock().unwrap() = None;
            *crate::seadex::KITSU_BASE.lock().unwrap() = None;
            *crate::nyaa::DOWNLOAD_BASE.lock().unwrap() = None;
        }
    }
    #[derive(Default)]
    struct Sites {
        anilist: Vec<Value>,
        mal: Vec<HashMap<String, String>>,
    }
    let sites: Arc<Mutex<Sites>> = Arc::default();
    let log = sites.clone();
    let rt = tokio::runtime::Runtime::new().unwrap();
    let (base, out) = dir("sync-screens");
    let base = base.path();
    let server = rt.block_on(mock(move |req| {
        let path = req.target.split('?').next().unwrap().to_owned();
        match (req.method.as_str(), path.as_str()) {
            (_, "/kitsu/mappings") => reply(200, json!({"data": [], "included": []})),
            // The show's details: two episodes.
            ("POST", "/anilist") => reply(
                200,
                json!({"data": {"Media": {"status": "FINISHED", "format": "TV", "episodes": 2,
                "genres": [], "studios": {"nodes": []}, "startDate": {}, "endDate": {}}}}),
            ),
            (_, p) if p.starts_with("/seadex") => reply(
                200,
                json!({"items": [{"alID": 9, "notes": "", "expand": {"trs": [{
                "releaseGroup": "Group", "isBest": true, "dualAudio": false, "tracker": "Nyaa",
                "url": "https://nyaa.si/view/777", "infoHash": "a".repeat(40),
                "files": [{"length": 1000}]}]}}]}),
            ),
            ("POST", "/graphql") => {
                let body: Value = serde_json::from_slice(&req.body).unwrap();
                let (q, vars) = (
                    body["query"].as_str().unwrap().to_owned(),
                    body["variables"].clone(),
                );
                if q.contains("idMal") && !q.contains("MediaListCollection") {
                    reply(
                        200,
                        json!({"data": {"Page": {"media": [{"id": 9, "idMal": 909}]}}}),
                    )
                } else if q.contains("MediaListCollection") {
                    reply(
                        200,
                        json!({"data": {"MediaListCollection": {"hasNextChunk": false, "lists": [
                        {"entries": [{"mediaId": 9, "status": "PLANNING", "progress": 0,
                            "score": 8}]}]}}}),
                    )
                } else {
                    log.lock().unwrap().anilist.push(vars.clone());
                    reply(
                        200,
                        json!({"data": {"SaveMediaListEntry": {"mediaId": 9,
                        "status": vars["status"], "progress": vars["progress"], "score": 8}}}),
                    )
                }
            }
            ("GET", "/mal/api/users/@me/animelist") => reply(
                200,
                json!({"data": [{"node": {"id": 909}, "list_status": {"status": "plan_to_watch",
                    "score": 8, "num_episodes_watched": 0, "is_rewatching": false}}],
                    "paging": {}}),
            ),
            ("PATCH", "/mal/api/anime/909/my_list_status") => {
                let f = req.form();
                log.lock().unwrap().mal.push(f.clone());
                reply(
                    200,
                    json!({"status": f["status"], "score": 8,
                    "num_episodes_watched": f["num_watched_episodes"].parse::<u32>().unwrap(),
                    "is_rewatching": false}),
                )
            }
            _ => reply(404, json!({})),
        }
    }));
    *crate::seadex::ANILIST_BASE.lock().unwrap() = Some(format!("{server}/anilist"));
    *crate::seadex::SEADEX_BASE.lock().unwrap() = Some(format!("{server}/seadex"));
    *crate::seadex::KITSU_BASE.lock().unwrap() = Some(format!("{server}/kitsu"));
    *crate::nyaa::DOWNLOAD_BASE.lock().unwrap() = Some(server.clone());
    let _reset = Reset;

    let Some(sample) = crate::gst_video::tests::plain_sample(&base.join("sample"), 6) else {
        return;
    };
    let mut h = app_harness(base);
    // Signed in to both (the sign-in itself is tested elsewhere).
    h.app.tracking.endpoints = Endpoints {
        anilist_auth: format!("{server}/x"),
        anilist_token: format!("{server}/x"),
        anilist_api: format!("{server}/graphql"),
        mal_auth: format!("{server}/x"),
        mal_token: format!("{server}/mal/token"),
        mal_api: format!("{server}/mal/api"),
        port: 0,
    };
    let mut config = Config::default();
    config.anilist.token = Some("al".into());
    config.anilist.user = Some(crate::tracking::anilist::User {
        id: 77,
        name: "jake".into(),
    });
    config.mal.client_id = "abc".into();
    config.mal.tokens = Some(crate::tracking::mal::Tokens {
        access: "m".into(),
        refresh: "r".into(),
        expires_at: chrono::Utc::now().timestamp() + 999_999,
    });
    config.mal.user = Some("jake".into());
    h.app.tracking.config = config;
    let library = base.join("downloads");
    let new = NewSeries {
        anilist_id: 9,
        english: Some("Show".into()),
        format: Some("TV".into()),
        ..Default::default()
    };
    let folder = h.app.library.add(&new, &library).folder.clone();
    std::fs::create_dir_all(&folder).unwrap();
    for ep in ["Show - 01.mkv", "Show - 02.mkv"] {
        std::fs::copy(&sample, folder.join(ep)).unwrap();
    }
    let entry = |g: &Gui, s: Service| g.app.tracking.entry(s, 9).cloned();

    h.app.open_series(9);
    wait_until(&mut h, "both lists and the details", |g| {
        g.app.details(9).is_some()
            && entry(g, Service::AniList).is_some()
            && entry(g, Service::Mal).is_some()
    });
    click(&mut h, "▶  Play episode 1");
    let near_end = |h: &mut Harness| {
        wait(h, "playing", |g| {
            g.player
                .as_ref()
                .is_some_and(|p| p.position() > 0.2 && p.duration() > 0.0)
        });
        let p = h.player.as_mut().unwrap();
        let to = p.duration() - 0.4;
        p.seek_to(to, true);
    };

    // Episode 1 done: watching, 1 of 2, score kept; then episode 2 plays.
    let today = {
        use chrono::Datelike as _;
        let d = chrono::Local::now().date_naive();
        json!({"year": d.year(), "month": d.month(), "day": d.day()})
    };
    near_end(&mut h);
    wait_until(&mut h, "episode 1 on both lists", |g| {
        g.app.tracking.queue.jobs.is_empty()
            && entry(g, Service::Mal).is_some_and(|e| e.progress == 1)
            && entry(g, Service::AniList).is_some_and(|e| e.progress == 1)
    });
    {
        let s = sites.lock().unwrap();
        assert_eq!(
            s.anilist.last().unwrap(),
            &json!({"media": 9, "status": "CURRENT", "progress": 1, "started": today}),
            "the score left alone"
        );
        let m = s.mal.last().unwrap();
        assert_eq!(
            (
                m["status"].as_str(),
                m.get("score"),
                m["num_watched_episodes"].as_str()
            ),
            ("watching", None, "1")
        );
    }
    assert!(shows_containing(
        &h,
        "Episode 1 watched. Updated AniList and MyAnimeList"
    ));
    save(&h, &out, "sync-1-episode-1");

    // Episode 2, the last: completed.
    wait_until(&mut h, "episode 2 playing", |g| {
        g.player.as_ref().is_some_and(|p| p.episode == 2)
    });
    near_end(&mut h);
    wait_until(&mut h, "completed on both", |g| {
        g.app.tracking.queue.jobs.is_empty()
            && entry(g, Service::Mal).is_some_and(|e| e.status == Status::Completed)
            && entry(g, Service::AniList).is_some_and(|e| e.status == Status::Completed)
    });
    let s = sites.lock().unwrap();
    assert_eq!(s.anilist.len(), 2, "one save per episode");
    assert_eq!(
        s.anilist[1],
        json!({"media": 9, "status": "COMPLETED", "progress": 2, "completed": today})
    );
    assert_eq!(s.mal[1]["status"], "completed");
    assert_eq!(s.mal[1]["num_watched_episodes"], "2");
}

/// `REMUX_SAMPLE_DIR=<folder of real episodes>`: the remux page for them,
/// and what it suggests for the English dub.
#[test]
#[ignore = "needs REMUX_SAMPLE_DIR; renders a screenshot"]
fn remux_page_for_real_files() {
    let _net = crate::mock_http::real();
    use crate::engine::SeriesFiles;
    use crate::library::AnimeRef;

    let Some(sample) = std::env::var_os("REMUX_SAMPLE_DIR").map(PathBuf::from) else {
        return;
    };
    let (base, out) = dir("remux-real-screens");
    let mut h = app_harness(base.path());
    let mut files: Vec<PathBuf> = std::fs::read_dir(&sample)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .collect();
    files.sort();
    let name = sample.file_name().unwrap().to_string_lossy().into_owned();
    h.app.open_remux_series(
        SeriesFiles {
            name,
            files,
            not_ready: 0,
            info_hashes: vec![],
        },
        Some(AnimeRef {
            anilist_id: 0,
            english: Some("Sample".into()),
            romaji: None,
        }),
    );
    wait_until(
        &mut h,
        "subtitle samples",
        |g| matches!(&g.app.page, Page::Remux(rp) if !rp.samples.is_empty()),
    );
    save(&h, &out, "remux-real");
    // The English dub: the signs-only track should be suggested.
    send(
        &mut h,
        [super::remux::pick_language(
            crate::remux::Kind::Audio,
            Some("eng".into()),
        )],
    );
    if let Page::Remux(rp) = &h.app.page {
        println!("suggested for the English dub: {:?}", rp.subs);
    }
    save(&h, &out, "remux-real-dub");
}

/// Against the live sites: search, open an anime, list its release's
/// files and filter them; an anime SeaDex doesn't cover (Nyaa's releases,
/// one torrent per episode); a small real download, and deleting it.
#[test]
#[ignore = "network; renders screenshots"]
fn searches_and_downloads_live() {
    let _net = crate::mock_http::real();
    use crate::engine::Source;

    let (base, out) = dir("screens");
    let base = base.path();
    let mut h = app_harness(base);
    wait_until(&mut h, "engine", |g| {
        matches!(g.app.engine, EngineState::Ready(_))
    });
    save(&h, &out, "1-home");

    // Search by typing and pressing Enter.
    click(&mut h, "Search");
    type_into(&mut h, "search", "Sousou no Frieren", true);
    wait_until(&mut h, "search results", |g| {
        !g.app.searching && !g.app.results.is_empty()
    });
    save(&h, &out, "2-results");

    // Open Frieren by clicking its card.
    let title = h
        .app
        .results
        .iter()
        .find(|a| a.anilist_id == FRIEREN)
        .expect("Frieren in results")
        .title
        .clone();
    click(&mut h, &title);
    wait_until(&mut h, "anime page", |g| {
        matches!(g.app.page, Page::Anime(_))
    });
    save(&h, &out, "3-anime");

    // Fetch the torrent and list its files.
    wait_until(
        &mut h,
        "a release chosen",
        |g| matches!(&g.app.page, Page::Anime(ap) if ap.chosen.is_some()),
    );
    click(&mut h, "Change");
    click(&mut h, "Choose files…");
    wait_until(&mut h, "file list", |g| {
        matches!(g.app.page, Page::Files(_))
    });
    save(&h, &out, "4-files");

    // Narrow down to a few episodes with the filter.
    click(&mut h, "None");
    type_into(&mut h, "filter", "S01E0", false);
    let Page::Files(fp) = &h.app.page else {
        unreachable!()
    };
    let shown = fp.visible().len();
    click(&mut h, &format!("Select {shown} shown"));
    assert!(
        matches!(&h.app.page, Page::Files(fp) if fp.checked.iter().filter(|c| **c).count() == shown)
    );
    save(&h, &out, "5-files-filtered");

    // An anime SeaDex doesn't cover: the third season of The Apothecary Diaries.
    click(&mut h, "← Back");
    click(&mut h, "Results");
    wait_until(&mut h, "results page", |g| {
        matches!(g.app.page, Page::Results)
    });
    send(&mut h, [edit(|g| g.app.query.clear())]);
    type_into(&mut h, "search", "Kusuriya no Hitorigoto", true);
    wait_until(&mut h, "search results", |g| {
        !g.app.searching && g.app.last_query == "Kusuriya no Hitorigoto"
    });
    save(&h, &out, "6-results-mixed");
    let title = h
        .app
        .results
        .iter()
        .find(|a| a.entry.as_ref().and_then(|e| e.best_nyaa(false)).is_none())
        .expect("a result without a SeaDex Nyaa release")
        .title
        .clone();
    click(&mut h, &title);
    wait_until(
        &mut h,
        "Nyaa results",
        |g| matches!(&g.app.page, Page::Anime(AnimePage { nyaa: Some(s), .. }) if s.searched && !s.loading),
    );
    save(&h, &out, "7-nyaa-fallback");
    if shows(&h, "Change") {
        click(&mut h, "Change");
    }
    click(&mut h, "Choose files…");
    wait_until(&mut h, "episode picker", |g| {
        matches!(g.app.page, Page::Files(_))
    });
    save(&h, &out, "8-nyaa-episodes");
    click(&mut h, "← Back");
    wait_until(&mut h, "anime page", |g| {
        matches!(g.app.page, Page::Anime(_))
    });

    // Something in the downloads without downloading anime: one small file
    // from the Sintel open movie torrent.
    let engine = h.app.engine().unwrap();
    let downloads = base.join("downloads");
    let poster_file = h._rt_handle().block_on(async {
        let bytes = reqwest::get("https://webtorrent.io/torrents/sintel.torrent")
            .await
            .unwrap()
            .bytes()
            .await
            .unwrap()
            .to_vec();
        let listing = engine.inspect(Source::TorrentFile(bytes)).await.unwrap();
        let poster = listing
            .files
            .iter()
            .find(|f| f.path == "poster.jpg")
            .unwrap()
            .index;
        let out = listing.output_folder(&downloads);
        engine
            .download(listing.torrent_bytes, Some(vec![poster]), out.clone())
            .await
            .unwrap();
        out.join("poster.jpg")
    });
    click(&mut h, "Downloads");
    save(&h, &out, "9-downloads");
    // Finished: stopped (nothing seeds) and off the list, its file kept.
    wait_until(&mut h, "download to finish and leave the list", |g| {
        g.app.engine().is_some_and(|e| e.torrents().is_empty())
    });
    assert!(poster_file.is_file(), "{}", poster_file.display());
    h._rt_handle().block_on(engine.stop());
}

/// The library's tabs: 18+ series kept off your lists have one of their
/// own; and a type shows only that type.
#[test]
fn library_has_an_adult_tab_and_types() {
    let (base, _out) = dir("library-tabs");
    let mut h = app_harness(base.path());
    set_size(1440.0, 1600.0);
    let root = base.path().join("downloads");
    let new = |id, t: &str, format: &str, adult| crate::library::NewSeries {
        anilist_id: id,
        romaji: Some(t.into()),
        format: Some(format.into()),
        adult,
        ..Default::default()
    };
    for s in [
        new(1, "Plain Show", "TV", false),
        new(2, "Plain Film", "MOVIE", false),
        new(3, "Grown Show", "OVA", true),
    ] {
        h.app.library.add(&s, &root);
    }
    // 18+ anime shown, but kept off your lists: their own tab.
    h.app.settings.adult = true;
    h.app.settings.adult_lists = false;
    h.app.page = Page::Home;
    assert!(shows(&h, "Hentai  1"), "a tab for them");
    assert!(shows(&h, "All  3"));
    click(&mut h, "Hentai  1");
    assert!(shows(&h, "Grown Show") && !shows(&h, "Plain Show"));
    // On your lists, they're among the rest: no tab.
    h.app.settings.adult_lists = true;
    assert!(!shows(&h, "Hentai  1"));
    assert!(shows(&h, "Plain Show"), "back to all");
    // A type.
    send(&mut h, [edit(|g| g.lib_type = Some("MOVIE".into()))]);
    assert!(shows(&h, "Plain Film") && !shows(&h, "Plain Show") && !shows(&h, "Grown Show"));
}

/// With 18+ off, nothing 18+ in the libraries, nor counted: anime (your
/// servers' too), manga, novels and visual novels; Storage says only how
/// much they take. With it on again, they're back.
#[test]
fn libraries_hide_adult_titles_when_theyre_off() {
    use crate::app::counted;
    use crate::app::storage_ui::StorageAction;
    use crate::media::MediaKind;
    let _net = Nowhere::new();
    let (base, out) = dir("library-adult-off");
    let mut h = app_harness(base.path());
    engine_settled(&mut h);
    set_size(1440.0, 1200.0);
    h.app.settings.manga_dir = base.path().join("Manga");

    // Anime: one marked 18+ (half watched), one 18+ by its genres (as one
    // on your servers is), one neither.
    series_with(&mut h, 990_601, "Lamp Street", &["Lamp Street - 01.mkv"]);
    let plum = ["Plum Lantern - 01.mkv", "Plum Lantern - 02.mkv"];
    let plum = series_with(&mut h, 990_602, "Plum Lantern", &plum);
    h.app.library.find_mut(990_602).unwrap().adult = true;
    h.app.save_watch(990_602, 1, 300.0, 1420.0, false);
    series_with(&mut h, 990_603, "Velvet Hour", &["Velvet Hour - 01.mkv"]);
    h.app.library.find_mut(990_603).unwrap().details = Some(crate::library::Details {
        genres: vec!["Drama".into(), "Hentai".into()],
        ..Default::default()
    });
    // Remuxed copies of one of each.
    for name in ["Lamp Street", "Plum Lantern"] {
        let copies = h.app.remux_root().join(name);
        std::fs::create_dir_all(&copies).unwrap();
        std::fs::write(copies.join(format!("{name} - 01.mkv")), [0u8; 100]).unwrap();
    }
    // Manga and novels: an 18+ one and another of each.
    for (id, title, novel, adult) in [
        (30_601, "Ink Road", false, false),
        (30_602, "Silk Road", false, true),
        (30_603, "Quiet Harbor", true, false),
        (30_604, "Warm Harbor", true, true),
    ] {
        let media = crate::browse::Media {
            id,
            kind: if novel {
                MediaKind::Novel
            } else {
                MediaKind::Manga
            },
            format: Some(if novel { "NOVEL" } else { "MANGA" }.into()),
            english: Some(title.into()),
            adult,
            ..Default::default()
        };
        let root = h.app.book_root(media.kind);
        h.app.manga.library.add(&media, &root);
    }
    // Visual novels: one only released for adults; one with an all-ages
    // release too.
    let release = |id, minage| crate::vn::vndb::Release {
        id,
        minage: Some(minage),
        ..Default::default()
    };
    let vn = |id, title: &str| crate::vn::vndb::Vn {
        id,
        title: title.into(),
        ..Default::default()
    };
    let root = h.app.vn_root();
    for (id, title, releases) in [
        (601, "Wisteria Gate", vec![release(1, 18), release(2, 15)]),
        (602, "Crimson Gate", vec![release(3, 18), release(4, 18)]),
    ] {
        h.app.vn.library.add(&vn(id, title), releases, &root);
    }
    // (Their episodes, counted.)
    h.app.page = Page::Home;
    wait_until(&mut h, "the episodes, counted", |g| {
        (g.app
            .pages
            .stats
            .values()
            .map(|s| s.files.len())
            .sum::<usize>())
            == 4
    });

    let library = |h: &mut Harness, kind: MediaKind| {
        h.app.settings.kind = kind;
        h.app.page = Page::Home;
        let _ = h.update(Message::Tick);
    };
    for adult in [false, true] {
        h.app.set_adult(adult);
        let when = if adult { "on" } else { "off" };
        // (`all` with 18+ on, `plain` with it off.)
        let count = |all: usize, plain: usize| if adult { all } else { plain };

        library(&mut h, MediaKind::Anime);
        save(&h, &out, &format!("anime-{when}.png"));
        assert!(shows(&h, "Lamp Street"));
        assert_eq!(shows(&h, "Plum Lantern"), adult, "{when}: marked 18+");
        assert_eq!(shows(&h, "Velvet Hour"), adult, "{when}: by its genres");
        assert_eq!(shows(&h, "Continue watching"), adult, "{when}");
        assert_eq!(shows(&h, "Hentai  2"), adult, "{when}: their tab");
        assert!(
            shows_containing(
                &h,
                &format!("{} series · {} episode", count(3, 1), count(4, 1))
            ),
            "{when}: counted"
        );
        assert!(shows(&h, &count(3, 1).to_string()), "{when}: the sidebar's");
        let foot = format!("{} in your library", counted(count(4, 1), "episode"));
        assert!(shows(&h, &foot), "{when}: at its bottom");

        library(&mut h, MediaKind::Manga);
        save(&h, &out, &format!("manga-{when}.png"));
        assert!(shows(&h, "Ink Road") && !shows(&h, "Quiet Harbor"));
        assert_eq!(shows(&h, "Silk Road"), adult, "{when}");
        assert!(shows(&h, &format!("{} manga", count(2, 1))), "{when}");
        library(&mut h, MediaKind::Novel);
        assert!(shows(&h, "Quiet Harbor") && !shows(&h, "Ink Road"));
        assert_eq!(shows(&h, "Warm Harbor"), adult, "{when}");

        library(&mut h, MediaKind::VisualNovel);
        save(&h, &out, &format!("vns-{when}.png"));
        assert!(shows(&h, "Wisteria Gate"), "all-ages too");
        assert_eq!(shows(&h, "Crimson Gate"), adult, "{when}");
        assert!(
            shows_containing(&h, &counted(count(2, 1), "visual novel")),
            "{when}"
        );
        h.app.settings.kind = MediaKind::Anime;

        // What they take: listed, or only said.
        send(&mut h, [act(Action::Storage(StorageAction::Open))]);
        wait_until(
            &mut h,
            "what's stored, measured",
            |g| matches!(&g.app.page, Page::Storage(sp) if sp.kept.is_some() && !sp.measuring),
        );
        save(&h, &out, &format!("storage-{when}.png"));
        let stored: Vec<(String, &str)> = match &h.app.page {
            Page::Storage(sp) => {
                let mut rows: Vec<_> = (sp.shown().iter())
                    .map(|k| (k.title.clone(), k.label()))
                    .collect();
                rows.sort();
                rows
            }
            _ => Vec::new(),
        };
        let row = |title: &str, label| (title.to_owned(), label);
        let mut want = vec![
            row("Lamp Street", "Anime"),
            row("Lamp Street", "Remuxed copies"),
        ];
        if adult {
            want.extend([
                row("Plum Lantern", "Anime"),
                row("Plum Lantern", "Remuxed copies"),
                row("Velvet Hour", "Anime"),
            ]);
        }
        assert_eq!(stored, want, "{when}");
        assert_eq!(
            shows(
                &h,
                "18+ titles use 121 B and are hidden. Turn on Show 18+ (Settings › Library) to \
                 see them."
            ),
            !adult,
            "{when}: how much they take"
        );
        // Nor among the remuxed copies the playlist lists.
        h.app.open_playlist();
        match &h.app.page {
            Page::Playlist(pp) => assert_eq!(pp.remuxes.len(), count(2, 1), "{when}"),
            _ => panic!("not the playlist"),
        }
    }
    assert!(
        plum.join("Plum Lantern - 01.mkv").is_file(),
        "all still there"
    );
    assert_eq!(h.app.library.series.len(), 3);
}

/// Anime or manga, from the sidebar: Discover asks AniList for that kind
/// (each keeping its own choices), each kind's library has its calendar
/// (but novels', which have no dates to go by), and searching finds that
/// kind.
#[test]
fn switches_between_anime_and_manga() {
    let _net = crate::mock_http::mocked();
    use crate::mock_http::{mock, reply};
    use serde_json::{Value, json};
    use std::sync::Mutex;

    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            *crate::seadex::ANILIST_BASE.lock().unwrap() = None;
            *crate::seadex::SEADEX_BASE.lock().unwrap() = None;
            *crate::seadex::KITSU_BASE.lock().unwrap() = None;
        }
    }
    let rt = tokio::runtime::Runtime::new().unwrap();
    let asked: Arc<Mutex<Vec<Value>>> = Arc::default();
    let log = asked.clone();
    let server = rt.block_on(mock(move |req| {
        let body: Value = serde_json::from_slice(&req.body).unwrap_or_default();
        let q = body["query"].as_str().unwrap_or_default();
        let v = body["variables"].clone();
        if !q.contains("type: $type") {
            return reply(200, json!({"data": {}}));
        }
        log.lock().unwrap().push(v.clone());
        let hit = if v["type"] == "MANGA" {
            json!({"id": 30001, "type": "MANGA", "title": {"english": "Ink Road"},
                   "format": "MANGA", "chapters": 120, "countryOfOrigin": "KR"})
        } else {
            json!({"id": 1, "type": "ANIME", "title": {"english": "Show One"},
                   "format": "TV", "episodes": 12})
        };
        reply(
            200,
            json!({"data": {"Page": {"pageInfo": {"hasNextPage": false, "lastPage": 1},
                "media": [hit]}}}),
        )
    }));
    *crate::seadex::ANILIST_BASE.lock().unwrap() = Some(server.clone());
    *crate::seadex::SEADEX_BASE.lock().unwrap() = Some(format!("{server}/seadex"));
    *crate::seadex::KITSU_BASE.lock().unwrap() = Some(format!("{server}/kitsu"));
    let _reset = Reset;

    let (base, out) = dir("kinds");
    let mut h = app_harness(base.path());
    set_size(1440.0, 1100.0);
    assert!(shows(&h, "anime library") && shows(&h, "Calendar"));
    click(&mut h, "Discover");
    wait_for(&mut h, "Show One");
    send(&mut h, [edit(|g| g.app.discover.cycle_tag("Drama"))]);

    // Manga: the sidebar says so, AniList is asked for manga (by where
    // they're from, not by season). The calendar's the library's, not
    // Discover's.
    click(&mut h, "Manga");
    assert_eq!(h.app.kind(), crate::media::MediaKind::Manga);
    assert!(shows(&h, "manga library"));
    assert!(!shows(&h, "Calendar"));
    assert!(shows(&h, "Watch party"), "it reads manga too");
    wait_for(&mut h, "Ink Road");
    assert!(shows_containing(&h, "120 ch"), "chapters, not episodes");
    assert!(shows(&h, "Plan to read"), "manga's lists, in their words");
    save(&h, &out, "1-manga-discover");
    let last = asked.lock().unwrap().last().cloned().unwrap();
    assert_eq!(last["type"], "MANGA");
    assert_eq!(last["formatNotIn"], json!(["NOVEL"]));
    assert!(
        last.get("genreIn").is_none(),
        "anime's choices stay anime's"
    );

    // Searching finds manga.
    click(&mut h, "Search");
    send(
        &mut h,
        [edit(|g| g.app.query = "ink".into()), act(Action::Search)],
    );
    wait_until(&mut h, "manga found", |g| !g.app.media_results.is_empty());
    assert!(shows(&h, "Ink Road"));
    save(&h, &out, "2-manga-search");
    let last = asked.lock().unwrap().last().cloned().unwrap();
    assert_eq!(
        (last["type"].as_str(), last["search"].as_str()),
        (Some("MANGA"), Some("ink"))
    );

    // The library says where manga will be, and has manga's calendar.
    click(&mut h, "Library");
    assert!(shows(&h, "Your manga library is empty"));
    assert!(shows(&h, "Calendar"));
    // Novels have none (nothing dates their chapters).
    click(&mut h, "Novels");
    assert!(shows(&h, "Your novels library is empty"));
    assert!(!shows(&h, "Calendar"));

    // Back to anime: as it was left.
    click(&mut h, "Anime");
    assert!(shows(&h, "Calendar"));
    assert_eq!(h.app.discover.filter.kind, crate::media::MediaKind::Anime);
    assert!(h.app.discover.filter.tags.contains_key("Drama"));

    // A phone's: the page's title says which, and picks another.
    set_size(412.0, 900.0);
    super::style::set_width(412.0);
    send(&mut h, [act(Action::GoLibrary)]);
    let picked = (|| {
        if !shows(&h, "Library · Anime") {
            return Err("no kind in the title");
        }
        click(&mut h, "Library · Anime");
        save(&h, &out, "3-phone-kinds");
        click(&mut h, "Manga");
        if h.app.kind() != crate::media::MediaKind::Manga {
            return Err("not manga");
        }
        if !shows(&h, "Library · Manga") || h.kind_menu {
            return Err("the list didn't close");
        }
        Ok(())
    })();
    set_size(1440.0, 900.0);
    super::style::set_width(1440.0);
    picked.unwrap();
}

/// The library's calendars, each kind's, on a computer and on a phone:
/// what you've seen marked so, what's out and not seen yet, and what's
/// still to come. Nothing is fetched (see `pretend_calendars`; the sites
/// are pointed nowhere, to be sure).
#[test]
fn library_calendars_mark_what_you_have_seen() {
    let _net = crate::mock_http::mocked();
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            *crate::seadex::ANILIST_BASE.lock().unwrap() = None;
            *crate::mangadex::BASE.lock().unwrap() = None;
            set_size(1440.0, 900.0);
            super::style::set_width(1440.0);
        }
    }
    let nowhere = || Some("http://127.0.0.1:9".to_owned());
    *crate::seadex::ANILIST_BASE.lock().unwrap() = nowhere();
    *crate::mangadex::BASE.lock().unwrap() = nowhere();
    let _reset = Reset;
    let (base, out) = dir("calendars");
    let mut h = app_harness(base.path());
    set_size(1440.0, 1000.0);
    let (past, ahead) = crate::app::calendar_ui::pretend_calendars(&mut h.app, base.path());
    h.app.calendar.week = past;

    // Anime: the library's switch to its calendar; last week's episodes,
    // seen and not (what's on no list of yours left out).
    click(&mut h, "Calendar");
    assert!(matches!(h.app.page, Page::Calendar));
    assert!(shows(&h, "Ep 4 of 12") && shows(&h, "Not watched"));
    assert!(shows(&h, "Aired, not watched"), "the legend");
    assert!(!shows(&h, "Paper Moon"));
    save(&h, &out, "1-anime");
    click(&mut h, "Show full schedule");
    assert!(shows(&h, "Paper Moon"));
    click(&mut h, "Show full schedule");
    // Back from a show opened there: to the calendar.
    click(&mut h, "Lamp Street");
    assert!(matches!(h.app.page, Page::Anime(_)));
    click(&mut h, "←");
    assert!(matches!(h.app.page, Page::Calendar));

    // Manga: its calendar (the page stays the calendar): chapters out,
    // read and not.
    click(&mut h, "Manga");
    assert!(matches!(h.app.page, Page::Calendar));
    assert!(shows(&h, "Ch 9–10") && shows(&h, "1 of 2 read") && shows(&h, "Ch 8"));
    assert!(shows_containing(&h, "Not on MangaDex: “Night Tide”"));
    save(&h, &out, "2-manga");

    // Visual novels: releases, finished and not.
    click(&mut h, "VNs");
    assert!(shows(&h, "Lamp Street: English") && shows(&h, "Not finished"));
    assert!(shows(&h, "Night Tide: Steam"));
    save(&h, &out, "3-vns");
    h.app.calendar.week = ahead;
    redraw(&mut h);
    assert!(shows(&h, "Night Tide: Switch") && shows(&h, "Upcoming"));

    // Novels have none: the library.
    click(&mut h, "Novels");
    assert!(matches!(h.app.page, Page::Home));
    assert!(!shows(&h, "Calendar"));

    // A phone's: the library's switch, a day at a time.
    set_size(412.0, 900.0);
    super::style::set_width(412.0);
    send(
        &mut h,
        [act(Action::SetKind(crate::media::MediaKind::Anime))],
    );
    send(&mut h, [act(Action::GoLibrary)]);
    assert!(shows(&h, "Library") && shows(&h, "Calendar"));
    // (Nothing said over the switch: that the torrent engine couldn't
    // start, where it can't.)
    h.app.status = None;
    click(&mut h, "Calendar");
    h.app.calendar.week = past;
    h.cal_day = Some(past + chrono::Days::new(2));
    redraw(&mut h);
    assert!(shows(&h, "Ep 5 of 12") && shows(&h, "Not watched"));
    save(&h, &out, "4-phone-anime");
    send(
        &mut h,
        [act(Action::SetKind(crate::media::MediaKind::Manga))],
    );
    h.cal_day = Some(past + chrono::Days::new(4));
    redraw(&mut h);
    assert!(shows(&h, "1 of 2 read"));
    save(&h, &out, "5-phone-manga");
}

/// A manga's page: from Discover, with who made it; into the manga
/// library (its own file, a folder named portably); onto your list as
/// Reading; a recommendation and back; and the manga library by status.
#[test]
fn manga_pages_library_and_lists() {
    let _net = crate::mock_http::mocked();
    use crate::mock_http::{mock, reply};
    use serde_json::{Value, json};
    use std::sync::Mutex;

    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            *crate::seadex::ANILIST_BASE.lock().unwrap() = None;
            *crate::seadex::SEADEX_BASE.lock().unwrap() = None;
            *crate::seadex::KITSU_BASE.lock().unwrap() = None;
        }
    }
    let rt = tokio::runtime::Runtime::new().unwrap();
    let saves: Arc<Mutex<Vec<Value>>> = Arc::default();
    let log = saves.clone();
    let manga = |id: u64, title: &str| {
        json!({"id": id, "type": "MANGA", "title": {"english": title}, "format": "MANGA",
               "chapters": 120, "countryOfOrigin": "KR", "startDate": {"year": 2019}})
    };
    let server = rt.block_on(mock(move |req| {
        let body: Value = serde_json::from_slice(&req.body).unwrap_or_default();
        let q = body["query"].as_str().unwrap_or_default();
        let v = body["variables"].clone();
        if q.contains("SaveMediaListEntry") {
            log.lock().unwrap().push(v.clone());
            return reply(
                200,
                json!({"data": {"SaveMediaListEntry": {"mediaId": v["media"],
                "status": v["status"], "progress": v["progress"], "score": 0}}}),
            );
        }
        if q.contains("MediaListCollection") {
            return reply(
                200,
                json!({"data": {"MediaListCollection": {"hasNextChunk": false, "lists": []}}}),
            );
        }
        if q.contains("Media(id: $id)") {
            let id = v["id"].as_u64().unwrap();
            let mut m = manga(
                id,
                if id == 30001 {
                    "Ink Road: Again?"
                } else {
                    "Paper Moon"
                },
            );
            m["description"] = json!("A courier crosses a city of ink.");
            m["volumes"] = json!(14);
            m["staff"] = json!({"edges": [
                {"role": "Story", "node": {"name": {"full": "Mira Okon"}}},
                {"role": "Art", "node": {"name": {"full": "Mira Okon"}}},
                {"role": "Original Creator", "node": {"name": {"full": "Dae Han"}}},
                {"role": "Translator (English)", "node": {"name": {"full": "Lee Park"}}}]});
            if id == 30001 {
                m["recommendations"] = json!({"nodes": [{"rating": 5,
                    "mediaRecommendation": manga(30002, "Paper Moon")}]});
            }
            return reply(200, json!({"data": {"Media": m}}));
        }
        if q.contains("type: $type") && v["type"] == "MANGA" {
            return reply(
                200,
                json!({"data": {"Page": {"pageInfo": {"hasNextPage": false, "lastPage": 1},
                "media": [manga(30001, "Ink Road: Again?")]}}}),
            );
        }
        reply(200, json!({"data": {}}))
    }));
    *crate::seadex::ANILIST_BASE.lock().unwrap() = Some(server.clone());
    *crate::seadex::SEADEX_BASE.lock().unwrap() = Some(format!("{server}/seadex"));
    *crate::seadex::KITSU_BASE.lock().unwrap() = Some(format!("{server}/kitsu"));
    let _reset = Reset;

    let _nyaa = NyaaAt::new(&server);
    let (base, out) = dir("manga");
    let mut h = app_harness(base.path());
    set_size(1440.0, 1400.0);
    h.app.settings.manga_dir = base.path().join("Manga");
    // Signed in to AniList (its saves go to the stand-in).
    h.app
        .tracking
        .pretend_lists(std::collections::HashMap::new());
    h.app.tracking.endpoints.anilist_api = server.clone();
    h.app.tracking.anilist = None;

    click(&mut h, "Manga");
    click(&mut h, "Discover");
    wait_for(&mut h, "Ink Road: Again?");
    click(&mut h, "Ink Road: Again?");
    assert!(matches!(h.app.page, Page::Manga(_)));
    wait_for(&mut h, "Mira Okon");
    assert!(shows(&h, "Story & Art"), "one person, both roles");
    assert!(
        !shows(&h, "Lee Park"),
        "who made it, not an edition's translator"
    );
    assert!(shows_containing(&h, "120 chapters in 14 volumes"));
    assert!(
        shows_containing(&h, "Manhwa"),
        "what it is, by where it's from"
    );
    save(&h, &out, "1-manga-page");

    // Into the manga library: its own file, a folder phones can make.
    click(&mut h, "+  Add to library");
    let s = h
        .app
        .manga
        .library
        .find(30001)
        .expect("in the manga library");
    assert!(s.folder.starts_with(base.path().join("Manga")));
    let name = s.folder.file_name().unwrap().to_string_lossy().into_owned();
    assert!(name.starts_with("Ink Road"), "{name}");
    let saved =
        std::fs::read_to_string(base.path().join("state").join("manga-library.json")).unwrap();
    assert!(saved.contains("\"anilist_id\": 30001"));
    assert!(h.app.library.find(30001).is_none(), "not an anime");
    assert!(shows(&h, "In your manga library"));

    // On your list, as Reading (manga's words).
    send(
        &mut h,
        [act(Action::Tracking(
            crate::app::tracking_ui::TrackingAction::Change {
                id: 30001,
                change: crate::tracking::Change::Status(crate::tracking::Status::Watching),
            },
        ))],
    );
    wait_until(&mut h, "saved to AniList", |g| {
        g.app.tracking.queue.jobs.is_empty() && !saves.lock().unwrap().is_empty()
    });
    assert_eq!(saves.lock().unwrap()[0]["status"], "CURRENT");
    let e = h
        .app
        .tracking
        .shown_of(crate::media::MediaKind::Manga, 30001)
        .expect("on the manga list");
    assert_eq!(e.status, crate::tracking::Status::Watching);
    assert!(
        h.app.tracking.shown(30001).is_none(),
        "not on the anime list"
    );
    assert!(shows_containing(&h, "AniList: Reading"));
    assert!(shows_containing(&h, "0 / 120"));

    // A recommendation, and back.
    click(&mut h, "Paper Moon");
    assert!(matches!(&h.app.page, Page::Manga(mp) if mp.media.id == 30002));
    click(&mut h, "Ink Road: Again?");
    assert!(matches!(&h.app.page, Page::Manga(mp) if mp.media.id == 30001));
    click(&mut h, "Discover");
    assert!(matches!(h.app.page, Page::Discover));

    // The manga library, by status; the anime library hasn't got it.
    click(&mut h, "Library");
    assert!(shows(&h, "Ink Road: Again?"));
    assert!(shows(&h, "Reading  1"));
    save(&h, &out, "2-manga-library");
    click(&mut h, "Anime");
    assert!(!shows(&h, "Ink Road: Again?"));
    click(&mut h, "Manga");
    click(&mut h, "Ink Road: Again?");
    click(&mut h, "Remove");
    assert!(h.app.manga.library.find(30001).is_none());
}

/// Reading a manga: its chapters from MangaDex (one only its publisher has
/// sends you there), a chapter's pages turned right to left, where you are
/// kept, and a chapter read to its end put on your list.
#[test]
fn reads_manga_chapters() {
    let _net = crate::mock_http::mocked();
    use crate::mock_http::{Resp, mock, reply};
    use iced::keyboard::{Key, Modifiers, key::Named};
    use serde_json::{Value, json};
    use std::sync::Mutex;

    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            *crate::seadex::ANILIST_BASE.lock().unwrap() = None;
            *crate::seadex::SEADEX_BASE.lock().unwrap() = None;
            *crate::seadex::KITSU_BASE.lock().unwrap() = None;
            *crate::mangadex::BASE.lock().unwrap() = None;
        }
    }
    // A page: a small picture.
    let png = {
        let img = image::RgbaImage::from_pixel(60, 90, image::Rgba([200, 180, 150, 255]));
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    };
    let rt = tokio::runtime::Runtime::new().unwrap();
    let saves: Arc<Mutex<Vec<Value>>> = Arc::default();
    let log = saves.clone();
    let server = rt.block_on(mock(move |req| {
        let path = req.target.split('?').next().unwrap().to_owned();
        let host = req.headers.get("host").cloned().unwrap_or_default();
        let chapter = |id: &str, n: &str, external: bool| {
            json!({"id": id, "attributes": {"volume": "1", "chapter": n, "title": format!("Part {n}"),
                "translatedLanguage": "en", "pages": if external { 0 } else { 3 },
                "publishAt": "2024-03-01T00:00:00+00:00",
                "externalUrl": if external { json!("https://publisher.example/3") } else { Value::Null }},
                "relationships": [{"type": "scanlation_group", "attributes": {"name": "Ink Scans"}}]})
        };
        match path.as_str() {
            "/md/manga" => {
                return reply(200, json!({"result": "ok", "data": [{"id": "md-1",
                    "attributes": {"title": {"en": "Ink Road"}, "links": {"al": "30001"}}}]}));
            }
            "/md/manga/md-1/feed" => {
                return reply(200, json!({"result": "ok", "total": 3, "data": [
                    chapter("c1", "1", false), chapter("c2", "2", false), chapter("c3", "3", true)]}));
            }
            p if p.starts_with("/md/at-home/server/") => {
                return reply(200, json!({"result": "ok", "baseUrl": format!("http://{host}/node"),
                    "chapter": {"hash": "h", "data": ["1.png", "2.png", "3.png"], "dataSaver": []}}));
            }
            p if p.starts_with("/node/") => return Resp::binary(200, png.clone()),
            _ => {}
        }
        let body: Value = serde_json::from_slice(&req.body).unwrap_or_default();
        let q = body["query"].as_str().unwrap_or_default();
        let v = body["variables"].clone();
        if q.contains("SaveMediaListEntry") {
            log.lock().unwrap().push(v.clone());
            return reply(200, json!({"data": {"SaveMediaListEntry": {"mediaId": v["media"],
                "status": v["status"], "progress": v["progress"], "score": 0}}}));
        }
        if q.contains("MediaListCollection") {
            return reply(200, json!({"data": {"MediaListCollection": {"hasNextChunk": false, "lists": []}}}));
        }
        let manga = json!({"id": 30001, "type": "MANGA", "title": {"english": "Ink Road"},
            "format": "MANGA", "chapters": 3, "countryOfOrigin": "JP"});
        if q.contains("Media(id: $id)") {
            return reply(200, json!({"data": {"Media": manga}}));
        }
        if q.contains("type: $type") && v["type"] == "MANGA" {
            return reply(200, json!({"data": {"Page": {"pageInfo": {"hasNextPage": false, "lastPage": 1},
                "media": [manga]}}}));
        }
        reply(200, json!({"data": {}}))
    }));
    *crate::seadex::ANILIST_BASE.lock().unwrap() = Some(server.clone());
    *crate::seadex::SEADEX_BASE.lock().unwrap() = Some(format!("{server}/seadex"));
    *crate::seadex::KITSU_BASE.lock().unwrap() = Some(format!("{server}/kitsu"));
    *crate::mangadex::BASE.lock().unwrap() = Some(format!("{server}/md"));
    let _reset = Reset;

    let _nyaa = NyaaAt::new(&server);
    let (base, out) = dir("reader");
    let mut h = app_harness(base.path());
    set_size(1440.0, 1100.0);
    h.app.settings.manga_dir = base.path().join("Manga");
    h.app
        .tracking
        .pretend_lists(std::collections::HashMap::new());
    h.app.tracking.endpoints.anilist_api = server.clone();
    h.app.tracking.anilist = None;
    let key = |k: Key| Message::Key(k, Modifiers::empty());

    click(&mut h, "Manga");
    click(&mut h, "Discover");
    wait_for(&mut h, "Ink Road");
    click(&mut h, "Ink Road");
    wait_for(&mut h, "Chapter 1 · Part 1");
    assert!(
        shows(&h, "Read on the publisher's site ↗"),
        "chapter 3 is the publisher's"
    );
    assert!(shows_containing(&h, "3 on MangaDex, in English"));
    save(&h, &out, "1-chapters");

    // Reading adds it to the library, from its start.
    click(&mut h, "▶  Start reading · Chapter 1");
    assert!(
        h.app.manga.library.find(30001).is_some(),
        "added by reading"
    );
    let pages = |g: &Gui| g.app.reader.reading.as_ref().and_then(|r| r.pages());
    wait_until(&mut h, "the chapter's pages", |g| pages(g) == Some(3));
    wait_until(&mut h, "its first page drawn", |g| {
        matches!(
            g.reader_images.get("c1", 0),
            Some(super::reader::PageImage::Ready(_))
        )
    });
    assert!(
        shows(&h, "1 / 3") && shows(&h, "Right to left"),
        "a manga: right to left"
    );
    save(&h, &out, "2-page");
    let at = |g: &Gui| g.app.reader.reading.as_ref().map(|r| r.at);
    // Right to left: ← is on, → is back.
    send(&mut h, [key(Key::Named(Named::ArrowLeft))]);
    assert_eq!(at(&h), Some(1));
    send(&mut h, [key(Key::Named(Named::ArrowRight))]);
    assert_eq!(at(&h), Some(0));
    send(&mut h, [key(Key::Named(Named::ArrowLeft))]);
    // Closed part-way: carried on from there.
    send(&mut h, [key(Key::Named(Named::Escape))]);
    assert!(h.app.reader.reading.is_none());
    wait_for(&mut h, "Page 2 of 3");
    click(&mut h, "▶  Continue Chapter 1 · page 2");
    assert_eq!(at(&h), Some(1));
    wait_until(&mut h, "its pages again", |g| pages(g) == Some(3));
    // To its end: read, and on your list.
    send(&mut h, [key(Key::Named(Named::End))]);
    let mark = h.app.manga.library.find(30001).unwrap().read["1"].clone();
    assert!(mark.done && mark.pages == 3);
    wait_until(&mut h, "chapter 1 on the list", |g| {
        !saves.lock().unwrap().is_empty() && g.app.tracking.queue.jobs.is_empty()
    });
    assert_eq!(saves.lock().unwrap()[0]["progress"], 1);
    // Past the end: what's next; then on, the next chapter.
    send(&mut h, [key(Key::Named(Named::ArrowLeft))]);
    assert!(shows(&h, "End of Chapter 1") && shows(&h, "Chapter 2  →"));
    send(&mut h, [key(Key::Named(Named::ArrowLeft))]);
    assert_eq!(
        h.app.reader.reading.as_ref().map(|r| r.chapter.key()),
        Some("2".to_owned())
    );
    // Down the page instead (remembered for this manga).
    send(
        &mut h,
        [
            key(Key::Character("m".into())),
            key(Key::Character("m".into())),
        ],
    );
    assert_eq!(
        h.app.reader.reading.as_ref().map(|r| r.mode),
        Some(crate::manga::ReadMode::Vertical)
    );
    wait_until(&mut h, "pages down the page", |g| pages(g) == Some(3));
    save(&h, &out, "3-down-the-page");
    send(&mut h, [key(Key::Named(Named::Escape))]);
    wait_until(&mut h, "saved", |_| {
        std::fs::read_to_string(base.path().join("state").join("manga-library.json"))
            .is_ok_and(|t| t.contains("\"vertical\""))
    });
    assert!(shows(&h, "✓ Read"));
}

/// Saving manga to read offline: a chapter saved from MangaDex as a .cbz
/// in the manga's folder (shown on Downloads while it's saved), read from
/// there with MangaDex out of reach; a volume put in the folder is listed
/// and read too.
#[test]
fn saves_manga_to_read_offline() {
    let _net = crate::mock_http::mocked();
    use crate::mock_http::{Resp, mock, reply};
    use serde_json::{Value, json};

    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            *crate::seadex::ANILIST_BASE.lock().unwrap() = None;
            *crate::seadex::SEADEX_BASE.lock().unwrap() = None;
            *crate::seadex::KITSU_BASE.lock().unwrap() = None;
            *crate::mangadex::BASE.lock().unwrap() = None;
        }
    }
    let png = {
        let img = image::RgbaImage::from_pixel(40, 60, image::Rgba([90, 120, 200, 255]));
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    };
    let page = png.clone();
    let rt = tokio::runtime::Runtime::new().unwrap();
    let server = rt.block_on(mock(move |req| {
        let path = req.target.split('?').next().unwrap().to_owned();
        let host = req.headers.get("host").cloned().unwrap_or_default();
        match path.as_str() {
            "/md/manga" => {
                return reply(200, json!({"result": "ok", "data": [{"id": "md-1",
                    "attributes": {"title": {"en": "Ink Road"}, "links": {"al": "30001"}}}]}));
            }
            "/md/manga/md-1/feed" => {
                let chapter = |id: &str, n: &str| json!({"id": id, "attributes": {"chapter": n,
                    "translatedLanguage": "en", "pages": 2},
                    "relationships": [{"type": "scanlation_group", "attributes": {"name": "Ink Scans"}}]});
                return reply(200, json!({"result": "ok", "total": 2,
                    "data": [chapter("c1", "1"), chapter("c2", "2")]}));
            }
            p if p.starts_with("/md/at-home/server/") => {
                return reply(200, json!({"result": "ok", "baseUrl": format!("http://{host}/node"),
                    "chapter": {"hash": "h", "data": ["1.png", "2.png"], "dataSaver": []}}));
            }
            p if p.starts_with("/node/") => return Resp::binary(200, page.clone()),
            _ => {}
        }
        let body: Value = serde_json::from_slice(&req.body).unwrap_or_default();
        let q = body["query"].as_str().unwrap_or_default();
        let manga = json!({"id": 30001, "type": "MANGA", "title": {"english": "Ink Road"},
            "format": "MANGA", "chapters": 2, "countryOfOrigin": "JP"});
        if q.contains("Media(id: $id)") {
            return reply(200, json!({"data": {"Media": manga}}));
        }
        if q.contains("type: $type") {
            return reply(200, json!({"data": {"Page": {"pageInfo": {"hasNextPage": false, "lastPage": 1},
                "media": [manga]}}}));
        }
        reply(200, json!({"data": {}}))
    }));
    *crate::seadex::ANILIST_BASE.lock().unwrap() = Some(server.clone());
    *crate::seadex::SEADEX_BASE.lock().unwrap() = Some(format!("{server}/seadex"));
    *crate::seadex::KITSU_BASE.lock().unwrap() = Some(format!("{server}/kitsu"));
    *crate::mangadex::BASE.lock().unwrap() = Some(format!("{server}/md"));
    let _reset = Reset;

    let _nyaa = NyaaAt::new(&server);
    let (base, out) = dir("manga-offline");
    let mut h = app_harness(base.path());
    set_size(1440.0, 1300.0);
    h.app.settings.manga_dir = base.path().join("Manga");

    click(&mut h, "Manga");
    click(&mut h, "Discover");
    wait_for(&mut h, "Ink Road");
    click(&mut h, "Ink Road");
    wait_for(&mut h, "Chapter 2");
    click(&mut h, "+  Add to library");
    let folder = h.app.manga.library.find(30001).unwrap().folder.clone();

    // Saved: a .cbz in its folder, on Downloads while it's saved.
    send(
        &mut h,
        [act(Action::Manga(
            crate::app::manga_ui::MangaAction::Save {
                id: 30001,
                key: "1".into(),
            },
        ))],
    );
    assert_eq!(h.app.manga.jobs.views().len(), 1);
    wait_until(&mut h, "chapter 1 saved", |g| {
        g.app.manga.local_book(30001, "1").is_some()
    });
    let file = folder.join(crate::manga::files::chapter_file(
        "Ink Road",
        Some("1"),
        Some("Ink Scans"),
    ));
    assert!(file.exists(), "{}", file.display());
    assert!(shows(&h, "Saved") && shows_containing(&h, "1 saved"));
    save(&h, &out, "1-saved");
    // Saved: off the Downloads list (it's in the library).
    click(&mut h, "Downloads");
    assert!(!shows(&h, "Ink Road · Chapter 1"));
    assert!(h.app.manga.jobs.views().is_empty());
    send(&mut h, [act(Action::Back)]);

    // A volume put in its folder: listed, and read.
    crate::manga::files::write_cbz(
        &folder.join("Ink Road v02.cbz"),
        &[
            (png.clone(), "png"),
            (png.clone(), "png"),
            (png.clone(), "png"),
        ],
        &Default::default(),
    )
    .unwrap();
    send(
        &mut h,
        [act(Action::Manga(
            crate::app::manga_ui::MangaAction::OpenSaved(30001),
        ))],
    );
    wait_for(&mut h, "Volume 2 · Ink Road v02.cbz");

    // MangaDex out of reach: the saved chapter reads from its file.
    *crate::mangadex::BASE.lock().unwrap() = Some("http://127.0.0.1:9".into());
    send(
        &mut h,
        [act(Action::Reader(
            crate::app::reader_ui::ReaderAction::Open {
                id: 30001,
                key: "1".into(),
            },
        ))],
    );
    let r = h.app.reader.reading.as_ref().expect("reading");
    assert!(r.saved && r.pages() == Some(2), "from its file, at once");
    wait_until(&mut h, "its page drawn", |g| {
        matches!(
            g.reader_images.get("saved-30001-1", 0),
            Some(super::reader::PageImage::Ready(_))
        )
    });
    assert!(shows(&h, "saved"));
    save(&h, &out, "2-offline-page");
    send(
        &mut h,
        [act(Action::Reader(
            crate::app::reader_ui::ReaderAction::Close,
        ))],
    );
    send(
        &mut h,
        [act(Action::Reader(
            crate::app::reader_ui::ReaderAction::Open {
                id: 30001,
                key: "v2".into(),
            },
        ))],
    );
    assert_eq!(
        h.app.reader.reading.as_ref().and_then(|r| r.pages()),
        Some(3)
    );
}

/// A manga's volumes on Nyaa (its Literature category): one's files chosen,
/// its pages' files ticked (not the rest), into the manga's folder; Back
/// comes back to the manga.
#[test]
fn chooses_manga_volumes_from_nyaa() {
    let _net = crate::mock_http::mocked();
    use crate::debrid::jobs::tests::make_torrent;
    use crate::mock_http::{Resp, mock, reply};
    use serde_json::{Value, json};
    use std::sync::Mutex;

    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            *crate::seadex::ANILIST_BASE.lock().unwrap() = None;
            *crate::seadex::SEADEX_BASE.lock().unwrap() = None;
            *crate::seadex::KITSU_BASE.lock().unwrap() = None;
            *crate::mangadex::BASE.lock().unwrap() = None;
            *crate::nyaa::DOWNLOAD_BASE.lock().unwrap() = None;
        }
    }
    let torrent = make_torrent(
        "Ink Road (Digital)",
        &[
            ("Ink Road v01.cbz", 40_000),
            ("Ink Road v02.cbz", 40_000),
            ("release.nfo", 900),
        ],
    );
    let hash = crate::engine::info_hash_of(&torrent).unwrap();
    let rt = tokio::runtime::Runtime::new().unwrap();
    let asked: Arc<Mutex<Vec<String>>> = Arc::default();
    let log = asked.clone();
    let server = rt.block_on(mock(move |req| {
        let path = req.target.split('?').next().unwrap().to_owned();
        if path.starts_with("/nyaa/") {
            log.lock().unwrap().push(req.target.clone());
            return Resp::html(200, &format!(r#"<rss xmlns:nyaa="https://nyaa.si/xmlns/nyaa" version="2.0"><channel>
                <item><title>Ink Road v01-02 (Digital)</title><link>https://nyaa.si/download/901.torrent</link>
                <guid isPermaLink="true">https://nyaa.si/view/901</guid><nyaa:seeders>12</nyaa:seeders>
                <nyaa:infoHash>{hash}</nyaa:infoHash><nyaa:size>78.2 KiB</nyaa:size>
                <nyaa:trusted>Yes</nyaa:trusted><nyaa:remake>No</nyaa:remake></item></channel></rss>"#));
        }
        if path == "/download/901.torrent" {
            return Resp::binary(200, torrent.clone());
        }
        if path.starts_with("/md/") {
            return reply(200, json!({"result": "ok", "data": [], "total": 0}));
        }
        let body: Value = serde_json::from_slice(&req.body).unwrap_or_default();
        let q = body["query"].as_str().unwrap_or_default();
        let manga = json!({"id": 30001, "type": "MANGA", "title": {"english": "Ink Road"},
            "format": "MANGA", "countryOfOrigin": "JP"});
        if q.contains("Media(id: $id)") {
            return reply(200, json!({"data": {"Media": manga}}));
        }
        if q.contains("type: $type") {
            return reply(200, json!({"data": {"Page": {"pageInfo": {"hasNextPage": false, "lastPage": 1},
                "media": [manga]}}}));
        }
        reply(200, json!({"data": {}}))
    }));
    *crate::seadex::ANILIST_BASE.lock().unwrap() = Some(server.clone());
    *crate::seadex::SEADEX_BASE.lock().unwrap() = Some(format!("{server}/seadex"));
    *crate::seadex::KITSU_BASE.lock().unwrap() = Some(format!("{server}/kitsu"));
    *crate::mangadex::BASE.lock().unwrap() = Some(format!("{server}/md"));
    *crate::nyaa::DOWNLOAD_BASE.lock().unwrap() = Some(server.clone());
    let _reset = Reset;
    let _nyaa = NyaaAt::new(&server);

    let (base, out) = dir("manga-volumes");
    let mut h = app_harness(base.path());
    set_size(1440.0, 1300.0);
    h.app.settings.manga_dir = base.path().join("Manga");
    wait_until(&mut h, "the torrent engine", |g| {
        matches!(g.app.engine, crate::app::EngineState::Ready(_))
    });

    click(&mut h, "Manga");
    click(&mut h, "Discover");
    wait_for(&mut h, "Ink Road");
    click(&mut h, "Ink Road");
    wait_for(&mut h, "Ink Road v01-02 (Digital)");
    let q = asked.lock().unwrap()[0].clone();
    assert!(
        q.contains("c=3_1") && q.contains("q=Ink+Road"),
        "literature, by its title: {q}"
    );
    assert!(shows_containing(&h, "12 seeders · trusted"));
    save(&h, &out, "1-volumes");

    click(&mut h, "Choose files…");
    assert!(
        h.app.manga.library.find(30001).is_some(),
        "added to the library"
    );
    wait_until(&mut h, "its files", |g| {
        matches!(g.app.page, Page::Files(_))
    });
    let Page::Files(fp) = &h.app.page else {
        unreachable!()
    };
    assert_eq!(
        fp.checked,
        [true, true, false],
        "the pages' files, not the .nfo"
    );
    let folder = h.app.manga.library.find(30001).unwrap().folder.clone();
    assert_eq!(fp.folder.as_ref(), Some(&folder));
    save(&h, &out, "2-files");
    send(&mut h, [act(Action::Back)]);
    assert!(matches!(&h.app.page, Page::Manga(mp) if mp.media.id == 30001));
}

/// Saving a manga takes torrents first: the most complete and best made
/// (the digital one, not the more-seeded scans) for its volumes, MangaDex
/// only for the chapters no torrent has; and a chapter in a volume that's
/// here reads in the volume.
#[test]
fn saves_manga_from_torrents_first() {
    let _net = crate::mock_http::mocked();
    use crate::debrid::jobs::tests::make_torrent;
    use crate::mock_http::{Resp, mock, reply};
    use serde_json::{Value, json};

    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            *crate::seadex::ANILIST_BASE.lock().unwrap() = None;
            *crate::seadex::SEADEX_BASE.lock().unwrap() = None;
            *crate::seadex::KITSU_BASE.lock().unwrap() = None;
            *crate::mangadex::BASE.lock().unwrap() = None;
            *crate::nyaa::DOWNLOAD_BASE.lock().unwrap() = None;
        }
    }
    let digital = make_torrent(
        "Ink Road (Digital)",
        &[
            ("Ink Road v01 (Digital).cbz", 30_000),
            ("Ink Road v02 (Digital).cbz", 30_000),
        ],
    );
    let scans = make_torrent("Ink Road v01 [Scans]", &[("Ink Road v01.cbz", 20_000)]);
    let (hd, hs) = (
        crate::engine::info_hash_of(&digital).unwrap(),
        crate::engine::info_hash_of(&scans).unwrap(),
    );
    let rt = tokio::runtime::Runtime::new().unwrap();
    let digital_hash = hd.clone();
    let server = rt.block_on(mock(move |req| {
        let (hd, hs) = (&digital_hash, &hs);
        let path = req.target.split('?').next().unwrap().to_owned();
        if path.starts_with("/nyaa/") {
            let item = |id: u32, title: &str, hash: &str, seeders: u32, trusted: &str| format!(
                "<item><title>{title}</title><guid>https://nyaa.si/view/{id}</guid>\
                 <nyaa:seeders>{seeders}</nyaa:seeders><nyaa:infoHash>{hash}</nyaa:infoHash>\
                 <nyaa:size>60 KiB</nyaa:size><nyaa:trusted>{trusted}</nyaa:trusted>\
                 <nyaa:remake>No</nyaa:remake></item>");
            return Resp::html(200, &format!(
                r#"<rss xmlns:nyaa="https://nyaa.si/xmlns/nyaa" version="2.0"><channel>{}{}</channel></rss>"#,
                item(902, "Ink Road v01 [Scans]", hs, 50, "No"),
                item(901, "Ink Road v01-02 (Digital)", hd, 5, "Yes"),
            ));
        }
        match path.as_str() {
            "/download/901.torrent" => return Resp::binary(200, digital.clone()),
            "/download/902.torrent" => return Resp::binary(200, scans.clone()),
            "/md/manga" => {
                return reply(200, json!({"result": "ok", "data": [{"id": "md-1",
                    "attributes": {"title": {"en": "Ink Road"}, "links": {"al": "30001"}}}]}));
            }
            "/md/manga/md-1/feed" => {
                let chapter = |id: &str, n: &str, v: Option<&str>| json!({"id": id, "attributes": {
                    "chapter": n, "volume": v, "translatedLanguage": "en", "pages": 2},
                    "relationships": []});
                return reply(200, json!({"result": "ok", "total": 4, "data": [
                    chapter("c1", "1", Some("1")), chapter("c2", "2", Some("1")),
                    chapter("c3", "3", Some("2")), chapter("c4", "4", None)]}));
            }
            _ => {}
        }
        let body: Value = serde_json::from_slice(&req.body).unwrap_or_default();
        let q = body["query"].as_str().unwrap_or_default();
        let manga = json!({"id": 30001, "type": "MANGA", "title": {"english": "Ink Road"},
            "format": "MANGA", "countryOfOrigin": "JP", "volumes": 2});
        if q.contains("Media(id: $id)") {
            return reply(200, json!({"data": {"Media": manga}}));
        }
        if q.contains("type: $type") {
            return reply(200, json!({"data": {"Page": {"pageInfo": {"hasNextPage": false, "lastPage": 1},
                "media": [manga]}}}));
        }
        reply(200, json!({"data": {}}))
    }));
    *crate::seadex::ANILIST_BASE.lock().unwrap() = Some(server.clone());
    *crate::seadex::SEADEX_BASE.lock().unwrap() = Some(format!("{server}/seadex"));
    *crate::seadex::KITSU_BASE.lock().unwrap() = Some(format!("{server}/kitsu"));
    *crate::mangadex::BASE.lock().unwrap() = Some(format!("{server}/md"));
    *crate::nyaa::DOWNLOAD_BASE.lock().unwrap() = Some(server.clone());
    let _reset = Reset;
    let _nyaa = NyaaAt::new(&server);

    let (base, out) = dir("manga-torrents-first");
    let mut h = app_harness(base.path());
    set_size(1440.0, 1400.0);
    h.app.settings.manga_dir = base.path().join("Manga");
    wait_until(&mut h, "the torrent engine", |g| {
        matches!(g.app.engine, crate::app::EngineState::Ready(_))
    });

    click(&mut h, "Manga");
    click(&mut h, "Discover");
    wait_for(&mut h, "Ink Road");
    click(&mut h, "Ink Road");
    wait_for(&mut h, "Chapter 4");
    wait_for(&mut h, "Ink Road v01-02 (Digital)");
    assert!(shows_containing(&h, "Volumes 1–2 · digital"));

    // Volumes 1 and 2 from the digital torrent; chapter 4 (in no volume
    // yet) from MangaDex.
    click(&mut h, "↓  Save all");
    let jobs = h.app.manga.jobs.views();
    let ids: Vec<&str> = jobs.iter().map(|v| v.job.chapter.id.as_str()).collect();
    assert_eq!(ids, ["c4"], "only what no torrent has");
    assert!(
        h.app.status.as_ref().is_some_and(
            |s| s.text == "Saving volumes 1–2 from 1 torrent and 1 chapter from MangaDex"
        ),
        "{:?}",
        h.app.status.as_ref().map(|s| &s.text)
    );
    let folder = h.app.manga.library.find(30001).unwrap().folder.clone();
    wait_until(&mut h, "the digital torrent downloading", |g| {
        g.app.engine().is_some_and(|e| {
            e.torrents()
                .iter()
                .any(|(_, t)| t.info_hash().as_string().eq_ignore_ascii_case(&hd))
        })
    });
    let engine = h.app.engine().unwrap();
    let torrents = engine.torrents();
    assert_eq!(torrents.len(), 1, "not the scans");
    assert!(torrents[0].1.output_folder().starts_with(&folder));
    assert!(
        shows(&h, "Downloading as a torrent") && !shows(&h, "Save"),
        "no saving twice"
    );
    save(&h, &out, "1-saving");

    // Its volumes here: a chapter in one reads as the volume.
    let vols = folder.join("Ink Road (Digital)");
    let png = {
        let img = image::RgbaImage::from_pixel(20, 30, image::Rgba([200, 90, 90, 255]));
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    };
    for v in ["01", "02"] {
        crate::manga::files::write_cbz(
            &vols.join(format!("Ink Road v{v} (Digital).cbz")),
            &[(png.clone(), "png")],
            &Default::default(),
        )
        .unwrap();
    }
    h.app.manga.rescan(30001, true);
    // In their volumes' rows, not listed again.
    wait_until(&mut h, "volume 1's row", |g| {
        g.app.shown_chapters(30001).iter().any(|c| c.key() == "v1")
    });
    let shown = h.app.shown_chapters(30001);
    let keys: Vec<String> = shown.iter().map(|c| c.key()).collect();
    assert_eq!(keys, ["v1", "v2", "4"]);
    assert_eq!(shown[0].group.as_deref(), Some("Chapters 1–2"));
    send(
        &mut h,
        [act(Action::Reader(
            crate::app::reader_ui::ReaderAction::Open {
                id: 30001,
                key: "2".into(),
            },
        ))],
    );
    // (Where it starts in the volume isn't known: read by itself.)
    let r = h.app.reader.reading.as_ref().expect("reading");
    assert_eq!(
        (r.chapter.key().as_str(), r.saved),
        ("2", false),
        "by itself"
    );
    // The volume's row reads the volume.
    send(
        &mut h,
        [act(Action::Reader(
            crate::app::reader_ui::ReaderAction::Open {
                id: 30001,
                key: "v1".into(),
            },
        ))],
    );
    let r = h.app.reader.reading.as_ref().expect("reading");
    assert_eq!((r.chapter.key().as_str(), r.saved), ("v1", true));

    // Out of the library: its torrent and chapter downloads stopped, its
    // folder deleted.
    send(
        &mut h,
        [act(Action::Reader(
            crate::app::reader_ui::ReaderAction::Close,
        ))],
    );
    send(
        &mut h,
        [act(Action::Manga(
            crate::app::manga_ui::MangaAction::AskRemove(30001),
        ))],
    );
    assert!(shows(&h, "Remove Ink Road?"));
    click(&mut h, "Remove and delete");
    assert!(h.app.manga.library.find(30001).is_none());
    assert!(!folder.exists(), "its folder deleted");
    assert!(h.app.manga.jobs.views().is_empty(), "its chapters stopped");
    wait_until(&mut h, "its torrent stopped", |g| {
        g.app.engine().is_some_and(|e| e.torrents().is_empty())
    });
}

/// A manga's chapters with none missing: those MangaDex hasn't got (or
/// only links to its publisher for) come from a torrent that has them, in
/// their places; reading on goes to them (got from the torrent, that file
/// alone, and opened once it's here); those nowhere at all are said.
#[test]
fn reads_chapters_only_torrents_have() {
    let _net = crate::mock_http::mocked();
    use crate::debrid::jobs::tests::make_torrent;
    use crate::mock_http::{Resp, mock, reply};
    use serde_json::{Value, json};

    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            *crate::seadex::ANILIST_BASE.lock().unwrap() = None;
            *crate::seadex::SEADEX_BASE.lock().unwrap() = None;
            *crate::seadex::KITSU_BASE.lock().unwrap() = None;
            *crate::mangadex::BASE.lock().unwrap() = None;
            *crate::nyaa::DOWNLOAD_BASE.lock().unwrap() = None;
        }
    }
    let files: Vec<(String, u64)> = (1..=6)
        .map(|n| (format!("Ink Road c{n:03} (Digital).cbz"), 20_000))
        .collect();
    let named: Vec<(&str, u64)> = files.iter().map(|(n, l)| (n.as_str(), *l)).collect();
    let batch = make_torrent("Ink Road c001-006 (Digital)", &named);
    let hash = crate::engine::info_hash_of(&batch).unwrap();
    let rt = tokio::runtime::Runtime::new().unwrap();
    let listed = hash.clone();
    let server = rt.block_on(mock(move |req| {
        let hash = &listed;
        let path = req.target.split('?').next().unwrap().to_owned();
        if path.starts_with("/nyaa/") {
            return Resp::html(
                200,
                &format!(
                    r#"<rss xmlns:nyaa="https://nyaa.si/xmlns/nyaa" version="2.0"><channel>
                    <item><title>Ink Road c001-006 (Digital)</title><guid>https://nyaa.si/view/901</guid>
                    <nyaa:seeders>5</nyaa:seeders><nyaa:infoHash>{hash}</nyaa:infoHash>
                    <nyaa:size>120 KiB</nyaa:size><nyaa:trusted>Yes</nyaa:trusted>
                    <nyaa:remake>No</nyaa:remake></item></channel></rss>"#
                ),
            );
        }
        match path.as_str() {
            "/download/901.torrent" => return Resp::binary(200, batch.clone()),
            "/md/manga" => {
                return reply(200, json!({"result": "ok", "data": [{"id": "md-1",
                    "attributes": {"title": {"en": "Ink Road"}, "links": {"al": "30001"}}}]}));
            }
            "/md/manga/md-1/feed" => {
                let chapter = |id: &str, n: &str, v: Option<&str>, external: Option<&str>| {
                    json!({"id": id, "attributes": {"chapter": n, "volume": v,
                        "translatedLanguage": "en", "pages": if external.is_some() { 0 } else { 2 },
                        "externalUrl": external}, "relationships": []})
                };
                return reply(200, json!({"result": "ok", "total": 3, "data": [
                    chapter("c1", "1", Some("1"), None), chapter("c2", "2", Some("1"), None),
                    chapter("c5", "5", None, Some("https://publisher.example/read/5"))]}));
            }
            _ => {}
        }
        let body: Value = serde_json::from_slice(&req.body).unwrap_or_default();
        let q = body["query"].as_str().unwrap_or_default();
        let manga = json!({"id": 30001, "type": "MANGA", "title": {"english": "Ink Road"},
            "format": "MANGA", "countryOfOrigin": "JP", "chapters": 8});
        if q.contains("Media(id: $id)") {
            return reply(200, json!({"data": {"Media": manga}}));
        }
        if q.contains("type: $type") {
            return reply(200, json!({"data": {"Page": {"pageInfo": {"hasNextPage": false, "lastPage": 1},
                "media": [manga]}}}));
        }
        reply(200, json!({"data": {}}))
    }));
    *crate::seadex::ANILIST_BASE.lock().unwrap() = Some(server.clone());
    *crate::seadex::SEADEX_BASE.lock().unwrap() = Some(format!("{server}/seadex"));
    *crate::seadex::KITSU_BASE.lock().unwrap() = Some(format!("{server}/kitsu"));
    *crate::mangadex::BASE.lock().unwrap() = Some(format!("{server}/md"));
    *crate::nyaa::DOWNLOAD_BASE.lock().unwrap() = Some(server.clone());
    let _reset = Reset;
    let _nyaa = NyaaAt::new(&server);

    let (base, out) = dir("manga-torrent-chapters");
    let mut h = app_harness(base.path());
    set_size(1440.0, 1500.0);
    h.app.settings.manga_dir = base.path().join("Manga");
    wait_until(&mut h, "the torrent engine", |g| {
        matches!(g.app.engine, crate::app::EngineState::Ready(_))
    });
    click(&mut h, "Manga");
    click(&mut h, "Discover");
    wait_for(&mut h, "Ink Road");
    click(&mut h, "Ink Road");
    wait_until(&mut h, "MangaDex's chapters", |g| {
        g.app.reader.list(30001).is_some()
    });
    wait_for(&mut h, "Chapter 4");

    // Every chapter, in order: 3, 4 and 6 from the torrent, and 5 too
    // (MangaDex only links to its publisher for it).
    let all = h.app.chapters_of(30001);
    let keys: Vec<String> = all.iter().map(|c| c.key()).collect();
    assert_eq!(keys, ["1", "2", "3", "4", "5", "6"]);
    let torrent: Vec<&str> = (all.iter())
        .filter(|c| c.id.starts_with(crate::mangadex::TORRENT))
        .map(|c| c.number.as_deref().unwrap())
        .collect();
    assert_eq!(torrent, ["3", "4", "5", "6"]);
    assert!(shows_containing(&h, "Torrent · Chapters 1–6 · digital"));
    assert!(shows_containing(&h, "4 from torrents"));
    assert!(shows(
        &h,
        "Not found on any site or in any torrent: chapters 7–8"
    ));
    assert!(!shows_containing(&h, "publisher's site"));
    save(&h, &out, "1-chapters");

    // Reading on from chapter 2: chapter 3, from the torrent.
    send(
        &mut h,
        [act(Action::Reader(
            crate::app::reader_ui::ReaderAction::Open {
                id: 30001,
                key: "2".into(),
            },
        ))],
    );
    send(
        &mut h,
        [act(Action::Reader(
            crate::app::reader_ui::ReaderAction::Next,
        ))],
    );
    let r = h.app.reader.reading.as_ref().expect("reading");
    assert_eq!(r.chapter.key(), "3");
    assert!(matches!(r.count, crate::app::discover_ui::Loaded::Loading));
    assert!(shows_containing(&h, "Downloading from a torrent"));
    save(&h, &out, "2-getting");
    wait_until(&mut h, "its torrent downloading", |g| {
        g.app.engine().is_some_and(|e| {
            e.torrents()
                .iter()
                .any(|(_, t)| t.info_hash().as_string().eq_ignore_ascii_case(&hash))
        })
    });
    let engine = h.app.engine().unwrap();
    let (_, handle) = engine.torrents().pop().unwrap();
    assert_eq!(
        handle
            .only_files()
            .map(|f| f.into_iter().collect::<Vec<_>>()),
        Some(vec![2]),
        "that chapter's file alone"
    );

    // Here, once the torrent's done with it: it opens.
    let png = {
        let img = image::RgbaImage::from_pixel(20, 30, image::Rgba([90, 120, 200, 255]));
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    };
    crate::manga::files::write_cbz(
        &handle.output_folder().join("Ink Road c003 (Digital).cbz"),
        &[(png.clone(), "png"), (png, "png")],
        &Default::default(),
    )
    .unwrap();
    for (done, saved) in [(false, false), (true, true)] {
        if done {
            torrents_done(&mut h);
        }
        h.app.manga.rescan(30001, true);
        send(
            &mut h,
            [act(Action::Reader(
                crate::app::reader_ui::ReaderAction::Go(0),
            ))],
        );
        let r = h.app.reader.reading.as_ref().expect("reading");
        assert_eq!((r.chapter.key().as_str(), r.saved), ("3", saved));
    }
    let r = h.app.reader.reading.as_ref().expect("reading");
    assert!(matches!(r.count, crate::app::discover_ui::Loaded::Ready(2)));
}

/// Chapters from other sites besides MangaDex: each number from where it's
/// best (an official translation before MangaDex's fan scans, MangaDex
/// before another site's), the gaps filled; read from there (asked as a
/// browser on the site would), and saved from there.
#[test]
fn reads_and_saves_chapters_from_other_sites() {
    let _net = crate::mock_http::mocked();
    use crate::mock_http::{Resp, mock, reply};
    use serde_json::{Value, json};
    use std::sync::{Arc, Mutex};

    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            *crate::seadex::ANILIST_BASE.lock().unwrap() = None;
            *crate::seadex::SEADEX_BASE.lock().unwrap() = None;
            *crate::seadex::KITSU_BASE.lock().unwrap() = None;
            *crate::mangadex::BASE.lock().unwrap() = None;
            *crate::manga::online::WEEB_CENTRAL_BASE.lock().unwrap() = None;
            *crate::manga::online::MANGAPILL_BASE.lock().unwrap() = None;
        }
    }
    let png = {
        let img = image::RgbaImage::from_pixel(20, 30, image::Rgba([60, 160, 90, 255]));
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    };
    let referers: Arc<Mutex<Vec<String>>> = Arc::default();
    let seen = referers.clone();
    let base: Arc<Mutex<String>> = Arc::default();
    let base_in = base.clone();
    let rt = tokio::runtime::Runtime::new().unwrap();
    let server = rt.block_on(mock(move |req| {
        let path = req.target.split('?').next().unwrap().to_owned();
        let at = base_in.lock().unwrap().clone();
        if path.starts_with("/pics/") {
            seen.lock()
                .unwrap()
                .push(req.headers.get("referer").cloned().unwrap_or_default());
            return Resp::binary(200, png.clone());
        }
        let html = |s: String| Resp::html(200, &s);
        // Nyaa: another series' torrent only.
        if path.starts_with("/nyaa") {
            return Resp::html(
                200,
                r#"<rss xmlns:nyaa="https://nyaa.si/xmlns/nyaa" version="2.0"><channel>
                <item><title>Other Tale v01 (Digital)</title><guid>https://nyaa.si/view/5</guid>
                <nyaa:seeders>5</nyaa:seeders><nyaa:infoHash>0000000000000000000000000000000000000005</nyaa:infoHash>
                <nyaa:size>1 MiB</nyaa:size><nyaa:trusted>No</nyaa:trusted><nyaa:remake>No</nyaa:remake></item>
                </channel></rss>"#,
            );
        }
        match path.as_str() {
            "/wc/search/data" => {
                return html(format!(
                    r#"<article class="bg-base-300 flex gap-4 p-4"><a href="{at}/wc/series/01INK/Ink-Road">
                    <img src="c.jpg" alt="Ink Road cover"></a><div>Official</div></article>"#
                ));
            }
            "/wc/series/01INK/full-chapter-list" => {
                let entry = |n: u32, official: bool| {
                    format!(
                        r#"<a href="/chapters/01CH{n}" class="flex">{}<span class="">Chapter {n}</span>
                        <time datetime="2024-01-0{n}T00:00:00Z">x</time></a>"#,
                        if official { r#"<img src="/static/images/chapter-badge-official.svg">"# } else { "" }
                    )
                };
                return html((1..=4).map(|n| entry(n, n <= 3)).collect());
            }
            p if p.starts_with("/wc/chapters/") => {
                let ch = p.trim_start_matches("/wc/chapters/").trim_end_matches("/images");
                return html(format!(
                    "<section><img\n\tsrc=\"{at}/pics/{ch}-1.png\" alt=\"Page 1\">\
                     <img src=\"{at}/pics/{ch}-2.png\" alt=\"Page 2\"></section>"
                ));
            }
            "/mp/search" => {
                return html(
                    r#"<a href="/manga/77/ink-road" class="mb-2"><div class="mt-3">Ink Road</div></a>"#.into(),
                );
            }
            "/mp/manga/77/ink-road" => {
                return html(
                    (1..=6)
                        .map(|n| format!(r#"<a class="border" href="/chapters/77-{n}/ink-road-chapter-{n}">Chapter {n}</a>"#))
                        .collect(),
                );
            }
            p if p.starts_with("/mp/chapters/") => {
                return html(format!(
                    r#"<img class="js-page" data-src="{at}/pics/mp-1.jpeg" alt="1"/>
                       <img class="js-page" data-src="{at}/pics/mp-2.jpeg" alt="2"/>"#
                ));
            }
            "/md/manga" => {
                return reply(200, json!({"result": "ok", "data": [{"id": "md-1",
                    "attributes": {"title": {"en": "Ink Road"}, "links": {"al": "30001"}}}]}));
            }
            "/md/manga/md-1/feed" => {
                let chapter = |id: &str, n: &str, external: Option<&str>| {
                    json!({"id": id, "attributes": {"chapter": n, "volume": "1", "title": format!("Part {n}"),
                        "translatedLanguage": "en", "pages": if external.is_some() { 0 } else { 2 },
                        "externalUrl": external}, "relationships": [
                            {"type": "scanlation_group", "attributes": {"name": "Ink Scans"}}]})
                };
                return reply(200, json!({"result": "ok", "total": 3, "data": [
                    chapter("c1", "1", None), chapter("c2", "2", None),
                    chapter("c5", "5", Some("https://publisher.example/read/5"))]}));
            }
            _ => {}
        }
        let body: Value = serde_json::from_slice(&req.body).unwrap_or_default();
        let q = body["query"].as_str().unwrap_or_default();
        let manga = json!({"id": 30001, "type": "MANGA", "title": {"english": "Ink Road"},
            "format": "MANGA", "countryOfOrigin": "JP", "chapters": 8});
        if q.contains("Media(id: $id)") {
            return reply(200, json!({"data": {"Media": manga}}));
        }
        if q.contains("type: $type") {
            return reply(200, json!({"data": {"Page": {"pageInfo": {"hasNextPage": false, "lastPage": 1},
                "media": [manga]}}}));
        }
        reply(200, json!({"data": {}}))
    }));
    *base.lock().unwrap() = server.clone();
    *crate::seadex::ANILIST_BASE.lock().unwrap() = Some(server.clone());
    *crate::seadex::SEADEX_BASE.lock().unwrap() = Some(format!("{server}/seadex"));
    *crate::seadex::KITSU_BASE.lock().unwrap() = Some(format!("{server}/kitsu"));
    *crate::mangadex::BASE.lock().unwrap() = Some(format!("{server}/md"));
    *crate::manga::online::WEEB_CENTRAL_BASE.lock().unwrap() = Some(format!("{server}/wc"));
    *crate::manga::online::MANGAPILL_BASE.lock().unwrap() = Some(format!("{server}/mp"));
    let _reset = Reset;
    let _nyaa = NyaaAt::new(&server);

    let (dirs, out) = dir("manga-other-sites");
    let mut h = app_harness(dirs.path());
    set_size(1440.0, 1500.0);
    h.app.settings.manga_dir = dirs.path().join("Manga");
    click(&mut h, "Manga");
    click(&mut h, "Discover");
    wait_for(&mut h, "Ink Road");
    click(&mut h, "Ink Road");
    wait_until(&mut h, "every site's chapters", |g| {
        g.app.reader.list(30001).is_some()
            && g.app.reader.online_list(30001).is_some()
            && g.app.manga.found(30001).is_some()
    });

    // 1-3 the official translation's; 4 Weeb Central's scans (MangaDex
    // hasn't it; before MangaPill's); 5 and 6 MangaPill's (MangaDex only
    // links to 5's publisher). Nowhere has 7 or 8.
    let all = h.app.chapters_of(30001);
    let got: Vec<(String, String)> = all
        .iter()
        .map(|c| (c.key(), c.group.clone().unwrap_or_default()))
        .collect();
    let want = |k: &str, g: &str| (k.to_owned(), g.to_owned());
    assert_eq!(
        got,
        [
            want("1", "Weeb Central · official"),
            want("2", "Weeb Central · official"),
            want("3", "Weeb Central · official"),
            want("4", "Weeb Central"),
            want("5", "MangaPill"),
            want("6", "MangaPill"),
        ]
    );
    assert_eq!(
        all[0].title.as_deref(),
        Some("Part 1"),
        "MangaDex's title kept"
    );
    wait_for(&mut h, "Chapter 6");
    assert!(shows_containing(
        &h,
        "4 from Weeb Central · 2 from MangaPill"
    ));
    assert!(shows(
        &h,
        "Not found on any site or in any torrent: chapters 7–8"
    ));
    save(&h, &out, "1-chapters");

    // Read from Weeb Central, its pictures asked as from its site.
    send(
        &mut h,
        [act(Action::Reader(
            crate::app::reader_ui::ReaderAction::Open {
                id: 30001,
                key: "3".into(),
            },
        ))],
    );
    wait_until(&mut h, "its pages", |g| {
        g.app
            .reader
            .reading
            .as_ref()
            .is_some_and(|r| matches!(r.count, crate::app::discover_ui::Loaded::Ready(2)))
    });
    let store = h.app.reader.store.clone();
    let page = rt.block_on(store.get("wc:01CH3", 0)).unwrap();
    assert_eq!(&page[..4], b"\x89PNG");
    assert_eq!(
        referers.lock().unwrap().last().map(String::as_str),
        Some(format!("{server}/wc/").as_str())
    );
    send(
        &mut h,
        [act(Action::Reader(
            crate::app::reader_ui::ReaderAction::Close,
        ))],
    );

    // Saved from MangaPill.
    send(
        &mut h,
        [act(Action::Manga(
            crate::app::manga_ui::MangaAction::Save {
                id: 30001,
                key: "6".into(),
            },
        ))],
    );
    assert!(
        h.app
            .status
            .as_ref()
            .is_some_and(|s| s.text == "Saving 1 chapter from MangaPill"),
        "{:?}",
        h.app.status.as_ref().map(|s| &s.text)
    );
    wait_until(&mut h, "chapter 6 saved", |g| {
        g.app.manga.local_book(30001, "6").is_some()
    });
    let book = h.app.manga.local_book(30001, "6").unwrap().path.clone();
    let (pages, info) = crate::manga::files::read_pages(&book).unwrap();
    assert_eq!(pages.len(), 2);
    let info = info.expect("what it is");
    assert_eq!(info.number.as_deref(), Some("6"));
    assert_eq!(
        referers.lock().unwrap().last().map(String::as_str),
        Some(format!("{server}/mp/").as_str())
    );
}

/// The publishers' own sites: MANGA Plus (protobuf; its pictures XOR'd,
/// asked with its viewer's token; the chapters only its app's subscribers
/// read left out), VIZ (its pictures' addresses asked as they're wanted,
/// their tiles put back; its members' chapters left out) and WEBTOON (read
/// down the page, its pictures asked as from its site). Each chapter from
/// the first of them that has it; read, and saved, as their own readers
/// show them.
#[test]
fn reads_chapters_from_publishers_sites() {
    let _net = crate::mock_http::mocked();
    use crate::manga::online::made;
    use crate::mock_http::{Resp, mock, reply};
    use serde_json::json;
    use std::sync::{Arc, Mutex};

    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            *crate::seadex::ANILIST_BASE.lock().unwrap() = None;
            *crate::seadex::SEADEX_BASE.lock().unwrap() = None;
            *crate::seadex::KITSU_BASE.lock().unwrap() = None;
            *crate::mangadex::BASE.lock().unwrap() = None;
            *crate::manga::online::MANGAPLUS_BASE.lock().unwrap() = None;
            *crate::manga::online::WEBTOON_BASE.lock().unwrap() = None;
            *crate::manga::online::VIZ_BASE.lock().unwrap() = None;
        }
    }
    let png = {
        let img = image::RgbaImage::from_pixel(20, 30, image::Rgba([60, 160, 90, 255]));
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    };
    let key = [0x5a_u8, 0xc3, 0x01, 0xff];
    let xored: Vec<u8> = png
        .iter()
        .zip(key.iter().cycle())
        .map(|(b, k)| b ^ k)
        .collect();
    // VIZ's page: its tiles shuffled (each its place backwards), the order
    // in its EXIF.
    let order: Vec<u32> = (0..8 * 13).rev().collect();
    let (scrambled, plain) = made::shuffled(&order);
    let viz_page = {
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 100)
            .encode_image(&scrambled)
            .unwrap();
        let id: Vec<String> = order.iter().map(|o| format!("{o:x}")).collect();
        made::with_exif(&jpeg, &id.join(":"))
    };
    // What each picture was asked with: (path, referer, token).
    let asked: Arc<Mutex<Vec<(String, String, String)>>> = Arc::default();
    let seen = asked.clone();
    let base: Arc<Mutex<String>> = Arc::default();
    let base_in = base.clone();
    let rt = tokio::runtime::Runtime::new().unwrap();
    let plain_png = png.clone();
    let server = rt.block_on(mock(move |req| {
        let png = &plain_png;
        let path = req.target.split('?').next().unwrap().to_owned();
        let at = base_in.lock().unwrap().clone();
        let header = |k: &str| req.headers.get(k).cloned().unwrap_or_default();
        if path.starts_with("/pics/") {
            seen.lock().unwrap().push((
                path.clone(),
                header("referer"),
                header("plus-vw-token"),
            ));
            return match path.as_str() {
                // MANGA Plus's: only with its viewer's token.
                p if p.starts_with("/pics/mplus") && header("plus-vw-token") != "tok-1" => {
                    Resp::html(400, "Bad Request")
                }
                p if p.starts_with("/pics/mplus") => Resp::binary(200, xored.clone()),
                p if p.starts_with("/pics/viz") => Resp::binary(200, viz_page.clone()),
                _ => Resp::binary(200, png.clone()),
            };
        }
        if path.starts_with("/nyaa") {
            return Resp::html(200, r#"<rss version="2.0"><channel></channel></rss>"#);
        }
        let proto = |b: Vec<u8>| Resp::binary(200, b);
        match path.as_str() {
            "/mplus/api/title_list/allV2" => {
                assert!(!header("session-token").is_empty(), "its reader's session");
                return proto(made::title_list(&[
                    (100002, "Night Tide", 0),
                    (200001, "Lamp Street", 1),
                    (100001, "Lamp Street", 0),
                ]));
            }
            "/mplus/api/title_detailV3" => {
                assert_eq!(req.query()["title_id"], "100001");
                return proto(made::title_detail(vec![
                    (
                        vec![
                            made::chapter(1001, "#001", Some("Chapter 1: The Lamp")),
                            made::chapter(1002, "#002", Some("Chapter 2")),
                        ],
                        vec![made::chapter(1005, "#005", Some("Chapter 5"))],
                        vec![made::chapter(1009, "#009", Some("Chapter 9: Night"))],
                    ),
                ]));
            }
            "/mplus/api/manga_viewer_v3" => {
                return proto(made::viewer(
                    &[
                        (&format!("{at}/pics/mplus-1.png?hash=a"), "5ac301ff"),
                        (&format!("{at}/pics/mplus-2.png?hash=b"), "5ac301ff"),
                    ],
                    "tok-1",
                ));
            }
            "/viz/search" => {
                return Resp::html(
                    200,
                    r#"<div class="p-cs-tile"><a href="/shonenjump/chapters/lamp-street" rel="Lamp Street"
                       class="disp-bl color-white o_property-link"><div>Lamp Street</div></a></div>"#,
                );
            }
            "/viz/shonenjump/chapters/lamp-street" => {
                let entry = |n: u32, target: String| {
                    format!(
                        r#"<a id="ch-{n}00" name="{n}" href="{target}" data-target-url="{target}"
                           class="o_chapter-container flex"><div>Ch. {n}</div></a>"#
                    )
                };
                return Resp::html(
                    200,
                    &[
                        entry(1, "/shonenjump/lamp-street-chapter-1/chapter/5201?action=read".into()),
                        entry(3, "/shonenjump/lamp-street-chapter-3/chapter/5203?action=read".into()),
                        entry(
                            4,
                            "javascript:tryReadChapter(5204,'/shonenjump/lamp-street-chapter-4/chapter/5204?action=read');"
                                .into(),
                        ),
                    ]
                    .concat(),
                );
            }
            "/viz/shonenjump/lamp-street-chapter-3/chapter/5203" => {
                return Resp::html(200, "<script>var pages        = 1;</script>");
            }
            "/viz/manga/get_manga_url" => {
                assert_eq!(header("x-client-login"), "false");
                let q = req.query();
                assert_eq!(q["manga_id"], "5203");
                let n = q["pages"].clone();
                return reply(200, json!({"data": {n.clone(): format!("{at}/pics/viz-{n}.jpg")}, "ok": 1}));
            }
            "/wt/en/search" => {
                return Resp::html(
                    200,
                    r#"<ul class="webtoon_list"><li><a href="https://www.webtoons.com/en/fantasy/lamp-street/list?title_no=95"
                       class="link _card_item" data-title-no="95" data-webtoon-type="WEBTOON">
                       <strong class="title">Lamp Street</strong></a></li></ul>"#,
                );
            }
            "/wt/api/v1/webtoon/95/episodes" => {
                return reply(
                    200,
                    json!({"result": {"episodeList": [{"episodeNo": 6, "episodeTitle": "Ep. 6 - Tides",
                        "viewerLink": "/en/fantasy/lamp-street/ep-6/viewer?title_no=95&episode_no=6",
                        "exposureDateMillis": 1_753_747_201_000_i64}]}}),
                );
            }
            "/wt/en/fantasy/lamp-street/ep-6/viewer" => {
                return Resp::html(
                    200,
                    &format!(
                        r#"<div class="viewer_img _img_viewer_area " id="_imageList">
                        <img src="x.png" alt="image" class="_images" data-url="{at}/pics/wt-1.png?type=q90">
                        <img src="x.png" alt="image" class="_images" data-url="{at}/pics/wt-2.png?type=q90">
                        <img src="x.png" alt="image" class="_images" data-url="{at}/pics/wt-3.png?type=q90"></div>"#
                    ),
                );
            }
            // MangaDex hasn't got it.
            "/md/manga" => return reply(200, json!({"result": "ok", "data": []})),
            _ => {}
        }
        let body: serde_json::Value = serde_json::from_slice(&req.body).unwrap_or_default();
        let q = body["query"].as_str().unwrap_or_default();
        let manga = json!({"id": 30002, "type": "MANGA", "title": {"english": "Lamp Street"},
            "format": "MANGA", "countryOfOrigin": "JP", "chapters": 9});
        if q.contains("Media(id: $id)") {
            return reply(200, json!({"data": {"Media": manga}}));
        }
        if q.contains("type: $type") {
            return reply(200, json!({"data": {"Page": {"pageInfo": {"hasNextPage": false, "lastPage": 1},
                "media": [manga]}}}));
        }
        reply(200, json!({"data": {}}))
    }));
    *base.lock().unwrap() = server.clone();
    *crate::seadex::ANILIST_BASE.lock().unwrap() = Some(server.clone());
    *crate::seadex::SEADEX_BASE.lock().unwrap() = Some(format!("{server}/seadex"));
    *crate::seadex::KITSU_BASE.lock().unwrap() = Some(format!("{server}/kitsu"));
    *crate::mangadex::BASE.lock().unwrap() = Some(format!("{server}/md"));
    *crate::manga::online::MANGAPLUS_BASE.lock().unwrap() = Some(format!("{server}/mplus"));
    *crate::manga::online::WEBTOON_BASE.lock().unwrap() = Some(format!("{server}/wt"));
    *crate::manga::online::VIZ_BASE.lock().unwrap() = Some(format!("{server}/viz"));
    let _reset = Reset;
    let _nyaa = NyaaAt::new(&server);

    let (dirs, out) = dir("manga-publishers-sites");
    let mut h = app_harness(dirs.path());
    set_size(1440.0, 1500.0);
    h.app.settings.manga_dir = dirs.path().join("Manga");
    click(&mut h, "Manga");
    click(&mut h, "Discover");
    wait_for(&mut h, "Lamp Street");
    click(&mut h, "Lamp Street");
    wait_until(&mut h, "every site's chapters", |g| {
        g.app.reader.list(30002).is_some() && g.app.reader.online_list(30002).is_some()
    });

    // 1, 2 and 9 MANGA Plus's (5 its app's subscribers'); 3 VIZ's (1 it
    // has too, MANGA Plus's first; 4 its members'); 6 WEBTOON's.
    let all = h.app.chapters_of(30002);
    let got: Vec<(String, String, Option<String>)> = all
        .iter()
        .map(|c| {
            (
                c.key(),
                c.group.clone().unwrap_or_default(),
                c.title.clone(),
            )
        })
        .collect();
    let want =
        |k: &str, g: &str, t: Option<&str>| (k.to_owned(), g.to_owned(), t.map(str::to_owned));
    assert_eq!(
        got,
        [
            want("1", "MANGA Plus · official", Some("The Lamp")),
            want("2", "MANGA Plus · official", None),
            want("3", "VIZ · official", None),
            want("6", "WEBTOON · official", Some("Tides")),
            want("9", "MANGA Plus · official", Some("Night")),
        ]
    );
    wait_for(&mut h, "Chapter 9 · Night");
    assert!(shows_containing(
        &h,
        "3 from MANGA Plus · 1 from WEBTOON · 1 from VIZ"
    ));
    save(&h, &out, "1-chapters");

    let open = |h: &mut Harness, key: &str, pages: usize| {
        send(
            h,
            [act(Action::Reader(
                crate::app::reader_ui::ReaderAction::Open {
                    id: 30002,
                    key: key.into(),
                },
            ))],
        );
        wait_until(h, "its pages", |g| {
            g.app.reader.reading.as_ref().is_some_and(
                |r| matches!(r.count, crate::app::discover_ui::Loaded::Ready(n) if n == pages),
            )
        });
    };
    let close = |h: &mut Harness| {
        send(
            h,
            [act(Action::Reader(
                crate::app::reader_ui::ReaderAction::Close,
            ))],
        )
    };
    let store = h.app.reader.store.clone();

    // MANGA Plus's: its pictures XOR'd, undone; asked with its viewer's
    // token, as from its site.
    open(&mut h, "1", 2);
    let page = rt.block_on(store.get("mplus:1001", 0)).unwrap();
    assert_eq!(*page, png, "the key undone");
    // (The reader may have asked for the next page ahead, too.)
    let mplus: Vec<_> = (asked.lock().unwrap().iter())
        .filter(|a| a.0.starts_with("/pics/mplus"))
        .cloned()
        .collect();
    assert!(
        mplus.iter().any(|a| a.0 == "/pics/mplus-1.png"),
        "{mplus:?}"
    );
    for (path, referer, token) in &mplus {
        assert!(
            path.ends_with(".png"),
            "what's after '#' isn't sent: {path}"
        );
        assert_eq!(
            (referer.as_str(), token.as_str()),
            (format!("{server}/mplus/").as_str(), "tok-1")
        );
    }
    close(&mut h);

    // VIZ's: each picture's address asked as it's wanted, its tiles put
    // back.
    open(&mut h, "3", 2);
    let page = rt
        .block_on(store.get("viz:/shonenjump/lamp-street-chapter-3/chapter/5203", 1))
        .unwrap();
    let back = image::load_from_memory(&page).unwrap().to_luma8();
    assert_eq!(back.dimensions(), plain.dimensions());
    let off = back
        .enumerate_pixels()
        .filter(|(x, y, p)| p[0].abs_diff(plain.get_pixel(*x, *y)[0]) > 12)
        .count();
    assert!(off < 200, "{off} pixels off: its tiles back in place");
    assert!(
        (asked.lock().unwrap().iter()).any(|a| a.0 == "/pics/viz-1.jpg"),
        "the picture its address named"
    );
    close(&mut h);

    // WEBTOON's: down the page, left to right; its pictures asked as from
    // its site.
    open(&mut h, "6", 3);
    let r = h.app.reader.reading.as_ref().unwrap();
    assert_eq!((r.mode, r.rtl), (crate::manga::ReadMode::Vertical, false));
    let page = rt.block_on(store.get(r.token(), 2)).unwrap();
    assert_eq!(*page, png);
    let wt: Vec<_> = (asked.lock().unwrap().iter())
        .filter(|a| a.0.starts_with("/pics/wt"))
        .map(|a| (a.0.clone(), a.1.clone()))
        .collect();
    assert!(wt.iter().any(|a| a.0 == "/pics/wt-3.png"), "{wt:?}");
    assert!(
        wt.iter().all(|a| a.1 == format!("{server}/wt/")),
        "asked as from its site: {wt:?}"
    );
    save(&h, &out, "2-webtoon");
    close(&mut h);

    // Saved from VIZ: its pages as they're read (put back), and where they
    // came from.
    send(
        &mut h,
        [act(Action::Manga(
            crate::app::manga_ui::MangaAction::Save {
                id: 30002,
                key: "3".into(),
            },
        ))],
    );
    wait_until(&mut h, "chapter 3 saved", |g| {
        g.app.manga.local_book(30002, "3").is_some()
    });
    let book = h.app.manga.local_book(30002, "3").unwrap().path.clone();
    let (pages, info) = crate::manga::files::read_pages(&book).unwrap();
    assert_eq!(pages.len(), 2);
    let info = info.expect("what it is");
    assert_eq!(info.number.as_deref(), Some("3"));
    let saved = rt
        .block_on(store.get("viz:/shonenjump/lamp-street-chapter-3/chapter/5203", 1))
        .unwrap();
    assert_eq!(
        image::load_from_memory(&saved)
            .unwrap()
            .to_luma8()
            .dimensions(),
        plain.dimensions()
    );
}

/// A volume saved here whose pages say which chapters they're from holds
/// them: it's one row ("Chapters 4–6"), opened out to list them under it;
/// one of them read from the volume, where it starts. Reading on goes from
/// the chapter before the volume to it, then past it.
#[test]
fn a_saved_volume_opens_out_to_its_chapters() {
    use crate::app::reader_ui::{ListedKind, ReaderAction};
    use std::io::Write;
    let _net = crate::mock_http::mocked();
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            *crate::seadex::ANILIST_BASE.lock().unwrap() = None;
            *crate::mangadex::BASE.lock().unwrap() = None;
            *crate::nyaa::SEARCH_BASE.lock().unwrap() = None;
        }
    }
    // Nothing to ask anywhere: what's in its folder.
    let nowhere = "http://127.0.0.1:9".to_owned();
    *crate::seadex::ANILIST_BASE.lock().unwrap() = Some(nowhere.clone());
    *crate::mangadex::BASE.lock().unwrap() = Some(nowhere.clone());
    *crate::nyaa::SEARCH_BASE.lock().unwrap() = Some(nowhere);
    let _reset = Reset;
    let (base, out) = dir("manga-volume-rows");
    let mut h = app_harness(base.path());
    set_size(1440.0, 1200.0);
    h.app.settings.manga_dir = base.path().join("Manga");
    let media = crate::browse::Media {
        id: 30001,
        english: Some("Ink Road".into()),
        ..Default::default()
    };
    let root = h.app.settings.manga_dir.clone();
    let folder = h.app.manga.library.add(&media, &root).folder.clone();
    std::fs::create_dir_all(&folder).unwrap();
    let png = {
        let img = image::RgbaImage::from_pixel(8, 8, image::Rgba([1, 2, 3, 255]));
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    };
    for n in [1, 2, 3, 7] {
        crate::manga::files::write_cbz(
            &folder.join(format!("Ink Road - Ch. {n:03} [Ink Scans].cbz")),
            &[(png.clone(), "png")],
            &crate::manga::files::ComicInfo {
                number: Some(n.to_string()),
                ..Default::default()
            },
        )
        .unwrap();
    }
    // A digital volume: its pages named by chapter (4 starts on its first
    // page, 5 on its third, 6 on its fourth).
    let mut zip = zip::ZipWriter::new(
        std::fs::File::create(folder.join("Ink Road v02 (Digital).cbz")).unwrap(),
    );
    for (c, p) in [(4, 1), (4, 2), (5, 3), (6, 4)] {
        zip.start_file(
            format!("Ink Road - c{c:03} (v02) - p{p:03} [Digital].png"),
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
        zip.write_all(&png).unwrap();
    }
    zip.finish().unwrap();
    h.app.manga.rescan(30001, true);

    // One row for the volume, its chapters in it.
    let keys = |h: &Gui| -> Vec<String> {
        h.app
            .listed_chapters(30001)
            .iter()
            .map(|l| l.chapter.key())
            .collect()
    };
    assert_eq!(keys(&h), ["1", "2", "3", "v2", "7"]);
    let listed = h.app.listed_chapters(30001);
    assert!(matches!(
        listed[3].kind,
        ListedKind::Volume {
            open: false,
            holds: 3
        }
    ));
    assert_eq!(listed[3].chapter.group.as_deref(), Some("Chapters 4–6"));
    // Opened out: its chapters under it.
    send(
        &mut h,
        [act(Action::Manga(
            crate::app::manga_ui::MangaAction::OpenSaved(30001),
        ))],
    );
    click(&mut h, "Show 3 chapters");
    assert_eq!(keys(&h), ["1", "2", "3", "v2", "4", "5", "6", "7"]);
    assert!(shows_containing(&h, "Chapter 5") && shows(&h, "Hide chapters"));
    save(&h, &out, "1-opened-out");

    // Chapter 5: read in the volume, from its third page.
    send(
        &mut h,
        [act(Action::Reader(ReaderAction::Open {
            id: 30001,
            key: "5".into(),
        }))],
    );
    let r = h.app.reader.reading.as_ref().expect("reading");
    assert_eq!((r.chapter.key().as_str(), r.at), ("v2", 2));
    // At where 5 starts (the volume's third page): 4 read there, 5 not.
    send(&mut h, [act(Action::Reader(ReaderAction::Go(2)))]);
    let all = h.app.chapters_of(30001);
    let ch = |k: &str| all.iter().find(|c| c.key() == k).unwrap().clone();
    assert!(h.app.read_in_volume(30001, &ch("4")));
    assert!(!h.app.read_in_volume(30001, &ch("5")));

    // Reading on: 3, the volume, 7.
    send(
        &mut h,
        [act(Action::Reader(ReaderAction::Open {
            id: 30001,
            key: "3".into(),
        }))],
    );
    for want in ["v2", "7"] {
        send(&mut h, [act(Action::Reader(ReaderAction::Next))]);
        let r = h.app.reader.reading.as_ref().expect("reading");
        assert_eq!(r.chapter.key(), want);
    }
}

/// A volume whose pages don't say which chapters they're from: MangaDex
/// says (in any language's chapters) which are in it, and they fold into
/// it; one picked there reads by itself (where it starts isn't known).
#[test]
fn volumes_hold_the_chapters_mangadex_says() {
    use crate::app::reader_ui::{ChapterList, ListedKind, ReaderAction};
    let base = tempfile::tempdir().unwrap();
    let mut h = app_harness(base.path());
    h.app.settings.manga_dir = base.path().join("Manga");
    let media = crate::browse::Media {
        id: 30001,
        english: Some("Ink Road".into()),
        ..Default::default()
    };
    let root = h.app.settings.manga_dir.clone();
    let folder = h.app.manga.library.add(&media, &root).folder.clone();
    std::fs::create_dir_all(&folder).unwrap();
    let png = {
        let img = image::RgbaImage::from_pixel(8, 8, image::Rgba([1, 2, 3, 255]));
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    };
    for n in 1..=7 {
        crate::manga::files::write_cbz(
            &folder.join(format!("Ink Road - Ch. {n:03} [Ink Scans].cbz")),
            &[(png.clone(), "png")],
            &crate::manga::files::ComicInfo {
                number: Some(n.to_string()),
                ..Default::default()
            },
        )
        .unwrap();
    }
    // A volume whose pages are just numbered.
    crate::manga::files::write_cbz(
        &folder.join("Ink Road v02 (Digital).cbz"),
        &[(png.clone(), "png"), (png.clone(), "png")],
        &Default::default(),
    )
    .unwrap();
    h.app.manga.rescan(30001, true);
    // MangaDex: no chapters in English, but which volume each's in.
    let volumes = [
        (1.0, "1"),
        (2.0, "1"),
        (3.0, "1"),
        (4.0, "2"),
        (5.0, "2"),
        (6.0, "2"),
    ]
    .into_iter()
    .map(|(n, v)| (n, v.to_owned()))
    .collect();
    h.app.reader.chapters.insert(
        30001,
        (
            crate::app::discover_ui::Loaded::Ready(ChapterList {
                title: None,
                chapters: Vec::new(),
                lang: "en".into(),
                fallback: false,
                volumes,
            }),
            std::time::Instant::now(),
        ),
    );
    let listed = h.app.listed_chapters(30001);
    let keys: Vec<String> = listed.iter().map(|l| l.chapter.key()).collect();
    assert_eq!(keys, ["1", "2", "3", "v2", "7"]);
    assert!(matches!(
        listed[3].kind,
        ListedKind::Volume { holds: 3, .. }
    ));
    assert_eq!(listed[3].chapter.group.as_deref(), Some("Chapters 4–6"));
    // Chapter 5: its own file (where it starts in the volume isn't known).
    send(
        &mut h,
        [act(Action::Reader(ReaderAction::Open {
            id: 30001,
            key: "5".into(),
        }))],
    );
    let r = h.app.reader.reading.as_ref().expect("reading");
    assert_eq!((r.chapter.key().as_str(), r.saved), ("5", true));
}

/// "Save all unread" taking volumes from a torrent that nobody says the
/// chapters of: the volumes first, the chapters once they're here (their
/// pages say which they hold), not every chapter as well.
#[test]
fn chapters_wait_for_volumes_nobody_knows_the_chapters_of() {
    let _net = crate::mock_http::mocked();
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            *crate::nyaa::DOWNLOAD_BASE.lock().unwrap() = None;
        }
    }
    // Its torrents' files asked for nowhere.
    *crate::nyaa::DOWNLOAD_BASE.lock().unwrap() = Some("http://127.0.0.1:9".into());
    let _reset = Reset;
    let base = tempfile::tempdir().unwrap();
    let mut h = app_harness(base.path());
    h.app.settings.manga_dir = base.path().join("Manga");
    wait_until(&mut h, "the torrent engine", |g| {
        matches!(g.app.engine, crate::app::EngineState::Ready(_))
    });
    let media = crate::browse::Media {
        id: 30001,
        english: Some("Ink Road".into()),
        ..Default::default()
    };
    let root = h.app.settings.manga_dir.clone();
    h.app.manga.library.add(&media, &root);
    let item = |id: u64, title: &str| crate::nyaa::NyaaItem {
        site: crate::nyaa::Site::Nyaa,
        id,
        title: title.into(),
        seeders: 9,
        size: 1,
        info_hash: format!("{id:040}"),
        trusted: true,
        remake: false,
    };
    h.app.found_torrents(
        30001,
        Ok(vec![
            item(1, "Ink Road v01-03 (Digital)"),
            item(2, "Ink Road c001-030 (Digital)"),
        ]),
    );
    send(
        &mut h,
        [act(Action::Manga(
            crate::app::manga_ui::MangaAction::SaveUnread(30001),
        ))],
    );
    assert_eq!(
        h.app.status.as_ref().map(|s| s.text.as_str()),
        Some("Saving volumes 1–3 from 1 torrent; any later chapters will follow")
    );
    assert!(h.app.manga.jobs.views().is_empty(), "no chapters yet");
}

/// An 18+ manga's chapters from nhentai (18+ on): its own galleries in
/// your language ("Ch. 1-2" one row for both, "Ch. 3"), not another work's
/// with a word of its name; read from there, the app saying who it is.
#[test]
fn reads_adult_manga_from_nhentai() {
    let _net = crate::mock_http::mocked();
    use crate::mock_http::{Resp, mock, reply};
    use serde_json::{Value, json};
    use std::sync::{Arc, Mutex};

    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            *crate::seadex::ANILIST_BASE.lock().unwrap() = None;
            *crate::mangadex::BASE.lock().unwrap() = None;
            *crate::manga::online::NHENTAI_BASE.lock().unwrap() = None;
        }
    }
    let png = {
        let img = image::RgbaImage::from_pixel(8, 8, image::Rgba([9, 9, 9, 255]));
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    };
    let asked: Arc<Mutex<Vec<(String, String, String)>>> = Arc::default();
    let seen = asked.clone();
    let base: Arc<Mutex<String>> = Arc::default();
    let base_in = base.clone();
    let rt = tokio::runtime::Runtime::new().unwrap();
    let server = rt.block_on(mock(move |req| {
        let path = req.target.split('?').next().unwrap().to_owned();
        let at = base_in.lock().unwrap().clone();
        let header = |k: &str| req.headers.get(k).cloned().unwrap_or_default();
        seen.lock()
            .unwrap()
            .push((req.target.clone(), header("user-agent"), header("referer")));
        if path.starts_with("/nyaa") {
            return Resp::html(200, r#"<rss xmlns:nyaa="https://nyaa.si/xmlns/nyaa" version="2.0"><channel>
                <item><title>Other Tale v01</title><guid>https://nyaa.si/view/5</guid><nyaa:seeders>5</nyaa:seeders>
                <nyaa:infoHash>0000000000000000000000000000000000000005</nyaa:infoHash><nyaa:size>1 MiB</nyaa:size>
                <nyaa:trusted>No</nyaa:trusted><nyaa:remake>No</nyaa:remake></item></channel></rss>"#);
        }
        if path.starts_with("/pics/") {
            return Resp::binary(200, png.clone());
        }
        match path.as_str() {
            "/nh/api/v2/search" => {
                let g = |id: u64, title: &str, fav: u64| json!({"id": id, "media_id": "1",
                    "english_title": title, "japanese_title": "", "num_pages": 2, "num_favorites": fav});
                return reply(200, json!({"num_pages": 1, "result": [
                    g(501, "[Some Artist] Plum Lantern Ch. 1-2 [English]", 10),
                    g(503, "[Some Artist] Plum Lantern Ch. 3 [English]", 5),
                    g(504, "[Some Artist] Plum Lanterns of Autumn [English]", 99),
                ]}));
            }
            "/nh/api/v2/cdn" => {
                return reply(200, json!({"image_servers": [format!("{at}/pics")]}));
            }
            p if p.starts_with("/nh/api/v2/galleries/") => {
                return reply(200, json!({"pages": [{"path": "galleries/1/1.png"}, {"path": "galleries/1/2.png"}]}));
            }
            "/md/manga" => return reply(200, json!({"result": "ok", "data": []})),
            _ => {}
        }
        let body: Value = serde_json::from_slice(&req.body).unwrap_or_default();
        let q = body["query"].as_str().unwrap_or_default();
        if q.contains("Media(id: $id)") {
            return reply(200, json!({"data": {"Media": {"id": 30002, "type": "MANGA",
                "title": {"english": "Plum Lantern"}, "format": "MANGA", "isAdult": true, "chapters": 4}}}));
        }
        reply(200, json!({"data": {}}))
    }));
    *base.lock().unwrap() = server.clone();
    *crate::seadex::ANILIST_BASE.lock().unwrap() = Some(server.clone());
    *crate::mangadex::BASE.lock().unwrap() = Some(format!("{server}/md"));
    *crate::manga::online::NHENTAI_BASE.lock().unwrap() = Some(format!("{server}/nh"));
    let _reset = Reset;
    let _nyaa = NyaaAt::new(&server);

    let (dirs, out) = dir("manga-nhentai");
    let mut h = app_harness(dirs.path());
    set_size(1440.0, 1300.0);
    h.app.settings.adult = true;
    h.app.settings.manga_dir = dirs.path().join("Manga");
    let media = crate::browse::Media {
        id: 30002,
        english: Some("Plum Lantern".into()),
        adult: true,
        chapters: Some(4),
        ..Default::default()
    };
    let root = h.app.settings.manga_dir.clone();
    h.app.manga.library.add(&media, &root);
    send(
        &mut h,
        [act(Action::Manga(
            crate::app::manga_ui::MangaAction::OpenSaved(30002),
        ))],
    );
    wait_until(&mut h, "nhentai's galleries and its torrents", |g| {
        g.app.reader.online_list(30002).is_some() && g.app.manga.found(30002).is_some()
    });
    let all = h.app.chapters_of(30002);
    let got: Vec<(String, String)> = all.iter().map(|c| (c.id.clone(), c.label())).collect();
    let want = |id: &str, l: &str| (id.to_owned(), l.to_owned());
    assert_eq!(
        got,
        [want("nh:501", "Chapters 1–2"), want("nh:503", "Chapter 3")],
        "not the other work"
    );
    wait_until(&mut h, "its rows", |g| shows_containing(g, "Chapters 1–2"));
    assert!(shows_containing(&h, "2 from nhentai"));
    assert!(shows(
        &h,
        "Not found on any site or in any torrent: chapter 4"
    ));
    save(&h, &out, "1-chapters");
    // Searched in your language, by its name.
    let searched = asked
        .lock()
        .unwrap()
        .iter()
        .find(|(t, _, _)| t.starts_with("/nh/api/v2/search"))
        .map(|(t, ua, _)| (t.clone(), ua.clone()))
        .unwrap();
    assert!(searched.0.contains("language%3Aenglish"), "{}", searched.0);
    assert!(
        searched.1.starts_with("Ichioshi/"),
        "the app says who it is"
    );

    // Read from there.
    send(
        &mut h,
        [act(Action::Reader(
            crate::app::reader_ui::ReaderAction::Open {
                id: 30002,
                key: "3".into(),
            },
        ))],
    );
    wait_until(&mut h, "its pages", |g| {
        g.app
            .reader
            .reading
            .as_ref()
            .is_some_and(|r| matches!(r.count, crate::app::discover_ui::Loaded::Ready(2)))
    });
    let store = h.app.reader.store.clone();
    let page = rt.block_on(store.get("nh:503", 0)).unwrap();
    assert_eq!(&page[..4], b"\x89PNG");
    let picture = asked
        .lock()
        .unwrap()
        .iter()
        .rev()
        .find(|(t, _, _)| t.starts_with("/pics/"))
        .cloned()
        .unwrap();
    assert!(picture.1.starts_with("Ichioshi/"));
    assert_eq!(picture.2, format!("{server}/nh/"));
}

/// nhentai's catalogue instead of AniList's (18+ manga): Discover switched
/// to it, its galleries by popularity, one opened (its tags, artists, its
/// page nhentai's), kept in the library (never on a list, never asked of
/// AniList) and read as one book; Search's words shown in Discover.
#[test]
fn browses_nhentai_instead_of_anilist() {
    let _net = crate::mock_http::mocked();
    use crate::mock_http::{Resp, mock, reply};
    use serde_json::json;
    use std::sync::{Arc, Mutex};

    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            *crate::seadex::ANILIST_BASE.lock().unwrap() = None;
            *crate::mangadex::BASE.lock().unwrap() = None;
            *crate::manga::online::NHENTAI_BASE.lock().unwrap() = None;
        }
    }
    let png = {
        let img = image::RgbaImage::from_pixel(8, 12, image::Rgba([120, 80, 160, 255]));
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    };
    let asked: Arc<Mutex<Vec<String>>> = Arc::default();
    let seen = asked.clone();
    let base: Arc<Mutex<String>> = Arc::default();
    let base_in = base.clone();
    let rt = tokio::runtime::Runtime::new().unwrap();
    let server = rt.block_on(mock(move |req| {
        let path = req.target.split('?').next().unwrap().to_owned();
        let at = base_in.lock().unwrap().clone();
        seen.lock().unwrap().push(format!(
            "{} {}",
            req.target,
            String::from_utf8_lossy(&req.body)
        ));
        if path.starts_with("/thumbs/") || path.starts_with("/pics/") {
            return Resp::binary(200, png.clone());
        }
        match path.as_str() {
            "/nh/api/v2/cdn" => {
                return reply(200, json!({"image_servers": [format!("{at}/pics")],
                    "thumb_servers": [format!("{at}/thumbs")]}));
            }
            "/nh/api/v2/search" => {
                let g = |id: u64, title: &str| json!({"id": id, "media_id": "7",
                    "english_title": title, "japanese_title": "", "thumbnail": format!("galleries/7/{id}t.png"),
                    "num_pages": 2, "num_favorites": 50});
                return reply(200, json!({"num_pages": 1, "result": [
                    g(701, "[Some Artist] Plum Lantern [English]"),
                    g(702, "[Other Artist] Quiet Harbor [English]"),
                ]}));
            }
            "/nh/api/v2/galleries/701" => {
                let tag = |kind: &str, name: &str| json!({"type": kind, "name": name});
                return reply(200, json!({"id": 701, "media_id": "7",
                    "title": {"english": "[Some Artist] Plum Lantern [English]", "japanese": "", "pretty": "Plum Lantern"},
                    "thumbnail": {"path": "galleries/7/701t.png"}, "num_pages": 2, "upload_date": 1700000000,
                    "tags": [tag("artist", "some artist"), tag("language", "english"), tag("tag", "romance"),
                             tag("category", "manga")],
                    "pages": [{"path": "galleries/7/1.png"}, {"path": "galleries/7/2.png"}]}));
            }
            _ => {}
        }
        reply(200, json!({"data": {}}))
    }));
    *base.lock().unwrap() = server.clone();
    *crate::seadex::ANILIST_BASE.lock().unwrap() = Some(server.clone());
    *crate::mangadex::BASE.lock().unwrap() = Some(format!("{server}/md"));
    *crate::manga::online::NHENTAI_BASE.lock().unwrap() = Some(format!("{server}/nh"));
    let _reset = Reset;
    let _nyaa = NyaaAt::new(&server);

    let (dirs, out) = dir("manga-nhentai-discover");
    let mut h = app_harness(dirs.path());
    set_size(1440.0, 1300.0);
    h.app.settings.adult = true;
    h.app.settings.manga_dir = dirs.path().join("Manga");
    click(&mut h, "Manga");
    click(&mut h, "Discover");
    click(&mut h, "nhentai");
    assert!(h.app.nhentai_shown());
    wait_for(&mut h, "Plum Lantern");
    assert!(shows(&h, "Quiet Harbor"));
    save(&h, &out, "1-discover");

    // One opened: nhentai's, not AniList's.
    click(&mut h, "Plum Lantern");
    let id = crate::manga::online::NHENTAI_IDS + 701;
    assert!(matches!(&h.app.page, Page::Manga(mp) if mp.media.id == id));
    wait_until(&mut h, "its details", |g| g.app.details(id).is_some());
    wait_until(&mut h, "its book", |g| shows(g, "Whole book"));
    assert!(shows(&h, "nhentai ↗") && !shows(&h, "AniList ↗"));
    assert!(shows_containing(&h, "some artist"));
    assert!(!shows(&h, "Volumes"), "no torrents of volumes");
    save(&h, &out, "2-gallery");

    // Kept, 18+ (the Hentai tab), and on no list.
    click(&mut h, "+  Add to library");
    let kept = h.app.manga.library.find(id).expect("in the library");
    assert!(kept.adult);
    assert!(!h.app.may_list(id));

    // Read: its pages from nhentai.
    send(
        &mut h,
        [act(Action::Reader(
            crate::app::reader_ui::ReaderAction::Open {
                id,
                key: "1".into(),
            },
        ))],
    );
    wait_until(&mut h, "its pages", |g| {
        g.app
            .reader
            .reading
            .as_ref()
            .is_some_and(|r| matches!(r.count, crate::app::discover_ui::Loaded::Ready(2)))
    });
    send(
        &mut h,
        [act(Action::Reader(
            crate::app::reader_ui::ReaderAction::Close,
        ))],
    );
    // AniList never asked of it.
    let gallery = id.to_string();
    assert!(
        !asked.lock().unwrap().iter().any(|r| r.contains(&gallery)),
        "AniList asked of a gallery"
    );

    // Search: its words shown in Discover.
    click(&mut h, "Search");
    send(
        &mut h,
        [edit(|g| g.app.query = "artist:some-artist".into())],
    );
    send(&mut h, [act(Action::Search)]);
    assert!(matches!(h.app.page, Page::Discover));
    assert_eq!(h.app.discover.nh.ask.words, "artist:some-artist");
    // (Searches are spaced as nhentai asks: a few seconds.)
    wait_until(&mut h, "what's found", |g| {
        matches!(
            g.app.discover.nh.cache.get(&g.app.discover.nh.ask),
            Some((crate::app::discover_ui::Loaded::Ready(_), _))
        )
    });
    assert!(
        asked
            .lock()
            .unwrap()
            .iter()
            .any(|r| r.contains("artist%3Asome-artist")),
        "searched with its words"
    );
}

/// A BD batch whose files say "Show 01", no dash before the number: its
/// episodes are there to download (each from its row, and all at once), not
/// every button greyed out as if the release had none of them.
#[test]
fn downloads_from_a_batch_named_without_dashes() {
    let _net = crate::mock_http::mocked();
    use crate::debrid::jobs::tests::make_torrent;
    use crate::mock_http::{Resp, mock};

    let torrent = make_torrent(
        "[Grp] Show (BD)",
        &[
            ("[Grp] Show 02 [BD][1080p-FLAC][0662C7FB].mkv", 1000),
            ("[Grp] Show 01 [BD][1080p-FLAC][C9D8CAE4].mkv", 1000),
            ("[Grp] Show 03 [BD][1080p-FLAC][E1225A6E].mkv", 1000),
            ("[Grp] Show NCOP [BD][1080p-FLAC][E579034F].mkv", 100),
            ("[Grp] Show FLAG 1 [BD][1080p-FLAC][B5026783].mkv", 100),
        ],
    );
    let rt = tokio::runtime::Runtime::new().unwrap();
    let server = rt.block_on(mock(move |req| {
        if let Some(r) = details_reply(req) {
            return r;
        }
        match req.target.split('?').next().unwrap() {
            "/download/777.torrent" => Resp::binary(200, torrent.clone()),
            other => panic!("unexpected {other}"),
        }
    }));
    *crate::nyaa::DOWNLOAD_BASE.lock().unwrap() = Some(server.clone());
    let _reset = ResetNyaa;
    let _details = DetailsMocked::at(&server);
    let base = tempfile::tempdir().unwrap();
    let mut h = app_harness(base.path());
    h.app.page = anime_page(
        1,
        3,
        Some(crate::seadex::Release {
            group: "Grp".into(),
            is_best: false,
            dual_audio: false,
            tracker: "Nyaa".into(),
            url: "https://nyaa.si/view/777".into(),
            info_hash: "0".repeat(40),
            tags: vec![],
            files: vec![],
        }),
    );
    wait_until(&mut h, "its release read", has_release);
    let Page::Anime(ap) = &h.app.page else {
        unreachable!()
    };
    let crate::app::library_ui::Coverage::Batch { listing, files } = h.app.coverage(ap) else {
        unreachable!()
    };
    let names: Vec<(u32, &str)> = files
        .iter()
        .map(|(ep, i)| {
            let f = listing.files.iter().find(|f| f.index == *i).unwrap();
            (*ep, f.path.rsplit('/').next().unwrap())
        })
        .collect();
    assert_eq!(
        names,
        [
            (1, "[Grp] Show 01 [BD][1080p-FLAC][C9D8CAE4].mkv"),
            (2, "[Grp] Show 02 [BD][1080p-FLAC][0662C7FB].mkv"),
            (3, "[Grp] Show 03 [BD][1080p-FLAC][E1225A6E].mkv"),
        ],
        "each episode's file; the opening and FLAG 1 aren't episodes"
    );
    assert!(shows(&h, "↓  Download 3 missing"));
}

/// The second half of a season, as AniList counts it (1 to 12), from
/// releases that count the season through (S02E01 to E24): its twelfth is
/// their twenty-fourth. The first half's files, downloaded for it once, are
/// none of its episodes.
#[test]
fn a_later_part_of_a_season_has_its_own_episodes() {
    let _nowhere = Nowhere::new();
    use crate::app::library_ui::Coverage;
    use crate::mock_http::{Resp, mock, reply};
    use serde_json::json;

    let _direct = NoDirectDownloads::new();
    let rt = tokio::runtime::Runtime::new().unwrap();
    let server = rt.block_on(mock(move |req| {
        let path = req.target.split('?').next().unwrap();
        if path == "/anilist" {
            return reply(
                200,
                json!({"data": {"Media": {"status": "FINISHED", "format": "TV", "episodes": 12,
                    "genres": ["Comedy"], "studios": {"nodes": []}, "startDate": {}, "endDate": {},
                    "title": {"romaji": "Night Tide 2nd Season Part 2",
                              "english": "Night Tide Season 2 Part 2"},
                    "relations": {"edges": [{"relationType": "PREQUEL", "node":
                        {"id": 61, "type": "ANIME", "format": "TV", "episodes": 12,
                         "title": {"romaji": "Night Tide 2nd Season",
                                   "english": "Night Tide Season 2"}}}]}}}}),
            );
        }
        if let Some(r) = details_reply(req) {
            return r;
        }
        if !path.starts_with("/nyaa") {
            return reply(404, json!({}));
        }
        let items: String = (1..=24)
            .map(|n| {
                format!(
                    "<item><title>[Lamps] Night Tide S02E{n:02} 1080p WEB-DL</title>\
                     <guid>https://nyaa.si/view/{}</guid><nyaa:seeders>{}</nyaa:seeders>\
                     <nyaa:infoHash>{n:040x}</nyaa:infoHash><nyaa:size>1 GiB</nyaa:size>\
                     <nyaa:trusted>No</nyaa:trusted><nyaa:remake>No</nyaa:remake></item>",
                    700 + n,
                    60 - n
                )
            })
            .collect();
        Resp::html(
            200,
            &format!(
                r#"<rss xmlns:nyaa="https://nyaa.si/xmlns/nyaa" version="2.0"><channel>{items}</channel></rss>"#
            ),
        )
    }));
    *crate::nyaa::SEARCH_BASE.lock().unwrap() = Some(format!("{server}/nyaa"));
    let _details = DetailsMocked::at(&server);
    let base = tempfile::tempdir().unwrap();
    let mut h = app_harness(base.path());
    let anime = crate::seadex::Anime {
        anilist_id: 62,
        title: "Night Tide Season 2 Part 2".into(),
        alt_title: None,
        romaji: Some("Night Tide 2nd Season Part 2".into()),
        english: Some("Night Tide Season 2 Part 2".into()),
        format: Some("TV".into()),
        year: Some(2026),
        episodes: Some(12),
        cover_small: None,
        cover_large: None,
        entry: None,
        adult: false,
    };
    let root = h.app.library_dir();
    let folder = (h.app.library.add(&crate::app::new_series(&anime), &root))
        .folder
        .clone();
    std::fs::create_dir_all(&folder).unwrap();
    for name in [
        "Night Tide S02E05.mkv",
        "Night Tide S02E12.mkv",
        "Night Tide S02E13.mkv",
    ] {
        std::fs::write(folder.join(name), b"video").unwrap();
    }
    h.app.show_anime(anime, crate::app::Origin::Library);
    wait_until(&mut h, "its releases found, and its files read", |g| {
        let Page::Anime(ap) = &g.app.page else {
            return false;
        };
        matches!(g.app.coverage(ap), Coverage::PerEpisode(_)) && g.app.on_disk(62).len() == 1
    });
    assert_eq!(h.app.on_disk(62).into_iter().collect::<Vec<_>>(), [1]);
    let Page::Anime(ap) = &h.app.page else {
        unreachable!()
    };
    let Coverage::PerEpisode(items) = h.app.coverage(ap) else {
        unreachable!()
    };
    let ids: Vec<(u32, u64)> = items.iter().map(|(n, i)| (*n, i.id)).collect();
    let wanted: Vec<(u32, u64)> = (1..=12).map(|n| (n, 712 + u64::from(n))).collect();
    assert_eq!(ids, wanted, "S02E13 to E24, as 1 to 12");
    let (rows, extras) = h.app.episode_rows(ap);
    assert_eq!(rows.len(), 12);
    assert_eq!(rows[0].file.as_ref().unwrap().0, "Night Tide S02E13.mkv");
    let extras: Vec<&str> = extras.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(extras, ["Night Tide S02E05.mkv", "Night Tide S02E12.mkv"]);
    assert!(shows(&h, "↓  Download 11 missing"));
    // What plays is what's counted.
    let series = h.app.library.find(62).unwrap();
    let files = crate::app::watching::episode_files(series, &Default::default());
    let files: Vec<(u32, String)> = files
        .into_iter()
        .map(|(n, p)| (n, p.file_name().unwrap().to_string_lossy().into_owned()))
        .collect();
    assert_eq!(files, [(1, "Night Tide S02E13.mkv".to_owned())]);
}

/// A torrent holding a manga's volume and the chapters after it, picked
/// for both: one download of it, with every file wanted (not two, the
/// second's files replacing the first's).
#[test]
fn one_download_of_a_torrent_picked_twice() {
    let _net = crate::mock_http::mocked();
    use crate::debrid::jobs::tests::make_torrent;
    use crate::mock_http::{Resp, mock, reply};
    use serde_json::{Value, json};

    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            *crate::seadex::ANILIST_BASE.lock().unwrap() = None;
            *crate::mangadex::BASE.lock().unwrap() = None;
            *crate::nyaa::DOWNLOAD_BASE.lock().unwrap() = None;
        }
    }
    let both = make_torrent(
        "Ink Road (Digital)",
        &[
            ("Ink Road v01 (Digital).cbz", 30_000),
            ("Ink Road c002 (Digital).cbz", 10_000),
            ("Ink Road c003 (Digital).cbz", 10_000),
        ],
    );
    let hash = crate::engine::info_hash_of(&both).unwrap();
    let listed = hash.clone();
    let rt = tokio::runtime::Runtime::new().unwrap();
    let server = rt.block_on(mock(move |req| {
        let path = req.target.split('?').next().unwrap().to_owned();
        if path.starts_with("/nyaa") {
            return Resp::html(
                200,
                &format!(
                    r#"<rss xmlns:nyaa="https://nyaa.si/xmlns/nyaa" version="2.0"><channel>
                    <item><title>Ink Road v01,002-003 (Digital)</title><guid>https://nyaa.si/view/901</guid>
                    <nyaa:seeders>9</nyaa:seeders><nyaa:infoHash>{listed}</nyaa:infoHash>
                    <nyaa:size>50 KiB</nyaa:size><nyaa:trusted>Yes</nyaa:trusted>
                    <nyaa:remake>No</nyaa:remake></item></channel></rss>"#
                ),
            );
        }
        match path.as_str() {
            "/download/901.torrent" => return Resp::binary(200, both.clone()),
            "/md/manga" => {
                return reply(200, json!({"result": "ok", "data": [{"id": "md-1",
                    "attributes": {"title": {"en": "Ink Road"}, "links": {"al": "30001"}}}]}));
            }
            "/md/manga/md-1/feed" => {
                let chapter = |id: &str, n: &str, v: Option<&str>| json!({"id": id, "attributes": {
                    "chapter": n, "volume": v, "translatedLanguage": "en", "pages": 2},
                    "relationships": []});
                return reply(200, json!({"result": "ok", "total": 3, "data": [
                    chapter("c1", "1", Some("1")), chapter("c2", "2", None), chapter("c3", "3", None)]}));
            }
            "/md/manga/md-1/aggregate" => return reply(200, json!({"result": "ok", "volumes": {}})),
            _ => {}
        }
        let body: Value = serde_json::from_slice(&req.body).unwrap_or_default();
        let q = body["query"].as_str().unwrap_or_default();
        let manga = json!({"id": 30001, "type": "MANGA", "title": {"english": "Ink Road"},
            "format": "MANGA", "countryOfOrigin": "JP", "volumes": 1, "chapters": 3});
        if q.contains("Media(id: $id)") {
            return reply(200, json!({"data": {"Media": manga}}));
        }
        reply(200, json!({"data": {}}))
    }));
    *crate::seadex::ANILIST_BASE.lock().unwrap() = Some(server.clone());
    *crate::mangadex::BASE.lock().unwrap() = Some(format!("{server}/md"));
    *crate::nyaa::DOWNLOAD_BASE.lock().unwrap() = Some(server.clone());
    let _reset = Reset;
    let _nyaa = NyaaAt::new(&server);

    let (base, _out) = dir("manga-one-download");
    let mut h = app_harness(base.path());
    h.app.settings.manga_dir = base.path().join("Manga");
    wait_until(&mut h, "the torrent engine", |g| {
        matches!(g.app.engine, crate::app::EngineState::Ready(_))
    });
    let media = crate::browse::Media {
        id: 30001,
        english: Some("Ink Road".into()),
        volumes: Some(1),
        chapters: Some(3),
        kind: crate::media::MediaKind::Manga,
        ..Default::default()
    };
    let root = h.app.settings.manga_dir.clone();
    h.app.manga.library.add(&media, &root);
    send(
        &mut h,
        [act(Action::Manga(
            crate::app::manga_ui::MangaAction::OpenSaved(30001),
        ))],
    );
    wait_until(&mut h, "its chapters and torrents", |g| {
        g.app.reader.list(30001).is_some() && g.app.manga.found(30001).is_some()
    });
    send(
        &mut h,
        [act(Action::Manga(
            crate::app::manga_ui::MangaAction::SaveUnread(30001),
        ))],
    );
    assert_eq!(
        h.app.status.as_ref().map(|s| s.text.as_str()),
        Some("Saving volume 1, 2 chapters from 1 torrent")
    );
    wait_until(&mut h, "its download", |g| {
        g.app.engine().is_some_and(|e| !e.torrents().is_empty())
    });
    // Give a second download a moment to show up, if there were one.
    for _ in 0..20 {
        let _ = h.update(Message::Tick);
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let engine = h.app.engine().unwrap();
    let torrents = engine.torrents();
    assert_eq!(torrents.len(), 1);
    let only: Vec<usize> = torrents[0].1.only_files().unwrap().into_iter().collect();
    assert_eq!(only, [0, 1, 2], "its volume and both chapters");
    assert!(h.app.manga.jobs.views().is_empty(), "none from MangaDex");
}

/// Every download shows its series' cover: a chapter's manga's; a
/// torrent's series'; else that of the series (or manga) whose folder it's
/// going into (a stream's, a manga's torrent's).
#[test]
fn downloads_show_their_series_covers() {
    let base = tempfile::tempdir().unwrap();
    let h = app_harness(base.path());
    let mut h = h;
    let root = h.app.library_dir();
    let anime = crate::library::NewSeries {
        anilist_id: 1,
        english: Some("Night Tide".into()),
        cover: Some("https://covers.example/anime.jpg".into()),
        ..Default::default()
    };
    h.app.library.add(&anime, &root);
    let anime_folder = h.app.library.find(1).unwrap().folder.clone();
    h.app
        .library
        .find_mut(1)
        .unwrap()
        .downloads
        .insert("abc123".into());
    let manga = crate::browse::Media {
        id: 30001,
        english: Some("Ink Road".into()),
        cover: Some("https://covers.example/manga.jpg".into()),
        ..Default::default()
    };
    let manga_root = h.app.settings.manga_dir.clone();
    let manga_folder = h.app.manga.library.add(&manga, &manga_root).folder.clone();
    // A series on your servers (Sonarr's): no folder here, first in the
    // library. It's no download's.
    let mut remote: crate::library::Series = serde_json::from_value(serde_json::json!({
        "anilist_id": 2, "english": "Far Show", "folder": "",
        "cover": "https://covers.example/remote.jpg"}))
    .unwrap();
    remote.folder = std::path::PathBuf::new();
    h.app.library.series.insert(0, remote);
    let a = &h.app;
    let cover = |s: &str| Some(format!("https://covers.example/{s}.jpg"));
    // A chapter being saved: its manga's.
    assert_eq!(
        a.download_cover("", Some(&manga_folder), Some(30001)),
        cover("manga")
    );
    // A torrent of a series: its.
    assert_eq!(
        a.download_cover("ABC123", Some(&root.join("elsewhere")), None),
        cover("anime")
    );
    // Going into a folder: its series', or its manga's.
    assert_eq!(
        a.download_cover("", Some(&anime_folder.join("x")), None),
        cover("anime")
    );
    assert_eq!(
        a.download_cover("def", Some(&manga_folder.join("Ink Road (Digital)")), None),
        cover("manga")
    );
    assert_eq!(
        a.download_cover("def", Some(&base.path().join("other")), None),
        None
    );
}

/// Novels, a kind of their own: Discover asks AniList for its manga of the
/// novel format; one opens as a book's page (a light novel), kept in its
/// own folder and in the Novels library (not Manga's); not asked of the
/// manga sites.
#[test]
fn novels_are_a_kind_of_their_own() {
    let _net = crate::mock_http::mocked();
    use crate::mock_http::{mock, reply};
    use serde_json::{Value, json};
    use std::sync::{Arc, Mutex};

    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            *crate::seadex::ANILIST_BASE.lock().unwrap() = None;
            *crate::seadex::SEADEX_BASE.lock().unwrap() = None;
            *crate::seadex::KITSU_BASE.lock().unwrap() = None;
            *crate::mangadex::BASE.lock().unwrap() = None;
        }
    }
    let asked: Arc<Mutex<Vec<String>>> = Arc::default();
    let seen = asked.clone();
    let rt = tokio::runtime::Runtime::new().unwrap();
    let server = rt.block_on(mock(move |req| {
        let path = req.target.split('?').next().unwrap().to_owned();
        seen.lock()
            .unwrap()
            .push(format!("{path} {}", String::from_utf8_lossy(&req.body)));
        if path.starts_with("/nyaa") {
            return crate::mock_http::Resp::html(
                200,
                r#"<rss xmlns:nyaa="https://nyaa.si/xmlns/nyaa" version="2.0"><channel></channel></rss>"#,
            );
        }
        let body: Value = serde_json::from_slice(&req.body).unwrap_or_default();
        let q = body["query"].as_str().unwrap_or_default();
        let novel = json!({"id": 40001, "type": "MANGA", "format": "NOVEL",
            "title": {"english": "Lamp Street Tales"}, "countryOfOrigin": "JP", "volumes": 3});
        if q.contains("Media(id: $id)") {
            return reply(200, json!({"data": {"Media": novel}}));
        }
        if q.contains("type: $type") {
            let novels = body["variables"]["formatIn"] == json!(["NOVEL"]);
            return reply(200, json!({"data": {"Page": {"pageInfo": {"hasNextPage": false, "lastPage": 1},
                "media": if novels { vec![novel] } else { vec![] }}}}));
        }
        reply(200, json!({"data": {}}))
    }));
    *crate::seadex::ANILIST_BASE.lock().unwrap() = Some(server.clone());
    *crate::seadex::SEADEX_BASE.lock().unwrap() = Some(format!("{server}/seadex"));
    *crate::seadex::KITSU_BASE.lock().unwrap() = Some(format!("{server}/kitsu"));
    *crate::mangadex::BASE.lock().unwrap() = Some(format!("{server}/md"));
    let _reset = Reset;
    let _nyaa = NyaaAt::new(&server);

    let (base, out) = dir("novels");
    let mut h = app_harness(base.path());
    set_size(1440.0, 1100.0);
    h.app.settings.manga_dir = base.path().join("Manga");
    click(&mut h, "Novels");
    assert_eq!(h.app.kind(), crate::media::MediaKind::Novel);
    click(&mut h, "Discover");
    wait_for(&mut h, "Lamp Street Tales");
    assert!(
        asked
            .lock()
            .unwrap()
            .iter()
            .any(|r| r.contains("\"type\":\"MANGA\"") && r.contains("\"formatIn\":[\"NOVEL\"]")),
        "AniList's manga of the novel format"
    );
    save(&h, &out, "1-discover");

    click(&mut h, "Lamp Street Tales");
    assert!(matches!(&h.app.page, Page::Manga(mp)
        if mp.media.kind == crate::media::MediaKind::Novel));
    wait_until(&mut h, "its kind", |g| shows_containing(g, "Light novel"));
    click(&mut h, "+  Add to library");
    let kept = h.app.manga.library.find(40001).expect("kept");
    assert!(
        kept.folder.starts_with(base.path().join("Novels")),
        "{}",
        kept.folder.display()
    );
    assert_eq!(kept.kind(), crate::media::MediaKind::Novel);
    save(&h, &out, "2-page");

    // In the Novels library, not Manga's.
    click(&mut h, "Library");
    assert!(shows(&h, "Lamp Street Tales") && shows(&h, "1 novels"));
    click(&mut h, "Manga");
    assert!(!shows(&h, "Lamp Street Tales"));
    // The manga sites weren't asked.
    assert!(
        !asked.lock().unwrap().iter().any(|r| r.starts_with("/md/")),
        "MangaDex asked of a novel"
    );
}

/// Endless scrolling: a long shelf asks for its next page only once it's
/// scrolled near its end, and then by itself (nothing to click); and the
/// next again as that one is scrolled through.
#[test]
fn discover_goes_on_as_you_scroll() {
    let _net = crate::mock_http::mocked();
    use crate::mock_http::{mock, reply};
    use serde_json::{Value, json};
    use std::sync::Mutex;

    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            *crate::seadex::ANILIST_BASE.lock().unwrap() = None;
            *crate::seadex::SEADEX_BASE.lock().unwrap() = None;
            *crate::seadex::KITSU_BASE.lock().unwrap() = None;
        }
    }
    let rt = tokio::runtime::Runtime::new().unwrap();
    let pages: Arc<Mutex<Vec<u64>>> = Arc::default();
    let asked = pages.clone();
    let server = rt.block_on(mock(move |req| {
        let body: Value = serde_json::from_slice(&req.body).unwrap_or_default();
        let q = body["query"].as_str().unwrap_or_default();
        if !(q.contains("media(type: $type") && body["variables"]["type"] == "ANIME") {
            return reply(200, json!({"data": {}}));
        }
        // Three pages of 50.
        let page = body["variables"]["page"].as_u64().unwrap();
        asked.lock().unwrap().push(page);
        let media: Vec<Value> = (0..50)
            .map(|i| {
                let id = page * 100 + i;
                json!({"id": id, "title": {"english": format!("Show {id}")}, "format": "TV"})
            })
            .collect();
        reply(
            200,
            json!({"data": {"Page": {"pageInfo": {"hasNextPage": page < 3}, "media": media}}}),
        )
    }));
    *crate::seadex::ANILIST_BASE.lock().unwrap() = Some(server.clone());
    *crate::seadex::SEADEX_BASE.lock().unwrap() = Some(format!("{server}/seadex"));
    *crate::seadex::KITSU_BASE.lock().unwrap() = Some(format!("{server}/kitsu"));
    let _reset = Reset;

    let (base, _out) = dir("endless");
    let mut h = app_harness(base.path());
    set_size(1440.0, 900.0);
    click(&mut h, "Discover");
    let shown = |g: &Gui| match g.app.discover.cache.get(&g.app.discover.filter) {
        Some((crate::app::discover_ui::Loaded::Ready(p), _)) => p.items.len(),
        _ => 0,
    };
    wait_until(&mut h, "the first page", |g| shown(g) == 50);
    // Its end is far below the window: drawn, it asks for nothing.
    redraw(&mut h);
    for _ in 0..10 {
        std::thread::sleep(Duration::from_millis(20));
        let _ = h.update(Message::Tick);
    }
    assert_eq!(*pages.lock().unwrap(), [1], "not before it's near");

    // Scrolled to the bottom (a wheel turn, then the frame it draws).
    let scroll_down = |h: &mut Harness| {
        let mut ui = simulator(h);
        ui.point_at(iced::Point::new(900.0, 450.0));
        ui.simulate([
            iced::Event::Mouse(iced::mouse::Event::WheelScrolled {
                delta: iced::mouse::ScrollDelta::Pixels {
                    x: 0.0,
                    y: -100_000.0,
                },
            }),
            iced::Event::Window(iced::window::Event::RedrawRequested(
                iced::time::Instant::now(),
            )),
        ]);
        let messages: Vec<Message> = ui.into_messages().collect();
        send(h, messages);
    };
    scroll_down(&mut h);
    wait_until(&mut h, "the second page", |g| shown(g) == 100);
    scroll_down(&mut h);
    wait_until(&mut h, "the third page", |g| shown(g) == 150);
    scroll_down(&mut h);
    for _ in 0..10 {
        std::thread::sleep(Duration::from_millis(20));
        let _ = h.update(Message::Tick);
    }
    assert_eq!(
        *pages.lock().unwrap(),
        [1, 2, 3],
        "each once, none past the last"
    );
    assert!(!shows(&h, "Loading more…"));
}

/// Discover (AniList's lists), the library's calendar (your lists' anime
/// airing this week; everything when asked), and on a series page MyAnimeList's
/// episode scores and each episode's discussion on both sites. AniList
/// and MyAnimeList are mocks.
#[test]
#[ignore = "renders screenshots"]
fn discovers_schedules_and_discusses() {
    let _net = crate::mock_http::mocked();
    use crate::discuss::tests::{episode_row, topic_page};
    use crate::mock_http::{Resp, mock, reply};
    use crate::tracking::{Entry, Status};
    use serde_json::{Value, json};
    use std::collections::HashMap;
    use std::sync::Mutex;

    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            *crate::seadex::ANILIST_BASE.lock().unwrap() = None;
            *crate::seadex::SEADEX_BASE.lock().unwrap() = None;
            *crate::seadex::KITSU_BASE.lock().unwrap() = None;
            *crate::discuss::MAL_BASE.lock().unwrap() = None;
            *crate::ytdlp::BASE.lock().unwrap() = None;
        }
    }
    let rt = tokio::runtime::Runtime::new().unwrap();
    let (base, out) = dir("discover-screens");
    let base = base.path();
    let asked: Arc<Mutex<Vec<Value>>> = Arc::default();
    let log = asked.clone();
    let show = |id: u64, title: &str| {
        json!({"id": id, "idMal": id + 100, "title": {"english": title}, "format": "TV",
            "episodes": 12, "averageScore": 80 + id, "genres": ["Drama", "Fantasy"],
            "season": "FALL", "seasonYear": 2026})
    };
    let server = rt.block_on(mock(move |req| {
        let path = req.target.split('?').next().unwrap().to_owned();
        if path.starts_with("/kitsu") {
            return reply(200, json!({"data": [], "included": []}));
        }
        if path.starts_with("/seadex") {
            return reply(200, json!({"items": []}));
        }
        // yt-dlp's releases, out of reach.
        if path.starts_with("/yt-dlp") {
            return Resp::binary(503, Vec::new());
        }
        // MyAnimeList's pages.
        if path == "/anime/101/_/video" {
            let page = crate::discuss::tests::videos_page(&[
                ("aaaaaaaaa07", "PV 2"),
                ("aaaaaaaaa08", "Teaser"),
            ]);
            return Resp::html(200, &page);
        }
        if path == "/anime/101/_/episode" {
            let rows = episode_row(1, "4.28", 9001, 791, "")
                + &episode_row(2, "3.90", 9002, 12, r#"<span>Filler</span>"#);
            return Resp::html(200, &format!("<table>{rows}</table>"));
        }
        if path == "/forum/" {
            let offset = req.query().get("show").cloned().unwrap_or_default();
            assert_eq!(req.query()["topicid"], "9001");
            return Resp::html(
                200,
                &topic_page(
                    "Show One Episode 1 Discussion",
                    &[(1, "malfan", "What an <b>opening</b>!"), (2, "other", "Agreed")],
                    if offset == "0" { 50 } else { 0 },
                ),
            );
        }
        let body: Value = serde_json::from_slice(&req.body).unwrap();
        let (q, v) = (body["query"].as_str().unwrap().to_owned(), body["variables"].clone());
        log.lock().unwrap().push(v.clone());
        if q.contains("airingSchedules") {
            // On your list (watching), dropped, and not on it: Monday 20:00.
            let at = v["from"].as_i64().unwrap() + 1 + 20 * 3600;
            return reply(
                200,
                json!({"data": {"Page": {"pageInfo": {"hasNextPage": false}, "airingSchedules": [
                    {"airingAt": at, "episode": 3, "media": show(1, "Show One")},
                    {"airingAt": at + 60, "episode": 7, "media": show(2, "Dropped Show")},
                    {"airingAt": at + 120, "episode": 1, "media": show(3, "Someone Else's")}]}}}),
            );
        }
        if q.contains("MediaTagCollection") {
            return reply(
                200,
                json!({"data": {"MediaTagCollection": [
                    {"name": "Time Skip", "category": "Theme", "isAdult": false},
                    {"name": "Twins", "category": "Cast", "isAdult": false},
                    {"name": "Timid Tag", "category": "Cast", "isAdult": true}]}}),
            );
        }
        if q.contains("media(search: $search") {
            assert_eq!(v["search"], "Found");
            let (hits, more) = if v["page"] == 2 {
                (vec![show(11, "Found Two"), show(12, "Found Three")], false)
            } else {
                (vec![show(10, "Found One"), show(11, "Found Two")], true)
            };
            return reply(
                200,
                json!({"data": {"Page": {"pageInfo": {"hasNextPage": more}, "media": hits}}}),
            );
        }
        if q.contains("media(type: $type") && v["type"] == "ANIME" {
            // A second page, the last (with one the first had: once only).
            if v["page"] == 2 {
                return reply(
                    200,
                    json!({"data": {"Page": {"pageInfo": {"hasNextPage": false},
                        "media": [show(3, "Someone Else's"), show(4, "Page Two Show")]}}}),
                );
            }
            return reply(
                200,
                json!({"data": {"Page": {"pageInfo": {"hasNextPage": true},
                    "media": [show(1, "Show One"), show(3, "Someone Else's")]}}}),
            );
        }
        if q.contains("threads(") {
            return reply(
                200,
                json!({"data": {"Page": {"pageInfo": {"hasNextPage": false}, "threads": [
                    {"id": 600, "title": "[Spoilers] Show One - Episode 2 Discussion"},
                    {"id": 500, "title": "[Spoilers] Show One - Episode 1 Discussion"}]}}}),
            );
        }
        if q.contains("Thread(id") {
            assert_eq!(v["id"], 500);
            let page = v["page"].as_u64().unwrap();
            let comments = if page == 1 {
                json!([{"id": 11, "comment": "Great ~!the twist!~ though", "likeCount": 4,
                    "createdAt": 1_700_000_000, "user": {"name": "fan"},
                    "childComments": [{"id": 12, "comment": "Agreed!", "likeCount": 1,
                        "createdAt": 1_700_000_100, "user": {"name": "pal"}, "childComments": null}]}])
            } else {
                json!([{"id": 13, "comment": "Late to this.", "likeCount": 0,
                    "createdAt": 1_700_100_000, "user": {"name": "late"}, "childComments": null}])
            };
            return reply(
                200,
                json!({"data": {"Thread": {"id": 500, "title": "[Spoilers] Show One - Episode 1 Discussion",
                    "body": "Discuss!", "replyCount": 3, "siteUrl": "https://anilist.co/forum/thread/500",
                    "createdAt": 1_699_999_000, "likeCount": 2, "user": {"name": "op"}},
                    "Page": {"pageInfo": {"hasNextPage": page == 1}, "threadComments": comments}}}),
            );
        }
        if q.contains("SaveThreadComment") {
            assert_eq!(req.headers["authorization"], "Bearer tok", "your AniList sign-in");
            return reply(200, json!({"data": {"SaveThreadComment": {"id": 999}}}));
        }
        if q.contains("Media(id") {
            // Each recommends the next (by AniList's users).
            let next = v["id"].as_u64().unwrap_or(0) + 10;
            return reply(
                200,
                json!({"data": {"Media": {"idMal": 101, "status": "RELEASING", "format": "TV",
                    "episodes": 2, "genres": [], "studios": {"nodes": []}, "startDate": {},
                    "endDate": {}, "description": "Two strangers swap lamps on a rainy street.",
                    "trailer": {"id": "aaaaaaaaa03", "site": "youtube", "thumbnail": null},
                    "recommendations": {"nodes": [
                        {"rating": 9, "mediaRecommendation": show(next, &format!("Recommended {next}"))}]}}}}),
            );
        }
        panic!("unexpected query {q}")
    }));
    *crate::ytdlp::BASE.lock().unwrap() = Some(format!("{server}/yt-dlp"));
    *crate::seadex::ANILIST_BASE.lock().unwrap() = Some(server.clone());
    *crate::seadex::SEADEX_BASE.lock().unwrap() = Some(format!("{server}/seadex"));
    *crate::seadex::KITSU_BASE.lock().unwrap() = Some(format!("{server}/kitsu"));
    *crate::discuss::MAL_BASE.lock().unwrap() = Some(server.clone());
    let server_for_session = server.clone();
    let _reset = Reset;

    let mut h = app_harness(base);
    let entry = |status| Entry {
        status,
        score: 0.0,
        progress: 0,
        ..Default::default()
    };
    h.app.tracking.pretend_lists(HashMap::from([
        (1, entry(Status::Watching)),
        (2, entry(Status::Dropped)),
    ]));

    // Discover: AniList's trending list; next season's, of a genre.
    click(&mut h, "Discover");
    wait_for(&mut h, "Someone Else's");
    assert!(shows(&h, "Watching"), "your list's status on the card");
    save(&h, &out, "1-discover");
    // Its next page, by itself: its end is on screen (a frame drawn with
    // it there asks), with nothing to click.
    assert!(shows(&h, "Loading more…"));
    redraw(&mut h);
    wait_for(&mut h, "Page Two Show");
    let shelf = |g: &Gui| match g.app.discover.cache.get(&g.app.discover.filter) {
        Some((crate::app::discover_ui::Loaded::Ready(p), _)) => {
            (p.items.iter().map(|m| m.id).collect::<Vec<_>>(), p.next)
        }
        _ => (Vec::new(), None),
    };
    assert_eq!(shelf(&h), (vec![1, 3, 4], None), "each once, and no more");
    assert!(!shows(&h, "Loading more…"), "the shelf's end");
    // No ready-made shelves any more: a sort and a season, as their menus
    // set them.
    assert!(!shows(&h, "Trending now") && !shows(&h, "Top rated"));
    send(
        &mut h,
        [edit(|g| {
            g.app.discover.set_sort(crate::browse::Sort::Popularity);
            g.app.discover.filter.season = Some(crate::browse::Season::Winter);
        })],
    );
    wait(&mut h, "winter's list", |g| {
        g.app.discover.filter.season == Some(crate::browse::Season::Winter)
            && g.app.discover.cache.len() == 2
            && matches!(
                g.app.discover.cache.get(&g.app.discover.filter),
                Some((crate::app::discover_ui::Loaded::Ready(_), _))
            )
    });
    assert!(
        asked
            .lock()
            .unwrap()
            .iter()
            .any(|v| v["sort"] == json!(["POPULARITY_DESC"]) && v["season"] == "WINTER"),
        "a season asked for"
    );
    // Scores: at least 70, at most 80 (AniList's "lesser" doesn't take in
    // the score itself); only at most 80 leaves out those without one.
    for (min, max, asked_for) in [
        (Some(70), Some(80), (json!(70), json!(81))),
        (Some(70), None, (json!(70), Value::Null)),
        (None, Some(80), (json!(1), json!(81))),
    ] {
        send(
            &mut h,
            [edit(move |g| {
                g.app.discover.filter.scores = crate::browse::Scores { min, max };
            })],
        );
        wait(&mut h, "the scores' list", |g| {
            matches!(
                g.app.discover.cache.get(&g.app.discover.filter),
                Some((crate::app::discover_ui::Loaded::Ready(_), _))
            )
        });
        let v = asked.lock().unwrap().last().cloned().unwrap();
        assert_eq!((v["scoreMin"].clone(), v["scoreBelow"].clone()), asked_for);
    }
    click(&mut h, "Clear choices");
    assert!(!h.app.discover.filter.scores.narrowed());
    // A tag found by typing, a genre not wanted, a list's status: what
    // AniList is asked for (your Watching list: Show One, id 1).
    type_into(&mut h, "discover-tags", "ti", false);
    wait_for(&mut h, "Time Skip");
    assert!(!shows(&h, "Timid Tag"), "no adult tags without 18+ anime");
    click(&mut h, "Time Skip");
    click(&mut h, "Drama");
    click(&mut h, "+ Drama");
    click(&mut h, "Watching");
    wait(&mut h, "the narrowed list", |g| {
        matches!(
            g.app.discover.cache.get(&g.app.discover.filter),
            Some((crate::app::discover_ui::Loaded::Ready(_), _))
        )
    });
    assert!(shows(&h, "+ Time Skip") && shows(&h, "− Drama") && shows(&h, "+ Watching"));
    let narrowed = asked
        .lock()
        .unwrap()
        .iter()
        .rev()
        .find(|v| v.get("tagIn").is_some())
        .cloned()
        .expect("asked with the tag");
    assert_eq!(narrowed["tagIn"], json!(["Time Skip"]));
    assert_eq!(narrowed["genreNotIn"], json!(["Drama"]));
    assert_eq!(narrowed["idIn"], json!([1]), "your Watching list's");
    save(&h, &out, "1c-discover-narrowed");
    click(&mut h, "Clear choices");
    assert!(!h.app.discover.narrowed());
    // An anime from it: its page, and Back to Discover.
    click(&mut h, "Someone Else's");
    wait_until(
        &mut h,
        "its page",
        |g| matches!(&g.app.page, Page::Anime(ap) if ap.anime.anilist_id == 3 && !ap.entry_loading),
    );
    // Its trailers: AniList's, then MyAnimeList's, one at a time, ‹ and ›
    // to the others (round from the last to the first).
    wait_for(&mut h, "1 of 3");
    assert!(shows(&h, "Trailer"), "AniList's first");
    click(&mut h, "›");
    assert!(shows(&h, "PV 2") && shows(&h, "2 of 3"));
    click(&mut h, "›");
    click(&mut h, "›");
    assert!(shows(&h, "Trailer") && shows(&h, "1 of 3"));
    click(&mut h, "‹");
    assert!(shows(&h, "Teaser") && shows(&h, "3 of 3"));
    click(&mut h, "›");
    // The one shown plays: in the app's player, got by yt-dlp (it comes
    // with the app; this build hasn't it, and gets it unasked). Here
    // yt-dlp can't be got: YouTube's own player's page for it instead,
    // served here (with no window for it, none beside the tests, YouTube's
    // page instead).
    wait_for(&mut h, "Trailer");
    save(&h, &out, "1d-anime-trailer");
    click(&mut h, "Trailer");
    wait_until(&mut h, "yt-dlp tried, and YouTube's player instead", |g| {
        g.app.status.as_ref().map(|s| s.text.as_str()) == Some("Opening the trailer…")
    });
    assert!(h.app.trailer_fetching(3).is_none());
    // (The GUI's own task, run here.)
    let served = h
        ._rt_handle()
        .block_on(
            h.app
                .youtube_player_task("aaaaaaaaa03", "Someone Else's – Trailer"),
        )
        .expect("its player's page");
    assert!(served.starts_with("http://127.0.0.1:"), "{served}");
    send(
        &mut h,
        [Message::Trailer {
            title: "Someone Else's – Trailer".into(),
            page: "https://www.youtube.com/watch?v=aaaaaaaaa03".into(),
            result: Ok(served),
            why: Some("couldn't get yt-dlp: couldn't reach yt-dlp's releases".into()),
        }],
    );
    assert_eq!(
        h.app.status.as_ref().map(|s| s.text.as_str()),
        Some(
            "Couldn't load the trailer (couldn't get yt-dlp: couldn't reach yt-dlp's releases), \
             so it is open on YouTube instead"
        )
    );
    save(&h, &out, "1e-trailer-on-youtube");
    assert!(
        h.web_player.is_none() && h.app.library.find(3).is_none(),
        "nothing kept"
    );
    // Its recommendations: one opened, and Back to the page it was on, then
    // where that came from.
    wait_for(&mut h, "Recommended 13");
    click(&mut h, "Recommended 13");
    wait_until(
        &mut h,
        "the recommended page",
        |g| matches!(&g.app.page, Page::Anime(ap) if ap.anime.anilist_id == 13),
    );
    wait_for(&mut h, "Recommended 23");
    click(&mut h, "Recommended 23");
    wait_until(
        &mut h,
        "its recommended page",
        |g| matches!(&g.app.page, Page::Anime(ap) if ap.anime.anilist_id == 23),
    );
    click(&mut h, "←");
    assert!(matches!(&h.app.page, Page::Anime(ap) if ap.anime.anilist_id == 13));
    click(&mut h, "←");
    assert!(matches!(&h.app.page, Page::Anime(ap) if ap.anime.anilist_id == 3));
    click(&mut h, "←");
    assert!(
        matches!(h.app.page, Page::Discover),
        "back where the first came from"
    );
    click(&mut h, "Someone Else's");
    click(&mut h, "Discover");
    assert!(matches!(h.app.page, Page::Discover));
    click(&mut h, "Someone Else's");
    click(&mut h, "←");
    assert!(
        matches!(h.app.page, Page::Discover),
        "Back goes to Discover"
    );

    // Search results go on the same way.
    click(&mut h, "Search");
    type_into(&mut h, "search", "Found", true);
    wait_for(&mut h, "Found Two");
    redraw(&mut h);
    wait_for(&mut h, "Found Three");
    let ids: Vec<u64> = h.app.results.iter().map(|a| a.anilist_id).collect();
    assert_eq!(ids, [10, 11, 12], "each once, in order");
    assert_eq!(h.app.results_next, None);
    assert!(!shows(&h, "Loading more…"));
    save(&h, &out, "1b-search-more");

    // The calendar, the library's: your list's anime only (not the
    // dropped one)...
    click(&mut h, "Library");
    click(&mut h, "Calendar");
    wait_for(&mut h, "Show One");
    assert!(!shows(&h, "Dropped Show") && !shows(&h, "Someone Else's"));
    save(&h, &out, "2-calendar");
    // ...or everything.
    click(&mut h, "Show full schedule");
    assert!(shows(&h, "Dropped Show") && shows(&h, "Someone Else's"));
    save(&h, &out, "3-calendar-full");
    click(&mut h, "Next week →");
    wait(&mut h, "next week", |g| g.app.calendar.weeks.len() == 2);
    click(&mut h, "← Previous week");

    // Its page, from the calendar: MyAnimeList's episode scores.
    click(&mut h, "Show One");
    wait_for(&mut h, "★ 4.28");
    assert!(shows(&h, "★ 3.90") && shows(&h, "Filler"));
    save(&h, &out, "4-series-scores");

    // Episode 1's discussion: AniList's thread, spoilers hidden...
    click_nth(&mut h, "Discuss", 0);
    wait_for(&mut h, "[Spoilers] Show One - Episode 1 Discussion");
    assert!(shows(&h, "Great") && shows(&h, "though") && !shows(&h, "the twist"));
    assert!(shows(&h, "Agreed!"), "replies under their comment");
    save(&h, &out, "5-discussion-anilist");
    click(&mut h, "Show spoiler");
    assert!(shows(&h, "the twist"));
    click(&mut h, "Load more");
    wait_for(&mut h, "Late to this.");
    // Commenting on AniList, signed in: a reply to a post.
    h.app.tracking.anilist = Some(Arc::new(crate::tracking::anilist::Session::new(
        h.app.http.clone(),
        server_for_session.clone(),
        "tok".into(),
        1,
    )));
    click_nth(&mut h, "Reply", 0);
    assert!(shows(&h, "Replying to fan"));
    type_into(&mut h, "discussion-draft", "Same here!", false);
    save(&h, &out, "5b-reply");
    click(&mut h, "Post");
    wait_until(&mut h, "posted", |g| {
        g.app
            .status
            .as_ref()
            .is_some_and(|s| s.text == "Posted to AniList")
    });
    assert!(
        asked
            .lock()
            .unwrap()
            .contains(&json!({"thread": 500, "parent": 11, "comment": "Same here!"}))
    );
    wait_for(&mut h, "Great");
    assert!(!shows(&h, "Replying to fan"), "done with");
    // ...and MyAnimeList's topic.
    click_with(&mut h, "MyAnimeList tab", || {
        containing("MyAnimeList · 791".into())
    });
    wait_for(&mut h, "Show One Episode 1 Discussion");
    assert!(shows(&h, "malfan") && shows(&h, "What an opening!"));
    save(&h, &out, "6-discussion-mal");
    click(&mut h, "Load more");
    wait(&mut h, "page two", |g| {
        g.app.discussion.as_ref().is_some_and(|d| {
            matches!(d.threads.get(&crate::discuss::Site::Mal),
                Some(crate::app::discover_ui::Loaded::Ready(Some(t))) if t.posts.len() == 4)
        })
    });
    click(&mut h, "Close");
    assert!(h.app.discussion.is_none());
}

/// Against the live sites, with covers: Discover, the full calendar, a
/// series page with MyAnimeList's episode ratings, and an episode's
/// discussion on both sites. For looking at.
#[test]
#[ignore = "network; renders screenshots"]
fn discover_and_discuss_live() {
    let _net = crate::mock_http::real();
    let (base, out) = dir("discover-live");
    let mut h = app_harness(base.path());
    set_size(1440.0, 900.0);
    click(&mut h, "Discover");
    wait(&mut h, "the list", |g| {
        matches!(
            g.app.discover.cache.get(&g.app.discover.filter),
            Some((crate::app::discover_ui::Loaded::Ready(_), _))
        )
    });
    fetch_images(&mut h);
    save(&h, &out, "1-discover");
    click(&mut h, "Library");
    click(&mut h, "Calendar");
    click(&mut h, "Show full schedule");
    wait(&mut h, "the schedule", |g| {
        matches!(
            g.app.calendar.weeks.get(&g.app.calendar.week),
            Some((crate::app::discover_ui::Loaded::Ready(_), _))
        )
    });
    fetch_images(&mut h);
    save(&h, &out, "2-calendar");
    // Frieren (finished; 28 episodes, each discussed on both sites).
    let frieren = crate::browse::Media {
        id: FRIEREN,
        english: Some("Frieren: Beyond Journey’s End".into()),
        romaji: Some("Sousou no Frieren".into()),
        episodes: Some(28),
        ..Default::default()
    };
    send(
        &mut h,
        [act(Action::OpenMedia(Box::new(frieren), Origin::Discover))],
    );
    wait(&mut h, "episode ratings", |g| {
        g.app.episode_scores.episode(FRIEREN, 1).is_some()
    });
    set_size(1440.0, 1800.0);
    fetch_images(&mut h);
    save(&h, &out, "3-series");
    set_size(1440.0, 900.0);
    send(
        &mut h,
        [act(Action::OpenDiscussion {
            id: FRIEREN,
            episode: 28,
        })],
    );
    wait(&mut h, "both threads", |g| {
        g.app.discussion.as_ref().is_some_and(|d| {
            d.threads
                .values()
                .all(|t| !matches!(t, crate::app::discover_ui::Loaded::Loading))
        })
    });
    fetch_images(&mut h);
    snapshot_after(&h, &out.join("4-discussion-anilist"), 40);
    click_with(&mut h, "MyAnimeList tab", || {
        containing("MyAnimeList ·".into())
    });
    fetch_images(&mut h);
    snapshot_after(&h, &out.join("5-discussion-mal"), 40);
}

/// Updating from GitHub (a mock with a newer release): the sidebar says
/// so; Settings downloads it, refuses a copy whose SHA-256 isn't GitHub's,
/// and unpacks a good one, ready to restart into. (Restarting would replace
/// the test itself: `update::tests` puts a program in place instead.)
#[test]
#[ignore = "renders screenshots"]
#[cfg(target_os = "linux")]
fn updates_from_github() {
    use crate::mock_http::{Resp, mock, reply};
    use std::sync::atomic::AtomicBool;
    let (base, out) = dir("update-screens");
    let base = base.path();

    // The release's tarball, as scripts/linux/build.sh makes it.
    let tarball = {
        let gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        let mut tar = tar::Builder::new(gz);
        let mut header = tar::Header::new_gnu();
        header.set_size(11);
        header.set_mode(0o755);
        header.set_cksum();
        tar.append_data(&mut header, "Ichioshi/ichioshi", &b"new program"[..])
            .unwrap();
        tar.into_inner().unwrap().finish().unwrap()
    };
    let probe = base.join("probe");
    std::fs::write(&probe, &tarball).unwrap();
    let sha = crate::update::sha256(&probe).unwrap();
    let size = tarball.len() as u64;
    let damaged = Arc::new(AtomicBool::new(false));

    let rt = tokio::runtime::Runtime::new().unwrap();
    let api = rt.block_on({
        let damaged = damaged.clone();
        let api = Arc::new(std::sync::OnceLock::<String>::new());
        let me = api.clone();
        async move {
            let url = mock(move |req| {
                let base = me.get().cloned().unwrap_or_default();
                match req.target.as_str() {
                    "/repos/ozerune1/ichioshi/releases/latest" => reply(
                        200,
                        serde_json::json!({
                            "tag_name": "v99.0.0",
                            "name": "Ichioshi 99.0.0",
                            "body": "## What's new\n\n- Everything, faster",
                            "html_url": "https://github.com/ozerune1/ichioshi/releases/tag/v99.0.0",
                            "assets": [{
                                "name": "Ichioshi-linux-x86_64.tar.gz",
                                "size": size,
                                "browser_download_url": format!("{base}/download"),
                                "digest": format!("sha256:{sha}"),
                            }],
                        }),
                    ),
                    "/download" if damaged.load(Ordering::Relaxed) => {
                        let mut bad = tarball.clone();
                        let last = bad.len() - 1;
                        bad[last] ^= 0xff;
                        Resp::binary(200, bad)
                    }
                    "/download" => Resp::binary(200, tarball.clone()),
                    _ => Resp::html(404, "no"),
                }
            })
            .await;
            api.set(url.clone()).unwrap();
            url
        }
    });

    let mut h = app_harness(base);
    // (Settings is long; the updates are near its end.)
    set_size(1440.0, 7000.0);
    h.app.update_api = api;
    click(&mut h, "Settings");
    assert!(shows_containing(&h, "This is Ichioshi "));
    click(&mut h, "Check for updates");
    wait_for(&mut h, "Ichioshi 99.0.0");
    assert!(shows(&h, "⬆  Update to 99.0.0"), "the sidebar says so");
    assert!(shows_containing(&h, "Everything, faster"));
    save(&h, &out, "update-1-available");

    // A download that isn't what GitHub says: refused, and thrown away.
    damaged.store(true, Ordering::Relaxed);
    let download = format!("Download and install ({})", crate::app::fmt_bytes(size));
    click(&mut h, &download);
    wait(&mut h, "the damaged download refused", |g| {
        shows_containing(g, "SHA-256 checksum")
    });
    let dir = base.join("state/update/99.0.0");
    assert!(!dir.join("Ichioshi-linux-x86_64.tar.gz").exists());

    // Again, whole: unpacked, ready to restart into.
    damaged.store(false, Ordering::Relaxed);
    click(&mut h, "Try again");
    wait_for(&mut h, "Restart to update");
    save(&h, &out, "update-2-ready");
    assert_eq!(
        std::fs::read(dir.join("unpacked/ichioshi")).unwrap(),
        b"new program"
    );
    drop(rt);
}

/// A build with its own AniList client: signing in is one button, with the
/// build's client; your own client is a click away, and back.
#[test]
#[ignore = "renders screenshots"]
fn signs_in_with_the_built_in_client() {
    use crate::tracking::{Endpoints, Service};
    let (base, out) = dir("built-in-client");
    let base = base.path();
    let mut h = app_harness(base);
    // Nothing reaches AniList: the sign-in page is only made, not opened.
    h.app.tracking.endpoints = Endpoints {
        anilist_auth: "http://127.0.0.1:9/anilist/authorize".into(),
        anilist_token: "http://127.0.0.1:9/anilist/token".into(),
        anilist_api: "http://127.0.0.1:9/graphql".into(),
        mal_auth: "http://127.0.0.1:9/mal/authorize".into(),
        mal_token: "http://127.0.0.1:9/mal/token".into(),
        mal_api: "http://127.0.0.1:9/mal/api".into(),
        port: 0,
    };
    h.app.tracking.built_in.insert(
        Service::AniList,
        ("built-in-id".into(), "built-in-secret".into()),
    );
    click(&mut h, "Settings");
    // AniList: one button. MyAnimeList (none built in): the steps.
    assert_eq!(count(&h, "Use a custom API client"), 1);
    assert!(shows(&h, "Sign in with AniList"));
    assert!(shows(&h, "Sign in with MyAnimeList"));
    assert!(shows(&h, "3. Enter the client ID"), "MyAnimeList's steps");
    save(&h, &out, "built-in-1-settings");

    click(&mut h, "Sign in with AniList");
    wait_until(&mut h, "the sign-in page", |g| {
        g.app
            .tracking
            .signing_in
            .as_ref()
            .is_some_and(|j| j.url.is_some())
    });
    let url = h
        .app
        .tracking
        .signing_in
        .as_ref()
        .unwrap()
        .url
        .clone()
        .unwrap();
    assert!(url.contains("client_id=built-in-id"), "{url}");
    click(&mut h, "Cancel");

    // Your own client instead, then back to the build's.
    click(&mut h, "Use a custom API client");
    assert_eq!(count(&h, "3. Enter the client ID"), 2);
    assert!(shows(&h, "Use Ichioshi's client instead"));
    save(&h, &out, "built-in-2-own-client");
    click(&mut h, "Use Ichioshi's client instead");
    assert_eq!(count(&h, "Use a custom API client"), 1);
}

/// Removing a series from the library takes what it has here with it: its
/// downloads stopped (a stream download from an 18+ site, here), its folder
/// deleted, after asking; one with nothing here just goes.
#[test]
fn removing_a_series_deletes_its_files_and_downloads() {
    const TIDE: u64 = 990_001;
    let base = tempfile::tempdir().unwrap();
    let base = base.path();
    let mut h = app_harness(base);
    let root = h.app.library_dir();
    for (id, name) in [(TIDE, "Night Tide"), (TIDE + 1, "Empty Shore")] {
        let new = crate::library::NewSeries {
            anilist_id: id,
            english: Some(name.into()),
            adult: id == TIDE,
            ..Default::default()
        };
        h.app.library.add(&new, &root);
    }
    let folder = h.app.library.find(TIDE).unwrap().folder.clone();
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("Night Tide - 01.mp4"), b"episode").unwrap();
    // A download that won't finish (nothing answers there).
    h.app.streams.add(
        crate::streams::StreamEpisode {
            site: crate::streams::StreamSite::Hstream,
            episode: 2,
            url: "http://127.0.0.1:9/episode-2".into(),
            title: "Night Tide 2".into(),
        },
        "Night Tide",
        folder.clone(),
    );
    assert_eq!(h.app.streams.views().len(), 1);

    send(&mut h, [act(Action::AskRemoveSeries(TIDE))]);
    assert!(shows(&h, "Remove Night Tide?"));
    assert!(shows_containing(&h, "stops its download"));
    assert!(shows_containing(&h, &folder.display().to_string()));
    click(&mut h, "Remove and delete");
    assert!(h.app.library.find(TIDE).is_none());
    assert!(!folder.exists(), "its folder deleted");
    assert!(h.app.streams.views().is_empty(), "its download stopped");
    assert_eq!(
        h.app.status.as_ref().map(|s| s.text.as_str()),
        Some(
            "Removed Night Tide from your library and deleted its files, and stopped its download"
        )
    );

    // Nothing of it here: no question.
    send(&mut h, [act(Action::AskRemoveSeries(TIDE + 1))]);
    assert!(h.app.confirm_delete.is_none());
    assert!(h.app.library.find(TIDE + 1).is_none());
}

/// 18+ anime: off until turned on in Settings; then kept on this computer
/// even when the library is on your servers (never sent to Sonarr), and
/// along when switching libraries.
#[test]
fn adult_anime_stay_on_this_computer() {
    const OVERFLOW: u64 = 113417;
    let base = tempfile::tempdir().unwrap();
    let base = base.path();
    let mut h = app_harness(base);
    assert!(!h.app.adult_on(), "off at first");
    click(&mut h, "Settings");
    click(&mut h, "Show 18+");
    assert!(h.app.adult_on());

    let overflow = crate::library::NewSeries {
        anilist_id: OVERFLOW,
        english: Some("Overflow".into()),
        adult: true,
        ..Default::default()
    };
    h.app.library.add(&overflow, &base.join("downloads"));
    click(&mut h, "Jellyfin, Sonarr and Radarr");
    assert!(h.app.servers_mode());
    let s = h
        .app
        .library
        .find(OVERFLOW)
        .expect("it goes along to the servers' library");
    assert!(s.adult && s.remote.is_none());
    assert!(!h.app.on_servers(OVERFLOW), "kept here");
    // Off your AniList and MyAnimeList lists, unless that's the setting.
    assert!(!h.app.may_list(OVERFLOW));
    assert!(h.app.may_list(FRIEREN));
    click(
        &mut h,
        "Put 18+ titles on your AniList and MyAnimeList lists",
    );
    assert!(h.app.may_list(OVERFLOW));
    click(
        &mut h,
        "Put 18+ titles on your AniList and MyAnimeList lists",
    );
    assert!(!h.app.may_list(OVERFLOW));
    assert!(h.app.on_servers(FRIEREN), "anything else is the servers'");
    // Reading the servers again doesn't drop it.
    let merged =
        crate::servers::build::merge(&h.app.library.series, Vec::new(), true, &Default::default());
    assert!(merged.iter().any(|s| s.anilist_id == OVERFLOW));

    // Its page adds and downloads here, not through Sonarr.
    h.app.page = anime_page(OVERFLOW, 8, None);
    if let Page::Anime(ap) = &mut h.app.page {
        ap.anime.adult = true;
    }
    assert!(!h.app.page_on_servers());
    let _ = h.update(Message::Tick);
    assert!(!shows_containing(&h, "Add to Sonarr"));
    // Others still go to Sonarr.
    h.app.page = anime_page(FRIEREN, 28, None);
    assert!(h.app.page_on_servers());

    // Back on this computer: still there.
    click(&mut h, "Settings");
    click(&mut h, "On this computer");
    assert!(!h.app.servers_mode());
    assert!(h.app.library.find(OVERFLOW).is_some_and(|s| s.adult));
}

/// Torrents off (Settings): an anime SeaDex has a torrent for is searched
/// for direct downloads instead (Nyaa never asked), and an episode comes
/// from ReAnime: the release's own file, into the series' folder.
#[test]
fn torrents_off_takes_direct_downloads() {
    let _net = crate::mock_http::mocked();
    use crate::mock_http::{Resp, mock, reply};
    use serde_json::json;
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            *crate::reanime::BASE.lock().unwrap() = None;
        }
    }
    const ROAD: u64 = 990_501;
    let base = tempfile::tempdir().unwrap();
    let base = base.path();
    let mut h = app_harness(base);
    let server = h._rt_handle().block_on(mock(|req| {
        if let Some(r) = details_reply(req) {
            return r;
        }
        let path = req.target.split('?').next().unwrap();
        match (req.method.as_str(), path) {
            ("GET", "/ra/api/v1/downloads") => reply(
                200,
                json!({"success": true, "page": 1, "total_pages": 1, "downloads": [
                    {"download_id": "e1", "anilist_id": ROAD, "episode_number": 1,
                     "status": "COMPLETED", "size": 15u64,
                     "title": "Show.S01E01.1080p.CR.WEB-DL.AAC2.0.H.264-VARYG.mkv"},
                ]}),
            ),
            ("POST", "/ra/api/v1/downloads/e1/prepare") => reply(200, json!({"status": "READY"})),
            ("GET", "/ra/api/v1/downloads/e1/link") => reply(
                200,
                json!({"download_url": format!("{}/file/e1",
                    crate::reanime::BASE.lock().unwrap().clone().unwrap())}),
            ),
            (_, "/ra/file/e1") => Resp::binary(200, b"episode one mkv".to_vec()),
            other => panic!("unexpected {other:?} (no torrents wanted)"),
        }
    }));
    *crate::reanime::BASE.lock().unwrap() = Some(format!("{server}/ra"));
    let _reset = Reset;
    let _details = DetailsMocked::at(&server);
    // Nyaa's searches go nowhere: they mustn't be made.
    let _nyaa = NyaaAt::new("http://127.0.0.1:9");

    // The setting, on the Settings page.
    h.app.page = Page::Settings;
    assert!(shows(&h, "Use torrents"));
    click(&mut h, "Use torrents");
    assert!(!h.app.settings.torrents, "off");

    // SeaDex's pick is a torrent: not taken.
    let Page::Anime(mut ap) = anime_page(
        ROAD,
        3,
        Some(crate::seadex::Release {
            group: "Group".into(),
            is_best: true,
            dual_audio: false,
            tracker: "Nyaa".into(),
            url: "https://nyaa.si/view/777".into(),
            info_hash: "0".repeat(40),
            tags: vec![],
            files: vec![],
        }),
    ) else {
        unreachable!()
    };
    ap.anime.anilist_id = ROAD;
    h.app.results = vec![ap.anime.clone()];
    send(&mut h, [act(Action::OpenAnime(0))]);
    wait_until(&mut h, "direct downloads", |g| {
        matches!(&g.app.page, Page::Anime(AnimePage { nyaa: Some(s), chosen: None, .. })
            if s.searched && !s.loading)
    });
    assert!(shows_containing(&h, "Downloads come from VARYG"));
    click(&mut h, "Change");
    assert!(shows_containing(&h, "Torrents are off"));
    assert!(
        shows(&h, "Direct"),
        "ReAnime's release, as a direct download"
    );
    assert!(!shows(&h, "Search Nyaa"));
    assert!(
        !shows(&h, "Choose files…"),
        "a direct download has no files to pick"
    );
    assert!(
        !shows_containing(&h, "Showing season"),
        "its words don't choose"
    );
    click(&mut h, "Done");
    let Page::Anime(AnimePage { nyaa: Some(s), .. }) = &h.app.page else {
        unreachable!()
    };
    assert_eq!(s.releases.len(), 1);
    assert_eq!(s.releases[0].group, "VARYG");

    click_nth(&mut h, "↓ Download", 0);
    let folder = h
        .app
        .library
        .find(ROAD)
        .expect("in the library")
        .folder
        .clone();
    let file = folder.join("Show - 01.mkv");
    let deadline = Instant::now() + Duration::from_secs(30);
    while !file.exists() {
        assert!(Instant::now() < deadline, "episode 1 never came");
        let _ = h.update(Message::Tick);
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(std::fs::read(&file).unwrap(), b"episode one mkv");
}

/// AniList saving a list entry: what was sent, as it's kept.
fn saved_entry(req: &crate::mock_http::Req) -> crate::mock_http::Resp {
    let body: serde_json::Value = serde_json::from_slice(&req.body).unwrap_or_default();
    let v = &body["variables"];
    crate::mock_http::reply(
        200,
        serde_json::json!({"data": {"SaveMediaListEntry": {"mediaId": v["media"],
            "status": v["status"], "progress": v["progress"],
            "progressVolumes": v["volumes"], "score": 0}}}),
    )
}

/// Episodes marked watched or not by hand: over what your list says (and
/// what was watched here); marking one watched takes the lists' progress up
/// to it, never down.
#[test]
fn episodes_marked_watched_by_hand() {
    let _net = crate::mock_http::mocked();
    use crate::mock_http::mock;
    use crate::tracking::{Entry, Status};
    const TIDE: u64 = 990_601;
    let (base, out) = dir("marks-episodes");
    let mut h = app_harness(base.path());
    let server = h._rt_handle().block_on(mock(|req| {
        if let Some(r) = details_reply(req) {
            return r;
        }
        assert_eq!(req.target, "/al", "only its details and your list");
        saved_entry(req)
    }));
    let _details = DetailsMocked::at(&server);
    // Your list: the first episode watched.
    h.app
        .tracking
        .pretend_lists(std::collections::HashMap::from([(
            TIDE,
            Entry {
                status: Status::Watching,
                score: 0.0,
                progress: 1,
                ..Default::default()
            },
        )]));
    h.app.tracking.endpoints.anilist_api = format!("{server}/al");
    h.app.page = anime_page(TIDE, 3, None);
    wait_until(&mut h, "its episodes", |g| {
        g.app.pages.details.contains_key(&TIDE)
    });
    assert!(h.app.episode_seen(TIDE, 1), "as the list says");
    assert!(!h.app.episode_seen(TIDE, 2));
    assert_eq!(count(&h, "✓"), 3, "each episode's mark");
    assert!(h.app.library.find(TIDE).is_none());

    // The third, watched somewhere else: marked so; the list goes up to it,
    // and the show into the library.
    send(
        &mut h,
        [act(Action::MarkWatched {
            id: TIDE,
            episode: 3,
            watched: true,
        })],
    );
    let listed = |h: &Gui| h.app.tracking.shown(TIDE).map(|e| e.progress);
    assert!(h.app.episode_seen(TIDE, 3));
    assert_eq!(listed(&h), Some(3));
    assert!(
        h.app.episode_seen(TIDE, 2),
        "the list's episodes watched count up to it"
    );
    assert!(h.app.library.find(TIDE).is_some(), "in the library now");

    // The first, not watched after all: though the list says so. The list
    // isn't taken back.
    send(
        &mut h,
        [act(Action::MarkWatched {
            id: TIDE,
            episode: 1,
            watched: false,
        })],
    );
    assert!(!h.app.episode_seen(TIDE, 1));
    assert!(h.app.episode_seen(TIDE, 2));
    assert_eq!(listed(&h), Some(3));
    let s = h.app.library.find(TIDE).unwrap();
    assert_eq!(s.marks.get(&1), Some(&false));
    save(&h, &out, "episodes-marked");
    // Kept.
    let saved = std::fs::read_to_string(base.path().join("state").join("library.json")).unwrap();
    assert!(saved.contains("\"marks\""), "{saved}");
}

/// A note written on a title's page, with its lists: typed, saved, shown.
#[test]
fn a_note_written_on_a_title() {
    let _net = crate::mock_http::mocked();
    use crate::tracking::{Entry, Status};
    const TIDE: u64 = 990_602;
    let (base, out) = dir("note");
    let mut h = app_harness(base.path());
    let server = h._rt_handle().block_on(crate::mock_http::mock(|req| {
        details_reply(req).unwrap_or_else(|| crate::mock_http::reply(503, serde_json::json!({})))
    }));
    let _details = DetailsMocked::at(&server);
    h.app
        .tracking
        .pretend_lists(std::collections::HashMap::from([(
            TIDE,
            Entry {
                status: Status::Watching,
                progress: 1,
                notes: "The bridge".into(),
                ..Default::default()
            },
        )]));
    h.app.page = anime_page(TIDE, 3, None);
    wait_until(&mut h, "its episodes", |g| {
        g.app.pages.details.contains_key(&TIDE)
    });
    assert!(shows(&h, "Your notes") && shows(&h, "The bridge"));
    save(&h, &out, "note-1-shown");
    click(&mut h, "Edit note");
    save(&h, &out, "note-2-writing");
    // (Typed where it's clicked; cleared first, as a new note.)
    h.note = Default::default();
    h.app.note.as_mut().unwrap().text.clear();
    type_into(&mut h, "note", "Lamps", false);
    assert_eq!(h.app.note.as_ref().unwrap().text.trim(), "Lamps");
    click(&mut h, "Save note");
    assert!(h.app.note.is_none());
    assert!(shows(&h, "Lamps") && !shows(&h, "The bridge"));
    click(&mut h, "Edit note");
    click(&mut h, "Cancel");
    assert!(shows(&h, "Lamps"));
}

/// Chapters and volumes marked read or not by hand, over your list; and
/// saving all of them, read or not, or only what's not read.
#[test]
fn chapters_marked_and_saved_whether_read_or_not() {
    let _net = crate::mock_http::mocked();
    use crate::mock_http::{Resp, mock, reply};
    use crate::tracking::{Entry, Service, Status};
    use serde_json::{Value, json};
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            *crate::seadex::ANILIST_BASE.lock().unwrap() = None;
            *crate::mangadex::BASE.lock().unwrap() = None;
        }
    }
    const ROAD: u64 = 30001;
    let rt = tokio::runtime::Runtime::new().unwrap();
    let server = rt.block_on(mock(|req| {
        let path = req.target.split('?').next().unwrap().to_owned();
        if path.starts_with("/nyaa") {
            // Nothing of it.
            return Resp::html(200, r#"<rss xmlns:nyaa="https://nyaa.si/xmlns/nyaa" version="2.0"><channel>
                <item><title>Something Else v01</title><guid>https://nyaa.si/view/5</guid>
                <nyaa:seeders>1</nyaa:seeders><nyaa:infoHash>0000000000000000000000000000000000000005</nyaa:infoHash>
                <nyaa:size>1 MiB</nyaa:size><nyaa:trusted>No</nyaa:trusted><nyaa:remake>No</nyaa:remake></item>
                </channel></rss>"#);
        }
        match path.as_str() {
            "/md/manga" => {
                return reply(200, json!({"result": "ok", "data": [{"id": "md-1",
                    "attributes": {"title": {"en": "Ink Road"}, "links": {"al": "30001"}}}]}));
            }
            "/md/manga/md-1/feed" => {
                let chapter = |id: &str, n: &str| json!({"id": id, "attributes": {
                    "chapter": n, "volume": null, "translatedLanguage": "en", "pages": 2},
                    "relationships": []});
                return reply(200, json!({"result": "ok", "total": 3, "data": [
                    chapter("c1", "1"), chapter("c2", "2"), chapter("c3", "3")]}));
            }
            p if p.starts_with("/md/") => return reply(200, json!({"result": "ok", "data": []})),
            _ => {}
        }
        if path == "/al" {
            return saved_entry(req);
        }
        let body: Value = serde_json::from_slice(&req.body).unwrap_or_default();
        let q = body["query"].as_str().unwrap_or_default();
        let manga = json!({"id": 30001, "type": "MANGA", "title": {"english": "Ink Road"},
            "format": "MANGA", "countryOfOrigin": "JP", "chapters": 3});
        if q.contains("Media(id: $id)") {
            return reply(200, json!({"data": {"Media": manga}}));
        }
        if q.contains("type: $type") {
            return reply(200, json!({"data": {"Page": {"pageInfo": {"hasNextPage": false, "lastPage": 1},
                "media": [manga]}}}));
        }
        reply(200, json!({"data": {}}))
    }));
    *crate::seadex::ANILIST_BASE.lock().unwrap() = Some(server.clone());
    *crate::mangadex::BASE.lock().unwrap() = Some(format!("{server}/md"));
    let _reset = Reset;
    let _nyaa = NyaaAt::new(&server);
    let (base, out) = dir("marks-chapters");
    let mut h = app_harness(base.path());
    set_size(1440.0, 1400.0);
    h.app.settings.manga_dir = base.path().join("Manga");
    // Your list: the first chapter read.
    h.app.tracking.pretend_lists(Default::default());
    h.app.tracking.endpoints.anilist_api = format!("{server}/al");
    h.app.tracking.manga_lists.insert(
        Service::AniList,
        std::collections::HashMap::from([(
            ROAD,
            Entry {
                status: Status::Watching,
                score: 0.0,
                progress: 1,
                ..Default::default()
            },
        )]),
    );

    click(&mut h, "Manga");
    click(&mut h, "Discover");
    wait_for(&mut h, "Ink Road");
    click(&mut h, "Ink Road");
    wait_for(&mut h, "Chapter 3");
    wait_until(
        &mut h,
        "its torrents looked for",
        |g| matches!(&g.app.page, Page::Manga(mp) if mp.volumes.searched && !mp.volumes.loading),
    );
    let chapter = |h: &Gui, key: &str| {
        let all = h.app.chapters_of(ROAD);
        let c = all.iter().find(|c| c.key() == key).unwrap().clone();
        h.app.chapter_read(ROAD, &c, &all)
    };
    assert!(chapter(&h, "1"), "as the list says");
    assert!(!chapter(&h, "2"));
    assert!(shows(&h, "↓  Save all") && shows(&h, "↓  Save unread"));
    let mark = |key: &str, read: bool| {
        act(Action::Manga(crate::app::manga_ui::MangaAction::MarkRead {
            id: ROAD,
            key: key.into(),
            read,
        }))
    };

    // Read somewhere else: the second, marked; the list goes up to it.
    let listed = |h: &Gui| {
        h.app
            .tracking
            .shown_of(crate::media::MediaKind::Manga, ROAD)
            .map(|e| e.progress)
    };
    send(&mut h, [mark("2", true)]);
    assert!(chapter(&h, "2"));
    assert_eq!(listed(&h), Some(2));
    // The first, not read after all (the list isn't taken back).
    send(&mut h, [mark("1", false)]);
    assert!(!chapter(&h, "1"));
    assert_eq!(listed(&h), Some(2));
    save(&h, &out, "chapters-marked");

    // What's not read: the first and third.
    click(&mut h, "↓  Save unread");
    let saving = |h: &Gui| -> Vec<String> {
        let mut ids: Vec<String> = (h.app.manga.jobs.views().into_iter())
            .map(|v| v.job.chapter.id)
            .collect();
        ids.sort();
        ids
    };
    assert_eq!(saving(&h), ["c1", "c3"]);
    // Everything: the second too, read or not.
    click(&mut h, "↓  Save all");
    assert_eq!(saving(&h), ["c1", "c2", "c3"]);
}

/// A novel's volumes are its e-books: of what Nyaa finds, the manga (its
/// pages, by their size or their files) and audiobooks are left out, a
/// torrent whose name doesn't say has its files read; "Save all" takes
/// the best of the novel's (the publisher's, not the web novel's), its
/// e-books only, into the Novels folder.
#[test]
fn a_novels_volumes_are_its_ebooks() {
    let _net = crate::mock_http::mocked();
    use crate::debrid::jobs::tests::make_torrent;
    use crate::mock_http::{Resp, mock, reply};
    use serde_json::{Value, json};
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            *crate::seadex::ANILIST_BASE.lock().unwrap() = None;
            *crate::mangadex::BASE.lock().unwrap() = None;
            *crate::nyaa::DOWNLOAD_BASE.lock().unwrap() = None;
        }
    }
    const MIB: u64 = 1 << 20;
    // The publisher's volumes (its name doesn't say), and a side story's
    // manga (nor does its).
    let books = make_torrent(
        "Lamp Street Tales",
        &[
            ("Lamp Street Tales Vol. 1.epub", 3 * MIB),
            ("Lamp Street Tales Vol. 2.epub", 3 * MIB),
            ("Lamp Street Tales Vol. 3.epub", 3 * MIB),
            ("cover.jpg", 100_000),
        ],
    );
    let side = make_torrent(
        "Side Story",
        &[("Lamp Street Tales - Side Story v01.cbz", 20 * MIB)],
    );
    let (hb, hs) = (
        crate::engine::info_hash_of(&books).unwrap(),
        crate::engine::info_hash_of(&side).unwrap(),
    );
    let rt = tokio::runtime::Runtime::new().unwrap();
    let (books_bytes, side_bytes) = (books.clone(), side.clone());
    let (hb2, hs2) = (hb.clone(), hs.clone());
    let server = rt.block_on(mock(move |req| {
        let path = req.target.split('?').next().unwrap().to_owned();
        if path.starts_with("/nyaa") {
            let item = |id: u32, title: &str, hash: &str, size: &str, seeders: u32| format!(
                "<item><title>{title}</title><guid>https://nyaa.si/view/{id}</guid>\
                 <nyaa:seeders>{seeders}</nyaa:seeders><nyaa:infoHash>{hash}</nyaa:infoHash>\
                 <nyaa:size>{size}</nyaa:size><nyaa:trusted>No</nyaa:trusted>\
                 <nyaa:remake>No</nyaa:remake></item>");
            let other = |n: u32| format!("{n:040}");
            return Resp::html(200, &format!(
                r#"<rss xmlns:nyaa="https://nyaa.si/xmlns/nyaa" version="2.0"><channel>{}{}{}{}{}</channel></rss>"#,
                item(901, "Lamp Street Tales [Publisher] [Ripper]", &hb2, "9.1 MiB", 90),
                item(902, "Lamp Street Tales v01-12 (Digital) (Scans-Empire)", &other(2), "3.6 GiB", 50),
                item(903, "Lamp Street Tales - Side Story v01 [Publisher] [Other]", &hs2, "20 MiB", 30),
                item(904, "Lamp Street Tales (Web Novel) Vol 01-20 EPUB", &other(4), "15 MiB", 10),
                item(905, "Lamp Street Tales [Audiobook] [Publisher]", &other(5), "900 MiB", 5),
            ));
        }
        match path.as_str() {
            "/download/901.torrent" => return Resp::binary(200, books_bytes.clone()),
            "/download/903.torrent" => return Resp::binary(200, side_bytes.clone()),
            p if p.starts_with("/download/") => panic!("{p}: its name says what it holds"),
            _ => {}
        }
        let body: Value = serde_json::from_slice(&req.body).unwrap_or_default();
        let q = body["query"].as_str().unwrap_or_default();
        let novel = json!({"id": 40001, "type": "MANGA", "format": "NOVEL",
            "title": {"english": "Lamp Street Tales"}, "countryOfOrigin": "JP", "volumes": 3});
        if q.contains("Media(id: $id)") {
            return reply(200, json!({"data": {"Media": novel}}));
        }
        if q.contains("type: $type") {
            return reply(200, json!({"data": {"Page": {"pageInfo": {"hasNextPage": false, "lastPage": 1},
                "media": [novel]}}}));
        }
        reply(200, json!({"data": {}}))
    }));
    *crate::seadex::ANILIST_BASE.lock().unwrap() = Some(server.clone());
    *crate::mangadex::BASE.lock().unwrap() = Some(format!("{server}/md"));
    *crate::nyaa::DOWNLOAD_BASE.lock().unwrap() = Some(server.clone());
    let _reset = Reset;
    let _nyaa = NyaaAt::new(&server);

    let (base, out) = dir("novel-volumes");
    let mut h = app_harness(base.path());
    set_size(1440.0, 1400.0);
    h.app.settings.manga_dir = base.path().join("Manga");
    wait_until(&mut h, "the torrent engine", |g| {
        matches!(g.app.engine, crate::app::EngineState::Ready(_))
    });
    click(&mut h, "Novels");
    click(&mut h, "Discover");
    wait_for(&mut h, "Lamp Street Tales");
    click(&mut h, "Lamp Street Tales");
    wait_until(&mut h, "its torrents checked", |g| {
        shows_containing(g, "Skipped: 2 for the manga, 1 audiobook.")
    });
    assert!(shows(&h, "Lamp Street Tales [Publisher] [Ripper]"));
    assert!(shows(&h, "Lamp Street Tales (Web Novel) Vol 01-20 EPUB"));
    assert!(shows_containing(&h, "the web novel"));
    assert!(!shows(
        &h,
        "Lamp Street Tales v01-12 (Digital) (Scans-Empire)"
    ));
    assert!(!shows(
        &h,
        "Lamp Street Tales - Side Story v01 [Publisher] [Other]"
    ));
    assert!(
        !shows_containing(&h, "Not found on any site"),
        "no chapters to count"
    );
    assert!(!shows(&h, "↓  Save unread"));
    save(&h, &out, "1-volumes");

    // The novel's own first (by its name alone), as Save all picks.
    let Page::Manga(mp) = &h.app.page else {
        unreachable!()
    };
    let (rows, _) = h.app.volume_rows(mp);
    assert_eq!(rows[0].item.title, "Lamp Street Tales [Publisher] [Ripper]");

    // Saved: the publisher's, its e-books, in the Novels folder.
    click(&mut h, "↓  Save all");
    let folder = h
        .app
        .manga
        .library
        .find(40001)
        .expect("kept")
        .folder
        .clone();
    assert!(folder.starts_with(base.path().join("Novels")));
    assert_eq!(
        h.app.status.as_ref().map(|s| s.text.as_str()),
        Some("Saving books from 1 torrent")
    );
    wait_until(&mut h, "the novel's torrent downloading", |g| {
        g.app.engine().is_some_and(|e| {
            e.torrents()
                .iter()
                .any(|(_, t)| t.info_hash().as_string().eq_ignore_ascii_case(&hb))
        })
    });
    let engine = h.app.engine().unwrap();
    let torrents = engine.torrents();
    assert_eq!(torrents.len(), 1);
    assert!(torrents[0].1.output_folder().starts_with(&folder));
    assert!(shows_containing(
        &h,
        "the volumes are downloading (see Downloads)"
    ));
    assert_eq!(
        torrents[0].1.only_files(),
        Some(vec![0, 1, 2]),
        "the e-books, not the cover"
    );

    // One here: a volume of it, once the torrent's done with it.
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("Lamp Street Tales Vol. 1.epub"), b"an e-book").unwrap();
    let _ = h.update(Message::Tick);
    h.app.manga.rescan(40001, true);
    let here = |h: &Harness| h.app.manga.local_book(40001, "v1").is_some();
    assert!(!here(&h), "not all of it yet");
    torrents_done(&mut h);
    h.app.manga.rescan(40001, true);
    assert!(here(&h));
    let keys: Vec<String> = (h.app.listed_chapters(40001).iter())
        .map(|l| l.chapter.key())
        .collect();
    // (With the torrent's own, once it's made its files.)
    assert!(keys.contains(&"v1".to_owned()), "{keys:?}");
    assert!(keys.iter().all(|k| k.starts_with('v')), "volumes: {keys:?}");
    wait_until(&mut h, "its volume listed", |g| {
        shows_containing(g, "Volume 1 · Lamp Street Tales Vol. 1.epub")
    });
    assert!(shows_containing(&h, "to add e-books you already have"));
    assert!(shows(&h, "Add files…"));
    // Your own, added: e-books (a comic archive isn't one of its volumes).
    let mine = base.path().join("mine");
    std::fs::create_dir_all(&mine).unwrap();
    std::fs::write(mine.join("Lamp Street Tales Vol. 2.epub"), b"another").unwrap();
    std::fs::write(mine.join("Lamp Street Tales Ch. 3.cbz"), b"pages").unwrap();
    let picked = vec![
        mine.join("Lamp Street Tales Vol. 2.epub"),
        mine.join("Lamp Street Tales Ch. 3.cbz"),
    ];
    h.app.import_manga_files(40001, picked.clone());
    assert!(folder.join("Lamp Street Tales Vol. 2.epub").exists());
    assert!(!folder.join("Lamp Street Tales Ch. 3.cbz").exists());
    assert_eq!(
        h.app.status.as_ref().map(|s| s.text.as_str()),
        Some(
            "Skipped Lamp Street Tales Ch. 3.cbz (not e-books: epub, pdf, azw3, azw, mobi, \
             kepub, fb2)"
        )
    );
    wait_until(&mut h, "the added volume listed", |g| {
        shows_containing(g, "Volume 2 · Lamp Street Tales Vol. 2.epub")
    });
    h.app.import_manga_files(40001, picked[..1].to_vec());
    assert_eq!(
        h.app.status.as_ref().map(|s| s.text.as_str()),
        Some("These are already in the folder.")
    );
    save(&h, &out, "2-saved");
    send(
        &mut h,
        [act(Action::Reader(
            crate::app::reader_ui::ReaderAction::Open {
                id: 40001,
                key: "v1".into(),
            },
        ))],
    );
    // (Not a real EPUB, this one: said so.)
    assert!(h.app.reader.reading.is_none() && h.app.reader.novel.is_none());
    assert!(
        h.app.status.as_ref().is_some_and(|s| s
            .text
            .starts_with("Couldn't open Lamp Street Tales Vol. 1.epub")),
        "{:?}",
        h.app.status.as_ref().map(|s| &s.text)
    );
}

/// A web novel (no torrent of its volumes): its chapters on Novel Phoenix
/// listed on its page; one read here (got, made an EPUB of its own), and
/// on through its end to the next; one saved, then listed as saved and
/// read from its file with the site gone.
#[test]
fn reads_and_saves_a_web_novels_chapters() {
    use crate::app::manga_ui::MangaAction;
    use crate::app::novel_reader_ui::NovelAction;
    use crate::app::reader_ui::ReaderAction;
    use crate::mock_http::{Resp, mock};
    let _net = crate::mock_http::mocked();
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            *crate::manga::webnovel::BASE.lock().unwrap() = None;
            *crate::seadex::ANILIST_BASE.lock().unwrap() = None;
        }
    }
    let rt = tokio::runtime::Runtime::new().unwrap();
    let server = rt.block_on(mock(|req| {
        let path = req.target.split('?').next().unwrap();
        match path {
            // AniList: the novel, as it has it.
            "/" | "/graphql" => {
                let body: serde_json::Value =
                    serde_json::from_slice(&req.body).unwrap_or_default();
                let q = body["query"].as_str().unwrap_or_default();
                let novel = serde_json::json!({"id": 40003, "type": "MANGA", "format": "NOVEL",
                    "title": {"english": "Plum Lantern"}, "countryOfOrigin": "KR"});
                if q.contains("Media(id: $id)") {
                    return crate::mock_http::reply(
                        200,
                        serde_json::json!({"data": {"Media": novel}}),
                    );
                }
                crate::mock_http::reply(200, serde_json::json!({"data": {}}))
            }
            "/ajax/searchLive" => Resp::html(
                200,
                r#"{"data":[{"title":"Plum Lantern: Again","slug":"plum-lantern-again"},{"title":"Plum Lantern","slug":"plum-lantern"}]}"#,
            ),
            "/novel/plum-lantern/chapters" => Resp::html(
                200,
                r#"<ul class="chapter-list"><li><a href="/novel/plum-lantern/chapter-1"><span class="chapter-no">Ch. 1</span><strong class="chapter-title">The Lantern</strong></a></li><li><a href="/novel/plum-lantern/chapter-2"><span class="chapter-no">Ch. 2</span><strong class="chapter-title">The Plum</strong></a></li></ul>"#,
            ),
            "/novel/plum-lantern/chapter-1" => Resp::html(
                200,
                r#"<div id="content"><h4>Chapter 1 - The Lantern</h4><p>It was lit at dusk.</p></div>"#,
            ),
            "/novel/plum-lantern/chapter-2" => Resp::html(
                200,
                r#"<div id="content"><h4>Chapter 2 - The Plum</h4><p>The plum fell.</p></div>"#,
            ),
            other => panic!("unexpected {other}"),
        }
    }));
    *crate::manga::webnovel::BASE.lock().unwrap() = Some(server.clone());
    *crate::seadex::ANILIST_BASE.lock().unwrap() = Some(server);
    let _reset = Reset;
    let _nyaa = NyaaAt::new("http://127.0.0.1:9");
    let (base, out) = dir("web-novel");
    let mut h = app_harness(base.path());
    set_size(1280.0, 900.0);
    h.app.settings.manga_dir = base.path().join("Manga");
    let media = crate::browse::Media {
        id: 40003,
        english: Some("Plum Lantern".into()),
        format: Some("NOVEL".into()),
        kind: crate::media::MediaKind::Novel,
        ..Default::default()
    };
    let root = h.app.book_root(crate::media::MediaKind::Novel);
    let folder = h.app.manga.library.add(&media, &root).folder.clone();
    send(&mut h, [act(Action::Manga(MangaAction::OpenSaved(40003)))]);
    wait_until(&mut h, "its chapters listed", |g| {
        shows_containing(g, "2 chapters on Novel Phoenix")
    });
    assert!(shows(&h, "Chapters"));
    assert!(shows_containing(&h, "Chapter 1 · The Lantern"));
    save(&h, &out, "1-chapters");

    // Read here: got from the site, opened as a book of its own.
    let open = |key: &str| {
        act(Action::Reader(ReaderAction::Open {
            id: 40003,
            key: key.into(),
        }))
    };
    send(&mut h, [open("1")]);
    wait_until(&mut h, "chapter 1 open", |g| g.app.reader.novel.is_some());
    let r = h.app.reader.novel.as_ref().unwrap();
    assert_eq!(r.title, "Plum Lantern · Chapter 1: The Lantern");
    assert!(r.blocks.iter().any(|b| b.text() == "It was lit at dusk."));
    assert!(shows(&h, "Next chapter") && shows(&h, "Next ›"));
    assert!(!shows(&h, "Finish"), "there's a chapter after it");
    save(&h, &out, "2-reading");
    // Through it: read, and on to the next.
    send(
        &mut h,
        [act(Action::Reader(ReaderAction::Novel(NovelAction::Next)))],
    );
    assert!(h.app.read_mark(40003, "1").is_some_and(|m| m.done));
    wait_until(&mut h, "chapter 2 open", |g| {
        g.app.reader.novel.as_ref().is_some_and(|r| r.key == "2")
    });
    assert!(
        shows(&h, "Finish the chapter"),
        "There are no more chapters"
    );
    assert!(shows(&h, "Finish"));
    assert!(shows(&h, "‹ Previous"));
    send(&mut h, [act(Action::Reader(ReaderAction::Close))]);

    // Saved: an EPUB in its folder, listed as saved.
    send(
        &mut h,
        [act(Action::Manga(MangaAction::Save {
            id: 40003,
            key: "2".into(),
        }))],
    );
    let file = folder.join("Plum Lantern - Ch. 002 [Novel Phoenix].epub");
    wait_until(&mut h, "chapter 2 saved", |_| file.exists());
    h.app.manga.rescan(40003, true);
    assert!(
        h.app.manga.local_book(40003, "2").is_some(),
        "known as chapter 2"
    );
    let all = h.app.chapters_of(40003);
    let keys: Vec<String> = all.iter().map(|c| c.key()).collect();
    assert_eq!(keys, ["1", "2"], "the saved one once, as the site's");
    // With the site gone, read from its file.
    *crate::manga::webnovel::BASE.lock().unwrap() = Some("http://127.0.0.1:9".into());
    send(&mut h, [open("2")]);
    let r = h
        .app
        .reader
        .novel
        .as_ref()
        .expect("open at once, from its file");
    assert!(r.blocks.iter().any(|b| b.text() == "The plum fell."));
}

/// A light novel (AniList counts its volumes) whose chapters were saved
/// from Novel Phoenix: Save all doesn't fall back on the site; a volume
/// put here replaces its chapters (their files gone, the volume read as
/// they were); a torrent of its volumes comes before the site's chapters
/// of them, its volume to read first.
#[test]
fn a_novels_volumes_come_before_a_sites_chapters() {
    use crate::app::manga_ui::MangaAction;
    use crate::mock_http::{Resp, mock};
    let _net = crate::mock_http::mocked();
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            *crate::manga::webnovel::BASE.lock().unwrap() = None;
            *crate::seadex::ANILIST_BASE.lock().unwrap() = None;
        }
    }
    let rt = tokio::runtime::Runtime::new().unwrap();
    let server = rt.block_on(mock(|req| {
        let path = req.target.split('?').next().unwrap();
        let chapter = |title: &str| {
            Resp::html(
                200,
                &format!(r#"<div id="content"><h4>{title}</h4><p>Text of it.</p></div>"#),
            )
        };
        match path {
            "/" | "/graphql" => crate::mock_http::reply(200, serde_json::json!({"data": {}})),
            "/ajax/searchLive" => Resp::html(
                200,
                r#"{"data":[{"title":"Night Tide","slug":"night-tide"}]}"#,
            ),
            "/novel/night-tide/chapters" => Resp::html(
                200,
                r#"<ul class="chapter-list"><li><a href="/novel/night-tide/chapter-1"><span class="chapter-no">Ch. 1</span><strong class="chapter-title">Volume 1, Prologue</strong></a></li><li><a href="/novel/night-tide/chapter-2"><span class="chapter-no">Ch. 2</span><strong class="chapter-title">Volume 1, 1: The Shore</strong></a></li><li><a href="/novel/night-tide/chapter-3"><span class="chapter-no">Ch. 3</span><strong class="chapter-title">Volume 2, 1: The Boat</strong></a></li></ul>"#,
            ),
            "/novel/night-tide/chapter-1" => chapter("Prologue"),
            "/novel/night-tide/chapter-2" => chapter("The Shore"),
            "/novel/night-tide/chapter-3" => chapter("The Boat"),
            other => panic!("unexpected {other}"),
        }
    }));
    *crate::manga::webnovel::BASE.lock().unwrap() = Some(server.clone());
    *crate::seadex::ANILIST_BASE.lock().unwrap() = Some(server);
    let _reset = Reset;
    let _nyaa = NyaaAt::new("http://127.0.0.1:9");
    let (base, _out) = dir("novel-volumes-first");
    let mut h = app_harness(base.path());
    h.app.settings.manga_dir = base.path().join("Manga");
    h.app.settings.torrents = false;
    let media = crate::browse::Media {
        id: 40004,
        english: Some("Night Tide".into()),
        format: Some("NOVEL".into()),
        kind: crate::media::MediaKind::Novel,
        volumes: Some(2),
        ..Default::default()
    };
    let root = h.app.book_root(crate::media::MediaKind::Novel);
    let folder = h.app.manga.library.add(&media, &root).folder.clone();
    send(&mut h, [act(Action::Manga(MangaAction::OpenSaved(40004)))]);
    wait_until(&mut h, "its chapters there", |g| {
        shows_containing(g, "3 chapters on Novel Phoenix")
    });
    let keys = |h: &Harness| -> Vec<String> {
        h.app
            .shown_chapters(40004)
            .iter()
            .map(|c| c.key())
            .collect()
    };
    assert_eq!(keys(&h), ["1", "2", "3"]);
    assert_eq!(
        h.app.chapters_of(40004)[0].volume.as_deref(),
        Some("1"),
        "its title says"
    );

    // Save all: not the site's chapters, it has volumes of its own.
    send(&mut h, [act(Action::Manga(MangaAction::SaveAll(40004)))]);
    assert!(
        h.app.status.as_ref().is_some_and(|s| s
            .text
            .ends_with("Chapters on Novel Phoenix can be saved one at a time.")),
        "{:?}",
        h.app.status.as_ref().map(|s| &s.text)
    );
    assert!(h.app.manga.jobs.views().is_empty());
    // Volume 1's two saved one at a time, and read.
    for key in ["1", "2"] {
        send(
            &mut h,
            [act(Action::Manga(MangaAction::Save {
                id: 40004,
                key: key.into(),
            }))],
        );
    }
    let saved = |n: u32| folder.join(format!("Night Tide - Ch. {n:03} [Novel Phoenix].epub"));
    wait_until(&mut h, "volume 1's chapters saved", |_| {
        saved(1).exists() && saved(2).exists()
    });
    for key in ["1", "2"] {
        send(
            &mut h,
            [act(Action::Manga(MangaAction::MarkRead {
                id: 40004,
                key: key.into(),
                read: true,
            }))],
        );
    }

    // Volume 1 put here: its chapters go, and it's read as they were.
    crate::manga::epub::tests::make_book(&folder.join("Night Tide Vol. 1.epub"));
    h.app.manga.rescan(40004, true);
    let _ = h.update(Message::Tick);
    assert!(!saved(1).exists() && !saved(2).exists(), "replaced");
    assert_eq!(keys(&h), ["v1", "3"]);
    let all = h.app.chapters_of(40004);
    assert!(h.app.chapter_read(40004, &all[0], &all), "volume 1 read");

    // A torrent of its volumes: volume 2 from it, before the site's
    // chapter of it; it's what's read next.
    h.app.settings.torrents = true;
    h.app.found_torrents(
        40004,
        Ok(vec![crate::nyaa::NyaaItem {
            site: crate::nyaa::Site::Nyaa,
            id: 901,
            title: "Night Tide v01-02 [Publisher] (EPUB)".into(),
            seeders: 12,
            size: 9 << 20,
            info_hash: "a".repeat(40),
            trusted: false,
            remake: false,
        }]),
    );
    assert_eq!(keys(&h), ["v1", "v2"]);
    let all = h.app.chapters_of(40004);
    assert!(all[1].id.starts_with(crate::mangadex::TORRENT));
    assert_eq!(all[1].label(), "Volume 2");
    assert_eq!(
        h.app.next_to_read(40004).map(|c| c.key()).as_deref(),
        Some("v2")
    );
}

/// A Japanese novel (not on Novel Phoenix): its own web novel's episodes
/// on Kakuyomu, found by its Japanese name (once AniList's details have
/// it), listed on its page as in Japanese (you reading English); one read
/// here as a book of its own, one saved. Read Japanese, and Kakuyomu's
/// looked on first.
#[test]
fn reads_a_japanese_novels_episodes_from_kakuyomu() {
    use crate::app::manga_ui::MangaAction;
    use crate::app::reader_ui::ReaderAction;
    use crate::mock_http::{Resp, mock};
    let _net = crate::mock_http::mocked();
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            *crate::manga::webnovel::BASE.lock().unwrap() = None;
            *crate::manga::kakuyomu::BASE.lock().unwrap() = None;
            *crate::seadex::ANILIST_BASE.lock().unwrap() = None;
        }
    }
    let asked = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let log = asked.clone();
    let rt = tokio::runtime::Runtime::new().unwrap();
    let data = |store: serde_json::Value| {
        format!(
            r#"<html><script id="__NEXT_DATA__" type="application/json">{}</script></html>"#,
            serde_json::json!({"props": {"pageProps": {"__APOLLO_STATE__": store}}})
        )
    };
    let server = rt.block_on(mock(move |req| {
        let path = req.target.split('?').next().unwrap();
        log.lock().unwrap().push(path.to_owned());
        match path {
            // AniList: the novel, its Japanese name and all.
            "/" | "/graphql" => {
                let body: serde_json::Value =
                    serde_json::from_slice(&req.body).unwrap_or_default();
                let q = body["query"].as_str().unwrap_or_default();
                let novel = serde_json::json!({"id": 40005, "type": "MANGA", "format": "NOVEL",
                    "title": {"english": "Lamp Street", "native": "灯のともる街"},
                    "countryOfOrigin": "JP"});
                if q.contains("Media(id: $id)") {
                    return crate::mock_http::reply(
                        200,
                        serde_json::json!({"data": {"Media": novel}}),
                    );
                }
                crate::mock_http::reply(200, serde_json::json!({"data": {}}))
            }
            // Not on Novel Phoenix.
            "/ajax/searchLive" => Resp::html(200, r#"{"data":[]}"#),
            "/search" => {
                let q = req.query()["q"].clone();
                let nodes = if q == "灯のともる街" {
                    serde_json::json!([{"__ref": "Work:300"}])
                } else {
                    serde_json::json!([])
                };
                Resp::html(
                    200,
                    &data(serde_json::json!({
                        "ROOT_QUERY": {"searchWorks({\"query\":\"x\"})": {"nodes": nodes}},
                        "Work:300": {"id": "300", "title": "【書籍化】灯のともる街",
                            "hasPublication": true, "fanFictionSource": null,
                            "totalReviewPoint": 120},
                    })),
                )
            }
            "/works/300" => Resp::html(
                200,
                &data(serde_json::json!({
                    "Work:300": {"id": "300", "title": "【書籍化】灯のともる街",
                        "tableOfContentsV2": [{"__ref": "TableOfContentsChapter:1"}]},
                    "TableOfContentsChapter:1": {"episodeUnions":
                        [{"__ref": "Episode:301"}, {"__ref": "Episode:302"}]},
                    "Episode:301": {"id": "301", "title": "第1話　灯"},
                    "Episode:302": {"id": "302", "title": "第2話　潮"},
                })),
            ),
            "/works/300/episodes/301" | "/works/300/episodes/302" => {
                let (title, line) = if path.ends_with("301") {
                    ("第1話　灯", "灯がともった。")
                } else {
                    ("第2話　潮", "潮が満ちた。")
                };
                Resp::html(
                    200,
                    &format!(
                        r#"<p class="widget-episodeTitle js-vertical-composition-item">{title}</p><div class="widget-episodeBody js-episode-body"><p id="p1">　{line}</p><p id="p2" class="blank"><br /></p></div>"#
                    ),
                )
            }
            other => panic!("unexpected {other}"),
        }
    }));
    *crate::manga::webnovel::BASE.lock().unwrap() = Some(server.clone());
    *crate::manga::kakuyomu::BASE.lock().unwrap() = Some(server.clone());
    *crate::seadex::ANILIST_BASE.lock().unwrap() = Some(server);
    let _reset = Reset;
    let _nyaa = NyaaAt::new("http://127.0.0.1:9");
    let (base, out) = dir("kakuyomu");
    let mut h = app_harness(base.path());
    set_size(1280.0, 900.0);
    h.app.settings.manga_dir = base.path().join("Manga");
    h.app.settings.prefs.subtitles = Some("eng".into());
    let media = crate::browse::Media {
        id: 40005,
        english: Some("Lamp Street".into()),
        format: Some("NOVEL".into()),
        kind: crate::media::MediaKind::Novel,
        country: Some("JP".into()),
        ..Default::default()
    };
    let root = h.app.book_root(crate::media::MediaKind::Novel);
    let folder = h.app.manga.library.add(&media, &root).folder.clone();
    send(&mut h, [act(Action::Manga(MangaAction::OpenSaved(40005)))]);
    wait_until(&mut h, "its episodes listed", |g| {
        shows_containing(g, "2 chapters on Kakuyomu (in Japanese)")
    });
    assert!(shows_containing(&h, "第1話　灯"));
    // Novel Phoenix first (you read English), then Kakuyomu.
    let order: Vec<String> = (asked.lock().unwrap().iter())
        .filter(|p| *p == "/ajax/searchLive" || *p == "/search")
        .cloned()
        .collect();
    assert_eq!(order.first().map(String::as_str), Some("/ajax/searchLive"));
    assert!(order.contains(&"/search".to_owned()));
    save(&h, &out, "1-episodes");

    // Read here: got from the site, opened as a book of its own.
    let open = |key: &str| {
        act(Action::Reader(ReaderAction::Open {
            id: 40005,
            key: key.into(),
        }))
    };
    send(&mut h, [open("1")]);
    wait_until(&mut h, "episode 1 open", |g| g.app.reader.novel.is_some());
    let r = h.app.reader.novel.as_ref().unwrap();
    assert_eq!(r.title, "Lamp Street · Chapter 1: 第1話　灯");
    assert!(r.blocks.iter().any(|b| b.text() == "灯がともった。"));
    save(&h, &out, "2-reading");
    send(&mut h, [act(Action::Reader(ReaderAction::Close))]);

    // Saved: an EPUB in its folder, named for where it's from.
    send(
        &mut h,
        [act(Action::Manga(MangaAction::Save {
            id: 40005,
            key: "2".into(),
        }))],
    );
    let file = folder.join("Lamp Street - Ch. 002 [Kakuyomu].epub");
    wait_until(&mut h, "episode 2 saved", |_| file.exists());
    h.app.manga.rescan(40005, true);
    assert!(h.app.manga.local_book(40005, "2").is_some());
    let book = crate::manga::epub::open(&file).unwrap();
    let blocks = crate::manga::epub::blocks(&file, &book.parts[0].entry).unwrap();
    assert!(blocks.iter().any(|b| b.text() == "潮が満ちた。"));

    // You read Japanese: Kakuyomu's looked on first (and not in another
    // language, then).
    h.app.settings.prefs.subtitles = Some("jpn".into());
    asked.lock().unwrap().clear();
    h.app.reader.online.remove(&40005);
    wait_until(&mut h, "looked for again", |g| {
        shows_containing(g, "2 chapters on Kakuyomu")
    });
    assert!(!shows_containing(&h, "(in Japanese)"));
    let first = (asked.lock().unwrap().iter())
        .find(|p| *p == "/ajax/searchLive" || *p == "/search")
        .cloned();
    assert_eq!(first.as_deref(), Some("/search"));
    assert!(
        !asked
            .lock()
            .unwrap()
            .iter()
            .any(|p| p == "/ajax/searchLive"),
        "found there: Novel Phoenix not asked"
    );
}

/// A book's symbols drawn as pictures ("♪" in a line): in their lines, in
/// the text's colour; its illustrations on their own.
#[test]
fn reads_a_books_symbols_in_their_lines() {
    use crate::app::reader_ui::ReaderAction;
    let (base, out) = dir("novel-symbols");
    let mut h = app_harness(base.path());
    set_size(1000.0, 800.0);
    h.app.settings.manga_dir = base.path().join("Manga");
    let media = crate::browse::Media {
        id: 40005,
        english: Some("Night Tide".into()),
        format: Some("NOVEL".into()),
        kind: crate::media::MediaKind::Novel,
        ..Default::default()
    };
    let root = h.app.book_root(crate::media::MediaKind::Novel);
    let folder = h.app.manga.library.add(&media, &root).folder.clone();
    std::fs::create_dir_all(&folder).unwrap();
    crate::manga::epub::tests::make_symbol_book(&folder.join("Night Tide Vol. 1.epub"));
    h.app.manga.rescan(40005, true);
    send(
        &mut h,
        [act(Action::Reader(ReaderAction::Open {
            id: 40005,
            key: "v1".into(),
        }))],
    );
    let r = h.app.reader.novel.as_ref().expect("reading it");
    // The note, redrawn: its ink in the text's colour, the rest clear.
    let note = r.bytes.get("OEBPS/Images/note.png").expect("served");
    let px = image::load_from_memory(note).unwrap().to_rgba8();
    assert_eq!(px.get_pixel(0, 0).0[3], 0, "its white ground clear");
    assert_eq!(px.get_pixel(15, 5).0, [0xe9, 0xec, 0xf3, 255], "its ink");
    // (The phone's page addresses serve the same.)
    assert!(r.picture("OEBPS/Images/note.png").is_some());
    let _ = h.update(Message::Tick);
    assert!(shows(&h, "rotten "), "its words, around the note");
    save(&h, &out, "1-symbol");
}

/// A novel's EPUB, read here: from its first part, a part at a time (its
/// text and pictures), its contents to go to a part; where it was left is
/// where it opens again; through its last part, the volume's read.
#[test]
fn reads_a_novels_volume() {
    use crate::app::novel_reader_ui::NovelAction;
    use crate::app::reader_ui::ReaderAction;
    let (base, out) = dir("novel-reader");
    let mut h = app_harness(base.path());
    set_size(1280.0, 900.0);
    h.app.settings.manga_dir = base.path().join("Manga");
    let media = crate::browse::Media {
        id: 40001,
        english: Some("Lamp Street Tales".into()),
        format: Some("NOVEL".into()),
        kind: crate::media::MediaKind::Novel,
        ..Default::default()
    };
    let root = h.app.book_root(crate::media::MediaKind::Novel);
    let folder = h.app.manga.library.add(&media, &root).folder.clone();
    std::fs::create_dir_all(&folder).unwrap();
    crate::manga::epub::tests::make_book(&folder.join("Lamp Street Tales Vol. 1.epub"));
    h.app.manga.rescan(40001, true);
    let novel = |a: NovelAction| act(Action::Reader(ReaderAction::Novel(a)));
    let open = act(Action::Reader(ReaderAction::Open {
        id: 40001,
        key: "v1".into(),
    }));

    send(&mut h, [open.clone()]);
    let r = h.app.reader.novel.as_ref().expect("reading it");
    assert_eq!(
        (r.part, r.title.as_str()),
        (0, "Lamp Street Tales · Volume 1")
    );
    assert!(shows(&h, "Beginning"), "the cover, before any chapter");
    send(&mut h, [novel(NovelAction::Next)]);
    // (Its chapters, not its files: chapter 1's illustration is in it.)
    assert!(shows(&h, "Chapter 1: The Lamp") && shows(&h, "2 / 3"));
    // (Its text is rich text, which the simulator doesn't find: what's
    // drawn is the part's blocks.)
    let r = h.app.reader.novel.as_ref().unwrap();
    assert!(r.blocks.iter().any(|b| b.text() == "A quote."));
    assert_eq!(
        r.blocks.last(),
        Some(&crate::manga::epub::Block::Image(
            "OEBPS/Images/lamp.png".into()
        )),
        "the illustration after it, read through"
    );
    save(&h, &out, "1-chapter");

    // Its contents: to the second chapter.
    send(&mut h, [novel(NovelAction::Contents)]);
    assert!(shows(&h, "Chapter 2"));
    save(&h, &out, "2-contents");
    send(
        &mut h,
        [novel(NovelAction::Part(1)), novel(NovelAction::Spot(0.4))],
    );
    // Bigger text.
    let was = h.app.novel_font();
    send(&mut h, [novel(NovelAction::Font(1))]);
    assert_eq!(h.app.novel_font(), was + 2.0);

    // Left, and opened again where it was.
    send(&mut h, [act(Action::Reader(ReaderAction::Close))]);
    assert!(h.app.reader.novel.is_none());
    let mark = h.app.read_mark(40001, "v1").cloned().unwrap();
    assert_eq!((mark.page, mark.pages, mark.done), (1, 4, false));
    assert!((mark.spot - 0.4).abs() < 1e-6);
    send(&mut h, [open.clone()]);
    let r = h.app.reader.novel.as_ref().unwrap();
    assert_eq!((r.part, r.spot), (1, 0.4));

    // Through its last part: read.
    send(&mut h, [novel(NovelAction::Part(3))]);
    assert!(shows(&h, "Finish the volume"));
    send(&mut h, [novel(NovelAction::Next)]);
    assert!(h.app.reader.novel.is_none(), "closed at the end");
    assert!(h.app.read_mark(40001, "v1").is_some_and(|m| m.done));
    let all = h.app.chapters_of(40001);
    let v1 = all.iter().find(|c| c.key() == "v1").unwrap();
    assert!(h.app.chapter_read(40001, v1, &all));
}

/// Visual novels: Discover asks VNDB (not AniList); one's page says where
/// its game is; signed in to VNDB and GOG, it goes on your list, the game's
/// downloaded from GOG's content system into its folder, and Play's there;
/// the library shows it, and Settings › Lists the accounts.
#[test]
fn visual_novels_from_vndb_and_gog() {
    let _net = crate::mock_http::mocked();
    use crate::mock_http::{Resp, mock};
    use serde_json::{Value, json};
    use std::io::Write;
    use std::sync::Mutex;

    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            *crate::vn::vndb::BASE.lock().unwrap() = None;
            *crate::vn::gog::BASE.lock().unwrap() = None;
            *crate::vn::jast::BASE.lock().unwrap() = None;
            *crate::vn::itch::BASE.lock().unwrap() = None;
            *crate::vn::shop::BASE.lock().unwrap() = None;
            *crate::seadex::ANILIST_BASE.lock().unwrap() = None;
        }
    }
    fn zlib(b: &[u8]) -> Vec<u8> {
        let mut e = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        e.write_all(b).unwrap();
        e.finish().unwrap()
    }
    let script = b"#!/bin/sh\necho started\n".to_vec();
    let chunk = zlib(&script);
    // Its DLC: one yours ("Extra"), one not ("Other").
    let manifest = zlib(
        json!({"baseProductId": "1207", "installDirectory": "Lamp Street",
            "depots": [{"productId": "1207", "languages": ["*"], "manifest": "aabbccdd"},
                       {"productId": "1300", "languages": ["*"], "manifest": "ddee0013"},
                       {"productId": "1400", "languages": ["*"], "manifest": "ddee0014"}]})
        .to_string()
        .as_bytes(),
    );
    let extra = b"an extra scene".to_vec();
    let extra_chunk = zlib(&extra);
    let dlc_depot = |path: &str, md5: &str, chunk: &[u8], size: usize| {
        zlib(
            json!({"depot": {"items": [{"type": "DepotFile", "path": path,
                "chunks": [{"compressedMd5": md5, "size": size, "compressedSize": chunk.len()}]}]}})
            .to_string()
            .as_bytes(),
        )
    };
    let extra_depot = dlc_depot("extra.txt", "22bb", &extra_chunk, extra.len());
    let other_depot = dlc_depot("other.txt", "33cc", &extra_chunk, extra.len());
    let depot = zlib(
        json!({"depot": {"items": [{"type": "DepotFile", "path": "start.sh", "flags": ["executable"],
            "chunks": [{"compressedMd5": "11aa", "size": script.len(), "compressedSize": chunk.len()}]}]}})
        .to_string()
        .as_bytes(),
    );
    let asked: Arc<Mutex<Vec<String>>> = Arc::default();
    let seen = asked.clone();
    // (JAST's 18+ patch for it, sold for the game from another store: a
    // zip, its files in a folder of their own.)
    let patch_zip = {
        let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        z.start_file(
            "Lamp Patch/restored.txt",
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
        z.write_all(b"restored scenes").unwrap();
        z.finish().unwrap().into_inner()
    };
    let itch_patch = {
        let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        z.start_file("itch-voices.txt", zip::write::SimpleFileOptions::default())
            .unwrap();
        z.write_all(b"voices").unwrap();
        z.finish().unwrap().into_inner()
    };
    let mg_patch = {
        let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        z.start_file(
            "Patch/mg-scenes.txt",
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
        z.write_all(b"scenes").unwrap();
        z.finish().unwrap().into_inner()
    };
    let here: Arc<Mutex<String>> = Arc::default();
    let at = here.clone();
    let builds_here = format!(
        "/gog/content-system.gog.com/products/1207/os/{}/builds",
        crate::vn::play::builds_wanted()[0]
    );
    // Lamp Street on your VNDB list, once it's put there.
    let lamp_listed: Mutex<Option<Value>> = Mutex::default();
    let rt = tokio::runtime::Runtime::new().unwrap();
    let server = rt.block_on(mock(move |req| {
        let path = req.target.split('?').next().unwrap().to_owned();
        let body: Value = serde_json::from_slice(&req.body).unwrap_or_default();
        seen.lock().unwrap().push(format!("{} {path}", req.method));
        let lamp = json!({"id": "v17", "title": "Lamp Street", "alttitle": "ランプ通り",
            "image": {"url": "https://t.vndb.org/cv/1.jpg", "sexual": 0.0, "violence": 0.0},
            "rating": 81.5, "votecount": 900, "length_minutes": 1800, "released": "2012-03-01",
            "developers": [{"name": "Lantern Works"}], "description": "A [b]long[/b] night on Lamp Street.",
            "tags": [{"name": "Mystery", "rating": 2.5, "spoiler": 0, "category": "cont"}],
            "languages": ["en", "ja"], "platforms": ["win", "lin"], "olang": "ja"});
        let tide = json!({"id": "v18", "title": "Night Tide",
            "image": {"url": "https://t.vndb.org/cv/2.jpg", "sexual": 0.0}, "rating": 74.0,
            "votecount": 300, "released": "2019-07-01", "developers": [{"name": "Harbor"}]});
        match (req.method.as_str(), path.as_str()) {
            // (Which are only for adults: neither.)
            ("POST", "/vndb/vn") if body["fields"] == "id" => Resp::html(200, r#"{"results":[]}"#),
            ("POST", "/vndb/vn") => Resp::html(200, &json!({"more": false, "results": [lamp, tide]}).to_string()),
            // (Your games' visual novels: each game matched.)
            ("POST", "/vndb/release") if body["fields"] == "vns.id, extlinks.name, extlinks.id"
                && body["filters"].to_string().contains("\"gog\"") => Resp::html(
                200,
                &json!({"more": false, "results": [{"vns": [{"id": "v17"}],
                    "extlinks": [{"name": "gog", "id": "lamp_street"}, {"name": "steam", "id": "500140"}]}]}).to_string(),
            ),
            ("POST", "/vndb/release") => Resp::html(200, &json!({"results": [
                {"id": "r5", "title": "Lamp Street", "platforms": ["win", "lin"], "languages": [{"lang": "en"}],
                 "minage": 12, "official": true, "extlinks": [{"name": "gog", "id": "lamp_street"},
                 {"name": "gogdb", "id": "1207"}, {"name": "steam", "id": "500140"},
                 {"name": "mg", "id": "77", "label": "MangaGamer", "url": "https://store.example/mg/lamp"}]},
                // (Sold elsewhere too: in Japanese; an 18+ version; for a
                // console, not shown.)
                {"id": "r4", "title": "Lamp Street", "platforms": ["win"], "languages": [{"lang": "ja"}],
                 "minage": 12, "official": true,
                 "extlinks": [{"name": "dlsite", "id": "x", "label": "DLsite", "url": "https://store.example/dl/lamp"}]},
                {"id": "r6", "title": "Lamp Street Uncut", "platforms": ["win"], "languages": [{"lang": "en"}],
                 "minage": 18, "official": true,
                 "extlinks": [{"name": "jastusa", "id": "x", "label": "JAST Store", "url": "https://store.example/jast/lamp"}]},
                {"id": "r7", "title": "Lamp Street", "platforms": ["swi"], "languages": [{"lang": "ja"}],
                 "minage": 12, "official": true,
                 "extlinks": [{"name": "nintendo_jp", "id": "1", "label": "Nintendo (JP)", "url": "https://store.example/nin/lamp"}]},
                {"id": "r9", "title": "Lamp Street Spanish Patch", "released": "2024-02-01", "platforms": ["win"],
                 "languages": [{"lang": "es"}], "minage": 12, "official": false, "patch": true,
                 "extlinks": [{"name": "website", "label": "Official website", "url": "https://patches.example/lamp"}]},
                {"id": "r8", "title": "Lamp Street Fixes", "released": "2023-05-01", "platforms": ["win"],
                 "languages": [{"lang": "en"}], "minage": 12, "official": false, "patch": true,
                 "extlinks": [{"name": "website", "label": "Official website", "url": "https://fixes.example/lamp"}]}]}).to_string()),
            ("GET", "/vndb/authinfo") => Resp::html(200, r#"{"id":"u7","username":"reader","permissions":["listread","listwrite"]}"#),
            ("POST", "/vndb/ulist") => {
                let mut on = vec![json!({"id": "v18", "labels": [{"id": 2}], "vote": 70})];
                on.extend(lamp_listed.lock().unwrap().clone());
                Resp::html(200, &json!({"more": false, "results": on}).to_string())
            }
            ("PATCH", "/vndb/ulist/v17") => {
                let mut on = lamp_listed.lock().unwrap();
                let e = on.get_or_insert(json!({"id": "v17", "labels": []}));
                if let Some(l) = body["labels_set"].get(0) {
                    e["labels"] = json!([{"id": l}]);
                }
                for k in ["started", "notes"] {
                    if let Some(v) = body.get(k) {
                        e[k] = v.clone();
                    }
                }
                Resp::html(204, "")
            }
            (_, "/gog/auth.gog.com/token") => Resp::html(200, r#"{"access_token":"acc","refresh_token":"ref","expires_in":3600,"user_id":"48"}"#),
            (_, "/gog/embed.gog.com/userData.json") => Resp::html(200, r#"{"username":"reader"}"#),
            (_, "/gog/embed.gog.com/account/getFilteredProducts") => Resp::html(200, r#"{"totalPages":1,"products":[{"id":1207,"title":"Lamp Street","slug":"lamp_street"}]}"#),
            // (This computer's own build: GOG's for Linux, macOS or Windows.)
            (_, p) if p == builds_here => Resp::html(200,
                r#"{"items":[{"build_id":"55","generation":2,"public":true,"branch":null,"version_name":"1.2","link":"https://cdn.gog.com/content-system/v2/meta/ab/cd/abcd"}]}"#),
            (_, "/gog/content-system.gog.com/products/1207/secure_link") => Resp::html(200,
                r#"{"urls":[{"url_format":"{base_url}{path}","priority":1,"parameters":{"base_url":"https://cdn.gog.com/store","path":"/1207"}}]}"#),
            (_, "/gog/cdn.gog.com/content-system/v2/meta/ab/cd/abcd") => Resp::binary(200, manifest.clone()),
            (_, "/gog/cdn.gog.com/content-system/v2/meta/aa/bb/aabbccdd") => Resp::binary(200, depot.clone()),
            (_, "/gog/cdn.gog.com/store/1207/11/aa/11aa") => Resp::binary(200, chunk.clone()),
            (_, "/gog/embed.gog.com/user/data/games") => Resp::html(200, r#"{"owned":[1207,1300]}"#),
            (_, "/gog/api.gog.com/products/1207") => Resp::html(200,
                r#"{"id":1207,"expanded_dlcs":[{"id":1300,"title":"Lamp Street Extra","slug":"lamp_street_extra"},{"id":1400,"title":"Lamp Street Other","slug":"lamp_street_other"}]}"#),
            (_, "/gog/content-system.gog.com/products/1300/secure_link") => Resp::html(200,
                r#"{"urls":[{"url_format":"{base_url}{path}","priority":1,"parameters":{"base_url":"https://cdn.gog.com/store","path":"/1300"}}]}"#),
            (_, "/gog/cdn.gog.com/content-system/v2/meta/dd/ee/ddee0013") => Resp::binary(200, extra_depot.clone()),
            (_, "/gog/cdn.gog.com/content-system/v2/meta/dd/ee/ddee0014") => Resp::binary(200, other_depot.clone()),
            (_, "/gog/cdn.gog.com/store/1300/22/bb/22bb") => Resp::binary(200, extra_chunk.clone()),
            ("POST", "/jast/shop/customers/token") => Resp::html(200, r#"{"token":"jtok","refresh_token":"jref"}"#),
            ("GET", "/jast/shop/account/user-games") => Resp::html(200, r#"{"products":[
                {"game":{"translations":{"en_US":{"id":12}}},
                 "variant":{"productName":"Lamp Street 18+ Patch","productCode":"lamp001_patch","gameId":80}}],"pages":1}"#),
            ("GET", "/jast/shop/account/game-translations/12") => Resp::html(200, r#"{"gamePathLinks":[],
                "gamePatchLinks":[{"gameId":80,"gameLinkId":601,"label":"18+ Patch","platforms":["Windows"],"version":"1.0"}],
                "gameExtraLinks":[]}"#),
            ("POST", "/jast/shop/account/user-games/generate-link") => Resp::html(200,
                &json!({"url": format!("{}/files/lamp-patch.zip", at.lock().unwrap())}).to_string()),
            ("GET", "/files/lamp-patch.zip") => Resp::binary(200, patch_zip.clone()),
            ("GET", "/itch/profile") => Resp::html(200, r#"{"user":{"username":"reader"}}"#),
            ("GET", "/itch/profile/owned-keys") => Resp::html(200, r#"{"per_page":50,"owned_keys":[
                {"id":501,"game":{"id":77,"title":"Lamp Street Patch","url":"https://lantern-works.itch.io/lamp-street-patch","classification":"game"}}]}"#),
            ("GET", "/itch/games/77/uploads") => Resp::html(200, r#"{"uploads":[
                {"id":9001,"filename":"LampStreet-win.zip","type":"default","p_windows":true},
                {"id":9003,"filename":"lamp-voices-patch.zip","type":"default","p_windows":true}]}"#),
            ("GET", "/itch/uploads/9003/download") => Resp::binary(200, itch_patch.clone()),
            ("GET", "/mg/www.mangagamer.com/mypage_index.php") => {
                assert!(req.headers.get("cookie").is_some_and(|c| c == "PHPSESSID=s; cf_clearance=no; agechk=true"));
                Resp::html(200, r#"<table><tr><td><a href="detail.php?product_code=1300">Lamp Street 18+ Patch (download)</a></td>
                    <td><input type="button" value="Download" onclick="S3_download('y');location.href='download_s3.php?product_code=1300&amp;series=1'"></td></tr></table>"#)
            }
            ("GET", "/mg/www.mangagamer.com/download_s3.php") => Resp::binary(200, mg_patch.clone()),
            _ => Resp::html(404, ""),
        }
    }));
    *crate::vn::vndb::BASE.lock().unwrap() = Some(format!("{server}/vndb"));
    *crate::vn::gog::BASE.lock().unwrap() = Some(format!("{server}/gog"));
    *crate::vn::jast::BASE.lock().unwrap() = Some(format!("{server}/jast"));
    *crate::vn::itch::BASE.lock().unwrap() = Some(format!("{server}/itch"));
    *crate::vn::shop::BASE.lock().unwrap() = Some(format!("{server}/mg"));
    *crate::seadex::ANILIST_BASE.lock().unwrap() = Some(format!("{server}/anilist"));
    *here.lock().unwrap() = server.clone();
    let _reset = Reset;

    let (base, out) = dir("visual-novels");
    let mut h = app_harness(base.path());
    set_size(1440.0, 1200.0);
    h.app.settings.manga_dir = base.path().join("Manga");
    click(&mut h, "VNs");
    assert_eq!(h.app.kind(), crate::media::MediaKind::VisualNovel);
    click(&mut h, "Discover");
    wait_for(&mut h, "Night Tide");
    assert!(
        !asked.lock().unwrap().iter().any(|r| r.contains("/anilist")),
        "AniList asked for visual novels"
    );
    save(&h, &out, "1-discover");

    click(&mut h, "Lamp Street");
    assert!(matches!(&h.app.page, Page::Vn(p) if p.vn.id == 17));
    wait_for(&mut h, "On GOG ↗");
    assert!(shows_containing(&h, "A long night on Lamp Street."));
    save(&h, &out, "2-page");

    // Signed in: your VNDB list (another of yours is in the library's
    // Finished), and GOG's games (this one).
    h.app.vn.typed_token = "tok".into();
    h.app
        .perform(Action::Vn(crate::app::vn_ui::VnAction::VndbSignIn));
    h.app.vn.typed_gog =
        "https://embed.gog.com/on_login_success?origin=client&code=thecode1234".into();
    h.app
        .perform(Action::Vn(crate::app::vn_ui::VnAction::GogSignIn));
    wait_for(&mut h, "↓  Download from GOG");
    assert!(shows(&h, "You own it on GOG."));
    // Its DLC: yours to have with it, and the other on GOG.
    wait_for(&mut h, "Lamp Street Extra (downloaded with the game)");
    assert!(shows(&h, "Lamp Street Other · not owned"));
    // Its patches, from VNDB: Discover's language's (English) first.
    let patches = h.app.vn_patches(17);
    assert_eq!(patches.len(), 2);
    assert_eq!(
        patches[0].0,
        "English · fan-made · 2023-05-01 · Lamp Street Fixes"
    );
    assert_eq!(
        patches[1].1[0],
        (
            "Official website".into(),
            "https://patches.example/lamp".into()
        )
    );
    assert_eq!(
        patches[1].1[1],
        ("VNDB".into(), "https://vndb.org/r9".into())
    );
    assert!(shows(&h, "Patches"));
    // Where it's sold: Discover's language's first; the 18+ version left
    // out (said), the console's not shown.
    h.app.settings.adult = false;
    let (stores, left_out) = h.app.vn_stores(17);
    let names: Vec<(&str, String)> = stores.iter().map(|s| (s.name.as_str(), s.said())).collect();
    assert_eq!(
        names,
        [
            ("MangaGamer", "English".to_owned()),
            ("DLsite", "Japanese".to_owned())
        ]
    );
    assert_eq!(left_out, 1);
    assert!(shows(&h, "Where to buy"));
    assert!(shows(
        &h,
        "1 store sells an 18+ version. Turn on Show 18+ (Settings › Library) to see it."
    ));
    h.app.settings.adult = true;
    let (stores, left_out) = h.app.vn_stores(17);
    assert_eq!(left_out, 0);
    assert_eq!(
        (stores[1].name.as_str(), stores[1].said()),
        ("JAST Store", "English · 18+".to_owned())
    );
    h.app.settings.adult = false;
    // Its price there: on sale, crossed out before, now, and how much off.
    h.app.vn.prices.insert(
        "https://store.example/mg/lamp".into(),
        (
            crate::app::discover_ui::Loaded::Ready(Some(crate::vn::prices::Price::of(
                449,
                Some(1499),
                Some(70.0),
            ))),
            std::time::Instant::now(),
        ),
    );
    // (Drawn as rich text, which the tests' finder doesn't read: its
    // screenshot shows it.)
    let _ = h.update(Message::Tick);
    assert_eq!(
        h.app
            .store_price("https://store.example/mg/lamp")
            .and_then(|p| p.sale_said()),
        Some(("$14.99".into(), "-70%".into()))
    );
    save(&h, &out, "2b-prices");
    click(&mut h, "Playing");
    wait_until(&mut h, "on the list", |g| {
        g.app.vn.list.get(&17).and_then(|e| e.label) == Some(crate::vn::vndb::Label::Playing)
    });
    // Your notes on it, saved on VNDB.
    click(&mut h, "+ Add a note");
    type_into(&mut h, "note", "Lamps", false);
    click(&mut h, "Save note");
    wait_until(&mut h, "the note on VNDB", |g| {
        g.app.note.is_none()
            && (g.app.vn.list.get(&17)).is_some_and(|e| e.notes.as_deref() == Some("Lamps"))
    });
    assert!(shows(&h, "Your notes") && shows(&h, "Lamps"));
    assert!(shows_containing(&h, "Started "));
    click(&mut h, "↓  Download from GOG");
    wait_for(&mut h, "▶  Play");
    let kept = h.app.vn.library.find(17).expect("kept");
    let game = kept.installed.as_ref().expect("installed");
    assert!(
        game.dir.starts_with(base.path().join("Visual novels")),
        "{}",
        game.dir.display()
    );
    assert_eq!(std::fs::read(game.dir.join("start.sh")).unwrap(), script);
    assert_eq!(game.exe, PathBuf::from("start.sh"));
    // With your DLC; never the other's.
    assert_eq!(std::fs::read(game.dir.join("extra.txt")).unwrap(), extra);
    assert!(!game.dir.join("other.txt").exists());
    assert_eq!(game.dlc, [1300]);
    assert!(
        !asked
            .lock()
            .unwrap()
            .iter()
            .any(|r| r.contains("/store/1400") || r.contains("1400/secure_link"))
    );
    let dir_of = game.dir.clone();
    save(&h, &out, "3-installed");

    // On a Steam Deck: added to Steam's library, as a non-Steam game that
    // starts it through Ichioshi; then said.
    assert!(!shows(&h, "Add to Steam"));
    let steam = base.path().join("Steam");
    std::fs::create_dir_all(steam.join("userdata/1002/config")).unwrap();
    h.app.vn.steam_here = true;
    h.app.vn.steam_roots = vec![steam.clone()];
    h.app.read_in_steam();
    click(&mut h, "Add to Steam");
    let list = steam.join("userdata/1002/config/shortcuts.vdf");
    assert_eq!(
        crate::vn::steam_shortcuts::vns(&list).first().map(|v| v.0),
        Some(17)
    );
    assert!(shows(
        &h,
        "In your Steam library as a non-Steam game. If you just added it, restart Steam to see it."
    ));
    save(&h, &out, "3b-in-steam");
    h.app.vn.steam_here = false;

    // The DLC taken out, then put back.
    h.app
        .perform(Action::Vn(crate::app::vn_ui::VnAction::SetDlc(
            17, 1300, false,
        )));
    wait_until(&mut h, "the DLC out", |g| {
        g.app
            .vn
            .library
            .find(17)
            .and_then(|e| e.installed.as_ref())
            .is_some_and(|i| i.dlc.is_empty())
    });
    assert!(!dir_of.join("extra.txt").exists() && dir_of.join("start.sh").exists());
    assert_eq!(h.app.vn.library.find(17).unwrap().dlc_off, [1300]);
    h.app
        .perform(Action::Vn(crate::app::vn_ui::VnAction::SetDlc(
            17, 1300, true,
        )));
    wait_until(&mut h, "the DLC back", |g| {
        g.app
            .vn
            .library
            .find(17)
            .and_then(|e| e.installed.as_ref())
            .is_some_and(|i| i.dlc == [1300])
    });
    assert_eq!(std::fs::read(dir_of.join("extra.txt")).unwrap(), extra);

    // JAST: signed in; its 18+ patch for the game (sold there for the
    // game from another store: VNDB doesn't link it, found by its name) put
    // in the game from GOG, its folder left out.
    h.app.vn.typed_jast_email = "me@example.com".into();
    h.app.vn.typed_jast_password = "secret".into();
    h.app
        .perform(Action::Vn(crate::app::vn_ui::VnAction::JastSignIn));
    wait_for(&mut h, "Add to the game");
    assert!(shows(&h, "From JAST"));
    assert!(shows(&h, "18+ Patch · Windows · 1.0 (patch)"));
    assert!(h.app.vn.accounts.jast.is_some() && h.app.vn.typed_jast_password.is_empty());
    save(&h, &out, "3b-jast");
    click(&mut h, "Add to the game");
    wait_until(&mut h, "the patch in", |g| {
        g.app
            .vn
            .library
            .find(17)
            .is_some_and(|e| e.patches == ["jast:80:601"])
    });
    assert_eq!(
        std::fs::read_to_string(dir_of.join("restored.txt")).unwrap(),
        "restored scenes"
    );
    assert!(!dir_of.join("Lamp Patch").exists());
    wait_for(
        &mut h,
        "18+ Patch · Windows · 1.0 (patch · added to the game)",
    );
    assert!(shows(&h, "Add again"));
    // A patch from a file you downloaded yourself (a store Ichioshi doesn't
    // sign in to): put in the same way, and said.
    assert!(shows(&h, "Add a patch from a file…"));
    let own = base.path().join("own-patch.zip");
    {
        let mut z = zip::ZipWriter::new(std::fs::File::create(&own).unwrap());
        z.start_file("voices/extra.ogg", zip::write::SimpleFileOptions::default())
            .unwrap();
        z.write_all(b"voice").unwrap();
        z.finish().unwrap();
    }
    h.app
        .set_up_file(17, crate::app::vn_ui::FileUse::Patch, own.clone(), false);
    wait_for(&mut h, "Patches added from files: own-patch.zip");
    assert_eq!(
        std::fs::read(dir_of.join("voices/extra.ogg")).unwrap(),
        b"voice"
    );
    assert!(own.exists(), "your own file is left as it was");
    // itch.io: signed in with a key; a patch's page there found by its
    // name (itch.io's other games only by VNDB's links), its patch put in
    // (its game's build not over the game from GOG).
    h.app.vn.typed_itch_key = "key1".into();
    h.app
        .perform(Action::Vn(crate::app::vn_ui::VnAction::ItchSignIn));
    wait_for(&mut h, "From itch.io");
    wait_for(&mut h, "lamp-voices-patch.zip · Windows (patch)");
    assert!(shows(
        &h,
        "LampStreet-win.zip · Windows (game · another store's version is downloaded)"
    ));
    click(&mut h, "Add to the game");
    wait_until(&mut h, "the itch.io patch in", |g| {
        g.app
            .vn
            .library
            .find(17)
            .is_some_and(|e| e.patches.contains(&"itch:77:9003".to_owned()))
    });
    assert_eq!(
        std::fs::read_to_string(dir_of.join("itch-voices.txt")).unwrap(),
        "voices"
    );
    // MangaGamer, signed in on its own page (its session kept): its 18+
    // patch for the game (found by its name) put in, its "Patch" folder
    // left out.
    h.app.shop_signed_in(
        crate::vn::shop::Shop::MangaGamer,
        Ok(crate::web_sign_in::Session::from_said(
            &json!({"https://www.mangagamer.com/": "PHPSESSID=s; cf_clearance=no"}),
        )),
    );
    wait_for(&mut h, "From MangaGamer");
    wait_for(&mut h, "Lamp Street 18+ Patch · 1 file (patch)");
    // (Its button: below the page's fold here.)
    let boxes = h.app.vn_store_boxes(17);
    let mg = boxes.iter().find(|b| b.store == "MangaGamer").unwrap();
    assert_eq!(mg.rows[0].button.as_deref(), Some("Add to the game"));
    h.app
        .perform(Action::Vn(mg.rows[0].action.clone().unwrap()));
    wait_until(&mut h, "MangaGamer's patch in", |g| {
        g.app
            .vn
            .library
            .find(17)
            .is_some_and(|e| e.patches.contains(&"mangagamer:1300".to_owned()))
    });
    assert_eq!(
        std::fs::read_to_string(dir_of.join("mg-scenes.txt")).unwrap(),
        "scenes"
    );

    // The library: what you added (it), not your list's other one.
    click(&mut h, "Library");
    wait_for(&mut h, "Lamp Street");
    assert!(!shows(&h, "Night Tide") && shows(&h, "VNDB list"));
    save(&h, &out, "4-library");
    // Owned: every game you own (it), at every store; not your list's
    // other one, which you don't own: that's under its label.
    let groups = h.app.vn.library_filters(false);
    let names: Vec<&str> = groups.iter().map(|g| g.name).collect();
    assert_eq!(names, ["Library", "Owned", "VNDB list"]);
    click(&mut h, "Owned");
    wait_for(&mut h, "Lamp Street");
    assert_eq!(h.app.vn.filter, crate::app::vn_ui::VnFilter::All);
    assert!(!shows(&h, "Night Tide"));
    save(&h, &out, "4-owned");
    // Your list: its first label's; its others, chosen beside it.
    click(&mut h, "VNDB list");
    assert_eq!(
        h.app.vn.filter,
        crate::app::vn_ui::VnFilter::Label(crate::vn::vndb::Label::Playing)
    );
    let pick = |h: &mut Harness, f: crate::app::vn_ui::VnFilter| {
        h.app
            .perform(Action::Vn(crate::app::vn_ui::VnAction::SetFilter(f)));
        let _ = h.update(Message::Tick);
    };
    pick(
        &mut h,
        crate::app::vn_ui::VnFilter::Label(crate::vn::vndb::Label::Finished),
    );
    assert!(!shows(&h, "Lamp Street") && shows(&h, "Night Tide"));
    // A store's: Owned narrowed down to it (the stores you're signed in
    // to, chosen beside Owned).
    let stores: Vec<&str> = groups[1].choices.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(
        stores[..5],
        ["All stores", "GOG", "JAST", "itch.io", "MangaGamer"]
    );
    for (store, f) in groups[1].choices.iter().skip(1).take(4) {
        pick(&mut h, *f);
        assert!(
            shows(&h, "Lamp Street") && !shows(&h, "Night Tide"),
            "{store}"
        );
    }
    assert!(!stores.contains(&"Steam"), "not signed in to Steam");

    h.app.page = Page::Settings;
    let _ = h.update(Message::Tick);
    assert!(shows_containing(&h, "Signed in as reader"));
    save(&h, &out, "5-settings");
    // Ichioshi's browser: nothing said while the system runs it by itself;
    // on one without WebKitGTK (SteamOS), GNOME's runtime to get, just
    // before signing in to stores; then, that it runs there.
    assert!(!shows(&h, "Built-in browser"));
    h.app.browser.engine = Some(crate::web_sign_in::Engine::Missing { flatpak: true });
    let _ = h.update(Message::Tick);
    assert!(shows(&h, "Built-in browser") && shows(&h, "Download from Flathub"));
    save(&h, &out, "5b-browser");
    h.app.browser.engine = Some(crate::web_sign_in::Engine::Flatpak(
        "org.gnome.Platform/x86_64/51".into(),
    ));
    let _ = h.update(Message::Tick);
    assert!(shows_containing(
        &h,
        "Running in the GNOME runtime from Flathub"
    ));
    assert!(!shows(&h, "Download from Flathub"));
    h.app.browser.engine = None;

    // What you own: kept, shown at once on the next run (before the
    // stores are read again).
    let again = crate::app::vn_ui::VnState::load(&h.app.state_dir);
    assert!(again.owned_vns.contains(&17));
    assert!(!again.gog_owned.is_empty() && !again.jast_owned.is_empty());
    assert!(!again.itch_owned.is_empty());

    // The other one's game from a file you downloaded (its archive): set
    // up in its folder, its program found; its own prefix.
    let game_zip = base.path().join("night-tide.zip");
    {
        let mut z = zip::ZipWriter::new(std::fs::File::create(&game_zip).unwrap());
        for (name, body) in [
            ("Night Tide/NightTide.exe", b"MZ game".as_slice()),
            ("Night Tide/unins000.exe", b"MZ uninstaller"),
            ("Night Tide/data.xp3", b"data"),
        ] {
            z.start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            z.write_all(body).unwrap();
        }
        z.finish().unwrap();
    }
    h.app
        .set_up_file(18, crate::app::vn_ui::FileUse::Game, game_zip, false);
    wait_until(&mut h, "its game set up", |g| {
        g.app
            .vn
            .library
            .find(18)
            .is_some_and(|e| e.installed.is_some())
    });
    let tide = h.app.vn.library.find(18).unwrap();
    let game = tide.installed.clone().unwrap();
    assert_eq!(game.exe, std::path::PathBuf::from("NightTide.exe"));
    assert_eq!(game.store.as_deref(), Some("file"));
    assert_eq!(game.source_name(), "a file");
    assert!(game.dir.join("data.xp3").is_file());
    assert!(
        game.prefix_name().starts_with("file-Night Tide"),
        "{}",
        game.prefix_name()
    );

    // Out of the library: its game's files with it (asked first).
    h.app
        .perform(Action::Vn(crate::app::vn_ui::VnAction::AskRemove(17)));
    assert!(matches!(
        h.app.confirm_delete,
        Some((crate::app::DeleteTarget::Vn(17), _))
    ));
    h.app
        .perform(Action::Vn(crate::app::vn_ui::VnAction::Remove(17)));
    assert!(h.app.vn.library.find(17).is_none());
    assert!(!base.path().join("Visual novels/Lamp Street").exists());
}

/// An episode from a site that plays it only in its own player (YouTube's
/// channels), with no window here to show that player in (ichioshi-web
/// isn't beside the tests): its page on YouTube opens in your browser
/// instead, and the app's own player doesn't start.
#[test]
fn youtube_without_its_window_opens_its_page() {
    let base = tempfile::tempdir().unwrap();
    let state = one_series(base.path(), &[]);
    let mut h = harness(base.path(), &state);
    let p = crate::ddl::Playable {
        url: "http://127.0.0.1:9/0123/player.html".into(),
        subs: Vec::new(),
        site: crate::streams::StreamSite::YouTube,
        audio: "und".into(),
        page: Some("https://www.youtube.com/watch?v=ccccccccc01".into()),
    };
    send(
        &mut h,
        [Message::DirectStream {
            id: 9,
            episode: 1,
            result: Ok(p),
        }],
    );
    assert!(h.player.is_none());
    assert!(h.web_player.is_none());
    assert_eq!(
        h.app.status.as_ref().map(|s| s.text.as_str()),
        Some("Episode 1 is open on YouTube")
    );
}

/// Every web API these tests could ask, pointed nowhere while it's kept
/// (what they're about is what's here); back after.
struct Nowhere {
    _net: std::sync::RwLockWriteGuard<'static, ()>,
}

impl Nowhere {
    fn new() -> Self {
        let _net = crate::mock_http::mocked();
        let nowhere = || Some("http://127.0.0.1:9".to_owned());
        *crate::seadex::ANILIST_BASE.lock().unwrap() = nowhere();
        *crate::seadex::SEADEX_BASE.lock().unwrap() = nowhere();
        *crate::seadex::KITSU_BASE.lock().unwrap() = nowhere();
        *crate::discuss::MAL_BASE.lock().unwrap() = nowhere();
        *crate::mangadex::BASE.lock().unwrap() = nowhere();
        *crate::nyaa::SEARCH_BASE.lock().unwrap() = nowhere();
        *crate::nyaa::DOWNLOAD_BASE.lock().unwrap() = nowhere();
        *crate::vn::vndb::BASE.lock().unwrap() = nowhere();
        Nowhere { _net }
    }
}

impl Drop for Nowhere {
    fn drop(&mut self) {
        *crate::seadex::ANILIST_BASE.lock().unwrap() = None;
        *crate::seadex::SEADEX_BASE.lock().unwrap() = None;
        *crate::seadex::KITSU_BASE.lock().unwrap() = None;
        *crate::discuss::MAL_BASE.lock().unwrap() = None;
        *crate::mangadex::BASE.lock().unwrap() = None;
        *crate::nyaa::SEARCH_BASE.lock().unwrap() = None;
        *crate::nyaa::DOWNLOAD_BASE.lock().unwrap() = None;
        *crate::vn::vndb::BASE.lock().unwrap() = None;
    }
}

/// A series in the library with these files in its folder (or folders in
/// it); its folder.
fn series_with(h: &mut Harness, id: u64, title: &str, files: &[&str]) -> PathBuf {
    let new = crate::library::NewSeries {
        anilist_id: id,
        english: Some(title.into()),
        episodes: Some(3),
        ..Default::default()
    };
    let root = h.app.library_dir();
    let folder = h.app.library.add(&new, &root).folder.clone();
    for f in files {
        let path = folder.join(f);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, b"episode").unwrap();
    }
    folder
}

/// A manga (or novel) in its library with these books in its folder:
/// chapters as .cbz files of two pages (by their numbers), or a novel's
/// volume as an EPUB (by its name); its folder.
fn book_with(
    h: &mut Harness,
    media: crate::browse::Media,
    chapters: &[u32],
    epub: &[&str],
) -> PathBuf {
    let root = h.app.book_root(media.kind);
    let id = media.id;
    let folder = h.app.manga.library.add(&media, &root).folder.clone();
    std::fs::create_dir_all(&folder).unwrap();
    let png = {
        let img = image::RgbaImage::from_pixel(8, 8, image::Rgba([1, 2, 3, 255]));
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    };
    for n in chapters {
        crate::manga::files::write_cbz(
            &folder.join(format!("Ink Road - Ch. {n:03}.cbz")),
            &[(png.clone(), "png"), (png.clone(), "png")],
            &crate::manga::files::ComicInfo {
                number: Some(n.to_string()),
                ..Default::default()
            },
        )
        .unwrap();
    }
    for name in epub {
        let text = crate::manga::webnovel::Text {
            heading: Some("Night Tide".into()),
            paragraphs: vec!["The lamps went out one by one.".into()],
        };
        let book = crate::manga::webnovel::epub("Night Tide", name, "volume", &text).unwrap();
        std::fs::write(folder.join(name), book).unwrap();
    }
    h.app.manga.rescan(id, true);
    folder
}

/// The torrent engine started (or not, where it can't): what it says
/// is said before the test's own notes, not over them.
fn engine_settled(h: &mut Harness) {
    wait_until(h, "the torrent engine", |g| {
        matches!(
            g.app.engine,
            EngineState::Off | EngineState::Ready(_) | EngineState::Failed(_)
        )
    });
}

/// The torrents finish: a volume's goes off the list then, its files kept.
fn torrents_done(h: &mut Harness) {
    let engine = h.app.engine().unwrap();
    for (id, _) in engine.torrents() {
        h.app.rt.block_on(engine.remove(id, false)).unwrap();
    }
    let _ = h.update(Message::Tick);
}

fn status_of(h: &Harness) -> Option<String> {
    h.app.status.as_ref().map(|s| s.text.clone())
}

/// An episode deleted from its row, asked first: its files (another
/// release of it too, and the subtitle files beside them) go, and the
/// folder that emptied, and it leaves the playlist; the other episodes,
/// and what you've watched of it, stay. One the player has open isn't
/// deleted.
#[test]
fn deletes_one_episode_from_its_row() {
    const LAMP: u64 = 990_101;
    let _net = Nowhere::new();
    let (base, out) = dir("delete-episode");
    let mut h = app_harness(base.path());
    engine_settled(&mut h);
    let folder = series_with(
        &mut h,
        LAMP,
        "Lamp Street",
        &[
            "Lamp Street - 01.mkv",
            "Lamp Street - 01.en.ass",
            "[Other] Lamp Street/[Other] Lamp Street - 01 [1080p].mkv",
            "Lamp Street - 02.mkv",
        ],
    );
    let one = folder.join("Lamp Street - 01.mkv");
    // Watched to its end, and in the playlist.
    h.app.save_watch(LAMP, 1, 1400.0, 1420.0, true);
    h.app.playlist.add([crate::playlist::Item {
        path: one.clone(),
        title: "Lamp Street - 01".into(),
    }]);

    send(&mut h, [act(Action::OpenSeries(LAMP))]);
    wait_until(&mut h, "its episodes on disk", |g| count(g, "Delete…") == 2);
    click_nth(&mut h, "Delete…", 0);
    assert!(shows(&h, "Delete episode 1 of Lamp Street?"));
    for name in [
        "“Lamp Street - 01.mkv”",
        "“Lamp Street - 01.en.ass”",
        "“[Other] Lamp Street - 01 [1080p].mkv”",
        "Your watch progress is kept",
    ] {
        assert!(shows_containing(&h, name), "the question says {name}");
    }
    save(&h, &out, "1-asked");
    click(&mut h, "Delete");
    assert!(h.app.confirm_delete.is_none());
    assert_eq!(
        status_of(&h).as_deref(),
        Some("Deleted episode 1 of Lamp Street")
    );
    for gone in [
        "Lamp Street - 01.mkv",
        "Lamp Street - 01.en.ass",
        "[Other] Lamp Street",
    ] {
        assert!(!folder.join(gone).exists(), "{gone} deleted");
    }
    assert!(folder.join("Lamp Street - 02.mkv").exists());
    let s = h.app.library.find(LAMP).unwrap();
    assert!(s.watched.get(&1).is_some_and(|w| w.done), "watched, still");
    assert!(h.app.playlist.items.is_empty(), "out of the playlist");
    wait_until(&mut h, "its row without a file", |g| {
        count(g, "Delete…") == 1
    });
    save(&h, &out, "2-deleted");

    // The one the player has open: not from under it.
    h.app.playing = Some((LAMP, 2));
    h.app.perform(Action::DeleteEpisode {
        id: LAMP,
        episode: 2,
    });
    assert!(folder.join("Lamp Street - 02.mkv").exists());
    assert_eq!(
        status_of(&h).as_deref(),
        Some("This is playing. Close the player first")
    );
}

/// A manga's chapter or a novel's volume saved here, deleted from its row
/// (asked first): what's been read of it stays; the others stay.
#[test]
fn deletes_a_saved_chapter_or_volume() {
    use crate::app::manga_ui::MangaAction;
    use crate::media::MediaKind;
    let _net = Nowhere::new();
    let (base, out) = dir("delete-chapter");
    let mut h = app_harness(base.path());
    engine_settled(&mut h);
    set_size(1440.0, 1200.0);
    h.app.settings.manga_dir = base.path().join("Manga");
    let ink = crate::browse::Media {
        id: 30101,
        english: Some("Ink Road".into()),
        ..Default::default()
    };
    let folder = book_with(&mut h, ink, &[1, 2], &[]);
    send(
        &mut h,
        [act(Action::Manga(MangaAction::MarkRead {
            id: 30101,
            key: "1".into(),
            read: true,
        }))],
    );
    send(&mut h, [act(Action::Manga(MangaAction::OpenSaved(30101)))]);
    wait_until(&mut h, "its chapters", |g| count(g, "Delete…") == 2);
    click_nth(&mut h, "Delete…", 0);
    assert!(shows(&h, "Delete chapter 1 of Ink Road?"));
    assert!(shows_containing(&h, "“Ink Road - Ch. 001.cbz”"));
    assert!(shows_containing(&h, "Your reading progress is kept"));
    save(&h, &out, "1-asked");
    click(&mut h, "Delete");
    assert_eq!(
        status_of(&h).as_deref(),
        Some("Deleted chapter 1 of Ink Road")
    );
    assert!(!folder.join("Ink Road - Ch. 001.cbz").exists());
    assert!(folder.join("Ink Road - Ch. 002.cbz").exists());
    assert_eq!(
        h.app.manga.library.find(30101).unwrap().marks.get("1"),
        Some(&true),
        "read, still"
    );
    assert_eq!(count(&h, "Delete…"), 1);

    // A novel's volume.
    let tide = crate::browse::Media {
        id: 40101,
        kind: MediaKind::Novel,
        english: Some("Night Tide".into()),
        format: Some("NOVEL".into()),
        ..Default::default()
    };
    let folder = book_with(&mut h, tide, &[], &["Night Tide v03.epub"]);
    send(
        &mut h,
        [act(Action::Manga(MangaAction::AskDelete {
            id: 40101,
            key: "v3".into(),
        }))],
    );
    assert!(shows(&h, "Delete volume 3 of Night Tide?"));
    click(&mut h, "Delete");
    assert_eq!(
        status_of(&h).as_deref(),
        Some("Deleted volume 3 of Night Tide")
    );
    assert!(!folder.join("Night Tide v03.epub").exists());
    assert!(folder.exists(), "its folder stays");
}

/// Storage (the sidebar's): everything kept here, a row each with its
/// size and when it was last watched (read, played); biggest first, or
/// untouched longest. Deleting one (asked first) takes what it has here
/// and nothing else: it stays in its library, with what's been watched.
/// Not while it's playing, nor while it's still downloading.
#[test]
fn storage_lists_whats_kept_and_deletes_it() {
    use crate::app::storage_ui::{Held, StorageAction};
    let _net = Nowhere::new();
    let (base, out) = dir("storage");
    let mut h = app_harness(base.path());
    engine_settled(&mut h);
    set_size(1440.0, 1600.0);
    h.app.settings.manga_dir = base.path().join("Manga");
    let day = 86_400;
    let now = chrono::Utc::now().timestamp();

    // A series watched today; another, bigger, added a year ago and
    // never watched.
    const LAMP: u64 = 990_201;
    const TIDE: u64 = 990_202;
    let lamp = series_with(
        &mut h,
        LAMP,
        "Lamp Street",
        &["Lamp Street - 01.mkv", "Lamp Street - 02.mkv"],
    );
    h.app.save_watch(LAMP, 1, 1400.0, 1420.0, true);
    let tide = series_with(&mut h, TIDE, "Night Tide", &[]);
    std::fs::create_dir_all(&tide).unwrap();
    std::fs::write(tide.join("Night Tide - 01.mkv"), vec![0u8; 50_000]).unwrap();
    h.app.library.find_mut(TIDE).unwrap().added = now - 400 * day;
    // A manga added half a year ago, never read.
    let ink = crate::browse::Media {
        id: 30201,
        english: Some("Ink Road".into()),
        ..Default::default()
    };
    let ink = book_with(&mut h, ink, &[1, 2], &[]);
    h.app.manga.library.find_mut(30201).unwrap().added = now - 200 * day;
    // A visual novel's game and an extra, played a month ago.
    let vn = crate::vn::vndb::Vn {
        id: 4201,
        title: "Wisteria Gate".into(),
        ..Default::default()
    };
    let root = h.app.vn_root();
    let gate = h.app.vn.library.add(&vn, vec![], &root).folder.clone();
    std::fs::create_dir_all(gate.join("Game")).unwrap();
    std::fs::write(gate.join("Game/gate.exe"), vec![0u8; 20_000]).unwrap();
    std::fs::create_dir_all(gate.join("Extras/Soundtrack")).unwrap();
    std::fs::write(gate.join("Extras/Soundtrack/01.mp3"), vec![0u8; 100]).unwrap();
    {
        let e = h.app.vn.library.find_mut(4201).unwrap();
        e.installed = Some(crate::vn::library::Installed {
            dir: gate.join("Game"),
            exe: "gate.exe".into(),
            ..Default::default()
        });
        e.last_played = now - 30 * day;
    }

    click(&mut h, "Storage");
    wait_until(
        &mut h,
        "what's kept here, measured",
        |g| matches!(&g.app.page, Page::Storage(sp) if sp.kept.is_some()),
    );
    let order = |g: &Gui| -> Vec<String> {
        match &g.app.page {
            Page::Storage(sp) => sp.shown().iter().map(|k| k.title.clone()).collect(),
            _ => Vec::new(),
        }
    };
    assert_eq!(
        order(&h),
        ["Night Tide", "Wisteria Gate", "Ink Road", "Lamp Street"],
        "biggest first"
    );
    for said in [
        "1 episode",
        "2 episodes",
        "2 chapters",
        "game and 1 extra",
        "Added a year ago, never watched",
        "Last played 4 weeks ago",
        "Added 6 months ago, never read",
        "Last watched today",
    ] {
        assert!(shows(&h, said), "the page says {said}");
    }
    assert!(shows_containing(&h, "used by 4 items"));
    save(&h, &out, "1-biggest");

    click(&mut h, "Least recently used");
    assert_eq!(
        order(&h),
        ["Night Tide", "Ink Road", "Wisteria Gate", "Lamp Street"],
        "untouched longest first"
    );
    // One kind at a time (its chip's; the sidebar's "Manga" switches
    // the library's kind).
    let kind = |k| act(Action::Storage(StorageAction::Kind(k)));
    send(&mut h, [kind(Some(crate::media::MediaKind::Manga))]);
    assert_eq!(order(&h), ["Ink Road"]);
    send(&mut h, [kind(None)]);
    click(&mut h, "Largest first");

    // Lamp Street's two episodes: asked first, then gone; it stays in the
    // library, watched.
    click_nth(&mut h, "Delete…", 3);
    assert!(shows(&h, "Delete Lamp Street's files?"));
    assert!(shows_containing(&h, "2 episodes, 14 B"));
    assert!(shows_containing(&h, "It stays in your library"));
    save(&h, &out, "2-asked");
    click(&mut h, "Delete");
    assert_eq!(
        status_of(&h).as_deref(),
        Some("Deleted Lamp Street's files (14 B). It's still in your library")
    );
    assert!(!lamp.join("Lamp Street - 01.mkv").exists());
    assert!(lamp.is_dir(), "its folder stays");
    let s = h.app.library.find(LAMP).expect("still in the library");
    assert!(s.watched.get(&1).is_some_and(|w| w.done), "watched, still");
    wait_until(&mut h, "measured again", |g| {
        !order(g).contains(&"Lamp Street".to_owned())
    });
    save(&h, &out, "3-deleted");

    // Something new kept meanwhile: Storage pressed again measures again
    // (its order and kind as they were).
    click(&mut h, "Least recently used");
    std::fs::write(lamp.join("Lamp Street - 03.mkv"), b"episode").unwrap();
    click(&mut h, "Storage");
    wait_until(&mut h, "measured again", |g| {
        order(g).contains(&"Lamp Street".to_owned())
    });
    assert!(
        matches!(&h.app.page, Page::Storage(sp) if sp.sort == crate::app::storage_ui::Sort::Untouched)
    );
    assert!(shows(&h, "1 episode") && shows(&h, "Last watched today"));
    click(&mut h, "Largest first");

    // Not while it's still downloading: asked before, it's refused when
    // the time comes.
    h.app.vn.steam_downloads.insert(4201);
    send(
        &mut h,
        [act(Action::Storage(StorageAction::Delete(Held::Vn(4201))))],
    );
    assert!(gate.join("Game/gate.exe").exists());
    assert!(
        status_of(&h).is_some_and(|s| s.starts_with("This is still downloading")),
        "{:?}",
        status_of(&h)
    );
    h.app.vn.steam_downloads.remove(&4201);

    // The visual novel's game and extras: it stays, no longer downloaded.
    send(
        &mut h,
        [act(Action::Storage(StorageAction::AskDelete(Held::Vn(
            4201,
        ))))],
    );
    assert!(shows(&h, "Delete Wisteria Gate's files?"));
    click(&mut h, "Delete");
    assert!(!gate.join("Game").exists() && !gate.join("Extras").exists());
    let e = h.app.vn.library.find(4201).expect("still in the library");
    assert!(e.installed.is_none());
    assert_eq!(e.last_played, now - 30 * day, "played, still");

    // Not while it's playing.
    h.app.playing = Some((TIDE, 1));
    send(
        &mut h,
        [act(Action::Storage(StorageAction::AskDelete(Held::Anime(
            TIDE,
        ))))],
    );
    assert!(h.app.confirm_delete.is_none());
    assert_eq!(
        status_of(&h).as_deref(),
        Some("This is playing. Close the player first")
    );
    assert!(tide.join("Night Tide - 01.mkv").exists());
    h.app.playing = None;
    assert!(ink.join("Ink Road - Ch. 001.cbz").exists());

    // Open: its page, whatever kind the library shows.
    let show = |held| act(Action::Storage(StorageAction::Show(held)));
    send(&mut h, [show(Held::Book(30201))]);
    assert!(matches!(&h.app.page, Page::Manga(mp) if mp.media.id == 30201));
    send(&mut h, [show(Held::Vn(4201))]);
    assert!(matches!(&h.app.page, Page::Vn(p) if p.vn.id == 4201));
    send(&mut h, [show(Held::Anime(TIDE))]);
    assert!(matches!(&h.app.page, Page::Anime(ap) if ap.anime.anilist_id == TIDE));
}

/// Storage lists what both libraries have here, whichever is shown: the
/// offline copies saved while your servers' was, in this computer's, and
/// this computer's episodes in your servers'; and copies neither knows of
/// any more. Deleting one there leaves the other library's alone, as
/// removing a series does.
#[test]
fn storage_lists_what_the_other_library_has_here() {
    use crate::app::servers_ui::ServersAction;
    use crate::app::storage_ui::{Held, StorageAction};
    use crate::library::{ArrRef, Remote};
    use crate::servers::LibraryMode;
    const LAMP: u64 = 990_211;
    const TIDE: u64 = 990_212;
    let _net = Nowhere::new();
    let (base, out) = dir("storage-both");
    let mut h = app_harness(base.path());
    engine_settled(&mut h);
    set_size(1440.0, 1200.0);
    let mode = |m| act(Action::Servers(ServersAction::SetMode(m)));
    let storage = |a| act(Action::Storage(a));
    let rows = |g: &Gui| -> Vec<(String, String)> {
        match &g.app.page {
            Page::Storage(sp) if !sp.measuring => (sp.shown().iter())
                .map(|k| (k.title.clone(), k.what.clone()))
                .collect(),
            _ => Vec::new(),
        }
    };
    let row = |title: &str, what: &str| (title.to_owned(), what.to_owned());

    // On your servers: two episodes of Lamp Street saved to watch offline,
    // one watched.
    send(&mut h, [mode(LibraryMode::Servers)]);
    series_with(&mut h, LAMP, "Lamp Street", &[]);
    let copies = h.app.offline_dir("Lamp Street");
    std::fs::create_dir_all(&copies).unwrap();
    let s = h.app.library.find_mut(LAMP).unwrap();
    s.folder = Default::default();
    s.remote = Some(Remote {
        arr: ArrRef::Radarr { id: 1, tmdb: 1 },
        path: "/tv/lamp".into(),
        slug: "lamp".into(),
        monitored: true,
        jellyfin: None,
        episodes: Default::default(),
    });
    for n in [1, 2] {
        let copy = copies.join(format!("Lamp Street - 0{n}.mkv"));
        std::fs::write(&copy, vec![0u8; 20_000]).unwrap();
        s.offline.insert(n, copy);
    }
    h.app.save_watch(LAMP, 1, 1400.0, 1420.0, true);

    // On this computer: Night Tide, and Lamp Street again.
    send(&mut h, [mode(LibraryMode::Local)]);
    let tide = series_with(&mut h, TIDE, "Night Tide", &["Night Tide - 01.mkv"]);
    series_with(&mut h, LAMP, "Lamp Street", &["Lamp Street - 01.mkv"]);
    // Copies of something taken off the servers since.
    let left = h.app.offline_dir("Wisteria Gate");
    std::fs::create_dir_all(&left).unwrap();
    std::fs::write(left.join("Wisteria Gate - 01.mkv"), vec![0u8; 9_000]).unwrap();

    send(&mut h, [storage(StorageAction::Open)]);
    wait_until(&mut h, "both measured", |g| rows(g).len() == 4);
    assert_eq!(
        rows(&h)[..2],
        [
            row("Lamp Street", "2 offline copies from your servers"),
            row("Wisteria Gate", "1 offline copy"),
        ]
    );
    for local in ["Lamp Street", "Night Tide"] {
        assert!(rows(&h).contains(&row(local, "1 episode")), "{local}");
    }
    assert!(shows(&h, "Last watched today"), "on the servers' library");
    // Each played from here: the copies from the one after what's watched.
    // (This library's own, once its episodes are counted.)
    assert!(shows(&h, "▶ Play episode 2") && shows(&h, "▶ Play"));
    wait_until(&mut h, "its episodes counted", |g| {
        shows(g, "▶ Play episode 1")
    });
    save(&h, &out, "1-local");

    // Taken out of this computer's library: the servers' copies stay.
    h.app.remove_series(LAMP);
    assert!(h.app.library.find(LAMP).is_none());
    assert!(copies.join("Lamp Street - 01.mkv").exists());

    // Its page opens, though this library hasn't got it.
    send(
        &mut h,
        [storage(StorageAction::Show(Held::Elsewhere(LAMP)))],
    );
    assert!(matches!(&h.app.page, Page::Anime(ap) if ap.anime.anilist_id == LAMP));

    // Deleted: gone, and the servers' library knows (still watched).
    send(&mut h, [storage(StorageAction::Open)]);
    wait_until(&mut h, "measured again", |g| rows(g).len() == 3);
    send(
        &mut h,
        [storage(StorageAction::AskDelete(Held::Elsewhere(LAMP)))],
    );
    assert!(shows(&h, "Delete Lamp Street's files?"));
    assert!(shows_containing(&h, "The copies on your server"));
    save(&h, &out, "2-asked");
    click(&mut h, "Delete");
    assert!(!copies.join("Lamp Street - 01.mkv").exists());
    let servers = h.app.other_library();
    let s = servers.find(LAMP).expect("still in the servers' library");
    assert!(s.offline.is_empty());
    assert!(s.watched.get(&1).is_some_and(|w| w.done));
    assert!(tide.join("Night Tide - 01.mkv").exists());

    // Copies nothing knows of: gone, with their folder.
    let copies_left = Held::Copies(left.clone());
    send(&mut h, [storage(StorageAction::AskDelete(copies_left))]);
    assert!(shows_containing(&h, "no longer in your library"));
    click(&mut h, "Delete");
    assert!(!left.exists());

    // The other way round: this computer's episodes, with the servers'
    // library shown.
    send(&mut h, [mode(LibraryMode::Servers)]);
    send(&mut h, [storage(StorageAction::Open)]);
    wait_until(&mut h, "measured in servers mode", |g| rows(g).len() == 1);
    assert_eq!(
        rows(&h),
        [row("Night Tide", "1 episode in your local library")]
    );
}

/// Deleting what you've finished, once it's turned on (Settings): an
/// episode watched to its end goes once the player's let go of it; a
/// chapter read to its end once the reader's on to the next; a novel's
/// volume once it's read through. Part watched, or with it off: they stay.
#[test]
fn deletes_what_you_have_finished_once_asked_to() {
    use crate::app::novel_reader_ui::NovelAction;
    use crate::app::reader_ui::ReaderAction;
    use crate::media::MediaKind;
    const LAMP: u64 = 990_201;
    let _net = Nowhere::new();
    let (base, out) = dir("delete-finished");
    let mut h = app_harness(base.path());
    engine_settled(&mut h);
    h.app.settings.manga_dir = base.path().join("Manga");
    let folder = series_with(
        &mut h,
        LAMP,
        "Lamp Street",
        &[
            "Lamp Street - 01.mkv",
            "Lamp Street - 02.mkv",
            "Lamp Street - 03.mkv",
            "Lamp Street - 04.mkv",
        ],
    );
    let here = |n: u32| folder.join(format!("Lamp Street - 0{n}.mkv")).exists();

    // Off (as it starts): watched to its end, it stays.
    assert!(!h.app.settings.delete_finished);
    h.app.save_watch(LAMP, 1, 1400.0, 1420.0, true);
    h.app.duties();
    assert!(here(1));

    // Turned on in Settings.
    h.app.page = Page::Settings;
    click(
        &mut h,
        "Delete episodes, chapters and volumes after you finish them",
    );
    assert!(h.app.settings.delete_finished);
    save(&h, &out, "1-settings");

    // Watched to its end while the player has it: not yet.
    h.app.playing = Some((LAMP, 2));
    h.app.save_watch(LAMP, 2, 1400.0, 1420.0, true);
    h.app.save_watch(LAMP, 3, 300.0, 1420.0, false);
    h.app.duties();
    assert!(here(2), "the player still has it");
    // The player closed: it goes; the one part watched stays.
    h.app.playing = None;
    h.app.duties();
    assert!(!here(2));
    assert!(here(1) && here(3));
    assert_eq!(
        status_of(&h).as_deref(),
        Some("Deleted episode 2 of Lamp Street (finished)")
    );

    // Until the torrents from before are loaded, it may be one of theirs:
    // it waits.
    let engine = std::mem::replace(&mut h.app.engine, EngineState::Starting);
    let ask = Action::AskDeleteEpisode {
        id: LAMP,
        episode: 4,
    };
    send(&mut h, [act(ask)]);
    assert!(h.app.confirm_delete.is_none());
    h.app.save_watch(LAMP, 4, 1400.0, 1420.0, true);
    h.app.duties();
    assert!(here(4));
    h.app.engine = engine;
    h.app.duties();
    assert!(!here(4) && here(1) && here(3));

    // A manga's chapter, read to its last page: once the reader's on to
    // the next.
    let ink = crate::browse::Media {
        id: 30201,
        english: Some("Ink Road".into()),
        ..Default::default()
    };
    let books = book_with(&mut h, ink, &[1, 2], &[]);
    let chapter = |n: u32| books.join(format!("Ink Road - Ch. {n:03}.cbz"));
    let reader = |a: ReaderAction| act(Action::Reader(a));
    send(
        &mut h,
        [reader(ReaderAction::Open {
            id: 30201,
            key: "1".into(),
        })],
    );
    send(&mut h, [reader(ReaderAction::Turn(1))]);
    assert!(h.app.read_mark(30201, "1").is_some_and(|m| m.done));
    assert!(chapter(1).exists(), "the reader still has it");
    send(&mut h, [reader(ReaderAction::Next)]);
    let r = h.app.reader.reading.as_ref().expect("reading");
    assert_eq!(r.chapter.key(), "2");
    assert!(!chapter(1).exists());
    assert_eq!(
        status_of(&h).as_deref(),
        Some("Deleted chapter 1 of Ink Road (finished)")
    );
    // Closed on its first page: it stays.
    send(&mut h, [reader(ReaderAction::Close)]);
    assert!(chapter(2).exists());

    // A novel's volume, read through.
    let tide = crate::browse::Media {
        id: 40201,
        kind: MediaKind::Novel,
        english: Some("Night Tide".into()),
        format: Some("NOVEL".into()),
        ..Default::default()
    };
    let novel = book_with(&mut h, tide, &[], &["Night Tide v01.epub"]);
    send(
        &mut h,
        [reader(ReaderAction::Open {
            id: 40201,
            key: "v1".into(),
        })],
    );
    assert!(h.app.reader.novel.is_some(), "reading it");
    for _ in 0..10 {
        if h.app.reader.novel.is_none() {
            break;
        }
        send(&mut h, [reader(ReaderAction::Novel(NovelAction::Next))]);
    }
    assert!(!novel.join("Night Tide v01.epub").exists());
    assert_eq!(
        status_of(&h).as_deref(),
        Some("Deleted volume 1 of Night Tide (finished)")
    );

    // Turned off again: nothing more goes.
    h.app.settings.delete_finished = false;
    h.app.save_watch(LAMP, 3, 1400.0, 1420.0, true);
    h.app.duties();
    assert!(here(3));
}

/// The sites direct downloads come from, pointed nowhere while it's kept.
struct NoDirectDownloads;

impl NoDirectDownloads {
    fn new() -> Self {
        let nowhere = || "http://127.0.0.1:9".to_owned();
        *crate::reanime::BASE.lock().unwrap() = Some(nowhere());
        *crate::ddl::anipm::BASES.lock().unwrap() = Some((nowhere(), nowhere()));
        *crate::ddl::anizone::BASE.lock().unwrap() = Some(nowhere());
        NoDirectDownloads
    }
}

impl Drop for NoDirectDownloads {
    fn drop(&mut self) {
        *crate::reanime::BASE.lock().unwrap() = None;
        *crate::ddl::anipm::BASES.lock().unwrap() = None;
        *crate::ddl::anizone::BASE.lock().unwrap() = None;
    }
}

/// SeaDex's answer for "Night Tide" (AniList 2): a release on Nyaa (777).
fn night_tide_on_seadex(req: &crate::mock_http::Req) -> crate::mock_http::Resp {
    use serde_json::json;
    let filter = req.query().get("filter").cloned().unwrap_or_default();
    let items = match filter.contains("alID=2") || filter.contains("alID = 2") {
        true => json!([{"alID": 2, "notes": "", "expand": {"trs": [{
            "releaseGroup": "Lamps", "isBest": true, "dualAudio": false, "tracker": "Nyaa",
            "url": "https://nyaa.si/view/777", "infoHash": "a".repeat(40),
            "files": [{"length": 3000}]}]}}]),
        false => json!([]),
    };
    crate::mock_http::reply(200, json!({"items": items}))
}

/// Episodes saved from Jellyfin, with this computer's library shown: the
/// calendar, the show's page and the player's next episode have them, to
/// play rather than stream; and this computer's, with the servers' shown.
#[test]
fn the_other_librarys_episodes_play_here_too() {
    use crate::app::servers_ui::ServersAction;
    use crate::library::{ArrRef, Remote};
    use crate::servers::LibraryMode;
    let _net = Nowhere::new();
    let (base, out) = dir("other-librarys");
    let mut h = app_harness(base.path());
    engine_settled(&mut h);
    set_size(1440.0, 1200.0);
    let mode = |m| act(Action::Servers(ServersAction::SetMode(m)));

    send(&mut h, [mode(LibraryMode::Servers)]);
    series_with(&mut h, 1, "Lamp Street", &[]);
    let copies = h.app.offline_dir("Lamp Street");
    std::fs::create_dir_all(&copies).unwrap();
    let s = h.app.library.find_mut(1).unwrap();
    s.folder = Default::default();
    s.remote = Some(Remote {
        arr: ArrRef::Radarr { id: 1, tmdb: 1 },
        path: "/tv/lamp".into(),
        slug: "lamp".into(),
        monitored: true,
        jellyfin: None,
        episodes: Default::default(),
    });
    for n in [4, 5] {
        let copy = copies.join(format!("Lamp Street - 0{n}.mkv"));
        std::fs::write(&copy, vec![0u8; 20_000]).unwrap();
        s.offline.insert(n, copy);
    }
    h.app.library.save_or_warn();

    send(&mut h, [mode(LibraryMode::Local)]);
    let (past, _) = crate::app::calendar_ui::pretend_calendars(&mut h.app, base.path());
    let folder = h.app.library_dir().join("Lamp Street");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("Lamp Street - 03.mkv"), vec![0u8; 9_000]).unwrap();
    let s = h.app.library.find_mut(1).unwrap();
    (s.folder, s.english) = (folder, Some("Lamp Street".into()));
    s.episodes = Some(12);
    h.app.library.save_or_warn();
    h.app.calendar.week = past;
    click(&mut h, "Calendar");
    // (Night Tide's is nowhere here.)
    wait_until(&mut h, "all three here", |g| count(g, "▶ Play") == 3);
    assert_eq!((count(&h, "▶ Stream"), count(&h, "↓ Download")), (1, 1));
    save(&h, &out, "1-calendar");

    // Next and previous go through both libraries'.
    assert_eq!(h.neighbour_of(1, 3, true), Some(4));
    assert_eq!(h.neighbour_of(1, 5, false), Some(4));
    let fourth = copies.join("Lamp Street - 04.mkv");
    assert_eq!(h.app.play_others(1, 4), Some(fourth.clone()));
    // Left part way: in both.
    h.app.save_watch(1, 4, 600.0, 1420.0, false);
    assert_eq!(h.app.library.find(1).unwrap().watched[&4].position, 600.0);
    let servers = h.app.other_library();
    assert_eq!(servers.find(1).unwrap().watched[&4].position, 600.0);
    redraw(&mut h);
    assert!(shows(&h, "▶ Resume"));

    // Its page: the same.
    send(&mut h, [act(Action::OpenSeries(1))]);
    wait_until(&mut h, "its episodes", |g| {
        count(g, "Saved from Jellyfin") == 2
    });
    // (The fifth's watched, as the lists say.)
    assert!(shows(&h, "▶ Resume") && shows(&h, "✓ Watched"));
    assert!(shows_containing(&h, "1 of 12 in your library"));
    assert!(shows_containing(&h, "2 saved from Jellyfin"));
    save(&h, &out, "2-page");

    // Finished: never deleted as this library's own.
    h.app.settings.delete_finished = true;
    h.app.save_watch(1, 4, 1415.0, 1420.0, true);
    send(&mut h, [Message::Tick, Message::Tick]);
    assert!(fourth.exists(), "it's the other library's");

    // With the servers' library shown, this computer's third.
    send(&mut h, [mode(LibraryMode::Servers)]);
    wait_until(&mut h, "this computer's", |g| g.app.others_have(1, 3));
    send(&mut h, [act(Action::OpenSeries(1))]);
    wait_until(&mut h, "said on its page", |g| {
        shows(g, "In your local library")
    });
    assert!(shows_containing(&h, "0 of 3 on your servers"));
    assert!(shows_containing(&h, "1 in your local library"));
    save(&h, &out, "3-servers");
}

/// Episodes downloaded from the calendar, their shows' pages never opened:
/// one from SeaDex's release (that episode alone), one from Nyaa's (not on
/// SeaDex); then played from there. One nobody has yet says so, and can be
/// tried again. A show on neither list streams from there too.
#[test]
fn plays_and_downloads_episodes_from_the_calendar() {
    let _nowhere = Nowhere::new();
    use crate::debrid::jobs::tests::make_torrent;
    use crate::mock_http::{Resp, mock, reply};
    use crate::usenet::fake::{FakeProvider, Options, upload};
    use crate::usenet::indexers::Indexers;
    use serde_json::json;

    let _direct = NoDirectDownloads::new();
    let rt = tokio::runtime::Runtime::new().unwrap();
    let (base, out) = dir("calendar-plays");
    let base = base.path();
    let video = |by: usize| -> Vec<u8> { (0..60_000).map(|n| ((n * by) % 251) as u8).collect() };
    let tide: Vec<(String, Vec<u8>)> = (1..=3)
        .map(|n| (format!("Night Tide - 0{n}.mkv"), video(n + 4)))
        .collect();
    let lamp = "[Lamps] Lamp Street - 05 [1080p].mkv";
    let posted: Vec<(&str, &[u8])> =
        (tide.iter().map(|(n, d)| (n.as_str(), d.as_slice()))).collect();
    let (first, second) = (video(9), video(11));
    let ups = [
        upload("tide", &posted, 40_000, 8192, 6),
        upload("lamp", &[(lamp, &first)], 40_000, 8192, 6),
    ];
    assert_ne!(first, second);
    let sizes: Vec<(&str, u64)> = tide.iter().map(|(n, _)| (n.as_str(), 60_000)).collect();
    let torrents = [
        make_torrent("[Lamps] Night Tide S01", &sizes),
        make_torrent(lamp, &[(lamp, 60_000)]),
    ];
    let hashes = torrents
        .each_ref()
        .map(|t| crate::engine::info_hash_of(t).unwrap());
    let mut articles = ups[0].articles.clone();
    articles.extend(ups[1].articles.clone());
    let fake = rt.block_on(FakeProvider::start(articles, Options::default()));
    let nzbs = ups.each_ref().map(|u| u.nzb().into_bytes());
    let at = Arc::new(std::sync::Mutex::new(String::new()));
    let server = {
        let (hashes, at) = (hashes.clone(), at.clone());
        rt.block_on(mock(move |req| {
            let path = req.target.split('?').next().unwrap().to_owned();
            let url = at.lock().unwrap().clone();
            match path.as_str() {
                p if p.starts_with("/seadex") => night_tide_on_seadex(req),
                p if p.starts_with("/nyaa") => Resp::html(
                    200,
                    &format!(
                        r#"<rss xmlns:nyaa="https://nyaa.si/xmlns/nyaa" version="2.0"><channel>
                        <item><title>{}</title><guid>https://nyaa.si/view/905</guid>
                        <nyaa:seeders>40</nyaa:seeders><nyaa:infoHash>{}</nyaa:infoHash>
                        <nyaa:size>60 KiB</nyaa:size><nyaa:trusted>Yes</nyaa:trusted>
                        <nyaa:remake>No</nyaa:remake></item></channel></rss>"#,
                        lamp.replace(".mkv", ""),
                        hashes[1]
                    ),
                ),
                "/download/777.torrent" => Resp::binary(200, torrents[0].clone()),
                "/download/905.torrent" => Resp::binary(200, torrents[1].clone()),
                "/at/json" => match hashes.iter().position(|h| *h == req.query()["btih"]) {
                    Some(i) => reply(
                        200,
                        json!({"info_hash": hashes[i], "status": "complete",
                            "nzb_url": format!("{url}/at/nzb/{i}")}),
                    ),
                    None => reply(200, json!({})),
                },
                p if p.starts_with("/at/nzb/") => {
                    Resp::binary(200, nzbs[p[8..].parse::<usize>().unwrap()].clone())
                }
                _ => reply(404, json!({})),
            }
        }))
    };
    *at.lock().unwrap() = server.clone();
    *crate::seadex::SEADEX_BASE.lock().unwrap() = Some(format!("{server}/seadex"));
    *crate::nyaa::SEARCH_BASE.lock().unwrap() = Some(format!("{server}/nyaa"));
    *crate::nyaa::DOWNLOAD_BASE.lock().unwrap() = Some(server.clone());
    let mut usenet = crate::usenet::Config::default();
    usenet.add(fake.provider("Fake News"));
    let state = base.join("state");
    usenet.save(&state.join("usenet.json")).unwrap();

    let mut h = app_harness(base);
    h.app.usenet.use_indexers_for_test(Indexers::with_bases(
        reqwest::Client::new(),
        &format!("{server}/at"),
        &format!("{server}/tk"),
        &format!("{server}/tks"),
    ));
    set_size(1440.0, 1200.0);
    let (past, ahead) = crate::app::calendar_ui::pretend_calendars(&mut h.app, base);
    let street = h.app.library_dir().join("Lamp Street");
    h.app.library.find_mut(1).unwrap().folder = street.clone();
    h.app.calendar.week = past;
    click(&mut h, "Calendar");
    assert_eq!(count(&h, "▶ Stream"), 4);
    assert_eq!(count(&h, "↓ Download"), 4);
    save(&h, &out, "1-episodes");

    // Lamp Street's fifth: not on SeaDex, so from Nyaa. (Its third nobody
    // has.)
    click_nth(&mut h, "↓ Download", 2);
    assert!(shows(&h, "Finding a release…"));
    assert_eq!(count(&h, "↓ Download"), 3);
    // (Until it's off the list of downloads and filed, not only on disk: what
    // it says then would come late, in place of what's asked about next.)
    let filed = |g: &Gui| g.app.usenet.manager.views().is_empty() && !g.app.filing_downloads();
    wait_until(&mut h, "Lamp Street's fifth, here", |g| {
        g.app.on_disk(1).contains(&5) && shows(g, "▶ Play") && filed(g)
    });
    assert!(std::fs::read(street.join(lamp)).unwrap() == first);
    assert!(matches!(h.app.page, Page::Calendar), "still there");

    // Night Tide's third: SeaDex's release, just that episode; into the
    // library, as from its page.
    assert!(h.app.library.find(2).is_none());
    click_nth(&mut h, "↓ Download", 2);
    wait_until(&mut h, "Night Tide's third, here", |g| {
        g.app.on_disk(2).contains(&3) && count(g, "▶ Play") == 2 && filed(g)
    });
    let s = h.app.library.find(2).expect("in the library");
    assert!(std::fs::read(s.folder.join(&tide[2].0)).unwrap() == tide[2].1);
    assert!(
        !s.folder.join(&tide[0].0).exists(),
        "only the one asked for"
    );
    save(&h, &out, "2-downloaded");

    // One nobody has yet.
    click_nth(&mut h, "↓ Download", 0);
    wait_until(&mut h, "nobody has it", |g| shows(g, "Couldn't download"));
    assert_eq!(
        status_of(&h).as_deref(),
        Some("Couldn't download episode 3 of Lamp Street: no release has it yet. Try again later")
    );
    assert!(shows(&h, "↻ Try again") && count(&h, "↓ Download") == 1);
    save(&h, &out, "3-not-out-there");

    // Streamed from there: a show on no list goes into the library, for its
    // progress.
    assert!(h.app.library.find(3).is_none());
    assert!(h.app.playable_task(3, 1).is_some(), "the sites are asked");
    assert!(h.app.add_to_library_to_watch(3));
    assert_eq!(h.app.library.find(3).unwrap().title(), "Paper Moon");

    // What's still to air has neither.
    h.app.calendar.week = ahead;
    redraw(&mut h);
    assert!(shows(&h, "Upcoming"));
    assert!(!shows(&h, "▶ Stream") && !shows(&h, "↓ Download"));

    // A phone's width: the same, a day at a time.
    h.app.calendar.week = past;
    set_size(412.0, 900.0);
    super::style::set_width(412.0);
    h.cal_day = Some(past + chrono::Days::new(2));
    redraw(&mut h);
    let drawn = count(&h, "▶ Play") == 2;
    save(&h, &out, "4-phone");
    set_size(1440.0, 900.0);
    super::style::set_width(1440.0);
    assert!(drawn, "both episodes here play");
}

/// On your servers: what Jellyfin has plays (or is saved offline); what
/// Sonarr knows of is searched for; and an episode it doesn't is found, its
/// release handed to it.
#[test]
fn calendar_downloads_go_to_sonarr_on_your_servers() {
    let _nowhere = Nowhere::new();
    use crate::app::servers_ui::ServersAction;
    use crate::library::{ArrRef, NewSeries, Remote, RemoteEpisode};
    use crate::mock_http::{Resp, mock, reply};
    use crate::servers::LibraryMode;
    use serde_json::{Value, json};

    let _direct = NoDirectDownloads::new();
    let rt = tokio::runtime::Runtime::new().unwrap();
    let (base, out) = dir("calendar-servers");
    let base = base.path();
    let torrent = crate::debrid::jobs::tests::make_torrent(
        "[Lamps] Night Tide S01",
        &[("Night Tide - 02.mkv", 1000), ("Night Tide - 03.mkv", 1000)],
    );
    let pushed: Arc<std::sync::Mutex<Vec<Value>>> = Arc::default();
    let log = pushed.clone();
    let server = rt.block_on(mock(move |req| {
        let path = req.target.split('?').next().unwrap().to_owned();
        match path.as_str() {
            p if p.starts_with("/seadex") => night_tide_on_seadex(req),
            "/download/777.torrent" => Resp::binary(200, torrent.clone()),
            "/sonarr/api/v3/release/push" => {
                let body = serde_json::from_slice(&req.body).unwrap();
                log.lock().unwrap().push(body);
                reply(200, json!([{"approved": true, "rejections": []}]))
            }
            _ => reply(404, json!({})),
        }
    }));
    *crate::seadex::SEADEX_BASE.lock().unwrap() = Some(format!("{server}/seadex"));
    *crate::nyaa::DOWNLOAD_BASE.lock().unwrap() = Some(server.clone());

    let mut h = app_harness(base);
    let (past, _) = crate::app::calendar_ui::pretend_calendars(&mut h.app, base);
    let mode = ServersAction::SetMode(LibraryMode::Servers);
    send(&mut h, [act(Action::Servers(mode))]);
    let sonarr = &mut h.app.servers.config.sonarr;
    sonarr.url = format!("{server}/sonarr");
    sonarr.api_key = "key".into();
    let known = |n: u64, jellyfin: Option<&str>| RemoteEpisode {
        arr_id: Some(n),
        file: jellyfin.map(|_| (format!("{n}.mkv"), 1000)),
        jellyfin: jellyfin.map(str::to_owned),
        ..Default::default()
    };
    // Lamp Street: 3 in Jellyfin, 4 and 5 known to Sonarr; Night Tide's
    // third not known to it yet.
    let shows_there = [
        (
            1,
            "Lamp Street",
            vec![
                (3, known(3, Some("j3"))),
                (4, known(4, None)),
                (5, known(5, None)),
            ],
        ),
        (2, "Night Tide", vec![]),
    ];
    for (id, title, episodes) in shows_there {
        let new = NewSeries {
            anilist_id: id,
            english: Some(title.into()),
            episodes: Some(12),
            ..Default::default()
        };
        let root = h.app.library_dir();
        h.app.library.add(&new, &root);
        h.app.library.find_mut(id).unwrap().remote = Some(Remote {
            arr: ArrRef::Sonarr {
                id,
                tvdb: id,
                season: 1,
                offset: 0,
            },
            path: "/tv".into(),
            slug: "x".into(),
            monitored: true,
            jellyfin: None,
            episodes: episodes.into_iter().collect(),
        });
    }
    h.app.calendar.week = past;
    send(&mut h, [act(Action::GoCalendar)]);
    h.app.pages.last_stats = None;
    send(&mut h, [Message::Tick]);
    assert_eq!(count(&h, "▶ Play"), 1);
    assert_eq!(count(&h, "↓ Save offline"), 1);
    assert_eq!(count(&h, "⌕ Search"), 2);
    assert!(!shows(&h, "▶ Stream"), "your servers stream it");
    assert_eq!(count(&h, "↓ Download"), 1);
    save(&h, &out, "1-servers");
    click(&mut h, "↓ Download");
    wait_until(&mut h, "handed to Sonarr", |_| {
        !pushed.lock().unwrap().is_empty()
    });
    let sent = pushed.lock().unwrap()[0].clone();
    assert_eq!(sent["title"], "[Lamps] Night Tide S01");
    assert_eq!(
        sent["downloadUrl"],
        format!("{server}/download/777.torrent")
    );
    wait_until(&mut h, "it says so", |g| {
        (g.app.status.as_ref()).is_some_and(|s| s.text == "Sonarr is downloading it")
    });
}

/// Chapters read and saved from the calendar, and games played and
/// downloaded, as their pages would.
#[test]
fn reads_saves_and_plays_from_the_calendar() {
    let _nowhere = Nowhere::new();
    use crate::app::reader_ui::ReaderAction;
    let (base, out) = dir("calendar-reads");
    let mut h = app_harness(base.path());
    let (past, _) = crate::app::calendar_ui::pretend_calendars(&mut h.app, base.path());
    h.app.calendar.week = past;
    h.app.settings.kind = crate::media::MediaKind::Manga;
    send(&mut h, [act(Action::GoCalendar)]);
    // Chapter 8 by itself (read); 9 and 10 together, 10 not read.
    assert!(shows(&h, "▶ Read") && shows(&h, "↓ Save"));
    assert!(shows(&h, "▶ Read Ch 10") && shows(&h, "↓ Save 2"));
    save(&h, &out, "1-manga");
    click(&mut h, "▶ Read Ch 10");
    let r = h.app.reader.reading.as_ref().expect("the reader's open");
    assert_eq!((r.id, r.chapter.key()), (30, "10".to_owned()));
    send(&mut h, [act(Action::Reader(ReaderAction::Close))]);
    assert!(matches!(h.app.page, Page::Calendar), "back on it");
    // Both saved; then here, one's file in its folder.
    click(&mut h, "↓ Save 2");
    assert_eq!(h.app.manga.jobs.views().len(), 2);
    assert!(!shows(&h, "↓ Save 2"));
    for j in h.app.manga.jobs.views() {
        h.app.manga.jobs.remove(j.job.id, true);
    }
    let folder = h.app.manga.library.find(30).unwrap().folder.clone();
    std::fs::create_dir_all(&folder).unwrap();
    crate::manga::files::write_cbz(
        &folder.join("Ink Road - Ch. 008.cbz"),
        &[(b"page".to_vec(), "png")],
        &crate::manga::files::ComicInfo {
            number: Some("8".into()),
            ..Default::default()
        },
    )
    .unwrap();
    h.app.manga.rescan(30, true);
    redraw(&mut h);
    assert!(shows(&h, "Saved") && !shows(&h, "↓ Save"));

    // Lamp Street, owned on Steam here: installed with it; once it's in
    // its folder, played.
    h.app.settings.kind = crate::media::MediaKind::VisualNovel;
    redraw(&mut h);
    assert!(!shows(&h, "▶ Play"), "nothing to play");
    let game = base.path().join("Lamp Street");
    let e = h.app.vn.library.find_mut(17).unwrap();
    e.installed = Some(crate::vn::library::Installed {
        dir: game.clone(),
        exe: "lamp.exe".into(),
        ..Default::default()
    });
    redraw(&mut h);
    assert_eq!(count(&h, "▶ Play"), 1);
    save(&h, &out, "2-vns");
}
