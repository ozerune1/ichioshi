//! What an entry of the calendar does without opening its page, once it's
//! out: played, streamed or read, and downloaded (or saved).
//!
//! An episode is downloaded as its anime's page would, without the page:
//! from SeaDex's best release if it has that episode, else from the first
//! of the releases found (torrents before direct downloads) that does; on
//! your servers, that release is handed to Sonarr or Radarr.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use super::library_ui::DownloadPlan;
use super::manga_ui::MangaAction;
use super::offline_ui::{OfflineAction, Saving};
use super::reader_ui::ReaderAction;
use super::servers_ui::{Pushed, ServersAction};
use super::vn_ui::VnAction;
use super::watching::PlayerAction;
use super::{Action, App, Msg};
use crate::browse::Media;
use crate::fallback::{self, ReleaseKind, SearchPlan};
use crate::library::{ArrRef, Watch};
use crate::manga::jobs::{Live, Phase};
use crate::mangadex::Chapter;
use crate::numbering::{self, From, Numbering};
use crate::nyaa::{self, TorrentId};
use crate::seadex::Anime;
use crate::usenet::indexers::NzbLink;

/// How long a download just started is said to be starting (its progress
/// is counted by then).
const STARTING: Duration = Duration::from_secs(20);
/// How many torrents' file lists are read, looking for an episode.
const LOOKED_IN: usize = 8;

/// What an entry's buttons do, and how what they started is going.
#[derive(Clone, Default)]
pub(super) struct Doing {
    /// Played or read: "▶ Play", "▶ Stream", "▶ Read Ch 51".
    pub(super) play: Option<(String, Action)>,
    /// Downloaded or saved: "↓ Download", "↓ Save 3".
    pub(super) get: Option<Get>,
    /// "Finding a release…", "Downloading 42%", "Saved".
    pub(super) state: Option<String>,
    /// The state's something gone wrong: why.
    pub(super) failed: Option<String>,
}

#[derive(Clone)]
pub(super) struct Get {
    pub(super) label: String,
    /// None: it can't be, now (why).
    pub(super) action: Option<Action>,
    pub(super) why: Option<String>,
}

impl Get {
    fn new(label: impl Into<String>, action: Action) -> Self {
        Self {
            label: label.into(),
            action: Some(action),
            why: None,
        }
    }
}

impl Doing {
    /// Whether there's nothing to do (or say).
    pub(super) fn is_empty(&self) -> bool {
        self.play.is_none() && self.get.is_none() && self.state.is_none()
    }

    fn said(&mut self, state: impl Into<String>) {
        self.state = Some(state.into());
    }

    fn failed(&mut self, state: &str, why: &str) {
        self.said(state);
        self.failed = Some(why.to_owned());
    }
}

/// An episode being downloaded from the calendar.
pub(super) enum Quick {
    /// Its release being looked for (`servers`: for Sonarr or Radarr).
    Finding {
        servers: bool,
    },
    /// Handed to what downloads it.
    Started(Instant),
    Failed(String),
}

/// A release that has the episode.
pub(super) struct Found {
    plan: DownloadPlan,
    /// Its torrent's NZBs, looked up (by its info hash).
    nzbs: Option<(String, Vec<NzbLink>)>,
    /// As Sonarr and Radarr take it (none: a site's episodes).
    release: Option<Pushed>,
}

/// The episode looked for.
struct Wanted {
    anime: Anime,
    episode: u32,
    numbering: Numbering,
    dual_audio: bool,
    torrents: bool,
    servers: bool,
}

impl App {
    // ── Anime ─────────────────────────────────────────────────────────

