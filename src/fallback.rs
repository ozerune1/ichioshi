//! Finding the best Nyaa release for anime that SeaDex doesn't cover.
//!
//! Search Nyaa by the anime's names, keep results for the right show and
//! season, group per-episode torrents from the same group and quality into
//! one release, and rank releases by TRaSH Guides release-group tier.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use anyhow::{Context, Result, bail};

use crate::numbering::{self, Numbering};
use crate::nyaa::{self, NyaaItem, Site, TorrentId};
use crate::seadex::Anime;
use crate::streams::{StreamEpisode, StreamSite};
use crate::tiers::{Rank, tiers};
use crate::title::{self, Source};

/// A release on Nyaa: one torrent, or a set of single-episode torrents.
#[derive(Debug, Clone)]
pub struct NyaaRelease {
    pub group: String,
    pub rank: Rank,
    pub resolution: Option<u32>,
    pub source: Source,
    pub dual_audio: bool,
    pub kind: ReleaseKind,
    pub size: u64,
    pub min_seeders: u32,
    pub max_seeders: u32,
    pub remake: bool,
    pub trusted: bool,
    /// Has clearly fewer episodes than the most complete usable release.
    pub incomplete: bool,
}

#[derive(Debug, Clone)]
pub enum ReleaseKind {
    /// A batch, a movie, or anything else that is one torrent.
    Torrent {
        item: NyaaItem,
        episodes: Option<(u32, u32)>,
    },
    /// One torrent per episode, sorted by episode.
    Episodes(Vec<(u32, NyaaItem)>),
    /// A streaming site's episodes (18+ anime), sorted by episode.
    Stream {
        site: StreamSite,
        episodes: Vec<StreamEpisode>,
    },
}

impl NyaaRelease {
    /// A representative release title.
    pub fn title(&self) -> &str {
        match &self.kind {
            ReleaseKind::Torrent { item, .. } => &item.title,
            ReleaseKind::Episodes(eps) => &eps[0].1.title,
            ReleaseKind::Stream { episodes, .. } => &episodes[0].title,
        }
    }

    /// The streaming site it's on, if it isn't torrents.
    pub fn stream_site(&self) -> Option<StreamSite> {
        match &self.kind {
            ReleaseKind::Stream { site, .. } => Some(*site),
            _ => None,
        }
    }

    pub fn usable(&self) -> bool {
        if self.stream_site().is_some() {
            return true;
        }
        !self.rank.is_blocked() && !self.remake && self.max_seeders > 0
    }

    /// Why a release isn't usable, for display.
    pub fn problem(&self) -> Option<&'static str> {
        if self.stream_site().is_some() {
            None
        } else if self.rank.is_blocked() {
            Some("Low-quality group or raw")
        } else if self.remake {
            Some("Marked as a remake on Nyaa")
        } else if self.max_seeders == 0 {
            Some("No seeders")
        } else {
            None
        }
    }

    pub fn episodes_label(&self) -> String {
        match &self.kind {
            ReleaseKind::Torrent {
                episodes: Some((a, b)),
                ..
            } if a < b => format!("{a:02}–{b:02}"),
            ReleaseKind::Torrent {
                episodes: Some((a, _)),
                ..
            } => format!("Episode {a:02}"),
            ReleaseKind::Torrent { episodes: None, .. } => "Whole release".to_owned(),
            ReleaseKind::Episodes(eps) => {
                let n = eps.len();
                let list = compress_ranges(eps.iter().map(|(e, _)| *e));
                if n == 1 {
                    format!("Episode {list}")
                } else {
                    format!("{n} episodes ({list})")
                }
            }
            ReleaseKind::Stream { episodes, .. } => {
                let n = episodes.len();
                let list = compress_ranges(episodes.iter().map(|e| e.episode));
                if n == 1 {
                    format!("Episode {list}")
                } else {
                    format!("{n} episodes ({list})")
                }
            }
        }
    }

    pub fn quality_label(&self) -> String {
        let res = self.resolution.map(|r| format!("{r}p"));
        [res.as_deref(), Some(self.source.label())]
            .into_iter()
            .flatten()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// Its size; nothing for a streaming site's, which isn't known until
    /// it's downloaded.
    pub fn size_label(&self) -> String {
        if self.size == 0 && self.stream_site().is_some() {
            String::new()
        } else {
            crate::app::fmt_bytes(self.size)
        }
    }

    pub fn seeders_label(&self) -> String {
        if self.stream_site().is_some_and(|s| s.direct_rank() > 0) {
            "Direct".to_owned()
        } else if self.stream_site().is_some() {
            "Streamed".to_owned()
        } else if self.min_seeders == self.max_seeders {
            self.max_seeders.to_string()
        } else {
            format!("{}–{}", self.min_seeders, self.max_seeders)
        }
    }

    /// How many episodes this has, if known (a season batch that doesn't
    /// list its episode range isn't).
    fn episode_count(&self) -> Option<u32> {
        match &self.kind {
            ReleaseKind::Torrent {
                episodes: Some((a, b)),
                ..
            } => Some(b - a + 1),
            ReleaseKind::Torrent { episodes: None, .. } => None,
            ReleaseKind::Episodes(eps) => Some(eps.len() as u32),
            ReleaseKind::Stream { episodes, .. } => Some(episodes.len() as u32),
        }
    }

    /// Between releases of one resolution: torrents (Sukebei, TokyoTosho),
    /// then the streaming sites in their order ([`StreamSite::preference`]).
    fn source_preference(&self) -> u8 {
        self.stream_site().map_or(u8::MAX, StreamSite::preference)
    }

    /// Unknown counts are assumed to be whole-season batches.
    fn coverage(&self) -> u32 {
        self.episode_count().unwrap_or(10_000)
    }
}

/// What to search for and how to filter the results.
#[derive(Debug, Clone, PartialEq)]
pub struct SearchPlan {
    pub queries: Vec<String>,
    /// Normalized show names a result's title must contain (empty = no filter).
    pub names: Vec<String>,
    /// The season results must be from (`None` = no filter).
    pub season: Option<u32>,
    /// An 18+ anime: searched on Sukebei, highest resolution first.
    pub adult: bool,
    /// Its names as they are (streaming sites match them their own way).
    pub titles: Vec<String>,
    /// Its AniList ID (0: none, a typed search): direct downloads are found
    /// by it.
    pub anilist: u64,
    /// Torrents wanted: off, direct downloads only.
    pub torrents: bool,
    /// What else tells it from others of its name (streaming sites that
    /// find shows by name): its year, AniList format, episodes.
    pub year: Option<i32>,
    pub format: Option<String>,
    pub episodes: Option<u32>,
    /// How its episodes are numbered, among its season's.
    pub numbering: Numbering,
}

