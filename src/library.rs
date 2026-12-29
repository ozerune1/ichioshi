//! Your anime library: the series you've added, each with its own folder
//! under the library folder, the downloads that belong to it, its language
//! preferences, and its AniList details. Saved as JSON in the app's state
//! folder.
//!
//! The first version of this file only remembered which AniList anime each
//! torrent belonged to (by info hash); that's read and turned into series.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::engine::sanitize_folder_name;
use crate::prefs::LangPrefs;

/// Which anime something belongs to (names remuxes).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnimeRef {
    pub anilist_id: u64,
    pub english: Option<String>,
    pub romaji: Option<String>,
}

impl AnimeRef {
    /// The English title, or the romaji one if AniList has no English title.
    pub fn title(&self) -> Option<&str> {
        self.english.as_deref().or(self.romaji.as_deref())
    }
}

/// AniList's details about a series.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Details {
    /// The anime on MyAnimeList.
    pub id_mal: Option<u64>,
    pub native: Option<String>,
    pub synonyms: Vec<String>,
    /// Plain text.
    pub description: Option<String>,
    pub genres: Vec<String>,
    /// Out of 100.
    pub score: Option<u32>,
    /// FINISHED, RELEASING, NOT_YET_RELEASED, CANCELLED, HIATUS.
    pub status: Option<String>,
    pub format: Option<String>,
    pub episodes: Option<u32>,
    /// Minutes per episode.
    pub duration: Option<u32>,
    pub season: Option<String>,
    pub year: Option<i32>,
    pub source: Option<String>,
    pub studios: Vec<String>,
    pub start_date: Option<String>,
    pub end_date: Option<String>,
    /// The next episode and when it airs (Unix time).
    pub next_episode: Option<(u32, i64)>,
    pub cover: Option<String>,
    pub banner: Option<String>,
    /// Episode titles and air times, where known.
    pub episode_list: Vec<EpisodeInfo>,
    /// AniList's users' recommendations, most recommended first.
    pub recommendations: Vec<crate::browse::Media>,
    /// Its trailer, where AniList links one.
    pub trailer: Option<Trailer>,
    /// A manga's chapters and volumes, as AniList counts them.
    pub chapters: Option<u32>,
    pub volumes: Option<u32>,
    /// Where it's from ("JP", "KR").
    pub country: Option<String>,
    /// Who made it, and what they did ("Story & Art"), most relevant first.
    pub staff: Vec<(String, String)>,
    /// Where it is in its season (`None`: not known), when AniList has
    /// the season in parts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub split: Option<crate::numbering::Split>,
    /// Which of the app's questions to AniList these answer
    /// ([`Details::ASKED`] is the latest): details saved from an earlier
    /// one (before recommendations or trailers were asked for) aren't
    /// fresh.
    pub asked: u32,
    /// When these were fetched (Unix time).
    pub fetched: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EpisodeInfo {
    pub number: u32,
    pub title: Option<String>,
    /// When it aired (or airs), Unix time.
    pub airs: Option<i64>,
}

impl Details {
    /// The latest of the app's questions to AniList (1: recommendations
    /// asked for; 2: its trailer too; 3: its season's other parts).
    pub const ASKED: u32 = 3;

    pub fn episode(&self, number: u32) -> Option<&EpisodeInfo> {
        self.episode_list.iter().find(|e| e.number == number)
    }

    /// Episodes out so far: all of them once it's finished.
    pub fn aired(&self) -> Option<u32> {
        match (self.status.as_deref(), self.next_episode) {
            (_, Some((next, _))) => Some(next.saturating_sub(1)),
            (Some("NOT_YET_RELEASED"), _) => Some(0),
            _ => self.episodes,
        }
    }

    /// Whether it's 18+ by its genres (AniList's for 18+ titles).
    pub fn is_adult(&self) -> bool {
        self.genres.iter().any(|g| g == crate::browse::ADULT_GENRE)
    }
}

/// A trailer, as AniList links it: a video on YouTube or Dailymotion (or
/// one of MyAnimeList's, on YouTube).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Trailer {
    /// "youtube" or "dailymotion".
    pub site: String,
    /// The video's ID there.
    pub id: String,
    /// A picture from it.
    pub thumbnail: Option<String>,
    /// What it's called, where that's known ("PV 2", "Teaser"):
    /// MyAnimeList's name for it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

impl Trailer {
    /// AniList's (`trailer { id site thumbnail }`), if it's a video on a
    /// site it can be played from, with an ID that can only be one.
    pub fn of_anilist(t: &serde_json::Value) -> Option<Trailer> {
        let site = t["site"].as_str()?.trim().to_ascii_lowercase();
        let id = t["id"].as_str()?.trim();
        let fits = match site.as_str() {
            "youtube" => crate::ddl::youtube::is_video_id(id),
            "dailymotion" => {
                (1..=32).contains(&id.len()) && id.chars().all(|c| c.is_ascii_alphanumeric())
            }
            _ => false,
        };
        if !fits {
            return None;
        }
        let thumbnail = t["thumbnail"]
            .as_str()
            .map(str::trim)
            .filter(|u| u.starts_with("https://") || u.starts_with("http://"))
            .map(str::to_owned);
        Some(Trailer {
            site,
            id: id.to_owned(),
            thumbnail,
            name: None,
        })
    }

    /// Itself, if it's what AniList could have linked (one from someone
    /// else, a party's host, is checked as AniList's is), with its name
    /// if it's a short line.
    pub fn checked(&self) -> Option<Trailer> {
        let mut t = Self::of_anilist(&serde_json::json!({
            "site": self.site,
            "id": self.id,
            "thumbnail": self.thumbnail,
        }))?;
        t.name = self.name.as_deref().and_then(trailer_name);
        Some(t)
    }

    /// What it's called: its name, else "Trailer".
    pub fn label(&self) -> &str {
        self.name.as_deref().unwrap_or("Trailer")
    }

