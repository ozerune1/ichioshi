//! Web novels' chapters from Novel Phoenix (what NovelFire became): a
//! novel found by its names (its search's titles, matched strictly), its
//! chapters listed (a hundred to a page of its list), and a chapter's text
//! (its paragraphs; the site's lines about itself left out). A chapter is
//! made a small EPUB, read (and kept, when saved) as a novel's volumes are.
//! Asked politely (spaced); a browser check is left alone.
//!
//! The other sites a novel's chapters come from (Kakuyomu's, in Japanese;
//! Standard Ebooks' and Project Gutenberg's books, old enough to be
//! anyone's) are read the same way: what's here about a chapter
//! (`is_chapter`, `chapter_text`, `epub`, `site_of`) is any of theirs, and
//! `look` finds a novel on the first of them that has it.

use std::io::Write;
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use regex::Regex;

use crate::mangadex::Chapter;
use crate::net::Throttle;

/// What its chapters' IDs start with ("np:/novel/ink-road/chapter-12").
pub const PREFIX: &str = "np:";
pub const NAME: &str = "Novel Phoenix";

static ASKED: Throttle = Throttle::new(Duration::from_millis(400));

/// A stand-in for the site, for tests.
#[cfg_attr(not(test), allow(dead_code))]
pub static BASE: Mutex<Option<String>> = Mutex::new(None);

fn base() -> String {
    #[cfg(test)]
    {
        if let Some(b) = BASE.lock().unwrap().clone() {
            return b;
        }
        if std::env::var_os("ONLINE_QUERY").is_none() {
            return "http://127.0.0.1:9".to_owned();
        }
    }
    "https://novelphoenix.com".to_owned()
}

/// Whether a chapter's a web novel's (from any of the sites).
pub fn is_chapter(id: &str) -> bool {
    id.starts_with(PREFIX)
        || super::kakuyomu::is_chapter(id)
        || super::gutenberg::is_chapter(id)
        || super::standard_ebooks::is_chapter(id)
}

/// The site a web novel's chapter is from ("Novel Phoenix").
pub fn site_of(id: &str) -> &'static str {
    if super::kakuyomu::is_chapter(id) {
        super::kakuyomu::NAME
    } else if super::gutenberg::is_chapter(id) {
        super::gutenberg::NAME
    } else if super::standard_ebooks::is_chapter(id) {
        super::standard_ebooks::NAME
    } else {
        NAME
    }
}

/// The language a web novel's chapter is in ("en", "ja").
pub fn lang_of(id: &str) -> &'static str {
    if super::kakuyomu::is_chapter(id) {
        "ja"
    } else {
        "en"
    }
}

/// A chapter's page on its site.
pub fn web(id: &str) -> Option<String> {
    if super::kakuyomu::is_chapter(id) {
        return super::kakuyomu::web(id);
    }
    if super::gutenberg::is_chapter(id) {
        return super::gutenberg::web(id);
    }
    if super::standard_ebooks::is_chapter(id) {
        return super::standard_ebooks::web(id);
    }
    Some(format!("{}{}", base(), id.strip_prefix(PREFIX)?))
}

/// A page of a site (`site` its name), as a browser asks for it: spaced
/// by `throttle`; a browser check said so (and not got past).
pub(super) async fn page(
    http: &reqwest::Client,
    throttle: &Throttle,
    site: &str,
    url: &str,
    referer: &str,
) -> Result<String> {
    throttle.wait().await;
    let resp = http
        .get(url)
        .header(reqwest::header::USER_AGENT, crate::ddl::AGENT)
        .header(reqwest::header::REFERER, referer)
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .with_context(|| format!("couldn't reach {site}"))?;
    let status = resp.status();
    let challenged = resp.headers().contains_key("cf-mitigated");
    let body = resp
        .text()
        .await
        .with_context(|| format!("{site} didn't respond"))?;
    if challenged || body.contains("Just a moment...") || body.contains("cf-chl") {
        bail!("{site} asks for a browser check");
    }
    if !status.is_success() {
        bail!("{site} returned HTTP {status}");
    }
    Ok(body)
}

