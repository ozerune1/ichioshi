//! An anime's trailer in Ichioshi's own player (`crate::ytdlp` gets it):
//! into a folder of its own under the app's, its picture and sound joined
//! into one file there. The folder goes once the player's closed it (and
//! anything left, when the app starts and closes).
//!
//! In a watch party a trailer is the party's "episode" (`TRAILER`): every
//! member's app (the host's too) gets it as soon as it's chosen, and it
//! starts once they all have it, as an episode does. It's kept while it's
//! the party's (to watch again, or for someone joining), and goes once the
//! party's on to something else, or you've left.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, bail};

use super::{App, Msg};

/// The episode number a trailer plays as.
pub(crate) const TRAILER: u32 = u32::MAX;
/// A party's trailer that couldn't be got isn't tried again for this long.
const RETRY: Duration = Duration::from_secs(60);

#[derive(Default)]
pub(crate) struct Trailers {
    /// Asking whether yt-dlp may be got: for this series' trailer (and
    /// whether it's to play once it's here).
    pub(crate) asking: Option<(u64, bool)>,
    /// yt-dlp being got.
    pub(crate) getting_tool: bool,
    /// Being got, by series.
    pub(crate) fetching: HashMap<u64, Fetching>,
    /// Got, by series.
    ready: HashMap<u64, Got>,
    /// Got, and to play now (the player takes it).
    pub(crate) to_play: Option<u64>,
    /// Couldn't be got (why), and to play in YouTube's player instead.
    pub(crate) instead: Option<(u64, String)>,
    /// The trailer the player's playing.
    pub(crate) playing: Option<u64>,
    /// When each last couldn't be got.
    failed: HashMap<u64, Instant>,
    /// The party's trailer, yt-dlp not wanted for it.
    declined: Option<u64>,
    seq: u64,
}

pub(crate) struct Fetching {
    /// How much is here (0 to 1), once that's known.
    pub(crate) fraction: Option<f32>,
    /// It plays once it's here.
    play: bool,
    seq: u64,
}

struct Got {
    file: TrailerFile,
    /// The player has had it.
    opened: bool,
}

/// A trailer got: its file, in a folder of its own that goes with this.
pub(crate) struct TrailerFile {
    pub(crate) path: PathBuf,
    dir: PathBuf,
}

impl Drop for TrailerFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

pub(super) enum TrailerMsg {
    /// yt-dlp got, and the trailer that waited for it.
    Tool {
        result: Result<PathBuf, String>,
        then: Option<(u64, bool)>,
    },
    Progress {
        id: u64,
        seq: u64,
        fraction: f32,
    },
    Fetched {
        id: u64,
        seq: u64,
        result: Result<TrailerFile, String>,
    },
}

#[derive(Clone, Debug)]
pub(crate) enum TrailerAction {
    /// Yes: get yt-dlp (then the trailer asked for).
    GetTool,
    /// Not now (the GUI plays it in YouTube's player instead).
    Youtube,
    Cancel,
    /// A party's trailer: got (again) after all.
    Get(u64),
}

impl Trailers {
    /// The question about yt-dlp closed, unanswered (a party's trailer
    /// isn't asked about again).
    pub(super) fn close_asking(&mut self) {
        if let Some((id, _)) = self.asking.take() {
            self.declined = Some(id);
        }
    }
}

/// Whether trailers play in the app's own player here (a computer's, with
/// yt-dlp: not a phone's).
pub(crate) fn in_app() -> bool {
    !cfg!(target_os = "android")
}

impl App {
    fn trailers_dir(&self) -> PathBuf {
        self.state_dir.join("trailers")
    }

    fn tools_dir(&self) -> PathBuf {
        self.state_dir.join("tools")
    }

    /// Trailers left from before (the app closed while one played): gone.
    pub(super) fn sweep_trailers(&mut self) {
        self.trailers.ready.clear();
        let _ = std::fs::remove_dir_all(self.trailers_dir());
    }

    /// The trailer of `id` that plays: AniList's (its page's), or else the
    /// party's.
    fn trailer_to_get(&self, id: u64) -> Option<crate::library::Trailer> {
        if let Some((t, _)) = self.trailer(id) {
            return Some(t);
        }
        self.party_episode()
            .filter(|e| e.series == id && e.episode == TRAILER)
            .and_then(|e| e.trailer.as_ref()?.checked())
    }

