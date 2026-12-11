//! Zebrack (Shueisha's, zebrack-comic.shueisha.co.jp), in Japanese: the
//! chapters it lets you read free now, without signing in (those with a
//! price are bought, and aren't listed; its magazines and books aren't
//! asked for). Its API answers in protobuf; a chapter's pictures come
//! XOR'd with a key sent along with each, undone here as its reader does.
//!
//! Its reader sends a "secret" too when you've signed in: the key your
//! device was given then (kept in your browser). It's yours, not the
//! site's, and nothing free needs it, so it's never sent here.
//!
//! Which field is which follows Mihon's extension (keiyoushi's
//! extensions-source, `ja/zebrack`, Apache-2.0) and HaruNeko's.

use anyhow::{Result, bail};

use super::proto::{all, int, one, text};
use super::{Series, Site, japanese, with_how};
use crate::mangadex::Chapter;

/// Its site (its API's elsewhere).
pub const WEB: &str = "https://zebrack-comic.shueisha.co.jp";
/// Its API.
pub const API: &str = "https://api2.zebrack-comic.com";

/// The message its API says a sign-in has run out with.
const SIGNED_OUT: &str = "ログイン期限切れ";

/// Where its search is asked.
pub fn search_path(query: &str) -> String {
    let q: String = url::form_urlencoded::byte_serialize(query.as_bytes()).collect();
    format!("/api/v3/title_search?os=browser&search_order=related&keyword={q}")
}

/// Its search's series (not its magazines): each's ID its path. (A
/// result names where it leads: "…title_detail?titleId=12".)
pub fn search(body: &[u8]) -> Vec<Series> {
    all(body, 1)
        .filter_map(|entry| {
            let to = text(entry, 2)?;
            if to.contains("magazineId") {
                return None;
            }
            let id = to.rsplit_once("titleId=").map_or(to.as_str(), |(_, id)| id);
            let id: String = id.chars().take_while(char::is_ascii_digit).collect();
            if id.is_empty() {
                return None;
            }
            Some(Series {
                site: Site::Zebrack,
                path: id,
                titles: vec![text(entry, 3)?],
                official: true,
            })
        })
        .collect()
}

/// Where a series' chapters are listed.
pub fn chapters_path(title: &str) -> String {
    format!("/api/v3/title_chapter_list?os=browser&title_id={title}")
}

/// A series' chapters free to read now (no price), oldest first. A
/// chapter's ID is the series' and its own.
pub fn chapters(body: &[u8], titles: &[String]) -> Vec<Chapter> {
    let free: Vec<(f64, u64, u64, String)> = all(body, 4)
        .flat_map(|group| all(group, 3))
        .filter(|c| int(c, 12).unwrap_or(0) == 0)
        .filter_map(|c| {
            let name = text(c, 3)?;
            Some((japanese::number(&name)?, int(c, 2)?, int(c, 1)?, name))
        })
        .collect();
    let numbers = japanese::apart(&free.iter().map(|f| f.0).collect::<Vec<_>>());
    let mut list: Vec<Chapter> = free
        .into_iter()
        .zip(numbers)
        .map(|((_, title, chapter, name), n)| Chapter {
            id: format!("{}{title}/{chapter}", Site::Zebrack.prefix()),
            number: Some(japanese::shown(n)),
            title: japanese::subtitle(&name, titles),
            lang: "ja".into(),
            group: Some("Zebrack · official".into()),
            ..Default::default()
        })
        .collect();
    let n = |c: &Chapter| c.number.as_deref().and_then(|n| n.parse::<f64>().ok());
    list.sort_by(|a, b| n(a).unwrap_or(0.0).total_cmp(&n(b).unwrap_or(0.0)));
    list
}

/// A chapter's series and its own ID (its ID after the prefix).
pub fn ids(rest: &str) -> Option<(&str, &str)> {
    rest.split_once('/')
}

/// A chapter's page on the site.
pub fn chapter_page(rest: &str) -> Option<String> {
    let (title, chapter) = ids(rest)?;
    Some(format!("/title/{title}/chapter/{chapter}/viewer"))
}

/// Where a chapter's pages are asked (sent as a form).
pub const VIEWER: &str = "/api/v3/chapter_viewer";

