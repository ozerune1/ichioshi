//! Manga UP! (Square Enix's own, in Japan: www.manga-up.com), in
//! Japanese: the chapters it lets you read in full free now, without
//! signing in (the rest are previews until bought with its points, and
//! aren't listed). Its site is searched as a browser does; a series' and
//! a chapter's data are read from what its pages send its own scripts
//! (asked as they ask, with "rsc: 1"). Its pictures are plain.
//!
//! How it's asked follows Mihon's extension (keiyoushi's
//! extensions-source, `ja/mangaupjapan`, Apache-2.0) and HaruNeko's.

use std::sync::LazyLock;

use anyhow::{Context, Result, bail};
use regex::Regex;

use super::{Series, Site, japanese, unescape};
use crate::mangadex::Chapter;

/// Its site.
pub const WEB: &str = "https://www.manga-up.com";

/// A chapter it shows in full, free ("3"; the others are previews).
const FREE: u64 = 3;

/// Where its search is asked.
pub fn search_path(query: &str) -> String {
    let q: String = url::form_urlencoded::byte_serialize(query.as_bytes()).collect();
    format!("/titles?word={q}")
}

/// Whether a page is asked for what it sends its scripts (a series', a
/// chapter's), not as a page.
pub fn for_scripts(path: &str) -> bool {
    path.contains("/titles/")
}

/// Its search's series: each a link to its page with its title in it
/// (its ID its path).
pub fn search(html: &str) -> Vec<Series> {
    static CARD: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r#"(?s)<a[^>]*\bhref="(?:https://www\.manga-up\.com)?/titles/(\d+)"[^>]*>(.*?)</a>"#,
        )
        .unwrap()
    });
    static TITLE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r#"(?s)<div[^>]*class="[^"]*(?:line-clamp-2|text-title-md)[^"]*"[^>]*>(.*?)</div>"#,
        )
        .unwrap()
    });
    static TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<[^>]*>").unwrap());
    let mut out: Vec<Series> = Vec::new();
    for c in CARD.captures_iter(html) {
        let Some(t) = TITLE.captures(&c[2]) else {
            continue;
        };
        let title = unescape(&TAG.replace_all(&t[1], ""));
        if title.is_empty() || out.iter().any(|s| s.path == c[1]) {
            continue;
        }
        out.push(Series {
            site: Site::MangaUpJapan,
            path: c[1].to_owned(),
            titles: vec![title],
            official: true,
        });
    }
    out
}

/// Where a series' page is (its chapters in what it sends its scripts).
pub fn series_path(id: &str) -> String {
    format!("/titles/{id}")
}

/// The first JSON array after `"key":` in what a page sends its scripts.
fn array_after(text: &str, key: &str) -> Option<Vec<serde_json::Value>> {
    let marker = format!("\"{key}\":[");
    text.match_indices(&marker).find_map(|(at, _)| {
        let rest = &text[at + marker.len() - 1..];
        let mut values =
            serde_json::Deserializer::from_str(rest).into_iter::<Vec<serde_json::Value>>();
        values.next()?.ok()
    })
}

