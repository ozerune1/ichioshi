//! The core, for a front end outside this crate's Rust: the phone app's web
//! UI (mobile/, through Tauri). The app runs on a thread of its own; the UI
//! asks it for the view (the page it's on and what's around it, as JSON)
//! and sends commands back, and is told when the view changes.
//!
//! A view's buttons and fields carry handles (`ui::Handles`): the action a
//! button does, or what a field sets, kept here until the UI uses it. So
//! the view says what's there and the core keeps what each thing does, as
//! the desktop GUI does with its messages.

mod browse;
mod calendar;
mod devices;
mod dialogs;
mod discussion;
mod downloads;
mod drive;
mod form;
mod library;
mod manage;
mod manga;
mod pages;
mod party;
mod play;
mod series;
mod settings;
mod ui;
mod view;
mod vn;

use std::path::PathBuf;
use std::sync::{Arc, mpsc};
use std::time::Duration;

use serde_json::Value;

use super::{App, Waker};

pub use view::Command;

/// Word to the UI: "changed" (ask for the view again), "play" (a video to
/// play, and where from).
pub(super) type Emit = Arc<dyn Fn(&str, Value) + Send + Sync>;

/// What the core's thread keeps besides the app.
struct Core {
    handles: ui::Handles,
    emit: Emit,
    rt: tokio::runtime::Handle,
}

type Looking = Box<dyn FnOnce(&App, &mut Core) + Send>;
type Changing = Box<dyn FnOnce(&mut App, &mut Core) + Send>;

enum Job {
    /// Look at the app (a view): changes nothing in it.
    Read(Looking),
    /// Change it (a command).
    Write(Changing),
    /// Change it, the view staying as it is (unless background work says
    /// otherwise): the watch party's poll.
    Quiet(Changing),
    /// Background work finished.
    Wake,
}

/// The running app.
#[derive(Clone)]
pub struct Bridge {
    jobs: mpsc::Sender<Job>,
}

