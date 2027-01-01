//! 18+ covers as they were published.
//!
//! AniList, where covers come from, only takes censored ones for 18+
//! titles. The same covers uncensored are at hanime.tv (anime: all of them
//! in its search database, one request) and MangaDex (manga, by their
//! AniList link). What's kept in the library stays AniList's address: it
//! names the title it's of ([`Key::of_cover`]), and only where a cover's
//! drawn is the other one taken ([`Swaps`]), so that a title neither has,
//! or 18+ turned off, is as it was.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::task::JoinSet;

/// An AniList title: an anime, or a manga or novel (`book`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Key {
    pub book: bool,
    pub id: u64,
}

impl Key {
    /// The title a cover on AniList is of: its address says
    /// (".../anilistcdn/media/anime/cover/large/bx101-AbCd.jpg").
    pub fn of_cover(url: &str) -> Option<Key> {
        let (_, rest) = url.split_once("/anilistcdn/media/")?;
        let (kind, rest) = rest.split_once("/cover/")?;
        let book = match kind {
            "anime" => false,
            "manga" => true,
            _ => return None,
        };
        let file = rest.rsplit('/').next()?;
        let id = file.trim_start_matches(|c: char| c.is_ascii_alphabetic());
        let end = id.find(|c: char| !c.is_ascii_digit())?;
        let id = id[..end].parse().ok()?;
        Some(Key { book, id })
    }
}

/// A title whose cover is wanted, and what it's found by.
#[derive(Clone, Debug, PartialEq)]
pub struct Title {
    pub key: Key,
    /// English, romaji, native.
    pub names: Vec<String>,
    pub year: Option<i32>,
    /// Its MangaDex ID, if that's known already.
    pub mangadex: Option<String>,
}

/// What was found for a title: its cover, or that there's none; an error
/// when that couldn't be asked.
pub type Found = (Key, Result<Option<String>, String>);

/// What to draw in place of AniList's covers.
#[derive(Clone, Debug, Default)]
pub struct Swaps(Arc<HashMap<Key, String>>);

impl Swaps {
    pub fn new(covers: HashMap<Key, String>) -> Self {
        Swaps(Arc::new(covers))
    }

    /// The cover to draw for the one at `url` (itself, unless there's
    /// another).
    pub fn of<'a>(&'a self, url: &'a str) -> &'a str {
        if self.0.is_empty() {
            return url;
        }
        Key::of_cover(url)
            .and_then(|k| self.0.get(&k))
            .map_or(url, String::as_str)
    }

    /// The covers in a page of the phone app's ("cover", and "art": what a
    /// shelf shows when there's no banner).
    pub fn apply(&self, page: &mut Value) {
        if self.0.is_empty() {
            return;
        }
        match page {
            Value::Object(fields) => {
                for (name, v) in fields {
                    match v {
                        Value::String(url) if name == "cover" || name == "art" => {
                            let shown = self.of(url);
                            if shown != url {
                                *url = shown.to_owned();
                            }
                        }
                        v => self.apply(v),
                    }
                }
            }
            Value::Array(items) => items.iter_mut().for_each(|v| self.apply(v)),
            _ => {}
        }
    }
}

/// Anime's covers, from hanime.tv.
pub async fn anime(http: &reqwest::Client, titles: &[Title]) -> Vec<Found> {
    /// Covers looked at at once.
    const AT_ONCE: usize = 6;
    let covers = match crate::sites::covers(http, titles).await {
        Ok(covers) => covers,
        Err(e) => {
            tracing::warn!("uncensored covers from hanime.tv: {e:#}");
            let why = format!("{e:#}");
            return titles.iter().map(|t| (t.key, Err(why.clone()))).collect();
        }
    };
    let mut out = Vec::new();
    let mut found = Vec::new();
    for (t, cover) in titles.iter().zip(covers) {
        match cover {
            Some(url) => found.push((t.key, url)),
            None => out.push((t.key, Ok(None))),
        }
    }
    for some in found.chunks(AT_ONCE) {
        let mut asked = JoinSet::new();
        for (key, url) in some.iter().cloned() {
            let http = http.clone();
            asked.spawn(async move { (key, checked(&http, url).await) });
        }
        out.extend(asked.join_all().await);
    }
    out
}