impl SearchPlan {
    /// The default plan for an anime: search its romaji and English names
    /// (without "2nd Season" and the like) and filter to its season.
    pub fn for_anime(anime: &Anime) -> Self {
        let mut names = Vec::new();
        let mut season = None;
        let titles = [&anime.english, &anime.romaji]
            .into_iter()
            .flatten()
            .cloned()
            .collect();
        for t in [&anime.romaji, &anime.english].into_iter().flatten() {
            let (base, s) = title::split_season(t);
            season = season.or(s);
            let base = title::normalize(&base);
            if !base.is_empty() && !names.contains(&base) {
                names.push(base);
            }
        }
        // Seasons only make sense for series; movies and specials are named freely.
        let is_series = matches!(
            anime.format.as_deref(),
            Some("TV" | "TV_SHORT" | "ONA") | None
        );
        let one = anime.episodes == Some(1) || anime.format.as_deref() == Some("MOVIE");
        let numbering = Numbering::new(
            [&anime.romaji, &anime.english]
                .into_iter()
                .flatten()
                .map(String::as_str),
            one,
            anime.episodes,
            None,
        );
        Self {
            queries: names.clone(),
            names,
            numbering,
            season: is_series.then_some(season.unwrap_or(1)),
            adult: anime.adult,
            titles,
            anilist: anime.anilist_id,
            torrents: true,
            year: anime.year,
            format: anime.format.clone(),
            episodes: anime.episodes,
        }
    }

    /// A user-typed query: search exactly that, without filtering.
    pub fn custom(query: &str) -> Self {
        Self {
            queries: vec![query.trim().to_owned()],
            names: Vec::new(),
            season: None,
            adult: false,
            titles: vec![query.trim().to_owned()],
            anilist: 0,
            torrents: true,
            year: None,
            format: None,
            episodes: None,
            numbering: Numbering::default(),
        }
    }

    /// It's what someone typed: nothing it finds is left out.
    fn is_typed(&self) -> bool {
        self.names.is_empty()
    }

    pub fn display_query(&self) -> String {
        self.queries.first().cloned().unwrap_or_default()
    }

    /// Where it's searched: Sukebei for 18+ anime, else Nyaa.
    pub fn site(&self) -> Site {
        if self.adult {
            Site::Sukebei
        } else {
            Site::Nyaa
        }
    }
}

/// How many of the top per-episode releases get a follow-up search.
const FILL_IN_GROUPS: usize = 6;
/// How many releases' files are looked at, to tell which part of a season
/// they have.
const LOOKED_IN: usize = 8;

/// Search Nyaa (Sukebei for 18+ anime) and rank what it finds, best first.
pub async fn find_releases(
    client: &reqwest::Client,
    plan: &SearchPlan,
    prefer_dual_audio: bool,
) -> Result<Vec<NyaaRelease>> {
    let queries: Vec<String> = plan
        .queries
        .iter()
        .filter(|q| !q.is_empty())
        .cloned()
        .collect();
    let site = plan.site();
    // Torrents off: direct downloads only (the best of them first).
    if !plan.torrents {
        let mut streams = if plan.adult {
            stream_releases(client, plan).await
        } else {
            Vec::new()
        };
        let (direct, why) = direct_releases(client, plan).await;
        streams.extend(direct);
        if streams.is_empty() {
            match why {
                Some(why) => bail!("No direct downloads available: {why}"),
                None => bail!("No direct downloads found (torrents are off)"),
            }
        }
        return Ok(rank_with(
            Vec::new(),
            streams,
            plan,
            prefer_dual_audio,
            &Inside::new(),
        ));
    }
    // A later part of a season: which of the season's episodes are its?
    let mut plan = plan.clone();
    if plan.numbering.unknown() && plan.anilist != 0 {
        let split = numbering::split(client, plan.anilist)
            .await
            .context("couldn't check which of its season's episodes these are")?;
        plan.numbering.split = Some(split);
    }
    let plan = &plan;
    let mut items = Vec::new();
    let mut seen = HashSet::new();
    let mut last_error = None;
    for result in search_all(client, site, queries.clone()).await {
        match result {
            Ok(found) => items.extend(found.into_iter().filter(|i| seen.insert(i.torrent()))),
            Err(e) => last_error = Some(e),
        }
    }
    if items.is_empty()
        && let Some(e) = last_error
    {
        bail!(e.context(format!("{} search failed", site.name())));
    }
    let mut streams = Vec::new();
    if plan.adult {
        let (more, found) = tokio::join!(
            tokyotosho_items(client, &queries, &items, plan),
            stream_releases(client, plan)
        );
        items.extend(more.into_iter().filter(|i| seen.insert(i.torrent())));
        streams = found;
    }
    // Direct downloads too (below torrents).
    streams.extend(direct_releases(client, plan).await.0);
    let mut inside = Inside::new();
    look_inside(client, &items, plan, &mut inside).await;
    let releases = rank_with(
        items.clone(),
        streams.clone(),
        plan,
        prefer_dual_audio,
        &inside,
    );

    // Nyaa returns at most 75 results per search, most-seeded first, which
    // cuts off older episodes of per-episode releases. Search again for the
    // top groups so their episode lists are complete before ranking for real.
    // Pick them by tier alone: their episode lists are still cut off, so
    // they may look incomplete for now.
    let mut candidates: Vec<&NyaaRelease> = releases
        .iter()
        .filter(|r| r.usable() && matches!(r.kind, ReleaseKind::Episodes(_)))
        .collect();
    candidates.sort_by_key(|r| std::cmp::Reverse(r.rank.score));
    let mut groups: Vec<&str> = Vec::new();
    for r in candidates {
        if !groups.contains(&r.group.as_str()) {
            groups.push(&r.group);
        }
    }
    let follow_ups: Vec<String> = groups
        .iter()
        .take(FILL_IN_GROUPS)
        .flat_map(|g| queries.iter().map(move |q| format!("{g} {q}")))
        .collect();
    if follow_ups.is_empty() {
        return Ok(releases);
    }
    for found in search_all(client, site, follow_ups)
        .await
        .into_iter()
        .flatten()
    {
        items.extend(found.into_iter().filter(|i| seen.insert(i.torrent())));
    }
    look_inside(client, &items, plan, &mut inside).await;
    Ok(rank_with(items, streams, plan, prefer_dual_audio, &inside))
}

/// Which of the anime's episodes torrents whose names don't say have, by
/// their files (none: none).
type Inside = HashMap<TorrentId, Option<(u32, u32)>>;

