//! KadoComi (Kadokawa's ComicWalker, comic-walker.com), in Japanese: the
//! episodes it lets you read free now, without signing in. Its API names
//! a series' latest and first episodes and those of its books; an
//! episode's pictures come XOR'd with a key sent along with each (its
//! "drmHash"), undone here as its reader does.
//!
//! How it's asked follows Mihon's extension (keiyoushi's
//! extensions-source, `ja/kadocomi`, Apache-2.0); HaruNeko's was read for
//! the key's length and its "raw" pages.

use anyhow::{Context, Result, bail};

use super::{Series, Site, japanese, with_how};
use crate::mangadex::Chapter;

/// Its site (its API's under it).
pub const WEB: &str = "https://comic-walker.com";

/// Where its search is asked.
pub fn search_path(query: &str) -> String {
    let q: String = url::form_urlencoded::byte_serialize(query.as_bytes()).collect();
    format!("/api/search/keywords?keywords={q}&limit=30&offset=0&sortBy=popularity")
}

/// Its search's series (each's code its path).
pub fn search(body: &str) -> Vec<Series> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(body) else {
        return Vec::new();
    };
    (v["result"].as_array().into_iter())
        .flatten()
        .filter_map(|s| {
            Some(Series {
                site: Site::KadoComi,
                path: s["code"].as_str()?.to_owned(),
                titles: vec![s["title"].as_str()?.trim().to_owned()],
                official: true,
            })
        })
        .collect()
}

/// Where a series' details are asked (its episodes among them).
pub fn work_path(code: &str) -> String {
    let c: String = url::form_urlencoded::byte_serialize(code.as_bytes()).collect();
    format!("/api/contents/details/work?workCode={c}")
}