/// Manga's covers, from MangaDex: one after another, so that a chapter
/// being opened waits for one of them at most.
pub async fn books(http: &reqwest::Client, titles: &[Title]) -> Vec<Found> {
    let mut out = Vec::new();
    for t in titles {
        let names: Vec<&str> = t.names.iter().map(String::as_str).collect();
        let found =
            match crate::mangadex::cover(http, &names, t.key.id, t.mangadex.as_deref()).await {
                Ok(Some(url)) => checked(http, url).await,
                Ok(None) => Ok(None),
                Err(e) => Err(format!("{e:#}")),
            };
        if let Err(e) = &found {
            tracing::warn!("uncensored cover of manga {}: {e}", t.key.id);
        }
        out.push((t.key, found));
    }
    out
}

/// `url`, if there's a picture there. (Some networks don't let 18+ sites'
/// addresses through: then AniList's cover is better than none.)
async fn checked(http: &reqwest::Client, url: String) -> Result<Option<String>, String> {
    match is_picture(http, &url).await {
        Ok(there) => Ok(there.then_some(url)),
        Err(e) => Err(format!("{e:#}")),
    }
}

async fn is_picture(http: &reqwest::Client, url: &str) -> Result<bool> {
    // (Only its headers are read. MangaDex's server answers no HEAD.)
    let resp = http
        .get(url)
        .timeout(Duration::from_secs(20))
        .send()
        .await
        .context("couldn't reach the cover")?;
    let status = resp.status();
    if matches!(status.as_u16(), 404 | 410) {
        return Ok(false);
    }
    if !status.is_success() {
        bail!("the cover's server returned HTTP {status}");
    }
    Ok((resp.headers().get(reqwest::header::CONTENT_TYPE))
        .and_then(|t| t.to_str().ok())
        .is_some_and(|t| t.starts_with("image/")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const ANIME: &str = "https://s4.anilist.co/file/anilistcdn/media/anime/cover";
    const MANGA: &str = "https://s4.anilist.co/file/anilistcdn/media/manga/cover";

    #[test]
    fn reads_whose_cover_it_is() {
        let key = |url: &str| Key::of_cover(url).map(|k| (k.book, k.id));
        assert_eq!(
            key(&format!("{ANIME}/large/bx101-AbC9.jpg")),
            Some((false, 101))
        );
        assert_eq!(key(&format!("{ANIME}/medium/101.jpg")), Some((false, 101)));
        assert_eq!(
            key(&format!("{MANGA}/large/nx30.png?try=1")),
            Some((true, 30))
        );
        // Not a cover of a title's.
        for other in [
            format!("{ANIME}/large/default.jpg"),
            "https://s4.anilist.co/file/anilistcdn/media/anime/banner/101-x.jpg".into(),
            "https://s4.anilist.co/file/anilistcdn/character/large/b101-x.png".into(),
            "https://covers.example/anime/101.jpg".into(),
            String::new(),
        ] {
            assert_eq!(key(&other), None, "{other}");
        }
    }

    /// Only the covers there's another for are changed, wherever they are
    /// on a page; an anime isn't taken for the manga with its number.
    #[test]
    fn swaps_covers_on_a_page() {
        let cover = format!("{ANIME}/large/bx101-AbC9.jpg");
        let manga = format!("{MANGA}/large/bx101-AbC9.jpg");
        let full = "https://covers.example/lamp.png";
        let swaps = Swaps::new(HashMap::from([(
            Key {
                book: false,
                id: 101,
            },
            full.to_owned(),
        )]));
        let page = json!({
            "cover": cover, "banner": cover, "title": cover,
            "series": [{"cover": manga}, {"cover": null}, {"more": {"art": cover}}],
        });
        let mut swapped = page.clone();
        swaps.apply(&mut swapped);
        assert_eq!(
            swapped,
            json!({
                "cover": full, "banner": cover, "title": cover,
                "series": [{"cover": manga}, {"cover": null}, {"more": {"art": full}}],
            })
        );
        let mut same = page.clone();
        Swaps::default().apply(&mut same);
        assert_eq!(same, page);
    }
}