    /// Its site, by name.
    pub fn site_name(&self) -> &'static str {
        match self.site.as_str() {
            "youtube" => "YouTube",
            _ => "Dailymotion",
        }
    }

    /// Its YouTube video (it's played in YouTube's own player).
    pub fn youtube(&self) -> Option<&str> {
        (self.site == "youtube" && crate::ddl::youtube::is_video_id(&self.id))
            .then_some(self.id.as_str())
    }

    /// Its page on its site.
    pub fn page(&self) -> String {
        match self.youtube() {
            Some(v) => format!("https://www.youtube.com/watch?v={v}"),
            None => format!("https://www.dailymotion.com/video/{}", self.id),
        }
    }

    /// A picture from it: AniList's, or else its site's (YouTube's is
    /// 4:3 with bars above and below a 16:9 picture: shown cropped to
    /// 16:9, they're gone).
    pub fn picture(&self) -> String {
        match (&self.thumbnail, self.youtube()) {
            (Some(t), _) => t.clone(),
            (None, Some(v)) => format!("https://i.ytimg.com/vi/{v}/hqdefault.jpg"),
            (None, None) => format!("https://www.dailymotion.com/thumbnail/video/{}", self.id),
        }
    }
}

/// A trailer's name, if it's a short line of text (trimmed).
pub fn trailer_name(name: &str) -> Option<String> {
    let name = name.trim();
    (!name.is_empty() && name.chars().count() <= 80 && !name.chars().any(char::is_control))
        .then(|| name.to_owned())
}

/// A file whose default tracks have been set: with which preferences, and
/// the file's size and modification time then (a changed file is redone).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Applied {
    pub key: String,
    pub len: u64,
    pub modified: i64,
    /// Why it couldn't be done (not Matroska, say); not retried until the file changes.
    #[serde(default)]
    pub error: Option<String>,
    /// What the first edit in place replaced, so the file can be read back
    /// as it came (`crate::party_seed`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original: Option<Original>,
}

/// Bytes a file had at `at`, before it was edited there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Original {
    pub at: u64,
    /// Base64.
    pub bytes: String,
}

impl Original {
    pub fn new(at: u64, bytes: &[u8]) -> Self {
        use base64::Engine as _;
        Self {
            at,
            bytes: base64::engine::general_purpose::STANDARD.encode(bytes),
        }
    }

