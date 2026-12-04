//! MANGA Plus (Shueisha's own): the first and latest chapters of its
//! series, free and without signing in, in English. Its API answers in
//! protobuf (read here, the few fields wanted); a chapter's pictures come
//! XOR'd with a key sent with its page list, and are asked for with the
//! viewer's token, as its own reader does. (Chapters between the first and
//! the latest are its app's subscription's: not listed.)
//!
//! Which field is which follows Mihon's extension (keiyoushi's
//! extensions-source, `all/mangaplus`, Apache-2.0).

use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Result, bail};

use super::{Series, Site, plainly};
use crate::mangadex::Chapter;

/// Its site (its API's elsewhere).
pub const WEB: &str = "https://mangaplus.shueisha.co.jp";
/// Its API.
pub const API: &str = "https://jumpg-webapi.tokyo-cdn.com";

/// How long its list of series is kept.
const TITLES_FOR: Duration = Duration::from_secs(60 * 60);

/// What its reader sends along with every question: a session of its own
/// (made up here, once a run), and that pictures can't be AVIF (the app
/// reads JPEG).
pub fn headers() -> [(&'static str, &'static str); 2] {
    static SESSION: LazyLock<String> = LazyLock::new(|| {
        let mut b = [0u8; 16];
        let _ = ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut b);
        b[6] = (b[6] & 0x0f) | 0x40;
        b[8] = (b[8] & 0x3f) | 0x80;
        let hex: String = b.iter().map(|x| format!("{x:02x}")).collect();
        format!(
            "{}-{}-{}-{}-{}",
            &hex[..8],
            &hex[8..12],
            &hex[12..16],
            &hex[16..20],
            &hex[20..]
        )
    });
    [("SESSION-TOKEN", SESSION.as_str()), ("Origin", WEB)]
}

/// A question to its API, with what every one carries.
pub fn path(endpoint: &str, query: &str) -> String {
    format!("/api/{endpoint}?avif_enable=no&{query}")
}

// --- Protobuf, as little as needed ---

/// A field's value: a number, or bytes (a string, or a message inside).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Value<'a> {
    Int(u64),
    Bytes(&'a [u8]),
}

/// A message's fields in order (number, value); stops at anything that
/// doesn't read.
struct Fields<'a> {
    buf: &'a [u8],
    at: usize,
}

fn fields(buf: &[u8]) -> Fields<'_> {
    Fields { buf, at: 0 }
}

impl<'a> Fields<'a> {
    fn varint(&mut self) -> Option<u64> {
        let mut n = 0u64;
        for shift in (0..64).step_by(7) {
            let b = *self.buf.get(self.at)?;
            self.at += 1;
            n |= u64::from(b & 0x7f) << shift;
            if b < 0x80 {
                return Some(n);
            }
        }
        None
    }

    fn skip(&mut self, n: usize) -> Option<&'a [u8]> {
        let end = self.at.checked_add(n).filter(|e| *e <= self.buf.len())?;
        let out = &self.buf[self.at..end];
        self.at = end;
        Some(out)
    }
}

