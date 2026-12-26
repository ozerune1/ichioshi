//! Manga sites besides MangaDex to read and save chapters from directly:
//! the publishers' own, their free chapters (MANGA Plus: Shueisha's, the
//! first and latest of each series; WEBTOON's Originals; VIZ: Shonen
//! Jump's and VIZ Manga's first and latest; Kodansha's, and Omoi's, a
//! store of several publishers'; Manga UP!, Square Enix's: what each has
//! free now; Manta's and Tappytoon's first episodes of their webtoons,
//! Tappytoon's asked as a guest); for those who read Japanese, the
//! Japanese publishers' (the GigaViewer sites: Shonen Jump+ and others;
//! KadoComi; Manga UP! Japan; Zebrack: what each has free now); Weeb
//! Central (its official
//! translations, as lossless pictures), MangaPill and Mangadot (its API:
//! series known by their AniList IDs, chapters publishers put up among
//! them); and for 18+ manga, nhentai (its API, as its docs ask: the app
//! named). Each is found by the manga's names, its chapter list read, and
//! a chapter's pages listed; asked politely (spaced, the sites at once).
//! A site that asks for a browser check is left alone. A page a site's own
//! reader undoes (XOR'd, its tiles shuffled) is undone here as it does,
//! before it's shown or saved; what's only its members' isn't listed.

mod azuki;
mod gigaviewer;
mod japanese;
mod kadocomi;
mod mangaplus;
mod mangaup;
mod mangaup_japan;
mod manta;
mod proto;
mod tappytoon;
mod viz;
mod webtoon;
mod zebrack;

use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use regex::Regex;

use crate::mangadex::Chapter;
use crate::net::Throttle;

static WEEB_CENTRAL_PAGES: Throttle = Throttle::new(Duration::from_millis(400));
static MANGAPILL_PAGES: Throttle = Throttle::new(Duration::from_millis(400));
static MANGADOT_API: Throttle = Throttle::new(Duration::from_millis(400));
static MANGAPLUS_API: Throttle = Throttle::new(Duration::from_millis(1000));
static WEBTOON_PAGES: Throttle = Throttle::new(Duration::from_millis(1000));
static VIZ_PAGES: Throttle = Throttle::new(Duration::from_millis(500));
static KODANSHA_API: Throttle = Throttle::new(Duration::from_millis(500));
static OMOI_API: Throttle = Throttle::new(Duration::from_millis(500));
static MANGAUP_API: Throttle = Throttle::new(Duration::from_millis(700));
static KADOCOMI_API: Throttle = Throttle::new(Duration::from_millis(500));
static MANGAUP_JAPAN_PAGES: Throttle = Throttle::new(Duration::from_millis(700));
static ZEBRACK_API: Throttle = Throttle::new(Duration::from_millis(700));
static TAPPYTOON_API: Throttle = Throttle::new(Duration::from_millis(500));
static MANTA_API: Throttle = Throttle::new(Duration::from_millis(500));
// nhentai's limits for apps without an account: 20 galleries and 10
// searches a minute.
static NHENTAI_API: Throttle = Throttle::new(Duration::from_millis(3200));
static NHENTAI_SEARCH: Throttle = Throttle::new(Duration::from_millis(6500));

/// Stand-ins for the sites, for tests.
pub static WEEB_CENTRAL_BASE: Mutex<Option<String>> = Mutex::new(None);
pub static MANGAPILL_BASE: Mutex<Option<String>> = Mutex::new(None);
pub static MANGADOT_BASE: Mutex<Option<String>> = Mutex::new(None);
pub static MANGAPLUS_BASE: Mutex<Option<String>> = Mutex::new(None);
pub static WEBTOON_BASE: Mutex<Option<String>> = Mutex::new(None);
pub static VIZ_BASE: Mutex<Option<String>> = Mutex::new(None);
pub static KODANSHA_BASE: Mutex<Option<String>> = Mutex::new(None);
pub static OMOI_BASE: Mutex<Option<String>> = Mutex::new(None);
pub static MANGAUP_BASE: Mutex<Option<String>> = Mutex::new(None);
/// (Each GigaViewer site's is this and its prefix: "…/gv-sjp".)
pub static GIGAVIEWER_BASE: Mutex<Option<String>> = Mutex::new(None);
pub static KADOCOMI_BASE: Mutex<Option<String>> = Mutex::new(None);
pub static MANGAUP_JAPAN_BASE: Mutex<Option<String>> = Mutex::new(None);
pub static ZEBRACK_BASE: Mutex<Option<String>> = Mutex::new(None);
pub static TAPPYTOON_BASE: Mutex<Option<String>> = Mutex::new(None);
pub static MANTA_BASE: Mutex<Option<String>> = Mutex::new(None);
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
    MangaPlus,
    Webtoon,
    Viz,
    Kodansha,
    Omoi,
    Tappytoon,
    Manta,
    MangaUp,
    /// A GigaViewer site (which: its place in `gigaviewer::GIGAS`).
    Giga(u8),
    KadoComi,
    MangaUpJapan,
    Zebrack,
    WeebCentral,
    MangaPill,
    Mangadot,
    NHentai,
}

/// The sites for manga (where two have a chapter as good, the first's: a
/// publisher's own before another's copy).
pub const SITES: [Site; 11] = [
    Site::MangaPlus,
    Site::Webtoon,
    Site::Viz,
    Site::Kodansha,
    Site::Omoi,
    Site::Tappytoon,
    Site::Manta,
    Site::MangaUp,
    Site::WeebCentral,
    Site::MangaPill,
    Site::Mangadot,
];
/// The Japanese publishers' (in Japanese: asked for those who read it).
pub const JAPANESE_SITES: [Site; gigaviewer::COUNT + 3] = {
    let mut s = [Site::KadoComi; gigaviewer::COUNT + 3];
    let mut i = 0;
    while i < gigaviewer::COUNT {
        s[i] = gigaviewer::SITES[i];
        i += 1;
    }
    s[gigaviewer::COUNT + 1] = Site::MangaUpJapan;
    s[gigaviewer::COUNT + 2] = Site::Zebrack;
    s
};
/// Those for 18+ manga.
pub const ADULT_SITES: [Site; 1] = [Site::NHentai];

/// The sites a manga's chapters are looked for on: the Japanese
/// publishers' too when you read Japanese.
pub fn sites(japanese: bool) -> Vec<Site> {
    let mut sites = SITES.to_vec();
    if japanese {
        sites.extend(JAPANESE_SITES);
    }
    sites
}

/// Every site, 18+ ones too.
pub fn all_sites() -> impl Iterator<Item = Site> {
    SITES.into_iter().chain(JAPANESE_SITES).chain(ADULT_SITES)
}