impl Bridge {
    /// Start the app, its state in `state_dir`. `emit` tells the UI
    /// things: "changed" (ask for the view again), "play"; `open` opens
    /// links (the system's browser).
    pub fn start(
        state_dir: PathBuf,
        emit: impl Fn(&str, Value) + Send + Sync + 'static,
        open: impl Fn(&str) + Send + Sync + 'static,
    ) -> Self {
        let (jobs, inbox) = mpsc::channel::<Job>();
        let wake = jobs.clone();
        let emit: Emit = Arc::new(emit);
        std::thread::Builder::new()
            .name("ichioshi-core".into())
            .spawn(move || {
                let runtime = tokio::runtime::Builder::new_multi_thread()
                    .enable_all()
                    .build()
                    .expect("failed to start the tokio runtime");
                let waker = Waker::new(
                    move || {
                        let _ = wake.send(Job::Wake);
                    },
                    open,
                );
                let mut app = App::create(runtime.handle().clone(), state_dir, waker);
                let mut core = Core {
                    handles: ui::Handles::default(),
                    emit,
                    rt: runtime.handle().clone(),
                };
                let changed = |core: &Core| (core.emit)("changed", Value::Null);
                app.duties();
                loop {
                    let job = match inbox.recv_timeout(Duration::from_millis(500)) {
                        Ok(job) => Some(job),
                        // Progress (downloads) moves without messages.
                        Err(mpsc::RecvTimeoutError::Timeout) => None,
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    };
                    // A panic in one job is said, and the app carries on.
                    let ran =
                        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match job {
                            Some(Job::Read(f)) => f(&app, &mut core),
                            Some(Job::Write(f)) => {
                                f(&mut app, &mut core);
                                app.duties();
                                changed(&core);
                            }
                            Some(Job::Quiet(f)) => {
                                f(&mut app, &mut core);
                                app.duties();
                            }
                            Some(Job::Wake) => {
                                app.duties();
                                changed(&core);
                            }
                            None => {
                                app.duties();
                                if view::moving(&app) {
                                    changed(&core);
                                }
                            }
                        }));
                    if let Err(e) = ran {
                        let what = e
                            .downcast_ref::<String>()
                            .map(String::as_str)
                            .or_else(|| e.downcast_ref::<&str>().copied())
                            .unwrap_or("a panic");
                        tracing::error!("the core panicked: {what}");
                        app.set_error(format!("Something went wrong: {what}"));
                        changed(&core);
                    }
                }
                app.save_settings();
                app.shut_down();
            })
            .expect("failed to start the core's thread");
        Self { jobs }
    }

    /// A manga page, for the reader's "pages" addresses
    /// (`{token}~{n}`): page `n` of the chapter the core registered as
    /// `token` (nothing else is served), and what kind of image it is.
    pub async fn page(&self, path: &str) -> Result<(Vec<u8>, &'static str), String> {
        // The WebView percent-encodes what's in the address (a chapter
        // ID's "nh:" is "nh%3A").
        let path = percent_decoded(path);
        let (token, n) = path
            .trim_start_matches('/')
            .rsplit_once('~')
            .and_then(|(t, n)| Some((t.to_owned(), n.parse::<usize>().ok()?)))
            .ok_or("no such page")?;
        let store = self.read(|app, _| app.reader.store.clone()).await?;
        let bytes = store.get(&token, n).await.map_err(|e| format!("{e:#}"))?;
        let mime = crate::manga::pages::mime(&bytes).unwrap_or("application/octet-stream");
        Ok((bytes.to_vec(), mime))
    }

    async fn read<T: Send + 'static>(
        &self,
        f: impl FnOnce(&App, &mut Core) -> T + Send + 'static,
    ) -> Result<T, String> {
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.jobs
            .send(Job::Read(Box::new(move |app, core| {
                let _ = tx.send(f(app, core));
            })))
            .map_err(|_| "the app has stopped".to_owned())?;
        rx.await
            .map_err(|_| "the app couldn't show this".to_owned())
    }

    async fn write<T: Send + 'static>(
        &self,
        f: impl FnOnce(&mut App, &mut Core) -> T + Send + 'static,
    ) -> Result<T, String> {
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.jobs
            .send(Job::Write(Box::new(move |app, core| {
                let _ = tx.send(f(app, core));
            })))
            .map_err(|_| "the app has stopped".to_owned())?;
        rx.await.map_err(|_| "the app has stopped".to_owned())
    }

    /// What to show: the page, and what's around it.
    pub async fn view(&self) -> Result<Value, String> {
        self.read(|app, core| view::view(app, &mut core.handles))
            .await
    }

    /// The watch party and the phone's player: what the player's doing
    /// (PlayerPlugin's "partyState"), and what it's to do (see
    /// `play::party_poll`).
    pub async fn party(&self, player: Option<Value>) -> Result<Value, String> {
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.jobs
            .send(Job::Quiet(Box::new(move |app, core| {
                let _ = tx.send(play::party_poll(app, core, player));
            })))
            .map_err(|_| "the app has stopped".to_owned())?;
        rx.await.map_err(|_| "the app has stopped".to_owned())
    }

    /// Steam on the phone: how its downloads are going (the phone's say,
    /// when any are under way), and what to start or cancel. Polled by the
    /// phone app's own thread, so it carries on with the screen off.
    pub async fn steam(&self, state: Option<Value>) -> Result<Value, String> {
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.jobs
            .send(Job::Quiet(Box::new(move |app, _| {
                if let Some(s) = &state {
                    app.steam_phone_state(s);
                }
                let _ = tx.send(app.steam_phone_poll());
            })))
            .map_err(|_| "the app has stopped".to_owned())?;
        rx.await.map_err(|_| "the app has stopped".to_owned())
    }

    /// Steam's playtimes, as the phone's side asked Steam for them.
    pub async fn steam_playtime(&self, said: Value) -> Result<(), String> {
        self.jobs
            .send(Job::Quiet(Box::new(move |app, _| {
                app.steam_phone_playtime(&said)
            })))
            .map_err(|_| "the app has stopped".to_owned())
    }

    /// What's downloading (or uploading), for the phone's notification
    /// while the app's in the background: whether anything is, what to
    /// say, and how far along it all is (a percentage; -1: not known).
    pub async fn downloading(&self) -> Result<Value, String> {
        self.read(|app, _| downloading(app)).await
    }

    /// Do something (press a button, type into a field, go somewhere…).
    /// What it says back (`{"exit": true}`: back from the first page).
    pub async fn command(&self, command: Command) -> Result<Value, String> {
        self.write(move |app, core| view::command(app, core, command))
            .await
    }
}

