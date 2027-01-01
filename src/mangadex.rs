//! MangaDex (api.mangadex.org): a manga found by its AniList link, its
//! chapters in a language (one per number), and where a chapter's pages
//! are. Its limits are kept to: the API about four requests a second, its
//! page servers' addresses fewer than 40 a minute; and it's told who's
//! asking (the app's name, nothing about you).

use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde_json::Value;

use crate::net::Throttle;

/// The API's requests, a quarter second apart.
static API: Throttle = Throttle::new(Duration::from_millis(250));
/// Asking where a chapter's pages are: under 40 a minute.
static AT_HOME: Throttle = Throttle::new(Duration::from_millis(1600));

/// Where requests go instead (tests).
#[cfg(test)]
pub static BASE: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

fn base() -> String {
    #[cfg(test)]
    if let Some(b) = BASE.lock().unwrap().clone() {
        return b;
    }
    "https://api.mangadex.org".into()
}

/// Where covers are.
fn uploads() -> String {
    #[cfg(test)]
    if let Some(b) = BASE.lock().unwrap().clone() {
        return b;
    }
    "https://uploads.mangadex.org".into()
}

/// A manga on MangaDex.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Title {
    pub id: String,
    pub title: String,
}

/// A chapter on MangaDex.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Chapter {
    pub id: String,
    pub volume: Option<String>,
    /// "12", "12.5"; none for a oneshot.
    pub number: Option<String>,
    pub title: Option<String>,
    /// MangaDex's code ("en").
    pub lang: String,
    pub pages: u32,
    /// When it went up ("2024-03-01T…").
    pub published: Option<String>,
    /// The scanlation group's name.
    pub group: Option<String>,
    /// Read on another site (its publisher's): MangaDex has no pages.
    pub external: Option<String>,
    /// The last chapter it holds, when it's several in one (a book of
    /// chapters 1-3): it's numbered by its first.
    pub to: Option<String>,
}

/// A chapter only on disk (not MangaDex's) has an ID that starts so.
pub const LOCAL: &str = "local:";
/// One only a torrent has (or MangaDex only links to): so.
pub const TORRENT: &str = "torrent:";

impl Chapter {
    /// What it's known by in the library: its number, else its ID (one on
    /// disk: what it's known by there, "v2").
    pub fn key(&self) -> String {
        self.number.clone().unwrap_or_else(|| {
            (self.id.strip_prefix(LOCAL))
                .or_else(|| self.id.strip_prefix(TORRENT))
                .unwrap_or(&self.id)
                .to_owned()
        })
    }

    /// Its number, to sort by (a oneshot first).
    pub fn order(&self) -> f64 {
        self.number
            .as_deref()
            .and_then(|n| n.parse::<f64>().ok())
            .unwrap_or(-1.0)
    }

    /// "Chapter 12.5", "Volume 3" (a whole volume), "Oneshot".
    pub fn label(&self) -> String {
        match (&self.number, &self.volume) {
            // A site's whole book, its chapters not counted.
            _ if self.to.is_none()
                && self
                    .group
                    .as_deref()
                    .is_some_and(|g| g.ends_with("whole book")) =>
            {
                "Whole book".into()
            }
            (Some(n), _) if let Some(to) = &self.to => format!("Chapters {n}–{to}"),
            (Some(n), _) => format!("Chapter {n}"),
            (None, Some(v)) if self.id.starts_with(LOCAL) || self.id.starts_with(TORRENT) => {
                format!("Volume {v}")
            }
            (None, _) => "Oneshot".into(),
        }
    }

    /// Its volume's number, if anyone says.
    pub fn volume_number(&self) -> Option<u32> {
        self.volume
            .as_deref()
            .and_then(|v| v.parse::<f64>().ok())
            .map(|v| v.floor() as u32)
    }

    /// The list's chapter count it makes (12.5 counts as 12).
    pub fn whole(&self) -> Option<u32> {
        let n = self
            .to
            .as_deref()
            .and_then(|t| t.parse::<f64>().ok())
            .unwrap_or_else(|| self.order());
        (n >= 1.0).then(|| n.floor() as u32)
    }

