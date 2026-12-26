//! Public-domain novels from Project Gutenberg, in English: a novel found
//! by its names in Gutenberg's own catalogue (the CSV it publishes for
//! programs, read once a day at most; its search pages are closed to
//! programs by its robots.txt), its book read as chapters (the book's HTML,
//! split at its chapter headings), each made a small EPUB as Novel
//! Phoenix's chapters are (`super::webnovel`). Only asked for a novel old
//! enough to be in the public domain (`public_domain`), so a newer novel
//! that shares an old book's name isn't taken for it.

use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use regex::Regex;

use super::webnovel::Text;
use crate::mangadex::Chapter;
use crate::net::Throttle;

/// What its chapters' IDs start with ("pg:8868/3": book 8868's third).
pub const PREFIX: &str = "pg:";
pub const NAME: &str = "Project Gutenberg";

static ASKED: Throttle = Throttle::new(Duration::from_millis(1000));

/// A stand-in for the site, for tests.
#[cfg_attr(not(test), allow(dead_code))]
pub static BASE: Mutex<Option<String>> = Mutex::new(None);

fn base() -> String {
    #[cfg(test)]
    {
        if let Some(b) = BASE.lock().unwrap().clone() {
            return b;
        }
        if std::env::var_os("GUTENBERG_QUERY").is_none() {
            return "http://127.0.0.1:9".to_owned();
        }
    }
    "https://www.gutenberg.org".to_owned()
}

/// Whether a novel first published in `year` is in the public domain in
/// the United States, where Gutenberg is: published 95 years ago or more
/// (on 1 January 2026, those of 1930 and before). A novel with no year
/// isn't guessed to be.
pub fn public_domain(year: Option<i32>) -> bool {
    use chrono::Datelike;
    year.is_some_and(|y| y > 0 && y <= chrono::Utc::now().year() - 96)
}

/// Whether a chapter's from here.
pub fn is_chapter(id: &str) -> bool {
    id.starts_with(PREFIX)
}

/// A chapter's book and its place in it ("pg:8868/3": 8868, 3).
fn parse(id: &str) -> Option<(u32, usize)> {
    let (book, part) = id.strip_prefix(PREFIX)?.split_once('/')?;
    Some((book.parse().ok()?, part.parse().ok()?))
}

/// A chapter's book's page on the site.
pub fn web(id: &str) -> Option<String> {
    let (book, _) = parse(id)?;
    Some(format!("{}/ebooks/{book}", base()))
}

/// A file of the site, as a browser asks for it.
async fn get(http: &reqwest::Client, path: &str) -> Result<reqwest::Response> {
    ASKED.wait().await;
    let base = base();
    let resp = http
        .get(format!("{base}{path}"))
        .header(reqwest::header::USER_AGENT, crate::ddl::AGENT)
        .timeout(Duration::from_secs(60))
        .send()
        .await
        .with_context(|| format!("couldn't reach {NAME}"))?;
    let status = resp.status();
    if !status.is_success() {
        bail!("{NAME} returned HTTP {status}");
    }
    Ok(resp)
}