impl Site {
    pub fn name(self) -> &'static str {
        match self {
            Site::MangaPlus => "MANGA Plus",
            Site::Webtoon => "WEBTOON",
            Site::Viz => "VIZ",
            Site::Kodansha => "Kodansha",
            Site::Omoi => "Omoi",
            Site::Tappytoon => "Tappytoon",
            Site::Manta => "Manta",
            Site::MangaUp => "Manga UP!",
            Site::Giga(i) => gigaviewer::GIGAS[usize::from(i)].name,
            Site::KadoComi => "KadoComi",
            Site::MangaUpJapan => "Manga UP! (Japan)",
            Site::Zebrack => "Zebrack",
            Site::WeebCentral => "Weeb Central",
            Site::MangaPill => "MangaPill",
            Site::Mangadot => "Mangadot",
            Site::NHentai => "nhentai",
        }
    }

    /// What its chapters' IDs start with.
    fn prefix(self) -> &'static str {
        match self {
            Site::MangaPlus => "mplus:",
            Site::Webtoon => "wt:",
            Site::Viz => "viz:",
            Site::Kodansha => "kds:",
            Site::Omoi => "omoi:",
            Site::Tappytoon => "tt:",
            Site::Manta => "manta:",
            Site::MangaUp => "mup:",
            Site::Giga(i) => gigaviewer::GIGAS[usize::from(i)].prefix,
            Site::KadoComi => "kado:",
            Site::MangaUpJapan => "mupj:",
            Site::Zebrack => "zb:",
            Site::WeebCentral => "wc:",
            Site::MangaPill => "mp:",
            Site::Mangadot => "dot:",
            Site::NHentai => "nh:",
        }
    }

    /// The site a chapter's from, if it's one of these.
    pub fn of(chapter_id: &str) -> Option<Site> {
        all_sites().find(|s| chapter_id.starts_with(s.prefix()))
    }

    /// Whether it's in Japanese (a Japanese publisher's).
    pub fn japanese(self) -> bool {
        JAPANESE_SITES.contains(&self)
    }

    /// What it's asked as.
    fn agent(self) -> &'static str {
        match self {
            Site::NHentai => APP_AGENT,
            _ => AGENT,
        }
    }

    fn base(self) -> String {
        if let Site::Giga(i) = self {
            let giga = &gigaviewer::GIGAS[usize::from(i)];
            #[cfg(test)]
            {
                if let Some(b) = GIGAVIEWER_BASE.lock().unwrap().clone() {
                    return format!("{b}/{}", giga.prefix.trim_end_matches(':'));
                }
                if std::env::var_os("ONLINE_QUERY").is_none() {
                    return "http://127.0.0.1:9".to_owned();
                }
            }
            let _ = &GIGAVIEWER_BASE;
            return format!("https://{}", giga.host);
        }
        let (stand_in, real) = match self {
            Site::MangaPlus => (&MANGAPLUS_BASE, mangaplus::API),
            Site::Webtoon => (&WEBTOON_BASE, webtoon::WEB),
            Site::Viz => (&VIZ_BASE, viz::WEB),
            Site::Kodansha => (&KODANSHA_BASE, azuki::API),
            Site::Omoi => (&OMOI_BASE, azuki::API),
            Site::Tappytoon => (&TAPPYTOON_BASE, tappytoon::API),
            Site::Manta => (&MANTA_BASE, manta::WEB),
            Site::MangaUp => (&MANGAUP_BASE, mangaup::API),
            Site::WeebCentral => (&WEEB_CENTRAL_BASE, "https://weebcentral.com"),
            Site::MangaPill => (&MANGAPILL_BASE, "https://mangapill.com"),
            Site::Mangadot => (&MANGADOT_BASE, "https://mangadot.net"),
            Site::NHentai => (&NHENTAI_BASE, "https://nhentai.net"),
            Site::KadoComi => (&KADOCOMI_BASE, kadocomi::WEB),
            Site::MangaUpJapan => (&MANGAUP_JAPAN_BASE, mangaup_japan::WEB),
            Site::Zebrack => (&ZEBRACK_BASE, zebrack::API),
            Site::Giga(_) => unreachable!("asked above"),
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

    /// Its own pages, as a browser's at (MANGA Plus's API is elsewhere).
    fn home(self) -> String {
        let base = self.base();
        match self {
            Site::MangaPlus if base == mangaplus::API => mangaplus::WEB.to_owned(),
            Site::Kodansha if base == azuki::API => azuki::KODANSHA_WEB.to_owned(),
            Site::Omoi if base == azuki::API => azuki::OMOI_WEB.to_owned(),
            Site::Zebrack if base == zebrack::API => zebrack::WEB.to_owned(),
            Site::MangaUp if base == mangaup::API => mangaup::WEB.to_owned(),
            Site::Tappytoon if base == tappytoon::API => tappytoon::WEB.to_owned(),
            _ => base,
        }
    }

    /// What its pictures want to be asked from.
    pub fn referer(self) -> String {
        format!("{}/", self.home())
    }

    /// What it's asked with besides (MANGA Plus: its reader's session;
    /// VIZ, a picture's address: as its reader asks; Kodansha's and Omoi's
    /// service: which of them asks; Manta's API: as its site asks it).
    fn headers(self, path: &str) -> &'static [(&'static str, &'static str)] {
        static MANGAPLUS: LazyLock<[(&str, &str); 2]> = LazyLock::new(mangaplus::headers);
        static KODANSHA: LazyLock<[(&str, &str); 1]> = LazyLock::new(|| {
            [(
                "azuki-organization-key",
                azuki::organization(Site::Kodansha),
            )]
        });
        static OMOI: LazyLock<[(&str, &str); 1]> =
            LazyLock::new(|| [("azuki-organization-key", azuki::organization(Site::Omoi))]);
        match self {
            Site::MangaPlus => &*MANGAPLUS,
            Site::Kodansha => &*KODANSHA,
            Site::Omoi if !path.contains("/discover?") => &*OMOI,
            Site::MangaUpJapan if mangaup_japan::for_scripts(path) => &[("rsc", "1")],
            Site::Manta => &[("Origin", manta::WEB), ("Accept-Language", "en")],
            Site::Viz if path.contains("/manga/get_manga_url") => &[
                ("X-Client-Login", "false"),
                ("X-Requested-With", "XMLHttpRequest"),
            ],
            _ => &[],
        }
    }

    fn throttle(self) -> &'static Throttle {
        match self {
            Site::MangaPlus => &MANGAPLUS_API,
            Site::Webtoon => &WEBTOON_PAGES,
            Site::Viz => &VIZ_PAGES,
            Site::Kodansha => &KODANSHA_API,
            Site::Omoi => &OMOI_API,
            Site::Tappytoon => &TAPPYTOON_API,
            Site::Manta => &MANTA_API,
            Site::MangaUp => &MANGAUP_API,
            Site::Giga(i) => &gigaviewer::THROTTLES[usize::from(i)],
            Site::KadoComi => &KADOCOMI_API,
            Site::MangaUpJapan => &MANGAUP_JAPAN_PAGES,
            Site::Zebrack => &ZEBRACK_API,
            Site::WeebCentral => &WEEB_CENTRAL_PAGES,
            Site::MangaPill => &MANGAPILL_PAGES,
            Site::Mangadot => &MANGADOT_API,
            Site::NHentai => &NHENTAI_API,
        }
    }

    /// A chapter's page on the site, to say where a saved one came from.
    pub fn web(chapter_id: &str) -> Option<String> {
        let site = Site::of(chapter_id)?;
        let rest = &chapter_id[site.prefix().len()..];
        Some(match site {
            Site::MangaPlus => format!("{}/viewer/{rest}", site.home()),
            Site::Webtoon | Site::Viz => format!("{}{rest}", site.base()),
            Site::Kodansha | Site::Omoi => {
                let uuid = azuki::chapter_uuid(rest);
                format!("{}{}", site.home(), &rest[uuid.len()..])
            }
            Site::Tappytoon => format!("{}/en/chapters/{rest}", site.home()),
            Site::Manta => format!("{}/episodes/{rest}", site.base()),
            Site::Giga(_) => format!("{}{}", site.base(), gigaviewer::episode_path(rest)),
            Site::KadoComi => {
                format!(
                    "{}{}",
                    site.base(),
                    &rest[kadocomi::episode_id(rest).len()..]
                )
            }
            Site::MangaUpJapan => format!("{}{}", site.base(), mangaup_japan::chapter_path(rest)?),
            Site::Zebrack => format!("{}{}", site.home(), zebrack::chapter_page(rest)?),
            Site::MangaUp => {
                let (title, chapter) = mangaup::ids(rest)?;
                format!("{}/manga/{title}/{chapter}", site.home())
            }
            Site::WeebCentral => format!("{}/chapters/{rest}", site.base()),
            Site::MangaPill => format!("{}{rest}", site.base()),
            Site::Mangadot => {
                let (source, id) = mangadot_source(rest)?;
                format!("{}/chapter/{id}?source={source}", site.base())
            }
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

/// A Mangadot chapter's ID: "u12" (uploaded), "c12" (its own); its kind
/// as the site names it, and number.
fn mangadot_source(rest: &str) -> Option<(&'static str, &str)> {
    let (kind, id) = rest.split_at_checked(1)?;
    let source = match kind {
        "u" => "user",
        "c" => "scraper",
        _ => return None,
    };
    id.parse::<u64>().ok().map(|_| (source, id))
}

/// Mangadot's search results: each manga's ID and titles.
fn mangadot_search(body: &str) -> Vec<Series> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(body) else {
        return Vec::new();
    };
    (v["manga_list"].as_array().into_iter().flatten())
        .filter_map(|m| {
            Some(Series {
                site: Site::Mangadot,
                path: m["id"].as_u64()?.to_string(),
                titles: ["title", "title_romanized"]
                    .iter()
                    .filter_map(|k| m[*k].as_str())
                    .map(|t| t.trim().to_owned())
                    .filter(|t| !t.is_empty())
                    .collect(),
                official: false,
            })
        })
        .collect()
}

/// A number as its chapters are called ("12", "12.5").
fn number_text(v: &serde_json::Value) -> Option<String> {
    let n = match v {
        serde_json::Value::Number(n) => n.as_f64()?,
        serde_json::Value::String(s) => s.trim().parse().ok()?,
        _ => return None,
    };
    Some(if n.fract() == 0.0 {
        format!("{n:.0}")
    } else {
        format!("{n}")
    })
}

/// Mangadot's chapters of a manga, in English: uploads (a publisher's,
/// as it flags them, said official) and its own.
fn mangadot_chapters(body: &str) -> Vec<Chapter> {
    static PLAIN: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)^\s*chapter\s*\d+(\.\d+)?\s*$").unwrap());
    let Ok(serde_json::Value::Array(rows)) = serde_json::from_str::<serde_json::Value>(body) else {
        return Vec::new();
    };
    rows.iter()
        .filter(|r| r["language"].as_str() == Some("en"))
        .filter_map(|r| {
            let kind = match r["source"].as_str()? {
                "user" => "u",
                "scraper" => "c",
                _ => return None,
            };
            let group = r["group_name"]
                .as_str()
                .map(str::trim)
                .filter(|g| !g.is_empty());
            let official = group.is_some() && r["group_is_scanlator"].as_bool() == Some(false);
            Some(Chapter {
                id: format!("{}{kind}{}", Site::Mangadot.prefix(), r["id"].as_u64()?),
                number: Some(number_text(&r["chapter_number"])?),
                volume: number_text(&r["volume_number"]),
                title: (r["chapter_title"].as_str())
                    .map(str::trim)
                    .filter(|t| !t.is_empty() && !PLAIN.is_match(t))
                    .map(str::to_owned),
                lang: "en".into(),
                pages: r["page_count"].as_u64().unwrap_or(0) as u32,
                published: r["date_added"].as_str().map(str::to_owned),
                group: Some(match group {
                    Some(g) if official => format!("{g} · official"),
                    Some(g) => format!("{g} · Mangadot"),
                    None => "Mangadot".to_owned(),
                }),
                ..Default::default()
            })
        })
        .collect()
}

/// A Mangadot chapter's pictures (addresses from its root, mostly).
fn mangadot_pages(body: &str, base: &str) -> Vec<String> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(body) else {
        return Vec::new();
    };
    (v["images"].as_array().into_iter().flatten())
        .filter_map(|i| i["url"].as_str())
        .map(|u| {
            if u.starts_with("http") {
                u.to_owned()
            } else {
                format!("{base}/{}", u.trim_start_matches('/'))
            }
        })
        .collect()
}

/// The manga on Mangadot: among what its names find, the one AniList's ID
/// is on (its page says); one without an ID, by its name.
async fn mangadot_find(
    http: &reqwest::Client,
    anilist: Option<u64>,
    wanted: &[String],
    queries: &[String],
) -> Result<Option<Series>> {
    let site = Site::Mangadot;
    let mut looked = Vec::new();
    for q in queries {
        let query: String = url::form_urlencoded::byte_serialize(q.as_bytes()).collect();
        let found =
            mangadot_search(&get(http, site, &format!("/api/search?search={query}")).await?);
        let named = |s: &Series| s.titles.iter().any(|t| wanted.contains(&plainly(t)));
        // Those of its name first, then the best found (its other names).
        let mut order: Vec<&Series> = found.iter().filter(|s| named(s)).collect();
        order.extend(found.iter().filter(|s| !named(s)).take(2));
        for s in order.into_iter().take(3) {
            if looked.contains(&s.path) {
                continue;
            }
            looked.push(s.path.clone());
            let page: serde_json::Value =
                serde_json::from_str(&get(http, site, &format!("/api/manga/{}", s.path)).await?)
                    .context("Mangadot sent an unexpected response")?;
            let on = page["manga"]["anilist_id"].as_u64();
            let fits = match (anilist, on) {
                (Some(a), Some(o)) => a == o,
                _ => named(s),
            };
            if fits {
                return Ok(Some(s.clone()));
            }
        }
    }
    Ok(None)
}

/// A page of a site, as a browser asks for it; one asking for a browser
/// check is said, not gone around.
async fn get(http: &reqwest::Client, site: Site, path_and_query: &str) -> Result<String> {
    let body = get_bytes(http, site, path_and_query).await?;
    String::from_utf8(body).with_context(|| format!("{} sent an unexpected response", site.name()))
}

/// What a site answers, as it is (MANGA Plus's isn't text), asked as
/// `get` does.
async fn get_bytes(http: &reqwest::Client, site: Site, path_and_query: &str) -> Result<Vec<u8>> {
    ask(http, site, path_and_query, None).await
}

/// What a site answers to what's sent it (its type, and it), asked as
/// `get` does (a GraphQL search).
async fn post(
    http: &reqwest::Client,
    site: Site,
    path_and_query: &str,
    kind: &'static str,
    body: Vec<u8>,
) -> Result<String> {
    let body = ask(http, site, path_and_query, Some((kind, body))).await?;
    String::from_utf8(body).with_context(|| format!("{} sent an unexpected response", site.name()))
}

