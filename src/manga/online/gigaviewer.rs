//! The GigaViewer sites (Hatena's platform: Shonen Jump+, Tonari no Young
//! Jump, Comic Days, Sunday Webry and the others below), in Japanese:
//! the episodes each lets you read free now, without signing in (what's
//! bought with points, or for its members, isn't listed). Each is
//! searched through its own GraphQL API, its episodes listed by its
//! viewer's, and an episode's pages read from its page. Their reader
//! shuffles some pages' tiles in a fixed way (a 4×4 grid, each tile at
//! its mirror across the diagonal; the grid from the picture's size, with
//! nothing secret), undone here as it does.
//!
//! How the sites are asked follows Mihon's extensions (keiyoushi's
//! extensions-source, `lib-multisrc/gigaviewer` and the `ja/` sites on it,
//! Apache-2.0).

use std::sync::LazyLock;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use image::{ImageBuffer, Pixel};
use regex::Regex;

use super::{Series, Site, japanese, with_how};
use crate::mangadex::Chapter;
use crate::net::Throttle;

/// A GigaViewer site: its name, address, and what its chapters' IDs
/// start with.
pub struct Giga {
    pub name: &'static str,
    pub host: &'static str,
    pub prefix: &'static str,
    /// It lists an episode that's closed as free; only its missing status
    /// says it isn't (Comic Zenon).
    closed_without_status: bool,
}

const fn giga(name: &'static str, host: &'static str, prefix: &'static str) -> Giga {
    Giga {
        name,
        host,
        prefix,
        closed_without_status: false,
    }
}

/// The sites, those with the most first.
pub const GIGAS: [Giga; COUNT] = [
    giga("Shonen Jump+", "shonenjumpplus.com", "gv-sjp:"),
    giga("Tonari no Young Jump", "tonarinoyj.jp", "gv-tyj:"),
    giga("Comic Days", "comic-days.com", "gv-days:"),
    giga("Sunday Webry", "www.sunday-webry.com", "gv-webry:"),
    giga("Comic Action", "comic-action.com", "gv-action:"),
    giga("Comic Gardo", "comic-gardo.com", "gv-gardo:"),
    Giga {
        closed_without_status: true,
        ..giga("Comic Zenon", "comic-zenon.com", "gv-zenon:")
    },
    giga("Kurage Bunch", "kuragebunch.com", "gv-kurage:"),
    giga("MAGCOMI", "magcomi.com", "gv-magcomi:"),
    giga("Comic Border", "comicborder.com", "gv-border:"),
    giga("Comic Earth Star", "comic-earthstar.com", "gv-earthstar:"),
    giga("Comic Trail", "comic-trail.com", "gv-trail:"),
    giga("Comic Y-OURs", "comic-y-ours.com", "gv-yours:"),
    giga("Comic Ogyaaa", "comic-ogyaaa.com", "gv-ogyaaa:"),
    giga("Comic Seasons", "comic-seasons.com", "gv-seasons:"),
    giga("Ichicomi", "ichicomi.com", "gv-ichicomi:"),
    giga("Manga Time Square", "mangatime-square.com", "gv-mts:"),
    giga("Feel Web", "feelweb.jp", "gv-feelweb:"),
    giga("Our Feel", "ourfeel.jp", "gv-ourfeel:"),
];
pub const COUNT: usize = 19;

/// Each asked spaced on its own.
pub static THROTTLES: [Throttle; COUNT] =
    [const { Throttle::new(Duration::from_millis(500)) }; COUNT];

/// The sites, as `Site`s.
pub const SITES: [Site; COUNT] = {
    let mut s = [Site::Giga(0); COUNT];
    let mut i = 0;
    while i < COUNT {
        s[i] = Site::Giga(i as u8);
        i += 1;
    }
    s
};

/// Where its API is asked.
pub const GRAPHQL: &str = "/graphql";

/// A search of its series, as its GraphQL API is asked (JSON).
pub fn search_body(query: &str) -> Vec<u8> {
    serde_json::json!({
        "operationName": "Search",
        "query": "query Search($keyword: String!) { searchSeries(keyword: $keyword) { \
                  edges { node { databaseId title firstEpisode { permalink } } } } }",
        "variables": {"keyword": query},
    })
    .to_string()
    .into_bytes()
}

/// Its search's series: those with an episode (not volumes only); each's
/// ID its path.
pub fn search(site: Site, body: &str) -> Vec<Series> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(body) else {
        return Vec::new();
    };
    (v["data"]["searchSeries"]["edges"].as_array().into_iter())
        .flatten()
        .filter_map(|e| {
            let node = &e["node"];
            node["firstEpisode"]["permalink"].as_str()?;
            Some(Series {
                site,
                path: node["databaseId"].as_str()?.to_owned(),
                titles: vec![node["title"].as_str()?.trim().to_owned()],
                official: true,
            })
        })
        .collect()
}