/// A page of the site, as a browser asks for it.
async fn get(http: &reqwest::Client, path_and_query: &str) -> Result<String> {
    let base = base();
    page(
        http,
        &ASKED,
        NAME,
        &format!("{base}{path_and_query}"),
        &format!("{base}/"),
    )
    .await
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

/// "&amp;" is "&", "&#8217;" is "’", and so on.
pub(super) fn unescape(s: &str) -> String {
    static ENTITY: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"&(#x[0-9a-fA-F]+|#\d+|[a-zA-Z]+);").unwrap());
    ENTITY
        .replace_all(s, |c: &regex::Captures| {
            let e = &c[1];
            let ch = if let Some(hex) = e.strip_prefix("#x") {
                u32::from_str_radix(hex, 16).ok().and_then(char::from_u32)
            } else if let Some(dec) = e.strip_prefix('#') {
                dec.parse().ok().and_then(char::from_u32)
            } else {
                match e {
                    "amp" => Some('&'),
                    "lt" => Some('<'),
                    "gt" => Some('>'),
                    "quot" => Some('"'),
                    "apos" => Some('\''),
                    "nbsp" => Some(' '),
                    "hellip" => Some('…'),
                    "mdash" => Some('—'),
                    "ndash" => Some('–'),
                    "lsquo" => Some('‘'),
                    "rsquo" => Some('’'),
                    "ldquo" => Some('“'),
                    "rdquo" => Some('”'),
                    _ => None,
                }
            };
            ch.map_or_else(|| c[0].to_owned(), |ch| ch.to_string())
        })
        .into_owned()
}

/// Text without its tags, its spaces tidied.
fn text_of(html: &str) -> String {
    static TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<[^>]*>").unwrap());
    unescape(&TAG.replace_all(html, " "))
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// The novel there: the first its search finds (by each of its names in
/// Latin letters, then their shortened forms) whose title is one of its
/// names; else one titled as a name shortened ("Ink Road" for "Ink Road:
/// The Long Way"), when its chapters are about as many as AniList counts
/// (`chapters`): not a side story of the same short name.
pub async fn find(
    http: &reqwest::Client,
    names: &[String],
    chapters: Option<u32>,
) -> Result<Option<String>> {
    let latin = |n: &&String| {
        n.chars()
            .filter(|c| c.is_alphabetic())
            .all(|c| c.is_ascii() || ('\u{c0}'..='\u{24f}').contains(&c))
    };
    let names: Vec<&String> = names.iter().filter(latin).collect();
    let wanted: Vec<String> = names.iter().map(|n| plainly(n)).collect();
    // A name's head: before its colon, dash or " - ".
    let head = |n: &str| -> Option<String> {
        let cut = n
            .find([':', '–', '—'])
            .into_iter()
            .chain(n.find(" - "))
            .min()?;
        Some(plainly(&n[..cut]))
    };
    let mut short: Vec<String> = Vec::new();
    for h in names.iter().filter_map(|n| head(n)) {
        if h.len() >= 3 && !wanted.contains(&h) && !short.contains(&h) {
            short.push(h);
        }
    }
    let near = |count: Option<u64>| match (chapters.filter(|n| *n > 0), count) {
        (Some(want), Some(have)) if have > 0 => {
            let r = have as f64 / f64::from(want);
            (0.6..=1.5).contains(&r)
        }
        _ => false,
    };
    let mut asked: Vec<String> = Vec::new();
    let mut by_short: Option<String> = None;
    for q in wanted.iter().take(3).chain(short.iter().take(2)) {
        if q.len() < 3 || asked.contains(q) {
            continue;
        }
        asked.push(q.clone());
        let query: String = url::form_urlencoded::byte_serialize(q.as_bytes()).collect();
        let body = get(http, &format!("/ajax/searchLive?keyword={query}")).await?;
        let found: serde_json::Value = serde_json::from_str(&body)
            .with_context(|| format!("{NAME} sent an unexpected response"))?;
        let items: Vec<&serde_json::Value> =
            found["data"].as_array().into_iter().flatten().collect();
        let title = |n: &serde_json::Value| n["title"].as_str().map(|t| plainly(&unescape(t)));
        if let Some(slug) = (items.iter())
            .find(|n| title(n).is_some_and(|t| wanted.contains(&t)))
            .and_then(|n| n["slug"].as_str())
        {
            return Ok(Some(slug.to_owned()));
        }
        if by_short.is_none() {
            by_short = (items.iter())
                .find(|n| {
                    title(n).is_some_and(|t| short.contains(&t))
                        && near(n["total_chapter"].as_u64())
                })
                .and_then(|n| n["slug"].as_str())
                .map(str::to_owned);
        }
    }
    Ok(by_short)
}

/// A page of a novel's chapter list: its chapters, and how many pages the
/// list has.
fn list_page(html: &str) -> (Vec<Chapter>, u32) {
    static ENTRY: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?s)<li[^>]*>\s*<a href="(/novel/[^"]+/chapter-[^"]+)"[^>]*>(.*?)</a>"#)
            .unwrap()
    });
    static NO: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?s)class="chapter-no"[^>]*>\s*(?:Ch(?:apter)?\.?)?\s*(\d+(?:\.\d+)?)"#)
            .unwrap()
    });
    static FROM_PATH: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"chapter-(\d+)(?:-(\d+))?$").unwrap());
    static TITLE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"(?s)class="chapter-title"[^>]*>(.*?)</"#).unwrap());
    static PAGE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"chapters\?page=(\d+)").unwrap());
    let chapters = ENTRY
        .captures_iter(html)
        .filter_map(|c| {
            let (path, inside) = (&c[1], &c[2]);
            let number = match NO.captures(inside) {
                Some(n) => n[1].to_owned(),
                None => {
                    let p = FROM_PATH.captures(path)?;
                    match p.get(2) {
                        Some(part) => format!("{}.{}", &p[1], part.as_str()),
                        None => p[1].to_owned(),
                    }
                }
            };
            let number = number.parse::<f64>().ok().map(|n| {
                if n.fract() == 0.0 {
                    format!("{n:.0}")
                } else {
                    format!("{n}")
                }
            })?;
            let title = TITLE
                .captures(inside)
                .map(|t| text_of(&t[1]))
                .filter(|t| !t.is_empty());
            // Its volume, when its title says ("Volume 1, Prologue").
            static VOLUME: LazyLock<Regex> =
                LazyLock::new(|| Regex::new(r"(?i)^\s*vol(?:ume|\.)?\s*(\d+)\b").unwrap());
            let volume = (title.as_deref())
                .and_then(|t| VOLUME.captures(t))
                .map(|v| v[1].trim_start_matches('0').to_owned())
                .filter(|v| !v.is_empty());
            Some(Chapter {
                id: format!("{PREFIX}{path}"),
                number: Some(number),
                volume,
                title,
                lang: "en".into(),
                group: Some(NAME.into()),
                ..Default::default()
            })
        })
        .collect();
    let pages = PAGE
        .captures_iter(html)
        .filter_map(|c| c[1].parse::<u32>().ok())
        .max()
        .unwrap_or(1);
    (chapters, pages)
}