/// What's sent to ask for a chapter's pages: no secret (see above).
pub fn viewer_form(title: &str, chapter: &str) -> Vec<u8> {
    url::form_urlencoded::Serializer::new(String::new())
        .append_pair("os", "browser")
        .append_pair("title_id", title)
        .append_pair("chapter_id", chapter)
        .append_pair("type", "normal")
        .finish()
        .into_bytes()
}

/// A chapter's pictures, each with its key noted after it; none if it
/// isn't free to read now.
pub fn pages(body: &[u8]) -> Result<Vec<String>> {
    let signed_out = one(body, 101).and_then(|s| text(s, 1));
    let urls: Vec<String> = all(body, 1)
        .filter_map(|image| one(image, 1))
        .filter_map(|p| {
            let url = text(p, 1)?;
            let key = text(p, 2).filter(|k| {
                !k.is_empty() && k.len() % 2 == 0 && k.chars().all(|c| c.is_ascii_hexdigit())
            });
            Some(match key {
                Some(k) => with_how(&url, &[("xor", k.to_ascii_lowercase())]),
                None => url,
            })
        })
        .collect();
    if urls.is_empty() {
        if signed_out.as_deref() == Some(SIGNED_OUT) {
            bail!("Zebrack asks you to sign in for this chapter");
        }
        bail!("Zebrack doesn't let this chapter be read free now");
    }
    Ok(urls)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::manga::online::mangaplus::tests::Msg;

    /// Its search's answer: (where each leads, name).
    pub fn search_answer(found: &[(&str, &str)]) -> Vec<u8> {
        let mut m = Msg::default();
        for (to, name) in found {
            m = m.msg(
                1,
                Msg::default()
                    .text(1, "https://img.example/t.jpg")
                    .text(2, to)
                    .text(3, name),
            );
        }
        m.0
    }

    /// A series' chapters: (ID, name, price).
    pub fn chapter_list(title: u64, chapters: &[(u64, &str, u64)]) -> Vec<u8> {
        let mut group = Msg::default();
        for (id, name, price) in chapters {
            let mut c = Msg::default().int(1, *id).int(2, title).text(3, name);
            if *price > 0 {
                c = c.int(11, 4).int(12, *price);
            }
            group = group.msg(3, c);
        }
        Msg::default().msg(4, group).0
    }

    /// A chapter's pictures: (address, key).
    pub fn viewer(pages: &[(&str, &str)]) -> Vec<u8> {
        let mut m = Msg::default();
        for (url, key) in pages {
            m = m.msg(
                1,
                Msg::default().msg(1, Msg::default().text(1, url).text(2, key)),
            );
        }
        m.0
    }

    #[test]
    fn reads_its_protobuf() {
        let found = search(&search_answer(&[
            ("garaku://magazine_detail?magazineId=3", "灯の街"),
            ("garaku://title_detail?titleId=12", "灯の街"),
        ]));
        assert_eq!(found.len(), 1, "its magazine left out");
        assert_eq!(found[0].path, "12");
        assert_eq!(found[0].titles, ["灯の街"]);

        let names = vec!["灯の街".to_owned()];
        let list = chapters(
            &chapter_list(
                12,
                &[
                    (101, "第1話", 0),
                    (102, "第2話 夜の潮", 0),
                    (103, "第3話", 60),
                ],
            ),
            &names,
        );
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
            [("zb:12/101", "1", None), ("zb:12/102", "2", Some("夜の潮"))],
            "the one with a price left out"
        );
        assert_eq!(
            chapter_page("12/101").as_deref(),
            Some("/title/12/chapter/101/viewer")
        );

        let urls = pages(&viewer(&[("https://img.example/1.jpg", "A1B2")])).unwrap();
        assert_eq!(urls, ["https://img.example/1.jpg#xor=a1b2"]);
        let signed_out = Msg::default()
            .msg(101, Msg::default().text(1, SIGNED_OUT))
            .0;
        assert_eq!(
            pages(&signed_out).unwrap_err().to_string(),
            "Zebrack asks you to sign in for this chapter"
        );
        assert_eq!(
            pages(&[]).unwrap_err().to_string(),
            "Zebrack doesn't let this chapter be read free now"
        );
        let form = String::from_utf8(viewer_form("12", "101")).unwrap();
        assert_eq!(form, "os=browser&title_id=12&chapter_id=101&type=normal");
        assert!(!form.contains("secret"));
    }
}