/// Look at the files of the releases that only say their season ("Night
/// Tide S02 [BD]"), for a later part of it: some have the first part's
/// alone. The most seeded ones, those not looked at yet.
async fn look_inside(
    client: &reqwest::Client,
    items: &[NyaaItem],
    plan: &SearchPlan,
    inside: &mut Inside,
) {
    let mut unsure: Vec<&NyaaItem> = items
        .iter()
        .filter(|i| i.seeders > 0 && is_wanted(i, &title::parse(&i.title), plan))
        .filter(|i| title::parse(&i.title).episodes.is_none())
        .filter(|i| plan.numbering.has(&i.title).is_none())
        .collect();
    unsure.sort_by_key(|i| std::cmp::Reverse(i.seeders));
    let limit = Arc::new(tokio::sync::Semaphore::new(3));
    let left = LOOKED_IN.saturating_sub(inside.len());
    let tasks: Vec<_> = unsure
        .into_iter()
        .filter(|i| !inside.contains_key(&i.torrent()))
        .take(left)
        .map(|i| {
            let (client, limit) = (client.clone(), limit.clone());
            let (torrent, title, numbering) = (i.torrent(), i.title.clone(), plan.numbering);
            tokio::spawn(async move {
                let _permit = limit.acquire_owned().await;
                let bytes = nyaa::fetch_torrent(&client, torrent).await?;
                let listing = crate::engine::listing_from_bytes(bytes)?;
                let its = listing.episodes(&numbering, numbering::From::Search, Some(&title));
                let (first, last) = (its.keys().next(), its.keys().next_back());
                anyhow::Ok((torrent, first.copied().zip(last.copied())))
            })
        })
        .collect();
    for task in tasks {
        match task.await {
            Ok(Ok((torrent, its))) => {
                inside.insert(torrent, its);
            }
            Ok(Err(e)) => tracing::warn!("couldn't look at a release's files: {e:#}"),
            Err(e) => tracing::warn!("couldn't look at a release's files: {e}"),
        }
    }
}

/// Whether a result is the anime's show and season, by its name.
fn is_wanted(item: &NyaaItem, parsed: &title::ParsedTitle, plan: &SearchPlan) -> bool {
    !is_archive(&item.title)
        && matches_plan(&item.title, plan)
        && plan.season.is_none_or(|season| {
            let (a, b) = parsed.seasons.unwrap_or((1, 1));
            (a..=b).contains(&season)
        })
}

/// The show on the streaming sites, a release per site that has it.
async fn stream_releases(client: &reqwest::Client, plan: &SearchPlan) -> Vec<NyaaRelease> {
    let tasks: Vec<_> = StreamSite::ALL
        .into_iter()
        .map(|site| {
            let (client, titles) = (client.clone(), plan.titles.clone());
            tokio::spawn(async move { crate::streams::find(&client, site, &titles).await })
        })
        .collect();
    let mut out = Vec::new();
    for (site, task) in StreamSite::ALL.into_iter().zip(tasks) {
        let found = match task.await {
            Ok(Ok(Some(found))) => found,
            Ok(Ok(None)) => continue,
            Ok(Err(e)) => {
                tracing::warn!("{}: {e:#}", site.name());
                continue;
            }
            Err(e) => {
                tracing::warn!("{}: {e}", site.name());
                continue;
            }
        };
        let mut episodes = found.episodes;
        episodes.sort_by_key(|e| e.episode);
        episodes.dedup_by_key(|e| e.episode);
        out.push(NyaaRelease {
            group: site.name().to_owned(),
            rank: Rank {
                score: 0,
                label: "Streaming site".to_owned(),
            },
            resolution: found.resolution,
            source: Source::Web,
            dual_audio: false,
            size: 0,
            min_seeders: 0,
            max_seeders: 0,
            remake: false,
            trusted: false,
            incomplete: false,
            kind: ReleaseKind::Stream { site, episodes },
        });
    }
    out
}

/// How many of TokyoTosho's entries get their seeders read (a page each).
const TOSHO_ENTRIES: usize = 12;

/// TokyoTosho's "Hentai (Anime)" torrents that Sukebei's results don't have
/// (by info hash), for the show, with their seeders. Its searches also match
/// file names, so titles are filtered here.
async fn tokyotosho_items(
    client: &reqwest::Client,
    queries: &[String],
    known: &[NyaaItem],
    plan: &SearchPlan,
) -> Vec<NyaaItem> {
    use crate::tokyotosho;
    let mut hashes: HashSet<String> = known
        .iter()
        .map(|i| i.info_hash.to_ascii_lowercase())
        .collect();
    let mut found = Vec::new();
    for q in queries {
        match tokyotosho::search(client, q).await {
            Ok(list) => {
                for it in list {
                    let Some(hash) = it.info_hash.clone() else {
                        continue;
                    };
                    if is_archive(&it.title)
                        || !matches_plan(&it.title, plan)
                        || !hashes.insert(hash.to_ascii_lowercase())
                    {
                        continue;
                    }
                    found.push(it);
                }
            }
            Err(e) => tracing::warn!("TokyoTosho search failed: {e:#}"),
        }
    }
    found.truncate(TOSHO_ENTRIES);
    let tasks: Vec<_> = found
        .iter()
        .map(|it| {
            let (client, id) = (client.clone(), it.tosho_id);
            tokio::spawn(async move { tokyotosho::peers(&client, id).await })
        })
        .collect();
    let mut items = Vec::new();
    for (it, task) in found.into_iter().zip(tasks) {
        let seeders = match task.await {
            Ok(Ok(Some(p))) => p.seeders,
            _ => 0,
        };
        let (site, id) = match it.sukebei_id {
            Some(id) => (Site::Sukebei, id),
            None => {
                nyaa::remember_tosho_link(it.tosho_id, &it.torrent_url);
                (Site::TokyoTosho, it.tosho_id)
            }
        };
        items.push(NyaaItem {
            site,
            id,
            title: it.title,
            seeders,
            size: it.size.unwrap_or(0),
            info_hash: it.info_hash.unwrap_or_default(),
            trusted: false,
            remake: false,
        });
    }
    items
}

/// Run searches on a site, a few at a time. Results are in query order.
async fn search_all(
    client: &reqwest::Client,
    site: Site,
    queries: Vec<String>,
) -> Vec<Result<Vec<NyaaItem>>> {
    let limit = Arc::new(tokio::sync::Semaphore::new(3));
    let tasks: Vec<_> = queries
        .into_iter()
        .map(|q| {
            let client = client.clone();
            let limit = limit.clone();
            tokio::spawn(async move {
                let _permit = limit.acquire_owned().await;
                nyaa::search(&client, site, &q).await
            })
        })
        .collect();
    let mut results = Vec::new();
    for task in tasks {
        results.push(
            task.await
                .unwrap_or_else(|e| Err(anyhow::anyhow!("search task failed: {e}"))),
        );
    }
    results
}

/// Filter, group and rank search results. Best release first.
#[cfg(test)]
pub fn rank_items(
    items: Vec<NyaaItem>,
    plan: &SearchPlan,
    prefer_dual_audio: bool,
) -> Vec<NyaaRelease> {
    rank_with(items, Vec::new(), plan, prefer_dual_audio, &Inside::new())
}