/// A series' episodes free to read now, oldest first (each once,
/// wherever it's named: its latest, its first, its books'). A chapter's
/// ID is the episode's, then its page on the site.
pub fn chapters(body: &str, titles: &[String]) -> Result<Vec<Chapter>> {
    let v: serde_json::Value =
        serde_json::from_str(body).context("KadoComi's series wasn't readable")?;
    let Some(work) = v["work"]["code"].as_str() else {
        bail!("KadoComi's series wasn't readable");
    };
    let lists = [
        &v["latestEpisodes"]["result"],
        &v["firstEpisodes"]["result"],
    ];
    let books = (v["comics"]["result"].as_array().into_iter())
        .flatten()
        .map(|b| &b["episodes"]);
    let mut seen = Vec::new();
    let mut found: Vec<(f64, Chapter)> = Vec::new();
    for e in lists
        .into_iter()
        .chain(books)
        .filter_map(|l| l.as_array())
        .flatten()
    {
        let (Some(id), Some(code), Some(title)) =
            (e["id"].as_str(), e["code"].as_str(), e["title"].as_str())
        else {
            continue;
        };
        if seen.iter().any(|s| s == id) || e["isActive"].as_bool() == Some(false) {
            continue;
        }
        seen.push(id.to_owned());
        let sub = (e["subTitle"].as_str())
            .or(e["subtitle"].as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let Some(n) = (e["internal"]["episodeNo"].as_f64())
            .filter(|n| *n > 0.0)
            .or_else(|| japanese::number(title))
        else {
            continue;
        };
        let title = match sub {
            Some(s) => Some(s.to_owned()),
            None => japanese::subtitle(title, titles),
        };
        found.push((
            n,
            Chapter {
                id: format!(
                    "{}{id}/detail/{work}/episodes/{code}",
                    Site::KadoComi.prefix()
                ),
                title,
                lang: "ja".into(),
                published: e["updateDate"].as_str().map(str::to_owned),
                group: Some("KadoComi · official".into()),
                ..Default::default()
            },
        ));
    }
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    let numbers = japanese::apart(&found.iter().map(|f| f.0).collect::<Vec<_>>());
    Ok(found
        .into_iter()
        .zip(numbers)
        .map(|((_, mut c), n)| {
            c.number = Some(japanese::shown(n));
            c
        })
        .collect())
}

/// A chapter's episode ID (its ID up to its page on the site).
pub fn episode_id(rest: &str) -> &str {
    rest.split('/').next().unwrap_or(rest)
}

/// Where an episode's pages are asked (at the width its reader asks).
pub fn viewer_path(episode: &str) -> String {
    let e: String = url::form_urlencoded::byte_serialize(episode.as_bytes()).collect();
    format!("/api/contents/viewer?episodeId={e}&imageSizeType=width:1284")
}

/// An episode's pictures, each XOR'd one with its key (the first 8 bytes
/// of its hash) noted after it; none if it isn't free to read now.
pub fn pages(body: &str) -> Result<Vec<String>> {
    let v: serde_json::Value =
        serde_json::from_str(body).context("KadoComi's pages weren't readable")?;
    let list = v["manuscripts"].as_array().cloned().unwrap_or_default();
    if list.is_empty() {
        bail!("KadoComi doesn't let this episode be read free now");
    }
    list.iter()
        .map(|p| {
            let url = p["drmImageUrl"].as_str().context("a page has no picture")?;
            match p["drmMode"].as_str() {
                Some("raw") => Ok(url.to_owned()),
                // (Mihon doesn't read its mode: XOR'd, as most are.)
                Some("xor") | None => {
                    let hash = p["drmHash"].as_str().unwrap_or_default();
                    let key = hash
                        .get(..16)
                        .filter(|k| k.chars().all(|c| c.is_ascii_hexdigit()));
                    let key = key.context("a page's key isn't readable")?;
                    Ok(with_how(url, &[("xor", key.to_ascii_lowercase())]))
                }
                Some(other) => {
                    bail!("KadoComi's pages are kept in a way the app can't read ({other})")
                }
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_its_episodes() {
        let names = vec!["灯の街".to_owned()];
        let ep = |id: &str, no: u32, title: &str, active: bool| {
            serde_json::json!({"id": id, "code": format!("c{id}"), "title": title,
                "subTitle": null, "updateDate": "2026-01-01T00:00:00.000Z",
                "internal": {"episodeNo": no}, "isActive": active})
        };
        let body = serde_json::json!({
            "work": {"code": "W1", "title": "灯の街"},
            "latestEpisodes": {"result": [ep("e3", 3, "第3話", true), ep("e4", 4, "第4話", false)]},
            "firstEpisodes": {"result": [ep("e1", 1, "第1話", true), ep("e2", 2, "第2話 夜の潮", true)]},
            "comics": {"result": [{"episodes": [ep("e1", 1, "第1話", true)]}]},
        })
        .to_string();
        let list = chapters(&body, &names).unwrap();
        let shown: Vec<(&str, &str, Option<&str>)> = list
            .iter()
            .map(|c| {
                (
                    c.id.as_str(),
                    c.number.as_deref().unwrap(),
                    c.title.as_deref(),
                )
            })
            .collect();
        assert_eq!(
            shown,
            [
                ("kado:e1/detail/W1/episodes/ce1", "1", None),
                ("kado:e2/detail/W1/episodes/ce2", "2", Some("夜の潮")),
                ("kado:e3/detail/W1/episodes/ce3", "3", None),
            ],
            "each once, oldest first; the one not free left out"
        );
        assert_eq!(episode_id("e1/detail/W1/episodes/ce1"), "e1");
    }

    #[test]
    fn reads_its_pages() {
        let body = serde_json::json!({"manuscripts": [
            {"drmMode": "xor", "drmHash": "0A1B2C3D4E5F6071ffff", "drmImageUrl": "https://img.example/1.webp?t=1"},
            {"drmMode": "raw", "drmHash": "", "drmImageUrl": "https://img.example/2.webp"},
        ]})
        .to_string();
        assert_eq!(
            pages(&body).unwrap(),
            [
                "https://img.example/1.webp?t=1#xor=0a1b2c3d4e5f6071",
                "https://img.example/2.webp"
            ]
        );
        assert_eq!(
            pages(r#"{"manuscripts": []}"#).unwrap_err().to_string(),
            "KadoComi doesn't let this episode be read free now"
        );
    }
}