    /// Whether the trailer of `id` is here, being got, or neither.
    pub(crate) fn trailer_have(&self, id: u64) -> crate::party::Have {
        use crate::party::Have;
        if self.trailers.ready.contains_key(&id) {
            Have::Ready
        } else if let Some(f) = self.trailers.fetching.get(&id) {
            Have::Downloading(f.fraction)
        } else {
            Have::Missing
        }
    }

    /// Whether there's a yt-dlp to get trailers with.
    pub(crate) fn trailer_tool_here(&self) -> bool {
        crate::ytdlp::find(&self.tools_dir()).is_some()
    }

    /// How much of the trailer of `id` is here, while it's being got.
    pub(crate) fn trailer_fetching(&self, id: u64) -> Option<Option<f32>> {
        self.trailers.fetching.get(&id).map(|f| f.fraction)
    }

    /// The trailer of `id` for the player, if it's here (it's the
    /// player's now: it goes when the player's done with it).
    pub(crate) fn open_trailer_file(&mut self, id: u64) -> Option<PathBuf> {
        let got = self.trailers.ready.get_mut(&id)?;
        got.opened = true;
        Some(got.file.path.clone())
    }

    /// Get the trailer of `id` (`play`: it plays once it's here). Without
    /// yt-dlp, you're asked first.
    pub(crate) fn fetch_trailer(&mut self, id: u64, play: bool) {
        if let Some(f) = self.trailers.fetching.get_mut(&id) {
            f.play |= play;
            return;
        }
        let Some(trailer) = self.trailer_to_get(id) else {
            self.set_error("AniList doesn't link a trailer for it");
            return;
        };
        if crate::ytdlp::find(&self.tools_dir()).is_none() {
            if !self.trailers.getting_tool {
                self.trailers.asking = Some((id, play));
            }
            return;
        }
        self.trailers.seq += 1;
        let seq = self.trailers.seq;
        self.trailers.fetching.insert(
            id,
            Fetching {
                fraction: None,
                play,
                seq,
            },
        );
        if play {
            self.set_info("Getting its trailer…");
        }
        let http = self.http.clone();
        let tools = self.tools_dir();
        let dir = self.trailers_dir().join(format!("{id}-{seq}"));
        let url = trailer.page();
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        // (Said every whole percent.)
        let said = AtomicU32::new(u32::MAX);
        self.spawn(async move {
            let progress = |fraction: f32| {
                let percent = (fraction * 100.0) as u32;
                if said.swap(percent, Ordering::Relaxed) != percent {
                    let _ = tx.send(Msg::Trailer(TrailerMsg::Progress { id, seq, fraction }));
                    ctx.request_repaint();
                }
            };
            let result = fetch(&http, &tools, &url, dir, progress)
                .await
                .map_err(|e| format!("{e:#}"));
            Msg::Trailer(TrailerMsg::Fetched { id, seq, result })
        });
    }

    pub(super) fn trailer_action(&mut self, action: TrailerAction) {
        let asked = self.trailers.asking;
        self.trailers.close_asking();
        match action {
            TrailerAction::GetTool => {
                self.trailers.declined = None;
                if self.trailers.getting_tool {
                    return;
                }
                self.trailers.getting_tool = true;
                self.set_info("Getting yt-dlp…");
                let http = self.http.clone();
                let tools = self.tools_dir();
                self.spawn(async move {
                    let result = crate::ytdlp::install(&http, &tools)
                        .await
                        .map_err(|e| format!("{e:#}"));
                    Msg::Trailer(TrailerMsg::Tool {
                        result,
                        then: asked,
                    })
                });
            }
            TrailerAction::Youtube | TrailerAction::Cancel => {}
            TrailerAction::Get(id) => {
                self.trailers.declined = None;
                self.trailers.failed.remove(&id);
                self.fetch_trailer(id, false);
            }
        }
    }