    /// The chapters it holds, first and last (one: the same).
    pub fn span(&self) -> Option<(f64, f64)> {
        let a = self.number.as_deref()?.parse::<f64>().ok()?;
        let b = self
            .to
            .as_deref()
            .and_then(|t| t.parse::<f64>().ok())
            .unwrap_or(a);
        Some((a, b.max(a)))
    }
}

/// Where a chapter's pages are: a page server, and the pages' files.
#[derive(Clone, Debug, PartialEq)]
pub struct Pages {
    pub base: String,
    pub hash: String,
    pub files: Vec<String>,
}

impl Pages {
    pub fn urls(&self) -> Vec<String> {
        self.files
            .iter()
            .map(|f| format!("{}/data/{}/{f}", self.base, self.hash))
            .collect()
    }
}

/// MangaDex's code for a language the app knows by its ISO 639-2 code.
pub fn language(code: &str) -> &'static str {
    match code {
        "spa" => "es-la",
        "por" => "pt-br",
        "fre" => "fr",
        "ger" => "de",
        "ita" => "it",
        "rus" => "ru",
        "ara" => "ar",
        "chi" => "zh",
        "kor" => "ko",
        "ind" => "id",
        "may" => "ms",
        "tha" => "th",
        "vie" => "vi",
        "pol" => "pl",
        "tur" => "tr",
        "dut" => "nl",
        "swe" => "sv",
        "hin" => "hi",
        "jpn" => "ja",
        _ => "en",
    }
}

/// A MangaDex language's name ("en" is English).
pub fn language_name(code: &str) -> String {
    crate::prefs::LANGUAGES
        .iter()
        .find(|iso| language(iso) == code)
        .map_or_else(|| code.to_owned(), |iso| crate::remux::language_name(iso))
}

/// Content ratings to ask for. MangaDex calls much that's for grown-ups
/// but not 18+ "erotica" (AniList, which decides what's 18+ here, doesn't
/// count it): pornographic ones only with 18+ on.
fn ratings(adult: bool) -> Vec<(&'static str, String)> {
    let mut r = vec!["safe", "suggestive", "erotica"];
    if adult {
        r.push("pornographic");
    }
    r.into_iter()
        .map(|v| ("contentRating[]", v.to_owned()))
        .collect()
}

/// GET an API path, as MangaDex wants it asked: spaced, waiting when it
/// says (429), its errors said.
async fn get(
    http: &reqwest::Client,
    throttle: &Throttle,
    path: &str,
    query: &[(&str, String)],
) -> Result<Value> {
    let url = format!("{}{path}", base());
    for _ in 0..3 {
        throttle.wait().await;
        let resp = http
            .get(&url)
            .query(query)
            .send()
            .await
            .context("couldn't reach MangaDex")?;
        let status = resp.status();
        if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
            let wait = resp
                .headers()
                .get("x-ratelimit-retry-after")
                .and_then(|v| v.to_str().ok()?.parse::<i64>().ok())
                .map(|at| (at - chrono::Utc::now().timestamp()).clamp(1, 60) as u64)
                .or_else(|| {
                    resp.headers()
                        .get("retry-after")
                        .and_then(|v| v.to_str().ok()?.parse::<u64>().ok())
                })
                .unwrap_or(5);
            throttle.hold(Duration::from_secs(wait));
            continue;
        }
        let body: Value = resp
            .json()
            .await
            .with_context(|| format!("MangaDex sent an unexpected response (HTTP {status})"))?;
        if body["result"] == "error" || !status.is_success() {
            let detail = body["errors"][0]["detail"]
                .as_str()
                .or(body["errors"][0]["title"].as_str())
                .unwrap_or("no reason given");
            bail!("MangaDex refused the request (HTTP {status}): {detail}");
        }
        return Ok(body);
    }
    bail!("MangaDex is busy; try again in a minute")
}