    pub fn decoded(&self) -> Option<crate::mkv::Replaced> {
        use base64::Engine as _;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(&self.bytes)
            .ok()?;
        Some((self.at, bytes))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Series {
    pub anilist_id: u64,
    pub english: Option<String>,
    pub romaji: Option<String>,
    /// Its folder in the library.
    pub folder: PathBuf,
    /// When it was added (Unix time).
    #[serde(default)]
    pub added: i64,
    #[serde(default)]
    pub cover: Option<String>,
    #[serde(default)]
    pub format: Option<String>,
    #[serde(default)]
    pub year: Option<i32>,
    #[serde(default)]
    pub episodes: Option<u32>,
    /// Its own language preferences (else the library's).
    #[serde(default)]
    pub prefs: Option<LangPrefs>,
    /// Torrents downloaded for it, by info hash.
    #[serde(default)]
    pub downloads: BTreeSet<String>,
    #[serde(default)]
    pub details: Option<Details>,
    /// Files whose default tracks are set, by path within the folder.
    #[serde(default)]
    pub applied: BTreeMap<String, Applied>,
    /// How far each episode has been watched, by episode number.
    #[serde(default)]
    pub watched: BTreeMap<u32, Watch>,
    /// Episodes marked watched (true) or not (false) by hand: over what's
    /// been watched here and what your lists say.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub marks: BTreeMap<u32, bool>,
    /// Where it is on your servers (when the library is there).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote: Option<Remote>,
    /// Each episode file's release, by path within the folder.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub releases: BTreeMap<String, Described>,
    /// Copies of episodes on the servers kept here, to watch offline.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub offline: BTreeMap<u32, PathBuf>,
    /// An 18+ series: always in a folder here, even when the library is
    /// on your servers (it's never sent to Sonarr or Jellyfin).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub adult: bool,
    /// AniList has it as 18+, but it's on your servers (so `adult`, which
    /// keeps a series here, isn't set).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub adult_there: bool,
}

/// Who released an episode's file, and how: its group, BD or WEB, dual
/// audio, censored or not (`None`: not known).
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct EpisodeRelease {
    pub group: Option<String>,
    /// "BD" or "WEB".
    pub source: Option<String>,
    /// Two languages' audio (or more): as its audio tracks say when they're
    /// known, else as its name says.
    pub dual_audio: Option<bool>,
    /// Its audio's languages (ISO 639-2), as its tracks say: empty when
    /// they're not known.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub audio: Vec<String>,
    pub censored: Option<bool>,
}

impl EpisodeRelease {
    /// What a release's names say (the file's, then its folders'), and its
    /// audio languages if they're known (ISO 639-2).
    pub fn from_names(names: &[&str], audio: Option<&[String]>) -> Self {
        let parsed: Vec<crate::title::ParsedTitle> =
            names.iter().map(|n| crate::title::parse(n)).collect();
        let source = parsed
            .iter()
            .map(|p| p.source.label())
            .find(|l| !l.is_empty())
            .map(str::to_owned);
        // The tracks' languages, each once; an unlabelled track says nothing.
        let mut langs: Vec<String> = Vec::new();
        for l in audio.unwrap_or_default() {
            let l = audio_language(l);
            if !matches!(l.as_str(), "und" | "zxx" | "mul" | "mis") && !langs.contains(&l) {
                langs.push(l);
            }
        }
        // The tracks are what's in the file: its name (and its group's
        // habits) only when they aren't known. "Multi-Subs" in a name is
        // subtitles, and a name can say dual audio of a file that isn't.
        let dual_audio = if langs.is_empty() {
            parsed
                .iter()
                .any(|p| p.dual_audio || p.multi_audio)
                .then_some(true)
        } else {
            Some(langs.len() >= 2)
        };
        Self {
            group: parsed.iter().find_map(|p| p.group.clone()),
            source,
            dual_audio,
            audio: langs,
            censored: names.iter().find_map(|n| crate::title::censored(n)),
        }
    }

    /// Its audio, in words: "Dual audio", "Japanese only" (`None`: not
    /// known).
    pub fn audio_label(&self) -> Option<String> {
        match (self.dual_audio?, self.audio.as_slice()) {
            (true, _) => Some("Dual audio".into()),
            (false, [only]) => Some(format!("{} only", crate::remux::language_name(only))),
            (false, _) => None,
        }
    }

    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// A language code ("jpn") from what a track or a server says: a code
/// ("ja", "jpn") or a name ("Japanese").
fn audio_language(l: &str) -> String {
    let code = crate::remux::normalize_language(l);
    if code.len() <= 3 {
        return code;
    }
    crate::prefs::LANGUAGES
        .iter()
        .find(|c| crate::remux::language_name(c).eq_ignore_ascii_case(l.trim()))
        .map_or(code, |c| (*c).to_owned())
}

/// How episode files' releases are read now: ones read before are read
/// again. (2: the audio tracks over the name, which took "Multi-Subs" for
/// dual audio.)
pub const DESCRIBED: u32 = 2;

/// An episode file's release, as read (redone when the file changes size,
/// or when [`DESCRIBED`] does).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Described {
    pub len: u64,
    pub release: EpisodeRelease,
    /// How it was read: [`DESCRIBED`] (missing in ones read before 2).
    pub version: u32,
}

impl Described {
    /// Whether it's of a file this long, read the way they're read now.
    pub fn current(&self, len: u64) -> bool {
        self.len == len && self.version == DESCRIBED
    }
}

/// What a file on disk is: from its name, its folders' names (within the
/// series' folder) and its audio tracks.
pub fn describe_file(path: &Path, rel: &str) -> EpisodeRelease {
    let mut names: Vec<&str> = rel.rsplit('/').collect();
    // File name first, without its extension.
    if let Some(first) = names.first_mut() {
        *first = first.rsplit_once('.').map_or(*first, |(stem, _)| stem);
    }
    // (Not commentary or audio description: a director's commentary in
    // English doesn't make a Japanese-only file dual audio.)
    let audio: Option<Vec<String>> = crate::mkv::probe(path).ok().map(|info| {
        info.tracks
            .iter()
            .filter(|t| t.kind == crate::mkv::TrackKind::Audio && !crate::prefs::audio_extra(t))
            .map(crate::prefs::track_language)
            .collect()
    });
    EpisodeRelease::from_names(&names, audio.as_deref())
}

/// A series on your servers: Sonarr's series (one season of it) or
/// Radarr's film, and Jellyfin's.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Remote {
    pub arr: ArrRef,
    /// Its folder on the server.
    pub path: String,
    /// Its page's name in Sonarr or Radarr.
    pub slug: String,
    pub monitored: bool,
    /// Jellyfin's series or film.
    pub jellyfin: Option<String>,
    /// Its episodes, by AniList's numbering (a film is episode 1).
    pub episodes: BTreeMap<u32, RemoteEpisode>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ArrRef {
    /// The series in Sonarr; which TVDB season this anime is, and how many
    /// of the season's episodes come before its first.
    Sonarr {
        id: u64,
        tvdb: u64,
        season: u32,
        offset: u32,
    },
    Radarr {
        id: u64,
        tmdb: u64,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RemoteEpisode {
    /// Sonarr's episode.
    pub arr_id: Option<u64>,
    pub monitored: bool,
    /// Its file: name and size.
    pub file: Option<(String, u64)>,
    /// The file in Sonarr or Radarr.
    #[serde(default)]
    pub file_id: Option<u64>,
    /// Its release (as Sonarr or Radarr has it).
    #[serde(default)]
    pub release: Option<EpisodeRelease>,
    /// Jellyfin's episode (or film).
    pub jellyfin: Option<String>,
}

/// How far an episode has been watched.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Watch {
    /// Where it was left (seconds).
    pub position: f64,
    pub duration: f64,
    /// Seen to the end (or into the ending).
    pub done: bool,
    /// When (Unix time).
    pub at: i64,
}

impl Series {
    /// How many episodes have been seen here: watched to the end or marked
    /// watched, less those marked not.
    pub fn seen_here(&self) -> usize {
        let done = self
            .watched
            .iter()
            .filter(|(e, w)| w.done && self.marks.get(e) != Some(&false))
            .count();
        let marked = self
            .marks
            .iter()
            .filter(|(e, m)| **m && !self.watched.get(e).is_some_and(|w| w.done))
            .count();
        done + marked
    }
}

impl Watch {
    /// Where to start again: where it was left, unless that's the very
    /// beginning or the end.
    pub fn resume_at(&self) -> Option<f64> {
        (!self.done
            && self.position > 10.0
            && (self.duration <= 0.0 || self.position < self.duration - 30.0))
            .then_some(self.position)
    }
}

impl Series {
    pub fn title(&self) -> &str {
        self.english
            .as_deref()
            .or(self.romaji.as_deref())
            .unwrap_or("Untitled")
    }

    pub fn anime_ref(&self) -> AnimeRef {
        AnimeRef {
            anilist_id: self.anilist_id,
            english: self.english.clone(),
            romaji: self.romaji.clone(),
        }
    }

    /// A film, or anything else that's one episode.
    pub fn one_episode(&self) -> bool {
        let d = self.details.as_ref();
        self.episodes.or(d.and_then(|d| d.episodes)) == Some(1)
            || self
                .format
                .as_deref()
                .or(d.and_then(|d| d.format.as_deref()))
                == Some("MOVIE")
    }

    /// How its files' episodes are numbered.
    pub fn numbering(&self) -> crate::numbering::Numbering {
        let d = self.details.as_ref();
        crate::numbering::Numbering::new(
            [&self.romaji, &self.english]
                .into_iter()
                .flatten()
                .map(String::as_str),
            self.one_episode(),
            d.and_then(|d| d.episodes).or(self.episodes),
            d.and_then(|d| d.split),
        )
    }

    /// A folder of videos as a series no library has: named after its
    /// folder, with no ID.
    pub fn of_folder(folder: &Path, episodes: Option<u32>) -> Self {
        let name = folder.file_name().unwrap_or_default().to_string_lossy();
        Self {
            anilist_id: 0,
            english: Some(name.into_owned()),
            romaji: None,
            folder: folder.to_owned(),
            added: 0,
            cover: None,
            format: None,
            year: None,
            episodes,
            prefs: None,
            downloads: BTreeSet::new(),
            details: None,
            applied: BTreeMap::new(),
            watched: BTreeMap::new(),
            marks: BTreeMap::new(),
            remote: None,
            releases: BTreeMap::new(),
            offline: BTreeMap::new(),
            adult: false,
            adult_there: false,
        }
    }

    /// Whether it's 18+, kept here or on your servers: marked as one, or
    /// one by AniList's genres (a server's, read before it was marked).
    pub fn is_adult(&self) -> bool {
        self.adult || self.adult_there || self.details.as_ref().is_some_and(Details::is_adult)
    }

    /// The video files in its folder (and folders inside it), sorted.
    pub fn video_files(&self) -> Vec<PathBuf> {
        let mut files = Vec::new();
        collect_videos(&self.folder, 3, &mut files);
        files.sort();
        files
    }
}

/// The subtitle files that go with a video: beside it, named as it is
/// ("<stem>.ass"), or with a language between ("<stem>.en.ass",
/// "<stem>.pt-BR.srt"), as episodes from streaming sites come. Not another
/// episode's ("<stem>.5.ass" is episode 1.5's, not 1's).
pub fn sidecars(video: &Path) -> Vec<PathBuf> {
    let (Some(dir), Some(stem)) = (video.parent(), video.file_stem()) else {
        return Vec::new();
    };
    let stem = stem.to_string_lossy();
    let language = |code: &str| {
        let mut parts = code.split('-');
        let first = parts.next().unwrap_or_default();
        (2..=3).contains(&first.len())
            && first.chars().all(|c| c.is_ascii_alphabetic())
            && parts
                .all(|p| (2..=4).contains(&p.len()) && p.chars().all(|c| c.is_ascii_alphanumeric()))
    };
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let Some(ext) = p
                .extension()
                .map(|e| e.to_string_lossy().to_ascii_lowercase())
            else {
                return false;
            };
            if !matches!(ext.as_str(), "ass" | "ssa" | "srt" | "vtt") || !p.is_file() {
                return false;
            }
            let name = p.file_stem().unwrap_or_default().to_string_lossy();
            name == stem
                || name
                    .strip_prefix(&*stem)
                    .and_then(|rest| rest.strip_prefix('.'))
                    .is_some_and(language)
        })
        .collect();
    found.sort();
    found
}

fn collect_videos(dir: &Path, depth: u32, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let path = e.path();
        let name = e.file_name();
        // Staging folders and partial downloads aren't episodes yet.
        if name.to_string_lossy().starts_with('.') {
            continue;
        }
        // Linked episodes count too: follow symlinks.
        let kind = match e.file_type() {
            Ok(t) if t.is_symlink() => std::fs::metadata(&path).map(|m| m.file_type()),
            other => other,
        };
        match kind {
            Ok(t) if t.is_dir() && depth > 0 => collect_videos(&path, depth - 1, out),
            Ok(t) if t.is_file() && crate::remux::is_video(&path) => out.push(path),
            _ => {}
        }
    }
}

