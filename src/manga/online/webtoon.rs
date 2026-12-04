//! WEBTOON (webtoons.com): its Originals, free, in English. Found by its
//! search (Canvas, its readers' own comics, left out: a fan comic's often
//! named as the work it's of); its episodes from its phone site's list, a
//! number each by what it calls it ("[Season 2] Ep. 4"), counted on past
//! the season before; an episode's pictures from its reader's page, asked
//! as from its site (they're refused otherwise).
//!
//! The episode numbering follows Mihon's extension (keiyoushi's
//! extensions-source, `all/webtoons`, Apache-2.0).

use std::sync::LazyLock;

use regex::Regex;

use super::{Series, Site, unescape};
use crate::mangadex::Chapter;

/// Its site.
pub const WEB: &str = "https://www.webtoons.com";
/// Its phone site (where its episode lists are).
const MOBILE: &str = "https://m.webtoons.com";

/// Where a series' episodes are listed, all at once.
pub fn episodes_url(base: &str, title_no: &str) -> String {
    let at = if base == WEB { MOBILE } else { base };
    format!("{at}/api/v1/webtoon/{title_no}/episodes?pageSize=99999")
}

/// Its search's Originals.
pub fn search(html: &str) -> Vec<Series> {
    static CARD: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r#"(?s)<a\s+href="[^"]*?[?&]title_no=(\d+)"[^>]*?data-webtoon-type="([A-Z]+)"[^>]*>(.*?)</a>"#,
        )
        .unwrap()
    });
    static TITLE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"(?s)<strong class="title">(.*?)</strong>"#).unwrap());
    CARD.captures_iter(html)
        .filter(|c| &c[2] == "WEBTOON")
        .filter_map(|c| {
            Some(Series {
                site: Site::Webtoon,
                path: c[1].to_owned(),
                titles: vec![unescape(&TITLE.captures(&c[3])?[1])],
                official: true,
            })
        })
        .collect()
}

/// What an episode's called: its season, its number, and whether it's an
/// extra ("Mini episode", "Bonus").
fn parse(title: &str) -> (Option<u32>, Option<f64>) {
    // (Mihon's: season, an extra's word, then the episode's number.)
    static EPISODE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?i)(?:(?:s(?:eason)?|saison|part|vol(?:ume)?)\s*\.?\s*(\d+).*?)?(.*?(mini|bonus|special).*?)?(?:e(?:p(?:isode)?)?|ch(?:apter)?)\s*\.?\s*(\d+(?:\.\d+)?)",
        )
        .unwrap()
    });
    let Some(c) = EPISODE.captures(title) else {
        return (None, None);
    };
    if c.get(3).is_some() {
        return (None, None);
    }
    let season = c.get(1).and_then(|s| s.as_str().parse().ok());
    (season, c[4].parse().ok())
}

/// An episode's own title, past "Ep. 4 -" (none when that's all).
fn own_title(title: &str) -> Option<String> {
    static LEAD: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?i)^\s*(?:\[[^\]]*\]\s*|\([^)]*\)\s*)?(?:(?:season|s)\s*\d+\s*[-:,]?\s*)?(?:ep(?:isode)?\.?|ch(?:apter)?\.?)\s*\d+(?:\.\d+)?\s*(?:[-:–—.]\s*)?",
        )
        .unwrap()
    });
    let t = LEAD.replace(title, "").trim().to_owned();
    (!t.is_empty()).then_some(t)
}

fn number_text(n: f64) -> String {
    let n = (n * 100.0).round() / 100.0;
    if n.fract() == 0.0 {
        format!("{n:.0}")
    } else {
        format!("{n}")
    }
}

/// A series' episodes (its phone site's list, oldest first), each a
/// chapter numbered as it's called, a season's counted on past the last.
/// An extra, or one it doesn't number, comes just after the one before
/// it (a hundredth on); where most aren't numbered, each its place.
pub fn episodes(body: &str) -> Vec<Chapter> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(body) else {
        return Vec::new();
    };
    let list: Vec<&serde_json::Value> = (v["result"]["episodeList"].as_array().into_iter())
        .flatten()
        .filter(|e| e["viewerLink"].as_str().is_some())
        .collect();
    let parsed: Vec<(Option<u32>, Option<f64>)> = list
        .iter()
        .map(|e| parse(e["episodeTitle"].as_str().unwrap_or_default()))
        .collect();
    let known = parsed.iter().filter(|(_, n)| n.is_some()).count();
    let mut numbers: Vec<f64> = Vec::with_capacity(list.len());
    if known * 2 < list.len() {
        numbers.extend((1..=list.len()).map(|i| i as f64));
    } else {
        let (mut top, mut season, mut offset) = (f64::MIN, 1, 0.0);
        let mut fresh = true;
        for (s, n) in &parsed {
            let n = match n {
                Some(n) => {
                    // A new season that counts from the start again: on
                    // past the last.
                    if let Some(s) = s
                        && *s > season
                    {
                        season = *s;
                        fresh = true;
                    }
                    if fresh && offset + n <= top {
                        offset = top.floor() + 1.0 - n;
                    }
                    fresh = false;
                    offset + n
                }
                None => numbers.last().map_or(0.0, |p| p + 0.01),
            };
            let mut n = (n * 100.0).round() / 100.0;
            while numbers.contains(&n) {
                n = ((n + 0.01) * 100.0).round() / 100.0;
            }
            top = top.max(n);
            numbers.push(n);
        }
    }
    list.iter()
        .zip(numbers)
        .map(|(e, n)| {
            let title = unescape(e["episodeTitle"].as_str().unwrap_or_default());
            let published = e["exposureDateMillis"]
                .as_i64()
                .and_then(chrono::DateTime::from_timestamp_millis)
                .map(|t| t.to_rfc3339_opts(chrono::SecondsFormat::Secs, true));
            Chapter {
                id: format!(
                    "{}{}",
                    Site::Webtoon.prefix(),
                    e["viewerLink"].as_str().unwrap_or_default()
                ),
                number: Some(number_text(n)),
                title: own_title(&title),
                lang: "en".into(),
                published,
                group: Some("WEBTOON · official".into()),
                ..Default::default()
            }
        })
        .collect()
}