    /// What an episode that's out can do from the calendar, as its row on
    /// the anime's page can.
    pub(super) fn episode_doing(&self, m: &Media, n: u32) -> Doing {
        let id = m.id;
        let mut d = Doing::default();
        let adult = m.adult || self.is_adult(id);
        let series = self.library.find(id);
        let stats = self.pages.stats.get(&id);
        let resume = (self.watch_of(id, n)).and_then(Watch::resume_at).is_some();
        let play = |first: &str| {
            let label = if resume { "▶ Resume" } else { first };
            let play = PlayerAction::Play { id, episode: n };
            Some((label.to_owned(), Action::Player(play)))
        };
        if let Some(p) = stats.and_then(|s| s.progress.get(&n)) {
            d.said(format!("Downloading {:.0}%", p * 100.0));
            return d;
        }
        let here = stats.is_some_and(|s| s.episodes.contains_key(&n));
        // (The other library's, on this device.)
        if self.others_have(id, n) {
            d.play = play("▶ Play");
            return d;
        }
        if self.servers_mode() && !adult {
            let remote = series.and_then(|s| s.remote.as_ref());
            let known = remote.and_then(|r| r.episodes.get(&n));
            let on_jellyfin = known.is_some_and(|e| e.jellyfin.is_some());
            let copy = self.offline_copy(id, n).is_some();
            if on_jellyfin || copy {
                d.play = play("▶ Play");
                if !copy {
                    self.offline_doing(&mut d, id, n);
                }
                return d;
            }
            if here {
                d.said("Not on Jellyfin yet");
                return d;
            }
            if self.quick_doing(&mut d, id, n) {
                return d;
            }
            let busy = self.servers.busy.contains(&id);
            // (Sonarr can only look for episodes it knows of.)
            if remote.is_some_and(|r| matches!(r.arr, ArrRef::Radarr { .. }))
                || known.is_some_and(|e| e.arr_id.is_some())
            {
                let search = ServersAction::Search {
                    id,
                    episodes: vec![n],
                };
                d.get = Some(Get {
                    action: (!busy).then(|| Action::Servers(search.clone())),
                    ..Get::new("⌕ Search", Action::Servers(search.clone()))
                });
            } else if self.settings.torrents {
                let why = match self.server_owner(id) {
                    Some(_) => None,
                    None => self.why_not_addable(id),
                };
                let mut get = self.download_button(m, n, &d);
                if busy || why.is_some() {
                    get.action = None;
                }
                get.why = why;
                d.get = Some(get);
            }
            return d;
        }
        if here {
            d.play = play("▶ Play");
            return d;
        }
        if !adult && self.streamable(id, n) {
            d.play = play("▶ Stream");
        }
        if !self.quick_doing(&mut d, id, n) {
            d.get = Some(self.download_button(m, n, &d));
        }
        d
    }

    fn download_button(&self, m: &Media, episode: u32, d: &Doing) -> Get {
        let label = match d.failed {
            Some(_) => "↻ Try again",
            None => "↓ Download",
        };
        let media = Box::new(m.clone());
        Get::new(label, Action::GetEpisode { media, episode })
    }

    /// An episode's copy from Jellyfin: being saved, or to be.
    fn offline_doing(&self, d: &mut Doing, id: u64, n: u32) {
        let Some(job) = self.offline_job(id, n) else {
            let save = OfflineAction::Save {
                id,
                episodes: vec![n],
            };
            d.get = Some(Get::new("↓ Save offline", Action::Offline(save)));
            return;
        };
        match &job.state {
            Saving::Waiting => d.said("Waiting to save"),
            Saving::Getting => d.said(format!("Saving {:.0}%", job.fraction() * 100.0)),
            Saving::Failed(e) => {
                d.failed("Couldn't save", e);
                let retry = Action::Offline(OfflineAction::Retry(job.id));
                d.get = Some(Get::new("↻ Try again", retry));
            }
        }
    }

    /// How a download started from the calendar is going; whether it's
    /// under way.
    fn quick_doing(&self, d: &mut Doing, id: u64, n: u32) -> bool {
        match self.calendar.getting.get(&(id, n)) {
            Some(Quick::Finding { .. }) => {
                d.said("Finding a release…");
                true
            }
            Some(Quick::Started(at)) if at.elapsed() < STARTING => {
                d.said("Starting…");
                true
            }
            Some(Quick::Failed(why)) => {
                d.failed("Couldn't download", why);
                false
            }
            _ => false,
        }
    }

