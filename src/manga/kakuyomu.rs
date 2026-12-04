//! Web novels' episodes from Kakuyomu (KADOKAWA's site for them, free, in
//! Japanese), where many light novels start: a novel found by its
//! Japanese names (its search's titles, matched strictly; its notes, as
//! "【書籍化】" or "(web版)", left out), its episodes listed (all of them
//! in its page's data, `__NEXT_DATA__`), and an episode's text (its
//! paragraphs; ruby's readings left out, as the reader leaves them out of
//! a book). Read and saved as Novel Phoenix's chapters are
//! (`super::webnovel`): an episode at a time, when it's read or saved.
//! Asked politely: a second apart, as its robots.txt asks.

use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use regex::Regex;
use serde_json::{Map, Value};

use super::webnovel::Text;
use crate::mangadex::Chapter;
use crate::net::Throttle;

/// What its episodes' IDs start with ("kk:/works/1/episodes/2").
pub const PREFIX: &str = "kk:";
pub const NAME: &str = "Kakuyomu";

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
        if std::env::var_os("KAKUYOMU_QUERY").is_none() {
            return "http://127.0.0.1:9".to_owned();
        }
    }
    "https://kakuyomu.jp".to_owned()
}

/// Whether an episode's from here.
pub fn is_chapter(id: &str) -> bool {
    id.starts_with(PREFIX)
}

/// An episode's page on the site.
pub fn web(id: &str) -> Option<String> {
    Some(format!("{}{}", base(), id.strip_prefix(PREFIX)?))
}

/// A page of the site, as a browser asks for it.
async fn get(http: &reqwest::Client, path_and_query: &str) -> Result<String> {
    let base = base();
    super::webnovel::page(
        http,
        &ASKED,
        NAME,
        &format!("{base}{path_and_query}"),
        &format!("{base}/"),
    )
    .await
}

/// A page's data: its store of what it shows (Apollo's, each thing by
/// "Type:id"), from its `__NEXT_DATA__`.
fn store(html: &str) -> Result<Map<String, Value>> {
    static DATA: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?s)<script id="__NEXT_DATA__"[^>]*>(.*?)</script>"#).unwrap()
    });
    let data = DATA
        .captures(html)
        .with_context(|| format!("{NAME}'s page has no data"))?;
    let mut data: Value = serde_json::from_str(&data[1])
        .with_context(|| format!("{NAME}'s page's data wasn't readable"))?;
    match data["props"]["pageProps"]["__APOLLO_STATE__"].take() {
        Value::Object(store) => Ok(store),
        _ => bail!("{NAME}'s page's data has changed"),
    }
}

/// What a reference in the store (`{"__ref": "Work:1"}`) is.
fn deref<'a>(store: &'a Map<String, Value>, v: &Value) -> Option<&'a Value> {
    store.get(v["__ref"].as_str()?)
}

/// A work its search found.
#[derive(Debug, PartialEq)]
struct Work {
    id: String,
    title: String,
    /// Made a book ("書籍化").
    published: bool,
    /// Fan fiction of another work.
    fan_fiction: bool,
    /// Its readers' stars (the most liked first).
    points: u64,
}

/// The works a search page found, as it shows them.
fn works(html: &str) -> Result<Vec<Work>> {
    let store = store(html)?;
    let found = (store.get("ROOT_QUERY").and_then(Value::as_object))
        .and_then(|root| {
            root.iter()
                .find_map(|(k, v)| k.starts_with("searchWorks").then_some(v))
        })
        .with_context(|| format!("{NAME}'s search has changed"))?;
    Ok((found["nodes"].as_array().into_iter().flatten())
        .filter_map(|n| deref(&store, n))
        .filter_map(|w| {
            Some(Work {
                id: w["id"].as_str()?.to_owned(),
                title: w["title"].as_str()?.to_owned(),
                published: w["hasPublication"].as_bool().unwrap_or(false),
                fan_fiction: !w["fanFictionSource"].is_null(),
                points: w["totalReviewPoint"].as_u64().unwrap_or(0),
            })
        })
        .collect())
}

/// Whether a name's in Japanese (has kana or kanji).
pub fn japanese(s: &str) -> bool {
    s.chars()
        .any(|c| ('\u{3040}'..='\u{30ff}').contains(&c) || ('\u{4e00}'..='\u{9fff}').contains(&c))
}