/// A novel's chapters, in order (each number once).
pub async fn chapters(http: &reqwest::Client, slug: &str) -> Result<Vec<Chapter>> {
    let path = |page: u32| format!("/novel/{slug}/chapters?page={page}");
    let (mut all, pages) = list_page(&get(http, &path(1)).await?);
    // (A few thousand at most.)
    for page in 2..=pages.min(60) {
        all.extend(list_page(&get(http, &path(page)).await?).0);
    }
    let order = |c: &Chapter| c.number.as_deref().and_then(|n| n.parse::<f64>().ok());
    all.sort_by(|a, b| order(a).unwrap_or(0.0).total_cmp(&order(b).unwrap_or(0.0)));
    all.dedup_by(|a, b| a.number == b.number);
    Ok(all)
}

/// The sites a novel's chapters are looked for on, in order: Novel
/// Phoenix (in English); a Japanese novel's (`japanese`) own site too,
/// Kakuyomu (in Japanese): first when you read Japanese (`japanese_first`),
/// else after; a novel in the public domain (`public_domain`), its book
/// on Standard Ebooks and on Project Gutenberg before them all (the whole
/// book, published; Standard Ebooks' editions the more carefully made).
pub fn sites(japanese: bool, japanese_first: bool, public_domain: bool) -> Vec<&'static str> {
    let mut sites = vec![NAME];
    if japanese {
        sites.insert(usize::from(!japanese_first), super::kakuyomu::NAME);
    }
    if public_domain {
        sites.splice(0..0, [super::standard_ebooks::NAME, super::gutenberg::NAME]);
    }
    sites
}