/// A name, plainly: lowercase, words only ("The Lamp-Lighter" is "the
/// lamp lighter").
pub(super) fn plainly(s: &str) -> String {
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

/// A book of the catalogue: its number, and its title plainly, whole and
/// without its subtitle (what follows its first colon, semicolon, line or
/// bracket).
#[derive(Clone, Debug, PartialEq)]
struct Book {
    number: u32,
    title: String,
    short: String,
}

/// The catalogue's rows (its CSV: quoted fields, quotes doubled, lines
/// inside quotes kept).
fn rows(csv: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = csv.chars().peekable();
    while let Some(c) = chars.next() {
        match (quoted, c) {
            (true, '"') if chars.peek() == Some(&'"') => {
                chars.next();
                field.push('"');
            }
            (true, '"') => quoted = false,
            (true, c) => field.push(c),
            (false, '"') => quoted = true,
            (false, ',') => row.push(std::mem::take(&mut field)),
            (false, '\r') => {}
            (false, '\n') => {
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
            }
            (false, c) => field.push(c),
        }
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    rows
}

/// The catalogue's English books (texts only: not its audio books).
fn catalogue(csv: &str) -> Result<Vec<Book>> {
    let mut rows = rows(csv).into_iter();
    let header = rows.next().context("the catalogue was empty")?;
    let column = |name: &str| {
        header
            .iter()
            .position(|h| h.trim() == name)
            .with_context(|| format!("the catalogue has no {name}"))
    };
    let (number, kind, title, language) = (
        column("Text#")?,
        column("Type")?,
        column("Title")?,
        column("Language")?,
    );
    let at = |row: &[String], i: usize| row.get(i).map_or("", |s| s.as_str()).to_owned();
    Ok(rows
        .filter(|r| at(r, kind) == "Text")
        .filter(|r| at(r, language).split(';').any(|l| l.trim() == "en"))
        .filter_map(|r| {
            let whole = at(&r, title);
            let cut = whole
                .find([':', ';', '\n', '(', '['])
                .unwrap_or(whole.len());
            Some(Book {
                number: at(&r, number).trim().parse().ok()?,
                title: plainly(&whole),
                short: plainly(&whole[..cut]),
            })
        })
        .collect())
}

/// The catalogue, read once a day at most (it's a few megabytes; it
/// changes about once a month).
static CATALOGUE: Mutex<Option<(Instant, Arc<Vec<Book>>)>> = Mutex::new(None);

async fn books(http: &reqwest::Client) -> Result<Arc<Vec<Book>>> {
    if let Some((at, books)) = CATALOGUE.lock().unwrap().clone()
        && at.elapsed() < Duration::from_secs(24 * 3600)
    {
        return Ok(books);
    }
    let packed = get(http, "/cache/epub/feeds/pg_catalog.csv.gz")
        .await?
        .bytes()
        .await
        .with_context(|| format!("couldn't load {NAME}'s catalogue"))?;
    let mut csv = String::new();
    std::io::Read::read_to_string(&mut flate2::read::GzDecoder::new(&packed[..]), &mut csv)
        .with_context(|| format!("couldn't read {NAME}'s catalogue"))?;
    let books = Arc::new(catalogue(&csv)?);
    *CATALOGUE.lock().unwrap() = Some((Instant::now(), books.clone()));
    Ok(books)
}

/// The book named one of `names` (in Latin letters): titled as one of them,
/// else as one without its subtitle ("Ink Road" for "Ink Road; or, The Long
/// Way"). Of several (other editions, other translations), the first
/// Gutenberg published.
fn pick(books: &[Book], names: &[String]) -> Option<u32> {
    let latin = |n: &&String| {
        n.chars()
            .filter(|c| c.is_alphabetic())
            .all(|c| c.is_ascii() || ('\u{c0}'..='\u{24f}').contains(&c))
    };
    let wanted: Vec<String> = (names.iter().filter(latin))
        .map(|n| plainly(n))
        .filter(|n| n.len() >= 3)
        .collect();
    let first =
        |by: &dyn Fn(&Book) -> bool| (books.iter()).filter(|b| by(b)).map(|b| b.number).min();
    first(&|b| wanted.contains(&b.title)).or_else(|| first(&|b| wanted.contains(&b.short)))
}

/// The novel's book there, by its `names`.
pub async fn find(http: &reqwest::Client, names: &[String]) -> Result<Option<u32>> {
    Ok(pick(&books(http).await?, names))
}

/// A book's chapters: its parts between Gutenberg's own lines at its start
/// and end, cut at its chapter headings (its second-level ones; its third,
/// when it has fewer than two of those), each with its heading and its
/// paragraphs. A part with no paragraphs (a table of contents, a title
/// page) is left out.
fn parts(html: &str) -> Vec<Text> {
    static START: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"\*\*\*\s*START OF (?:THE|THIS) PROJECT GUTENBERG[^*]*\*\*\*").unwrap()
    });
    static END: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\*\*\*\s*END OF (?:THE|THIS) PROJECT GUTENBERG").unwrap());
    static PARAGRAPH: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?s)<p(?:\s[^>]*)?>(.*?)</p>").unwrap());
    let from = START.find(html).map_or(0, |m| m.end());
    let to = END.find_at(html, from).map_or(html.len(), |m| m.start());
    let book = &html[from..to];
    let heading =
        |level: u8| Regex::new(&format!(r"(?is)<h{level}[^>]*>(.*?)</h{level}>")).unwrap();
    let h2 = heading(2);
    let h = if h2.find_iter(book).count() >= 2 {
        h2
    } else {
        heading(3)
    };
    let found: Vec<(usize, usize, String)> = h
        .captures_iter(book)
        .map(|c| {
            let m = c.get(0).unwrap();
            (m.start(), m.end(), text_of(&c[1]))
        })
        .collect();
    let mut out = Vec::new();
    for (i, (_, end, title)) in found.iter().enumerate() {
        let until = found.get(i + 1).map_or(book.len(), |n| n.0);
        let paragraphs: Vec<String> = PARAGRAPH
            .captures_iter(&book[*end..until])
            .map(|p| text_of(&p[1]))
            .filter(|p| !p.is_empty())
            .collect();
        if !paragraphs.is_empty() {
            out.push(Text {
                heading: Some(title.clone()).filter(|t| !t.is_empty()),
                paragraphs,
            });
        }
    }
    out
}