/// A title as typed in full-width letters ("ｗｅｂ") made plain ASCII.
fn narrowed(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '\u{ff01}'..='\u{ff5e}' => char::from_u32(c as u32 - 0xfee0).unwrap_or(c),
            '\u{3000}' => ' ',
            c => c,
        })
        .collect()
}

/// A title without its notes: what it says of itself in brackets
/// ("【書籍化決定】", "【完結】"), or in parentheses when they say so
/// ("(web版)", "(旧題：…)").
fn unnoted(s: &str) -> String {
    static NOTE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"【[^】]*】|〔[^〕]*〕").unwrap());
    static ASIDE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[(（]([^)）]*)[)）]").unwrap());
    let s = narrowed(s);
    let s = NOTE.replace_all(&s, " ");
    ASIDE
        .replace_all(&s, |c: &regex::Captures| {
            let inside = c[1].to_lowercase();
            let note = [
                "web",
                "版",
                "旧題",
                "完結",
                "書籍",
                "連載",
                "コミカライズ",
                "アニメ",
            ]
            .iter()
            .any(|w| inside.contains(w));
            if note {
                " ".to_owned()
            } else {
                c[0].to_owned()
            }
        })
        .into_owned()
}

/// A title, plainly (to compare): its notes left out, lowercase, its
/// letters and digits only (no spaces or marks: "〜", "！").
fn plainly(s: &str) -> String {
    unnoted(s)
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// A title's head: before its subtitle ("〜…〜", "：…", "―…"), plainly;
/// none when it has none (or it's too short to go by).
fn head(s: &str) -> Option<String> {
    let s = unnoted(s);
    let cut = s.find(['〜', '~', '―', '—', ':', '-'])?;
    let head = plainly(&s[..cut]);
    (head.chars().count() >= 4).then_some(head)
}

/// The work its search found that's the novel's (by its Japanese
/// `names`): one titled as a name is, when that's long enough to go by
/// or it was made a book; else, one made a book whose title (or name)
/// has a subtitle the other hasn't ("Lamp Street 〜web版〜" for "Lamp
/// Street"). Not fan fiction. The most liked of several.
fn pick<'a>(found: &'a [Work], names: &[String]) -> Option<&'a Work> {
    let full: Vec<String> = names.iter().map(|n| plainly(n)).collect();
    let heads: Vec<String> = names.iter().filter_map(|n| head(n)).collect();
    let best = |w: &&Work| (w.published, w.points);
    let own = found.iter().filter(|w| !w.fan_fiction);
    let exact = own
        .clone()
        .filter(|w| {
            let t = plainly(&w.title);
            full.contains(&t) && (t.chars().count() >= 4 || w.published)
        })
        .max_by_key(best);
    exact.or_else(|| {
        own.filter(|w| w.published)
            .filter(|w| {
                let t = plainly(&w.title);
                let h = head(&w.title);
                heads.contains(&t)
                    || h.as_ref()
                        .is_some_and(|h| full.contains(h) || heads.contains(h))
            })
            .max_by_key(best)
    })
}

/// The novel there (its work's ID): looked for by each of its Japanese
/// names (two at most), then their heads (one), until one's found.
pub async fn find(http: &reqwest::Client, names: &[String]) -> Result<Option<String>> {
    let names: Vec<String> = (names.iter())
        .filter(|n| japanese(n))
        .map(|n| unnoted(n).trim().to_owned())
        .filter(|n| !n.is_empty())
        .collect();
    let mut queries: Vec<String> = Vec::new();
    for q in names.iter().take(2).cloned().chain(
        (names.iter())
            .filter_map(|n| {
                let cut = n.find(['〜', '~', '―', '—', ':', '-'])?;
                Some(n[..cut].trim().to_owned())
            })
            .filter(|h| h.chars().count() >= 4)
            .take(1),
    ) {
        if !queries.contains(&q) {
            queries.push(q);
        }
    }
    for q in queries {
        let query: String = url::form_urlencoded::byte_serialize(q.as_bytes()).collect();
        let found = works(&get(http, &format!("/search?q={query}&order=popular")).await?)?;
        if let Some(w) = pick(&found, &names) {
            return Ok(Some(w.id.clone()));
        }
    }
    Ok(None)
}

