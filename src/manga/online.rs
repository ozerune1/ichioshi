//! Manga sites besides MangaDex to read and save chapters from directly:
//! Weeb Central (its official translations, as lossless pictures) and
//! MangaPill. Each is found by the manga's names, its chapter list read,
//! and a chapter's pages listed; asked politely (spaced), as a browser
//! would. A site that asks for a browser check is left alone.

use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use regex::Regex;

use crate::mangadex::Chapter;
use crate::net::Throttle;

static WEEB_CENTRAL_PAGES: Throttle = Throttle::new(Duration::from_millis(400));
static MANGAPILL_PAGES: Throttle = Throttle::new(Duration::from_millis(400));

/// Stand-ins for the sites, for tests.
pub static WEEB_CENTRAL_BASE: Mutex<Option<String>> = Mutex::new(None);
pub static MANGAPILL_BASE: Mutex<Option<String>> = Mutex::new(None);

/// The browsers' own, as the sites see most.
const AGENT: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) \
                     Chrome/140.0 Safari/537.36";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Site {
    WeebCentral,
    MangaPill,
}

pub const SITES: [Site; 2] = [Site::WeebCentral, Site::MangaPill];

impl Site {
    pub fn name(self) -> &'static str {
        match self {
            Site::WeebCentral => "Weeb Central",
            Site::MangaPill => "MangaPill",
        }
    }

    /// What its chapters' IDs start with.
    fn prefix(self) -> &'static str {
        match self {
            Site::WeebCentral => "wc:",
            Site::MangaPill => "mp:",
        }
    }

    /// The site a chapter's from, if it's one of these.
    pub fn of(chapter_id: &str) -> Option<Site> {
        SITES
            .into_iter()
            .find(|s| chapter_id.starts_with(s.prefix()))
    }

    fn base(self) -> String {
        let (stand_in, real) = match self {
            Site::WeebCentral => (&WEEB_CENTRAL_BASE, "https://weebcentral.com"),
            Site::MangaPill => (&MANGAPILL_BASE, "https://mangapill.com"),
        };
        // Tests reach the real sites only when asked (the live check):
        // otherwise their stand-in, or nowhere.
        #[cfg(test)]
        {
            if let Some(b) = stand_in.lock().unwrap().clone() {
                return b;
            }
            if std::env::var_os("ONLINE_QUERY").is_none() {
                return "http://127.0.0.1:9".to_owned();
            }
        }
        let _ = stand_in;
        real.to_owned()
    }

    /// What its pictures want to be asked from.
    pub fn referer(self) -> String {
        format!("{}/", self.base())
    }

    fn throttle(self) -> &'static Throttle {
        match self {
            Site::WeebCentral => &WEEB_CENTRAL_PAGES,
            Site::MangaPill => &MANGAPILL_PAGES,
        }
    }

    /// A chapter's page on the site, to say where a saved one came from.
    pub fn web(chapter_id: &str) -> Option<String> {
        let site = Site::of(chapter_id)?;
        let rest = &chapter_id[site.prefix().len()..];
        Some(match site {
            Site::WeebCentral => format!("{}/chapters/{rest}", site.base()),
            Site::MangaPill => format!("{}{rest}", site.base()),
        })
    }
}

/// A manga on a site.
#[derive(Clone, Debug, PartialEq)]
pub struct Series {
    pub site: Site,
    /// Its address on the site, from its root.
    pub path: String,
    pub titles: Vec<String>,
    /// Official translations (Weeb Central says).
    pub official: bool,
}

/// "&amp;" is "&", and so on.
fn unescape(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&#39;", "'")
        .replace("&#x27;", "'")
        .replace("&quot;", "\"")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .trim()
        .to_owned()
}