/// What to know about an anime to add it.
#[derive(Debug, Clone, Default)]
pub struct NewSeries {
    pub anilist_id: u64,
    pub english: Option<String>,
    pub romaji: Option<String>,
    pub cover: Option<String>,
    pub format: Option<String>,
    pub year: Option<i32>,
    pub episodes: Option<u32>,
    /// An 18+ anime (kept local).
    pub adult: bool,
}

/// A series' folder under `root`: its title as this system can name it,
/// then with its year, then its AniList ID, until one isn't `taken`.
pub fn series_folder(
    root: &Path,
    title: &str,
    year: Option<i32>,
    anilist_id: u64,
    taken: impl Fn(&Path) -> bool,
) -> PathBuf {
    let name = sanitize_folder_name(title);
    let plain = root.join(&name);
    if !taken(&plain) {
        return plain;
    }
    match year.map(|y| root.join(format!("{name} ({y})"))) {
        Some(p) if !taken(&p) => p,
        _ => root.join(format!("{name} [{anilist_id}]")),
    }
}

#[derive(Default, Serialize, Deserialize)]
struct Saved {
    series: Vec<Series>,
    /// Series you took out: not brought back by your servers (Sonarr and
    /// Radarr still having them), nor by the other library's 18+ series,
    /// until you add them again yourself.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    removed: BTreeSet<u64>,
}

pub struct Library {
    path: PathBuf,
    pub series: Vec<Series>,
    /// (See Saved::removed.)
    removed: BTreeSet<u64>,
}

impl Library {
    /// Load from `path`; series added from the old format get folders
    /// under `root`. A missing or unreadable file gives an empty library.
    pub fn load(path: PathBuf, root: &Path) -> Self {
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        let (series, removed) = if text.trim().is_empty() {
            Default::default()
        } else if let Ok(saved) = serde_json::from_str::<Saved>(&text) {
            (saved.series, saved.removed)
        } else if let Ok(old) = serde_json::from_str::<HashMap<String, AnimeRef>>(&text) {
            let mut lib = Self {
                path: path.clone(),
                series: Vec::new(),
                removed: BTreeSet::new(),
            };
            let mut old: Vec<(String, AnimeRef)> = old.into_iter().collect();
            old.sort_by(|a, b| a.0.cmp(&b.0));
            for (hash, anime) in old {
                let new = NewSeries {
                    anilist_id: anime.anilist_id,
                    english: anime.english,
                    romaji: anime.romaji,
                    ..Default::default()
                };
                lib.add(&new, root)
                    .downloads
                    .insert(hash.to_ascii_lowercase());
            }
            lib.save_or_warn();
            (lib.series, BTreeSet::new())
        } else {
            tracing::warn!("ignoring unreadable {}", path.display());
            Default::default()
        };
        let mut lib = Self {
            path,
            series,
            removed,
        };
        if crate::fsutil::NAMES_NEED_CARE && lib.fix_folder_names() {
            lib.save_or_warn();
        }
        lib
    }

    /// Series folders named with what this system's file names can't hold
    /// (0.3.9 and before kept "?" and ":", so nothing could be saved in
    /// them on a phone or Windows): named as they're named now, the folder
    /// renamed too if it's there (or its files moved into one already there).
    /// Whether any changed.
    pub fn fix_folder_names(&mut self) -> bool {
        let mut changed = false;
        for s in &mut self.series {
            let Some(name) = s.folder.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let fixed = crate::fsutil::portable_name(name);
            if fixed == name || fixed.is_empty() {
                continue;
            }
            let new = s.folder.with_file_name(&fixed);
            if s.folder.is_dir()
                && let Err(e) = move_folder(&s.folder, &new)
            {
                tracing::warn!(
                    "couldn't rename {} to {}: {e}",
                    s.folder.display(),
                    new.display()
                );
                continue;
            }
            tracing::info!("{} is now {}", s.folder.display(), new.display());
            s.folder = new;
            changed = true;
        }
        changed
    }

    fn save(&self) -> Result<()> {
        crate::fsutil::write_private(
            &self.path,
            &serde_json::to_vec_pretty(&Saved {
                series: self.series.clone(),
                removed: self.removed.clone(),
            })?,
        )
    }

    pub fn save_or_warn(&self) {
        if let Err(e) = self.save() {
            tracing::warn!("couldn't save {}: {e:#}", self.path.display());
        }
    }