/// A series' chapters free to read in full now, oldest first.
pub fn chapters(series: &str, text: &str, titles: &[String]) -> Result<Vec<Chapter>> {
    let Some(list) = array_after(text, "chapters") else {
        bail!("Manga UP! (Japan)'s series page has no chapters");
    };
    // (Newest first, as its page lists them.)
    let free: Vec<(f64, String, Option<String>)> = list
        .iter()
        .rev()
        .filter(|c| c["publishingStatus"].as_u64() == Some(FREE))
        .filter_map(|c| {
            let id = match &c["id"] {
                serde_json::Value::Number(n) => n.to_string(),
                serde_json::Value::String(s) => s.clone(),
                _ => return None,
            };
            let name = c["name"].as_str().unwrap_or_default().trim();
            let sub = c["subName"].as_str().unwrap_or_default().trim();
            // Its number's in one of the two, its title (if any) the other.
            let (n, title) = match (japanese::number(name), japanese::number(sub)) {
                (Some(n), _) => (n, japanese::subtitle(name, titles).or(nonempty(sub))),
                (None, Some(n)) => (n, japanese::subtitle(sub, titles).or(nonempty(name))),
                (None, None) => return None,
            };
            let title = title.filter(|t| !japanese::named(t, titles));
            Some((n, id, title))
        })
        .collect();
    let numbers = japanese::apart(&free.iter().map(|f| f.0).collect::<Vec<_>>());
    Ok(free
        .into_iter()
        .zip(numbers)
        .map(|((_, id, title), n)| Chapter {
            id: format!("{}{series}/{id}", Site::MangaUpJapan.prefix()),
            number: Some(japanese::shown(n)),
            title,
            lang: "ja".into(),
            group: Some("Manga UP! (Japan) · official".into()),
            ..Default::default()
        })
        .collect())
}

fn nonempty(s: &str) -> Option<String> {
    (!s.is_empty()).then(|| s.to_owned())
}

/// A chapter's page on the site (its ID after the prefix: "series/chapter").
pub fn chapter_path(rest: &str) -> Option<String> {
    let (series, chapter) = rest.split_once('/')?;
    Some(format!("/titles/{series}/chapters/{chapter}"))
}

/// A chapter's pictures (from its page's data; whole addresses).
pub fn pages(text: &str, base: &str) -> Result<Vec<String>> {
    let list =
        array_after(text, "pages").context("Manga UP! (Japan)'s chapter page has no pages")?;
    let urls: Vec<String> = list
        .iter()
        .filter_map(|p| p["content"]["value"]["imageUrl"].as_str())
        .filter(|u| !u.is_empty())
        .map(|u| {
            if u.starts_with("http") {
                u.to_owned()
            } else {
                format!("{base}/{}", u.trim_start_matches('/'))
            }
        })
        .collect();
    if urls.is_empty() {
        bail!("Manga UP! (Japan) doesn't let this chapter be read free now");
    }
    Ok(urls)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_manga_up_japan() {
        let html = r#"<div class="grid"><a href="/titles/77"><img src="x.jpg"><div class="text-title-md line-clamp-2">灯の街 外伝</div></a>
            <a href="/titles/78"><img src="y.jpg"><div class="line-clamp-2 text-title-md">灯の街</div></a></div>"#;
        let found = search(html);
        assert_eq!(found.len(), 2);
        assert_eq!(found[1].path, "78");
        assert_eq!(found[1].titles, ["灯の街"]);

        let names = vec!["灯の街".to_owned()];
        let rsc = r#"0:["$","div",null,{}]
5:["$","section",null,{"title":{"id":78},"chapters":[{"id":903,"name":"夜の潮","subName":"第3話","publishingStatus":1},{"id":902,"name":"第2話","subName":"","publishingStatus":3},{"id":901,"name":"灯の街","subName":"第1話","publishingStatus":3}],"currentChapter":null}]
"#;
        let list = chapters("78", rsc, &names).unwrap();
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
            [("mupj:78/901", "1", None), ("mupj:78/902", "2", None)],
            "oldest first; the preview left out"
        );
        assert_eq!(
            chapter_path("78/901").as_deref(),
            Some("/titles/78/chapters/901")
        );

        let rsc = r#"7:["$","main",null,{"pages":[{"content":{"case":"image","value":{"imageUrl":"https://img.example/1.jpg"}}},{"content":{"case":"other","value":{}}},{"content":{"value":{"imageUrl":"/img/2.jpg"}}}],"viewer":{}}]"#;
        assert_eq!(
            pages(rsc, "https://www.manga-up.com").unwrap(),
            [
                "https://img.example/1.jpg",
                "https://www.manga-up.com/img/2.jpg"
            ]
        );
        assert!(pages(r#"{"pages":[]}"#, "x").is_err());
    }
}