/// Text without its tags, its spaces tidied ("CHAPTER I.<br>The Lamp" is
/// "CHAPTER I. The Lamp"; "<i>always</i>." is "always.").
pub(super) fn text_of(html: &str) -> String {
    static BREAK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)<br[^>]*>").unwrap());
    static TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<[^>]*>").unwrap());
    let lines = BREAK.replace_all(html, " ");
    super::webnovel::unescape(&TAG.replace_all(&lines, ""))
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// The last book read, kept: its chapters are read one after another.
static READ: Mutex<Option<(u32, Arc<Vec<Text>>)>> = Mutex::new(None);

async fn book(http: &reqwest::Client, number: u32) -> Result<Arc<Vec<Text>>> {
    if let Some((n, parts)) = READ.lock().unwrap().clone()
        && n == number
    {
        return Ok(parts);
    }
    let html = get(
        http,
        &format!("/cache/epub/{number}/pg{number}-images.html"),
    )
    .await?
    .text()
    .await
    .with_context(|| format!("couldn't load the book from {NAME}"))?;
    let found = Arc::new(parts(&html));
    if found.is_empty() {
        bail!("this {NAME} book has no chapters to read");
    }
    *READ.lock().unwrap() = Some((number, found.clone()));
    Ok(found)
}

/// A book's chapters, in order (numbered from 1).
pub async fn chapters(http: &reqwest::Client, number: u32) -> Result<Vec<Chapter>> {
    let parts = book(http, number).await?;
    Ok(parts
        .iter()
        .enumerate()
        .map(|(i, t)| Chapter {
            id: format!("{PREFIX}{number}/{}", i + 1),
            number: Some((i + 1).to_string()),
            title: t.heading.clone(),
            lang: "en".into(),
            group: Some(NAME.into()),
            ..Default::default()
        })
        .collect())
}