/// An episode's pictures, on its reader's page.
pub fn pages(html: &str) -> Vec<String> {
    static IMG: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"<img\b[^>]*?class="_images"[^>]*?data-url="([^"]+)""#).unwrap()
    });
    let list = html
        .split_once(r#"id="_imageList""#)
        .map_or(html, |(_, rest)| rest);
    IMG.captures_iter(list).map(|c| unescape(&c[1])).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_webtoon() {
        let html = r#"<ul class="webtoon_list">
            <li><a href="https://www.webtoons.com/en/fantasy/lamp-street-side/list?title_no=81"
               class="link _card_item" data-title-no="81" data-webtoon-type="WEBTOON">
               <div class="info_text"><strong class="title">Lamp Street: Side Story</strong></div></a></li>
            <li><a href="https://www.webtoons.com/en/fantasy/lamp-street/list?title_no=95"
               class="link _card_item" data-title-no="95" data-webtoon-type="WEBTOON">
               <div class="info_text"><strong class="title">Lamp Street</strong>
               <div class="author">Mika Sato</div></div></a></li>
            <li><a href="https://www.webtoons.com/en/canvas/lamp-street/list?title_no=726081"
               class="link _card_item" data-title-no="726081" data-webtoon-type="CHALLENGE">
               <div class="info_text"><strong class="title">Lamp Street</strong></div></a></li>
            </ul>"#;
        let found = search(html);
        let got: Vec<(&str, &str)> = found
            .iter()
            .map(|s| (s.path.as_str(), s.titles[0].as_str()))
            .collect();
        assert_eq!(
            got,
            [("81", "Lamp Street: Side Story"), ("95", "Lamp Street")],
            "Canvas (readers' own) left out"
        );

        let ep = |no: u32, title: &str| {
            serde_json::json!({"episodeNo": no, "episodeTitle": title,
                "viewerLink": format!("/en/fantasy/lamp-street/ep/viewer?title_no=95&episode_no={no}"),
                "exposureDateMillis": 1_753_747_201_000_i64})
        };
        let body = serde_json::json!({"result": {"episodeList": [
            ep(1, "[Season 1] Ep. 0"),
            ep(2, "[Season 1] Ep. 1 - The Floor of Lamps"),
            ep(3, "[Season 1] Ep. 2"),
            ep(4, "Season 1 Mini Episode"),
            ep(5, "[Season 2] Ep. 0"),
            ep(6, "[Season 2] Ep. 1 - Night Tide"),
            ep(7, "(S2) Ep. 2 &amp; more"),
        ]}, "success": true})
        .to_string();
        let list = episodes(&body);
        let got: Vec<(&str, Option<&str>)> = list
            .iter()
            .map(|c| (c.number.as_deref().unwrap(), c.title.as_deref()))
            .collect();
        assert_eq!(
            got,
            [
                ("0", None),
                ("1", Some("The Floor of Lamps")),
                ("2", None),
                ("2.01", Some("Season 1 Mini Episode")),
                ("3", None),
                ("4", Some("Night Tide")),
                ("5", Some("& more")),
            ],
            "a new season counted on past the last; an extra just after the one before"
        );
        assert_eq!(
            list[0].id,
            "wt:/en/fantasy/lamp-street/ep/viewer?title_no=95&episode_no=1"
        );
        assert_eq!(list[0].group.as_deref(), Some("WEBTOON · official"));
        assert_eq!(list[0].published.as_deref(), Some("2025-07-29T00:00:01Z"));

        // Mostly not numbered: each its place.
        let body = serde_json::json!({"result": {"episodeList": [
            ep(1, "Prologue"), ep(2, "The Lamp"), ep(3, "Ep. 2"),
        ]}})
        .to_string();
        let n: Vec<String> = episodes(&body)
            .into_iter()
            .filter_map(|c| c.number)
            .collect();
        assert_eq!(n, ["1", "2", "3"]);

        let page = r#"<div class="viewer_img _img_viewer_area " id="_imageList">
            <img src="https://webtoons-static.pstatic.net/image/bg_transparency.png" width="800"
              alt="image" class="_images" data-url="https://webtoon-phinf.pstatic.net/a/1.jpg?type=q90" rel="nofollow">
            <img src="x.png" alt="image" class="_images" data-url="https://webtoon-phinf.pstatic.net/a/2.jpg?type=q90&amp;x=1">
            </div>"#;
        assert_eq!(
            pages(page),
            [
                "https://webtoon-phinf.pstatic.net/a/1.jpg?type=q90",
                "https://webtoon-phinf.pstatic.net/a/2.jpg?type=q90&x=1",
            ]
        );
        assert_eq!(
            episodes_url(WEB, "95"),
            "https://m.webtoons.com/api/v1/webtoon/95/episodes?pageSize=99999"
        );
    }
}