/// Where a series' episodes are listed, newest first, from `offset` on.
pub fn episodes_path(series: &str, offset: usize) -> String {
    format!(
        "/api/viewer/pagination_readable_products?type=episode&aggregate_id={series}\
         &sort_order=desc&offset={offset}"
    )
}

/// An episode as listed: its ID, title, and when it went up.
pub type Episode = (String, String, Option<String>);

/// One page of a series' episodes: how many it has, and those free to
/// read now.
pub fn episodes(site: Site, body: &str) -> Result<(usize, Vec<Episode>)> {
    let Site::Giga(i) = site else {
        bail!("not a GigaViewer site");
    };
    let strict = GIGAS[usize::from(i)].closed_without_status;
    let v: serde_json::Value = serde_json::from_str(body)
        .with_context(|| format!("{}'s episodes weren't readable", site.name()))?;
    let Some(list) = v.as_array() else {
        bail!("{}'s episodes weren't readable", site.name());
    };
    let free = list
        .iter()
        .filter(|e| {
            let info = &e["purchase_info"];
            info["can_read"].as_bool() == Some(true)
                && info["unavailable"].as_bool() != Some(true)
                && !(strict && e["status"].is_null())
        })
        .filter_map(|e| {
            Some((
                e["readable_product_id"].as_str()?.to_owned(),
                e["title"].as_str()?.trim().to_owned(),
                e["display_open_at"].as_str().map(str::to_owned),
            ))
        })
        .collect();
    Ok((list.len(), free))
}

/// A series' episodes (as `episodes` read them, every page, newest
/// first) as chapters, oldest first: those numbered (a part of one
/// numbered after it: 12, 12.1).
pub fn chapters(site: Site, titles: &[String], found: Vec<Episode>) -> Vec<Chapter> {
    let numbered: Vec<_> = found
        .into_iter()
        .rev()
        .filter_map(|(id, title, at)| Some((japanese::number(&title)?, id, title, at)))
        .collect();
    let numbers = japanese::apart(&numbered.iter().map(|e| e.0).collect::<Vec<_>>());
    numbered
        .into_iter()
        .zip(numbers)
        .map(|((_, id, title, at), n)| Chapter {
            id: format!("{}{id}", site.prefix()),
            number: Some(japanese::shown(n)),
            title: japanese::subtitle(&title, titles),
            lang: "ja".into(),
            published: at,
            group: Some(format!("{} · official", site.name())),
            ..Default::default()
        })
        .collect()
}

/// An episode's page on its site.
pub fn episode_path(id: &str) -> String {
    format!("/episode/{id}")
}

/// An attribute's text as it was ("&quot;" a quote, "&#39;" an
/// apostrophe…).
fn attribute(s: &str) -> String {
    static ENTITY: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"&(#x[0-9a-fA-F]+|#[0-9]+|[a-z]+);").unwrap());
    ENTITY
        .replace_all(s, |c: &regex::Captures| {
            let e = &c[1];
            let ch = if let Some(hex) = e.strip_prefix("#x") {
                u32::from_str_radix(hex, 16).ok().and_then(char::from_u32)
            } else if let Some(dec) = e.strip_prefix('#') {
                dec.parse().ok().and_then(char::from_u32)
            } else {
                match e {
                    "quot" => Some('"'),
                    "amp" => Some('&'),
                    "lt" => Some('<'),
                    "gt" => Some('>'),
                    "apos" => Some('\''),
                    _ => None,
                }
            };
            ch.map_or_else(|| c[0].to_owned(), String::from)
        })
        .into_owned()
}

/// An episode's pictures from its page (the reader's own data in it),
/// each shuffled one noted so; none if it isn't free to read now.
pub fn pages(site: Site, html: &str) -> Result<Vec<String>> {
    static DATA: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"<script[^>]*\bid="episode-json"[^>]*\bdata-value="([^"]*)""#).unwrap()
    });
    let Some(c) = DATA.captures(html) else {
        bail!("{}'s page for it has no pages", site.name());
    };
    let v: serde_json::Value = serde_json::from_str(&attribute(&c[1]))
        .with_context(|| format!("{}'s page for it wasn't readable", site.name()))?;
    let product = &v["readableProduct"];
    let structure = &product["pageStructure"];
    let open = product["isPublic"].as_bool() != Some(false) || product["hasPurchased"] == true;
    if !open || structure.is_null() {
        bail!("{} doesn't let this episode be read free now", site.name());
    }
    let shuffled = structure["choJuGiga"].as_str() == Some("baku");
    Ok((structure["pages"].as_array().into_iter())
        .flatten()
        .filter(|p| p["type"].as_str() == Some("main"))
        .filter_map(|p| p["src"].as_str())
        .map(|src| {
            if shuffled {
                with_how(src, &[("gv", "1".to_owned())])
            } else {
                src.to_owned()
            }
        })
        .collect())
}