impl<'a> Iterator for Fields<'a> {
    type Item = (u64, Value<'a>);

    fn next(&mut self) -> Option<Self::Item> {
        if self.at >= self.buf.len() {
            return None;
        }
        let key = self.varint()?;
        let value = match key & 7 {
            0 => Value::Int(self.varint()?),
            1 => Value::Bytes(self.skip(8)?),
            2 => {
                let n = usize::try_from(self.varint()?).ok()?;
                Value::Bytes(self.skip(n)?)
            }
            5 => Value::Bytes(self.skip(4)?),
            _ => {
                // (Something it doesn't send: the rest unread.)
                self.at = self.buf.len();
                return None;
            }
        };
        Some((key >> 3, value))
    }
}

/// Every message (or string) under field `n`.
fn all(buf: &[u8], n: u64) -> impl Iterator<Item = &[u8]> {
    fields(buf).filter_map(move |(f, v)| match v {
        Value::Bytes(b) if f == n => Some(b),
        _ => None,
    })
}

/// The first message (or string) under field `n`.
fn one(buf: &[u8], n: u64) -> Option<&[u8]> {
    all(buf, n).next()
}

fn text(buf: &[u8], n: u64) -> Option<String> {
    one(buf, n)
        .and_then(|b| std::str::from_utf8(b).ok())
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
}

fn int(buf: &[u8], n: u64) -> Option<u64> {
    fields(buf).find_map(|(f, v)| match v {
        Value::Int(i) if f == n => Some(i),
        _ => None,
    })
}

/// What it answered: its result, or what it said was wrong (its English
/// message: "Not Found", a chapter only its app's subscribers read, a
/// series not shown where you are).
fn success(body: &[u8]) -> Result<&[u8]> {
    if let Some(ok) = one(body, 1) {
        return Ok(ok);
    }
    let said = one(body, 2).and_then(|e| one(e, 2)).map(|popup| {
        let subject = text(popup, 1).unwrap_or_default();
        match text(popup, 2) {
            Some(b) if !subject.is_empty() => format!("{subject}: {b}"),
            Some(b) => b,
            None => subject,
        }
    });
    match said {
        Some(s) if !s.is_empty() => bail!("MANGA Plus says {s}"),
        _ => bail!("MANGA Plus's answer wasn't readable"),
    }
}

// --- Its series ---

/// A series in its list: its ID, name and language (0, English).
#[derive(Clone, Debug, PartialEq)]
struct Title {
    id: u64,
    name: String,
    language: u64,
}

/// Every series in its list (each name's, in each language).
fn titles(body: &[u8]) -> Result<Vec<Title>> {
    let ok = success(body)?;
    let Some(view) = one(ok, 25) else {
        bail!("MANGA Plus's list of series wasn't readable");
    };
    Ok(all(view, 1)
        .flat_map(|group| all(group, 2))
        .filter_map(|t| {
            Some(Title {
                id: int(t, 1).filter(|id| *id > 0)?,
                name: text(t, 2)?,
                language: int(t, 7).unwrap_or(0),
            })
        })
        .collect())
}

/// Its list of series, asked once an hour.
async fn listed(http: &reqwest::Client) -> Result<Vec<Title>> {
    type Kept = (String, Instant, Vec<Title>);
    static KEPT: Mutex<Option<Kept>> = Mutex::new(None);
    let base = Site::MangaPlus.base();
    if let Some((at, when, list)) = KEPT.lock().unwrap().clone()
        && at == base
        && when.elapsed() < TITLES_FOR
    {
        return Ok(list);
    }
    let body = super::get_bytes(http, Site::MangaPlus, &path("title_list/allV2", "")).await?;
    let list = titles(&body)?;
    *KEPT.lock().unwrap() = Some((base, Instant::now(), list.clone()));
    Ok(list)
}

/// The series of one of these names (as `plainly` has them), in English.
pub async fn find(http: &reqwest::Client, wanted: &[String]) -> Result<Option<Series>> {
    if wanted.is_empty() {
        return Ok(None);
    }
    let list = listed(http).await?;
    Ok(pick(&list, wanted))
}

fn pick(list: &[Title], wanted: &[String]) -> Option<Series> {
    // Its first name that's a series' (in the order they're known by).
    wanted.iter().find_map(|w| {
        let t = list
            .iter()
            .find(|t| t.language == 0 && plainly(&t.name) == *w)?;
        Some(Series {
            site: Site::MangaPlus,
            path: t.id.to_string(),
            titles: vec![t.name.clone()],
            official: true,
        })
    })
}

/// Where a series' chapters are asked.
pub fn chapters_path(id: &str) -> String {
    path("title_detailV3", &format!("title_id={id}&clang=eng"))
}

/// A chapter's number in its name ("#012" is 12, "#012.5" 12.5).
fn number(name: &str) -> Option<String> {
    let n = name.trim().strip_prefix('#')?.trim().parse::<f64>().ok()?;
    (n.is_finite() && n >= 0.0).then(|| {
        if n.fract() == 0.0 {
            format!("{n:.0}")
        } else {
            format!("{n}")
        }
    })
}

/// A chapter's own title, past "Chapter 12:" (none when that's all).
fn own_title(sub: &str) -> Option<String> {
    static LEAD: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"(?i)^\s*(?:chapter|ch\.?)\s*\d+(?:\.\d+)?\s*(?:[:\-–—.]\s*)?").unwrap()
    });
    let t = LEAD.replace(sub, "").trim().to_owned();
    (!t.is_empty()).then_some(t)
}