/// A novel's chapters on the first of its `sites` that has it (found by
/// its `names`; `count` its chapters, as AniList counts them; see `sites`
/// for the rest). A site that
/// couldn't be read is said only when none had it.
pub async fn look(
    http: &reqwest::Client,
    names: &[String],
    count: Option<u32>,
    japanese: bool,
    japanese_first: bool,
    public_domain: bool,
) -> Result<Vec<Chapter>> {
    use super::{gutenberg, kakuyomu, standard_ebooks};
    let mut failed: Option<anyhow::Error> = None;
    for site in sites(japanese, japanese_first, public_domain) {
        let found = if site == standard_ebooks::NAME {
            match standard_ebooks::find(http, names).await {
                Ok(Some(book)) => standard_ebooks::chapters(http, &book).await,
                Ok(None) => Ok(Vec::new()),
                Err(e) => Err(e),
            }
        } else if site == gutenberg::NAME {
            match gutenberg::find(http, names).await {
                Ok(Some(book)) => gutenberg::chapters(http, book).await,
                Ok(None) => Ok(Vec::new()),
                Err(e) => Err(e),
            }
        } else if site == kakuyomu::NAME {
            match kakuyomu::find(http, names).await {
                Ok(Some(work)) => kakuyomu::chapters(http, &work).await,
                Ok(None) => Ok(Vec::new()),
                Err(e) => Err(e),
            }
        } else {
            match find(http, names, count).await {
                Ok(Some(slug)) => chapters(http, &slug).await,
                Ok(None) => Ok(Vec::new()),
                Err(e) => Err(e),
            }
        };
        match found {
            Ok(list) if !list.is_empty() => return Ok(list),
            Ok(_) => {}
            Err(e) => {
                tracing::info!("{site}: {e:#}");
                failed.get_or_insert(e);
            }
        }
    }
    failed.map_or(Ok(Vec::new()), Err)
}

/// A chapter's text: its heading, and its paragraphs.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Text {
    pub heading: Option<String>,
    pub paragraphs: Vec<String>,
}

/// A chapter page's text (what's in its content block).
fn text(html: &str) -> Text {
    static BLOCK: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"(?s)<div id="content"[^>]*>(.*?)</div>"#).unwrap());
    static HEADING: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?s)<h\d[^>]*>(.*?)</h\d>").unwrap());
    static PARAGRAPH: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?s)<p[^>]*>(.*?)</p>").unwrap());
    // Lines a site slips in about itself.
    static ABOUT_ITSELF: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)novel\s*(?:fire|phoenix)|(?:fire|phoenix)\s*\.\s*(?:net|com)").unwrap()
    });
    let Some(block) = BLOCK.captures(html) else {
        return Text::default();
    };
    let inside = &block[1];
    Text {
        heading: HEADING
            .captures(inside)
            .map(|h| text_of(&h[1]))
            .filter(|h| !h.is_empty()),
        paragraphs: PARAGRAPH
            .captures_iter(inside)
            .map(|p| text_of(&p[1]))
            .filter(|p| !p.is_empty() && !ABOUT_ITSELF.is_match(p))
            .collect(),
    }
}

/// A chapter's text, from its page (on whichever site it's from).
pub async fn chapter_text(http: &reqwest::Client, id: &str) -> Result<Text> {
    if super::kakuyomu::is_chapter(id) {
        return super::kakuyomu::chapter_text(http, id).await;
    }
    if super::gutenberg::is_chapter(id) {
        return super::gutenberg::chapter_text(http, id).await;
    }
    if super::standard_ebooks::is_chapter(id) {
        return super::standard_ebooks::chapter_text(http, id).await;
    }
    let Some(path) = id.strip_prefix(PREFIX) else {
        bail!("not a {NAME} chapter");
    };
    let t = text(&get(http, path).await?);
    if t.paragraphs.is_empty() {
        bail!("{NAME} shows no text for this");
    }
    Ok(t)
}