    pub(super) fn handle_trailer_msg(&mut self, msg: TrailerMsg) {
        match msg {
            TrailerMsg::Tool { result, then } => {
                self.trailers.getting_tool = false;
                match result {
                    Ok(_) => {
                        if let Some((id, play)) = then {
                            self.fetch_trailer(id, play);
                        }
                    }
                    Err(e) => self.set_error(format!("Couldn't get yt-dlp: {e}")),
                }
            }
            TrailerMsg::Progress { id, seq, fraction } => {
                if let Some(f) = self.trailers.fetching.get_mut(&id)
                    && f.seq == seq
                {
                    f.fraction = Some(fraction);
                }
            }
            TrailerMsg::Fetched { id, seq, result } => {
                if self.trailers.fetching.get(&id).is_none_or(|f| f.seq != seq) {
                    return;
                }
                let Some(f) = self.trailers.fetching.remove(&id) else {
                    return;
                };
                match result {
                    Ok(file) => {
                        self.trailers.failed.remove(&id);
                        self.trailers.ready.insert(
                            id,
                            Got {
                                file,
                                opened: false,
                            },
                        );
                        if f.play {
                            self.trailers.to_play = Some(id);
                        }
                    }
                    Err(e) => {
                        self.trailers.failed.insert(id, Instant::now());
                        if f.play && self.party.role.is_none() {
                            self.trailers.instead = Some((id, e));
                        } else {
                            self.set_error(format!("Couldn't get its trailer: {e}"));
                        }
                    }
                }
            }
        }
    }

    /// With the app's duties: trailers the player's done with, gone; a
    /// party's trailer, got as soon as it's chosen.
    pub(super) fn trailers_tick(&mut self) {
        let party = self
            .party_episode()
            .filter(|e| e.episode == TRAILER)
            .map(|e| e.series);
        let (playing, to_play) = (self.trailers.playing, self.trailers.to_play);
        self.trailers.ready.retain(|id, got| {
            playing == Some(*id) || party == Some(*id) || (!got.opened && to_play == Some(*id))
        });
        if in_app()
            && let Some(id) = self.party_wants_trailer()
            && self.trailer_to_get(id).is_some()
            && !self.trailers.ready.contains_key(&id)
            && !self.trailers.fetching.contains_key(&id)
            && self.trailers.asking.is_none()
            && !self.trailers.getting_tool
            && self.trailers.declined != Some(id)
            && self
                .trailers
                .failed
                .get(&id)
                .is_none_or(|t| t.elapsed() >= RETRY)
        {
            self.fetch_trailer(id, false);
        }
    }
}

/// The trailer at `url` got into `dir` (yt-dlp looked at again first, once
/// a day), as one file.
async fn fetch(
    http: &reqwest::Client,
    tools: &Path,
    url: &str,
    dir: PathBuf,
    progress: impl Fn(f32) + Send + Sync,
) -> anyhow::Result<TrailerFile> {
    if crate::ytdlp::due(tools)
        && let Err(e) = crate::ytdlp::install(http, tools).await
    {
        tracing::warn!("yt-dlp wasn't looked at again: {e:#}");
    }
    let exe = crate::ytdlp::find(tools).context("yt-dlp isn't here")?;
    // (From here, a failure takes the folder with it.)
    let file = TrailerFile {
        path: dir.join("trailer.mp4"),
        dir: dir.clone(),
    };
    let files = crate::ytdlp::download(&exe, url, &dir, progress).await?;
    let out = file.path.clone();
    tokio::task::spawn_blocking(move || one_file(&files, &out)).await??;
    Ok(file)
}

/// Its picture and sound joined into `out` (or the one file with both,
/// moved there).
fn one_file(files: &[PathBuf], out: &Path) -> anyhow::Result<()> {
    match files {
        [one] => std::fs::rename(one, out)?,
        [picture, sound] => {
            let p = std::fs::read(picture)?;
            let s = std::fs::read(sound)?;
            let joined = crate::fmp4::join_files(&[&p, &s])
                .context("couldn't join its picture and sound")?;
            std::fs::write(out, joined)?;
            let _ = std::fs::remove_file(picture);
            let _ = std::fs::remove_file(sound);
        }
        _ => bail!("yt-dlp left {} files", files.len()),
    }
    Ok(())
}

#[cfg(all(test, unix))]
pub(super) mod tests {
    use super::*;
    use crate::library::{Details, Trailer};

    /// An app (in `dir`) whose yt-dlp is a stand-in, up to date, that
    /// leaves a sound's file and a picture's (`crate::ytdlp`'s tests').
    pub(in crate::app) fn app_with_ytdlp(dir: &Path, rt: &tokio::runtime::Runtime) -> App {
        let state = dir.join("state");
        let files = dir.join("files");
        std::fs::create_dir_all(&files).unwrap();
        let (sound, picture) = crate::fmp4::sample_files();
        std::fs::write(files.join("137.mp4"), picture).unwrap();
        std::fs::write(files.join("140.m4a"), sound).unwrap();
        let tools = state.join("tools");
        std::fs::create_dir_all(&tools).unwrap();
        let exe = crate::ytdlp::tests::stand_in(&tools, &files);
        assert_eq!(exe, crate::ytdlp::ours(&tools));
        std::fs::write(tools.join("yt-dlp.checked"), "").unwrap();
        // (No torrent engine: it'd go online.)
        crate::debrid::Config {
            enabled: true,
            ..Default::default()
        }
        .save(&state.join("debrid.json"))
        .unwrap();
        App::create(
            rt.handle().clone(),
            state,
            crate::app::Waker::new(|| {}, |_| {}),
        )
    }