/// A name, plainly: lowercase, words only.
fn plainly(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_alphanumeric() {
                c.to_lowercase().next().unwrap_or(c)
            } else {
                ' '
            }
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// A chapter's number in what a site calls it ("Chapter 95", "Episode 3").
fn chapter_number(label: &str) -> Option<String> {
    static NUMBER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\b(?:chapter|episode|ch\.?|ep\.?)\s*(\d+(?:\.\d+)?)").unwrap()
    });
    let n = NUMBER.captures(label)?[1].parse::<f64>().ok()?;
    Some(if n.fract() == 0.0 {
        format!("{n:.0}")
    } else {
        format!("{n}")
    })
}

/// Weeb Central's search results.
fn weeb_central_search(html: &str) -> Vec<Series> {
    static LINK: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"href="[^"]*?(/series/[0-9A-Za-z]+/[^"]*)""#).unwrap());
    static TITLE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"alt="([^"]*?) cover""#).unwrap());
    html.split("<article class=\"bg-base-300")
        .skip(1)
        .filter_map(|block| {
            let path = LINK.captures(block)?[1].to_owned();
            let title = unescape(&TITLE.captures(block)?[1]);
            Some(Series {
                site: Site::WeebCentral,
                path,
                titles: vec![title],
                official: block.contains(">Official<"),
            })
        })
        .collect()
}

/// Weeb Central's chapters of a manga (its full list); each official
/// translation's marked so.
fn weeb_central_chapters(html: &str) -> Vec<Chapter> {
    static ENTRY: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?s)<a href="[^"]*?/chapters/([0-9A-Za-z]+)"[^>]*>(.*?)</a>"#).unwrap()
    });
    static TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<[^>]*>").unwrap());
    static WHEN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"datetime="([^"]+)""#).unwrap());
    ENTRY
        .captures_iter(html)
        .filter_map(|c| {
            let inside = &c[2];
            let text = TAG.replace_all(inside, " ");
            let label = text
                .split_whitespace()
                .filter(|w| !w.contains('T') || !w.contains(':'))
                .collect::<Vec<_>>()
                .join(" ");
            let number = chapter_number(&label)?;
            let official = inside.contains("badge-official");
            Some(Chapter {
                id: format!("{}{}", Site::WeebCentral.prefix(), &c[1]),
                number: Some(number),
                lang: "en".into(),
                published: WHEN.captures(inside).map(|w| w[1].to_owned()),
                group: Some(
                    if official {
                        "Weeb Central · official"
                    } else {
                        "Weeb Central"
                    }
                    .into(),
                ),
                ..Default::default()
            })
        })
        .collect()
}

/// A Weeb Central chapter's pictures.
fn weeb_central_pages(html: &str) -> Vec<String> {
    static IMG: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"<img\s+src="(https?://[^"]+)""#).unwrap());
    IMG.captures_iter(html)
        .map(|c| unescape(&c[1]))
        .filter(|u| !u.contains("/static/"))
        .collect()
}

/// MangaPill's search results.
fn mangapill_search(html: &str) -> Vec<Series> {
    static ENTRY: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r#"(?s)<a href="(/manga/\d+/[^"]*)" class="mb-2">\s*<div[^>]*>(.*?)</div>\s*(?:<div[^>]*>(.*?)</div>)?"#,
        )
        .unwrap()
    });
    ENTRY
        .captures_iter(html)
        .map(|c| Series {
            site: Site::MangaPill,
            path: c[1].to_owned(),
            titles: [Some(&c[2]), c.get(3).map(|m| m.as_str())]
                .into_iter()
                .flatten()
                .map(unescape)
                .filter(|t| !t.is_empty())
                .collect(),
            official: false,
        })
        .collect()
}

/// MangaPill's chapters of a manga.
fn mangapill_chapters(html: &str) -> Vec<Chapter> {
    static ENTRY: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"href="(/chapters/[^"]+)"[^>]*>\s*([^<]*?)\s*</a>"#).unwrap()
    });
    ENTRY
        .captures_iter(html)
        .filter_map(|c| {
            Some(Chapter {
                id: format!("{}{}", Site::MangaPill.prefix(), &c[1]),
                number: Some(chapter_number(&c[2])?),
                lang: "en".into(),
                group: Some("MangaPill".into()),
                ..Default::default()
            })
        })
        .collect()
}

