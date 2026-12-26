//! Copies of episodes on Jellyfin, kept on this computer to watch offline:
//! saved one at a time into `<library>/Offline/<series>/`, resuming where
//! a download stopped (tried again by itself when the connection drops);
//! played instead of the stream when they're there.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use super::{App, Msg};

/// Where an offline copy is getting to.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Saving {
    Waiting,
    Getting,
    Failed(String),
}

/// An episode being saved offline.
pub(super) struct OfflineJob {
    pub(super) id: u64,
    pub(super) anilist: u64,
    pub(super) episode: u32,
    pub(super) title: String,
    pub(super) state: Saving,
    /// Bytes so far, and of the whole file (once Jellyfin's said).
    pub(super) have: Arc<AtomicU64>,
    pub(super) len: Arc<AtomicU64>,
    /// Bytes a second.
    pub(super) speed: Arc<Mutex<f64>>,
    /// Why it's being tried again, and when (while it waits to).
    pub(super) note: Arc<Mutex<Option<String>>>,
    cancel: Arc<AtomicBool>,
}

impl OfflineJob {
    /// Why it's waiting to be tried again, and when (none: it isn't).
    pub(super) fn note(&self) -> Option<String> {
        self.note.lock().unwrap().clone()
    }

    pub(super) fn fraction(&self) -> f32 {
        let len = self.len.load(Ordering::Relaxed);
        if len == 0 {
            0.0
        } else {
            (self.have.load(Ordering::Relaxed) as f64 / len as f64).clamp(0.0, 1.0) as f32
        }
    }
}

#[derive(Default)]
pub(super) struct OfflineState {
    pub(super) jobs: Vec<OfflineJob>,
    next: u64,
}

#[derive(Clone, Debug)]
pub(super) enum OfflineAction {
    /// Save some of a series' episodes (empty: all of them that are on
    /// Jellyfin and not saved yet).
    Save {
        id: u64,
        episodes: Vec<u32>,
    },
    /// Stop saving one (its partial file stays, to resume).
    Cancel(u64),
    Retry(u64),
    /// Delete an episode's offline copy (the server keeps its own).
    Remove {
        id: u64,
        episode: u32,
    },
}

pub(super) enum OfflineMsg {
    Saved {
        job: u64,
        result: Result<PathBuf, String>,
    },
}

impl App {
    /// An episode's offline copy, if it's there.
    pub(super) fn offline_copy(&self, id: u64, episode: u32) -> Option<&PathBuf> {
        self.library
            .find(id)?
            .offline
            .get(&episode)
            .filter(|p| p.exists())
    }

    /// The episode's save, if one is queued or under way (or failed).
    pub(super) fn offline_job(&self, id: u64, episode: u32) -> Option<&OfflineJob> {
        self.offline
            .jobs
            .iter()
            .find(|j| j.anilist == id && j.episode == episode)
    }

    /// Whether a copy like this is being saved, or waits to be.
    pub(super) fn saving_offline(&self, like: impl Fn(&OfflineJob) -> bool) -> bool {
        (self.offline.jobs.iter()).any(|j| !matches!(j.state, Saving::Failed(_)) && like(j))
    }

    /// Where a series' offline copies go.
    pub(super) fn offline_dir(&self, title: &str) -> PathBuf {
        self.library_dir()
            .join("Offline")
            .join(crate::engine::sanitize_folder_name(title))
    }

    /// A series leaving the library: its offline saves stopped.
    pub(super) fn stop_offline(&mut self, id: u64) {
        self.offline.jobs.retain(|j| {
            if j.anilist == id {
                j.cancel.store(true, Ordering::Relaxed);
            }
            j.anilist != id
        });
        self.offline_tick();
    }

