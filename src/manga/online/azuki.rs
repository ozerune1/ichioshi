//! Kodansha (kodansha.us) and Omoi (omoi.com): the publisher's own reader
//! and a store of several publishers' manga, both run on one service
//! (Azuki's), told apart by the key each sends. Only the chapters free to
//! read now are listed (each publisher frees the first few, and some for a
//! while); the rest are bought, and aren't. Kodansha is searched through
//! the service; Omoi through its own Discover page, as its site does. A
//! chapter's pictures come XOR'd with one byte, and are undone as their
//! readers do.
//!
//! How the service is asked follows Mihon's extensions (keiyoushi's
//! extensions-source, `en/kodansha` and `en/omoi`, Apache-2.0).

use std::collections::HashMap;
use std::sync::LazyLock;

use anyhow::{Context, Result};
use regex::Regex;

use super::{Series, Site, chapter_number, unescape, with_how};
use crate::mangadex::Chapter;

/// The service both are on.
pub const API: &str = "https://production.api.azuki.co";
/// Kodansha's own site.
pub const KODANSHA_WEB: &str = "https://kodansha.us";
/// Omoi's.
pub const OMOI_WEB: &str = "https://www.omoi.com";
/// Where Kodansha's pictures are (each XOR'd).
const KODANSHA_PICTURES: &str = "production.image-content.azuki.co";
/// What their pictures are XOR'd with (174).
const KEY: &str = "ae";

/// What each sends to say which it is (the keys their sites send, the
/// same for everyone).
pub fn organization(site: Site) -> &'static str {
    match site {
        Site::Omoi => "199e5a19-a236-49f5-81f4-43d4a541748a",
        _ => "fff36c1f-9b3d-418e-b3a9-d2a537ddac06",
    }
}

/// Where a search is asked: Kodansha's of the service (its comics read
/// online), Omoi's of its Discover page.
pub fn search_path(site: Site, home: &str, query: &str) -> String {
    let q: String = url::form_urlencoded::byte_serialize(query.as_bytes()).collect();
    match site {
        Site::Omoi => format!("{home}/discover?q={q}"),
        _ => format!(
            "/mangas/v1?search_string={q}&sort=popular&series_types=comic&format=digital\
             &count=24&offset=0"
        ),
    }
}

/// Kodansha's search results: each series' names (its own and others),
/// its path "uuid/slug".
pub fn search(body: &str) -> Vec<Series> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(body) else {
        return Vec::new();
    };
    (v["mangas"].as_array().into_iter())
        .flatten()
        .filter_map(|m| {
            let (uuid, slug) = (m["uuid"].as_str()?, m["slug"].as_str()?);
            let mut titles = vec![m["name"].as_str()?.trim().to_owned()];
            titles.extend(
                (m["alt_titles"].as_array().into_iter())
                    .flatten()
                    .filter_map(|t| Some(t["name"].as_str()?.trim().to_owned())),
            );
            Some(Series {
                site: Site::Kodansha,
                path: format!("{uuid}/{slug}"),
                titles,
                official: true,
            })
        })
        .collect()
}

/// Omoi's Discover page's series: each card's link (its slug), its ID
/// (the card says), its name (a long one's cut short with "...": left
/// out, it can't be told apart).
pub fn discover(html: &str) -> Vec<Series> {
    static CARD: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"(?s)<a\s([^>]*\ba-card-link\b[^>]*)>(.*?)</a>"#).unwrap());
    static ID: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"data-ga-item-id="series-([0-9A-Za-z-]+)""#).unwrap());
    static HREF: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"href="[^"]*?/series/([0-9A-Za-z_-]+)/?""#).unwrap());
    static TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<[^>]*>").unwrap());
    CARD.captures_iter(html)
        .filter_map(|c| {
            let uuid = &ID.captures(&c[1])?[1];
            let slug = &HREF.captures(&c[1])?[1];
            let name = unescape(&TAG.replace_all(&c[2], " "));
            let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
            (!name.is_empty() && !name.ends_with("...") && !name.ends_with('…')).then(|| Series {
                site: Site::Omoi,
                path: format!("{uuid}/{slug}"),
                titles: vec![name],
                official: true,
            })
        })
        .collect()
}

/// A series' ID and slug, from its path.
pub fn ids(path: &str) -> (&str, &str) {
    path.split_once('/').unwrap_or((path, ""))
}

/// Where its volumes are listed.
pub fn volumes_path(uuid: &str) -> String {
    format!("/mangas/{uuid}/volumes/v0")
}

/// Where its chapters are listed, all at once.
pub fn chapters_path(uuid: &str) -> String {
    format!("/mangas/{uuid}/chapters/v4?order=ascending&count=1000")
}

/// Its volumes' names ("1"), by their IDs.
pub fn volumes(body: &str) -> HashMap<String, String> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(body) else {
        return HashMap::new();
    };
    (v["volumes"].as_array().into_iter())
        .flatten()
        .filter_map(|v| {
            Some((
                v["uuid"].as_str()?.to_owned(),
                v["label"].as_str()?.to_owned(),
            ))
        })
        .collect()
}