    /// Download an episode from the calendar: a release that has it looked
    /// for, then downloaded (see [`Self::quick_found`]).
    pub(super) fn get_episode(&mut self, m: &Media, episode: u32) {
        let id = m.id;
        let key = (id, episode);
        if matches!(self.calendar.getting.get(&key), Some(Quick::Finding { .. })) {
            return;
        }
        let anime = m.to_anime();
        let servers = self.servers_mode() && !(m.adult || self.is_adult(id));
        let wanted = Wanted {
            numbering: self.numbering(&anime),
            dual_audio: self.prefer_dual_audio(id),
            torrents: self.settings.torrents,
            anime,
            episode,
            servers,
        };
        let usenet = (self.usenet.active() && !servers)
            .then(|| (self.usenet.indexers.clone(), self.usenet.limit.clone()));
        self.calendar
            .getting
            .insert(key, Quick::Finding { servers });
        let http = self.http.clone();
        self.spawn(async move {
            let mut result = find(&http, &wanted).await;
            // On Usenet too, maybe (preferred, as on its page).
            if let Some((indexers, limit)) = usenet
                && let Ok(found) = &mut result
                && let DownloadPlan::Files(listing, _) = &found.plan
                && let Some(hash) = crate::engine::info_hash_of(&listing.torrent_bytes)
            {
                let _turn = limit.acquire_owned().await;
                let links = indexers.lookup(&hash, None).await;
                found.nzbs = Some((hash.to_ascii_lowercase(), links));
            }
            Msg::EpisodeFound {
                anime: Box::new(wanted.anime),
                episode,
                result: result.map(Box::new),
            }
        });
    }

    /// The release that has an episode asked for from the calendar, found
    /// (or not): downloaded.
    pub(super) fn quick_found(
        &mut self,
        anime: &Anime,
        episode: u32,
        result: Result<Box<Found>, String>,
    ) {
        let id = anime.anilist_id;
        let key = (id, episode);
        let Some(Quick::Finding { servers }) = self.calendar.getting.remove(&key) else {
            return;
        };
        let now = self.servers_mode() && !(anime.adult || self.is_adult(id));
        let ready = result.and_then(|found| {
            if servers != now {
                return Err("you switched to your other library".to_owned());
            }
            if servers {
                return Ok(found);
            }
            let torrent = !matches!(found.plan, DownloadPlan::Stream(_));
            if torrent && !self.usenet.active() {
                self.download_ready()?;
            }
            Ok(found)
        });
        let found = match ready {
            Ok(found) => found,
            Err(why) => {
                let what = match self.one_episode(anime) {
                    true => anime.title.clone(),
                    false => format!("episode {episode} of {}", anime.title),
                };
                self.set_error(format!("Couldn't download {what}: {why}"));
                self.calendar.getting.insert(key, Quick::Failed(why));
                return;
            }
        };
        if servers {
            self.push_releases(id, found.release.into_iter().collect());
            return;
        }
        if let Some((hash, links)) = found.nzbs {
            self.usenet.lookups.insert(hash, Some(links));
        }
        let direct = matches!(found.plan, DownloadPlan::Stream(_));
        self.begin_download(anime, found.plan);
        // (Not started: said why.)
        if direct || self.starting_download {
            let started = Quick::Started(Instant::now());
            self.calendar.getting.insert(key, started);
        }
    }

    /// A download couldn't be started: those of the calendar aren't
    /// starting any more.
    pub(super) fn quick_not_started(&mut self) {
        (self.calendar.getting).retain(|_, q| !matches!(q, Quick::Started(_)));
    }

    // ── Manga ─────────────────────────────────────────────────────────

    /// Every chapter being saved, by its ID.
    pub(super) fn chapter_jobs(&self) -> HashMap<String, Live> {
        (self.manga.jobs.views().into_iter())
            .map(|v| (v.job.chapter.id, v.live))
            .collect()
    }