    /// The anime a torrent belongs to.
    pub fn get(&self, info_hash: &str) -> Option<AnimeRef> {
        self.series_for(info_hash).map(Series::anime_ref)
    }

    pub fn series_for(&self, info_hash: &str) -> Option<&Series> {
        let hash = info_hash.to_ascii_lowercase();
        self.series.iter().find(|s| s.downloads.contains(&hash))
    }

    pub fn find(&self, anilist_id: u64) -> Option<&Series> {
        self.series.iter().find(|s| s.anilist_id == anilist_id)
    }

    pub fn find_mut(&mut self, anilist_id: u64) -> Option<&mut Series> {
        self.series.iter_mut().find(|s| s.anilist_id == anilist_id)
    }

    /// The folder a series has, or would get under `root`.
    pub fn folder_for(&self, new: &NewSeries, root: &Path) -> PathBuf {
        if let Some(s) = self.find(new.anilist_id) {
            return s.folder.clone();
        }
        let title = new
            .english
            .as_deref()
            .or(new.romaji.as_deref())
            .unwrap_or("Untitled");
        series_folder(root, title, new.year, new.anilist_id, |p| {
            self.series.iter().any(|s| s.folder == p)
        })
    }

    /// Add a series (or return it if it's there), and save. (Added by you:
    /// one you took out before is no longer kept out.)
    pub fn add(&mut self, new: &NewSeries, root: &Path) -> &mut Series {
        let kept_out = self.removed.remove(&new.anilist_id);
        if let Some(i) = self
            .series
            .iter()
            .position(|s| s.anilist_id == new.anilist_id)
        {
            if kept_out {
                self.save_or_warn();
            }
            // Fill in what wasn't known before.
            let s = &mut self.series[i];
            s.cover = s.cover.take().or(new.cover.clone());
            s.format = s.format.take().or(new.format.clone());
            s.year = s.year.or(new.year);
            s.episodes = s.episodes.or(new.episodes);
            s.adult |= new.adult;
            return &mut self.series[i];
        }
        let folder = self.folder_for(new, root);
        self.series.push(Series {
            anilist_id: new.anilist_id,
            english: new.english.clone(),
            romaji: new.romaji.clone(),
            folder,
            added: chrono::Utc::now().timestamp(),
            cover: new.cover.clone(),
            format: new.format.clone(),
            year: new.year,
            episodes: new.episodes,
            prefs: None,
            downloads: BTreeSet::new(),
            details: None,
            applied: BTreeMap::new(),
            watched: BTreeMap::new(),
            marks: BTreeMap::new(),
            remote: None,
            releases: BTreeMap::new(),
            offline: BTreeMap::new(),
            adult: new.adult,
            adult_there: false,
        });
        self.save_or_warn();
        self.series.last_mut().unwrap()
    }

    /// Remember that these torrents belong to a series (added if needed), and save.
    pub fn record(
        &mut self,
        info_hashes: impl IntoIterator<Item = String>,
        new: &NewSeries,
        root: &Path,
    ) {
        let series = self.add(new, root);
        for hash in info_hashes {
            series.downloads.insert(hash.to_ascii_lowercase());
        }
        self.save_or_warn();
    }

    /// Take a series out of the library (its files are left alone), and
    /// keep it out: your servers still having it don't bring it back.
    pub fn remove(&mut self, anilist_id: u64) -> Option<Series> {
        let i = self
            .series
            .iter()
            .position(|s| s.anilist_id == anilist_id)?;
        let s = self.series.remove(i);
        self.removed.insert(anilist_id);
        self.save_or_warn();
        Some(s)
    }

    /// Whether you took a series out (and haven't added it again since).
    pub fn removed(&self, anilist_id: u64) -> bool {
        self.removed.contains(&anilist_id)
    }

    /// A series you want again (put on your servers, say): no longer kept
    /// out. Saved.
    pub fn forget_removal(&mut self, anilist_id: u64) {
        if self.removed.remove(&anilist_id) {
            self.save_or_warn();
        }
    }

    /// The 18+ series of the library shown before (`from`), brought along
    /// to this one (they're kept here whichever library is shown): those
    /// it has put in (unless the servers have one themselves), and those
    /// taken out of it taken out here too. Whether anything changed (to
    /// save).
    pub fn take_adult(&mut self, from: &Library) -> bool {
        let mut changed = false;
        for s in from.series.iter().filter(|s| s.adult) {
            self.removed.remove(&s.anilist_id);
            changed = true;
            match self
                .series
                .iter_mut()
                .find(|o| o.anilist_id == s.anilist_id)
            {
                // (Unless the servers have it themselves.)
                Some(o) if o.remote.is_some() => {}
                Some(o) => *o = s.clone(),
                None => self.series.push(s.clone()),
            }
        }
        let gone: Vec<u64> = (self.series.iter())
            .filter(|s| s.adult && from.removed.contains(&s.anilist_id))
            .map(|s| s.anilist_id)
            .collect();
        if !gone.is_empty() {
            self.series.retain(|s| !gone.contains(&s.anilist_id));
            self.removed.extend(gone);
            changed = true;
        }
        changed
    }
}

/// Move `files` (paths relative to `from`) to the same places under `to`.
/// A name already taken gets " (2)" and so on; across drives, files are
/// copied and then deleted. Folders left empty are removed, except
/// `protected` ones. Returns what moved where.
pub fn move_files(
    from: &Path,
    to: &Path,
    files: &[String],
    protected: &[PathBuf],
) -> Result<Vec<(PathBuf, PathBuf)>> {
    let mut moved = Vec::new();
    for rel in files {
        let src = from.join(rel);
        if !src.is_file() {
            continue;
        }
        let dest = free_name(&to.join(rel));
        move_file(&src, &dest).with_context(|| format!("moving {}", src.display()))?;
        moved.push((src, dest));
    }
    // Tidy up the folders the files were in.
    let mut dirs: Vec<PathBuf> = moved
        .iter()
        .filter_map(|(src, _)| src.parent().map(Path::to_owned))
        .collect();
    dirs.sort_by_key(|d| std::cmp::Reverse(d.components().count()));
    dirs.dedup();
    for dir in dirs {
        let mut d = dir.as_path();
        while d.starts_with(from) && !is_protected(d, protected) && std::fs::remove_dir(d).is_ok() {
            match d.parent() {
                Some(p) => d = p,
                None => break,
            }
        }
    }
    Ok(moved)
}