/// A series' chapters free to read: its first and its latest (those
/// between, and those gone, left out).
pub fn chapters(body: &[u8]) -> Result<Vec<Chapter>> {
    let ok = success(body)?;
    let Some(view) = one(ok, 8) else {
        bail!("MANGA Plus's series wasn't readable");
    };
    let mut out: Vec<(Option<String>, Chapter)> = Vec::new();
    for group in all(view, 28) {
        for c in all(group, 2).chain(all(group, 4)) {
            let Some(id) = int(c, 2) else { continue };
            // One with no subtitle has gone.
            let Some(sub) = text(c, 4) else { continue };
            let name = text(c, 3).unwrap_or_default();
            if out.iter().any(|(_, x)| x.id.ends_with(&format!(":{id}"))) {
                continue;
            }
            let published = int(c, 6)
                .and_then(|t| chrono::DateTime::from_timestamp(t as i64, 0))
                .map(|t| t.to_rfc3339_opts(chrono::SecondsFormat::Secs, true));
            out.push((
                number(&name),
                Chapter {
                    id: format!("{}{id}", Site::MangaPlus.prefix()),
                    title: own_title(&sub),
                    lang: "en".into(),
                    published,
                    group: Some("MANGA Plus · official".into()),
                    ..Default::default()
                },
            ));
        }
    }
    // Numbered ones; one not (an extra) only when it's all there is (a
    // oneshot).
    let alone = out.len() == 1;
    Ok(out
        .into_iter()
        .filter_map(|(n, mut c)| {
            if n.is_none() && !alone {
                return None;
            }
            c.number = n;
            Some(c)
        })
        .collect())
}

/// Where a chapter's pages are asked (its best pictures, a spread as two
/// pages, as its reader shows them).
pub fn pages_path(chapter: &str) -> String {
    path(
        "manga_viewer_v3",
        &format!("chapter_id={chapter}&split=yes&img_quality=super_high&clang=eng"),
    )
}

/// A chapter's pictures, each with how it's asked for and undone (the
/// viewer's token, its key) after its '#'.
pub fn pages(body: &[u8]) -> Result<Vec<String>> {
    let ok = success(body)?;
    let Some(viewer) = one(ok, 10) else {
        bail!("MANGA Plus's chapter wasn't readable");
    };
    let token = text(viewer, 19);
    Ok(all(viewer, 1)
        .filter_map(|p| one(p, 1))
        .filter_map(|page| {
            let url = text(page, 1)?;
            let mut how = Vec::new();
            if let Some(key) = text(page, 5) {
                how.push(("xor", key));
            }
            if let Some(t) = &token {
                how.push(("vw", t.clone()));
            }
            Some(super::with_how(&url, &how))
        })
        .collect())
}

#[cfg(test)]
pub mod tests {
    //! MANGA Plus's answers, made here: protobuf as it sends it.

    use super::*;

    /// A message, written as it sends one.
    #[derive(Default)]
    pub struct Msg(pub Vec<u8>);

    impl Msg {
        fn key(&mut self, n: u64, wire: u64) {
            self.varint((n << 3) | wire);
        }

        fn varint(&mut self, mut v: u64) {
            loop {
                let b = (v & 0x7f) as u8;
                v >>= 7;
                if v == 0 {
                    self.0.push(b);
                    return;
                }
                self.0.push(b | 0x80);
            }
        }

        pub fn int(mut self, n: u64, v: u64) -> Self {
            self.key(n, 0);
            self.varint(v);
            self
        }

        pub fn bytes(mut self, n: u64, v: &[u8]) -> Self {
            self.key(n, 2);
            self.varint(v.len() as u64);
            self.0.extend_from_slice(v);
            self
        }

        pub fn text(self, n: u64, v: &str) -> Self {
            self.bytes(n, v.as_bytes())
        }

        pub fn msg(self, n: u64, m: Msg) -> Self {
            self.bytes(n, &m.0)
        }
    }

    /// Its list of series: (ID, name, language).
    pub fn title_list(list: &[(u64, &str, u64)]) -> Vec<u8> {
        let mut view = Msg::default();
        for (id, name, lang) in list {
            let mut t = Msg::default()
                .int(1, *id)
                .text(2, name)
                .text(3, "Mika Sato");
            if *lang != 0 {
                t = t.int(7, *lang);
            }
            view = view.msg(1, Msg::default().text(1, name).msg(2, t));
        }
        Msg::default().msg(1, Msg::default().msg(25, view)).0
    }

    /// A chapter: (ID, name, subtitle; none when it's gone).
    pub fn chapter(id: u64, name: &str, sub: Option<&str>) -> Msg {
        let mut c = Msg::default().int(1, 100001).int(2, id).text(3, name);
        if let Some(s) = sub {
            c = c.text(4, s);
        }
        c.int(6, 1_790_000_000).int(7, 2_145_884_400)
    }