/// The manga MangaDex links to an AniList ID, looked for by each of its
/// titles in turn; none if MangaDex hasn't got it (or hasn't linked it).
pub async fn find(
    http: &reqwest::Client,
    titles: &[&str],
    anilist_id: u64,
    adult: bool,
) -> Result<Option<Title>> {
    let found = linked(http, titles, anilist_id, adult).await?;
    Ok(found.map(|(m, asked)| {
        let titles = &m["attributes"]["title"];
        let title = titles["en"]
            .as_str()
            .or_else(|| titles.as_object()?.values().next()?.as_str())
            .unwrap_or(&asked)
            .to_owned();
        Title {
            id: m["id"].as_str().unwrap_or_default().to_owned(),
            title,
        }
    }))
}

/// [`find`]'s manga as MangaDex has it (its main cover with it), and the
/// title it was found by.
async fn linked(
    http: &reqwest::Client,
    titles: &[&str],
    anilist_id: u64,
    adult: bool,
) -> Result<Option<(Value, String)>> {
    let want = anilist_id.to_string();
    let mut asked = Vec::new();
    for t in titles.iter().map(|t| t.trim()).filter(|t| !t.is_empty()) {
        if asked.contains(&t) {
            continue;
        }
        asked.push(t);
        let mut query = vec![
            ("title", t.to_owned()),
            ("limit", "20".into()),
            ("order[relevance]", "desc".into()),
            ("includes[]", "cover_art".into()),
        ];
        query.extend(ratings(adult));
        let mut body = get(http, &API, "/manga", &query).await?;
        let found = (body["data"].as_array_mut().into_iter().flatten())
            .find(|m| m["attributes"]["links"]["al"].as_str() == Some(want.as_str()));
        if let Some(m) = found {
            return Ok(Some((m.take(), t.to_owned())));
        }
    }
    Ok(None)
}

/// An 18+ manga's cover as it was printed, found as [`find`] does (or by
/// `known`, its MangaDex ID): its first volume's, which is the one AniList
/// shows, else its main one. None if MangaDex hasn't got it.
pub async fn cover(
    http: &reqwest::Client,
    titles: &[&str],
    anilist_id: u64,
    known: Option<&str>,
) -> Result<Option<String>> {
    let manga = match known {
        Some(id) => {
            let query = [("includes[]", "cover_art".to_owned())];
            let mut body = get(http, &API, &format!("/manga/{id}"), &query).await?;
            body["data"].take()
        }
        None => match linked(http, titles, anilist_id, true).await? {
            Some((m, _)) => m,
            None => return Ok(None),
        },
    };
    let Some(id) = manga["id"].as_str() else {
        return Ok(None);
    };
    let Some(main) = (manga["relationships"].as_array().into_iter().flatten())
        .find(|r| r["type"] == "cover_art")
        .map(|r| &r["attributes"])
        .filter(|a| a["fileName"].is_string())
    else {
        return Ok(None);
    };
    // (Its main cover is often its latest volume's.)
    let mut file = main["fileName"].clone();
    if main["volume"].as_str().is_some_and(|v| v != "1") {
        let query = [
            ("manga[]", id.to_owned()),
            ("order[volume]", "asc".to_owned()),
            ("limit", "100".to_owned()),
        ];
        let body = get(http, &API, "/cover", &query).await?;
        let first = (body["data"].as_array().into_iter().flatten())
            .map(|c| &c["attributes"])
            .find(|a| {
                a["volume"] == "1"
                    && a["locale"] == manga["attributes"]["originalLanguage"]
                    && a["fileName"].is_string()
            });
        if let Some(first) = first {
            file = first["fileName"].clone();
        }
    }
    Ok(file
        .as_str()
        .map(|f| format!("{}/covers/{id}/{f}.512.jpg", uploads())))
}

/// Which volume each of a manga's chapters is in, as MangaDex has it in
/// any language (an English chapter often says none; another language's
/// says): chapter number, volume. Its first volume a chapter's in.
pub async fn volumes(http: &reqwest::Client, manga_id: &str) -> Result<Vec<(f64, String)>> {
    let body = get(http, &API, &format!("/manga/{manga_id}/aggregate"), &[]).await?;
    Ok(aggregate_volumes(&body))
}