/// A site asked, as a browser asks it: with what's sent (a POST), or not.
async fn ask(
    http: &reqwest::Client,
    site: Site,
    path_and_query: &str,
    sent: Option<(&'static str, Vec<u8>)>,
) -> Result<Vec<u8>> {
    let throttle = if site == Site::NHentai && path_and_query.starts_with("/api/v2/search") {
        &NHENTAI_SEARCH
    } else {
        site.throttle()
    };
    // (A whole address: elsewhere on the site, WEBTOON's phone site.)
    let url = if path_and_query.starts_with("http") {
        path_and_query.to_owned()
    } else {
        format!("{}{path_and_query}", site.base())
    };
    // Told to wait (too many asked): waited, as long as it says.
    let mut tries = 0;
    let resp = loop {
        throttle.wait().await;
        let mut req = match &sent {
            Some((kind, body)) => http
                .post(&url)
                .header(reqwest::header::CONTENT_TYPE, *kind)
                .body(body.clone()),
            None => http.get(&url),
        }
        .header(reqwest::header::USER_AGENT, site.agent())
        .header(reqwest::header::REFERER, site.referer());
        for (k, v) in site.headers(&url) {
            req = req.header(*k, *v);
        }
        // (Tappytoon's API: with the guest session its site gave.)
        if site == Site::Tappytoon && !url.contains(tappytoon::GUEST_PAGE) {
            let guest = tappytoon::GUEST.lock().unwrap().clone();
            if let Some(g) = guest {
                req = req
                    .header(reqwest::header::AUTHORIZATION, g.authorization)
                    .header("X-Device-Uuid", g.device);
            }
        }
        let resp = req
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
        .bytes()
        .await
        .with_context(|| format!("{} didn't respond", site.name()))?
        .to_vec();
    let has = |s: &str| body.windows(s.len()).any(|w| w == s.as_bytes());
    if has("Just a moment...") || has("cf-chl") {
        bail!("{} asks for a browser check", site.name());
    }
    if !status.is_success() {
        bail!("{} returned HTTP {status}", site.name());
    }
    Ok(body)
}

/// Tappytoon's API asked as a guest: with the guest session its site's
/// page gives every visitor, asked for first, and again once when it has
/// run out (its API says 401).
async fn tappytoon_get(http: &reqwest::Client, path: &str) -> Result<String> {
    let fresh = tappytoon::GUEST.lock().unwrap().is_none();
    if fresh {
        tappytoon_guest(http).await?;
    }
    match get(http, Site::Tappytoon, path).await {
        Err(e) if !fresh && format!("{e:#}").contains(" 401") => {
            tappytoon_guest(http).await?;
            get(http, Site::Tappytoon, path).await
        }
        answer => answer,
    }
}

/// A guest session on Tappytoon's API, from its site's page.
async fn tappytoon_guest(http: &reqwest::Client) -> Result<()> {
    let site = Site::Tappytoon;
    let page = get(
        http,
        site,
        &format!("{}{}", site.home(), tappytoon::GUEST_PAGE),
    )
    .await?;
    let guest = tappytoon::guest(&page).context("Tappytoon's page gave no guest session")?;
    *tappytoon::GUEST.lock().unwrap() = Some(guest);
    Ok(())
}

/// The manga on a site: the first of its search results (by each of the
/// manga's names in turn) with one of its names. A series its site rates
/// 18+ is only found with the 18+ setting on (`adult`).
pub async fn find(
    http: &reqwest::Client,
    site: Site,
    anilist: Option<u64>,
    names: &[String],
    adult: bool,
) -> Result<Option<Series>> {
    let wanted: Vec<String> = names
        .iter()
        .map(|n| plainly(n))
        .filter(|n| !n.is_empty())
        .collect();
    // MANGA Plus: its whole list (one answer) looked through.
    if site == Site::MangaPlus {
        return mangaplus::find(http, &wanted).await;
    }
    // A Japanese publisher's: by its Japanese names first.
    if site.japanese() {
        return find_japanese(http, site, names).await;
    }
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
        if site == Site::Mangadot {
            continue;
        }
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
            Site::Webtoon => {
                webtoon::search(&get(http, site, &format!("/en/search?keyword={query}")).await?)
            }
            Site::Viz => viz::search(&get(http, site, &format!("/search?search={query}")).await?),
            Site::Kodansha => {
                azuki::search(&get(http, site, &azuki::search_path(site, &site.home(), &q)).await?)
            }
            Site::Omoi => azuki::discover(
                &get(http, site, &azuki::search_path(site, &site.home(), &q)).await?,
            ),
            Site::Tappytoon => tappytoon::search(
                &tappytoon_get(http, &tappytoon::search_path(&q)).await?,
                adult,
            ),
            Site::Manta => manta::search(&get(http, site, &manta::search_path(&q)).await?, adult),
            Site::MangaUp => {
                mangaup::search(&get_bytes(http, site, &mangaup::search_path(&q)).await?)
            }
            Site::Mangadot
            | Site::NHentai
            | Site::MangaPlus
            | Site::Giga(_)
            | Site::KadoComi
            | Site::MangaUpJapan
            | Site::Zebrack => {
                return Ok(None);
            }
        };
        if let Some(s) = found
            .into_iter()
            .find(|s| s.titles.iter().any(|t| wanted.contains(&plainly(t))))
        {
            return Ok(Some(s));
        }
    }
    if site == Site::Mangadot {
        return mangadot_find(http, anilist, &wanted, &asked).await;
    }
    Ok(None)
}

/// The manga on a Japanese publisher's site: the first of its search
/// results (asked by the manga's Japanese names, then one in Latin
/// letters) titled as one of its names is (widths and marks aside).
async fn find_japanese(
    http: &reqwest::Client,
    site: Site,
    names: &[String],
) -> Result<Option<Series>> {
    for q in japanese::queries(names) {
        let found = match site {
            Site::Giga(_) => gigaviewer::search(
                site,
                &post(
                    http,
                    site,
                    gigaviewer::GRAPHQL,
                    "application/json",
                    gigaviewer::search_body(&q),
                )
                .await?,
            ),
            Site::KadoComi => kadocomi::search(&get(http, site, &kadocomi::search_path(&q)).await?),
            Site::MangaUpJapan => {
                mangaup_japan::search(&get(http, site, &mangaup_japan::search_path(&q)).await?)
            }
            Site::Zebrack => {
                zebrack::search(&get_bytes(http, site, &zebrack::search_path(&q)).await?)
            }
            _ => return Ok(None),
        };
        if let Some(s) = found
            .into_iter()
            .find(|s| s.titles.iter().any(|t| japanese::named(t, names)))
        {
            return Ok(Some(s));
        }
    }
    Ok(None)
}

/// A Japanese publisher's refusal said plainly: some of what they show is
/// for Japan only.
fn refused_here(site: Site, e: anyhow::Error) -> anyhow::Error {
    let text = format!("{e:#}");
    if text.contains(" 403") || text.contains(" 451") {
        anyhow::anyhow!(
            "{} refused the request (some of its content is only available in Japan)",
            site.name()
        )
    } else {
        e
    }
}

