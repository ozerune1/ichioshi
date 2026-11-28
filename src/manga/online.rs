//! Manga sites besides MangaDex to read and save chapters from directly:
//! Weeb Central (its official translations, as lossless pictures) and
//! MangaPill; and for 18+ manga, nhentai (its API, as its docs ask: the
//! app named). Each is found by the manga's names, its chapter list read,
//! and a chapter's pages listed; asked politely (spaced). A site that asks
//! for a browser check is left alone.

use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use regex::Regex;

use crate::mangadex::Chapter;
use crate::net::Throttle;

static WEEB_CENTRAL_PAGES: Throttle = Throttle::new(Duration::from_millis(400));
static MANGAPILL_PAGES: Throttle = Throttle::new(Duration::from_millis(400));
// nhentai's limits for apps without an account: 20 galleries and 10
// searches a minute.
static NHENTAI_API: Throttle = Throttle::new(Duration::from_millis(3200));
static NHENTAI_SEARCH: Throttle = Throttle::new(Duration::from_millis(6500));

/// Stand-ins for the sites, for tests.
pub static WEEB_CENTRAL_BASE: Mutex<Option<String>> = Mutex::new(None);
pub static MANGAPILL_BASE: Mutex<Option<String>> = Mutex::new(None);
pub static NHENTAI_BASE: Mutex<Option<String>> = Mutex::new(None);

/// The browsers' own, as the sites see most.
const AGENT: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) \
                     Chrome/140.0 Safari/537.36";
/// The app's own, where a site asks apps to say who they are (nhentai):
/// its name and public page, nothing of whoever's using it.
const APP_AGENT: &str = concat!(
    "Ichioshi/",
    env!("CARGO_PKG_VERSION"),
    " (https://github.com/ozerune1/ichioshi)"
);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Site {
    WeebCentral,
    MangaPill,
    NHentai,
}

/// The sites for manga.
pub const SITES: [Site; 2] = [Site::WeebCentral, Site::MangaPill];
/// Those for 18+ manga.
pub const ADULT_SITES: [Site; 1] = [Site::NHentai];