/// Tiles across and down.
const DIVIDE: u32 = 4;
/// A tile's sides are a multiple of this.
const MULTIPLE: u32 = 8;

/// A shuffled page put back as its reader does (as a JPEG).
pub fn unscramble(bytes: &[u8]) -> Result<Vec<u8>> {
    let img = image::load_from_memory(bytes).context("the page isn't a picture")?;
    let mut out = Vec::new();
    let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 92);
    match img {
        image::DynamicImage::ImageLuma8(g) => rearrange(&g).write_with_encoder(encoder),
        other => rearrange(&other.to_rgb8()).write_with_encoder(encoder),
    }
    .context("couldn't make the page's picture")?;
    Ok(out)
}

/// Each tile of the 4×4 grid to its mirror across the diagonal (the
/// edges past the grid as they are). Done twice, it's as it was.
pub fn rearrange<P: Pixel<Subpixel = u8> + 'static>(
    img: &ImageBuffer<P, Vec<u8>>,
) -> ImageBuffer<P, Vec<u8>> {
    let (w, h) = img.dimensions();
    let cw = w / (DIVIDE * MULTIPLE) * MULTIPLE;
    let ch = h / (DIVIDE * MULTIPLE) * MULTIPLE;
    let mut out = img.clone();
    if cw == 0 || ch == 0 {
        return out;
    }
    for e in 0..DIVIDE * DIVIDE {
        let (col, row) = (e % DIVIDE, e / DIVIDE);
        let tile = image::imageops::crop_imm(img, col * cw, row * ch, cw, ch).to_image();
        image::imageops::replace(&mut out, &tile, i64::from(row * cw), i64::from(col * ch));
    }
    out
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A page whose 16 tiles are each its own grey, and the edges past
    /// the grid white; and it shuffled as the sites serve it.
    pub fn shuffled() -> (image::GrayImage, image::GrayImage) {
        // 4 tiles of 16×24 across and down, and 5 pixels more each way.
        let page = image::GrayImage::from_fn(69, 101, |x, y| {
            if x >= 64 || y >= 96 {
                image::Luma([255])
            } else {
                image::Luma([((y / 24) * 4 + x / 16) as u8 * 15])
            }
        });
        let shuffled = rearrange(&page);
        (page, shuffled)
    }

    #[test]
    fn unshuffles_as_its_reader_does() {
        let (page, shuffled) = shuffled();
        assert_ne!(page, shuffled);
        assert_eq!(
            shuffled.get_pixel(16, 0)[0],
            4 * 15,
            "tile (1,0) holds (0,1)'s"
        );
        assert_eq!(rearrange(&shuffled), page);
        let mut png = std::io::Cursor::new(Vec::new());
        shuffled
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        let jpeg = unscramble(&png.into_inner()).unwrap();
        let back = image::load_from_memory(&jpeg).unwrap().to_luma8();
        for (x, y) in [(8, 12), (40, 60), (56, 84), (66, 99)] {
            let (a, b) = (back.get_pixel(x, y)[0], page.get_pixel(x, y)[0]);
            assert!(a.abs_diff(b) < 6, "at {x},{y}: {a} for {b}");
        }
    }

    #[test]
    fn reads_an_episode_page() {
        let site = Site::Giga(0);
        let data = serde_json::json!({"readableProduct": {"isPublic": true, "hasPurchased": false,
        "pageStructure": {"choJuGiga": "baku", "pages": [
            {"type": "other"},
            {"type": "main", "src": "https://cdn.example/1.jpg"},
            {"type": "main", "src": "https://cdn.example/2.jpg"},
        ]}}})
        .to_string()
        .replace('&', "&amp;")
        .replace('"', "&quot;");
        let html =
            format!(r#"<script id="episode-json" type="text/json" data-value="{data}"></script>"#);
        assert_eq!(
            pages(site, &html).unwrap(),
            [
                "https://cdn.example/1.jpg#gv=1",
                "https://cdn.example/2.jpg#gv=1"
            ]
        );
        let closed = r#"<script id="episode-json" data-value="{&quot;readableProduct&quot;:{&quot;isPublic&quot;:false,&quot;pageStructure&quot;:null}}"></script>"#;
        assert_eq!(
            pages(site, closed).unwrap_err().to_string(),
            "Shonen Jump+ doesn't let this episode be read free now"
        );
        assert_eq!(attribute("a&#39;b&#x27;c&lt;"), "a'b'c<");
    }
}
