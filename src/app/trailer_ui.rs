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
//!
//! An anime can have several trailers: AniList's, then MyAnimeList's (its
//! PVs, teasers and commercials, read once its page shows). The one you
//! chose from its page is the one that plays, and the one a party gets.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, bail};

use super::discover_ui::Loaded;
use super::{App, Msg, Page};
use crate::library::Trailer;

/// The episode number a trailer plays as.
pub(crate) const TRAILER: u32 = u32::MAX;
/// A party's trailer that couldn't be got isn't tried again for this long.
const RETRY: Duration = Duration::from_secs(60);
/// MyAnimeList's trailers for an anime are read again after this long (or
/// this long, when they couldn't be).
const MAL_KEEP: Duration = Duration::from_secs(6 * 3600);
const MAL_RETRY: Duration = Duration::from_secs(300);

#[derive(Default)]
pub(crate) struct Trailers {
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
    seq: u64,
    /// MyAnimeList's trailers, by series (and when they were asked for).
    mal: HashMap<u64, (Loaded<Vec<Trailer>>, Instant)>,
    /// The trailer chosen on its page (its video), by series.
    chosen: HashMap<u64, String>,
}

pub(crate) struct Fetching {
    /// How much is here (0 to 1), once that's known.
    pub(crate) fraction: Option<f32>,
    /// It plays once it's here.
    play: bool,
    seq: u64,
    /// Its video.
    video: String,
}

struct Got {
    file: TrailerFile,
    /// The player has had it.
    opened: bool,
    /// Its video.
    video: String,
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
    /// MyAnimeList's trailers for a series.
    Mal {
        id: u64,
        result: Result<Vec<Trailer>, String>,
    },
}

#[derive(Clone, Debug)]
pub(crate) enum TrailerAction {
    /// A party's trailer that couldn't be got: tried again now.
    Get(u64),
    /// The next of a series' trailers shown (or the one before), to play.
    Step { id: u64, forward: bool },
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

    /// Every trailer of `id`: AniList's first, then MyAnimeList's (newest
    /// first), each once (AniList's named as MyAnimeList names it).
    pub(crate) fn trailers_of(&self, id: u64) -> Vec<Trailer> {
        let mut all: Vec<Trailer> = self
            .details(id)
            .and_then(|d| d.trailer.clone())
            .into_iter()
            .collect();
        if let Some((Loaded::Ready(mal), _)) = self.trailers.mal.get(&id) {
            for t in mal {
                match all.iter_mut().find(|a| a.site == t.site && a.id == t.id) {
                    Some(a) => {
                        if a.name.is_none() {
                            a.name = t.name.clone();
                        }
                    }
                    None => all.push(t.clone()),
                }
            }
        }
        all
    }

    /// The trailer of `id` chosen on its page (else its first), and the
    /// anime's title.
    pub(crate) fn trailer(&self, id: u64) -> Option<(Trailer, String)> {
        let all = self.trailers_of(id);
        let chosen = self.trailers.chosen.get(&id);
        let trailer = all
            .iter()
            .find(|t| Some(&t.id) == chosen)
            .or(all.first())?
            .clone();
        Some((trailer, self.trailer_title(id)))
    }

    /// The title of the anime whose trailer `id` is: the library's, its
    /// page's, the party's.
    pub(crate) fn trailer_title(&self, id: u64) -> String {
        match (self.library.find(id), &self.page) {
            (Some(s), _) => s.title().to_owned(),
            (None, Page::Anime(ap)) if ap.anime.anilist_id == id => ap.anime.title.clone(),
            _ => self
                .party_episode()
                .filter(|e| e.series == id && !e.title.is_empty())
                .map_or_else(|| "Anime".to_owned(), |e| e.title.clone()),
        }
    }

    /// Of the trailers of `id`, the one with video `video` is the one
    /// that plays.
    pub(crate) fn choose_trailer(&mut self, id: u64, video: &str) {
        if self.trailers_of(id).iter().any(|t| t.id == video) {
            self.trailers.chosen.insert(id, video.to_owned());
        }
    }