/// A time the service gives ("2025-01-01T00:00:00.000Z").
fn when(v: &serde_json::Value) -> Option<chrono::DateTime<chrono::Utc>> {
    chrono::DateTime::parse_from_rfc3339(v.as_str()?)
        .ok()
        .map(|t| t.to_utc())
}

/// A series' chapters free to read at `now` (oldest first), each with
/// where it's read on the site after its ID.
pub fn chapters(
    site: Site,
    slug: &str,
    body: &str,
    volumes: &HashMap<String, String>,
    now: chrono::DateTime<chrono::Utc>,
) -> Vec<Chapter> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(body) else {
        return Vec::new();
    };
    (v["chapters"].as_array().into_iter())
        .flatten()
        .filter(|c| c["is_upcoming"].as_bool() != Some(true))
        // Free from a day, maybe until one.
        .filter(|c| {
            when(&c["free_published_date"]).is_some_and(|from| from <= now)
                && when(&c["free_unpublished_date"]).is_none_or(|until| until > now)
        })
        .filter_map(|c| {
            let uuid = c["uuid"].as_str()?;
            let label = c["label"].as_str()?.trim();
            let volume = (c["volume_uuid"].as_str()).and_then(|v| volumes.get(v).cloned());
            let web = match (site, &volume) {
                (Site::Omoi, _) => format!("/series/{slug}/read/{uuid}"),
                (_, Some(vol)) => {
                    format!("/reader/series/{slug}/volume-{vol}/chapter-{label}/")
                }
                (_, None) => format!("/series/{slug}/"),
            };
            let number = match label.parse::<f64>() {
                Ok(n) if n.fract() == 0.0 => Some(format!("{n:.0}")),
                Ok(n) => Some(format!("{n}")),
                Err(_) => chapter_number(label),
            };
            let title = (c["title"].as_str())
                .map(unescape)
                .filter(|t| !t.is_empty());
            let published = (c["release_date"].as_str())
                .or(c["free_published_date"].as_str())
                .map(str::to_owned);
            Some(Chapter {
                id: format!("{}{uuid}{web}", site.prefix()),
                volume,
                number,
                title,
                lang: "en".into(),
                published,
                group: Some(format!("{} · official", site.name())),
                ..Default::default()
            })
        })
        .collect()
}

/// A chapter's ID on the service, from what follows its site's prefix.
pub fn chapter_uuid(rest: &str) -> &str {
    rest.split_once('/').map_or(rest, |(id, _)| id)
}

/// Where a chapter's pages are listed.
pub fn pages_path(uuid: &str) -> String {
    format!("/chapters/{uuid}/pages/v1")
}

