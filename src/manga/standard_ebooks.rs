//! Public-domain novels from Standard Ebooks, in English: carefully
//! produced editions of books old enough to be anyone's. A novel is found
//! by its names with the site's own search (open to everyone; its full
//! catalogue feeds are for its patrons, so they aren't used), its book's
//! chapters read from the book's table of contents (its body: not its
//! title page, colophon or notes), and each chapter's text from its own
//! page, read as it's opened, made a small EPUB as Novel Phoenix's
//! chapters are (`super::webnovel`). Only asked for a novel old enough to
//! be in the public domain (`super::gutenberg::public_domain`), as Project
//! Gutenberg is, and before it: its editions are the more careful.
//!
//! Its pages hide a link that bans whoever follows it (a trap for
//! crawlers): only a book's search results, table of contents and the
//! chapters it lists are ever asked for, a second apart.

use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use anyhow::{Result, bail};
use regex::Regex;

use super::gutenberg::{plainly, text_of};
use super::webnovel::Text;
use crate::mangadex::Chapter;
use crate::net::Throttle;

/// What its chapters' IDs start with ("se:ann-hollow/lamp-street/text/
/// chapter-3": the book at /ebooks/ann-hollow/lamp-street, its file
/// "chapter-3").
pub const PREFIX: &str = "se:";
pub const NAME: &str = "Standard Ebooks";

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
        if std::env::var_os("STANDARD_EBOOKS_QUERY").is_none() {
            return "http://127.0.0.1:9".to_owned();
        }
    }
    "https://standardebooks.org".to_owned()
}

/// How many of a novel's names are searched for, at most (each a request).
const SEARCHES: usize = 3;

/// Whether a chapter's from here.
pub fn is_chapter(id: &str) -> bool {
    id.starts_with(PREFIX)
}

/// A chapter's book and its file ("se:a/b/text/chapter-3": "a/b",
/// "chapter-3").
fn parse(id: &str) -> Option<(&str, &str)> {
    let (book, file) = id.strip_prefix(PREFIX)?.rsplit_once("/text/")?;
    let fine = |s: &str| {
        !s.is_empty()
            && !s.contains("..")
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '/' | '_' | '.'))
    };
    (fine(book) && fine(file) && !file.contains('/')).then_some((book, file))
}

/// A chapter's page on the site.
pub fn web(id: &str) -> Option<String> {
    let (book, file) = parse(id)?;
    Some(format!("{}/ebooks/{book}/text/{file}", base()))
}

/// A page of the site.
async fn get(http: &reqwest::Client, path_and_query: &str) -> Result<String> {
    let base = base();
    super::webnovel::page(
        http,
        &ASKED,
        NAME,
        &format!("{base}{path_and_query}"),
        &format!("{base}/ebooks"),
    )
    .await
}

/// A book found by the search: where it is ("ann-hollow/lamp-street", after
/// /ebooks/), and its title plainly, whole and without its subtitle.
#[derive(Clone, Debug, PartialEq)]
struct Found {
    book: String,
    title: String,
    short: String,
}