/// A work's episodes, in order (numbered so: Kakuyomu doesn't number
/// them), from its page's table of contents.
fn episodes(html: &str, work: &str) -> Result<Vec<Chapter>> {
    let store = store(html)?;
    let w = store
        .get(&format!("Work:{work}"))
        .with_context(|| format!("{NAME} has no such work"))?;
    let contents = w["tableOfContentsV2"]
        .as_array()
        .or_else(|| w["tableOfContents"].as_array())
        .with_context(|| format!("{NAME}'s table of contents has changed"))?;
    let mut all = Vec::new();
    for part in contents.iter().filter_map(|p| deref(&store, p)) {
        for e in (part["episodeUnions"].as_array().into_iter().flatten())
            .filter_map(|e| deref(&store, e))
        {
            let (Some(id), Some(title)) = (e["id"].as_str(), e["title"].as_str()) else {
                continue;
            };
            all.push(Chapter {
                id: format!("{PREFIX}/works/{work}/episodes/{id}"),
                number: Some((all.len() + 1).to_string()),
                title: Some(title.trim().to_owned()).filter(|t| !t.is_empty()),
                lang: "ja".into(),
                published: e["publishedAt"].as_str().map(str::to_owned),
                group: Some(NAME.into()),
                ..Default::default()
            });
        }
    }
    Ok(all)
}

/// A work's episodes (all of them, from its page).
pub async fn chapters(http: &reqwest::Client, work: &str) -> Result<Vec<Chapter>> {
    if work.is_empty() || !work.chars().all(|c| c.is_ascii_digit()) {
        bail!("not a {NAME} work");
    }
    episodes(&get(http, &format!("/works/{work}")).await?, work)
}

/// A line's text: its readings (ruby's) left out, its tags gone (no
/// spaces put in their place: Japanese has none), its spaces trimmed.
fn line(html: &str) -> String {
    static READING: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?s)<rt[^>]*>.*?</rt>|<rp[^>]*>.*?</rp>").unwrap());
    static TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<[^>]*>").unwrap());
    let s = READING.replace_all(html, "");
    let s = TAG.replace_all(&s, "");
    super::webnovel::unescape(&s).trim().to_owned()
}

/// An episode page's text: its title, and its body's paragraphs (blank
/// lines left out).
fn text(html: &str) -> Text {
    static TITLE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?s)<p class="widget-episodeTitle[^"]*"[^>]*>(.*?)</p>"#).unwrap()
    });
    static BODY: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?s)<div class="widget-episodeBody[^"]*"[^>]*>(.*?)</div>"#).unwrap()
    });
    static PARAGRAPH: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?s)<p[^>]*>(.*?)</p>").unwrap());
    let Some(body) = BODY.captures(html) else {
        return Text::default();
    };
    Text {
        heading: TITLE
            .captures(html)
            .map(|t| line(&t[1]))
            .filter(|t| !t.is_empty()),
        paragraphs: PARAGRAPH
            .captures_iter(&body[1])
            .map(|p| line(&p[1]))
            .filter(|p| !p.is_empty())
            .collect(),
    }
}