/// Text made fit for XHTML.
fn escaped(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// A chapter as an EPUB: `title` its name ("Chapter 12: The Road"), its
/// text its one part.
pub fn epub(series: &str, title: &str, id: &str, t: &Text) -> Result<Vec<u8>> {
    let mut body = String::new();
    body.push_str(&format!(
        "<h2>{}</h2>\n",
        escaped(t.heading.as_deref().unwrap_or(title))
    ));
    for p in &t.paragraphs {
        body.push_str(&format!("<p>{}</p>\n", escaped(p)));
    }
    let page = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!DOCTYPE html>\n<html \
         xmlns=\"http://www.w3.org/1999/xhtml\"><head><title>{t}</title></head><body>\n{body}</body></html>\n",
        t = escaped(title)
    );
    let nav = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!DOCTYPE html>\n<html \
         xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\"><head>\
         <title>{t}</title></head><body><nav epub:type=\"toc\"><ol><li><a \
         href=\"chapter.xhtml\">{t}</a></li></ol></nav></body></html>\n",
        t = escaped(title)
    );
    let opf = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<package xmlns=\"http://www.idpf.org/2007/opf\" \
         version=\"3.0\" unique-identifier=\"id\"><metadata \
         xmlns:dc=\"http://purl.org/dc/elements/1.1/\"><dc:identifier id=\"id\">{id}</dc:identifier>\
         <dc:title>{title}</dc:title><dc:creator>{series}</dc:creator><dc:language>{lang}</dc:language>\
         <dc:source>{source}</dc:source>\
         <meta property=\"dcterms:modified\">{when}</meta></metadata><manifest><item id=\"nav\" \
         href=\"nav.xhtml\" media-type=\"application/xhtml+xml\" properties=\"nav\"/><item \
         id=\"chapter\" href=\"chapter.xhtml\" media-type=\"application/xhtml+xml\"/></manifest>\
         <spine><itemref idref=\"chapter\"/></spine></package>\n",
        id = escaped(id),
        title = escaped(title),
        series = escaped(series),
        source = escaped(&web(id).unwrap_or_default()),
        lang = lang_of(id),
        when = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ"),
    );
    let container = "<?xml version=\"1.0\"?>\n<container version=\"1.0\" \
                     xmlns=\"urn:oasis:names:tc:opendocument:xmlns:container\"><rootfiles>\
                     <rootfile full-path=\"OEBPS/content.opf\" \
                     media-type=\"application/oebps-package+xml\"/></rootfiles></container>\n";
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let stored =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let deflated = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    // (The mimetype first, as it is: as EPUBs must start.)
    zip.start_file("mimetype", stored)?;
    zip.write_all(b"application/epub+zip")?;
    for (name, text) in [
        ("META-INF/container.xml", container.to_owned()),
        ("OEBPS/content.opf", opf),
        ("OEBPS/nav.xhtml", nav),
        ("OEBPS/chapter.xhtml", page),
    ] {
        zip.start_file(name, deflated)?;
        zip.write_all(text.as_bytes())?;
    }
    Ok(zip.finish().context("couldn't make the EPUB")?.into_inner())
}