/// A search's books, in its order (the most relevant first). The books it
/// shows that aren't out yet (being made, wanted, or not yet in the
/// public domain: marked with a ribbon) are left out.
fn results(html: &str) -> Vec<Found> {
    static BOOK: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"<li typeof="schema:Book"([^>]*)>"#).unwrap());
    static ABOUT: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"\babout="/ebooks/([^"?#]+)""#).unwrap());
    static NAME_OF: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"(?s)<span property="schema:name">(.*?)</span>"#).unwrap());
    let starts: Vec<_> = BOOK.captures_iter(html).collect();
    let mut out = Vec::new();
    for (i, c) in starts.iter().enumerate() {
        let attrs = &c[1];
        if attrs.contains("ribbon") {
            continue;
        }
        let Some(book) = ABOUT.captures(attrs).map(|a| a[1].to_owned()) else {
            continue;
        };
        let from = c.get(0).unwrap().end();
        let until = starts
            .get(i + 1)
            .map_or(html.len(), |n| n.get(0).unwrap().start());
        let Some(name) = NAME_OF.captures(&html[from..until]) else {
            continue;
        };
        let whole = text_of(&name[1]);
        let cut = whole.find([':', ';', '(', '[']).unwrap_or(whole.len());
        out.push(Found {
            book,
            title: plainly(&whole),
            short: plainly(&whole[..cut]),
        });
    }
    out
}

/// The book of the search's that's named one of `wanted` (plainly): titled
/// as one of them, else as one without its subtitle; the most relevant.
fn pick(found: &[Found], wanted: &[String]) -> Option<String> {
    (found.iter().find(|f| wanted.contains(&f.title)))
        .or_else(|| found.iter().find(|f| wanted.contains(&f.short)))
        .map(|f| f.book.clone())
}

/// The novel's book there, by its `names` (those in Latin letters: the
/// site's books are in English).
pub async fn find(http: &reqwest::Client, names: &[String]) -> Result<Option<String>> {
    let latin = |n: &&String| {
        n.chars()
            .filter(|c| c.is_alphabetic())
            .all(|c| c.is_ascii() || ('\u{c0}'..='\u{24f}').contains(&c))
    };
    let mut wanted: Vec<String> = Vec::new();
    for n in names.iter().filter(latin).map(|n| plainly(n)) {
        if n.len() >= 3 && !wanted.contains(&n) {
            wanted.push(n);
        }
    }
    for q in wanted.iter().take(SEARCHES) {
        let query: String = url::form_urlencoded::byte_serialize(q.as_bytes()).collect();
        let found = results(&get(http, &format!("/ebooks?query={query}")).await?);
        if let Some(book) = pick(&found, &wanted) {
            return Ok(Some(book));
        }
    }
    Ok(None)
}

/// An `<a>`'s attribute.
fn attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let at = tag.find(&format!(" {name}=\""))? + name.len() + 3;
    Some(&tag[at..at + tag[at..].find('"')?])
}

/// The chapters a book's table of contents lists: each file of its body,
/// once, with its name there ("I", "II: The Lamp"). Its body starts where
/// its landmarks say ("bodymatter") and ends where its back matter does
/// (its notes, colophon, the site's licence); a heading that only holds
/// others (a part's "Book One") isn't a chapter of its own.
fn contents(html: &str) -> Vec<(String, String)> {
    static NAV: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?s)<nav\b([^>]*)>(.*?)</nav>").unwrap());
    static LINK: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?s)(<a\b[^>]*>)(.*?)</a>\s*(<ol)?").unwrap());
    let file = |tag: &str| {
        let href = attr(tag, "href")?.strip_prefix("text/")?;
        let file = href.split('#').next().unwrap_or(href);
        (!file.is_empty() && !file.contains('/')).then(|| file.to_owned())
    };
    let (mut toc, mut landmarks) = ("", "");
    for nav in NAV.captures_iter(html) {
        let kind = attr(&nav[1], "epub:type").unwrap_or("");
        let inside = nav.get(2).unwrap().as_str();
        if kind.split_whitespace().any(|k| k == "toc") {
            toc = inside;
        } else if kind.split_whitespace().any(|k| k == "landmarks") {
            landmarks = inside;
        }
    }
    let marked = |what: &str| {
        LINK.captures_iter(landmarks).find_map(|l| {
            let types = attr(&l[1], "epub:type")?;
            types
                .split_whitespace()
                .any(|t| t == what)
                .then(|| file(&l[1]))
                .flatten()
        })
    };
    let (start, end) = (marked("bodymatter"), marked("backmatter"));
    let back = ["endnotes", "colophon", "uncopyright", "loi", "imprint"];
    let mut out: Vec<(String, String)> = Vec::new();
    // (A body that starts at a file the contents don't list: all of it.)
    let mut begun = start.as_ref().is_none_or(|s| {
        !LINK
            .captures_iter(toc)
            .any(|l| file(&l[1]).as_ref() == Some(s))
    });
    for l in LINK.captures_iter(toc) {
        let Some(f) = file(&l[1]) else { continue };
        if Some(&f) == start.as_ref() {
            begun = true;
        }
        if Some(&f) == end.as_ref() || back.contains(&f.as_str()) {
            if begun && !out.is_empty() {
                break;
            }
            continue;
        }
        let holds_others = l.get(3).is_some();
        if !begun
            || holds_others
            || matches!(f.as_str(), "titlepage" | "halftitlepage")
            || out.iter().any(|(o, _)| *o == f)
        {
            continue;
        }
        out.push((f, text_of(&l[2])));
    }
    out
}

/// A book's chapters, in order (numbered from 1), from its table of
/// contents.
pub async fn chapters(http: &reqwest::Client, book: &str) -> Result<Vec<Chapter>> {
    let listed = contents(&get(http, &format!("/ebooks/{book}/text")).await?);
    Ok(listed
        .into_iter()
        .enumerate()
        .map(|(i, (file, name))| Chapter {
            id: format!("{PREFIX}{book}/text/{file}"),
            number: Some((i + 1).to_string()),
            title: Some(name).filter(|n| !n.is_empty()),
            lang: "en".into(),
            group: Some(NAME.into()),
            ..Default::default()
        })
        .collect())
}

