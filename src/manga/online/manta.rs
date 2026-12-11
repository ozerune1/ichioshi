//! Manta (manta.net): a store of comics read by the episode, mostly
//! Korean webtoons translated by the store itself. Each series' first
//! few episodes are free to read without an account (some for a while
//! more, as the store frees them); the rest are rented or bought, and
//! aren't listed. A series it rates 18+ (a "[Full ver.]" beside the one
//! for everyone) is only looked at with the app's 18+ setting on; then
//! its full version is the one read. Its novels are left alone.
//!
//! How its API is asked follows Mihon's extension (keiyoushi's
//! extensions-source, `all/manta`, Apache-2.0).

use std::sync::LazyLock;

use anyhow::{Context, Result, bail};
use regex::Regex;

use super::{Series, Site, chapter_number, plainly};
use crate::mangadex::Chapter;

/// Its site, which its API is also on.
pub const WEB: &str = "https://manta.net";
/// What its comics are (its novels are others).
const COMIC: u64 = 10;
/// Its rating for 18+ series (30 is for everyone).
const ADULT: u64 = 40;
/// What a locked episode's pictures end with in place of its own.
const BLACK: &str = "just-black.jpg";

/// Where a search is asked.
pub fn search_path(query: &str) -> String {
    let q: String = url::form_urlencoded::byte_serialize(query.as_bytes()).collect();
    format!("/manta/v1/search/series?lang=en&q={q}")
}

/// A name without its "[Full ver.]" (its 18+ version's).
fn name_of(title: &str) -> (String, bool) {
    static FULL: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)\s*[\[(]\s*full\s+ver(?:sion|\.)?\s*[\])]\s*$").unwrap());
    let full = FULL.is_match(title);
    (FULL.replace(title, "").trim().to_owned(), full)
}

/// Its search results: its comics (an 18+ one only when `adult`; then
/// before the version for everyone of the same name), each with its name,
/// its path its ID.
pub fn search(body: &str, adult: bool) -> Vec<Series> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(body) else {
        return Vec::new();
    };
    let mut found: Vec<(Series, bool)> = (v["data"].as_array().into_iter())
        .flatten()
        .filter(|s| s["type"].as_u64() == Some(COMIC))
        .filter_map(|s| {
            let id = s["id"].as_u64()?;
            let rated = s["data"]["ageRating"]["rate"].as_u64().unwrap_or(0);
            let title = s["data"]["title"]["en"].as_str()?;
            let (name, full) = name_of(title);
            let grown = rated >= ADULT || full;
            if grown && !adult {
                return None;
            }
            Some((
                Series {
                    site: Site::Manta,
                    path: id.to_string(),
                    titles: vec![name],
                    official: true,
                },
                grown,
            ))
        })
        .collect();
    // (Its full version first, when both are there.)
    let order = |s: &Series| plainly(&s.titles[0]);
    let mut i = 0;
    while i < found.len() {
        if !found[i].1
            && let Some(j) = (i + 1..found.len())
                .find(|&j| found[j].1 && order(&found[j].0) == order(&found[i].0))
        {
            let full = found.remove(j);
            found.insert(i, full);
            i += 1;
        }
        i += 1;
    }
    found.into_iter().map(|(s, _)| s).collect()
}

/// Where a series' episodes are listed.
pub fn series_path(id: &str) -> String {
    format!("/front/v1/series/{id}?lang=en")
}

/// A time it gives ("2025-01-01T00:00:00.000Z").
fn when(v: &serde_json::Value) -> Option<chrono::DateTime<chrono::Utc>> {
    chrono::DateTime::parse_from_rfc3339(v.as_str()?)
        .ok()
        .map(|t| t.to_utc())
}

/// A series' episodes free to read at `now` (oldest first): one with no
/// lock, or one its lock says is open (free, or freed for now).
pub fn episodes(body: &str, now: chrono::DateTime<chrono::Utc>) -> Vec<Chapter> {
    static PLAIN: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)^\s*episode\s*\d+(?:\.\d+)?\s*$").unwrap());
    let Ok(v) = serde_json::from_str::<serde_json::Value>(body) else {
        return Vec::new();
    };
    let mut list: Vec<(u64, Chapter)> = (v["data"]["episodes"].as_array().into_iter())
        .flatten()
        .filter(|e| {
            let state = &e["lockData"]["state"];
            state.is_null() || matches!(state.as_u64(), Some(110 | 130))
        })
        .filter(|e| when(&e["openAt"]).is_none_or(|at| at <= now))
        .filter_map(|e| {
            let id = e["id"].as_u64()?;
            let ord = e["ord"].as_u64()?;
            let title = (e["data"]["title"].as_str()).map(str::trim);
            // Numbered as it says ("S2 Episode 41"); a prologue as 0; one
            // without a number (a side story) left out, not to be taken
            // for another.
            let number = match title {
                None | Some("") => Some(ord.to_string()),
                Some(t) if t.to_lowercase().starts_with("prologue") => Some("0".into()),
                Some(t) => chapter_number(t),
            }?;
            let title = title
                .filter(|t| !t.is_empty() && !PLAIN.is_match(t))
                .map(str::to_owned);
            Some((
                ord,
                Chapter {
                    id: format!("{}{id}", Site::Manta.prefix()),
                    number: Some(number),
                    title,
                    lang: "en".into(),
                    published: e["openAt"].as_str().map(str::to_owned),
                    group: Some(format!("{} · official", Site::Manta.name())),
                    ..Default::default()
                },
            ))
        })
        .collect();
    list.sort_by_key(|(ord, _)| *ord);
    list.into_iter().map(|(_, c)| c).collect()
}

/// Where an episode's pictures are listed.
pub fn episode_path(id: &str) -> String {
    format!("/front/v1/episodes/{id}?lang=en")
}

/// An episode's pictures (each address signed by it, for a while). Its
/// series' banner after them (with no ID of its own) is left out; a
/// locked one's preview is said so.
pub fn pages(body: &str) -> Result<Vec<String>> {
    let v: serde_json::Value =
        serde_json::from_str(body).context("Manta's answer wasn't readable")?;
    let data = &v["data"];
    let cuts: Vec<&serde_json::Value> = (data["cutImages"].as_array().into_iter())
        .flatten()
        .collect();
    let locked = data["isPreview"].as_bool() == Some(true)
        || cuts
            .iter()
            .any(|c| c["downloadUrl"].as_str().is_some_and(|u| u.contains(BLACK)));
    if locked {
        bail!("Manta sells this episode; it isn't free to read now");
    }
    Ok(cuts
        .into_iter()
        .filter(|c| !c["id"].is_null())
        .filter_map(|c| Some(c["downloadUrl"].as_str()?.to_owned()))
        .collect())
}