/// The same, with releases from streaming sites among them, and what's
/// been seen in the torrents whose names don't say their episodes.
fn rank_with(
    items: Vec<NyaaItem>,
    streams: Vec<NyaaRelease>,
    plan: &SearchPlan,
    prefer_dual_audio: bool,
    inside: &Inside,
) -> Vec<NyaaRelease> {
    let tiers = tiers();
    let mut releases = streams;
    // Single-episode torrents, keyed by everything that makes them "the same release".
    type Key = (
        String,
        String,
        Option<(u32, u32)>,
        Option<u32>,
        Source,
        bool,
        bool,
        bool,
    );
    let mut episodic: BTreeMap<Key, Vec<(u32, NyaaItem, Rank)>> = BTreeMap::new();

    for item in items {
        let parsed = title::parse(&item.title);
        if !is_wanted(&item, &parsed, plan) {
            continue;
        }
        // Its episodes, as the anime counts them: a season's other parts'
        // aren't its (typed searches keep them, as torrents to pick files
        // from).
        let numbering = &plan.numbering;
        let single = (parsed.single_episode()).and_then(|n| numbering.found(&item.title, n));
        let episodes = match parsed.episodes {
            Some(range) => numbering.found_range(&item.title, range).map(Some),
            None => match numbering.has(&item.title) {
                Some(has) => has.then_some(None),
                None => inside.get(&item.torrent()).copied().flatten().map(Some),
            },
        };
        let episodes = match episodes {
            Some(episodes) => episodes,
            None if plan.is_typed() => None,
            None => continue,
        };
        let rank = tiers.rank(&item.title, parsed.source);
        if let Some(ep) = single {
            let key = (
                parsed.group.clone().unwrap_or_default().to_lowercase(),
                parsed.series.clone(),
                parsed.seasons,
                parsed.resolution,
                parsed.source,
                parsed.dual_audio,
                parsed.multi_audio,
                parsed.dub_only,
            );
            episodic.entry(key).or_default().push((ep, item, rank));
        } else {
            releases.push(NyaaRelease {
                group: parsed.group.unwrap_or_else(|| "Unknown group".to_owned()),
                rank,
                resolution: parsed.resolution,
                source: parsed.source,
                dual_audio: parsed.dual_audio,
                size: item.size,
                min_seeders: item.seeders,
                max_seeders: item.seeders,
                remake: item.remake,
                trusted: item.trusted,
                incomplete: false,
                kind: ReleaseKind::Torrent { episodes, item },
            });
        }
    }

    for ((_, _, _, resolution, source, dual_audio, _, _), mut eps) in episodic {
        // Keep the best-seeded torrent for each episode (e.g. a v2 over a v1).
        eps.sort_by_key(|(ep, item, _)| (*ep, std::cmp::Reverse(item.seeders)));
        eps.dedup_by_key(|(ep, _, _)| *ep);
        let group = title::parse(&eps[0].1.title)
            .group
            .unwrap_or_else(|| "Unknown group".to_owned());
        let rank = eps
            .iter()
            .map(|(_, _, r)| r.clone())
            .max_by_key(|r| r.score)
            .unwrap();
        releases.push(NyaaRelease {
            group,
            rank,
            resolution,
            source,
            dual_audio,
            size: eps.iter().map(|(_, i, _)| i.size).sum(),
            min_seeders: eps.iter().map(|(_, i, _)| i.seeders).min().unwrap_or(0),
            max_seeders: eps.iter().map(|(_, i, _)| i.seeders).max().unwrap_or(0),
            remake: eps.iter().all(|(_, i, _)| i.remake),
            trusted: eps.iter().all(|(_, i, _)| i.trusted),
            incomplete: false,
            kind: ReleaseKind::Episodes(eps.into_iter().map(|(e, i, _)| (e, i)).collect()),
        });
    }

    // A release with far fewer episodes than others can't give you the
    // season, however well its group ranks.
    let most_episodes = releases
        .iter()
        .filter(|r| r.usable())
        .filter_map(|r| r.episode_count())
        .max()
        .unwrap_or(0);
    for r in &mut releases {
        r.incomplete = r.episode_count().is_some_and(|n| n * 5 < most_episodes * 4);
    }

    if plan.adult {
        // 18+ anime: the highest resolution wins, wherever it's from; then
        // one known to have every episode there is (AniList often doesn't
        // say how many: a streaming site's list does) before one that
        // doesn't say; then torrents before streaming sites, and the usual
        // order. (Release-group tiers say little here.)
        let known_whole = |r: &NyaaRelease| {
            most_episodes > 0 && r.episode_count().is_some_and(|n| n >= most_episodes)
        };
        releases.sort_by_key(|r| {
            std::cmp::Reverse((
                r.usable(),
                !r.incomplete,
                r.resolution.unwrap_or(0),
                known_whole(r),
                r.source_preference(),
                prefer_dual_audio && r.dual_audio,
                r.rank.score,
                r.coverage(),
                r.trusted,
                r.max_seeders,
            ))
        });
        return releases;
    }
    // Torrents first (when they're wanted, there are any); direct
    // downloads after them, their best quality first.
    releases.sort_by_key(|r| {
        std::cmp::Reverse((
            r.usable(),
            r.stream_site().is_none(),
            !r.incomplete,
            // Among direct downloads: the better sites' first.
            r.stream_site().map_or(0, StreamSite::direct_rank),
            r.rank.score,
            prefer_dual_audio && r.dual_audio,
            resolution_preference(r.resolution),
            r.coverage(),
            r.trusted,
            r.max_seeders,
        ))
    });
    releases
}

/// A show's direct downloads: ReAnime's original release files, one release
/// a group and resolution, its episodes (none, when its file server is
/// down: and why).
async fn direct_releases(
    client: &reqwest::Client,
    plan: &SearchPlan,
) -> (Vec<NyaaRelease>, Option<String>) {
    if plan.anilist == 0 || plan.adult {
        return (Vec::new(), None);
    }
    let (mut files, sites) =
        tokio::join!(reanime_releases(client, plan), site_releases(client, plan));
    files.0.extend(sites);
    files
}

/// The streaming sites' (ani.pm's by AniList ID, AniZone's by name): the
/// show's episodes there, one release a site.
async fn site_releases(client: &reqwest::Client, plan: &SearchPlan) -> Vec<NyaaRelease> {
    let title = plan.titles.first().cloned().unwrap_or_default();
    let want = crate::ddl::anizone::Wanted {
        names: plan.titles.clone(),
        year: plan.year,
        format: plan.format.clone(),
        episodes: plan.episodes,
        title: title.clone(),
    };
    let (anipm, anizone) = tokio::join!(
        crate::ddl::anipm::find(client, plan.anilist, &title),
        crate::ddl::anizone::find(client, &want),
    );
    let mut out = Vec::new();
    for (site, found) in [(StreamSite::AniPm, anipm), (StreamSite::AniZone, anizone)] {
        let found = match found {
            Ok(Some(f)) => f,
            Ok(None) => continue,
            Err(e) => {
                tracing::info!("{}: {e:#}", site.name());
                continue;
            }
        };
        out.push(NyaaRelease {
            group: site.name().to_owned(),
            rank: Rank {
                score: 0,
                label: "Direct · streaming site".to_owned(),
            },
            resolution: found.resolution,
            source: Source::Web,
            dual_audio: false,
            size: 0,
            min_seeders: 0,
            max_seeders: 0,
            remake: false,
            trusted: false,
            incomplete: false,
            kind: ReleaseKind::Stream {
                site,
                episodes: found.episodes,
            },
        });
    }
    out
}