/// [`volumes`] from MangaDex's answer.
fn aggregate_volumes(body: &Value) -> Vec<(f64, String)> {
    let Some(volumes) = body["volumes"].as_object() else {
        return Vec::new();
    };
    let mut numbered: Vec<(f64, &String, &Value)> = volumes
        .iter()
        .filter_map(|(k, v)| Some((k.parse::<f64>().ok()?, k, v)))
        .collect();
    numbered.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out: Vec<(f64, String)> = Vec::new();
    for (_, name, v) in numbered {
        for n in v["chapters"]
            .as_object()
            .into_iter()
            .flat_map(|c| c.keys())
            .filter_map(|c| c.parse::<f64>().ok())
        {
            if !out.iter().any(|(x, _)| *x == n) {
                out.push((n, name.clone()));
            }
        }
    }
    out
}

/// A manga's chapters in a language (MangaDex's code), in order, every
/// group's.
pub async fn feed(
    http: &reqwest::Client,
    manga_id: &str,
    lang: &str,
    adult: bool,
) -> Result<Vec<Chapter>> {
    const PAGE: usize = 500;
    let mut out = Vec::new();
    let mut offset = 0;
    loop {
        let mut query = vec![
            ("translatedLanguage[]", lang.to_owned()),
            ("order[volume]", "asc".into()),
            ("order[chapter]", "asc".into()),
            ("includes[]", "scanlation_group".into()),
            ("limit", PAGE.to_string()),
            ("offset", offset.to_string()),
        ];
        query.extend(ratings(adult));
        let body = get(http, &API, &format!("/manga/{manga_id}/feed"), &query).await?;
        let data = body["data"].as_array().cloned().unwrap_or_default();
        out.extend(data.iter().map(chapter_of));
        offset += data.len();
        let total = body["total"].as_u64().unwrap_or(0) as usize;
        if data.len() < PAGE || offset >= total || offset >= 10_000 {
            break;
        }
    }
    Ok(out)
}

/// A chapter as MangaDex's feed has it.
fn chapter_of(c: &Value) -> Chapter {
    let text = |v: &Value| v.as_str().filter(|s| !s.is_empty()).map(str::to_owned);
    let a = &c["attributes"];
    Chapter {
        id: text(&c["id"]).unwrap_or_default(),
        volume: text(&a["volume"]),
        number: text(&a["chapter"]),
        title: text(&a["title"]),
        lang: text(&a["translatedLanguage"]).unwrap_or_default(),
        pages: a["pages"].as_u64().unwrap_or(0) as u32,
        published: text(&a["publishAt"]),
        group: c["relationships"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|r| r["type"] == "scanlation_group")
            .and_then(|r| text(&r["attributes"]["name"])),
        external: text(&a["externalUrl"]),
        to: None,
    }
}

/// A manga's latest chapters (its last hundred) in any of these languages,
/// newest first, each with when it could be read (Unix time): for the
/// library's calendar. When it could be read, not when it's said to be
/// published (a publisher's chapter MangaDex only links to can say a year
/// far ahead); none still to come.
pub async fn recent(
    http: &reqwest::Client,
    manga_id: &str,
    langs: &[&str],
    adult: bool,
) -> Result<Vec<(Chapter, i64)>> {
    let mut query: Vec<(&str, String)> = langs
        .iter()
        .map(|l| ("translatedLanguage[]", (*l).to_owned()))
        .collect();
    query.extend([
        ("order[readableAt]", "desc".to_owned()),
        ("includeFuturePublishAt", "0".to_owned()),
        ("includes[]", "scanlation_group".to_owned()),
        ("limit", "100".to_owned()),
    ]);
    query.extend(ratings(adult));
    let body = get(http, &API, &format!("/manga/{manga_id}/feed"), &query).await?;
    Ok(dated(&body))
}