/// A chapter page's text: what's in its `<main>` (not the site's header
/// or its links to the next chapter), its heading (with its subtitle:
/// "II: The Lamp"), its paragraphs, without the numbers that point to
/// its notes.
fn page_text(html: &str) -> Text {
    static MAIN: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?s)<main\b[^>]*>(.*?)</main>").unwrap());
    static NOTE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"(?s)<a\b[^>]*epub:type="noteref"[^>]*>.*?</a>"#).unwrap());
    static GROUP: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?s)<hgroup\b[^>]*>(.*?)</hgroup>").unwrap());
    static PART: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?s)<(h\d|p)\b[^>]*>(.*?)</(?:h\d|p)>").unwrap());
    static HEADING: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?s)<h(\d)\b[^>]*>(.*?)</h\d>").unwrap());
    static PARAGRAPH: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?s)<p(?:\s[^>]*)?>(.*?)</p>").unwrap());
    let inside = MAIN
        .captures(html)
        .map_or(html, |m| m.get(1).unwrap().as_str());
    let body = NOTE.replace_all(inside, "");
    let group = GROUP.captures(&body).map(|g| {
        let parts: Vec<String> = (PART.captures_iter(&g[1]))
            .map(|p| text_of(&p[2]))
            .filter(|p| !p.is_empty())
            .collect();
        (parts.join(": "), g.get(0).unwrap().range())
    });
    let (heading, body) = match group {
        Some((heading, at)) => (
            Some(heading),
            format!("{}{}", &body[..at.start], &body[at.end..]),
        ),
        None => (
            HEADING.captures(&body).map(|h| text_of(&h[2])),
            body.into_owned(),
        ),
    };
    Text {
        heading: heading.filter(|h| !h.is_empty()),
        paragraphs: PARAGRAPH
            .captures_iter(&body)
            .map(|p| text_of(&p[1]))
            .filter(|p| !p.is_empty())
            .collect(),
    }
}