    pub(in crate::app) fn with_trailer(app: &mut App, id: u64, title: &str, video: &str) {
        let new = crate::library::NewSeries {
            anilist_id: id,
            english: Some(title.into()),
            ..Default::default()
        };
        let root = app.state_dir.join("library");
        app.library.add(&new, &root);
        app.library.find_mut(id).unwrap().details = Some(Details {
            trailer: Some(Trailer {
                site: "youtube".into(),
                id: video.into(),
                thumbnail: None,
            }),
            asked: Details::ASKED,
            fetched: chrono::Utc::now().timestamp(),
            ..Default::default()
        });
    }

    /// The app's duties, until `done` (or 10 seconds).
    pub(in crate::app) fn until(app: &mut App, what: &str, done: impl Fn(&App) -> bool) {
        let start = Instant::now();
        while !done(app) {
            assert!(start.elapsed() < Duration::from_secs(10), "{what}");
            std::thread::sleep(Duration::from_millis(20));
            app.duties();
        }
    }

    /// A trailer got by yt-dlp, its picture and sound joined, played; gone
    /// once the player's closed it. One yt-dlp can't get: YouTube's player
    /// instead. Leftovers from before: gone when the app starts.
    #[test]
    fn a_trailer_got_plays_and_goes_once_closed() {
        let dir = tempfile::tempdir().unwrap();
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let left = dir.path().join("state/trailers/9-1");
        std::fs::create_dir_all(&left).unwrap();
        std::fs::write(left.join("trailer.mp4"), "old").unwrap();
        let mut app = app_with_ytdlp(dir.path(), &rt);
        assert!(!left.exists(), "left from before: gone");
        with_trailer(&mut app, 1, "Lamp Street", "aaaaaaaaa01");
        assert!(app.trailer_tool_here());
        app.fetch_trailer(1, true);
        assert_eq!(app.trailer_have(1), crate::party::Have::Downloading(None));
        until(&mut app, "the trailer got", |a| {
            a.trailers.to_play.is_some()
        });
        assert_eq!(app.trailers.to_play, Some(1));
        assert_eq!(app.trailer_have(1), crate::party::Have::Ready);
        // (What the GUI does with it.)
        app.trailers.to_play = None;
        let file = app.open_trailer_file(1).expect("its file");
        let folder = file.parent().unwrap().to_owned();
        assert!(folder.starts_with(dir.path().join("state/trailers")));
        let joined = std::fs::read(&file).unwrap();
        assert_eq!(&joined[4..8], b"ftyp");
        let names: Vec<_> = std::fs::read_dir(&folder)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, ["trailer.mp4"], "only the joined file left");
        app.trailers.playing = Some(1);
        app.duties();
        assert!(file.exists(), "kept while it plays");
        // Its progress isn't kept.
        app.save_watch(1, TRAILER, 30.0, 60.0, true);
        assert!(app.library.find(1).unwrap().watched.is_empty());
        app.trailers.playing = None;
        app.duties();
        assert!(!folder.exists(), "gone once closed");
        assert_eq!(app.open_trailer_file(1), None);

        // One that isn't there: why, and YouTube's player instead.
        with_trailer(&mut app, 2, "Night Tide", "gonegonegon");
        app.fetch_trailer(2, true);
        until(&mut app, "the trailer tried", |a| {
            a.trailers.instead.is_some()
        });
        assert_eq!(
            app.trailers.instead,
            Some((2, "[youtube] gone: Video unavailable".into()))
        );
        assert_eq!(app.trailer_have(2), crate::party::Have::Missing);
        let folders = std::fs::read_dir(dir.path().join("state/trailers")).map_or(0, |d| d.count());
        assert_eq!(folders, 0, "its folder's gone too");

        // No yt-dlp: asked first.
        std::fs::remove_file(crate::ytdlp::ours(&app.tools_dir())).unwrap();
        app.fetch_trailer(1, true);
        assert_eq!(app.trailers.asking, Some((1, true)));
        assert!(app.close_any_dialog());
        assert_eq!(app.trailers.asking, None);
    }
}