impl Site {
    pub fn name(self) -> &'static str {
        match self {
            Site::WeebCentral => "Weeb Central",
            Site::MangaPill => "MangaPill",
            Site::NHentai => "nhentai",
        }
    }

    /// What its chapters' IDs start with.
    fn prefix(self) -> &'static str {
        match self {
            Site::WeebCentral => "wc:",
            Site::MangaPill => "mp:",
            Site::NHentai => "nh:",
        }
    }

    /// The site a chapter's from, if it's one of these.
    pub fn of(chapter_id: &str) -> Option<Site> {
        SITES
            .into_iter()
            .chain(ADULT_SITES)
            .find(|s| chapter_id.starts_with(s.prefix()))
    }

    /// What it's asked as.
    fn agent(self) -> &'static str {
        match self {
            Site::NHentai => APP_AGENT,
            _ => AGENT,
        }
    }

    fn base(self) -> String {
        let (stand_in, real) = match self {
            Site::WeebCentral => (&WEEB_CENTRAL_BASE, "https://weebcentral.com"),
            Site::MangaPill => (&MANGAPILL_BASE, "https://mangapill.com"),
            Site::NHentai => (&NHENTAI_BASE, "https://nhentai.net"),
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
            Site::NHentai => &NHENTAI_API,
        }
    }

    /// A chapter's page on the site, to say where a saved one came from.
    pub fn web(chapter_id: &str) -> Option<String> {
        let site = Site::of(chapter_id)?;
        let rest = &chapter_id[site.prefix().len()..];
        Some(match site {
            Site::WeebCentral => format!("{}/chapters/{rest}", site.base()),
            Site::MangaPill => format!("{}{rest}", site.base()),
            Site::NHentai => format!("{}/g/{rest}/", site.base()),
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
    let throttle = if site == Site::NHentai && path_and_query.starts_with("/api/v2/search") {
        &NHENTAI_SEARCH
    } else {
        site.throttle()
    };
    let url = format!("{}{path_and_query}", site.base());
    // Told to wait (too many asked): waited, as long as it says.
    let mut tries = 0;
    let resp = loop {
        throttle.wait().await;
        let resp = http
            .get(&url)
            .header(reqwest::header::USER_AGENT, site.agent())
            .header(reqwest::header::REFERER, site.referer())
            .timeout(Duration::from_secs(30))
            .send()
            .await
            .with_context(|| format!("couldn't reach {}", site.name()))?;
        if resp.status() != reqwest::StatusCode::TOO_MANY_REQUESTS || tries == 2 {
            break resp;
        }
        tries += 1;
        let wait = [
            "retry-after",
            "x-ratelimit-reset-after",
            "x-ratelimit-reset",
        ]
        .iter()
        .find_map(|h| resp.headers().get(*h)?.to_str().ok()?.parse::<f64>().ok())
        .map_or(20.0, |s| if s > 1e9 { 20.0 } else { s })
        .clamp(1.0, 90.0);
        throttle.hold(Duration::from_secs_f64(wait));
    };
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
            Site::NHentai => return Ok(None),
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
        Site::NHentai => Vec::new(),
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
        Site::NHentai => {
            let gallery: serde_json::Value =
                serde_json::from_str(&get(http, site, &format!("/api/v2/galleries/{rest}")).await?)
                    .context("nhentai's answer wasn't readable")?;
            let servers = nhentai_servers(http).await?;
            nhentai_pages(&gallery, &servers)
        }
    };
    if urls.is_empty() {
        bail!("{} shows no pages for it", site.name());
    }
    Ok((urls, site.referer()))
}

/// A picture of a page.
pub async fn picture(http: &reqwest::Client, url: &str, referer: &str) -> Result<Vec<u8>> {
    let agent = (SITES.into_iter().chain(ADULT_SITES))
        .find(|s| s.referer() == referer)
        .map_or(AGENT, |s| s.agent());
    let resp = http
        .get(url)
        .header(reqwest::header::USER_AGENT, agent)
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
        Some(Site::WeebCentral) | Some(Site::NHentai) => 1,
        Some(Site::MangaPill) => 0,
    }
}

/// nhentai's picture servers (asked once a run).
async fn nhentai_servers(http: &reqwest::Client) -> Result<Vec<String>> {
    Ok(nhentai_cdn(http).await?.0)
}

/// nhentai's servers: its pictures', and its covers' (asked once a run).
async fn nhentai_cdn(http: &reqwest::Client) -> Result<(Vec<String>, Vec<String>)> {
    type Servers = (String, Vec<String>, Vec<String>);
    // By nhentai's address, as asked of it.
    static SERVERS: Mutex<Option<Servers>> = Mutex::new(None);
    let base = Site::NHentai.base();
    if let Some((at, images, thumbs)) = SERVERS.lock().unwrap().clone()
        && at == base
    {
        return Ok((images, thumbs));
    }
    let cdn: serde_json::Value =
        serde_json::from_str(&get(http, Site::NHentai, "/api/v2/cdn").await?)
            .context("nhentai's answer wasn't readable")?;
    let list = |k: &str| -> Vec<String> {
        cdn[k]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|s| s.as_str().map(|s| s.trim_end_matches('/').to_owned()))
            .collect()
    };
    let (images, thumbs) = (list("image_servers"), list("thumb_servers"));
    if images.is_empty() {
        bail!("nhentai names no picture servers");
    }
    let thumbs = if thumbs.is_empty() {
        images.clone()
    } else {
        thumbs
    };
    *SERVERS.lock().unwrap() = Some((base, images.clone(), thumbs.clone()));
    Ok((images, thumbs))
}

/// nhentai galleries are kept among manga (the library, their pages) by an
/// ID of their own, past any AniList's: this, and the gallery's after it.
pub const NHENTAI_IDS: u64 = 1 << 40;

/// A gallery's page on nhentai.
pub fn nhentai_url(gallery: u64) -> String {
    format!("https://nhentai.net/g/{gallery}/")
}