    pub(super) fn offline_action(&mut self, action: OfflineAction) {
        match action {
            OfflineAction::Save { id, episodes } => {
                let Some(series) = self.library.find(id) else {
                    return;
                };
                let Some(remote) = &series.remote else { return };
                let wanted: Vec<u32> = remote
                    .episodes
                    .iter()
                    .filter(|(n, e)| {
                        e.jellyfin.is_some()
                            && (episodes.is_empty() || episodes.contains(n))
                            && self.offline_copy(id, **n).is_none()
                            && self.offline_job(id, **n).is_none()
                    })
                    .map(|(n, _)| *n)
                    .collect();
                let title = series.title().to_owned();
                for n in &wanted {
                    self.offline.next += 1;
                    self.offline.jobs.push(OfflineJob {
                        id: self.offline.next,
                        anilist: id,
                        episode: *n,
                        title: title.clone(),
                        state: Saving::Waiting,
                        have: Arc::default(),
                        len: Arc::default(),
                        speed: Arc::default(),
                        note: Arc::default(),
                        cancel: Arc::default(),
                    });
                }
                match wanted.len() {
                    0 => self.set_info(
                        "Nothing to save. Everything is already saved, or isn't on Jellyfin",
                    ),
                    1 => self.set_info(format!("Saving episode {} offline", wanted[0])),
                    n => self.set_info(format!("Saving {n} episodes offline")),
                }
                self.offline_tick();
            }
            OfflineAction::Cancel(job) => {
                if let Some(i) = self.offline.jobs.iter().position(|j| j.id == job) {
                    self.offline.jobs[i].cancel.store(true, Ordering::Relaxed);
                    self.offline.jobs.remove(i);
                }
                self.offline_tick();
            }
            OfflineAction::Retry(job) => {
                if let Some(j) = self.offline.jobs.iter_mut().find(|j| j.id == job) {
                    j.state = Saving::Waiting;
                    j.cancel = Arc::default();
                    *j.note.lock().unwrap() = None;
                }
                self.offline_tick();
            }
            OfflineAction::Remove { id, episode } => {
                if self.remove_offline_copy(id, episode) {
                    self.set_info(format!(
                        "Removed the offline copy of episode {episode} (it's still on Jellyfin)"
                    ));
                }
            }
        }
    }

    /// Delete an episode's offline copy (the server keeps its own): was
    /// there one?
    pub(super) fn remove_offline_copy(&mut self, id: u64, episode: u32) -> bool {
        let Some(series) = self.library.find_mut(id) else {
            return false;
        };
        let Some(path) = series.offline.remove(&episode) else {
            return false;
        };
        let _ = std::fs::remove_file(&path);
        if let Some(dir) = path.parent() {
            let _ = std::fs::remove_dir(dir);
        }
        self.library.save_or_warn();
        self.playlist.forget(std::slice::from_ref(&path));
        true
    }

    /// A copy saved: your servers' library knows of it, though this
    /// computer's may be shown since it was started.
    fn keep_offline_copy(&mut self, id: u64, episode: u32, path: PathBuf) {
        let mut other;
        let library = if self.servers_mode() {
            &mut self.library
        } else {
            other = self.other_library();
            &mut other
        };
        if let Some(s) = library.find_mut(id) {
            s.offline.insert(episode, path);
            library.save_or_warn();
        }
        self.others_changed();
    }

    /// Start the next save, if none is under way.
    pub(super) fn offline_tick(&mut self) {
        if self.offline.jobs.iter().any(|j| j.state == Saving::Getting) {
            return;
        }
        let Some(i) = self
            .offline
            .jobs
            .iter()
            .position(|j| j.state == Saving::Waiting)
        else {
            return;
        };
        let (anilist, episode, job_id) = {
            let j = &self.offline.jobs[i];
            (j.anilist, j.episode, j.id)
        };
        let Some(j) = self.jellyfin() else {
            self.offline.jobs[i].state =
                Saving::Failed("sign in to Jellyfin in Settings first".into());
            return;
        };
        // (Your servers' library, though this computer's may be shown since.)
        let other;
        let library = if self.servers_mode() {
            &self.library
        } else {
            other = self.other_library();
            &other
        };
        let Some(series) = library.find(anilist) else {
            self.offline.jobs.remove(i);
            return;
        };
        let Some(item) = series
            .remote
            .as_ref()
            .and_then(|r| r.episodes.get(&episode)?.jellyfin.clone())
        else {
            self.offline.jobs[i].state = Saving::Failed("Jellyfin doesn't have it".into());
            return;
        };
        let folder = self.offline_dir(series.title());
        let job = &mut self.offline.jobs[i];
        job.state = Saving::Getting;
        let live = Live {
            have: job.have.clone(),
            len: job.len.clone(),
            speed: job.speed.clone(),
            note: job.note.clone(),
            cancel: job.cancel.clone(),
        };
        let ctx = self.ctx.clone();
        self.spawn(async move {
            let result = save(&j, &item, &folder, episode, &live, || ctx.request_repaint())
                .await
                .map_err(|e| format!("{e:#}"));
            Msg::Offline(OfflineMsg::Saved {
                job: job_id,
                result,
            })
        });
    }