    /// The trailer of `id` that plays: the party's, when it's the party's
    /// episode; else the one chosen on its page.
    pub(crate) fn trailer_to_get(&self, id: u64) -> Option<Trailer> {
        self.party_episode()
            .filter(|e| e.series == id && e.episode == TRAILER)
            .and_then(|e| e.trailer.as_ref()?.checked())
            .or_else(|| self.trailer(id).map(|(t, _)| t))
    }

    /// The video of the trailer of `id` that plays.
    fn trailer_video(&self, id: u64) -> Option<String> {
        self.trailer_to_get(id).map(|t| t.id)
    }

    /// Whether the trailer of `id` is here, being got, or neither.
    pub(crate) fn trailer_have(&self, id: u64) -> crate::party::Have {
        use crate::party::Have;
        let video = self.trailer_video(id);
        if self
            .trailers
            .ready
            .get(&id)
            .is_some_and(|g| Some(&g.video) == video.as_ref())
        {
            Have::Ready
        } else if let Some(f) = self
            .trailers
            .fetching
            .get(&id)
            .filter(|f| Some(&f.video) == video.as_ref())
        {
            Have::Downloading(f.fraction)
        } else {
            Have::Missing
        }
    }

    /// How much of the trailer of `id` is here, while it's being got.
    pub(crate) fn trailer_fetching(&self, id: u64) -> Option<Option<f32>> {
        let video = self.trailer_video(id)?;
        self.trailers
            .fetching
            .get(&id)
            .filter(|f| f.video == video)
            .map(|f| f.fraction)
    }

    /// The trailer of `id` for the player, if it's here (it's the
    /// player's now: it goes when the player's done with it).
    pub(crate) fn open_trailer_file(&mut self, id: u64) -> Option<PathBuf> {
        let video = self.trailer_video(id)?;
        let got = self
            .trailers
            .ready
            .get_mut(&id)
            .filter(|g| g.video == video)?;
        got.opened = true;
        Some(got.file.path.clone())
    }

    /// Get the trailer of `id` (`play`: it plays once it's here).
    pub(crate) fn fetch_trailer(&mut self, id: u64, play: bool) {
        let Some(trailer) = self.trailer_to_get(id) else {
            self.set_error("Neither AniList nor MyAnimeList has a trailer for this");
            return;
        };
        // (Another of its trailers being got: this one instead.)
        if let Some(f) = self.trailers.fetching.get_mut(&id)
            && f.video == trailer.id
        {
            f.play |= play;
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
                video: trailer.id.clone(),
            },
        );
        if play {
            self.set_info("Loading the trailer…");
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
        match action {
            TrailerAction::Get(id) => {
                self.trailers.failed.remove(&id);
                self.fetch_trailer(id, false);
            }
            TrailerAction::Step { id, forward } => {
                let all = self.trailers_of(id);
                let Some((shown, _)) = self.trailer(id) else {
                    return;
                };
                let at = all.iter().position(|t| t.id == shown.id).unwrap_or(0);
                let n = all.len();
                let to = if forward {
                    (at + 1) % n
                } else {
                    (at + n - 1) % n
                };
                self.trailers.chosen.insert(id, all[to].id.clone());
            }
        }
    }

    /// MyAnimeList's trailers for the anime page showing, once its ID
    /// there is known (it's looked up with the episodes' scores).
    pub(super) fn request_mal_trailers(&mut self) {
        let Page::Anime(ap) = &self.page else { return };
        let id = ap.anime.anilist_id;
        let fresh = |(loaded, at): &(Loaded<Vec<Trailer>>, Instant)| match loaded {
            Loaded::Loading => true,
            Loaded::Ready(_) => at.elapsed() < MAL_KEEP,
            Loaded::Failed(_) => at.elapsed() < MAL_RETRY,
        };
        if self.trailers.mal.get(&id).is_some_and(fresh) {
            return;
        }
        let Some(mal) = self.mal_id(id) else { return };
        self.trailers
            .mal
            .insert(id, (Loaded::Loading, Instant::now()));
        let client = self.http.clone();
        self.spawn(async move {
            let result = crate::discuss::mal_trailers(&client, mal)
                .await
                .map_err(|e| format!("{e:#}"));
            Msg::Trailer(TrailerMsg::Mal { id, result })
        });
    }