/// A chapter's text.
pub async fn chapter_text(http: &reqwest::Client, id: &str) -> Result<Text> {
    let Some((number, part)) = parse(id) else {
        bail!("not a {NAME} chapter");
    };
    let parts = book(http, number).await?;
    part.checked_sub(1)
        .and_then(|i| parts.get(i))
        .cloned()
        .with_context(|| format!("this {NAME} book has no chapter {part}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_its_catalogue() {
        let csv = "Text#,Type,Issued,Title,Language,Authors,Subjects,LoCC,Bookshelves\r\n\
            12,Text,2004-01-01,\"Lamp Street; or, The Long Way\",en,\"Hollow, Ann, 1850-1920\",Fiction,PR,\r\n\
            40,Text,2010-05-05,\"Lamp Street\nA Play\",en,\"Hollow, Ann\",,,\r\n\
            7,Sound,2008-01-01,Lamp Street,en,,,,\r\n\
            9,Text,2001-01-01,Lamp Street,de,,,,\r\n\
            33,Text,2002-01-01,\"Night \"\"Tide\"\"\",en; fr,,,,\r\n";
        let books = catalogue(csv).unwrap();
        assert_eq!(
            books,
            [
                Book {
                    number: 12,
                    title: "lamp street or the long way".into(),
                    short: "lamp street".into()
                },
                Book {
                    number: 40,
                    title: "lamp street a play".into(),
                    short: "lamp street".into()
                },
                Book {
                    number: 33,
                    title: "night tide".into(),
                    short: "night tide".into()
                },
            ]
        );
        let names = |n: &[&str]| n.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>();
        // The first published of those without their subtitles.
        assert_eq!(pick(&books, &names(&["Lamp Street"])), Some(12));
        assert_eq!(
            pick(&books, &names(&["Lamp Street: A Play", "ランプ通り"])),
            Some(40)
        );
        assert_eq!(pick(&books, &names(&["Night Tide"])), Some(33));
        assert_eq!(pick(&books, &names(&["Lamp"])), None);
    }

    #[test]
    fn only_old_novels_are_looked_for() {
        assert!(public_domain(Some(1906)));
        assert!(public_domain(Some(1925)));
        assert!(!public_domain(Some(2012)));
        assert!(!public_domain(None));
    }

    #[test]
    fn reads_a_book_as_chapters() {
        // Cut down from a real book's page (its text made up).
        let html = r##"<html><body><section class="pg-boilerplate pgheader" id="pg-header">
            <h2 style="text-align:center">The Project Gutenberg eBook of Lamp Street</h2>
            <p>This eBook is for the use of anyone anywhere in the United States.</p>
            <div>*** START OF THE PROJECT GUTENBERG EBOOK LAMP STREET ***</div></section>
            <h1>LAMP STREET</h1><p class="center">by Ann Hollow</p>
            <hr><h2>Contents</h2><table><tr><td><a href="#chap01">CHAPTER I</a></td></tr></table>
            <div class="chapter"><h2><a id="chap01"></a>CHAPTER I.<br>The Lamp</h2>
            <p>The lamp was lit at dusk.</p>
            <p class="x">“It always is,” she said&mdash;<i>always</i>.</p></div>
            <div class="chapter"><h2>CHAPTER II.</h2><p>Morning came.</p></div>
            <section class="pg-boilerplate pgfooter" id="pg-footer">
            <div>*** END OF THE PROJECT GUTENBERG EBOOK LAMP STREET ***</div>
            <h2>Section 1. General Terms</h2><p>The license.</p></section></body></html>"##;
        let got = parts(html);
        assert_eq!(
            got,
            [
                Text {
                    heading: Some("CHAPTER I. The Lamp".into()),
                    paragraphs: vec![
                        "The lamp was lit at dusk.".into(),
                        "“It always is,” she said—always.".into()
                    ]
                },
                Text {
                    heading: Some("CHAPTER II.".into()),
                    paragraphs: vec!["Morning came.".into()]
                },
            ]
        );
        assert_eq!(parse("pg:8868/3"), Some((8868, 3)));
        assert_eq!(parse("pg:8868"), None);
    }

    /// Found in the catalogue, its book read and its chapters given, from
    /// a stand-in for the site.
    #[test]
    fn finds_and_reads_a_book() {
        let _net = crate::mock_http::mocked();
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                *BASE.lock().unwrap() = None;
                *CATALOGUE.lock().unwrap() = None;
                *READ.lock().unwrap() = None;
            }
        }
        let rt = tokio::runtime::Runtime::new().unwrap();
        let server = rt.block_on(crate::mock_http::mock(|req| match req.target.as_str() {
            "/cache/epub/feeds/pg_catalog.csv.gz" => {
                let csv = "Text#,Type,Issued,Title,Language,Authors\n\
                               61,Text,2004-01-01,Lamp Street,en,\"Hollow, Ann\"\n";
                let mut gz = flate2::write::GzEncoder::new(Vec::new(), Default::default());
                std::io::Write::write_all(&mut gz, csv.as_bytes()).unwrap();
                crate::mock_http::Resp::binary(200, gz.finish().unwrap())
            }
            "/cache/epub/61/pg61-images.html" => crate::mock_http::Resp::html(
                200,
                "*** START OF THE PROJECT GUTENBERG EBOOK LAMP STREET ***\
                     <h2>I</h2><p>One.</p><h2>II</h2><p>Two.</p>\
                     *** END OF THE PROJECT GUTENBERG EBOOK LAMP STREET ***",
            ),
            _ => crate::mock_http::Resp::html(404, "no"),
        }));
        *BASE.lock().unwrap() = Some(server);
        let _reset = Reset;
        let http = reqwest::Client::new();
        let names = vec!["Lamp Street".to_owned()];
        let found = rt.block_on(find(&http, &names)).unwrap();
        assert_eq!(found, Some(61));
        let list = rt.block_on(chapters(&http, 61)).unwrap();
        let ids: Vec<&str> = list.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["pg:61/1", "pg:61/2"]);
        assert_eq!(list[1].title.as_deref(), Some("II"));
        let t = rt.block_on(chapter_text(&http, "pg:61/2")).unwrap();
        assert_eq!(t.paragraphs, ["Two."]);
        assert!(rt.block_on(chapter_text(&http, "pg:61/3")).is_err());
        assert_eq!(
            super::super::webnovel::site_of("pg:61/1"),
            NAME,
            "read as a web novel's chapters are"
        );
    }

    /// The real site (`GUTENBERG_QUERY`: a book's title): found in the
    /// catalogue, its chapters listed, the first one's text read.
    #[test]
    #[ignore = "network"]
    fn live_site() {
        let Ok(query) = std::env::var("GUTENBERG_QUERY") else {
            return;
        };
        let rt = tokio::runtime::Runtime::new().unwrap();
        let http = reqwest::Client::new();
        let number = rt
            .block_on(find(&http, std::slice::from_ref(&query)))
            .unwrap()
            .expect("found");
        let list = rt.block_on(chapters(&http, number)).unwrap();
        println!(
            "{number}: {} chapters, the first {:?}, the last {:?}",
            list.len(),
            list.first().and_then(|c| c.title.clone()),
            list.last().and_then(|c| c.title.clone())
        );
        let t = rt.block_on(chapter_text(&http, &list[0].id)).unwrap();
        println!("{:?}: {} paragraphs", t.heading, t.paragraphs.len());
        assert!(list.len() > 1 && !t.paragraphs.is_empty());
    }
}