/// What a chapter's called in its EPUB ("Chapter 12: The Road").
pub fn title_of(c: &Chapter) -> String {
    let n = c.number.as_deref().unwrap_or("?");
    match &c.title {
        Some(t) => format!("Chapter {n}: {t}"),
        None => format!("Chapter {n}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looks_on_the_right_sites_in_order() {
        use super::super::{gutenberg, kakuyomu, standard_ebooks};
        assert_eq!(sites(false, false, false), [NAME]);
        assert_eq!(sites(true, true, false), [kakuyomu::NAME, NAME]);
        assert_eq!(
            sites(true, false, true),
            [standard_ebooks::NAME, gutenberg::NAME, NAME, kakuyomu::NAME],
            "an old novel's book first, the more carefully made edition before the other"
        );
    }

    #[test]
    fn reads_its_pages() {
        let list = r#"<ul class="chapter-list"><li><a href="/novel/ink-road/chapter-1"><span class="chapter-no">Ch. 1</span><strong class="chapter-title">Volume 1 Prologue &amp; More</strong><time class="chapter-update">4 years ago</time></a></li><li><a href="/novel/ink-road/chapter-2-5"><strong class="chapter-title">An Aside</strong></a></li></ul>
            <a href="/novel/ink-road/chapters?page=2">2</a><a href="/novel/ink-road/chapters?page=3">3</a>"#;
        let (chapters, pages) = list_page(list);
        assert_eq!(pages, 3);
        let got: Vec<(&str, Option<&str>, Option<&str>)> = chapters
            .iter()
            .map(|c| (c.id.as_str(), c.number.as_deref(), c.title.as_deref()))
            .collect();
        assert_eq!(
            got,
            [
                (
                    "np:/novel/ink-road/chapter-1",
                    Some("1"),
                    Some("Volume 1 Prologue & More")
                ),
                (
                    "np:/novel/ink-road/chapter-2-5",
                    Some("2.5"),
                    Some("An Aside")
                ),
            ]
        );

        let page = r#"<div id="content" class="clearfix" data-chapter-id="9">
            <h4>Chapter 1 - The Lamp</h4> <p> The lamp was lit at dusk.
            </p><p>“It always is,” she said&hellip; <i>Always.</i></p>
            <p>Read the latest chapters at NovelPhoenix .com</p><p> </p></div><div class="ads">x</div>"#;
        let t = text(page);
        assert_eq!(t.heading.as_deref(), Some("Chapter 1 - The Lamp"));
        assert_eq!(
            t.paragraphs,
            [
                "The lamp was lit at dusk.",
                "“It always is,” she said… Always."
            ]
        );

        // Made an EPUB the reader reads.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Ink Road - Ch. 001.epub");
        let c = &chapters[0];
        std::fs::write(&path, epub("Ink Road", &title_of(c), &c.id, &t).unwrap()).unwrap();
        let book = crate::manga::epub::open(&path).unwrap();
        assert_eq!(
            book.title.as_deref(),
            Some("Chapter 1: Volume 1 Prologue & More")
        );
        assert_eq!(book.parts.len(), 1);
        let blocks = crate::manga::epub::blocks(&path, &book.parts[0].entry).unwrap();
        let text: Vec<String> = blocks
            .iter()
            .filter(|b| matches!(b, crate::manga::epub::Block::Para(_)))
            .map(crate::manga::epub::Block::text)
            .collect();
        assert_eq!(text, t.paragraphs);
    }

    /// Found by its name; by its name shortened only when its chapters
    /// are about as many as AniList counts (not a side story's).
    #[test]
    fn finds_a_novel_by_its_names() {
        let _net = crate::mock_http::mocked();
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                *BASE.lock().unwrap() = None;
            }
        }
        let rt = tokio::runtime::Runtime::new().unwrap();
        let server = rt.block_on(crate::mock_http::mock(|req| {
            let q = req.query()["keyword"].clone();
            let body = if q.starts_with("ink road") {
                r#"{"data":[{"title":"Ink Road (WN)","slug":"ink-road-wn","total_chapter":30},{"title":"Ink Road","slug":"ink-road","total_chapter":280}]}"#
            } else {
                r#"{"data":[]}"#
            };
            crate::mock_http::Resp::html(200, body)
        }));
        *BASE.lock().unwrap() = Some(server);
        let _reset = Reset;
        let http = reqwest::Client::new();
        let find = |names: &[&str], chapters: Option<u32>| {
            let names: Vec<String> = names.iter().map(|n| (*n).to_owned()).collect();
            rt.block_on(find(&http, &names, chapters)).unwrap()
        };
        assert_eq!(find(&["Ink Road"], None).as_deref(), Some("ink-road"));
        let long = ["Ink Road: The Long Way", "Sumi no Michi: Nagai Michi"];
        assert_eq!(find(&long, Some(300)).as_deref(), Some("ink-road"));
        // A side story of 50 chapters: not the 280 there.
        assert_eq!(find(&long, Some(50)), None);
        // Not counted: not guessed.
        assert_eq!(find(&long, None), None);
    }

    /// The real site (`ONLINE_QUERY`: a web novel's name): found, its
    /// chapters listed, the first one's text read (counts only).
    #[test]
    #[ignore = "network"]
    fn live_site() {
        let Ok(query) = std::env::var("ONLINE_QUERY") else {
            return;
        };
        let rt = tokio::runtime::Runtime::new().unwrap();
        let http = reqwest::Client::new();
        let slug = rt
            .block_on(find(
                &http,
                std::slice::from_ref(&query),
                std::env::var("ONLINE_CHAPTERS")
                    .ok()
                    .and_then(|n| n.parse().ok()),
            ))
            .unwrap()
            .expect("found");
        let list = rt.block_on(chapters(&http, &slug)).unwrap();
        println!(
            "{slug}: {} chapters, {:?} to {:?}; volumes said: {}, the last's {:?}",
            list.len(),
            list.first().and_then(|c| c.number.clone()),
            list.last().and_then(|c| c.number.clone()),
            list.iter().filter(|c| c.volume.is_some()).count(),
            list.iter().rev().find_map(|c| c.volume.clone())
        );
        let t = rt.block_on(chapter_text(&http, &list[0].id)).unwrap();
        println!(
            "chapter {:?}: {:?}, {} paragraphs",
            list[0].number,
            t.heading,
            t.paragraphs.len()
        );
        assert!(list.len() > 1 && t.paragraphs.len() > 5);
    }
}