/// A chapter's pictures, the largest of each, and how each is undone
/// (Omoi's asked as its reader asks them: at its largest, XOR'd).
pub fn pages(site: Site, body: &str) -> Result<Vec<String>> {
    static SIZE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"/\d+_").unwrap());
    let v: serde_json::Value = serde_json::from_str(body)
        .with_context(|| format!("{} sent an unexpected response", site.name()))?;
    Ok((v["data"]["pages"].as_array().into_iter())
        .flatten()
        .filter_map(|p| {
            let url = (p["image"]["webp"].as_array()?.iter())
                .filter_map(|i| Some((i["width"].as_u64().unwrap_or(0), i["url"].as_str()?)))
                .max_by_key(|(w, _)| *w)?
                .1;
            Some(match site {
                Site::Omoi => {
                    let url = SIZE.replace_all(url, "/2400_");
                    let sep = if url.contains('?') { '&' } else { '?' };
                    with_how(&format!("{url}{sep}drm=1"), &[("xor", KEY.into())])
                }
                _ if url::Url::parse(url)
                    .is_ok_and(|u| u.host_str() == Some(KODANSHA_PICTURES)) =>
                {
                    with_how(url, &[("xor", KEY.into())])
                }
                _ => url.to_owned(),
            })
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> chrono::DateTime<chrono::Utc> {
        chrono::DateTime::parse_from_rfc3339(s).unwrap().to_utc()
    }

    #[test]
    fn reads_kodansha_and_omoi() {
        // Kodansha's search.
        let body = serde_json::json!({"total_count": "2", "mangas": [
            {"uuid": "u-1", "slug": "lamp-street", "name": "Lamp Street",
             "alt_titles": [{"name": "Ranpu Doori"}]},
            {"uuid": "u-2", "slug": "night-tide", "name": "Night Tide"},
            {"slug": "no-id", "name": "No ID"},
        ]})
        .to_string();
        let found = search(&body);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].path, "u-1/lamp-street");
        assert_eq!(found[0].titles, ["Lamp Street", "Ranpu Doori"]);
        assert_eq!(found[0].site, Site::Kodansha);
        assert_eq!(ids(&found[0].path), ("u-1", "lamp-street"));

        // Omoi's Discover page: a cut-short name left out.
        let html = r#"<ol class="o-series-card-list">
            <li><div class="m-series-card"><h3><a class="a-card-link" href="/series/lamp-street"
               data-ga-item-id="series-1a2b-3c">Lamp Street &amp; Friends</a></h3></div></li>
            <li><h3><a href="https://www.omoi.com/series/night-tide-and-the-long-road"
               data-ga-item-id="series-9f" class="a-card-link">Night Tide and the Long...</a></h3></li>
            <li><a href="/series/other">An ordinary link</a></li></ol>"#;
        let found = discover(html);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].path, "1a2b-3c/lamp-street");
        assert_eq!(found[0].titles, ["Lamp Street & Friends"]);
        assert_eq!(found[0].site, Site::Omoi);

        // Chapters: free now only, in their volumes.
        let vols =
            volumes(&serde_json::json!({"volumes": [{"uuid": "v-1", "label": "1"}]}).to_string());
        let body = serde_json::json!({"chapters": [
            {"uuid": "c-1", "label": "1", "title": "The Lamp", "volume_uuid": "v-1",
             "release_date": "2024-01-01T00:00:00.000Z",
             "free_published_date": "2024-01-01T00:00:00.000Z"},
            {"uuid": "c-2", "label": "2", "volume_uuid": "v-1",
             "free_published_date": "2024-01-01T00:00:00.000Z",
             "free_unpublished_date": "2026-12-31T00:00:00.000Z"},
            // Free for a while, no longer.
            {"uuid": "c-3", "label": "3", "free_published_date": "2024-01-01T00:00:00.000Z",
             "free_unpublished_date": "2025-01-01T00:00:00.000Z"},
            // Bought only.
            {"uuid": "c-4", "label": "4"},
            // Free later.
            {"uuid": "c-5", "label": "5", "free_published_date": "2027-01-01T00:00:00.000Z"},
            {"uuid": "c-6", "label": "5.5", "free_published_date": "2024-01-01T00:00:00.000Z"},
            {"uuid": "c-7", "label": "6", "is_upcoming": true,
             "free_published_date": "2024-01-01T00:00:00.000Z"},
        ]})
        .to_string();
        let now = at("2026-06-01T00:00:00Z");
        let list = chapters(Site::Kodansha, "lamp-street", &body, &vols, now);
        let got: Vec<(&str, Option<&str>, Option<&str>)> = list
            .iter()
            .map(|c| (c.id.as_str(), c.number.as_deref(), c.volume.as_deref()))
            .collect();
        assert_eq!(
            got,
            [
                (
                    "kds:c-1/reader/series/lamp-street/volume-1/chapter-1/",
                    Some("1"),
                    Some("1")
                ),
                (
                    "kds:c-2/reader/series/lamp-street/volume-1/chapter-2/",
                    Some("2"),
                    Some("1")
                ),
                ("kds:c-6/series/lamp-street/", Some("5.5"), None),
            ]
        );
        assert_eq!(list[0].title.as_deref(), Some("The Lamp"));
        assert_eq!(list[0].group.as_deref(), Some("Kodansha · official"));
        assert_eq!(
            list[0].published.as_deref(),
            Some("2024-01-01T00:00:00.000Z")
        );
        assert_eq!(chapter_uuid("c-1/reader/series/x/"), "c-1");
        let omoi = chapters(Site::Omoi, "lamp-street", &body, &vols, now);
        assert_eq!(omoi[0].id, "omoi:c-1/series/lamp-street/read/c-1");
        assert_eq!(omoi[0].group.as_deref(), Some("Omoi · official"));

        // Pages: the largest of each, undone as each reader does.
        let body = serde_json::json!({"data": {"pages": [
            {"image": {"webp": [
                {"url": "https://production.image-content.azuki.co/p/800_a.webp", "width": 800},
                {"url": "https://production.image-content.azuki.co/p/1600_a.webp", "width": 1600},
            ]}},
            {"image": {"webp": [{"url": "https://elsewhere.example/b.webp", "width": 900}]}},
        ]}})
        .to_string();
        assert_eq!(
            pages(Site::Kodansha, &body).unwrap(),
            [
                "https://production.image-content.azuki.co/p/1600_a.webp#xor=ae",
                "https://elsewhere.example/b.webp",
            ]
        );
        assert_eq!(
            pages(Site::Omoi, &body).unwrap()[0],
            "https://production.image-content.azuki.co/p/2400_a.webp?drm=1#xor=ae"
        );
        assert!(pages(Site::Omoi, "not json").is_err());
    }
}
