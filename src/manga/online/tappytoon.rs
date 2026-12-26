//! Tappytoon (tappytoon.com): a store of webtoons it translates itself,
//! read by the episode. Each series' first few episodes are free to read
//! without an account; the rest are bought or rented, and aren't listed.
//! Its API is asked as its site asks it, as a guest: with the guest
//! session its own pages hand every visitor (in the page's data), asked
//! again when it runs out. A series it rates 18+ is read only by those
//! signed in to it (a guest can't), so it's left out; one rated for
//! adults that a guest may read is only looked at with the app's 18+
//! setting on. Pages are its best pictures: its very high quality ones
//! where a series has them, else its high quality ones.
//!
//! How its API is asked follows Mihon's extension (keiyoushi's
//! extensions-source, `all/tappytoon`, Apache-2.0).

use std::sync::{LazyLock, Mutex};

use anyhow::{Context, Result};
use regex::Regex;

use super::{Series, Site, chapter_number, unescape};
use crate::mangadex::Chapter;

/// Its API.
pub const API: &str = "https://api-global.tappytoon.com";
/// Its site.
pub const WEB: &str = "https://www.tappytoon.com";
/// The page of its site whose data holds a guest's session.
pub const GUEST_PAGE: &str = "/en/comics/discover";

/// A guest's session on its API, as its site's page gives it.
#[derive(Clone, Debug, PartialEq)]
pub struct Guest {
    pub authorization: String,
    pub device: String,
}

/// The guest session the app has now, if any.
pub static GUEST: Mutex<Option<Guest>> = Mutex::new(None);

/// The guest session in its site's page's data (Next.js's, where its
/// requests' headers are kept).
pub fn guest(html: &str) -> Option<Guest> {
    static DATA: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?s)<script[^>]*\bid="__NEXT_DATA__"[^>]*>(.*?)</script>"#).unwrap()
    });
    let data: serde_json::Value = serde_json::from_str(&DATA.captures(html)?[1]).ok()?;
    fn find(v: &serde_json::Value) -> Option<Guest> {
        match v {
            serde_json::Value::Object(o) => {
                if let (Some(a), Some(d)) = (
                    o.get("Authorization").and_then(|a| a.as_str()),
                    o.get("X-Device-Uuid").and_then(|d| d.as_str()),
                ) && !a.is_empty()
                {
                    return Some(Guest {
                        authorization: a.to_owned(),
                        device: d.to_owned(),
                    });
                }
                o.values().find_map(find)
            }
            serde_json::Value::Array(a) => a.iter().find_map(find),
            _ => None,
        }
    }
    // (Where its site keeps them first; anywhere else in its data next.)
    find(&data["props"]["initialState"]["axios"]).or_else(|| find(&data))
}

/// Where a search is asked.
pub fn search_path(query: &str) -> String {
    let q: String = url::form_urlencoded::byte_serialize(query.as_bytes()).collect();
    format!("/comics?locale=en&keyword={q}")
}

/// Whether a rating is for adults ("Mature", "18+").
fn grown(rating: &str) -> bool {
    let r = rating.to_lowercase();
    r.contains("mature") || r.contains("adult") || r.contains("18")
}

/// Its search results: the series a guest may read (one for adults only
/// when `adult`), each with its name and its path "id/slug".
pub fn search(body: &str, adult: bool) -> Vec<Series> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(body) else {
        return Vec::new();
    };
    (v.as_array().into_iter())
        .flatten()
        .filter(|c| c["isAccessible"].as_bool() != Some(false))
        .filter(|c| c["ageRating"]["canUserRead"].as_bool() != Some(false))
        .filter(|c| adult || !c["ageRating"]["name"].as_str().is_some_and(grown))
        .filter_map(|c| {
            let id = c["id"].as_u64()?;
            let slug = c["slug"].as_str()?;
            Some(Series {
                site: Site::Tappytoon,
                path: format!("{id}/{slug}"),
                titles: vec![unescape(c["title"].as_str()?)],
                official: true,
            })
        })
        .collect()
}

/// A series' ID, from its path.
pub fn id(path: &str) -> &str {
    path.split_once('/').map_or(path, |(id, _)| id)
}

/// Where a series' episodes are listed.
pub fn chapters_path(id: &str) -> String {
    format!("/comics/{id}/chapters?locale=en")
}

/// A series' episodes free to read now (oldest first). Each is numbered
/// as its title says ("Episode 12"), a prologue as 0; one without a
/// number (a side story) is left out, not to be taken for another.
pub fn chapters(body: &str) -> Vec<Chapter> {
    static PLAIN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^\s*(?:episode|ep\.?|chapter)?\s*\d+(?:\.\d+)?\s*$").unwrap()
    });
    let Ok(v) = serde_json::from_str::<serde_json::Value>(body) else {
        return Vec::new();
    };
    let mut list: Vec<(f64, Chapter)> = (v.as_array().into_iter())
        .flatten()
        .filter(|c| {
            c["isAccessible"].as_bool() == Some(true) && c["isFree"].as_bool() == Some(true)
        })
        .filter_map(|c| {
            let id = c["id"].as_u64()?;
            let order = c["order"].as_f64().unwrap_or(0.0);
            let title = c["title"].as_str().map(unescape).unwrap_or_default();
            let number = if let Ok(n) = title.parse::<f64>() {
                Some(if n.fract() == 0.0 {
                    format!("{n:.0}")
                } else {
                    format!("{n}")
                })
            } else if title.to_lowercase().starts_with("prologue") {
                Some("0".into())
            } else {
                chapter_number(&title)
            }?;
            let subtitle = c["subtitle"].as_str().map(unescape).unwrap_or_default();
            let named = (!title.is_empty() && !PLAIN.is_match(&title)).then_some(title);
            let title = match (named, subtitle.is_empty()) {
                (Some(t), false) => Some(format!("{t} - {subtitle}")),
                (Some(t), true) => Some(t),
                (None, false) => Some(subtitle),
                (None, true) => None,
            };
            Some((
                order,
                Chapter {
                    id: format!("{}{id}", Site::Tappytoon.prefix()),
                    number: Some(number),
                    title,
                    lang: "en".into(),
                    published: c["willAccessibleAt"].as_str().map(str::to_owned),
                    group: Some(format!("{} · official", Site::Tappytoon.name())),
                    ..Default::default()
                },
            ))
        })
        .collect();
    list.sort_by(|a, b| a.0.total_cmp(&b.0));
    list.into_iter().map(|(_, c)| c).collect()
}

/// Where an episode's pictures are listed, at a quality ("super_high",
/// "high").
pub fn pages_path(chapter: &str, variant: &str) -> String {
    format!("/content-delivery/contents?chapterId={chapter}&variant={variant}&locale=en")
}

/// An episode's pictures.
pub fn pages(body: &str) -> Result<Vec<String>> {
    let v: serde_json::Value =
        serde_json::from_str(body).context("Tappytoon sent an unexpected response")?;
    Ok((v["media"].as_array().into_iter())
        .flatten()
        .filter_map(|m| Some(m["path"].as_str()?.to_owned()))
        .filter(|p| p.starts_with("http"))
        .collect())
}