/// An episode's text, from its page.
pub async fn chapter_text(http: &reqwest::Client, id: &str) -> Result<Text> {
    let Some(path) = id.strip_prefix(PREFIX) else {
        bail!("not a {NAME} episode");
    };
    let t = text(&get(http, path).await?);
    if t.paragraphs.is_empty() {
        bail!("{NAME} shows no text for it");
    }
    Ok(t)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A page's data as Kakuyomu's pages have it (cut down, made up).
    fn page(store: serde_json::Value) -> String {
        format!(
            r#"<html><body><div id="__next"></div><script id="__NEXT_DATA__" type="application/json">{}</script></body></html>"#,
            serde_json::json!({"props": {"pageProps": {"__APOLLO_STATE__": store}}, "page": "/x"})
        )
    }

    fn search(works: &[(&str, &str, bool, Option<&str>, u64)]) -> String {
        let mut store = serde_json::Map::new();
        let nodes: Vec<serde_json::Value> = works
            .iter()
            .map(|(id, ..)| serde_json::json!({"__ref": format!("Work:{id}")}))
            .collect();
        store.insert(
            "ROOT_QUERY".into(),
            serde_json::json!({
                "__typename": "Query",
                "searchWorks({\"first\":20,\"order\":\"POPULAR\",\"query\":\"x\"})":
                    {"__typename": "SearchWorkConnection", "nodes": nodes},
            }),
        );
        for (id, title, published, fan, points) in works {
            store.insert(
                format!("Work:{id}"),
                serde_json::json!({"__typename": "Work", "id": id, "title": title,
                    "hasPublication": published, "fanFictionSource": fan,
                    "totalReviewPoint": points, "publicEpisodeCount": 3}),
            );
        }
        page(serde_json::Value::Object(store))
    }

    fn work_page() -> String {
        page(serde_json::json!({
            "Work:100": {"__typename": "Work", "id": "100", "title": "灯の街",
                "tableOfContentsV2": [{"__ref": "TableOfContentsChapter:7"},
                    {"__ref": "TableOfContentsChapter:8"}]},
            "TableOfContentsChapter:7": {"__typename": "TableOfContentsChapter", "id": "7",
                "chapter": {"__ref": "Chapter:7"},
                "episodeUnions": [{"__ref": "Episode:201"}, {"__ref": "Episode:202"}]},
            "TableOfContentsChapter:8": {"__typename": "TableOfContentsChapter", "id": "8",
                "chapter": null, "episodeUnions": [{"__ref": "Episode:203"}]},
            "Chapter:7": {"__typename": "Chapter", "id": "7", "level": 1, "title": "第1章"},
            "Episode:201": {"__typename": "Episode", "id": "201", "title": "第1話　灯がともる",
                "publishedAt": "2025-01-02T03:04:05.000Z"},
            "Episode:202": {"__typename": "Episode", "id": "202", "title": "第2話　夜の潮"},
            "Episode:203": {"__typename": "Episode", "id": "203", "title": " 幕間 "},
        }))
    }

    const EPISODE: &str = r#"<header id="contentMain-header">
        <p class="chapterTitle level1 js-vertical-composition-item"><span>第1章</span></p>
        <p class="widget-episodeTitle js-vertical-composition-item">第1話　灯がともる</p>
      </header>
      <div class="widget-episode js-episode-body-container"><div class="widget-episode-inner">
      <div class="widget-episodeBody js-episode-body" data-viewer-history-path="/works/100/episodes/201/history"><p id="p1">　<ruby><rb>灯</rb><rp>（</rp><rt>あかり</rt><rp>）</rp></ruby>がともった。</p>
<p id="p2" class="blank"><br /></p>
<p id="p3">「<em class="emphasisDots"><span>夜</span><span>だ</span></em>」と彼女は言った&hellip;</p>
<p id="p4">　◇</p>
          </div>
        </div></div>
      <div id="episodeFooter"><p>応援する</p></div>"#;

    #[test]
    fn reads_its_pages() {
        let found = works(&search(&[
            ("1", "灯の街", false, None, 5),
            ("2", "【書籍化】灯の街（web版）", true, None, 900),
        ]))
        .unwrap();
        assert_eq!(found.len(), 2);
        assert_eq!(found[1].title, "【書籍化】灯の街（web版）");
        assert!(found[1].published && !found[0].published);

        let list = episodes(&work_page(), "100").unwrap();
        let got: Vec<(&str, Option<&str>, Option<&str>)> = list
            .iter()
            .map(|c| (c.id.as_str(), c.number.as_deref(), c.title.as_deref()))
            .collect();
        assert_eq!(
            got,
            [
                (
                    "kk:/works/100/episodes/201",
                    Some("1"),
                    Some("第1話　灯がともる")
                ),
                (
                    "kk:/works/100/episodes/202",
                    Some("2"),
                    Some("第2話　夜の潮")
                ),
                ("kk:/works/100/episodes/203", Some("3"), Some("幕間")),
            ]
        );
        assert!(
            list.iter()
                .all(|c| c.lang == "ja" && c.group.as_deref() == Some(NAME) && c.volume.is_none())
        );
        assert_eq!(
            list[0].published.as_deref(),
            Some("2025-01-02T03:04:05.000Z")
        );
        assert!(episodes(&work_page(), "999").is_err());
        assert!(store("<html>no data</html>").is_err());

        let t = text(EPISODE);
        assert_eq!(t.heading.as_deref(), Some("第1話　灯がともる"));
        // The reading (あかり) left out, as the reader leaves it out of a
        // book; no spaces put in for tags.
        assert_eq!(
            t.paragraphs,
            ["灯がともった。", "「夜だ」と彼女は言った…", "◇"]
        );
        assert_eq!(text("<p>No body here</p>"), Text::default());

        // Made an EPUB the reader reads, in Japanese.
        use crate::manga::webnovel;
        assert!(webnovel::is_chapter(&list[0].id));
        assert_eq!(webnovel::site_of(&list[0].id), NAME);
        assert_eq!(webnovel::lang_of(&list[0].id), "ja");
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Lamp Street - Ch. 001 [Kakuyomu].epub");
        let c = &list[0];
        let bytes = webnovel::epub("灯の街", &webnovel::title_of(c), &c.id, &t).unwrap();
        std::fs::write(&path, &bytes).unwrap();
        let book = crate::manga::epub::open(&path).unwrap();
        assert_eq!(book.title.as_deref(), Some("Chapter 1: 第1話　灯がともる"));
        let blocks = crate::manga::epub::blocks(&path, &book.parts[0].entry).unwrap();
        let text: Vec<String> = blocks
            .iter()
            .filter(|b| matches!(b, crate::manga::epub::Block::Para(_)))
            .map(crate::manga::epub::Block::text)
            .collect();
        assert_eq!(text, t.paragraphs);
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        let mut opf = String::new();
        std::io::Read::read_to_string(&mut zip.by_name("OEBPS/content.opf").unwrap(), &mut opf)
            .unwrap();
        assert!(opf.contains("<dc:language>ja</dc:language>"), "{opf}");
        assert!(opf.contains("/works/100/episodes/201</dc:source>"), "{opf}");
    }

    /// Titles compared plainly: their notes, marks and widths aside.
    #[test]
    fn compares_titles_plainly() {
        assert_eq!(plainly("【書籍化】灯の街（ｗｅｂ版）"), "灯の街");
        assert_eq!(plainly("灯の街　〜夜の潮〜"), "灯の街夜の潮");
        assert_eq!(plainly("灯の街(上)"), "灯の街上", "not a note: kept");
        assert_eq!(plainly("ＬＡＭＰ　Street！"), "lampstreet");
        assert_eq!(
            head("灯のともる街　〜夜の潮〜").as_deref(),
            Some("灯のともる街")
        );
        assert_eq!(head("灯の街：夜"), None, "too short to go by");
        assert_eq!(head("灯のともる街"), None);
        assert!(japanese("灯の街") && japanese("ともしび") && !japanese("Lamp Street"));
    }

    #[test]
    fn picks_the_novels_own() {
        let w = |id: &str, title: &str, published: bool, fan: bool, points: u64| Work {
            id: id.into(),
            title: title.into(),
            published,
            fan_fiction: fan,
            points,
        };
        let names = |n: &[&str]| -> Vec<String> { n.iter().map(|s| (*s).to_owned()).collect() };
        // Titled as its name (its notes aside); fan fiction of it isn't.
        let found = [
            w("1", "灯のともる街 二次創作", false, true, 50),
            w("2", "灯のともる街【完結】", false, true, 70),
            w("3", "【書籍化】灯のともる街", false, false, 10),
        ];
        assert_eq!(
            pick(&found, &names(&["Lamp Street", "灯のともる街"])).map(|w| &*w.id),
            Some("3")
        );
        // The one made a book first, then the most liked.
        let found = [
            w("1", "灯のともる街", false, false, 900),
            w("2", "灯のともる街", true, false, 10),
        ];
        assert_eq!(
            pick(&found, &names(&["灯のともる街"])).map(|w| &*w.id),
            Some("2")
        );
        // A subtitle one has and the other hasn't: only a work made a book.
        let found = [w("1", "灯のともる街　〜夜の潮〜", false, false, 900)];
        assert_eq!(pick(&found, &names(&["灯のともる街"])), None);
        let found = [w("1", "灯のともる街　〜夜の潮〜", true, false, 900)];
        assert_eq!(
            pick(&found, &names(&["灯のともる街"])).map(|w| &*w.id),
            Some("1")
        );
        assert_eq!(
            pick(
                &[w("1", "灯のともる街", true, false, 1)],
                &names(&["灯のともる街 ～夜の潮～"])
            )
            .map(|w| &*w.id),
            Some("1")
        );
        // A short title alone isn't enough to go by.
        assert_eq!(
            pick(&[w("1", "灯街", false, false, 1)], &names(&["灯街"])),
            None
        );
        // Nor's another work's name.
        assert_eq!(
            pick(
                &[w("1", "夜の潮", true, false, 1)],
                &names(&["灯のともる街"])
            ),
            None
        );
    }

    /// Found by its Japanese names (searched, as a browser does); its
    /// episodes listed; one read.
    #[test]
    fn finds_and_reads_a_novel() {
        let _net = crate::mock_http::mocked();
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                *BASE.lock().unwrap() = None;
            }
        }
        let rt = tokio::runtime::Runtime::new().unwrap();
        let asked = std::sync::Arc::new(Mutex::new(Vec::<String>::new()));
        let log = asked.clone();
        let server = rt.block_on(crate::mock_http::mock(move |req| {
            let path = req.target.split('?').next().unwrap().to_owned();
            log.lock().unwrap().push(req.target.clone());
            match path.as_str() {
                "/search" => {
                    let q = req.query()["q"].clone();
                    assert_eq!(req.query()["order"], "popular");
                    if q == "灯のともる街" {
                        crate::mock_http::Resp::html(
                            200,
                            &search(&[
                                ("5", "灯のともる街（旧題：灯）", false, None, 3),
                                ("100", "灯のともる街【web版】", true, None, 40),
                            ]),
                        )
                    } else {
                        crate::mock_http::Resp::html(200, &search(&[]))
                    }
                }
                "/works/100" => crate::mock_http::Resp::html(200, &work_page()),
                "/works/100/episodes/202" => crate::mock_http::Resp::html(200, EPISODE),
                other => panic!("unexpected {other}"),
            }
        }));
        *BASE.lock().unwrap() = Some(server);
        let _reset = Reset;
        let http = reqwest::Client::new();
        let names: Vec<String> = ["Lamp Street", "Tomoru Machi", "灯のともる街 〜夜の潮〜"]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        // (Its full name first, then its head: the one that's there.)
        let work = rt.block_on(find(&http, &names)).unwrap();
        assert_eq!(work.as_deref(), Some("100"));
        let searched: Vec<String> = (asked.lock().unwrap().iter())
            .filter(|t| t.starts_with("/search"))
            .cloned()
            .collect();
        assert_eq!(searched.len(), 2, "{searched:?}");
        let list = rt.block_on(chapters(&http, "100")).unwrap();
        assert_eq!(list.len(), 3);
        let t = rt
            .block_on(crate::manga::webnovel::chapter_text(&http, &list[1].id))
            .unwrap();
        assert_eq!(t.paragraphs[0], "灯がともった。");
        // Not a work's ID: not asked.
        assert!(rt.block_on(chapters(&http, "../login")).is_err());
        // Nothing in Japanese to look for: not asked.
        let before = asked.lock().unwrap().len();
        let english = vec!["Lamp Street".to_owned()];
        assert_eq!(rt.block_on(find(&http, &english)).unwrap(), None);
        assert_eq!(asked.lock().unwrap().len(), before);
    }

    /// The real site (`KAKUYOMU_QUERY`: a novel's Japanese name): found,
    /// its episodes listed, the first one's text read (counts only).
    #[test]
    #[ignore = "network"]
    fn live_site() {
        let Ok(query) = std::env::var("KAKUYOMU_QUERY") else {
            return;
        };
        let rt = tokio::runtime::Runtime::new().unwrap();
        let http = reqwest::Client::new();
        let work = rt
            .block_on(find(&http, std::slice::from_ref(&query)))
            .unwrap()
            .expect("found");
        let list = rt.block_on(chapters(&http, &work)).unwrap();
        println!(
            "{work}: {} episodes, {:?} to {:?}",
            list.len(),
            list.first().and_then(|c| c.number.clone()),
            list.last().and_then(|c| c.number.clone()),
        );
        let t = rt.block_on(chapter_text(&http, &list[0].id)).unwrap();
        println!(
            "episode 1: a heading {}, {} paragraphs, {} characters",
            t.heading.is_some(),
            t.paragraphs.len(),
            t.paragraphs
                .iter()
                .map(|p| p.chars().count())
                .sum::<usize>()
        );
        assert!(!list.is_empty() && t.paragraphs.len() > 5);
    }
}