/// The nhentai gallery an ID is, if it's one.
pub fn nhentai_gallery_of(id: u64) -> Option<u64> {
    (id >= NHENTAI_IDS).then(|| id - NHENTAI_IDS)
}

/// How nhentai's galleries are sorted to browse.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum NhSort {
    #[default]
    Today,
    Week,
    Month,
    AllTime,
    Newest,
}

impl NhSort {
    pub const ALL: [NhSort; 5] = [
        NhSort::Today,
        NhSort::Week,
        NhSort::Month,
        NhSort::AllTime,
        NhSort::Newest,
    ];

    pub fn name(self) -> &'static str {
        match self {
            NhSort::Today => "Popular today",
            NhSort::Week => "Popular this week",
            NhSort::Month => "Popular this month",
            NhSort::AllTime => "Popular of all time",
            NhSort::Newest => "Newest",
        }
    }

    fn api(self) -> &'static str {
        match self {
            NhSort::Today => "popular-today",
            NhSort::Week => "popular-week",
            NhSort::Month => "popular-month",
            NhSort::AllTime => "popular",
            NhSort::Newest => "date",
        }
    }
}

/// What a browse of nhentai asks: your words (its search's: tags,
/// "artist:name", "-word"), in a language (none: any).
pub fn nhentai_query(words: &str, language: Option<&str>) -> String {
    let mut q = words.trim().to_owned();
    if let Some(l) = language {
        q = format!("{q} language:{l}");
    }
    let q = q.trim().to_owned();
    // It wants something: every gallery has pages.
    if q.is_empty() { "pages:>0".into() } else { q }
}

/// A gallery of nhentai's lists, as the app shows manga (its cover from
/// the covers' servers).
fn nhentai_media(g: &serde_json::Value, thumbs: &[String]) -> Option<crate::browse::Media> {
    let id = g["id"].as_u64()?;
    let text = |k: &str| g[k].as_str().map(unescape).filter(|t| !t.is_empty());
    let cover = g["thumbnail"]
        .as_str()
        .or(g["cover"]["path"].as_str())
        .or(g["thumbnail"]["path"].as_str())
        .filter(|_| !thumbs.is_empty())
        .map(|p| {
            format!(
                "{}/{}",
                thumbs[(id as usize) % thumbs.len()],
                p.trim_start_matches('/')
            )
        });
    // Its title plainly (what's in brackets, artist and language, left
    // out; as nhentai shows it), and in full.
    let full = text("english_title").or(g["title"]["english"].as_str().map(unescape));
    let plain = g["title"]["pretty"]
        .as_str()
        .map(unescape)
        .or_else(|| {
            full.as_deref().map(|t| {
                BRACKETS
                    .replace_all(t, " ")
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
            })
        })
        .filter(|t| !t.is_empty());
    Some(crate::browse::Media {
        id: NHENTAI_IDS + id,
        english: plain.or(full.clone()),
        romaji: full,
        native: text("japanese_title").or(g["title"]["japanese"].as_str().map(unescape)),
        cover,
        kind: crate::media::MediaKind::Manga,
        format: Some("DOUJINSHI".into()),
        popularity: g["num_favorites"].as_u64().map(|n| n as u32),
        adult: true,
        ..Default::default()
    })
}

/// A page of nhentai's galleries for `query` (see [`nhentai_query`]),
/// sorted so; and whether there are more.
pub async fn nhentai_browse(
    http: &reqwest::Client,
    query: &str,
    sort: NhSort,
    page: u32,
) -> Result<(Vec<crate::browse::Media>, bool)> {
    let (_, thumbs) = nhentai_cdn(http).await?;
    let q: String = url::form_urlencoded::byte_serialize(query.as_bytes()).collect();
    let body: serde_json::Value = serde_json::from_str(
        &get(
            http,
            Site::NHentai,
            &format!("/api/v2/search?query={q}&sort={}&page={page}", sort.api()),
        )
        .await?,
    )
    .context("nhentai's answer wasn't readable")?;
    let items = body["result"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|g| nhentai_media(g, &thumbs))
        .collect();
    let more = body["num_pages"]
        .as_u64()
        .is_some_and(|n| n > u64::from(page));
    Ok((items, more))
}