    /// What a day's chapters of a manga can do from the calendar: read
    /// from the first not read (`unread`; all read: the first), and saved.
    pub(super) fn chapters_doing(
        &self,
        id: u64,
        chapters: &[&Chapter],
        unread: Option<&Chapter>,
        jobs: &HashMap<String, Live>,
    ) -> Doing {
        let mut d = Doing::default();
        let here = |c: &Chapter| {
            self.manga.local_book(id, &c.key()).is_some() || self.in_saved_volume(id, c)
        };
        if let Some(c) = unread.or(chapters.first().copied()) {
            // (Several: which of them is read first.)
            let which = match (&c.number, chapters.len()) {
                (Some(n), 2..) => format!(" Ch {n}"),
                _ => String::new(),
            };
            let going = (self.read_mark(id, &c.key())).is_some_and(|m| !m.done && m.page > 0);
            let label = if c.external.is_some() && !here(c) {
                format!("Read{which} ↗")
            } else if going {
                format!("▶ Continue{which}")
            } else {
                format!("▶ Read{which}")
            };
            let chapter = Box::new(c.clone());
            let open = ReaderAction::OpenChapter { id, chapter };
            d.play = Some((label, Action::Reader(open)));
        }
        let missing: Vec<&Chapter> = (chapters.iter().copied())
            .filter(|c| c.external.is_none() && !here(c))
            .collect();
        if missing.is_empty() {
            if chapters.iter().any(|c| here(c)) {
                d.said("Saved");
            }
            return d;
        }
        let going: Vec<&Live> = missing.iter().filter_map(|c| jobs.get(&c.id)).collect();
        let active: Vec<&&Live> = going.iter().filter(|l| l.active()).collect();
        if !active.is_empty() {
            let done: f32 = active.iter().map(|l| l.fraction()).sum();
            d.said(format!("Saving {:.0}%", done / active.len() as f32 * 100.0));
            return d;
        }
        let why = going.iter().find_map(|l| match &l.phase {
            Phase::Failed(why) => Some(why.as_str()),
            _ => None,
        });
        if let Some(why) = why {
            d.failed("Couldn't save", why);
        } else if going.iter().any(|l| l.phase == Phase::Paused) {
            d.said("Saving paused");
        }
        let label = match (why, missing.len()) {
            (Some(_), _) => "↻ Try again".to_owned(),
            (None, 1) => "↓ Save".to_owned(),
            (None, n) => format!("↓ Save {n}"),
        };
        let save = MangaAction::SaveChapters {
            id,
            chapters: missing.into_iter().cloned().collect(),
        };
        d.get = Some(Get::new(label, Action::Manga(save)));
        d
    }

    // ── Visual novels ─────────────────────────────────────────────────

    /// What a visual novel can do from the calendar: played when it's
    /// here, else downloaded from the store you own it on.
    pub(super) fn vn_doing(&self, id: u32) -> Doing {
        let mut d = Doing::default();
        let s = &self.vn;
        if let Some(going) = s.downloads.get(&id) {
            d.said(going.said());
            return d;
        }
        if let Some(why) = s.errors.get(&id) {
            d.failed("Couldn't download", why);
        }
        let act = |a: VnAction| Action::Vn(a);
        if let Some(game) = s.library.find(id).and_then(|e| e.installed.as_ref()) {
            if game.unplayable_here().is_none() {
                d.play = Some(("▶ Play".into(), act(VnAction::Play(id))));
            }
            d.state = None;
            d.failed = None;
            return d;
        }
        // (Put in the library to be downloaded: known enough for that.)
        let known = s.vn(id).is_some();
        let steam = s.steam_apps(id).first().copied();
        if known && s.gog_owned_product(id).is_some() {
            d.get = Some(Get::new("↓ Download", act(VnAction::Download(id))));
        } else if known && s.phone_steam_app(id).is_some() {
            let get = act(VnAction::SteamPhoneDownload(id));
            d.get = Some(Get::new("↓ Download", get));
        } else if let Some(app) = steam.filter(|_| !cfg!(target_os = "android")) {
            if s.steam_installed.contains(&app) {
                let play = act(VnAction::SteamPlay(id));
                d.play = Some(("▶ Play on Steam".into(), play));
            } else if s.steam_owned.contains(&app) {
                let get = act(VnAction::SteamInstall(id));
                d.get = Some(Get::new("↓ Install with Steam", get));
            }
        }
        if d.get.is_none() {
            d.state = None;
            d.failed = None;
        }
        d
    }
}