/// ReAnime's original release files: one release a group and resolution
/// (none, when its file server is down: and why).
async fn reanime_releases(
    client: &reqwest::Client,
    plan: &SearchPlan,
) -> (Vec<NyaaRelease>, Option<String>) {
    let files = match crate::reanime::files_for(client, plan.anilist).await {
        Ok(f) => f,
        Err(e) => {
            tracing::info!("ReAnime: {e:#}");
            return (Vec::new(), Some(format!("{e:#}")));
        }
    };
    if let Some(first) = files.first()
        && let Err(e) = crate::reanime::reachable(client, first).await
    {
        tracing::info!("ReAnime: {e:#}");
        return (Vec::new(), Some(format!("{e:#}")));
    }
    let mut groups: BTreeMap<(String, Option<u32>), Vec<crate::reanime::File>> = BTreeMap::new();
    for f in files {
        let parsed = title::parse(bare(&f.title));
        let group = parsed
            .group
            .clone()
            .unwrap_or_else(|| scene_group(bare(&f.title)));
        groups
            .entry((group, parsed.resolution))
            .or_default()
            .push(f);
    }
    let releases = groups
        .into_iter()
        .map(|((group, resolution), mut files)| {
            files.sort_by_key(|f| f.episode);
            files.dedup_by_key(|f| f.episode);
            let first = title::parse(bare(&files[0].title));
            let rank = tiers().rank(bare(&files[0].title), first.source);
            NyaaRelease {
                group,
                rank,
                resolution,
                source: first.source,
                // Each file's own name, not the first's: a group's
                // files aren't all dual audio because one is.
                dual_audio: files
                    .iter()
                    .all(|f| title::parse(bare(&f.title)).dual_audio),
                size: files.iter().map(|f| f.size).sum(),
                min_seeders: 0,
                max_seeders: 0,
                remake: false,
                trusted: false,
                incomplete: false,
                kind: ReleaseKind::Stream {
                    site: StreamSite::ReAnime,
                    episodes: files
                        .into_iter()
                        .map(|f| StreamEpisode {
                            site: StreamSite::ReAnime,
                            episode: f.episode,
                            url: f.id,
                            title: f.title,
                        })
                        .collect(),
                },
            }
        })
        .collect();
    (releases, None)
}

/// A file's name without its extension (".mkv", ".mp4"), as torrents'
/// titles are.
fn bare(name: &str) -> &str {
    name.strip_suffix(".mkv")
        .or_else(|| name.strip_suffix(".mp4"))
        .unwrap_or(name)
}

/// A scene-style name's group: after its last "-" ("…WEB-DL…-VARYG.mkv").
fn scene_group(name: &str) -> String {
    name.rsplit_once('-')
        .map(|(_, g)| g.trim().to_owned())
        .filter(|g| !g.is_empty() && !g.contains(' ') && g.len() <= 20)
        .unwrap_or_else(|| "ReAnime".to_owned())
}

/// 1080p first, then unknown (usually 1080p), 2160p, 720p, anything else.
fn resolution_preference(res: Option<u32>) -> u8 {
    match res {
        Some(1080) => 4,
        None => 3,
        Some(2160) => 2,
        Some(720) => 1,
        _ => 0,
    }
}

fn matches_plan(title: &str, plan: &SearchPlan) -> bool {
    if plan.names.is_empty() {
        return true;
    }
    let padded = format!(" {} ", title::normalize(title));
    plan.names
        .iter()
        .any(|n| padded.contains(&format!(" {n} ")))
}

fn is_archive(title: &str) -> bool {
    let t = title.to_lowercase();
    [".zip", ".rar", ".7z"].iter().any(|ext| t.ends_with(ext))
}