/// A MangaPill chapter's pictures.
fn mangapill_pages(html: &str) -> Vec<String> {
    static IMG: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"<img\s+class="js-page"[^>]*?data-src="([^"]+)""#).unwrap());
    IMG.captures_iter(html).map(|c| unescape(&c[1])).collect()
}

/// A page of a site, as a browser asks for it; one asking for a browser
/// check is said, not gone around.
async fn get(http: &reqwest::Client, site: Site, path_and_query: &str) -> Result<String> {
    site.throttle().wait().await;
    let url = format!("{}{path_and_query}", site.base());
    let resp = http
        .get(&url)
        .header(reqwest::header::USER_AGENT, AGENT)
        .header(reqwest::header::REFERER, site.referer())
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .with_context(|| format!("couldn't reach {}", site.name()))?;
    let status = resp.status();
    let body = resp
        .text()
        .await
        .with_context(|| format!("{}'s answer didn't come", site.name()))?;
    if body.contains("Just a moment...") || body.contains("cf-chl") {
        bail!("{} asks for a browser check", site.name());
    }
    if !status.is_success() {
        bail!("{} answered {status}", site.name());
    }
    Ok(body)
}

/// The manga on a site: the first of its search results (by each of the
/// manga's names in turn) with one of its names.
pub async fn find(http: &reqwest::Client, site: Site, names: &[String]) -> Result<Option<Series>> {
    let wanted: Vec<String> = names
        .iter()
        .map(|n| plainly(n))
        .filter(|n| !n.is_empty())
        .collect();
    // Asked by its names in Latin letters (the sites' titles are), the
    // first three.
    let latin = |n: &&String| {
        n.chars()
            .filter(|c| c.is_alphabetic())
            .all(|c| c.is_ascii() || ('\u{c0}'..='\u{24f}').contains(&c))
    };
    let mut asked = Vec::new();
    for name in names
        .iter()
        .filter(latin)
        .filter(|n| !plainly(n).is_empty())
    {
        if asked.len() == 3 {
            break;
        }
        let q = plainly(name);
        if asked.contains(&q) {
            continue;
        }
        asked.push(q.clone());
        let query: String = url::form_urlencoded::byte_serialize(q.as_bytes()).collect();
        let found = match site {
            Site::WeebCentral => weeb_central_search(
                &get(
                    http,
                    site,
                    &format!(
                        "/search/data?text={query}&sort=Best+Match&order=Ascending&official=Any\
                         &anime=Any&adult=Any&display_mode=Full+Display"
                    ),
                )
                .await?,
            ),
            Site::MangaPill => {
                mangapill_search(&get(http, site, &format!("/search?q={query}")).await?)
            }
        };
        if let Some(s) = found
            .into_iter()
            .find(|s| s.titles.iter().any(|t| wanted.contains(&plainly(t))))
        {
            return Ok(Some(s));
        }
    }
    Ok(None)
}

/// A manga's chapters on a site.
pub async fn chapters(http: &reqwest::Client, series: &Series) -> Result<Vec<Chapter>> {
    Ok(match series.site {
        Site::WeebCentral => {
            let id = series
                .path
                .trim_start_matches("/series/")
                .split('/')
                .next()
                .unwrap_or_default()
                .to_owned();
            let html = get(
                http,
                series.site,
                &format!("/series/{id}/full-chapter-list"),
            )
            .await?;
            weeb_central_chapters(&html)
        }
        Site::MangaPill => mangapill_chapters(&get(http, series.site, &series.path).await?),
    })
}

/// A chapter's pictures, and what to ask them from.
pub async fn pages(http: &reqwest::Client, chapter_id: &str) -> Result<(Vec<String>, String)> {
    let Some(site) = Site::of(chapter_id) else {
        bail!("not a chapter of these sites");
    };
    let rest = &chapter_id[site.prefix().len()..];
    let urls = match site {
        Site::WeebCentral => weeb_central_pages(
            &get(
                http,
                site,
                &format!(
                    "/chapters/{rest}/images?is_prev=False&current_page=1&reading_style=long_strip"
                ),
            )
            .await?,
        ),
        Site::MangaPill => mangapill_pages(&get(http, site, rest).await?),
    };
    if urls.is_empty() {
        bail!("{} shows no pages for it", site.name());
    }
    Ok((urls, site.referer()))
}

/// A picture of a page.
pub async fn picture(http: &reqwest::Client, url: &str, referer: &str) -> Result<Vec<u8>> {
    let resp = http
        .get(url)
        .header(reqwest::header::USER_AGENT, AGENT)
        .header(reqwest::header::REFERER, referer)
        .timeout(Duration::from_secs(60))
        .send()
        .await
        .context("couldn't reach the page's server")?;
    let status = resp.status();
    if !status.is_success() {
        bail!("the page's server answered {status}");
    }
    let bytes = resp.bytes().await.context("the page didn't come")?;
    if super::pages::mime(&bytes).is_none() {
        bail!("the page isn't a picture");
    }
    Ok(bytes.to_vec())
}

/// Which of a manga's chapters to read from where, for each number: the
/// official translation first, then MangaDex's (in your language), then
/// another site's. Bigger is better.
pub fn rank(c: &Chapter) -> u8 {
    match Site::of(&c.id) {
        Some(Site::WeebCentral) if c.group.as_deref().is_some_and(|g| g.ends_with("official")) => 3,
        None => 2,
        Some(Site::WeebCentral) => 1,
        Some(Site::MangaPill) => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_weeb_central() {
        let search = r#"<div>
          <article class="bg-base-300 flex gap-4 p-4"> <section>
            <a href="https://weebcentral.com/series/01ABCDEF/Ink-Road"> <img src="x.jpg" alt="Ink Road cover">
            <div class="absolute">Official</div></a></section></article>
          <article class="bg-base-300 flex gap-4 p-4"> <section>
            <a href="https://weebcentral.com/series/01ZZZ/Ink-Road-Again"> <img src="y.jpg" alt="Ink Road: Again &amp; Again cover">
            </a></section></article></div>"#;
        let found = weeb_central_search(search);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].path, "/series/01ABCDEF/Ink-Road");
        assert_eq!(found[0].titles, ["Ink Road"]);
        assert!(found[0].official && !found[1].official);
        assert_eq!(found[1].titles, ["Ink Road: Again & Again"]);

        let list = r#"
          <a href="/chapters/01CH95" class="hover:bg-base-300 flex-1"> <span class="me-2">
            <img src="/static/images/chapter-badge-official.svg"></span>
            <span class="grow"><span class="">Chapter 95</span></span>
            <time class="text-datetime" datetime="2024-09-07T17:04:15.717Z">2024-09-07T17:04:15.717343Z</time></a>
          <a href="/chapters/01CH94"><span>Chapter 94.5</span></a>
          <a href="/chapters/01X"><span>Notice</span></a>"#;
        let chapters = weeb_central_chapters(list);
        let got: Vec<(&str, Option<&str>, Option<&str>)> = chapters
            .iter()
            .map(|c| (c.id.as_str(), c.number.as_deref(), c.group.as_deref()))
            .collect();
        assert_eq!(
            got,
            [
                ("wc:01CH95", Some("95"), Some("Weeb Central · official")),
                ("wc:01CH94", Some("94.5"), Some("Weeb Central")),
            ]
        );
        assert_eq!(
            chapters[0].published.as_deref(),
            Some("2024-09-07T17:04:15.717Z")
        );

        let pages = r#"<section id="chapter-images"><img
		src="https://pics.example/0095-001.png" alt="Page 1">
          <img src="https://pics.example/0095-002.png" alt="Page 2"><img src="/static/images/x.svg"></section>"#;
        assert_eq!(
            weeb_central_pages(pages),
            [
                "https://pics.example/0095-001.png",
                "https://pics.example/0095-002.png"
            ]
        );
    }

    #[test]
    fn reads_mangapill() {
        let search = r#"<div><a href="/manga/77/ink-road" class="relative block"><img alt="Ink Road"/></a>
          <div class="flex flex-col"><a href="/manga/77/ink-road" class="mb-2">
          <div class="mt-3 font-black">Sumi no Michi</div>
          <div class="line-clamp-2 text-xs">Ink Road</div></a></div></div>"#;
        let found = mangapill_search(search);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].path, "/manga/77/ink-road");
        assert_eq!(found[0].titles, ["Sumi no Michi", "Ink Road"]);

        let list = r#"<a class="border" href="/chapters/77-10095000/ink-road-chapter-95" title="Ink Road Chapter 95">Chapter 95</a>
          <a class="border" href="/chapters/77-10090500/ink-road-chapter-90.5" title="x">Chapter 90.5</a>"#;
        let ids: Vec<(String, Option<String>)> = mangapill_chapters(list)
            .into_iter()
            .map(|c| (c.id, c.number))
            .collect();
        assert_eq!(
            ids,
            [
                (
                    "mp:/chapters/77-10095000/ink-road-chapter-95".into(),
                    Some("95".into())
                ),
                (
                    "mp:/chapters/77-10090500/ink-road-chapter-90.5".into(),
                    Some("90.5".into())
                ),
            ]
        );
        assert!(
            Site::web("mp:/chapters/77-10095000/ink-road-chapter-95")
                .unwrap()
                .ends_with("/chapters/77-10095000/ink-road-chapter-95")
        );

        let pages = r#"<picture><img class="js-page" data-src="https://cdn.example/77/10095000/1.jpeg?t=1" alt="p1"/></picture>
          <picture><img class="js-page" data-src="https://cdn.example/77/10095000/2.jpeg?t=1" alt="p2"/></picture>"#;
        assert_eq!(mangapill_pages(pages).len(), 2);
    }

    #[test]
    fn official_translations_first() {
        let c = |id: &str, group: &str| Chapter {
            id: id.into(),
            group: Some(group.into()),
            ..Default::default()
        };
        let mut all = [
            c("mp:/x", "MangaPill"),
            c("wc:1", "Weeb Central"),
            c("md-1", "Some Scans"),
            c("wc:2", "Weeb Central · official"),
        ];
        all.sort_by_key(|c| std::cmp::Reverse(rank(c)));
        let ids: Vec<&str> = all.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["wc:2", "md-1", "wc:1", "mp:/x"]);
    }

    /// The real sites: a manga's chapters on each (`ONLINE_QUERY`), and a
    /// chapter's page list (names and counts only; no pictures).
    #[test]
    #[ignore = "network"]
    fn live_sites() {
        let Ok(query) = std::env::var("ONLINE_QUERY") else {
            return;
        };
        let rt = tokio::runtime::Runtime::new().unwrap();
        let http = reqwest::Client::new();
        for site in SITES {
            let found = rt.block_on(find(&http, site, std::slice::from_ref(&query)));
            println!(
                "{}: {:?}",
                site.name(),
                found.as_ref().map(|f| f.as_ref().map(|s| &s.path))
            );
            let Ok(Some(series)) = found else { continue };
            let list = rt.block_on(chapters(&http, &series)).unwrap();
            let n: Vec<f64> = list
                .iter()
                .filter_map(|c| c.number.as_deref()?.parse().ok())
                .collect();
            println!(
                "  {} chapters, {:?} to {:?}",
                n.len(),
                n.iter().copied().reduce(f64::min),
                n.iter().copied().reduce(f64::max)
            );
            if let Some(c) = list.first() {
                let (urls, _) = rt.block_on(pages(&http, &c.id)).unwrap();
                println!("  chapter {:?}: {} pages", c.number, urls.len());
            }
        }
    }
}