/// The first release that has an episode: SeaDex's, then the others found
/// (torrents before direct downloads).
async fn find(http: &reqwest::Client, w: &Wanted) -> Result<Found, String> {
    let id = w.anime.anilist_id;
    let mut read = 0;
    let mut problem = None;
    let mut numbering = w.numbering;
    if numbering.unknown() && w.torrents {
        let split = numbering::split(http, id).await;
        numbering.split = Some(split.map_err(|e| format!("{e:#}"))?);
    }
    // The torrent, if the episode's in it.
    // (`found`: by its show's name, this.)
    let in_torrent = async |torrent: TorrentId, found: Option<&str>| {
        let bytes = nyaa::fetch_torrent(http, torrent).await?;
        let listing = crate::engine::listing_from_bytes(bytes)?;
        let from = match found {
            Some(_) => From::Search,
            None => From::Its,
        };
        let files = listing.episodes(&numbering, from, found);
        let file = files.get(&w.episode).copied();
        anyhow::Ok(file.map(|f| (listing, vec![f])))
    };
    if w.torrents {
        let entry = match crate::seadex::fetch_entries(http, &[id]).await {
            Ok(mut entries) => entries.remove(&id),
            Err(e) => {
                tracing::warn!("couldn't look it up on SeaDex: {e:#}");
                None
            }
        };
        if let Some(entry) = entry {
            for i in entry.ranked(w.dual_audio) {
                let r = &entry.releases[i];
                let Some(torrent) = r.nyaa_id().map(TorrentId::nyaa) else {
                    continue;
                };
                if read == LOOKED_IN / 2 {
                    break;
                }
                read += 1;
                match in_torrent(torrent, None).await {
                    Ok(Some((listing, files))) => {
                        let release = (
                            listing.name.clone(),
                            nyaa::torrent_url(torrent),
                            r.info_hash_hex().map(nyaa::magnet).unwrap_or_default(),
                            r.total_size(),
                        );
                        return Ok(Found {
                            plan: DownloadPlan::Files(listing, files),
                            nzbs: None,
                            release: Some(release),
                        });
                    }
                    Ok(None) => {}
                    Err(e) => problem = Some(format!("{e:#}")),
                }
            }
        }
    }
    let mut plan = SearchPlan::for_anime(&w.anime);
    plan.torrents = w.torrents;
    plan.numbering = numbering;
    let releases = fallback::find_releases(http, &plan, w.dual_audio)
        .await
        .map_err(|e| format!("{e:#}"))?;
    for r in releases.into_iter().filter(|r| r.usable()) {
        let pushed = |i: &nyaa::NyaaItem| {
            let url = nyaa::torrent_url(i.torrent());
            Some((i.title.clone(), url, i.magnet(), i.size))
        };
        match r.kind {
            ReleaseKind::Episodes(items) => {
                if let Some((n, item)) = items.into_iter().find(|(n, _)| *n == w.episode) {
                    return Ok(Found {
                        release: pushed(&item),
                        plan: DownloadPlan::Items(vec![(n, item)]),
                        nzbs: None,
                    });
                }
            }
            ReleaseKind::Torrent { item, episodes } => {
                let other = episodes.is_some_and(|(a, b)| !(a..=b).contains(&w.episode));
                if other || read == LOOKED_IN {
                    continue;
                }
                read += 1;
                match in_torrent(item.torrent(), Some(&item.title)).await {
                    Ok(Some((listing, files))) => {
                        return Ok(Found {
                            release: pushed(&item),
                            plan: DownloadPlan::Files(listing, files),
                            nzbs: None,
                        });
                    }
                    Ok(None) => {}
                    Err(e) => problem = Some(format!("{e:#}")),
                }
            }
            // (Downloaded here, not by Sonarr or Radarr.)
            ReleaseKind::Stream { .. } if w.servers => {}
            ReleaseKind::Stream { episodes, .. } => {
                if let Some(ep) = episodes.into_iter().find(|e| e.episode == w.episode) {
                    return Ok(Found {
                        plan: DownloadPlan::Stream(vec![ep]),
                        nzbs: None,
                        release: None,
                    });
                }
            }
        }
    }
    Err(problem.unwrap_or_else(|| "no release has it yet. Try again later".to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The twelfth episode of a season's second half, from a release that
    /// counts the season through: its twenty-fourth.
    #[tokio::test]
    #[allow(
        clippy::await_holding_lock,
        reason = "the lock orders whole tests, each on its own runtime"
    )]
    async fn finds_a_later_parts_episode() {
        use crate::debrid::jobs::tests::make_torrent;
        use crate::mock_http::{Resp, mock, reply};
        use serde_json::json;
        let named: Vec<(String, u64)> = (1..=24)
            .map(|n| (format!("Night Tide S02E{n:02}.mkv"), 1000))
            .collect();
        let files: Vec<(&str, u64)> = named.iter().map(|(n, l)| (n.as_str(), *l)).collect();
        let whole = make_torrent("Night Tide S02", &files);
        let base = mock(move |req| match req.target.split('?').next().unwrap() {
            "/anilist" => reply(
                200,
                json!({"data": {"Media": {"format": "TV", "episodes": 12,
                    "title": {"romaji": "Night Tide 2nd Season Part 2"},
                    "relations": {"edges": [{"relationType": "PREQUEL", "node":
                        {"id": 8, "type": "ANIME", "format": "TV", "episodes": 12,
                         "title": {"romaji": "Night Tide 2nd Season"}}}]}}}}),
            ),
            "/download/5.torrent" => Resp::binary(200, whole.clone()),
            p if p.starts_with("/nyaa") => Resp::html(
                200,
                r#"<rss xmlns:nyaa="https://nyaa.si/xmlns/nyaa" version="2.0"><channel>
                <item><title>[Lamps] Night Tide S2 (01-24) [1080p]</title>
                <guid>https://nyaa.si/view/5</guid><nyaa:seeders>9</nyaa:seeders>
                <nyaa:infoHash>0000000000000000000000000000000000000005</nyaa:infoHash>
                <nyaa:size>1 GiB</nyaa:size><nyaa:trusted>No</nyaa:trusted>
                <nyaa:remake>No</nyaa:remake></item></channel></rss>"#,
            ),
            _ => reply(404, json!({})),
        })
        .await;
        let _net = crate::mock_http::mocked();
        let nowhere = || "http://127.0.0.1:9".to_owned();
        *crate::reanime::BASE.lock().unwrap() = Some(nowhere());
        *crate::ddl::anipm::BASES.lock().unwrap() = Some((nowhere(), nowhere()));
        *crate::ddl::anizone::BASE.lock().unwrap() = Some(nowhere());
        *crate::seadex::SEADEX_BASE.lock().unwrap() = Some(format!("{base}/seadex"));
        *crate::seadex::ANILIST_BASE.lock().unwrap() = Some(format!("{base}/anilist"));
        *nyaa::SEARCH_BASE.lock().unwrap() = Some(format!("{base}/nyaa"));
        *nyaa::DOWNLOAD_BASE.lock().unwrap() = Some(base.clone());
        let title = "Night Tide 2nd Season Part 2".to_owned();
        let anime = Anime {
            anilist_id: 9,
            title: title.clone(),
            alt_title: None,
            romaji: Some(title.clone()),
            english: None,
            format: Some("TV".into()),
            year: None,
            episodes: Some(12),
            cover_small: None,
            cover_large: None,
            entry: None,
            adult: false,
        };
        let wanted = Wanted {
            numbering: Numbering::new([title.as_str()], false, Some(12), None),
            anime,
            episode: 12,
            dual_audio: false,
            torrents: true,
            servers: false,
        };
        let found = find(&reqwest::Client::new(), &wanted).await;
        *crate::reanime::BASE.lock().unwrap() = None;
        *crate::ddl::anipm::BASES.lock().unwrap() = None;
        *crate::ddl::anizone::BASE.lock().unwrap() = None;
        *crate::seadex::SEADEX_BASE.lock().unwrap() = None;
        *crate::seadex::ANILIST_BASE.lock().unwrap() = None;
        *nyaa::SEARCH_BASE.lock().unwrap() = None;
        *nyaa::DOWNLOAD_BASE.lock().unwrap() = None;
        let Ok(Found {
            plan: DownloadPlan::Files(listing, files),
            ..
        }) = found
        else {
            panic!("no torrent: {:?}", found.err())
        };
        let names: Vec<&str> = (listing.files.iter())
            .filter(|f| files.contains(&f.index))
            .map(|f| f.path.as_str())
            .collect();
        assert_eq!(names, ["Night Tide S02E24.mkv"]);
    }
}