fn is_protected(dir: &Path, protected: &[PathBuf]) -> bool {
    dir.parent().is_none()
        || dirs::home_dir().is_some_and(|h| h == dir)
        || protected.iter().any(|p| p.starts_with(dir))
}

/// `path`, or "name (2).ext" and so on if that's taken.
fn free_name(path: &Path) -> PathBuf {
    if !path.exists() {
        return path.to_owned();
    }
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let ext = path
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    (2..)
        .map(|n| path.with_file_name(format!("{stem} ({n}){ext}")))
        .find(|p| !p.exists())
        .expect("some name is free")
}

fn move_file(from: &Path, to: &Path) -> std::io::Result<()> {
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent)?;
    }
    match std::fs::rename(from, to) {
        Err(e) if e.kind() == std::io::ErrorKind::CrossesDevices => {
            let mut part = to.as_os_str().to_owned();
            part.push(".moving");
            let part = PathBuf::from(part);
            std::fs::copy(from, &part)?;
            std::fs::rename(&part, to)?;
            std::fs::remove_file(from)
        }
        other => other,
    }
}

/// `from` renamed `to`; if `to` is there already, `from`'s files moved into
/// it (those it hasn't got) and `from` removed if that empties it.
fn move_folder(from: &Path, to: &Path) -> std::io::Result<()> {
    if !to.exists() {
        return std::fs::rename(from, to);
    }
    for entry in std::fs::read_dir(from)?.flatten() {
        let dest = to.join(entry.file_name());
        if !dest.exists() {
            std::fs::rename(entry.path(), dest)?;
        }
    }
    let _ = std::fs::remove_dir(from);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An episode's subtitle files: its name's, with or without a language
    /// between; not another episode's, nor anything else.
    #[test]
    fn finds_an_episodes_subtitle_files() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        for name in [
            "Lamp Street - 01.mp4",
            "Lamp Street - 01.ass",
            "Lamp Street - 01.en.ass",
            "Lamp Street - 01.pt-BR.srt",
            "Lamp Street - 01.jpn.vtt",
            "Lamp Street - 01.5.ass",
            "Lamp Street - 01.5.mp4",
            "Lamp Street - 01.nfo",
            "Lamp Street - 01 extra.ass",
            "Lamp Street - 02.en.ass",
        ] {
            std::fs::write(d.join(name), b"x").unwrap();
        }
        let found: Vec<String> = sidecars(&d.join("Lamp Street - 01.mp4"))
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            found,
            [
                "Lamp Street - 01.ass",
                "Lamp Street - 01.en.ass",
                "Lamp Street - 01.jpn.vtt",
                "Lamp Street - 01.pt-BR.srt",
            ]
        );
        assert_eq!(
            sidecars(&d.join("Lamp Street - 01.5.mp4")),
            [d.join("Lamp Street - 01.5.ass")]
        );
    }

    /// AniList's trailer: a YouTube or Dailymotion video, by an ID that
    /// can only be one (anything else isn't offered); its picture, its page.
    #[test]
    fn reads_trailers() {
        use serde_json::json;
        let t = Trailer::of_anilist(
            &json!({"id": "aaaaaaaaa01", "site": "youtube", "thumbnail": null}),
        )
        .unwrap();
        assert_eq!(t.youtube(), Some("aaaaaaaaa01"));
        assert_eq!(t.site_name(), "YouTube");
        assert_eq!(
            t.picture(),
            "https://i.ytimg.com/vi/aaaaaaaaa01/hqdefault.jpg"
        );
        let d = Trailer::of_anilist(&json!({"id": "x8abc12", "site": "dailymotion",
            "thumbnail": "https://www.dailymotion.com/thumbnail/video/x8abc12"}))
        .unwrap();
        assert_eq!(d.youtube(), None);
        assert_eq!(d.page(), "https://www.dailymotion.com/video/x8abc12");
        assert_eq!(
            d.picture(),
            "https://www.dailymotion.com/thumbnail/video/x8abc12"
        );
        for bad in [
            json!(null),
            json!({"id": "aaaaaaaaa01", "site": "vimeo"}),
            json!({"id": "a\"><script>", "site": "youtube"}),
            json!({"id": "../../x", "site": "dailymotion"}),
            json!({"site": "youtube"}),
        ] {
            assert_eq!(Trailer::of_anilist(&bad), None, "{bad}");
        }
        // (A picture that isn't a web address isn't fetched.)
        let odd = Trailer::of_anilist(&json!({"id": "aaaaaaaaa01", "site": "YouTube",
            "thumbnail": "file:///etc/passwd"}))
        .unwrap();
        assert_eq!(
            odd.picture(),
            "https://i.ytimg.com/vi/aaaaaaaaa01/hqdefault.jpg"
        );
        // AniList's has no name; one with a name (MyAnimeList's, or a
        // party host's) keeps it when checked, if it's a short line.
        assert_eq!(t.label(), "Trailer");
        let named = |name: &str| Trailer {
            name: Some(name.into()),
            ..t.clone()
        };
        assert_eq!(
            named(" PV 2 ").checked().unwrap().name.as_deref(),
            Some("PV 2")
        );
        assert_eq!(named("PV 2").label(), "PV 2");
        for bad in ["", "  ", "a\nb", &"x".repeat(81)] {
            assert_eq!(named(bad).checked().unwrap().name, None, "{bad:?}");
        }
        // (Said as before when it has none: older apps read it as ever.)
        let said = serde_json::to_value(&t).unwrap();
        assert!(said.get("name").is_none(), "{said}");
    }

    #[test]
    fn renames_folders_named_as_phones_cant() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut lib = Library {
            path: root.join("library.json"),
            series: Vec::new(),
            removed: BTreeSet::new(),
        };
        let new = |id, t: &str| NewSeries {
            anilist_id: id,
            romaji: Some(t.into()),
            ..Default::default()
        };
        // As 0.3.9 named them ("?" and ":" kept; Linux allows them).
        lib.add(&new(1, "Who Came Home!?"), root).folder = root.join("Who Came Home!?");
        lib.add(&new(2, "Sample: The Show"), root).folder = root.join("Sample: The Show");
        lib.add(&new(3, "Plain"), root).folder = root.join("Plain");
        std::fs::create_dir_all(root.join("Who Came Home!?")).unwrap();
        std::fs::write(root.join("Who Came Home!?/ep 01.mkv"), b"1").unwrap();
        // The other's new name is taken already: its files go in there.
        std::fs::create_dir_all(root.join("Sample: The Show")).unwrap();
        std::fs::write(root.join("Sample: The Show/ep 02.mkv"), b"2").unwrap();
        std::fs::create_dir_all(root.join("Sample - The Show")).unwrap();
        std::fs::write(root.join("Sample - The Show/ep 01.mkv"), b"1").unwrap();

        assert!(lib.fix_folder_names());
        assert_eq!(lib.find(1).unwrap().folder, root.join("Who Came Home!_"));
        assert!(root.join("Who Came Home!_/ep 01.mkv").exists());
        assert!(!root.join("Who Came Home!?").exists());
        assert_eq!(lib.find(2).unwrap().folder, root.join("Sample - The Show"));
        assert!(root.join("Sample - The Show/ep 02.mkv").exists());
        assert!(
            !root.join("Sample: The Show").exists(),
            "emptied, so removed"
        );
        assert_eq!(lib.find(3).unwrap().folder, root.join("Plain"));
        assert!(!lib.fix_folder_names(), "nothing more to do");
    }

    /// What names and audio tracks say about a release.
    #[test]
    fn reads_releases() {
        let langs = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let r = EpisodeRelease::from_names(&["[SubsPlease] Frieren - 01 (1080p) [ABCD1234]"], None);
        assert_eq!(r.group.as_deref(), Some("SubsPlease"));
        assert_eq!(
            (r.source.as_deref(), r.dual_audio, r.censored),
            (None, None, None)
        );
        // The folder says what the file doesn't; the tracks say dual audio.
        let r = EpisodeRelease::from_names(
            &["Show - 01", "[Group] Show S01 (BD 1080p HEVC) [Uncensored]"],
            Some(&langs(&["jpn", "eng"])),
        );
        assert_eq!(
            r,
            EpisodeRelease {
                group: Some("Group".into()),
                source: Some("BD".into()),
                dual_audio: Some(true),
                audio: langs(&["jpn", "eng"]),
                censored: Some(false),
            }
        );
        let r = EpisodeRelease::from_names(
            &["Show.S01E01.1080p.CR.WEB-DL.AAC2.0.H.264-VARYG (Censored)"],
            Some(&langs(&["jpn"])),
        );
        assert_eq!(r.group.as_deref(), Some("VARYG"));
        assert_eq!(r.source.as_deref(), Some("WEB"));
        assert_eq!(r.dual_audio, Some(false), "Japanese only");
        assert_eq!(r.censored, Some(true));
        assert_eq!(
            EpisodeRelease::from_names(&["Show - 01"], Some(&langs(&["jpn", "und"]))).dual_audio,
            Some(false),
            "an unlabelled track isn't a second language"
        );

        // A name that says "Multi-Subs" (or even dual audio) of a file whose
        // only audio is Japanese: the tracks are what's in the file.
        for name in [
            "Lamp Street S01E06 1080p CR WEB-DL AAC2.0 H 264-VARYG (Lamp Street, Multi-Subs)",
            "[Group] Lamp Street - 06 [Dual-Audio]",
        ] {
            let r = EpisodeRelease::from_names(&[name], Some(&langs(&["jpn"])));
            assert_eq!(r.dual_audio, Some(false), "{name}");
            assert_eq!(r.audio_label().as_deref(), Some("Japanese only"));
        }
        // Not known from the tracks: the name, and "Multi-Subs" isn't audio.
        let varyg = |name: &str| EpisodeRelease::from_names(&[name], None).dual_audio;
        assert_eq!(
            varyg(
                "Lamp Street S01E06 1080p CR WEB-DL AAC2.0 H 264-VARYG (Lamp Street, Multi-Subs)"
            ),
            None
        );
        assert_eq!(
            varyg(
                "Lamp Street S01E06 1080p CR WEB-DL DUAL AAC2.0 H 264-VARYG (Lamp Street, Dual-Audio, Multi-Subs)"
            ),
            Some(true)
        );
        // A dub only, a donghua's dual audio, a server's names for languages.
        let r = EpisodeRelease::from_names(&["Show - 01"], Some(&langs(&["eng"])));
        assert_eq!(
            (r.dual_audio, r.audio_label().as_deref()),
            (Some(false), Some("English only"))
        );
        let r = EpisodeRelease::from_names(&["Show - 01"], Some(&langs(&["chi", "eng"])));
        assert_eq!(r.audio_label().as_deref(), Some("Dual audio"));
        let r = EpisodeRelease::from_names(&["Show - 01"], Some(&langs(&["Japanese", "Japanese"])));
        assert_eq!(
            (r.dual_audio, r.audio.as_slice()),
            (Some(false), &["jpn".to_owned()][..])
        );
        // Nothing known: nothing said.
        let r = EpisodeRelease::from_names(&["Show - 01"], Some(&langs(&["und"])));
        assert_eq!((r.dual_audio, r.audio_label()), (None, None));
    }

    /// Releases read before the tracks came first are read again.
    #[test]
    fn old_readings_are_redone() {
        let old: Described = serde_json::from_str(
            r#"{"len": 9, "release": {"group": "VARYG", "dual_audio": true}}"#,
        )
        .unwrap();
        assert!(!old.current(9));
        let now = Described {
            len: 9,
            version: DESCRIBED,
            ..old
        };
        assert!(now.current(9) && !now.current(10));
    }

    fn new(id: u64, english: &str, year: i32) -> NewSeries {
        NewSeries {
            anilist_id: id,
            english: Some(english.into()),
            year: Some(year),
            ..Default::default()
        }
    }

    #[test]
    fn adds_series_with_their_own_folders_and_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Anime");
        let path = dir.path().join("library.json");
        let mut lib = Library::load(path.clone(), &root);
        assert!(lib.series.is_empty() && lib.get("ABC").is_none());

        lib.record(
            ["ABCdef".to_owned()],
            &new(1, "Frieren: Beyond Journey's End", 2023),
            &root,
        );
        assert_eq!(
            lib.find(1).unwrap().folder,
            root.join("Frieren: Beyond Journey's End")
        );
        // Same title, another anime: the year tells them apart, then the ID.
        lib.add(&new(2, "Frieren: Beyond Journey's End", 2026), &root);
        lib.add(&new(3, "Frieren: Beyond Journey's End", 2026), &root);
        assert_eq!(
            lib.find(2).unwrap().folder,
            root.join("Frieren: Beyond Journey's End (2026)")
        );
        assert_eq!(
            lib.find(3).unwrap().folder,
            root.join("Frieren: Beyond Journey's End [3]")
        );
        // Adding again changes nothing but what was missing.
        lib.add(
            &NewSeries {
                cover: Some("c.png".into()),
                ..new(1, "Other name", 2000)
            },
            &root,
        );
        assert_eq!(lib.series.len(), 3);
        assert_eq!(lib.find(1).unwrap().cover.as_deref(), Some("c.png"));

        let lib = Library::load(path, &root);
        assert_eq!(lib.get("abcDEF").unwrap().anilist_id, 1);
        assert_eq!(
            lib.series_for("ABCDEF").unwrap().title(),
            "Frieren: Beyond Journey's End"
        );
        assert_eq!(lib.series.len(), 3);
    }

    #[test]
    fn turns_the_old_torrent_map_into_series() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Anime");
        let path = dir.path().join("library.json");
        let a = AnimeRef {
            anilist_id: 7,
            english: None,
            romaji: Some("Sousou no Frieren".into()),
        };
        let old: HashMap<&str, &AnimeRef> = [("AAA", &a), ("bbb", &a)].into();
        std::fs::write(&path, serde_json::to_vec(&old).unwrap()).unwrap();
        let lib = Library::load(path.clone(), &root);
        assert_eq!(lib.series.len(), 1);
        let s = &lib.series[0];
        assert_eq!(
            (s.anilist_id, s.title(), s.folder.clone()),
            (7, "Sousou no Frieren", root.join("Sousou no Frieren"))
        );
        assert_eq!(s.downloads, ["aaa".to_owned(), "bbb".to_owned()].into());
        // Saved in the new format.
        assert_eq!(Library::load(path, &root).series, lib.series);
    }

    #[test]
    fn moves_files_and_tidies_up_after() {
        let dir = tempfile::tempdir().unwrap();
        let downloads = dir.path().join("Downloads");
        let from = downloads.join("[Group] Show S01");
        let to = dir.path().join("Anime").join("Show");
        std::fs::create_dir_all(from.join("Extras")).unwrap();
        std::fs::create_dir_all(&to).unwrap();
        for f in ["Show - 01.mkv", "Show - 02.mkv", "Extras/NCOP.mkv"] {
            std::fs::write(from.join(f), f).unwrap();
        }
        std::fs::write(to.join("Show - 02.mkv"), "already here").unwrap();
        let files: Vec<String> = [
            "Show - 01.mkv",
            "Show - 02.mkv",
            "Extras/NCOP.mkv",
            "gone.mkv",
        ]
        .map(String::from)
        .to_vec();
        let moved = move_files(&from, &to, &files, std::slice::from_ref(&downloads)).unwrap();
        assert_eq!(moved.len(), 3);
        assert_eq!(
            std::fs::read_to_string(to.join("Show - 01.mkv")).unwrap(),
            "Show - 01.mkv"
        );
        assert_eq!(
            std::fs::read_to_string(to.join("Show - 02 (2).mkv")).unwrap(),
            "Show - 02.mkv",
            "the one there is kept"
        );
        assert_eq!(
            std::fs::read_to_string(to.join("Show - 02.mkv")).unwrap(),
            "already here"
        );
        assert!(to.join("Extras/NCOP.mkv").exists());
        assert!(!from.exists(), "emptied folders go");
        assert!(downloads.exists(), "Downloads stays, even empty");
    }

    #[test]
    fn finds_episodes_but_not_partial_downloads() {
        let dir = tempfile::tempdir().unwrap();
        let mut lib = Library::load(dir.path().join("l.json"), dir.path());
        let s = lib.add(&new(1, "Show", 2026), dir.path()).clone();
        std::fs::create_dir_all(s.folder.join("Extras")).unwrap();
        std::fs::create_dir_all(s.folder.join(".usenet-3")).unwrap();
        for f in [
            "Show - 01.mkv",
            "Show - 02.mkv",
            "Extras/NCOP.mkv",
            "notes.txt",
            ".usenet-3/Show - 03.mkv",
        ] {
            std::fs::write(s.folder.join(f), b"x").unwrap();
        }
        let names: Vec<String> = s
            .video_files()
            .iter()
            .map(|p| p.strip_prefix(&s.folder).unwrap().display().to_string())
            .collect();
        assert_eq!(names, ["Extras/NCOP.mkv", "Show - 01.mkv", "Show - 02.mkv"]);
    }

    /// A series taken out stays out: kept with the library (read again,
    /// still out), until it's added again. The 18+ series going along to
    /// the other library take their removals with them: one taken out here
    /// is taken out there too, an 18+ one added back here is back there;
    /// the other library's own series aren't touched.
    #[test]
    fn a_series_taken_out_stays_out() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("library");
        let new = |id: u64, adult: bool| NewSeries {
            anilist_id: id,
            romaji: Some(format!("Night Tide {id}")),
            adult,
            ..Default::default()
        };
        let here = dir.path().join("library.json");
        let mut lib = Library::load(here.clone(), &root);
        lib.add(&new(1, true), &root);
        lib.add(&new(2, true), &root);
        lib.add(&new(3, false), &root);
        assert!(lib.remove(1).is_some());
        assert!(lib.removed(1) && !lib.removed(2));
        let mut lib = Library::load(here.clone(), &root);
        assert!(lib.find(1).is_none() && lib.removed(1));
        lib.add(&new(1, true), &root);
        assert!(!Library::load(here.clone(), &root).removed(1));

        // The other library: 18+ ones from before, and its own.
        let there = dir.path().join("servers-library.json");
        let mut other = Library::load(there.clone(), &root);
        other.add(&new(2, true), &root);
        other.add(&new(4, true), &root);
        other.add(&new(5, false), &root);
        other.remove(4);
        lib.remove(2);
        lib.remove(3);
        assert!(other.take_adult(&lib));
        let ids = |l: &Library| l.series.iter().map(|s| s.anilist_id).collect::<Vec<_>>();
        // 2: taken out here, so out there; 1: there now; 4: taken out
        // there (and not here), still out; 5: the other's own, kept; 3
        // (not 18+): not the other's business.
        assert_eq!(ids(&other), [5, 1]);
        assert!(other.removed(2) && other.removed(4) && !other.removed(1));
        assert!(!other.removed(3));
        // Back the other way: 1 again here, as it was.
        assert!(lib.take_adult(&other));
        assert_eq!(ids(&lib), [1]);
        assert!(lib.removed(2) && lib.removed(3));
    }
}