    /// A series' page: its groups of chapters, each (first, between,
    /// latest).
    pub fn title_detail(groups: Vec<(Vec<Msg>, Vec<Msg>, Vec<Msg>)>) -> Vec<u8> {
        let mut view = Msg::default().msg(1, Msg::default().int(1, 100001).text(2, "Lamp Street"));
        for (first, mid, last) in groups {
            let mut g = Msg::default().text(1, "50");
            for c in first {
                g = g.msg(2, c);
            }
            for c in mid {
                g = g.msg(3, c);
            }
            for c in last {
                g = g.msg(4, c);
            }
            view = view.msg(28, g);
        }
        Msg::default().msg(1, Msg::default().msg(8, view)).0
    }

    /// A chapter's pages: (address, key), and the viewer's token.
    pub fn viewer(pages: &[(&str, &str)], token: &str) -> Vec<u8> {
        let mut v = Msg::default();
        for (url, key) in pages {
            let page = Msg::default()
                .text(1, url)
                .int(2, 1400)
                .int(3, 2100)
                .text(5, key);
            v = v.msg(1, Msg::default().msg(1, page));
        }
        // (The last page's banners: not a page.)
        v = v.msg(1, Msg::default().msg(3, Msg::default().text(1, "next")));
        v = v.int(9, 100001).text(19, token);
        Msg::default().msg(1, Msg::default().msg(10, v)).0
    }

    /// What it says when something's wrong.
    pub fn error(subject: &str, body: &str) -> Vec<u8> {
        let popup = Msg::default().text(1, subject).text(2, body);
        Msg::default().msg(2, Msg::default().msg(2, popup)).0
    }

    #[test]
    fn reads_its_protobuf() {
        let list = titles(&title_list(&[
            (100001, "Lamp Street", 0),
            (200001, "Calle Lámpara", 1),
            (100002, "Night Tide", 0),
        ]))
        .unwrap();
        assert_eq!(list.len(), 3);
        assert_eq!(
            list[1],
            Title {
                id: 200001,
                name: "Calle Lámpara".into(),
                language: 1
            }
        );
        let found = pick(&list, &["night tide".into()]).unwrap();
        assert_eq!((found.path.as_str(), found.official), ("100002", true));
        // Only English series.
        assert!(pick(&list, &["calle lámpara".into()]).is_none());

        let detail = title_detail(vec![
            (
                vec![
                    chapter(1001, "#001", Some("Chapter 1: The Lamp")),
                    chapter(1002, "#002", Some("Chapter 2")),
                ],
                vec![chapter(1003, "#003", Some("Chapter 3: Locked"))],
                vec![],
            ),
            (
                vec![],
                vec![],
                vec![
                    chapter(1039, "#039", None),
                    chapter(1040, "#040", Some("Chapter 40 - Tides")),
                    chapter(1041, "#040.5", Some("Extra")),
                    chapter(1042, "ex", Some("Bonus")),
                ],
            ),
        ]);
        let list = chapters(&detail).unwrap();
        let got: Vec<(&str, Option<&str>, Option<&str>)> = list
            .iter()
            .map(|c| (c.id.as_str(), c.number.as_deref(), c.title.as_deref()))
            .collect();
        assert_eq!(
            got,
            [
                ("mplus:1001", Some("1"), Some("The Lamp")),
                ("mplus:1002", Some("2"), None),
                ("mplus:1040", Some("40"), Some("Tides")),
                ("mplus:1041", Some("40.5"), Some("Extra")),
            ],
            "the subscription's (between) and gone ones left out, as is an extra"
        );
        assert_eq!(list[0].group.as_deref(), Some("MANGA Plus · official"));
        assert_eq!(list[0].published.as_deref(), Some("2026-09-21T14:13:20Z"));
        // A oneshot: its one chapter, numbered none.
        let one = chapters(&title_detail(vec![(
            vec![chapter(1500, "One-shot", Some("Night Tide Special"))],
            vec![],
            vec![],
        )]))
        .unwrap();
        assert_eq!(one.len(), 1);
        assert_eq!(one[0].number, None);

        let urls = pages(&viewer(
            &[
                ("https://img.example/1.jpg?hash=a", "0a0b"),
                ("https://img.example/2.jpg", "0c"),
            ],
            "tok123",
        ))
        .unwrap();
        assert_eq!(
            urls,
            [
                "https://img.example/1.jpg?hash=a#xor=0a0b&vw=tok123",
                "https://img.example/2.jpg#xor=0c&vw=tok123",
            ]
        );
        let e = chapters(&error("Not Found", "Something went wrong.(11103)")).unwrap_err();
        assert_eq!(
            e.to_string(),
            "MANGA Plus says Not Found: Something went wrong.(11103)"
        );
        assert!(chapters(b"\xff\xff\xff").is_err());
    }
}