    pub(super) fn handle_trailer_msg(&mut self, msg: TrailerMsg) {
        match msg {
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
                                video: f.video,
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
                            self.set_error(format!("Couldn't load the trailer: {e}"));
                        }
                    }
                }
            }
            TrailerMsg::Mal { id, result } => {
                let loaded = match result {
                    Ok(trailers) => Loaded::Ready(trailers),
                    Err(e) => {
                        tracing::warn!("MyAnimeList's trailers of {id}: {e}");
                        Loaded::Failed(e)
                    }
                };
                self.trailers.mal.insert(id, (loaded, Instant::now()));
            }
        }
    }

    /// With the app's duties: trailers the player's done with, gone; a
    /// party's trailer, got as soon as it's chosen.
    pub(super) fn trailers_tick(&mut self) {
        // (The party's, as long as it's the party's: by its video.)
        let party = self
            .party_episode()
            .filter(|e| e.episode == TRAILER)
            .map(|e| (e.series, self.trailer_video(e.series)));
        let (playing, to_play) = (self.trailers.playing, self.trailers.to_play);
        self.trailers.ready.retain(|id, got| {
            playing == Some(*id)
                || party
                    .as_ref()
                    .is_some_and(|(p, v)| p == id && v.as_ref() == Some(&got.video))
                || (!got.opened && to_play == Some(*id))
        });
        if in_app()
            && let Some(id) = self.party_wants_trailer()
            && self.trailer_to_get(id).is_some()
            && self.trailer_have(id) == crate::party::Have::Missing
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

/// The trailer at `url` got into `dir` (yt-dlp's latest looked at first,
/// once a day), as one file.
async fn fetch(
    http: &reqwest::Client,
    tools: &Path,
    url: &str,
    dir: PathBuf,
    progress: impl Fn(f32) + Send + Sync,
) -> anyhow::Result<TrailerFile> {
    let exe = crate::ytdlp::ready(http, tools).await?;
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
                .context("couldn't combine the video and audio")?;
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
                ..Default::default()
            }),
            asked: Details::ASKED,
            fetched: chrono::Utc::now().timestamp(),
            ..Default::default()
        });
    }

    /// Its trailers: AniList's first, then MyAnimeList's, each once
    /// (AniList's named as MyAnimeList names it). The one chosen plays (one
    /// it doesn't have can't be); ‹ and › go round them. A party's trailer
    /// is the one that's got, whatever's chosen here; a file got for
    /// another of its trailers isn't it.
    #[test]
    fn several_trailers_one_chosen() {
        let dir = tempfile::tempdir().unwrap();
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let mut app = app_with_ytdlp(dir.path(), &rt);
        with_trailer(&mut app, 1, "Lamp Street", "aaaaaaaaa01");
        let mal = |id: &str, name: &str| Trailer {
            site: "youtube".into(),
            id: id.into(),
            name: Some(name.into()),
            ..Default::default()
        };
        let videos = |app: &App| -> Vec<(String, String)> {
            app.trailers_of(1)
                .into_iter()
                .map(|t| (t.id.clone(), t.label().to_owned()))
                .collect()
        };
        let named = |id: &str, name: &str| (id.to_owned(), name.to_owned());
        assert_eq!(videos(&app), [named("aaaaaaaaa01", "Trailer")]);
        app.trailers.mal.insert(
            1,
            (
                Loaded::Ready(vec![
                    mal("aaaaaaaaa03", "PV 2"),
                    mal("aaaaaaaaa01", "PV 1"),
                    mal("aaaaaaaaa02", "Teaser"),
                ]),
                Instant::now(),
            ),
        );
        assert_eq!(
            videos(&app),
            [
                named("aaaaaaaaa01", "PV 1"),
                named("aaaaaaaaa03", "PV 2"),
                named("aaaaaaaaa02", "Teaser"),
            ]
        );
        let shown = |app: &App| app.trailer(1).map(|(t, title)| (t.id, title));
        assert_eq!(
            shown(&app),
            Some(("aaaaaaaaa01".into(), "Lamp Street".into()))
        );
        app.choose_trailer(1, "aaaaaaaaa02");
        assert_eq!(shown(&app).unwrap().0, "aaaaaaaaa02");
        app.choose_trailer(1, "zzzzzzzzz99");
        assert_eq!(shown(&app).unwrap().0, "aaaaaaaaa02", "not one of its own");
        let step = |app: &mut App, forward| {
            app.trailer_action(TrailerAction::Step { id: 1, forward });
            shown(app).unwrap().0
        };
        assert_eq!(step(&mut app, true), "aaaaaaaaa01", "round to the first");
        assert_eq!(step(&mut app, true), "aaaaaaaaa03");
        assert_eq!(step(&mut app, false), "aaaaaaaaa01");
        assert_eq!(step(&mut app, false), "aaaaaaaaa02", "round to the last");

        // Got (to play): for the one chosen only.
        app.choose_trailer(1, "aaaaaaaaa03");
        app.fetch_trailer(1, true);
        until(&mut app, "PV 2 got", |a| {
            a.trailer_have(1) == crate::party::Have::Ready
        });
        assert_eq!(app.trailers.to_play, Some(1));
        assert_eq!(app.trailers.ready[&1].video, "aaaaaaaaa03");
        app.choose_trailer(1, "aaaaaaaaa02");
        assert_eq!(app.trailer_have(1), crate::party::Have::Missing);
        assert_eq!(app.trailer_fetching(1), None);
        assert_eq!(app.open_trailer_file(1), None, "not the Teaser's");

        // A party's trailer: the party's, not the one chosen here.
        use crate::party::Episode;
        app.party.role = Some(super::super::party_ui::Role::Member(
            super::super::party_ui::tests::member(Some(Episode {
                series: 1,
                episode: TRAILER,
                title: "Lamp Street".into(),
                trailer: Some(mal("aaaaaaaaa03", "PV 2")),
            })),
        ));
        assert_eq!(app.trailer_to_get(1).unwrap().id, "aaaaaaaaa03");
        assert_eq!(app.trailer_have(1), crate::party::Have::Ready);
        app.party.role = None;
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
    /// instead. Leftovers from before: gone when the app starts. No yt-dlp:
    /// got first, nobody asked.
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

        // No yt-dlp at all (a build of the app without it): got, without
        // asking, then the trailer.
        let _net = crate::mock_http::mocked();
        let tools = app.tools_dir();
        let program = std::fs::read(crate::ytdlp::ours(&tools)).unwrap();
        let sum = crate::update::sha256(&crate::ytdlp::ours(&tools)).unwrap();
        std::fs::remove_dir_all(&tools).unwrap();
        let build = crate::ytdlp::build().unwrap();
        let reachable = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        let r = reachable.clone();
        let base = rt.block_on(crate::mock_http::mock(move |req| {
            if !r.load(Ordering::Relaxed) {
                return crate::mock_http::Resp::binary(503, Vec::new());
            }
            if req.target.ends_with("/SHA2-256SUMS") {
                let sums = format!("{sum}  {build}\n");
                return crate::mock_http::Resp::binary(200, sums.into_bytes());
            }
            crate::mock_http::Resp::binary(200, program.clone())
        }));
        *crate::ytdlp::BASE.lock().unwrap() = Some(base);
        app.trailers.instead = None;
        app.fetch_trailer(1, true);
        until(&mut app, "yt-dlp and the trailer got", |a| {
            a.trailers.to_play.is_some() || a.trailers.instead.is_some()
        });
        assert_eq!(app.trailers.to_play, Some(1));
        assert!(crate::ytdlp::ours(&tools).is_file());
        // Its releases out of reach too: why, and YouTube's player.
        app.trailers.to_play = None;
        app.duties();
        std::fs::remove_dir_all(&tools).unwrap();
        reachable.store(false, Ordering::Relaxed);
        app.fetch_trailer(1, true);
        until(&mut app, "yt-dlp tried", |a| a.trailers.instead.is_some());
        *crate::ytdlp::BASE.lock().unwrap() = None;
        let (id, why) = app.trailers.instead.clone().unwrap();
        assert_eq!(id, 1);
        assert!(why.starts_with("couldn't get yt-dlp: "), "{why}");
    }
}