/// A gallery, for its page: as the app shows manga, and what's said of it
/// (its tags, who made it, its parodies and characters, its pages).
pub async fn nhentai_details(
    http: &reqwest::Client,
    gallery: u64,
) -> Result<(crate::browse::Media, crate::library::Details)> {
    let (_, thumbs) = nhentai_cdn(http).await?;
    let g: serde_json::Value = serde_json::from_str(
        &get(http, Site::NHentai, &format!("/api/v2/galleries/{gallery}")).await?,
    )
    .context("nhentai's answer wasn't readable")?;
    let media = nhentai_media(&g, &thumbs).context("nhentai's gallery wasn't readable")?;
    let tags = |kind: &str| -> Vec<String> {
        g["tags"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|t| t["type"] == kind)
            .filter_map(|t| t["name"].as_str().map(str::to_owned))
            .collect()
    };
    let mut about = Vec::new();
    for (label, kind) in [
        ("Parodies", "parody"),
        ("Characters", "character"),
        ("Language", "language"),
    ] {
        let found = tags(kind);
        if !found.is_empty() {
            about.push(format!("{label}: {}", found.join(", ")));
        }
    }
    let pages = g["num_pages"].as_u64().unwrap_or(0);
    let when = g["upload_date"]
        .as_i64()
        .and_then(|t| chrono::DateTime::from_timestamp(t, 0));
    about.push(match when {
        Some(t) => format!("{pages} pages · up since {}", t.format("%Y-%m-%d")),
        None => format!("{pages} pages"),
    });
    let mut staff: Vec<(String, String)> = tags("artist")
        .into_iter()
        .map(|a| (a, "Artist".to_owned()))
        .collect();
    staff.extend(tags("group").into_iter().map(|c| (c, "Circle".to_owned())));
    let pretty = g["title"]["pretty"].as_str().map(unescape);
    let details = crate::library::Details {
        native: media.native.clone(),
        synonyms: pretty.into_iter().filter(|p| !p.is_empty()).collect(),
        description: Some(about.join("\n")),
        genres: tags("category").into_iter().chain(tags("tag")).collect(),
        format: media.format.clone(),
        year: when.map(|t| chrono::Datelike::year(&t)),
        cover: media.cover.clone(),
        staff,
        recommended: true,
        fetched: chrono::Utc::now().timestamp(),
        ..Default::default()
    };
    Ok((media, details))
}

/// A gallery's pictures, spread over the servers.
fn nhentai_pages(gallery: &serde_json::Value, servers: &[String]) -> Vec<String> {
    gallery["pages"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| p["path"].as_str())
        .enumerate()
        .map(|(i, path)| {
            format!(
                "{}/{}",
                servers[i % servers.len()],
                path.trim_start_matches('/')
            )
        })
        .collect()
}

static BRACKETS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\[[^\]]*\]|\([^)]*\)|\{[^}]*\}|【[^】]*】").unwrap());

/// Whether a gallery's title is the manga's (its name alone, or with a
/// chapter after it), not another work with a word or two of it: what's in
/// brackets (artist, magazine, language, group) left out, each title of
/// several ("A | B") on its own.
fn same_work(title: &str, names: &[String]) -> bool {
    static CHAPTERISH: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(?:ch(?:apter|ap)?|ep(?:isode)?|part|vol(?:ume)?|第)?\s*\d").unwrap()
    });
    let core = BRACKETS.replace_all(title, " ");
    let names: Vec<String> = names
        .iter()
        .map(|n| plainly(n))
        .filter(|n| n.chars().count() >= 3)
        .collect();
    core.split('|').any(|part| {
        let p = plainly(part);
        names.iter().any(|n| {
            p == *n
                || p.strip_prefix(&format!("{n} "))
                    .is_some_and(|rest| CHAPTERISH.is_match(rest))
        })
    })
}