/// What's downloading, for the downloads' service and its notification:
/// an upload to Google Drive counts too (`upload`: only that), so a
/// playlist of big episodes keeps going with Ichioshi out of sight.
fn downloading(app: &App) -> Value {
    let (count, fraction) = app.download_summary();
    let downloads = match count {
        1 => "1 download".to_owned(),
        n => format!("{n} downloads"),
    };
    let upload = drive::running(app);
    let (text, fraction) = match upload {
        Some(run) if count == 0 => (
            format!("{} to Google Drive", drive::uploading(run)),
            Some(run.progress),
        ),
        Some(_) => (format!("{downloads} · uploading to Google Drive"), fraction),
        None => (downloads, fraction),
    };
    serde_json::json!({
        "active": count > 0 || upload.is_some(),
        "upload": count == 0 && upload.is_some(),
        "text": text,
        "percent": fraction.map_or(-1, |f| (f * 100.0).floor() as i32),
    })
}

/// "%3A" is ":", and so on (what isn't a valid escape stays as it is).
fn percent_decoded(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && let Some(hex) = s.get(i + 1..i + 3)
            && let Ok(b) = u8::from_str_radix(hex, 16)
        {
            out.push(b);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// What the phone shows of an app (tests of what both apps do).
#[cfg(test)]
pub(crate) fn view_of(app: &super::App) -> Value {
    view::view(app, &mut ui::Handles::default())
}

#[cfg(test)]
mod page_tests {
    use super::Bridge;
    use crate::manga::pages::PageSrc;

    /// The reader's "pages" addresses serve a chapter's pages the core
    /// registered, and nothing else.
    #[test]
    fn serves_only_registered_pages() {
        let dir = tempfile::tempdir().unwrap();
        let png = dir.path().join("1.png");
        std::fs::write(&png, [0x89, b'P', b'N', b'G', 13, 10, 26, 10, 0, 0]).unwrap();
        let secret = dir.path().join("secret.txt");
        std::fs::write(&secret, "not a page").unwrap();
        let bridge = Bridge::start(dir.path().join("state"), |_, _| {}, |_| {});
        let rt = tokio::runtime::Runtime::new().unwrap();
        let png1 = png.clone();
        rt.block_on(async {
            bridge
                .read(move |app, _| {
                    app.reader.store.register("c1", vec![PageSrc::File(png1)]);
                })
                .await
                .unwrap();
            let (bytes, mime) = bridge.page("/c1~0").await.unwrap();
            assert_eq!((bytes.len(), mime), (10, "image/png"));
            // Another site's chapter: its ID in the address as the WebView
            // writes it (percent-encoded).
            let png2 = png.clone();
            bridge
                .read(move |app, _| {
                    app.reader
                        .store
                        .register("mp:/chapters/7-1/a", vec![PageSrc::File(png2)]);
                })
                .await
                .unwrap();
            let (bytes, _) = bridge.page("/mp%3A%2Fchapters%2F7-1%2Fa~0").await.unwrap();
            assert_eq!(bytes.len(), 10);
            for bad in [
                "/c1~1",
                "/c2~0",
                "/c1",
                "/c1~x",
                &secret.display().to_string(),
            ] {
                assert!(bridge.page(bad).await.is_err(), "{bad} served");
            }
        });
    }
}