/// A manga's chapters on a site.
pub async fn chapters(http: &reqwest::Client, series: &Series) -> Result<Vec<Chapter>> {
    Ok(match series.site {
        Site::MangaPlus => mangaplus::chapters(
            &get_bytes(http, series.site, &mangaplus::chapters_path(&series.path)).await?,
        )?,
        Site::Webtoon => webtoon::episodes(
            &get(
                http,
                series.site,
                &webtoon::episodes_url(&series.site.base(), &series.path),
            )
            .await?,
        ),
        Site::Viz => viz::chapters(&get(http, series.site, &series.path).await?),
        Site::Kodansha | Site::Omoi => {
            let (uuid, slug) = azuki::ids(&series.path);
            // (Omoi's chapters are read without their volumes.)
            let volumes = if series.site == Site::Kodansha {
                azuki::volumes(&get(http, series.site, &azuki::volumes_path(uuid)).await?)
            } else {
                Default::default()
            };
            let list = get(http, series.site, &azuki::chapters_path(uuid)).await?;
            azuki::chapters(series.site, slug, &list, &volumes, chrono::Utc::now())
        }
        Site::Tappytoon => tappytoon::chapters(
            &tappytoon_get(http, &tappytoon::chapters_path(tappytoon::id(&series.path))).await?,
        ),
        Site::Manta => manta::episodes(
            &get(http, series.site, &manta::series_path(&series.path)).await?,
            chrono::Utc::now(),
        ),
        Site::MangaUp => mangaup::chapters(
            &series.path,
            &get_bytes(http, series.site, &mangaup::detail_path(&series.path)).await?,
        ),
        Site::Giga(_) => {
            // Its episodes a page at a time, newest first, until one comes
            // empty.
            let mut found = Vec::new();
            let mut offset = 0;
            for _ in 0..40 {
                let path = gigaviewer::episodes_path(&series.path, offset);
                let body = get(http, series.site, &path)
                    .await
                    .map_err(|e| refused_here(series.site, e))?;
                let (n, free) = gigaviewer::episodes(series.site, &body)?;
                found.extend(free);
                if n == 0 {
                    break;
                }
                offset += n;
            }
            gigaviewer::chapters(series.site, &series.titles, found)
        }
        Site::KadoComi => {
            let body = get(http, series.site, &kadocomi::work_path(&series.path))
                .await
                .map_err(|e| refused_here(series.site, e))?;
            kadocomi::chapters(&body, &series.titles)?
        }
        Site::MangaUpJapan => {
            let body = get(http, series.site, &mangaup_japan::series_path(&series.path))
                .await
                .map_err(|e| refused_here(series.site, e))?;
            mangaup_japan::chapters(&series.path, &body, &series.titles)?
        }
        Site::Zebrack => {
            let body = get_bytes(http, series.site, &zebrack::chapters_path(&series.path))
                .await
                .map_err(|e| refused_here(series.site, e))?;
            zebrack::chapters(&body, &series.titles)
        }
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
        Site::Mangadot => mangadot_chapters(
            &get(
                http,
                series.site,
                &format!("/api/manga/{}/chapters/list", series.path),
            )
            .await?,
        ),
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
        Site::MangaPlus => {
            mangaplus::pages(&get_bytes(http, site, &mangaplus::pages_path(rest)).await?)?
        }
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
        Site::MangaUp => {
            let Some((_, chapter)) = mangaup::ids(rest) else {
                bail!("not a Manga UP! chapter");
            };
            // (Its pictures are elsewhere, but for a stand-in's.)
            let base = site.base();
            let pictures = if base == mangaup::API {
                mangaup::PICTURES.to_owned()
            } else {
                base
            };
            let sent = Some(("application/x-www-form-urlencoded", Vec::new()));
            let body = ask(http, site, &mangaup::viewer_path(chapter), sent)
                .await
                .map_err(|e| {
                    let text = format!("{e:#}");
                    if text.contains(" 401") || text.contains(" 403") {
                        anyhow::anyhow!("this chapter isn't free on Manga UP! right now")
                    } else {
                        e
                    }
                })?;
            mangaup::pages(chapter, &body, &pictures)?
        }
        Site::Giga(_) => {
            let html = get(http, site, &gigaviewer::episode_path(rest))
                .await
                .map_err(|e| refused_here(site, e))?;
            gigaviewer::pages(site, &html)?
        }
        Site::KadoComi => {
            let path = kadocomi::viewer_path(kadocomi::episode_id(rest));
            let body = get(http, site, &path)
                .await
                .map_err(|e| refused_here(site, e))?;
            kadocomi::pages(&body)?
        }
        Site::MangaUpJapan => {
            let Some(path) = mangaup_japan::chapter_path(rest) else {
                bail!("not a Manga UP! chapter");
            };
            let body = get(http, site, &path)
                .await
                .map_err(|e| refused_here(site, e))?;
            mangaup_japan::pages(&body, &site.base())?
        }
        Site::Zebrack => {
            let Some((title, chapter)) = zebrack::ids(rest) else {
                bail!("not a Zebrack chapter");
            };
            let form = Some((
                "application/x-www-form-urlencoded",
                zebrack::viewer_form(title, chapter),
            ));
            let body = ask(http, site, zebrack::VIEWER, form)
                .await
                .map_err(|e| refused_here(site, e))?;
            zebrack::pages(&body)?
        }
        Site::Webtoon => webtoon::pages(&get(http, site, rest).await?),
        Site::Viz => {
            // (Not shown where you are: its page says so, not its pages.)
            let html = get(http, site, &format!("{rest}?action=read")).await?;
            let Some(last) = viz::last_page(&html) else {
                bail!(
                    "VIZ doesn't show this chapter here (not available in your country, or only \
                     for members)"
                );
            };
            viz::pages(&site.base(), rest, last)
        }
        Site::Kodansha | Site::Omoi => {
            let path = azuki::pages_path(azuki::chapter_uuid(rest));
            let body = get(http, site, &path).await.map_err(|e| {
                let e = format!("{e:#}");
                if e.contains(" 401") || e.contains(" 403") {
                    anyhow::anyhow!("this chapter isn't free on {} right now", site.name())
                } else if e.contains(" 404") {
                    anyhow::anyhow!("{} no longer has this chapter", site.name())
                } else {
                    anyhow::anyhow!(e)
                }
            })?;
            azuki::pages(site, &body)?
        }
        Site::Tappytoon => {
            // Its very high quality pictures, where the series has them
            // (others answer 404), else its high quality ones.
            let mut urls = Vec::new();
            for variant in ["super_high", "high"] {
                match tappytoon_get(http, &tappytoon::pages_path(rest, variant)).await {
                    Ok(body) => {
                        urls = tappytoon::pages(&body)?;
                        if !urls.is_empty() {
                            break;
                        }
                    }
                    Err(_) if variant == "super_high" => {}
                    Err(e) => {
                        let e = format!("{e:#}");
                        if [" 401", " 402", " 403"].iter().any(|s| e.contains(s)) {
                            bail!("this episode isn't free on Tappytoon right now");
                        }
                        bail!(e);
                    }
                }
            }
            urls
        }
        Site::Manta => manta::pages(&get(http, site, &manta::episode_path(rest)).await?)?,
        Site::Mangadot => {
            let Some((source, id)) = mangadot_source(rest) else {
                bail!("not a Mangadot chapter");
            };
            // Uploads and its own are listed apart.
            let path = match source {
                "user" => format!("/api/uploads/{id}/images"),
                _ => format!("/api/chapters/{id}/images"),
            };
            mangadot_pages(&get(http, site, &path).await?, &site.base())
        }
        Site::NHentai => {
            let gallery: serde_json::Value =
                serde_json::from_str(&get(http, site, &format!("/api/v2/galleries/{rest}")).await?)
                    .context("nhentai sent an unexpected response")?;
            let servers = nhentai_servers(http).await?;
            nhentai_pages(&gallery, &servers)
        }
    };
    if urls.is_empty() {
        bail!("{} shows no pages for this", site.name());
    }
    Ok((urls, site.referer()))
}

/// A page's picture with how it's asked for and undone after its '#'
/// (the app's alone: a browser never sends what's after it), as
/// `key=value` pairs: "xor" (a key in hex, the picture XOR'd with it),
/// "vw" (MANGA Plus's viewer's token, sent with it), "viz" (the address
/// is where VIZ is asked the picture's; its tiles shuffled), "gv" (a
/// GigaViewer site's, its tiles shuffled), "aes" and "iv" (Manga UP!'s:
/// the picture encrypted with this key and IV, in hex).
fn with_how(url: &str, how: &[(&str, String)]) -> String {
    if how.is_empty() {
        return url.to_owned();
    }
    let mut f = url::form_urlencoded::Serializer::new(String::new());
    for (k, v) in how {
        f.append_pair(k, v);
    }
    format!("{url}#{}", f.finish())
}

/// A page's address, and what's after its '#' (see `with_how`).
fn how_of(url: &str) -> (&str, Vec<(String, String)>) {
    match url.split_once('#') {
        Some((u, how)) => (
            u,
            url::form_urlencoded::parse(how.as_bytes())
                .map(|(k, v)| (k.into_owned(), v.into_owned()))
                .collect(),
        ),
        None => (url, Vec::new()),
    }
}

/// A picture XOR'd with a key (in hex), as it was before.
fn unxor(bytes: &mut [u8], key: &str) -> Result<()> {
    let key: Vec<u8> = (0..key.len() / 2)
        .map(|i| u8::from_str_radix(key.get(i * 2..i * 2 + 2)?, 16).ok())
        .collect::<Option<Vec<u8>>>()
        .filter(|k| !k.is_empty() && key.len().is_multiple_of(2))
        .context("couldn't read the page's key")?;
    for (b, k) in bytes.iter_mut().zip(key.iter().cycle()) {
        *b ^= k;
    }
    Ok(())
}

/// A picture of a page (undone, if its site's reader does).
pub async fn picture(http: &reqwest::Client, url: &str, referer: &str) -> Result<Vec<u8>> {
    let agent = all_sites()
        .find(|s| s.referer() == referer)
        .map_or(AGENT, |s| s.agent());
    let (url, how) = how_of(url);
    let said = |k: &str| how.iter().find(|(x, _)| x == k).map(|(_, v)| v.as_str());
    // VIZ: its picture's address asked now (it lasts minutes).
    let viz = said("viz").is_some();
    let url = if viz {
        viz::picture_address(&get(http, Site::Viz, url).await?)?
    } else {
        url.to_owned()
    };
    let mut req = http
        .get(&url)
        .header(reqwest::header::USER_AGENT, agent)
        .header(reqwest::header::REFERER, referer);
    if let Some(token) = said("vw") {
        req = req.header("Plus-Vw-Token", token);
    }
    let resp = req
        .timeout(Duration::from_secs(60))
        .send()
        .await
        .context("couldn't reach the page's server")?;
    let status = resp.status();
    if !status.is_success() {
        bail!("the page's server returned HTTP {status}");
    }
    let mut bytes = resp.bytes().await.context("the page didn't load")?.to_vec();
    if let Some(key) = said("xor") {
        unxor(&mut bytes, key)?;
    }
    if let (Some(key), Some(iv)) = (said("aes"), said("iv")) {
        bytes = mangaup::decrypt(&bytes, key, iv)?;
    }
    if viz {
        bytes = tokio::task::spawn_blocking(move || viz::unscramble(&bytes)).await??;
    }
    if said("gv").is_some() {
        bytes = tokio::task::spawn_blocking(move || gigaviewer::unscramble(&bytes)).await??;
    }
    if super::pages::mime(&bytes).is_none() {
        bail!("the page isn't a picture");
    }
    Ok(bytes)
}

/// Which of a manga's chapters to read from where, for each number: the
/// official translation first, then MangaDex's (in your language), then
/// another site's. Bigger is better.
pub fn rank(c: &Chapter) -> u8 {
    match Site::of(&c.id) {
        Some(
            Site::MangaPlus
            | Site::Webtoon
            | Site::Viz
            | Site::Kodansha
            | Site::Omoi
            | Site::Tappytoon
            | Site::Manta
            | Site::MangaUp
            | Site::Giga(_)
            | Site::KadoComi
            | Site::MangaUpJapan
            | Site::Zebrack,
        ) => 3,
        Some(Site::WeebCentral | Site::Mangadot)
            if c.group.as_deref().is_some_and(|g| g.ends_with("official")) =>
        {
            3
        }
        None => 2,
        Some(Site::WeebCentral | Site::Mangadot | Site::NHentai) => 1,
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
            .context("nhentai sent an unexpected response")?;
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
        bail!("nhentai listed no picture servers");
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
    .context("nhentai sent an unexpected response")?;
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
    .context("nhentai sent an unexpected response")?;
    let media = nhentai_media(&g, &thumbs).context("couldn't read nhentai's gallery")?;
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
        Some(t) => format!(
            "{} · uploaded {}",
            crate::app::counted(pages, "page"),
            t.format("%Y-%m-%d")
        ),
        None => crate::app::counted(pages, "page"),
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
        asked: crate::library::Details::ASKED,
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
            .context("nhentai sent an unexpected response")?;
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

/// What the publishers' sites send, made here (for the app's tests).
#[cfg(test)]
pub mod made {
    pub use super::mangaplus::tests::{chapter, title_detail, title_list, viewer};
    pub use super::viz::tests::{shuffled, with_exif};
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

    /// Mangadot: found by its names, the one AniList's ID is on (not
    /// another of the name); its English chapters (a publisher's said
    /// official, and first); a chapter's pages from where its kind's are.
    #[test]
    fn reads_mangadot() {
        let _net = crate::mock_http::mocked();
        use crate::mock_http::{Resp, mock};
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                *MANGADOT_BASE.lock().unwrap() = None;
            }
        }
        let rt = tokio::runtime::Runtime::new().unwrap();
        let server = rt.block_on(mock(|req| {
            let path = req.target.split('?').next().unwrap();
            let json = |v: serde_json::Value| Resp::html(200, &v.to_string());
            match path {
                "/api/search" => {
                    assert_eq!(req.query()["search"], "ink road");
                    json(serde_json::json!({"manga_list": [
                        {"id": 7, "title": "Ink Road", "title_romanized": "Sumi no Michi"},
                        {"id": 8, "title": "Ink Road", "title_romanized": "Sumi no Michi (2031)"},
                    ]}))
                }
                "/api/manga/7" => json(serde_json::json!({"manga": {"id": 7, "anilist_id": 111}})),
                "/api/manga/8" => json(serde_json::json!({"manga": {"id": 8, "anilist_id": 222}})),
                "/api/manga/8/chapters/list" => json(serde_json::json!([
                    {"id": 501, "chapter_number": 1, "volume_number": 1, "chapter_title": "Chapter 1",
                     "language": "en", "group_name": "Lamp Books", "group_is_scanlator": false,
                     "source": "user", "page_count": 30, "date_added": "2031-01-02 03:04:05+00"},
                    {"id": 61, "chapter_number": "1.0", "chapter_title": "The Road Begins",
                     "language": "en", "group_name": null, "group_is_scanlator": false,
                     "source": "scraper", "page_count": 31},
                    {"id": 62, "chapter_number": 2.5, "chapter_title": "Chapter 2.5",
                     "language": "en", "group_name": "Night Tide Scans", "group_is_scanlator": true,
                     "source": "user"},
                    {"id": 63, "chapter_number": 3, "language": "es", "source": "scraper"},
                ])),
                "/api/uploads/501/images" => json(serde_json::json!({"images": [
                    {"url": "/chapters/manga_8/chapter_1_en/001.jpg"},
                    {"url": "/chapters/manga_8/chapter_1_en/002.jpg"}]})),
                "/api/chapters/61/images" => json(serde_json::json!({"images": [
                    {"url": "/chapters/manga_8/chapter_1/001.png"}]})),
                other => panic!("unexpected {other}"),
            }
        }));
        *MANGADOT_BASE.lock().unwrap() = Some(server.clone());
        let _reset = Reset;
        let http = reqwest::Client::new();
        let names = vec!["Ink Road".to_owned()];
        let series = rt
            .block_on(find(&http, Site::Mangadot, Some(222), &names, false))
            .unwrap()
            .expect("found");
        assert_eq!(series.path, "8", "the one AniList's 222 is on");
        let list = rt.block_on(chapters(&http, &series)).unwrap();
        // (ID, number, title, group)
        type Row<'a> = (&'a str, Option<&'a str>, Option<&'a str>, Option<&'a str>);
        let got: Vec<Row> = list
            .iter()
            .map(|c| {
                (
                    c.id.as_str(),
                    c.number.as_deref(),
                    c.title.as_deref(),
                    c.group.as_deref(),
                )
            })
            .collect();
        assert_eq!(
            got,
            [
                ("dot:u501", Some("1"), None, Some("Lamp Books · official")),
                (
                    "dot:c61",
                    Some("1"),
                    Some("The Road Begins"),
                    Some("Mangadot")
                ),
                (
                    "dot:u62",
                    Some("2.5"),
                    None,
                    Some("Night Tide Scans · Mangadot")
                ),
            ]
        );
        assert_eq!(list[0].volume.as_deref(), Some("1"));
        assert_eq!((rank(&list[0]), rank(&list[1])), (3, 1));
        let (pages_of, referer) = rt.block_on(pages(&http, "dot:u501")).unwrap();
        assert_eq!(
            pages_of,
            [
                format!("{server}/chapters/manga_8/chapter_1_en/001.jpg"),
                format!("{server}/chapters/manga_8/chapter_1_en/002.jpg"),
            ]
        );
        assert_eq!(referer, format!("{server}/"));
        let (own, _) = rt.block_on(pages(&http, "dot:c61")).unwrap();
        assert_eq!(
            own,
            [format!("{server}/chapters/manga_8/chapter_1/001.png")]
        );
        assert_eq!(
            Site::web("dot:c61"),
            Some(format!("{server}/chapter/61?source=scraper"))
        );
        // Of its name, but AniList's ID on neither: none.
        assert!(
            rt.block_on(find(&http, Site::Mangadot, Some(333), &names, false))
                .unwrap()
                .is_none()
        );
    }

    /// Kodansha and Omoi, through their service: found, their free
    /// chapters listed, a chapter's pages, a picture undone; one sold is
    /// said so.
    #[test]
    fn reads_kodansha_and_omoi() {
        let _net = crate::mock_http::mocked();
        use crate::mock_http::{Resp, mock};
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                *KODANSHA_BASE.lock().unwrap() = None;
                *OMOI_BASE.lock().unwrap() = None;
            }
        }
        let png = {
            let img = image::RgbaImage::from_pixel(4, 6, image::Rgba([60, 160, 90, 255]));
            let mut out = std::io::Cursor::new(Vec::new());
            img.write_to(&mut out, image::ImageFormat::Png).unwrap();
            out.into_inner()
        };
        let xored: Vec<u8> = png.iter().map(|b| b ^ 0xae).collect();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let server = rt.block_on(mock(move |req| {
            let path = req.target.split('?').next().unwrap();
            let json = |v: serde_json::Value| Resp::html(200, &v.to_string());
            let key = req.headers.get("azuki-organization-key").map(String::as_str);
            let free = "2020-01-01T00:00:00.000Z";
            match path {
                "/discover" => {
                    assert_eq!(req.query()["q"], "ink road");
                    assert_eq!(key, None, "its site's page, not the service");
                    Resp::html(
                        200,
                        r#"<ol class="o-series-card-list"><li><a class="a-card-link"
                           href="/series/ink-road" data-ga-item-id="series-om-1">Ink Road</a></li></ol>"#,
                    )
                }
                "/mangas/v1" => {
                    assert_eq!(key, Some("fff36c1f-9b3d-418e-b3a9-d2a537ddac06"));
                    assert_eq!(req.query()["search_string"], "ink road");
                    json(serde_json::json!({"total_count": "1", "mangas": [
                        {"uuid": "kd-1", "slug": "ink-road", "name": "Ink Road"}]}))
                }
                "/mangas/kd-1/volumes/v0" => {
                    json(serde_json::json!({"volumes": [{"uuid": "v1", "label": "1"}]}))
                }
                "/mangas/kd-1/chapters/v4" | "/mangas/om-1/chapters/v4" => {
                    let omoi = path.contains("om-1");
                    assert_eq!(
                        key,
                        Some(if omoi {
                            "199e5a19-a236-49f5-81f4-43d4a541748a"
                        } else {
                            "fff36c1f-9b3d-418e-b3a9-d2a537ddac06"
                        })
                    );
                    json(serde_json::json!({"chapters": [
                        {"uuid": "c1", "label": "1", "volume_uuid": "v1", "free_published_date": free},
                        {"uuid": "c2", "label": "2", "volume_uuid": "v1", "free_published_date": free},
                        {"uuid": "c3", "label": "3", "volume_uuid": "v1"},
                    ]}))
                }
                "/chapters/c1/pages/v1" => json(serde_json::json!({"data": {"pages": [
                    {"image": {"webp": [{"url": format!("http://{}/p/800_a.webp",
                        req.headers["host"]), "width": 800}]}}]}})),
                "/chapters/c2/pages/v1" => Resp::html(403, "{}"),
                "/p/2400_a.webp" => {
                    assert_eq!(req.query()["drm"], "1");
                    Resp::binary(200, xored.clone())
                }
                other => panic!("unexpected {other}"),
            }
        }));
        *KODANSHA_BASE.lock().unwrap() = Some(server.clone());
        *OMOI_BASE.lock().unwrap() = Some(server.clone());
        let _reset = Reset;
        let http = reqwest::Client::new();
        let names = vec!["Ink Road".to_owned()];

        let series = rt
            .block_on(find(&http, Site::Kodansha, None, &names, false))
            .unwrap()
            .expect("found");
        assert_eq!(series.path, "kd-1/ink-road");
        let list = rt.block_on(chapters(&http, &series)).unwrap();
        let ids: Vec<&str> = list.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "kds:c1/reader/series/ink-road/volume-1/chapter-1/",
                "kds:c2/reader/series/ink-road/volume-1/chapter-2/",
            ],
            "the bought-only one left out"
        );
        assert_eq!(rank(&list[0]), 3);
        assert_eq!(
            Site::web(&list[0].id),
            Some(format!(
                "{server}/reader/series/ink-road/volume-1/chapter-1/"
            ))
        );
        let err = rt.block_on(pages(&http, &list[1].id)).unwrap_err();
        assert_eq!(
            err.to_string(),
            "this chapter isn't free on Kodansha right now"
        );

        let series = rt
            .block_on(find(&http, Site::Omoi, None, &names, false))
            .unwrap()
            .expect("found");
        assert_eq!(series.path, "om-1/ink-road");
        let list = rt.block_on(chapters(&http, &series)).unwrap();
        assert_eq!(list[0].id, "omoi:c1/series/ink-road/read/c1");
        assert_eq!(
            Site::web(&list[0].id),
            Some(format!("{server}/series/ink-road/read/c1"))
        );
        let (urls, referer) = rt.block_on(pages(&http, &list[0].id)).unwrap();
        assert_eq!(urls, [format!("{server}/p/2400_a.webp?drm=1#xor=ae")]);
        let bytes = rt.block_on(picture(&http, &urls[0], &referer)).unwrap();
        assert_eq!(bytes, png, "undone as its reader does");
    }

    /// A GigaViewer site: found by the manga's Japanese name, the
    /// episodes free now listed (numbered from their titles, the shut and
    /// bought ones left out), an episode's pages, a shuffled one put back.
    #[test]
    fn reads_gigaviewer() {
        let _net = crate::mock_http::mocked();
        use crate::mock_http::{Resp, mock};
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                *GIGAVIEWER_BASE.lock().unwrap() = None;
            }
        }
        let (page, shuffled) = gigaviewer::tests::shuffled();
        let png = {
            let mut out = std::io::Cursor::new(Vec::new());
            shuffled
                .write_to(&mut out, image::ImageFormat::Png)
                .unwrap();
            out.into_inner()
        };
        let rt = tokio::runtime::Runtime::new().unwrap();
        let server = rt.block_on(mock(move |req| {
            let path = req.target.split('?').next().unwrap();
            let json = |v: serde_json::Value| Resp::html(200, &v.to_string());
            let free = |id: &str, title: &str, can: bool| {
                serde_json::json!({"readable_product_id": id, "title": title,
                    "display_open_at": "2026-01-01T00:00:00+09:00",
                    "viewer_uri": format!("https://example.invalid/episode/{id}"),
                    "purchase_info": {"can_read": can, "unavailable": false},
                    "status": {"label": "is_free"}})
            };
            match path {
                "/gv-sjp/graphql" => {
                    assert_eq!(req.method, "POST");
                    let body: serde_json::Value = serde_json::from_slice(&req.body).unwrap();
                    assert_eq!(body["variables"]["keyword"], "灯の街");
                    json(serde_json::json!({"data": {"searchSeries": {"edges": [
                        {"node": {"databaseId": "11", "title": "灯の街 外伝",
                            "firstEpisode": {"permalink": "https://x/episode/9"}}},
                        {"node": {"databaseId": "12", "title": "灯の街",
                            "firstEpisode": {"permalink": "https://x/episode/1"}}},
                    ]}}}))
                }
                "/gv-sjp/api/viewer/pagination_readable_products" => {
                    let q = req.query();
                    assert_eq!(q["aggregate_id"], "12");
                    assert_eq!(q["type"], "episode");
                    match q["offset"].as_str() {
                        "0" => json(serde_json::json!([
                            free("e5", "[第4話]夜の潮", false),
                            free("e4", "[第3話]灯の街", true),
                            free("e3", "第2話（後編）", true),
                        ])),
                        "3" => json(serde_json::json!([
                            free("e2", "第2話（前編）", true),
                            free("e1", "[第1話]灯の街", true),
                            free("e0", "読切", true),
                        ])),
                        _ => json(serde_json::json!([])),
                    }
                }
                "/gv-sjp/episode/e1" => {
                    let data = serde_json::json!({"readableProduct": {"isPublic": true,
                        "pageStructure": {"choJuGiga": "baku", "pages": [
                            {"type": "main", "src": format!("http://{}/img/1.png",
                                req.headers["host"])}]}}})
                    .to_string()
                    .replace('"', "&quot;");
                    Resp::html(
                        200,
                        &format!(r#"<script id="episode-json" data-value="{data}"></script>"#),
                    )
                }
                "/gv-sjp/episode/e4" => Resp::html(403, "no"),
                "/img/1.png" => Resp::binary(200, png.clone()),
                other => panic!("unexpected {other}"),
            }
        }));
        *GIGAVIEWER_BASE.lock().unwrap() = Some(server.clone());
        let _reset = Reset;
        let http = reqwest::Client::new();
        let site = Site::Giga(0);
        assert!(site.japanese());
        assert!(!sites(false).contains(&site));
        assert!(sites(true).contains(&site));
        let names = vec!["Lamp Street".to_owned(), "灯の街".to_owned()];
        let series = rt
            .block_on(find(&http, site, None, &names, false))
            .unwrap()
            .expect("found");
        assert_eq!(series.path, "12", "the one of its name, not the spin-off");
        let list = rt.block_on(chapters(&http, &series)).unwrap();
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
                ("gv-sjp:e1", "1", None),
                ("gv-sjp:e2", "2", Some("(前編)")),
                ("gv-sjp:e3", "2.1", Some("(後編)")),
                ("gv-sjp:e4", "3", None),
            ],
            "oldest first; the one not free and the one-shot left out"
        );
        assert_eq!(list[0].lang, "ja");
        assert_eq!(list[0].group.as_deref(), Some("Shonen Jump+ · official"));
        assert_eq!(rank(&list[0]), 3);
        assert_eq!(Site::of("gv-sjp:e1"), Some(site));
        assert_eq!(
            Site::web(&list[0].id),
            Some(format!("{server}/gv-sjp/episode/e1"))
        );
        let err = rt.block_on(pages(&http, &list[3].id)).unwrap_err();
        assert_eq!(
            err.to_string(),
            "Shonen Jump+ refused the request (some of its content is only available in Japan)"
        );
        let (urls, referer) = rt.block_on(pages(&http, &list[0].id)).unwrap();
        assert_eq!(urls, [format!("{server}/img/1.png#gv=1")]);
        let bytes = rt.block_on(picture(&http, &urls[0], &referer)).unwrap();
        let back = image::load_from_memory(&bytes).unwrap().to_luma8();
        for (x, y) in [(8, 12), (40, 60), (66, 99)] {
            let (a, b) = (back.get_pixel(x, y)[0], page.get_pixel(x, y)[0]);
            assert!(a.abs_diff(b) < 6, "at {x},{y}: {a} for {b}");
        }
    }

    /// KadoComi: found by the manga's Japanese name, its free episodes,
    /// an episode's pages and a picture undone with its key.
    #[test]
    fn reads_kadocomi() {
        let _net = crate::mock_http::mocked();
        use crate::mock_http::{Resp, mock};
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                *KADOCOMI_BASE.lock().unwrap() = None;
            }
        }
        let png = {
            let img = image::RgbaImage::from_pixel(4, 6, image::Rgba([60, 160, 90, 255]));
            let mut out = std::io::Cursor::new(Vec::new());
            img.write_to(&mut out, image::ImageFormat::Png).unwrap();
            out.into_inner()
        };
        let key = [0x0a, 0x1b, 0x2c, 0x3d, 0x4e, 0x5f, 0x60, 0x71];
        let xored: Vec<u8> = (png.iter().zip(key.iter().cycle()))
            .map(|(b, k)| b ^ k)
            .collect();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let server = rt.block_on(mock(move |req| {
            let path = req.target.split('?').next().unwrap();
            let json = |v: serde_json::Value| Resp::html(200, &v.to_string());
            match path {
                "/api/search/keywords" => {
                    assert_eq!(req.query()["keywords"], "灯の街");
                    json(serde_json::json!({"result": [
                        {"code": "W0", "title": "灯の街 アンソロジー"},
                        {"code": "W1", "title": "灯の街"}]}))
                }
                "/api/contents/details/work" => {
                    assert_eq!(req.query()["workCode"], "W1");
                    json(
                        serde_json::json!({"work": {"code": "W1", "title": "灯の街"},
                        "latestEpisodes": {"result": [
                            {"id": "e2", "code": "c2", "title": "第2話", "isActive": false,
                             "internal": {"episodeNo": 2}},
                            {"id": "e1", "code": "c1", "title": "第1話", "isActive": true,
                             "internal": {"episodeNo": 1}}]}}),
                    )
                }
                "/api/contents/viewer" => {
                    assert_eq!(req.query()["episodeId"], "e1");
                    json(serde_json::json!({"manuscripts": [{"drmMode": "xor",
                        "drmHash": "0a1b2c3d4e5f6071",
                        "drmImageUrl": format!("http://{}/img/1.png", req.headers["host"])}]}))
                }
                "/img/1.png" => Resp::binary(200, xored.clone()),
                other => panic!("unexpected {other}"),
            }
        }));
        *KADOCOMI_BASE.lock().unwrap() = Some(server.clone());
        let _reset = Reset;
        let http = reqwest::Client::new();
        assert!(Site::KadoComi.japanese());
        let names = vec!["Lamp Street".to_owned(), "灯の街".to_owned()];
        let series = rt
            .block_on(find(&http, Site::KadoComi, None, &names, false))
            .unwrap()
            .expect("found");
        assert_eq!(series.path, "W1");
        let list = rt.block_on(chapters(&http, &series)).unwrap();
        assert_eq!(list.len(), 1, "the one not free left out");
        assert_eq!(list[0].id, "kado:e1/detail/W1/episodes/c1");
        assert_eq!(list[0].number.as_deref(), Some("1"));
        assert_eq!(rank(&list[0]), 3);
        assert_eq!(
            Site::web(&list[0].id),
            Some(format!("{server}/detail/W1/episodes/c1"))
        );
        let (urls, referer) = rt.block_on(pages(&http, &list[0].id)).unwrap();
        assert_eq!(urls, [format!("{server}/img/1.png#xor=0a1b2c3d4e5f6071")]);
        let bytes = rt.block_on(picture(&http, &urls[0], &referer)).unwrap();
        assert_eq!(bytes, png, "undone as its reader does");
    }

    /// Manga UP! Japan: found by the manga's Japanese name on its search
    /// page, its free chapters and a chapter's pages from what its pages
    /// send its scripts (asked as they ask).
    #[test]
    fn reads_manga_up_japan() {
        let _net = crate::mock_http::mocked();
        use crate::mock_http::{Resp, mock};
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                *MANGAUP_JAPAN_BASE.lock().unwrap() = None;
            }
        }
        let rt = tokio::runtime::Runtime::new().unwrap();
        let server = rt.block_on(mock(move |req| {
            let path = req.target.split('?').next().unwrap();
            let rsc = req.headers.get("rsc").map(String::as_str);
            match path {
                "/titles" => {
                    assert_eq!(req.query()["word"], "灯の街");
                    assert_eq!(rsc, None, "its page, as a browser asks it");
                    Resp::html(
                        200,
                        r#"<div class="grid"><a href="/titles/78"><div class="line-clamp-2">灯の街</div></a></div>"#,
                    )
                }
                "/titles/78" => {
                    assert_eq!(rsc, Some("1"));
                    Resp::html(
                        200,
                        r#"5:["$","div",null,{"chapters":[{"id":902,"name":"第2話","subName":"","publishingStatus":1},{"id":901,"name":"第1話","subName":"","publishingStatus":3}],"currentChapter":null}]"#,
                    )
                }
                "/titles/78/chapters/901" => {
                    assert_eq!(rsc, Some("1"));
                    Resp::html(
                        200,
                        &format!(
                            r#"7:["$","main",null,{{"pages":[{{"content":{{"value":{{"imageUrl":"http://{}/img/1.jpg"}}}}}}]}}]"#,
                            req.headers["host"]
                        ),
                    )
                }
                other => panic!("unexpected {other}"),
            }
        }));
        *MANGAUP_JAPAN_BASE.lock().unwrap() = Some(server.clone());
        let _reset = Reset;
        let http = reqwest::Client::new();
        let site = Site::MangaUpJapan;
        assert!(site.japanese());
        let names = vec!["Lamp Street".to_owned(), "灯の街".to_owned()];
        let series = rt
            .block_on(find(&http, site, None, &names, false))
            .unwrap()
            .expect("found");
        assert_eq!(series.path, "78");
        let list = rt.block_on(chapters(&http, &series)).unwrap();
        assert_eq!(list.len(), 1, "the preview left out");
        assert_eq!(list[0].id, "mupj:78/901");
        assert_eq!(rank(&list[0]), 3);
        assert_eq!(
            Site::web(&list[0].id),
            Some(format!("{server}/titles/78/chapters/901"))
        );
        let (urls, _) = rt.block_on(pages(&http, &list[0].id)).unwrap();
        assert_eq!(urls, [format!("{server}/img/1.jpg")]);
    }

    /// Zebrack: found by the manga's Japanese name, its free chapters
    /// (protobuf), a chapter's pages asked with no secret, a picture undone
    /// with its key.
    #[test]
    fn reads_zebrack() {
        let _net = crate::mock_http::mocked();
        use crate::mock_http::{Resp, mock};
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                *ZEBRACK_BASE.lock().unwrap() = None;
            }
        }
        let png = {
            let img = image::RgbaImage::from_pixel(4, 6, image::Rgba([60, 160, 90, 255]));
            let mut out = std::io::Cursor::new(Vec::new());
            img.write_to(&mut out, image::ImageFormat::Png).unwrap();
            out.into_inner()
        };
        let key = [0xa1, 0xb2, 0xc3];
        let xored: Vec<u8> = (png.iter().zip(key.iter().cycle()))
            .map(|(b, k)| b ^ k)
            .collect();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let server = rt.block_on(mock(move |req| {
            let path = req.target.split('?').next().unwrap();
            match path {
                "/api/v3/title_search" => {
                    assert_eq!(req.query()["keyword"], "灯の街");
                    Resp::binary(
                        200,
                        zebrack::tests::search_answer(&[(
                            "garaku://title_detail?titleId=12",
                            "灯の街",
                        )]),
                    )
                }
                "/api/v3/title_chapter_list" => {
                    assert_eq!(req.query()["title_id"], "12");
                    Resp::binary(
                        200,
                        zebrack::tests::chapter_list(12, &[(101, "第1話", 0), (102, "第2話", 60)]),
                    )
                }
                "/api/v3/chapter_viewer" => {
                    assert_eq!(req.method, "POST");
                    let form = req.form();
                    assert_eq!(form["chapter_id"], "101");
                    assert!(!form.contains_key("secret"));
                    let img = format!("http://{}/img/1.png", req.headers["host"]);
                    Resp::binary(200, zebrack::tests::viewer(&[(&img, "a1b2c3")]))
                }
                "/img/1.png" => Resp::binary(200, xored.clone()),
                other => panic!("unexpected {other}"),
            }
        }));
        *ZEBRACK_BASE.lock().unwrap() = Some(server.clone());
        let _reset = Reset;
        let http = reqwest::Client::new();
        let site = Site::Zebrack;
        assert!(site.japanese());
        let names = vec!["灯の街".to_owned()];
        let series = rt
            .block_on(find(&http, site, None, &names, false))
            .unwrap()
            .expect("found");
        assert_eq!(series.path, "12");
        let list = rt.block_on(chapters(&http, &series)).unwrap();
        assert_eq!(list.len(), 1, "the one with a price left out");
        assert_eq!(list[0].id, "zb:12/101");
        assert_eq!(rank(&list[0]), 3);
        assert_eq!(
            Site::web(&list[0].id),
            Some(format!("{server}/title/12/chapter/101/viewer"))
        );
        let (urls, referer) = rt.block_on(pages(&http, &list[0].id)).unwrap();
        assert_eq!(urls, [format!("{server}/img/1.png#xor=a1b2c3")]);
        let bytes = rt.block_on(picture(&http, &urls[0], &referer)).unwrap();
        assert_eq!(bytes, png, "undone as its reader does");
    }

    /// Manga UP!: found by the manga's name, its free chapters
    /// (protobuf), a chapter's pages asked as its reader asks (no secret),
    /// a picture decrypted with the key and IV sent with it.
    #[test]
    fn reads_manga_up() {
        let _net = crate::mock_http::mocked();
        use crate::mock_http::{Resp, mock};
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                *MANGAUP_BASE.lock().unwrap() = None;
            }
        }
        let png = {
            let img = image::RgbaImage::from_pixel(4, 6, image::Rgba([60, 160, 90, 255]));
            let mut out = std::io::Cursor::new(Vec::new());
            img.write_to(&mut out, image::ImageFormat::Png).unwrap();
            out.into_inner()
        };
        let (key, iv) = ([3u8; 32], [5u8; 16]);
        let sealed = mangaup::tests::encrypt(&key, &iv, &png);
        let hexed = |b: &[u8]| b.iter().map(|x| format!("{x:02x}")).collect::<String>();
        let (key, iv) = (hexed(&key), hexed(&iv));
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (k, i) = (key.clone(), iv.clone());
        let server = rt.block_on(mock(move |req| {
            let path = req.target.split('?').next().unwrap();
            let q = req.query();
            if path.starts_with("/api/") {
                assert!(!q.contains_key("secret"));
                assert_eq!(q["app_ver"], "0");
            }
            match path {
                "/api/manga/search" => {
                    assert_eq!(q["word"], "ink road");
                    Resp::binary(
                        200,
                        mangaup::tests::search_answer(&[(6, "Ink Road Stories"), (7, "Ink Road")]),
                    )
                }
                "/api/manga/detail_v2" => {
                    assert_eq!(q["title_id"], "7");
                    Resp::binary(
                        200,
                        mangaup::tests::detail(&[(71, "Chapter 1", 0), (72, "Chapter 2", 90)]),
                    )
                }
                "/api/manga/viewer_v2" => {
                    assert_eq!(req.method, "POST");
                    match q["chapter_id"].as_str() {
                        "71" => {
                            Resp::binary(200, mangaup::tests::viewer(71, &[("/p/1.png", &k, &i)]))
                        }
                        _ => Resp::binary(401, Vec::new()),
                    }
                }
                "/p/1.png" => Resp::binary(200, sealed.clone()),
                other => panic!("unexpected {other}"),
            }
        }));
        *MANGAUP_BASE.lock().unwrap() = Some(server.clone());
        let _reset = Reset;
        let http = reqwest::Client::new();
        let site = Site::MangaUp;
        assert!(!site.japanese() && SITES.contains(&site));
        let names = vec!["Ink Road".to_owned()];
        let series = rt
            .block_on(find(&http, site, None, &names, false))
            .unwrap()
            .expect("found");
        assert_eq!(series.path, "7");
        let list = rt.block_on(chapters(&http, &series)).unwrap();
        assert_eq!(list.len(), 1, "the one with a price left out");
        assert_eq!(list[0].id, "mup:7/71");
        assert_eq!(list[0].lang, "en");
        assert_eq!(rank(&list[0]), 3);
        assert_eq!(Site::web(&list[0].id), Some(format!("{server}/manga/7/71")));
        let err = rt.block_on(pages(&http, "mup:7/72")).unwrap_err();
        assert_eq!(
            err.to_string(),
            "this chapter isn't free on Manga UP! right now"
        );
        let (urls, referer) = rt.block_on(pages(&http, &list[0].id)).unwrap();
        assert_eq!(urls, [format!("{server}/p/1.png#aes={key}&iv={iv}")]);
        let bytes = rt.block_on(picture(&http, &urls[0], &referer)).unwrap();
        assert_eq!(bytes, png, "decrypted as its reader does");
    }

    /// Manta: found (its 18+ version only with the 18+ setting on, then
    /// before the other), its free episodes listed, a free one's pictures
    /// without the series' banner after them; a locked one said so.
    #[test]
    fn reads_manta() {
        let _net = crate::mock_http::mocked();
        use crate::mock_http::{Resp, mock};
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                *MANTA_BASE.lock().unwrap() = None;
            }
        }
        let png = {
            let img = image::RgbaImage::from_pixel(4, 6, image::Rgba([60, 160, 90, 255]));
            let mut out = std::io::Cursor::new(Vec::new());
            img.write_to(&mut out, image::ImageFormat::Png).unwrap();
            out.into_inner()
        };
        let rt = tokio::runtime::Runtime::new().unwrap();
        let picture_bytes = png.clone();
        let server = rt.block_on(mock(move |req| {
            let path = req.target.split('?').next().unwrap();
            let json = |v: serde_json::Value| Resp::html(200, &v.to_string());
            let host = req.headers["host"].clone();
            if path.starts_with("/front/") || path.starts_with("/manta/") {
                assert_eq!(req.query()["lang"], "en");
                assert_eq!(
                    req.headers.get("accept-language").map(String::as_str),
                    Some("en")
                );
            }
            match path {
                "/manta/v1/search/series" => {
                    assert_eq!(req.query()["q"], "night tide");
                    json(serde_json::json!({"data": [
                        {"id": 7, "type": 40, "data": {"title": {"en": "Night Tide"},
                            "ageRating": {"rate": 30}}},
                        {"id": 8, "type": 10, "data": {"title": {"en": "Night Tide"},
                            "ageRating": {"rate": 30}}},
                        {"id": 9, "type": 10, "data": {"title": {"en": "Night Tide [Full ver.]"},
                            "ageRating": {"rate": 40}}},
                    ]}))
                }
                "/front/v1/series/8" => json(serde_json::json!({"data": {"id": 8, "episodes": [
                    {"id": 103, "ord": 3, "data": {"title": "Episode 2"},
                        "openAt": "2024-01-03T00:00:00.000Z", "lockData": {"state": 30}},
                    {"id": 102, "ord": 2, "data": {"title": "Episode 1"},
                        "openAt": "2024-01-02T00:00:00.000Z", "lockData": {"state": 110}},
                    {"id": 101, "ord": 1, "data": {"title": "Prologue"},
                        "openAt": "2024-01-01T00:00:00.000Z"},
                    {"id": 104, "ord": 4, "data": {"title": "Side Story 1"},
                        "openAt": "2024-01-04T00:00:00.000Z", "lockData": {"state": 130}},
                    {"id": 105, "ord": 5, "data": {"title": "S2 Episode 3: The Harbor"},
                        "openAt": "2024-01-05T00:00:00.000Z", "lockData": {"state": 130}},
                    {"id": 106, "ord": 6, "data": {"title": "Episode 4"},
                        "openAt": "2999-01-01T00:00:00.000Z"},
                ]}})),
                "/front/v1/episodes/102" => json(serde_json::json!({"data": {
                "isPreview": false,
                "cutImages": [
                    {"id": 1, "downloadUrl": format!("http://{host}/cut/1.jpg?sign=a")},
                    {"id": 2, "downloadUrl": format!("http://{host}/cut/2.jpg?sign=b")},
                    {"downloadUrl": format!("http://{host}/banner.jpg")},
                ]}})),
                "/front/v1/episodes/103" => json(serde_json::json!({"data": {
                "cutImages": [
                    {"id": 1, "downloadUrl": format!("http://{host}/cut/1.jpg?sign=a")},
                    {"id": 2, "downloadUrl": format!("http://{host}/just-black.jpg")},
                ]}})),
                "/cut/1.jpg" => Resp::binary(200, picture_bytes.clone()),
                other => panic!("unexpected {other}"),
            }
        }));
        *MANTA_BASE.lock().unwrap() = Some(server.clone());
        let _reset = Reset;
        let http = reqwest::Client::new();
        let names = vec!["Night Tide".to_owned()];

        let series = rt
            .block_on(find(&http, Site::Manta, None, &names, false))
            .unwrap()
            .expect("found");
        assert_eq!(
            series.path, "8",
            "its comic, not its novel nor its 18+ version"
        );
        let grown = rt
            .block_on(find(&http, Site::Manta, None, &names, true))
            .unwrap()
            .expect("found");
        assert_eq!(grown.path, "9", "with the 18+ setting on, its full version");
        assert_eq!(grown.titles, ["Night Tide"]);

        let list = rt.block_on(chapters(&http, &series)).unwrap();
        let shown: Vec<(&str, Option<&str>, Option<&str>)> = list
            .iter()
            .map(|c| (c.id.as_str(), c.number.as_deref(), c.title.as_deref()))
            .collect();
        assert_eq!(
            shown,
            [
                ("manta:101", Some("0"), Some("Prologue")),
                ("manta:102", Some("1"), None),
                ("manta:105", Some("3"), Some("S2 Episode 3: The Harbor")),
            ],
            "free ones only, oldest first; locked, unnumbered and coming ones left out"
        );
        assert_eq!(rank(&list[0]), 3);
        assert_eq!(
            Site::web(&list[1].id),
            Some(format!("{server}/episodes/102"))
        );

        let (urls, referer) = rt.block_on(pages(&http, &list[1].id)).unwrap();
        assert_eq!(
            urls,
            [
                format!("{server}/cut/1.jpg?sign=a"),
                format!("{server}/cut/2.jpg?sign=b"),
            ],
            "the series' banner left out"
        );
        let bytes = rt.block_on(picture(&http, &urls[0], &referer)).unwrap();
        assert_eq!(bytes, png);
        let err = rt.block_on(pages(&http, "manta:103")).unwrap_err();
        assert_eq!(
            err.to_string(),
            "this episode isn't free on Manta right now"
        );
    }

    /// Tappytoon, as a guest: its guest session read from its site's page
    /// (and read again once it's run out), a series found (one for adults
    /// only with the 18+ setting on; one a guest can't read never), its
    /// free episodes listed, an episode's best pictures; a sold one said
    /// so.
    #[test]
    fn reads_tappytoon() {
        let _net = crate::mock_http::mocked();
        use crate::mock_http::{Resp, mock};
        use std::sync::atomic::{AtomicUsize, Ordering};
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                *TAPPYTOON_BASE.lock().unwrap() = None;
                *tappytoon::GUEST.lock().unwrap() = None;
            }
        }
        let png = {
            let img = image::RgbaImage::from_pixel(4, 6, image::Rgba([60, 160, 90, 255]));
            let mut out = std::io::Cursor::new(Vec::new());
            img.write_to(&mut out, image::ImageFormat::Png).unwrap();
            out.into_inner()
        };
        let rt = tokio::runtime::Runtime::new().unwrap();
        let pages_asked = std::sync::Arc::new(AtomicUsize::new(0));
        let guests = std::sync::Arc::new(AtomicUsize::new(0));
        let (asked, given, picture_bytes) = (pages_asked.clone(), guests.clone(), png.clone());
        let server = rt.block_on(mock(move |req| {
            let path = req.target.split('?').next().unwrap();
            let json = |v: serde_json::Value| Resp::html(200, &v.to_string());
            let host = req.headers["host"].clone();
            let auth = req.headers.get("authorization").cloned();
            if path == "/en/comics/discover" {
                assert_eq!(auth, None, "its page asked as a browser would");
                let n = given.fetch_add(1, Ordering::SeqCst) + 1;
                let data = serde_json::json!({"props": {"initialState": {"axios": {
                    "baseURL": "https://api.example",
                    "headers": {"Authorization": format!("Bearer guest-{n}"),
                                "X-Device-Uuid": "device-1"}}}}});
                return Resp::html(
                    200,
                    &format!(
                        r#"<html><script id="__NEXT_DATA__" type="application/json">{data}</script></html>"#
                    ),
                );
            }
            if path.starts_with("/cut/") {
                return Resp::binary(200, picture_bytes.clone());
            }
            // (The first guest session has run out.)
            if auth.as_deref() != Some("Bearer guest-1") {
                return Resp::html(401, r#"{"message": "expired"}"#);
            }
            assert_eq!(req.headers.get("x-device-uuid").map(String::as_str), Some("device-1"));
            assert_eq!(req.query()["locale"], "en");
            match path {
                "/comics" => {
                    assert_eq!(req.query()["keyword"], "lamp street");
                    json(serde_json::json!([
                        {"id": 5, "slug": "lamp-street-mature", "title": "Lamp Street",
                         "isAccessible": true,
                         "ageRating": {"name": "Mature", "canUserRead": false}},
                        {"id": 6, "slug": "lamp-street", "title": "Lamp Street",
                         "isAccessible": true,
                         "ageRating": {"name": "Teen", "canUserRead": true}},
                    ]))
                }
                "/comics/6/chapters" => json(serde_json::json!([
                    {"id": 63, "order": 2, "title": "Episode 2", "subtitle": "",
                     "isAccessible": true, "isFree": false},
                    {"id": 62, "order": 1, "title": "Episode 1", "subtitle": "The Lamplighter",
                     "isAccessible": true, "isFree": true},
                    {"id": 61, "order": 0, "title": "Prologue", "subtitle": "",
                     "isAccessible": true, "isFree": true,
                     "willAccessibleAt": "2024-01-01T00:00:00Z"},
                    {"id": 64, "order": 3, "title": "Special", "subtitle": "",
                     "isAccessible": true, "isFree": true},
                    {"id": 65, "order": 4, "title": "Episode 4", "subtitle": "",
                     "isAccessible": false, "isFree": true},
                ])),
                "/content-delivery/contents" => {
                    asked.fetch_add(1, Ordering::SeqCst);
                    match (req.query()["chapterId"].as_str(), req.query()["variant"].as_str()) {
                        ("62", "super_high") => Resp::html(404, r#"{"message": "none"}"#),
                        ("62", "high") => json(serde_json::json!({"media": [
                            {"path": format!("http://{host}/cut/1.jpg")},
                            {"path": format!("http://{host}/cut/2.jpg")},
                        ]})),
                        ("63", _) => Resp::html(403, r#"{"message": "locked"}"#),
                        other => panic!("unexpected {other:?}"),
                    }
                }
                other => panic!("unexpected {other}"),
            }
        }));
        *TAPPYTOON_BASE.lock().unwrap() = Some(server.clone());
        let _reset = Reset;
        // An earlier guest session, run out by now.
        *tappytoon::GUEST.lock().unwrap() = Some(tappytoon::Guest {
            authorization: "Bearer guest-0".into(),
            device: "device-0".into(),
        });
        let http = reqwest::Client::new();
        let names = vec!["Lamp Street".to_owned()];

        let series = rt
            .block_on(find(&http, Site::Tappytoon, None, &names, false))
            .unwrap()
            .expect("found");
        assert_eq!(
            series.path, "6/lamp-street",
            "not the one a guest can't read"
        );
        assert_eq!(
            guests.load(Ordering::SeqCst),
            1,
            "its guest session asked again"
        );
        let grown = rt
            .block_on(find(&http, Site::Tappytoon, None, &names, true))
            .unwrap()
            .expect("found");
        assert_eq!(
            grown.path, "6/lamp-street",
            "a guest can't read it, 18+ or not"
        );

        let list = rt.block_on(chapters(&http, &series)).unwrap();
        let shown: Vec<(&str, Option<&str>, Option<&str>)> = list
            .iter()
            .map(|c| (c.id.as_str(), c.number.as_deref(), c.title.as_deref()))
            .collect();
        assert_eq!(
            shown,
            [
                ("tt:61", Some("0"), Some("Prologue")),
                ("tt:62", Some("1"), Some("The Lamplighter")),
            ],
            "free ones only, oldest first; an unnumbered one left out"
        );
        assert_eq!(rank(&list[0]), 3);
        assert_eq!(
            Site::web(&list[1].id),
            Some(format!("{server}/en/chapters/62"))
        );

        let (urls, referer) = rt.block_on(pages(&http, &list[1].id)).unwrap();
        assert_eq!(
            urls,
            [format!("{server}/cut/1.jpg"), format!("{server}/cut/2.jpg")]
        );
        assert_eq!(
            pages_asked.load(Ordering::SeqCst),
            2,
            "its best first, then high"
        );
        let bytes = rt.block_on(picture(&http, &urls[0], &referer)).unwrap();
        assert_eq!(bytes, png);
        let err = rt.block_on(pages(&http, "tt:63")).unwrap_err();
        assert_eq!(
            err.to_string(),
            "this episode isn't free on Tappytoon right now"
        );
        assert_eq!(guests.load(Ordering::SeqCst), 1);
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
            let anilist = std::env::var("ONLINE_ANILIST")
                .ok()
                .and_then(|a| a.parse().ok());
            let found = rt.block_on(find(
                &http,
                site,
                anilist,
                std::slice::from_ref(&query),
                std::env::var_os("ONLINE_ADULT").is_some(),
            ));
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

    /// The Japanese publishers' sites, as they answer: a series found by
    /// its Japanese name (`ONLINE_JAPANESE`, with `ONLINE_QUERY` set) on
    /// each that has it, its free episodes, a page list, and one picture,
    /// put back as its reader does (saved in `ONLINE_SAVE`, a folder).
    #[test]
    #[ignore = "network"]
    fn live_japanese() {
        let (Some(_), Ok(name)) = (
            std::env::var_os("ONLINE_QUERY"),
            std::env::var("ONLINE_JAPANESE"),
        ) else {
            return;
        };
        let rt = tokio::runtime::Runtime::new().unwrap();
        let http = reqwest::Client::new();
        for site in JAPANESE_SITES {
            let found = rt.block_on(find(&http, site, None, std::slice::from_ref(&name), false));
            let series = match found {
                Ok(Some(s)) => s,
                other => {
                    println!("{}: {:?}", site.name(), other.map(|_| ()));
                    continue;
                }
            };
            println!("{}: {} ({:?})", site.name(), series.path, series.titles);
            let list = rt.block_on(chapters(&http, &series)).unwrap();
            let shown: Vec<String> = (list.iter().take(8))
                .map(|c| format!("{} {:?}", c.number.as_deref().unwrap_or("-"), c.title))
                .collect();
            println!("  {} free: {shown:?}", list.len());
            let Some(c) = list.first() else { continue };
            let (urls, referer) = rt.block_on(pages(&http, &c.id)).unwrap();
            println!("  episode {:?}: {} pages", c.number, urls.len());
            let bytes = rt.block_on(picture(&http, &urls[0], &referer)).unwrap();
            if let Ok(dir) = std::env::var("ONLINE_SAVE") {
                let name = format!("{}.jpg", site.prefix().trim_end_matches(':'));
                std::fs::write(std::path::Path::new(&dir).join(name), &bytes).unwrap();
            }
        }
    }

    /// The publishers' own sites, as they answer: a series found by its
    /// name (`ONLINE_MANGAPLUS`, `ONLINE_WEBTOON`, `ONLINE_VIZ`,
    /// `ONLINE_KODANSHA`, `ONLINE_OMOI`, `ONLINE_TAPPYTOON`, `ONLINE_MANTA`,
    /// `ONLINE_MANGAUP`; with
    /// `ONLINE_QUERY` set, which lets tests reach the real sites), its
    /// chapters, a chapter's page list, and one picture, undone as its
    /// reader does (saved in `ONLINE_SAVE`, a folder, to look at).
    #[test]
    #[ignore = "network"]
    fn live_publishers() {
        if std::env::var_os("ONLINE_QUERY").is_none() {
            return;
        }
        let rt = tokio::runtime::Runtime::new().unwrap();
        let http = reqwest::Client::new();
        for (site, var) in [
            (Site::MangaPlus, "ONLINE_MANGAPLUS"),
            (Site::Webtoon, "ONLINE_WEBTOON"),
            (Site::Viz, "ONLINE_VIZ"),
            (Site::Kodansha, "ONLINE_KODANSHA"),
            (Site::Omoi, "ONLINE_OMOI"),
            (Site::Tappytoon, "ONLINE_TAPPYTOON"),
            (Site::Manta, "ONLINE_MANTA"),
            (Site::MangaUp, "ONLINE_MANGAUP"),
        ] {
            let Ok(name) = std::env::var(var) else {
                continue;
            };
            let found = rt.block_on(find(
                &http,
                site,
                None,
                std::slice::from_ref(&name),
                std::env::var_os("ONLINE_ADULT").is_some(),
            ));
            let series = match found {
                Ok(Some(s)) => s,
                other => panic!("{}: {other:?}", site.name()),
            };
            println!("{}: {} ({:?})", site.name(), series.path, series.titles);
            let list = rt.block_on(chapters(&http, &series)).unwrap();
            let shown: Vec<String> = list
                .iter()
                .map(|c| {
                    format!(
                        "{} {:?}",
                        c.number.as_deref().unwrap_or("-"),
                        c.title.as_deref().unwrap_or("")
                    )
                })
                .collect();
            println!(
                "  {} chapters: {:?}",
                list.len(),
                &shown[..shown.len().min(8)]
            );
            let c = list.first().expect("a chapter");
            let (urls, referer) = rt.block_on(pages(&http, &c.id)).unwrap();
            println!("  chapter {:?}: {} pages", c.number, urls.len());
            // (VIZ's first page is a blank one.)
            let n = usize::from(site == Site::Viz).min(urls.len() - 1);
            let bytes = rt.block_on(picture(&http, &urls[n], &referer)).unwrap();
            let img = image::load_from_memory(&bytes).unwrap();
            println!(
                "  page {}: {} bytes, {:?}, {}x{}",
                n + 1,
                bytes.len(),
                super::super::pages::mime(&bytes),
                img.width(),
                img.height()
            );
            if let Ok(dir) = std::env::var("ONLINE_SAVE") {
                let name = format!("{}.jpg", site.prefix().trim_end_matches(':'));
                std::fs::write(std::path::Path::new(&dir).join(name), &bytes).unwrap();
            }
        }
    }
}