/// Whether a gallery's a story from the manga (a book of stories): its
/// name in brackets after the story's title, "(Name)" (parodies, which
/// name the work they're of so too, are left out by the search).
fn story_of(title: &str, names: &[String]) -> bool {
    static PARENS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\(([^)]*)\)").unwrap());
    let names: Vec<String> = names
        .iter()
        .map(|n| plainly(n))
        .filter(|n| n.chars().count() >= 3)
        .collect();
    PARENS
        .captures_iter(title)
        .any(|c| names.contains(&plainly(&c[1])))
}

/// The chapters a gallery's title says it holds ("Ch. 3", "Ch. 1-3",
/// "#2", "第4話", or a number after the name): first and last.
fn gallery_chapters(title: &str, names: &[String]) -> Option<(f64, f64)> {
    static MARKED: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?i)(?:\bch(?:apter|ap)?\.?|\bep(?:isode)?\.?|\bpart|#|第)\s*(\d+(?:\.\d+)?)(?:\s*(?:-|~|–|to)\s*(?:ch(?:apter)?\.?\s*)?(\d+(?:\.\d+)?))?",
        )
        .unwrap()
    });
    static BARE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^(\d+(?:\.\d+)?)(?:\s+(\d+(?:\.\d+)?))?\b").unwrap());
    let core = BRACKETS.replace_all(title, " ");
    let pair = |a: &str, b: Option<&str>| {
        let a = a.parse::<f64>().ok()?;
        let b = b.and_then(|b| b.parse::<f64>().ok()).unwrap_or(a);
        Some((a, b.max(a)))
    };
    if let Some(c) = MARKED.captures(&core) {
        return pair(&c[1], c.get(2).map(|m| m.as_str()));
    }
    // A number right after the name ("Name 3").
    core.split('|').find_map(|part| {
        let p = plainly(part);
        names.iter().map(|n| plainly(n)).find_map(|n| {
            let rest = p.strip_prefix(&format!("{n} "))?;
            let c = BARE.captures(rest)?;
            pair(&c[1], c.get(2).map(|m| m.as_str()))
        })
    })
}

/// nhentai's language for yours (its tags: english, japanese, chinese).
pub fn nhentai_language(subtitles: Option<&str>) -> &'static str {
    match subtitles {
        Some("jpn") => "japanese",
        Some("chi" | "zho") => "chinese",
        _ => "english",
    }
}