/// [`recent`]'s chapters from MangaDex's answer (any it can't date left
/// out).
fn dated(body: &Value) -> Vec<(Chapter, i64)> {
    (body["data"].as_array().into_iter().flatten())
        .filter_map(|c| {
            let at = c["attributes"]["readableAt"].as_str()?;
            let at = chrono::DateTime::parse_from_rfc3339(at).ok()?;
            Some((chapter_of(c), at.timestamp()))
        })
        .collect()
}

/// Where a chapter's pages are now (the addresses last a while: ask again
/// when they stop working).
pub async fn pages(http: &reqwest::Client, chapter_id: &str) -> Result<Pages> {
    let body = get(
        http,
        &AT_HOME,
        &format!("/at-home/server/{chapter_id}"),
        &[],
    )
    .await?;
    let files: Vec<String> = body["chapter"]["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|f| f.as_str().map(str::to_owned))
        .collect();
    let (Some(base), Some(hash)) = (body["baseUrl"].as_str(), body["chapter"]["hash"].as_str())
    else {
        bail!("MangaDex didn't say where to find the chapter's pages");
    };
    if files.is_empty() {
        bail!("MangaDex has no pages for this chapter");
    }
    Ok(Pages {
        base: base.to_owned(),
        hash: hash.to_owned(),
        files,
    })
}

/// One chapter a number, in order: for each the best there is, whichever
/// group it's from (every chapter there is, at its best, comes before one
/// group throughout): one MangaDex has the pages of (not only a link to
/// its publisher), then the fullest (most pages), then the newest upload (a
/// group's improved one).
pub fn pick(all: Vec<Chapter>) -> Vec<Chapter> {
    let rank = |c: &Chapter| (c.external.is_none(), c.pages, c.published.clone());
    let mut by_key: Vec<Chapter> = Vec::new();
    for c in all {
        match by_key.iter_mut().find(|b| b.key() == c.key()) {
            Some(b) if rank(&c) > rank(b) => *b = c,
            Some(_) => {}
            None => by_key.push(c),
        }
    }
    by_key.sort_by(|a, b| a.order().total_cmp(&b.order()));
    by_key
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock_http::{mock, reply};
    use serde_json::json;

    fn chapter(id: &str, n: Option<&str>, group: &str, pages: u32) -> Value {
        json!({"id": id, "type": "chapter", "attributes": {
            "volume": "1", "chapter": n, "title": format!("Part {id}"),
            "translatedLanguage": "en", "pages": pages, "publishAt": "2024-03-01T00:00:00+00:00",
            "externalUrl": if pages == 0 { json!("https://publisher.example/read") } else { Value::Null }},
            "relationships": [{"type": "scanlation_group", "attributes": {"name": group}}]})
    }

    /// The calendar's chapters: dated by when they could be read, not by a
    /// publisher's far-off date; one without a date left out.
    #[test]
    fn recent_chapters_dated_by_when_readable() {
        let mut far = chapter("p9", Some("9"), "Publisher", 0);
        far["attributes"]["publishAt"] = json!("2037-12-31T15:00:00+00:00");
        far["attributes"]["readableAt"] = json!("2026-11-30T15:00:00+00:00");
        let mut near = chapter("a10", Some("10"), "Ink Scans", 20);
        near["attributes"]["readableAt"] = json!("2026-12-02T09:30:00+00:00");
        let undated = chapter("a11", Some("11"), "Ink Scans", 20);
        let got = dated(&json!({"result": "ok", "data": [near, far, undated]}));
        let seen: Vec<(Option<&str>, i64)> = got
            .iter()
            .map(|(c, at)| (c.number.as_deref(), *at))
            .collect();
        assert_eq!(
            seen,
            [(Some("10"), 1_796_203_800), (Some("9"), 1_796_050_800)]
        );
        assert_eq!(
            got[1].0.external.as_deref(),
            Some("https://publisher.example/read")
        );
    }

    /// An 18+ manga's cover: its first volume's in its own language, when
    /// its main one's a later volume's; asked of only when it has to be.
    #[test]
    fn finds_covers_of_the_first_volume() {
        let _net = crate::mock_http::mocked();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let asked = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let log = asked.clone();
        let server = rt.block_on(mock(move |req| {
            let path = req.target.split('?').next().unwrap().to_owned();
            log.lock().unwrap().push(path.clone());
            let manga = |id: &str, al: &str, volume: Value, file: &str| {
                json!({"id": id, "attributes": {"title": {"en": "Ink Road"}, "links": {"al": al},
                        "originalLanguage": "ja"},
                    "relationships": [{"type": "author", "id": "x"},
                        {"type": "cover_art", "attributes": {"volume": volume, "fileName": file}}]})
            };
            let later = manga("md-1", "30001", json!("7"), "seven.jpg");
            match path.as_str() {
                "/manga" => {
                    assert!(req.target.contains("pornographic"), "{}", req.target);
                    assert_eq!(req.query()["includes[]"], "cover_art");
                    let bare = json!({"id": "md-3", "attributes": {"links": {"al": "30003"}},
                        "relationships": []});
                    let only = manga("md-2", "30002", Value::Null, "only.png");
                    reply(200, json!({"result": "ok", "data": [later, only, bare]}))
                }
                "/manga/md-1" => reply(200, json!({"result": "ok", "data": later})),
                "/cover" => {
                    assert_eq!(req.query()["manga[]"], "md-1");
                    let cover = |volume: &str, locale: &str, file: &str| {
                        json!({"attributes": {"volume": volume, "locale": locale, "fileName": file}})
                    };
                    reply(200, json!({"result": "ok", "data": [
                        cover("1", "en", "one-en.jpg"), cover("1", "ja", "one.jpg"),
                        cover("2", "ja", "two.jpg")]}))
                }
                _ => reply(404, json!({"result": "error", "errors": [{"title": "Not found"}]})),
            }
        }));
        *BASE.lock().unwrap() = Some(server.clone());
        let http = reqwest::Client::new();
        let find = |id: u64, known: Option<&str>| {
            asked.lock().unwrap().clear();
            let found = rt.block_on(cover(&http, &["Ink Road"], id, known));
            (found, asked.lock().unwrap().clone())
        };
        let first = Some(format!("{server}/covers/md-1/one.jpg.512.jpg"));
        let (found, asked_for) = find(30001, None);
        assert_eq!(found.unwrap(), first);
        assert_eq!(asked_for, ["/manga", "/cover"]);
        // Its MangaDex ID known: not looked for.
        let (found, asked_for) = find(30001, Some("md-1"));
        assert_eq!(found.unwrap(), first);
        assert_eq!(asked_for, ["/manga/md-1", "/cover"]);
        // One with a single cover; one with none; one MangaDex hasn't got.
        let (found, asked_for) = find(30002, None);
        let only = format!("{server}/covers/md-2/only.png.512.jpg");
        assert_eq!(found.unwrap(), Some(only));
        assert_eq!(asked_for, ["/manga"]);
        assert_eq!(find(30003, None).0.unwrap(), None);
        assert_eq!(find(30009, None).0.unwrap(), None);
        *BASE.lock().unwrap() = None;
    }

    #[test]
    fn finds_by_anilist_reads_the_feed_and_pages() {
        let _net = crate::mock_http::mocked();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let asked = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let log = asked.clone();
        let server = rt.block_on(mock(move |req| {
            let path = req.target.split('?').next().unwrap().to_owned();
            log.lock().unwrap().push(req.target.clone());
            match path.as_str() {
                "/manga" => {
                    let q = req.query();
                    // Found by its second title (the first finds others).
                    if q["title"] == "Ink Road" {
                        return reply(200, json!({"result": "ok", "data": [
                            {"id": "other", "attributes": {"title": {"en": "Ink Road Gaiden"}, "links": {"al": "999"}}},
                            {"id": "nolinks", "attributes": {"title": {"en": "Ink"}, "links": null}}]}));
                    }
                    reply(200, json!({"result": "ok", "data": [
                        {"id": "md-1", "attributes": {"title": {"ko": "Meok-gil"}, "links": {"al": "30001", "mal": "5"}}}]}))
                }
                "/manga/md-1/feed" => {
                    let q = req.query();
                    assert_eq!(q["translatedLanguage[]"], "en");
                    if q["offset"] == "0" {
                        let mut data: Vec<Value> = (0..500)
                            .map(|i| chapter(&format!("a{i}"), Some(&(i + 1).to_string()), "Ink Scans", 20))
                            .collect();
                        // Another group's chapter 2, a publisher's chapter 3.
                        data.push(chapter("b2", Some("2"), "Lone Reader", 18));
                        data.push(chapter("p3", Some("3"), "Publisher", 0));
                        reply(200, json!({"result": "ok", "data": data, "total": 503}))
                    } else {
                        reply(200, json!({"result": "ok", "data": [chapter("x", Some("2.5"), "Lone Reader", 9)], "total": 503}))
                    }
                }
                "/at-home/server/a0" => reply(200, json!({"result": "ok", "baseUrl": "https://node.example",
                    "chapter": {"hash": "h1", "data": ["1.png", "2.jpg"], "dataSaver": []}})),
                _ => reply(404, json!({"result": "error", "errors": [{"title": "Not found", "detail": "No such chapter"}]})),
            }
        }));
        *BASE.lock().unwrap() = Some(server);
        let http = reqwest::Client::new();
        rt.block_on(async {
            let t = find(&http, &["Ink Road", "Meok-gil", "Meok-gil"], 30001, false)
                .await
                .unwrap()
                .expect("linked to AniList");
            assert_eq!(
                t,
                Title {
                    id: "md-1".into(),
                    title: "Meok-gil".into()
                }
            );
            assert!(
                find(&http, &["Ink Road"], 4, false)
                    .await
                    .unwrap()
                    .is_none()
            );

            let all = feed(&http, "md-1", "en", false).await.unwrap();
            assert_eq!(all.len(), 503, "both pages");
            let picked = pick(all);
            assert_eq!(picked.len(), 501, "one a number (2.5 too)");
            assert_eq!(
                picked[1].group.as_deref(),
                Some("Ink Scans"),
                "the fuller one"
            );
            assert_eq!(picked[2].key(), "2.5");
            assert_eq!(picked[3].external, None, "a group's before the publisher's");
            assert_eq!(
                (picked[2].whole(), picked[0].label()),
                (Some(2), "Chapter 1".to_owned())
            );

            let p = pages(&http, "a0").await.unwrap();
            assert_eq!(
                p.urls(),
                [
                    "https://node.example/data/h1/1.png",
                    "https://node.example/data/h1/2.jpg"
                ]
            );
            let e = pages(&http, "gone").await.unwrap_err();
            assert!(format!("{e:#}").contains("No such chapter"), "{e:#}");
        });
        let asked = asked.lock().unwrap();
        assert!(asked.iter().all(|t| !t.contains("pornographic")), "18+ off");
        assert!(
            asked
                .iter()
                .filter(|t| t.starts_with("/manga?"))
                .all(|t| t.contains("erotica"))
        );
        *BASE.lock().unwrap() = None;
    }

    /// Each chapter at its best, whoever's it is.
    #[test]
    fn knows_volumes_from_any_language() {
        let body = serde_json::json!({"result": "ok", "volumes": {
            "1": {"volume": "1", "chapters": {"1": {}, "2": {}, "2.5": {}}},
            "2": {"volume": "2", "chapters": {"3": {}, "4": {}}},
            "none": {"volume": "none", "chapters": {"1": {}, "5": {}}},
        }});
        let mut got = aggregate_volumes(&body);
        got.sort_by(|a, b| a.0.total_cmp(&b.0));
        let want: Vec<(f64, String)> = [(1.0, "1"), (2.0, "1"), (2.5, "1"), (3.0, "2"), (4.0, "2")]
            .into_iter()
            .map(|(n, v)| (n, v.to_owned()))
            .collect();
        assert_eq!(got, want, "a volume's, not none's");
        assert!(aggregate_volumes(&serde_json::json!({"volumes": []})).is_empty());
    }

    #[test]
    fn picks_each_chapter_at_its_best() {
        let c = |id: &str, n: &str, group: &str, pages: u32, at: &str| Chapter {
            id: id.into(),
            number: Some(n.into()),
            group: Some(group.into()),
            pages,
            published: Some(at.into()),
            ..Default::default()
        };
        let picked = pick(vec![
            c("a1", "1", "Most Chapters", 18, "2024-01-01"),
            c("a2", "2", "Most Chapters", 18, "2024-01-08"),
            c("b2", "2", "Careful Scans", 22, "2024-01-09"),
            c("a3", "3", "Most Chapters", 20, "2024-01-15"),
            c("b3", "3", "Careful Scans", 20, "2024-03-01"),
        ]);
        let ids: Vec<&str> = picked.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(
            ids,
            ["a1", "b2", "b3"],
            "fuller, then newer: not one group throughout"
        );
    }

    #[test]
    fn languages_and_keys() {
        assert_eq!(language("eng"), "en");
        assert_eq!(language("por"), "pt-br");
        assert_eq!(language("xyz"), "en");
        assert_eq!(language_name("en"), "English");
        assert_eq!(language_name("pt-br"), "Portuguese");
        let oneshot = Chapter {
            id: "z".into(),
            ..Default::default()
        };
        assert_eq!(
            (oneshot.key(), oneshot.label(), oneshot.whole()),
            ("z".into(), "Oneshot".into(), None)
        );
    }

    /// The real MangaDex (names and counts only; no pages fetched).
    #[test]
    #[ignore = "network"]
    fn live_mangadex() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let http = reqwest::Client::builder()
            .user_agent(concat!("ichioshi/", env!("CARGO_PKG_VERSION")))
            .build()
            .unwrap();
        rt.block_on(async {
            let t = find(&http, &["Berserk"], 30002, false)
                .await
                .unwrap()
                .unwrap();
            let all = feed(&http, &t.id, "en", false).await.unwrap();
            let picked = pick(all.clone());
            println!(
                "{}: {} chapters, {} picked; first {:?} by {:?}",
                t.title,
                all.len(),
                picked.len(),
                picked[0].label(),
                picked[0].group
            );
            let readable = picked
                .iter()
                .find(|c| c.pages > 0 && c.external.is_none())
                .unwrap();
            let p = pages(&http, &readable.id).await.unwrap();
            println!("{}: {} pages", readable.label(), p.files.len());
            assert_eq!(p.files.len() as u32, readable.pages);
        });
    }

    /// The real MangaDex, for the library's calendar: a manga with a
    /// chapter out lately (the latest in English, whichever it is), and
    /// its chapters dated (counts and dates only). Two requests.
    #[test]
    #[ignore = "network"]
    fn live_recent_chapters() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let http = reqwest::Client::builder()
            .user_agent(concat!("ichioshi/", env!("CARGO_PKG_VERSION")))
            .build()
            .unwrap();
        rt.block_on(async {
            let latest = get(
                &http,
                &API,
                "/chapter",
                &[
                    ("limit", "1".into()),
                    ("translatedLanguage[]", "en".into()),
                    ("order[readableAt]", "desc".into()),
                    ("includeFuturePublishAt", "0".into()),
                    ("contentRating[]", "safe".into()),
                ],
            )
            .await
            .unwrap();
            let manga = (latest["data"][0]["relationships"]
                .as_array()
                .unwrap()
                .iter())
            .find(|r| r["type"] == "manga")
            .and_then(|r| r["id"].as_str())
            .unwrap()
            .to_owned();
            let dated = recent(&http, &manga, &["en"], false).await.unwrap();
            let now = chrono::Utc::now().timestamp();
            let newest = dated.iter().map(|(_, at)| *at).max().unwrap();
            println!(
                "{} chapters dated; newest {} ({}h ago), {:?}",
                dated.len(),
                chrono::DateTime::from_timestamp(newest, 0).unwrap(),
                (now - newest) / 3600,
                dated[0].0.label()
            );
            assert!(now - newest < 7 * 86_400, "out this week");
            assert!(dated.iter().all(|(_, at)| *at <= now), "none still to come");
        });
    }
}