/// [1, 2, 3, 5, 7, 8] -> "01–03, 05, 07–08"
fn compress_ranges(eps: impl IntoIterator<Item = u32>) -> String {
    let mut parts = Vec::new();
    let mut run: Option<(u32, u32)> = None;
    for e in eps {
        run = match run {
            Some((a, b)) if e == b + 1 => Some((a, e)),
            Some((a, b)) => {
                parts.push((a, b));
                Some((e, e))
            }
            None => Some((e, e)),
        };
    }
    parts.extend(run);
    parts
        .into_iter()
        .map(|(a, b)| {
            if a == b {
                format!("{a:02}")
            } else {
                format!("{a:02}–{b:02}")
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: u64, title: &str, seeders: u32) -> NyaaItem {
        NyaaItem {
            site: Site::Nyaa,
            id,
            title: title.into(),
            seeders,
            size: 1_000,
            info_hash: String::new(),
            trusted: false,
            remake: false,
        }
    }

    fn anime(romaji: &str, english: Option<&str>) -> Anime {
        Anime {
            anilist_id: 1,
            title: romaji.into(),
            alt_title: None,
            romaji: Some(romaji.into()),
            english: english.map(Into::into),
            format: Some("TV".into()),
            year: None,
            episodes: None,
            cover_small: None,
            cover_large: None,
            entry: None,
            adult: false,
        }
    }

    /// A streaming site's release: no size (it isn't known), not "0 B".
    #[test]
    fn a_direct_release_has_no_size() {
        let site = StreamSite::AniZone;
        let mut r = NyaaRelease {
            group: site.name().to_owned(),
            rank: crate::tiers::Rank {
                score: 0,
                label: String::new(),
            },
            resolution: Some(1080),
            source: Source::Web,
            dual_audio: false,
            size: 0,
            min_seeders: 0,
            max_seeders: 0,
            remake: false,
            trusted: false,
            incomplete: false,
            kind: ReleaseKind::Stream {
                site,
                episodes: vec![crate::streams::StreamEpisode {
                    site,
                    episode: 1,
                    url: "https://x/1".into(),
                    title: "Ink Road - 01".into(),
                }],
            },
        };
        assert_eq!(r.size_label(), "");
        assert_eq!(r.seeders_label(), "Direct");
        r.size = 3 << 30;
        assert_eq!(r.size_label(), "3.0 GiB");
    }

    #[test]
    fn adult_releases_rank_by_resolution_first() {
        let mut a = anime("Overflow", None);
        a.adult = true;
        let plan = SearchPlan::for_anime(&a);
        assert!(plan.adult);
        assert_eq!(plan.site(), Site::Sukebei);
        // A ranked group at 720p loses to an unknown one at 1080p, and that
        // to 2160p (for other anime, 1080p would win).
        let items = vec![
            item(1, "[SubsPlease] Overflow (01-08) (720p) [Batch]", 300),
            item(2, "[Doomdos] Overflow (01-08) [1080p OV WEB-DL]", 20),
            item(3, "[Someone] Overflow (01-08) [2160p]", 5),
        ];
        let releases = rank_items(items, &plan, false);
        let res: Vec<_> = releases.iter().map(|r| r.resolution).collect();
        assert_eq!(res, [Some(2160), Some(1080), Some(720)]);

        // Half the episodes (its range written plainly) loses to all of them
        // on a streaming site; one that doesn't say how many, at the same
        // resolution, too.
        let items = vec![
            item(
                4,
                "[LR] Overflow (オーバーフロー) 01-04 [1080p] [WEBRip]",
                50,
            ),
            item(5, "[HENTAI] Overflow 1080p", 40),
        ];
        let site = |site: crate::streams::StreamSite, n: u32| NyaaRelease {
            group: site.name().to_owned(),
            rank: crate::tiers::Rank {
                score: 0,
                label: String::new(),
            },
            resolution: Some(1080),
            source: Source::Web,
            dual_audio: false,
            size: 0,
            min_seeders: 0,
            max_seeders: 0,
            remake: false,
            trusted: false,
            incomplete: false,
            kind: ReleaseKind::Stream {
                site,
                episodes: (1..=n)
                    .map(|e| crate::streams::StreamEpisode {
                        site,
                        episode: e,
                        url: format!("https://x/{e}"),
                        title: format!("Overflow - Episode {e}"),
                    })
                    .collect(),
            },
        };
        let streams = vec![
            site(crate::streams::StreamSite::Hentaimama, 8),
            site(crate::streams::StreamSite::HentaiHaven, 8),
        ];
        let ranked = rank_with(items, streams, &plan, false, &Inside::new());
        let order: Vec<&str> = ranked.iter().map(|r| r.group.as_str()).collect();
        assert_eq!(
            order,
            ["hentaihaven.com", "hentaimama.io", "HENTAI", "LR"],
            "{ranked:#?}"
        );
        assert!(ranked[3].incomplete);

        // A custom search on its page still goes to Sukebei.
        let custom = SearchPlan {
            adult: plan.adult,
            ..SearchPlan::custom("overflow uncensored")
        };
        assert_eq!(custom.site(), Site::Sukebei);
        assert_eq!(SearchPlan::custom("show").site(), Site::Nyaa);
    }

    #[test]
    fn plan_strips_season_and_filters_to_it() {
        let plan = SearchPlan::for_anime(&anime(
            "Sousou no Frieren 2nd Season",
            Some("Frieren: Beyond Journey’s End Season 2"),
        ));
        assert_eq!(
            plan.queries,
            vec!["sousou no frieren", "frieren beyond journeys end"]
        );
        assert_eq!(plan.season, Some(2));
    }

    /// A season in two halves, the second searched for: releases that go on
    /// counting (13 to 24) and ones that start again, but none of the first
    /// half's; as the anime counts them.
    #[test]
    fn finds_a_later_parts_episodes() {
        let mut plan = SearchPlan::for_anime(&Anime {
            episodes: Some(12),
            ..anime("Night Tide 2nd Season Part 2", None)
        });
        assert_eq!(plan.queries, ["night tide"]);
        assert!(plan.numbering.unknown());
        plan.numbering.split = Some(numbering::Split {
            before: 12,
            more: false,
        });
        let mut items = vec![
            item(100, "[Batches] Night Tide S02E01-E12 1080p [BATCH]", 90),
            item(101, "[Batches] Night Tide S02E13-E24 1080p [BATCH]", 20),
            item(102, "[Whole] Night Tide S2 (01-24) [BD 1080p]", 20),
            item(103, "[Unsaid] Night Tide S02 [BD 1080p]", 80),
            item(104, "[Looked] Night Tide S02 [BD 1080p]", 80),
        ];
        for n in 1..=24 {
            items.push(item(
                n,
                &format!("[Through] Night Tide S2 - {n:02} (1080p)"),
                50,
            ));
        }
        for n in 1..=12 {
            let first = format!("[Again] Night Tide 2nd Season - {n:02} [1080p]");
            let second = format!("[Again] Night Tide 2nd Season Part 2 - {n:02} [1080p]");
            items.push(item(30 + n, &first, 50));
            items.push(item(60 + n, &second, 50));
        }
        let looked = items[4].torrent();
        let inside = Inside::from([(looked, Some((1, 12)))]);
        let releases = rank_with(items.clone(), Vec::new(), &plan, false, &inside);
        let mut has: Vec<(&str, u64, String)> = releases
            .iter()
            .map(|r| {
                let first = match &r.kind {
                    ReleaseKind::Episodes(eps) => eps[0].1.id,
                    ReleaseKind::Torrent { item, .. } => item.id,
                    ReleaseKind::Stream { .. } => 0,
                };
                (r.group.as_str(), first, r.episodes_label())
            })
            .collect();
        has.sort();
        let whole = || "01–12".to_owned();
        let each = || "12 episodes (01–12)".to_owned();
        assert_eq!(
            has,
            [
                ("Again", 61, each()),
                ("Batches", 101, whole()),
                ("Looked", 104, whole()),
                ("Through", 13, each()),
                ("Whole", 102, whole()),
            ]
        );

        // Typed: the first half's are there to pick files from, but aren't
        // taken for the second's episodes.
        let typed = SearchPlan {
            numbering: plan.numbering,
            ..SearchPlan::custom("night tide")
        };
        let releases = rank_with(items, Vec::new(), &typed, false, &inside);
        let first = releases
            .iter()
            .find(|r| r.title().contains("S02E01-E12"))
            .expect("it's listed");
        assert!(matches!(
            first.kind,
            ReleaseKind::Torrent { episodes: None, .. }
        ));
    }

    /// The whole search for a later part: AniList says what came before
    /// it, and a release that only says its season is looked at.
    #[tokio::test]
    #[allow(
        clippy::await_holding_lock,
        reason = "the lock orders whole tests, each on its own runtime"
    )]
    async fn looks_inside_a_seasons_releases_for_its_part() {
        use crate::debrid::jobs::tests::make_torrent;
        use crate::mock_http::{Resp, mock, reply};
        use serde_json::json;
        let named = |from: u32, to: u32| -> Vec<(String, u64)> {
            (from..=to)
                .map(|n| (format!("Night Tide S02E{n:02}.mkv"), 1000))
                .collect()
        };
        let torrent = |name: &str, files: &[(String, u64)]| {
            let files: Vec<(&str, u64)> = files.iter().map(|(n, l)| (n.as_str(), *l)).collect();
            make_torrent(name, &files)
        };
        let half = torrent("Night Tide S02", &named(1, 12));
        let whole = torrent("Night Tide S02", &named(1, 24));
        let base = mock(move |req| {
            let path = req.target.split('?').next().unwrap();
            match path {
                "/anilist" => reply(
                    200,
                    json!({"data": {"Media": {"format": "TV", "episodes": 12,
                        "title": {"romaji": "Night Tide 2nd Season Part 2"},
                        "relations": {"edges": [{"relationType": "PREQUEL", "node":
                            {"id": 8, "type": "ANIME", "format": "TV", "episodes": 12,
                             "title": {"romaji": "Night Tide 2nd Season"}}}]}}}}),
                ),
                "/download/1.torrent" => Resp::binary(200, half.clone()),
                "/download/2.torrent" => Resp::binary(200, whole.clone()),
                "/download/3.torrent" => reply(500, json!({})),
                p if p.starts_with("/nyaa") => {
                    let item = |id: u32, title: &str| {
                        format!(
                            "<item><title>{title}</title><guid>https://nyaa.si/view/{id}</guid>\
                             <nyaa:seeders>{}</nyaa:seeders><nyaa:infoHash>{id:040x}</nyaa:infoHash>\
                             <nyaa:size>1 GiB</nyaa:size><nyaa:trusted>No</nyaa:trusted>\
                             <nyaa:remake>No</nyaa:remake></item>",
                            90 - id
                        )
                    };
                    Resp::html(
                        200,
                        &format!(
                            r#"<rss xmlns:nyaa="https://nyaa.si/xmlns/nyaa" version="2.0"><channel>{}{}{}</channel></rss>"#,
                            item(1, "[Half] Night Tide S02 [1080p]"),
                            item(2, "[Whole] Night Tide S02 [1080p]"),
                            item(3, "[Gone] Night Tide S02 [1080p]"),
                        ),
                    )
                }
                _ => reply(404, json!({})),
            }
        })
        .await;
        let _net = crate::mock_http::mocked();
        *crate::seadex::ANILIST_BASE.lock().unwrap() = Some(format!("{base}/anilist"));
        *nyaa::SEARCH_BASE.lock().unwrap() = Some(format!("{base}/nyaa"));
        *nyaa::DOWNLOAD_BASE.lock().unwrap() = Some(base.clone());
        let plan = SearchPlan {
            anilist: 0,
            ..SearchPlan::for_anime(&Anime {
                episodes: Some(12),
                ..anime("Night Tide 2nd Season Part 2", None)
            })
        };
        let client = reqwest::Client::new();
        // (Its direct downloads aren't asked for here: no ID, once its part
        // is known.)
        let split = numbering::split(&client, 9).await;
        let mut plan = plan;
        plan.numbering.split = split.ok();
        let found = find_releases(&client, &plan, false).await;
        *crate::seadex::ANILIST_BASE.lock().unwrap() = None;
        *nyaa::SEARCH_BASE.lock().unwrap() = None;
        *nyaa::DOWNLOAD_BASE.lock().unwrap() = None;
        let found = found.unwrap();
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].group, "Whole");
        assert_eq!(found[0].episodes_label(), "01–12");
    }

    #[test]
    fn ranks_by_tier_then_quality_then_coverage() {
        let plan = SearchPlan::for_anime(&anime("Sousou no Frieren 2nd Season", None));
        let items = vec![
            item(
                1,
                "[SubsPlease] Sousou no Frieren S2 (01-10) (1080p) [Batch]",
                300,
            ),
            item(
                2,
                "[SubsPlease] Sousou no Frieren S2 (01-10) (720p) [Batch]",
                500,
            ),
            item(
                3,
                "[Erai-raws] Sousou no Frieren 2nd Season - 01 [1080p CR WEBRip HEVC AAC][MultiSub]",
                20,
            ),
            item(
                4,
                "[Erai-raws] Sousou no Frieren 2nd Season - 02 [1080p CR WEBRip HEVC AAC][MultiSub]",
                25,
            ),
            item(
                5,
                "[Anime Time] Sousou no Frieren S02 [1080p][HEVC 10bit x265][AAC][Dual-Audio]",
                900,
            ),
            item(
                6,
                "[SubsPlease] Sousou no Frieren (01-28) (1080p) [Batch]",
                1000,
            ), // season 1
            item(7, "[Random] Some Other Show S02 (1080p)", 50), // wrong show
            item(8, "[KOTEX] Sousou no Frieren S2 Subs+Fonts.zip", 50), // not video
        ];
        let releases = rank_items(items, &plan, false);
        let summary: Vec<_> = releases
            .iter()
            .map(|r| (r.group.as_str(), r.rank.label.as_str(), r.resolution))
            .collect();
        // Erai-raws ranks higher than SubsPlease, but only has 2 of 10
        // episodes, so the complete SubsPlease batches come first.
        assert_eq!(
            summary,
            vec![
                ("SubsPlease", "Web Tier 05", Some(1080)),
                ("SubsPlease", "Web Tier 05", Some(720)),
                ("Erai-raws", "Web Tier 04", Some(1080)),
                ("Anime Time", "Low-quality group", Some(1080)),
            ]
        );
        // Erai-raws' two episodes were grouped into one release.
        let ReleaseKind::Episodes(eps) = &releases[2].kind else {
            panic!()
        };
        assert_eq!(eps.iter().map(|(e, _)| *e).collect::<Vec<_>>(), vec![1, 2]);
        assert_eq!(releases[2].episodes_label(), "2 episodes (01–02)");
        assert_eq!(releases[2].seeders_label(), "20–25");
        assert!(releases[2].incomplete && !releases[0].incomplete);
        assert!(!releases[3].usable());
    }

    #[test]
    fn higher_tier_wins_when_equally_complete() {
        let plan = SearchPlan::custom("show");
        let mut items = vec![item(1, "[SubsPlease] Show (01-04) (1080p) [Batch]", 300)];
        for ep in 1..=4 {
            items.push(item(
                10 + ep,
                &format!("[Erai-raws] Show - {ep:02} [1080p CR WEBRip HEVC AAC]"),
                20,
            ));
        }
        let releases = rank_items(items, &plan, false);
        assert_eq!(releases[0].group, "Erai-raws");
        assert_eq!(releases[0].episodes_label(), "4 episodes (01–04)");
    }

    #[test]
    fn dead_and_remade_releases_sink() {
        let plan = SearchPlan::custom("show");
        let mut remake = item(2, "[SubsPlease] Show (01-12) (1080p) [Batch]", 99);
        remake.remake = true;
        let releases = rank_items(
            vec![
                item(1, "[LostYears] Show S01 (BD 1080p)", 0),
                remake,
                item(3, "[Nobody] Show S01 (1080p)", 3),
            ],
            &plan,
            false,
        );
        // The only usable release wins despite being unranked; unusable ones
        // follow in tier order.
        assert_eq!(releases[0].group, "Nobody");
        assert_eq!(
            (releases[1].group.as_str(), releases[1].problem()),
            ("LostYears", Some("No seeders"))
        );
        assert_eq!(
            (releases[2].group.as_str(), releases[2].problem()),
            ("SubsPlease", Some("Marked as a remake on Nyaa"))
        );
    }

    #[test]
    fn keeps_best_seeded_copy_of_each_episode() {
        let plan = SearchPlan::custom("show");
        let releases = rank_items(
            vec![
                item(1, "[SubsPlease] Show - 01 (1080p) [AAAA1111].mkv", 5),
                item(2, "[SubsPlease] Show - 01v2 (1080p) [BBBB2222].mkv", 9),
                item(3, "[SubsPlease] Show - 03 (1080p) [CCCC3333].mkv", 4),
            ],
            &plan,
            false,
        );
        assert_eq!(releases.len(), 1);
        let ReleaseKind::Episodes(eps) = &releases[0].kind else {
            panic!()
        };
        assert_eq!(
            eps.iter().map(|(e, i)| (*e, i.id)).collect::<Vec<_>>(),
            vec![(1, 2), (3, 3)]
        );
        assert_eq!(releases[0].episodes_label(), "2 episodes (01, 03)");
    }

    #[test]
    fn compresses_episode_lists() {
        assert_eq!(compress_ranges([1, 2, 3, 5, 7, 8]), "01–03, 05, 07–08");
        assert_eq!(compress_ranges([4]), "04");
    }

    /// Direct downloads (ReAnime's original release files, found by the
    /// show's AniList ID) come after torrents when torrents are wanted, and
    /// alone when they're not.
    #[test]
    fn direct_downloads_after_torrents_or_alone() {
        let _net = crate::mock_http::mocked();
        use crate::mock_http::{Resp, mock, reply};
        use serde_json::json;
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                *crate::reanime::BASE.lock().unwrap() = None;
                *crate::nyaa::SEARCH_BASE.lock().unwrap() = None;
            }
        }
        let rt = tokio::runtime::Runtime::new().unwrap();
        let server = rt.block_on(mock(|req| {
            let path = req.target.split('?').next().unwrap();
            if path.starts_with("/nyaa") {
                return Resp::html(200, r#"<rss xmlns:nyaa="https://nyaa.si/xmlns/nyaa" version="2.0"><channel>
                    <item><title>[SubsPlease] Ink Road - 02 (1080p) [ABCD1234].mkv</title><guid>https://nyaa.si/view/7</guid>
                    <nyaa:seeders>40</nyaa:seeders><nyaa:infoHash>0000000000000000000000000000000000000007</nyaa:infoHash>
                    <nyaa:size>1.4 GiB</nyaa:size><nyaa:trusted>Yes</nyaa:trusted><nyaa:remake>No</nyaa:remake></item>
                    </channel></rss>"#);
            }
            match path {
                "/ra/api/v1/downloads" => reply(200, json!({"success": true, "page": 1, "total_pages": 1,
                    "downloads": [
                        {"download_id": "d2", "anilist_id": 501, "episode_number": 2, "status": "COMPLETED",
                         "title": "Ink.Road.S01E02.1080p.CR.WEB-DL.AAC2.0.H.264-VARYG.mkv", "size": 1_500_000_000u64},
                        {"download_id": "x9", "anilist_id": 777, "episode_number": 1, "status": "COMPLETED",
                         "title": "Other.Tale.S01E01.1080p.WEB-DL-GRP.mkv", "size": 1u64},
                    ]})),
                other => panic!("unexpected {other}"),
            }
        }));
        *crate::reanime::BASE.lock().unwrap() = Some(format!("{server}/ra"));
        *crate::nyaa::SEARCH_BASE.lock().unwrap() = Some(format!("{server}/nyaa"));
        let _reset = Reset;
        let client = reqwest::Client::new();
        let mut plan = SearchPlan::custom("Ink Road");
        plan.anilist = 501;
        let found = rt.block_on(find_releases(&client, &plan, false)).unwrap();
        let kinds: Vec<(Option<StreamSite>, String)> = found
            .iter()
            .map(|r| (r.stream_site(), r.group.clone()))
            .collect();
        assert_eq!(
            kinds,
            [
                (None, "SubsPlease".to_owned()),
                (Some(StreamSite::ReAnime), "VARYG".to_owned()),
            ],
            "the torrent, then the direct download"
        );
        let ReleaseKind::Stream { episodes, .. } = &found[1].kind else {
            panic!("a direct download")
        };
        assert_eq!(
            (
                episodes.len(),
                episodes[0].url.as_str(),
                episodes[0].episode
            ),
            (1, "d2", 2)
        );
        assert_eq!(found[1].resolution, Some(1080));

        // No torrents wanted: the direct download alone.
        plan.torrents = false;
        let found = rt.block_on(find_releases(&client, &plan, false)).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].stream_site(), Some(StreamSite::ReAnime));
    }

    /// ReAnime's file server down (as its own pages see it): its files
    /// aren't offered, and with torrents off, the search says why.
    #[test]
    fn direct_downloads_left_out_while_their_server_is_down() {
        let _net = crate::mock_http::mocked();
        use crate::mock_http::{Resp, mock, reply};
        use serde_json::json;
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                *crate::reanime::BASE.lock().unwrap() = None;
            }
        }
        let rt = tokio::runtime::Runtime::new().unwrap();
        let server = rt.block_on(mock(|req| {
            let path = req.target.split('?').next().unwrap();
            match path {
                "/ra/api/v1/downloads" => {
                    let fs = format!(
                        "{}/fs",
                        crate::reanime::BASE.lock().unwrap().clone().unwrap()
                    );
                    reply(
                        200,
                        json!({"success": true, "page": 1, "total_pages": 1,
                        "downloads": [
                            {"download_id": "d3", "anilist_id": 502, "episode_number": 1,
                             "status": "COMPLETED", "tus_server_id": fs, "download_url": "k3",
                             "title": "Plum.Lantern.S01E01.1080p.WEB-DL-GRP.mkv", "size": 9u64},
                        ]}),
                    )
                }
                "/ra/fs/api/files/k3/cache-status" => Resp::html(522, "error code: 522"),
                other => panic!("unexpected {other}"),
            }
        }));
        *crate::reanime::BASE.lock().unwrap() = Some(format!("{server}/ra"));
        let _reset = Reset;
        let client = reqwest::Client::new();
        let mut plan = SearchPlan::custom("Plum Lantern");
        plan.anilist = 502;
        plan.torrents = false;
        let err = rt
            .block_on(find_releases(&client, &plan, false))
            .unwrap_err();
        assert!(
            format!("{err:#}").contains("ReAnime's file server is down right now"),
            "{err:#}"
        );
    }
}