    pub(super) fn handle_offline_msg(&mut self, msg: OfflineMsg) {
        match msg {
            OfflineMsg::Saved { job, result } => {
                let Some(i) = self.offline.jobs.iter().position(|j| j.id == job) else {
                    return; // cancelled
                };
                match result {
                    Ok(path) => {
                        let j = self.offline.jobs.remove(i);
                        self.keep_offline_copy(j.anilist, j.episode, path);
                    }
                    Err(e) if e.contains("cancelled") => {}
                    Err(e) => self.offline.jobs[i].state = Saving::Failed(e),
                }
                self.offline_tick();
            }
        }
    }
}

/// A save's progress, as it goes (see [`OfflineJob`]).
struct Live {
    have: Arc<AtomicU64>,
    len: Arc<AtomicU64>,
    speed: Arc<Mutex<f64>>,
    note: Arc<Mutex<Option<String>>>,
    cancel: Arc<AtomicBool>,
}

/// An episode's file saved from Jellyfin into `folder` (its download, else,
/// not allowed to download, its stream), resumed where an earlier try
/// stopped. Tried again by itself while what fails passes (the connection
/// dropped or stalled, Jellyfin was busy or restarting), until it's got
/// nowhere for a while (see [`crate::net::Retries`]); its note says so
/// meanwhile.
async fn save(
    j: &crate::servers::jellyfin::Jellyfin,
    item: &str,
    folder: &std::path::Path,
    episode: u32,
    live: &Live,
    repaint: impl Fn(),
) -> anyhow::Result<PathBuf> {
    // (Not the app's client: its 30 seconds a request cut every download
    // that took longer, each Retry getting 30 seconds more.)
    let http = crate::net::download_client();
    let mut retries = crate::net::Retries::downloads();
    let mut furthest = live.have.load(Ordering::Relaxed);
    loop {
        let tried = async {
            let p = j.playable(item).await?;
            if p.size == 0 {
                anyhow::bail!("Jellyfin didn't report the file size");
            }
            live.len.store(p.size, Ordering::Relaxed);
            let name = p
                .file_name
                .clone()
                .unwrap_or_else(|| format!("Episode {episode:02}.mkv"));
            let dest = folder.join(crate::remux::sanitize_filename(&name));
            let mut last = None;
            for url in j.download_urls(&p) {
                let progress = |got: u64, bps: f64| {
                    live.have.store(got, Ordering::Relaxed);
                    *live.speed.lock().unwrap() = bps;
                    repaint();
                };
                match crate::debrid::jobs::fetch(&http, &url, &dest, p.size, &live.cancel, progress)
                    .await
                {
                    Ok(()) => return Ok(dest),
                    Err(e) if e.to_string().contains("HTTP 40") => last = Some(e),
                    Err(e) => return Err(e),
                }
            }
            Err(last.unwrap_or_else(|| anyhow::anyhow!("Jellyfin refused the download")))
        }
        .await;
        let e = match tried {
            Ok(dest) => return Ok(dest),
            Err(e) if live.cancel.load(Ordering::Relaxed) || !crate::net::passing(&e) => {
                return Err(e);
            }
            Err(e) => e,
        };
        let got = live.have.load(Ordering::Relaxed);
        let Some(wait) = retries.after(got > furthest) else {
            return Err(e);
        };
        furthest = furthest.max(got);
        let again = crate::net::said_wait(wait);
        tracing::warn!("saving episode {episode} offline: {e:#}; trying again {again}");
        *live.speed.lock().unwrap() = 0.0;
        *live.note.lock().unwrap() =
            Some(format!("{}. Trying again {again}", crate::net::brief(&e)));
        repaint();
        crate::net::wait_unless(wait, &live.cancel).await;
        *live.note.lock().unwrap() = None;
        if live.cancel.load(Ordering::Relaxed) {
            anyhow::bail!("cancelled");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;

    use serde_json::json;

    use super::*;
    use crate::mock_http::{CUT_AFTER, Req, Resp, mock, reply};
    use crate::servers::JellyfinAccount;
    use crate::servers::jellyfin::Jellyfin;

    const SHOW: &str = "/media/Lamp Street/Lamp Street - 01.mkv";

    fn jellyfin(base: &str) -> Jellyfin {
        let account = JellyfinAccount {
            url: base.into(),
            username: "me".into(),
            token: Some("tok".into()),
            user_id: Some("u1".into()),
            server_name: None,
            device_id: "dev".into(),
        };
        Jellyfin::new(&account, &reqwest::Client::new())
    }

    /// Saves still under way when this computer's library is shown again
    /// go on: what's saved is in your servers' library, and the next one
    /// is looked for on it.
    #[test]
    fn saves_go_on_with_the_local_library_shown() {
        use crate::app::servers_ui::ServersAction;
        use crate::library::{ArrRef, NewSeries, Remote};
        use crate::servers::LibraryMode;
        const LAMP: u64 = 990_221;
        let dir = tempfile::tempdir().unwrap();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let mut app = App::create(
            rt.handle().clone(),
            dir.path().join("state"),
            crate::app::Waker::new(|| {}, |_| {}),
        );
        app.settings.library_dir = dir.path().join("library");
        app.servers_action(ServersAction::SetMode(LibraryMode::Servers));
        let new = NewSeries {
            anilist_id: LAMP,
            english: Some("Lamp Street".into()),
            ..Default::default()
        };
        let root = app.library_dir();
        app.library.add(&new, &root);
        app.library.find_mut(LAMP).unwrap().remote = Some(Remote {
            arr: ArrRef::Radarr { id: 1, tmdb: 1 },
            path: "/tv/lamp".into(),
            slug: "lamp".into(),
            monitored: true,
            jellyfin: None,
            episodes: Default::default(),
        });
        for (id, state) in [(1, Saving::Getting), (2, Saving::Waiting)] {
            app.offline.jobs.push(OfflineJob {
                id,
                anilist: LAMP,
                episode: id as u32,
                title: "Lamp Street".into(),
                state,
                have: Arc::default(),
                len: Arc::default(),
                speed: Arc::default(),
                note: Arc::default(),
                cancel: Arc::default(),
            });
        }
        app.servers_action(ServersAction::SetMode(LibraryMode::Local));
        let copy = app.offline_dir("Lamp Street").join("Lamp Street - 01.mkv");
        std::fs::create_dir_all(copy.parent().unwrap()).unwrap();
        std::fs::write(&copy, b"episode").unwrap();
        app.servers.config.jellyfin = JellyfinAccount {
            url: "http://127.0.0.1:9".into(),
            token: Some("tok".into()),
            user_id: Some("u1".into()),
            ..Default::default()
        };
        app.handle_offline_msg(OfflineMsg::Saved {
            job: 1,
            result: Ok(copy.clone()),
        });
        assert_eq!(app.offline.jobs.len(), 1, "the next one's not dropped");
        assert_eq!(
            app.offline.jobs[0].state,
            Saving::Failed("Jellyfin doesn't have it".into()),
            "it was looked for in the servers' library"
        );
        assert!(app.library.find(LAMP).is_none());
        app.servers_action(ServersAction::SetMode(LibraryMode::Servers));
        assert_eq!(app.offline_copy(LAMP, 1), Some(&copy));
    }

    fn live() -> Live {
        Live {
            have: Arc::default(),
            len: Arc::default(),
            speed: Arc::default(),
            note: Arc::default(),
            cancel: Arc::default(),
        }
    }

    /// Jellyfin with an episode, its file `body`: its download answered by
    /// `download` (the request, and how many came before it), the Range
    /// asked of each kept in `asked`.
    fn server(
        body: &[u8],
        asked: Arc<Mutex<Vec<Option<String>>>>,
        download: impl Fn(&Req, usize) -> Option<Resp> + Send + Sync + 'static,
    ) -> impl Fn(&Req) -> Resp + Send + Sync + 'static {
        let len = body.len();
        let body = body.to_vec();
        let n = AtomicUsize::new(0);
        move |req| {
            let path = req.target.split('?').next().unwrap();
            match path {
                "/Items/ep1" => reply(
                    200,
                    json!({"MediaSources": [{"Id": "src1", "Size": len, "Path": SHOW}]}),
                ),
                "/Items/ep1/Download" => {
                    let range = req.headers.get("range").cloned();
                    asked.lock().unwrap().push(range.clone());
                    if let Some(r) = download(req, n.fetch_add(1, Ordering::Relaxed)) {
                        return r;
                    }
                    let from: usize = range
                        .as_deref()
                        .and_then(|r| r.strip_prefix("bytes=")?.strip_suffix('-')?.parse().ok())
                        .unwrap_or(0);
                    Resp {
                        status: if from > 0 { 206 } else { 200 },
                        headers: vec![
                            ("Content-Type".into(), "video/x-matroska".into()),
                            (
                                "Content-Range".into(),
                                format!("bytes {from}-{}/{len}", len - 1),
                            ),
                        ],
                        body: body[from..].to_vec(),
                    }
                }
                _ => reply(404, json!({})),
            }
        }
    }

    fn file(n: u32) -> Vec<u8> {
        (0..n).map(|i| (i % 251) as u8).collect()
    }

    /// The connection drops three times partway (each time further on):
    /// the download's tried again by itself, from where it stopped, and
    /// the whole file's saved, with no Retry pressed.
    #[test]
    fn a_dropped_download_is_tried_again_from_where_it_stopped() {
        let _net = crate::mock_http::mocked();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let body = file(10_000);
        let asked: Arc<Mutex<Vec<Option<String>>>> = Arc::default();
        let base = rt.block_on(mock(server(&body, asked.clone(), |req, n| {
            // The first three tries: cut after 2000 bytes of what's sent.
            (n < 3).then(|| {
                let from: usize = req
                    .headers
                    .get("range")
                    .and_then(|r| r.strip_prefix("bytes=")?.strip_suffix('-')?.parse().ok())
                    .unwrap_or(0);
                Resp {
                    status: if from > 0 { 206 } else { 200 },
                    headers: vec![
                        ("Content-Type".into(), "video/x-matroska".into()),
                        ("Content-Range".into(), format!("bytes {from}-9999/10000")),
                        (CUT_AFTER.into(), "2000".into()),
                    ],
                    body: file(10_000)[from..].to_vec(),
                }
            })
        })));
        let dir = tempfile::tempdir().unwrap();
        let live = live();
        let saved = rt
            .block_on(save(&jellyfin(&base), "ep1", dir.path(), 1, &live, || {}))
            .unwrap();
        assert_eq!(saved, dir.path().join("Lamp Street - 01.mkv"));
        assert_eq!(std::fs::read(&saved).unwrap(), body);
        assert_eq!(
            *asked.lock().unwrap(),
            [
                None,
                Some("bytes=2000-".into()),
                Some("bytes=4000-".into()),
                Some("bytes=6000-".into()),
            ]
        );
        assert_eq!(live.note.lock().unwrap().clone(), None);
    }

    /// A connection that drops before a byte, every time: given up after
    /// 10 tries in a row that got nowhere, its last failure said.
    #[test]
    fn a_download_that_gets_nowhere_is_given_up() {
        let _net = crate::mock_http::mocked();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let asked: Arc<Mutex<Vec<Option<String>>>> = Arc::default();
        let base = rt.block_on(mock(server(&file(1000), asked.clone(), |_, _| {
            Some(Resp {
                status: 200,
                headers: vec![
                    ("Content-Type".into(), "video/x-matroska".into()),
                    (CUT_AFTER.into(), "0".into()),
                ],
                body: file(1000),
            })
        })));
        let dir = tempfile::tempdir().unwrap();
        let e = rt
            .block_on(save(&jellyfin(&base), "ep1", dir.path(), 1, &live(), || {}))
            .unwrap_err();
        assert!(crate::net::passing(&e), "{e:#}");
        assert_eq!(
            asked.lock().unwrap().len(),
            1 + crate::net::Retries::LIMIT as usize
        );
    }

    /// A refusal isn't tried again: Jellyfin's download, then its stream,
    /// each once.
    #[test]
    fn a_refused_download_is_not_tried_again() {
        let _net = crate::mock_http::mocked();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let asked: Arc<Mutex<Vec<Option<String>>>> = Arc::default();
        let base = rt.block_on(mock(server(&file(1000), asked.clone(), |_, _| {
            Some(reply(403, json!({})))
        })));
        let dir = tempfile::tempdir().unwrap();
        let e = rt
            .block_on(save(&jellyfin(&base), "ep1", dir.path(), 1, &live(), || {}))
            .unwrap_err();
        assert!(e.to_string().contains("HTTP 404"), "{e:#}");
        assert_eq!(asked.lock().unwrap().len(), 1);
    }

    /// Jellyfin busy (503) for a while: tried again, then saved.
    #[test]
    fn a_busy_server_is_tried_again() {
        let _net = crate::mock_http::mocked();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let body = file(3000);
        let asked: Arc<Mutex<Vec<Option<String>>>> = Arc::default();
        let base = rt.block_on(mock(server(&body, asked.clone(), |_, n| {
            (n < 2).then(|| reply(503, json!({})))
        })));
        let dir = tempfile::tempdir().unwrap();
        let saved = rt
            .block_on(save(&jellyfin(&base), "ep1", dir.path(), 1, &live(), || {}))
            .unwrap();
        assert_eq!(std::fs::read(saved).unwrap(), body);
        assert_eq!(asked.lock().unwrap().len(), 3);
    }
}