/// An 18+ manga's galleries on nhentai, in your language (not parodies of
/// it), as chapters: "Ch. 3" is chapter 3, "Ch. 1-3" chapters 1 to 3 in
/// one, one with no chapter the whole book (all `chapters` of it, when
/// anyone says). Those holding most come first, then the most liked. With
/// none titled as the manga, its stories ("Story (Name)") in turn, as they
/// went up.
pub async fn nhentai_galleries(
    http: &reqwest::Client,
    names: &[String],
    language: &str,
    chapters: Option<u32>,
) -> Result<Vec<Chapter>> {
    let latin = |n: &&String| {
        n.chars()
            .filter(|c| c.is_alphabetic())
            .all(|c| c.is_ascii() || ('\u{c0}'..='\u{24f}').contains(&c))
    };
    let mut found: Vec<(Chapter, u64, f64)> = Vec::new();
    // Stories: gallery ID, title, chapters its title says, pages.
    type Story = (u64, String, Option<(f64, f64)>, u32);
    let mut stories: Vec<Story> = Vec::new();
    let mut asked = Vec::new();
    for name in names
        .iter()
        .filter(latin)
        .filter(|n| plainly(n).chars().count() >= 3)
    {
        let q = plainly(name);
        // Searches are few a minute: another name only if the first
        // found nothing.
        if asked.contains(&q) || asked.len() == 2 || !found.is_empty() || !stories.is_empty() {
            continue;
        }
        asked.push(q.clone());
        let query = format!("\"{q}\" language:{language} -parody:\"{q}\"");
        let query: String = url::form_urlencoded::byte_serialize(query.as_bytes()).collect();
        for page in 1..=2 {
            let body: serde_json::Value = serde_json::from_str(
                &get(
                    http,
                    Site::NHentai,
                    &format!("/api/v2/search?query={query}&page={page}"),
                )
                .await?,
            )
            .context("nhentai's answer wasn't readable")?;
            let items = body["result"].as_array().cloned().unwrap_or_default();
            for g in &items {
                let titles: Vec<String> = ["english_title", "japanese_title"]
                    .iter()
                    .filter_map(|k| g[*k].as_str().map(unescape))
                    .filter(|t| !t.is_empty())
                    .collect();
                let Some(id) = g["id"].as_u64() else { continue };
                let Some(title) = titles.iter().find(|t| same_work(t, names)) else {
                    if let Some(t) = titles.iter().find(|t| story_of(t, names))
                        && !stories.iter().any(|s| s.0 == id)
                    {
                        let own = BRACKETS
                            .replace_all(t, " ")
                            .split_whitespace()
                            .collect::<Vec<_>>()
                            .join(" ");
                        stories.push((
                            id,
                            own,
                            gallery_chapters(t, &[]),
                            g["num_pages"].as_u64().unwrap_or(0) as u32,
                        ));
                    }
                    continue;
                };
                let chapter_id = format!("{}{id}", Site::NHentai.prefix());
                if found.iter().any(|(c, _, _)| c.id == chapter_id) {
                    continue;
                }
                let tidy = |n: f64| {
                    if n.fract() == 0.0 {
                        format!("{n:.0}")
                    } else {
                        format!("{n}")
                    }
                };
                let (number, to, whole) = match gallery_chapters(title, names) {
                    Some((a, b)) if b > a => (tidy(a), Some(tidy(b)), false),
                    Some((a, _)) => (tidy(a), None, false),
                    None => (
                        "1".to_owned(),
                        chapters.filter(|n| *n > 1).map(|n| n.to_string()),
                        true,
                    ),
                };
                let first = number.parse::<f64>().unwrap_or(0.0);
                let reach = to
                    .as_deref()
                    .and_then(|t| t.parse::<f64>().ok())
                    .map_or(0.0, |t| t - first);
                found.push((
                    Chapter {
                        id: chapter_id,
                        number: Some(number),
                        to,
                        title: Some(title.clone()),
                        lang: language.to_owned(),
                        pages: g["num_pages"].as_u64().unwrap_or(0) as u32,
                        group: Some(
                            if whole {
                                "nhentai · whole book"
                            } else {
                                "nhentai"
                            }
                            .into(),
                        ),
                        ..Default::default()
                    },
                    g["num_favorites"].as_u64().unwrap_or(0),
                    reach,
                ));
            }
            if body["num_pages"].as_u64().is_none_or(|n| n <= page) {
                break;
            }
        }
    }
    found.sort_by(|a, b| b.2.total_cmp(&a.2).then(b.1.cmp(&a.1)));
    if found.is_empty() {
        // Its stories, as they went up (numbered so, unless each says).
        stories.sort_by_key(|s| s.0);
        let marked = stories.iter().all(|s| s.2.is_some());
        return Ok(stories
            .into_iter()
            .enumerate()
            .map(|(i, (id, title, chapters, pages))| {
                let n = match chapters {
                    Some((a, _)) if marked => a,
                    _ => (i + 1) as f64,
                };
                Chapter {
                    id: format!("{}{id}", Site::NHentai.prefix()),
                    number: Some(if n.fract() == 0.0 {
                        format!("{n:.0}")
                    } else {
                        format!("{n}")
                    }),
                    title: Some(title),
                    lang: language.to_owned(),
                    pages,
                    group: Some("nhentai · story".into()),
                    ..Default::default()
                }
            })
            .collect());
    }
    Ok(found.into_iter().map(|(c, _, _)| c).collect())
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

    /// nhentai's galleries: only the manga's own (its name alone, or with a
    /// chapter after it), and the chapters each holds.
    #[test]
    fn reads_nhentai_titles() {
        let names = vec!["Plum Lantern".to_owned(), "Sumomo Chouchin".to_owned()];
        let yes = [
            "[Some Artist] Plum Lantern Ch. 1-3 [English] [Some Group]",
            "(C99) [Circle (Artist)] Plum Lantern #4 [English]",
            "[Some Artist] Sumomo Chouchin | Plum Lantern [English] [Digital]",
            "[Some Artist] Plum Lantern 5 [English]",
        ];
        for t in yes {
            assert!(same_work(t, &names), "{t}");
        }
        let no = [
            "[Some Artist] Plum Lanterns of Autumn [English]",
            "[Some Artist] Plum Lantern Afterstory [English]",
            "[Some Artist] Lantern [English]",
        ];
        for t in no {
            assert!(!same_work(t, &names), "{t}");
        }
        // A story from it (its name in brackets after the story's).
        assert!(story_of(
            "[Some Artist] A Quiet Night (Plum Lantern) [English]",
            &names
        ));
        assert!(
            !story_of("[Plum Lantern] A Quiet Night [English]", &names),
            "a circle's name"
        );
        assert_eq!(gallery_chapters(yes[0], &names), Some((1.0, 3.0)));
        assert_eq!(gallery_chapters(yes[1], &names), Some((4.0, 4.0)));
        assert_eq!(gallery_chapters(yes[2], &names), None, "the whole book");
        assert_eq!(gallery_chapters(yes[3], &names), Some((5.0, 5.0)));
        assert_eq!(
            gallery_chapters("[A] Plum Lantern 第2話 [Chinese]", &names),
            Some((2.0, 2.0))
        );
        assert_eq!(nhentai_language(Some("jpn")), "japanese");
        assert_eq!(nhentai_language(Some("fre")), "english");
        let pages = nhentai_pages(
            &serde_json::json!({"pages": [{"path": "galleries/9/1.webp"}, {"path": "/galleries/9/2.webp"}]}),
            &["https://p1.example".into(), "https://p2.example".into()],
        );
        assert_eq!(
            pages,
            [
                "https://p1.example/galleries/9/1.webp",
                "https://p2.example/galleries/9/2.webp"
            ]
        );
        assert!(APP_AGENT.starts_with("Ichioshi/"));
    }

    /// The real nhentai: an 18+ manga's galleries (`NHENTAI_QUERY`), as
    /// chapters, and one's page count (labels and counts only; no titles,
    /// no pictures).
    #[test]
    #[ignore = "network"]
    fn live_nhentai() {
        let Ok(query) = std::env::var("NHENTAI_QUERY") else {
            return;
        };
        let chapters = std::env::var("NHENTAI_CHAPTERS")
            .ok()
            .and_then(|c| c.parse().ok());
        let rt = tokio::runtime::Runtime::new().unwrap();
        let http = reqwest::Client::new();
        let list = rt
            .block_on(nhentai_galleries(&http, &[query], "english", chapters))
            .unwrap();
        let labels: Vec<String> = list.iter().map(Chapter::label).collect();
        println!("galleries: {} {labels:?}", list.len());
        if let Some(c) = list.first() {
            let (urls, _) = rt.block_on(pages(&http, &c.id)).unwrap();
            println!("first: {} pages", urls.len());
        }
    }

    /// The real nhentai's catalogue: a page of what's popular today in
    /// English, and whether a cover answers (counts and statuses only: no
    /// titles, no pictures fetched).
    #[test]
    #[ignore = "network"]
    fn live_nhentai_browse() {
        if std::env::var_os("ONLINE_QUERY").is_none() {
            return;
        }
        let rt = tokio::runtime::Runtime::new().unwrap();
        let http = reqwest::Client::new();
        let (items, more) = rt
            .block_on(nhentai_browse(
                &http,
                &nhentai_query("", Some("english")),
                NhSort::Today,
                1,
            ))
            .unwrap();
        println!("browse: {} galleries, more: {more}", items.len());
        let with_cover = items.iter().filter(|m| m.cover.is_some()).count();
        println!("with covers: {with_cover}");
        if let Some(url) = items.iter().find_map(|m| m.cover.clone()) {
            let resp = rt
                .block_on(
                    http.head(&url)
                        .header(reqwest::header::USER_AGENT, APP_AGENT)
                        .send(),
                )
                .unwrap();
            let kind = resp
                .headers()
                .get(reqwest::header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("")
                .to_owned();
            println!("cover: {} {kind}", resp.status());
        }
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