/// A chapter's text, from its page.
pub async fn chapter_text(http: &reqwest::Client, id: &str) -> Result<Text> {
    let Some((book, file)) = parse(id) else {
        bail!("not a {NAME} chapter");
    };
    let t = page_text(&get(http, &format!("/ebooks/{book}/text/{file}")).await?);
    if t.paragraphs.is_empty() {
        bail!("{NAME} shows no text for this");
    }
    Ok(t)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Cut down from the site's search page (the book made up).
    const SEARCH: &str = r#"<main class="ebooks"><ol class="ebooks-list grid">
        <li typeof="schema:Book" about="/ebooks/ann-hollow/lamp-street-a-play" class="ribbon wanted">
            <div class="thumbnail-container" aria-hidden="true"><a href="/ebooks/ann-hollow/lamp-street-a-play" tabindex="-1" property="schema:url"><div class="placeholder-cover"></div></a></div>
            <p><a href="/ebooks/ann-hollow/lamp-street-a-play" property="schema:url"><span property="schema:name">Lamp Street</span></a></p>
        </li>
        <li typeof="schema:Book" about="/ebooks/ann-hollow/night-tide">
            <p><a href="/ebooks/ann-hollow/night-tide" property="schema:url"><span property="schema:name">Night Tide</span></a></p>
            <p class="author" typeof="schema:Person" property="schema:author" resource="/ebooks/ann-hollow"><a href="https://standardebooks.org/ebooks/ann-hollow" property="schema:url"><span property="schema:name">Ann Hollow</span></a></p>
        </li>
        <li typeof="schema:Book" about="/ebooks/ann-hollow/lamp-street/b-gray">
            <p><a href="/ebooks/ann-hollow/lamp-street/b-gray" property="schema:url"><span property="schema:name">Lamp Street; or, The Long Way</span></a></p>
        </li>
        </ol></main>"#;

    #[test]
    fn reads_its_search() {
        let found = results(SEARCH);
        assert_eq!(
            found,
            [
                Found {
                    book: "ann-hollow/night-tide".into(),
                    title: "night tide".into(),
                    short: "night tide".into()
                },
                Found {
                    book: "ann-hollow/lamp-street/b-gray".into(),
                    title: "lamp street or the long way".into(),
                    short: "lamp street".into()
                },
            ],
            "the book that isn't out yet left out; the author's name not a book"
        );
        let wanted = |n: &[&str]| n.iter().map(|n| plainly(n)).collect::<Vec<_>>();
        assert_eq!(
            pick(&found, &wanted(&["Lamp Street"])).as_deref(),
            Some("ann-hollow/lamp-street/b-gray"),
            "a translation's book is at its translator's"
        );
        assert_eq!(
            pick(&found, &wanted(&["Night Tide"])).as_deref(),
            Some("ann-hollow/night-tide")
        );
        assert_eq!(pick(&found, &wanted(&["Ann Hollow", "Tide"])), None);
    }

    /// Cut down from a real book's table of contents (its names made up).
    const CONTENTS: &str = r#"<html><body><header><a href="/honeypot" hidden="hidden">Following this link will ban your IP for 24 hours</a>
        <nav><ul><li><a href="/">Standard Ebooks</a></li><li><a href="/ebooks/ann-hollow/lamp-street">Back to ebook</a></li></ul></nav></header><main>
        <nav aria-labelledby="toc-title" id="toc" epub:type="toc">
            <h2 id="toc-title" epub:type="title">Table of Contents</h2>
            <ol>
                <li><a href="text/titlepage">Titlepage</a></li>
                <li><a href="text/imprint">Imprint</a></li>
                <li><a href="text/dedication">Dedication</a></li>
                <li><a href="text/part-1">Book <span epub:type="z3998:roman">I</span></a>
                    <ol>
                        <li><a href="text/chapter-1" epub:type="z3998:roman">I</a></li>
                        <li><a href="text/chapter-2"><span epub:type="z3998:roman">II</span>: The Lamp</a></li>
                    </ol>
                </li>
                <li><a href="text/chapter-3" epub:type="z3998:roman">III</a></li>
                <li><a href="text/chapter-3#verse">A Song</a></li>
                <li><a href="text/epilogue">Epilogue</a></li>
                <li><a href="text/endnotes">Endnotes</a></li>
                <li><a href="text/colophon">Colophon</a></li>
                <li><a href="text/uncopyright">Uncopyright</a></li>
            </ol>
        </nav>
        <nav aria-labelledby="landmarks-title" id="landmarks" epub:type="landmarks">
            <h2 id="landmarks-title" epub:type="title">Landmarks</h2>
            <ol>
                <li><a href="text/part-1" epub:type="bodymatter z3998:fiction">Lamp Street</a></li>
                <li><a href="text/endnotes" epub:type="backmatter endnotes">Endnotes</a></li>
            </ol>
        </nav></main></body></html>"#;

    #[test]
    fn lists_a_books_chapters() {
        let got = contents(CONTENTS);
        let want = [
            ("chapter-1", "I"),
            ("chapter-2", "II: The Lamp"),
            ("chapter-3", "III"),
            ("epilogue", "Epilogue"),
        ];
        assert_eq!(
            got,
            want.map(|(f, n)| (f.to_owned(), n.to_owned())),
            "its body only: no title page, dedication, part heading, notes or licence"
        );
        // No landmarks: what's known to be front or back matter left out.
        let plain = CONTENTS.replace("epub:type=\"landmarks\"", "");
        let got: Vec<String> = contents(&plain).into_iter().map(|(f, _)| f).collect();
        assert_eq!(
            got,
            [
                "dedication",
                "chapter-1",
                "chapter-2",
                "chapter-3",
                "epilogue"
            ]
        );
    }

    #[test]
    fn reads_a_chapters_page() {
        // Cut down from a real chapter's page (its text made up).
        let html = r#"<body><header><a href="/honeypot" hidden="hidden">Following this link will ban your IP for 24 hours</a><nav><ul><li><a href="/">Standard Ebooks</a></li></ul></nav></header><main>
            <section id="chapter-2" epub:type="chapter">
                <hgroup>
                    <h2 epub:type="ordinal z3998:roman">II</h2>
                    <p epub:type="title">The Lamp</p>
                </hgroup>
                <p>The lamp was lit at dusk.<a href="endnotes#note-1" id="noteref-1" epub:type="noteref">1</a></p>
                <p>“It always is,” she said—<i>always</i>.</p>
            </section></main><footer><ul><li><a href="/ebooks/ann-hollow/lamp-street/text/chapter-1" rel="prev"><i>Previous:</i> I</a></li></ul></footer></body>"#;
        assert_eq!(
            page_text(html),
            Text {
                heading: Some("II: The Lamp".into()),
                paragraphs: vec![
                    "The lamp was lit at dusk.".into(),
                    "“It always is,” she said—always.".into()
                ]
            }
        );
        let plain = r#"<main><section><h2 epub:type="ordinal z3998:roman">III</h2><p>Morning.</p></section></main>"#;
        assert_eq!(page_text(plain).heading.as_deref(), Some("III"));
        assert_eq!(
            parse("se:ann-hollow/lamp-street/b-gray/text/chapter-3"),
            Some(("ann-hollow/lamp-street/b-gray", "chapter-3"))
        );
        assert_eq!(parse("se:ann-hollow/lamp-street"), None);
        assert_eq!(parse("se:../x/text/chapter-1"), None);
        assert_eq!(parse("se:a/b/text/../c"), None);
    }

    /// Found by its search, its chapters listed and one read, from a
    /// stand-in for the site.
    #[test]
    fn finds_and_reads_a_book() {
        let _net = crate::mock_http::mocked();
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                *BASE.lock().unwrap() = None;
            }
        }
        let rt = tokio::runtime::Runtime::new().unwrap();
        let server = rt.block_on(crate::mock_http::mock(|req| {
            let path = req.target.split('?').next().unwrap_or("");
            match path {
                "/ebooks" => match req.query()["query"].as_str() {
                    "lamp street" => crate::mock_http::Resp::html(200, SEARCH),
                    _ => crate::mock_http::Resp::html(200, "<main></main>"),
                },
                "/ebooks/ann-hollow/lamp-street/b-gray/text" => {
                    crate::mock_http::Resp::html(200, CONTENTS)
                }
                "/ebooks/ann-hollow/lamp-street/b-gray/text/chapter-3" => {
                    crate::mock_http::Resp::html(
                        200,
                        "<main><h2>III</h2><p>Morning came.</p></main>",
                    )
                }
                _ => crate::mock_http::Resp::html(404, "no"),
            }
        }));
        *BASE.lock().unwrap() = Some(server);
        let _reset = Reset;
        let http = reqwest::Client::new();
        let names = vec!["ランプ通り".to_owned(), "Lamp Street".to_owned()];
        let book = rt.block_on(find(&http, &names)).unwrap();
        assert_eq!(book.as_deref(), Some("ann-hollow/lamp-street/b-gray"));
        let none = rt.block_on(find(&http, &["Ink Road".to_owned()])).unwrap();
        assert_eq!(none, None);
        let list = rt
            .block_on(chapters(&http, book.as_deref().unwrap()))
            .unwrap();
        let ids: Vec<&str> = list.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "se:ann-hollow/lamp-street/b-gray/text/chapter-1",
                "se:ann-hollow/lamp-street/b-gray/text/chapter-2",
                "se:ann-hollow/lamp-street/b-gray/text/chapter-3",
                "se:ann-hollow/lamp-street/b-gray/text/epilogue",
            ]
        );
        assert_eq!(list[1].title.as_deref(), Some("II: The Lamp"));
        let t = rt.block_on(chapter_text(&http, &list[2].id)).unwrap();
        assert_eq!(t.heading.as_deref(), Some("III"));
        assert_eq!(t.paragraphs, ["Morning came."]);
        assert!(rt.block_on(chapter_text(&http, &list[3].id)).is_err());
        assert_eq!(
            super::super::webnovel::site_of(&list[0].id),
            NAME,
            "read as a web novel's chapters are"
        );
    }

    /// The real site (`STANDARD_EBOOKS_QUERY`: a book's title): found by its
    /// search, its chapters listed, the first one's text read.
    #[test]
    #[ignore = "network"]
    fn live_site() {
        let Ok(query) = std::env::var("STANDARD_EBOOKS_QUERY") else {
            return;
        };
        let rt = tokio::runtime::Runtime::new().unwrap();
        let http = reqwest::Client::new();
        let book = rt
            .block_on(find(&http, std::slice::from_ref(&query)))
            .unwrap()
            .expect("found");
        let list = rt.block_on(chapters(&http, &book)).unwrap();
        println!(
            "{book}: {} chapters, the first {:?}, the last {:?}",
            list.len(),
            list.first().and_then(|c| c.title.clone()),
            list.last().and_then(|c| c.title.clone())
        );
        let t = rt.block_on(chapter_text(&http, &list[0].id)).unwrap();
        println!("{:?}: {} paragraphs", t.heading, t.paragraphs.len());
        assert!(list.len() > 1 && !t.paragraphs.is_empty());
    }
}
