//! Download sites for visual novels: Kimochi Gaming (kimochi.info) and
//! Ryuugames (www.ryuugames.com), WordPress blogs with a post for each game
//! and its download links on file hosts (filehosts).
//!
//! A visual novel's posts are found by its titles with the site's own
//! search (its REST API, else its search page; past a browser check, that
//! page read in the browser, quietly). A post is the visual novel's when it
//! links its VNDB page, or, linking none, has one of its titles (the
//! bracketed notes, "English Patched" and its version left out).
//!
//! A post's links are read from its page (its article, not its comments or
//! sidebars; a link carrying a file host's address in its query unwrapped;
//! with none, the post's own download pages followed once), each host's
//! together (a game in parts), with the archive's password when the post
//! says one (and the site's address, tried after). Downloaded: the best
//! host's links, all of them; one failing, the next host's.
//!
//! A site may give a host's address only through its own pages: Kimochi
//! Gaming's, past a countdown and a Cloudflare Turnstile check, passed in
//! the browser out of sight (the phone's web view, the computer's sign-in
//! window, hidden), nothing shown; Ryuugames', a form its post's buttons
//! send, sent for you.

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::vn::filehosts::{self, Host};
use crate::vn::gog::Progress;

/// A stand-in for the sites, for tests (each host a path under it).
#[cfg_attr(not(test), allow(dead_code))]
pub static BASE: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// An address asked, at the stand-in in tests.
fn local(url: &str) -> String {
    #[cfg(test)]
    if let Some(b) = BASE.lock().unwrap().clone() {
        return url.replacen("https://", &format!("{b}/"), 1);
    }
    url.to_owned()
}

/// A download site.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FreeSite {
    Kimochi,
    Ryuugames,
}

impl FreeSite {
    pub const ALL: [FreeSite; 2] = [FreeSite::Kimochi, FreeSite::Ryuugames];

    pub fn name(self) -> &'static str {
        match self {
            FreeSite::Kimochi => "Kimochi Gaming",
            FreeSite::Ryuugames => "Ryuugames",
        }
    }

    /// Its key (in a game's record: "kimochi:lamp-street").
    pub fn key(self) -> &'static str {
        match self {
            FreeSite::Kimochi => "kimochi",
            FreeSite::Ryuugames => "ryuugames",
        }
    }

    /// Its address.
    pub fn site(self) -> &'static str {
        match self {
            FreeSite::Kimochi => "https://kimochi.info",
            FreeSite::Ryuugames => "https://www.ryuugames.com",
        }
    }

    /// Passwords tried after the post's own: the site's usual one, on
    /// every post (each's address).
    fn passwords(self) -> &'static [&'static str] {
        match self {
            FreeSite::Kimochi => &["kimochi.info"],
            FreeSite::Ryuugames => &["ryuugames.com"],
        }
    }

    /// Whether its REST API is open (Kimochi Gaming's answers 401, "REST
    /// API restricted": its search page only).
    fn api(self) -> bool {
        self != FreeSite::Kimochi
    }

    /// Whether an address is on this site (its own host, www. or not).
    fn has(self, u: &url::Url) -> bool {
        let bare = |h: &str| h.trim_start_matches("www.").to_ascii_lowercase();
        let own = url::Url::parse(self.site())
            .ok()
            .and_then(|s| s.host_str().map(bare));
        u.host_str().map(bare).is_some_and(|h| Some(h) == own)
    }
}

/// A game's post on a site: its title, its page, the VNDB visual novels it
/// links (its own, when it says), when it was posted ("2026-11-26").
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Post {
    pub title: String,
    pub url: String,
    #[serde(default)]
    pub vndb: Vec<u32>,
    #[serde(default)]
    pub date: String,
}

impl Post {
    /// Its key on its site: its address's last part ("lamp-street").
    pub fn slug(&self) -> String {
        url::Url::parse(&self.url)
            .ok()
            .and_then(|u| {
                (u.path_segments()?)
                    .rfind(|s| !s.is_empty())
                    .map(str::to_owned)
            })
            .or_else(|| {
                url::Url::parse(&self.url)
                    .ok()?
                    .query_pairs()
                    .find(|(k, _)| k == "p")
                    .map(|(_, v)| v.into_owned())
            })
            .unwrap_or_else(|| self.url.clone())
    }
}

// ── Reading the sites ───────────────────────────────────────────────────

/// Whether a page past a browser check may be read in the browser, and
/// whether it may be shown to you there.
#[derive(Clone, Copy, PartialEq)]
enum Browser {
    Never,
    Quietly,
    Shown,
}

/// A page of a site's, as a browser asks for it; one behind its browser
/// check (Cloudflare's) read in the browser, when `browser` allows.
async fn read(
    http: &reqwest::Client,
    site: FreeSite,
    url: &str,
    browser: Browser,
) -> Result<(u16, String)> {
    let resp = http
        .get(local(url))
        .header(reqwest::header::USER_AGENT, crate::ddl::AGENT)
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .with_context(|| format!("couldn't reach {}", site.name()))?;
    let status = resp.status().as_u16();
    let challenged = resp.headers().contains_key("cf-mitigated");
    let body = resp.text().await.unwrap_or_default();
    let check = challenged
        || (matches!(status, 403 | 429 | 503)
            && (body.contains("Just a moment") || body.contains("challenge-platform")));
    if !check {
        return Ok((status, body));
    }
    if browser == Browser::Never || !crate::web_sign_in::may_browse() {
        bail!("{} asks for a browser check", site.name());
    }
    let got = crate::web_sign_in::browse(crate::web_sign_in::Browse {
        url: url.to_owned(),
        mode: "page".into(),
        cookies: Default::default(),
        cookie_urls: Vec::new(),
        timeout_secs: 45,
        quiet: browser == Browser::Quietly,
        save_to: String::new(),
        script: String::new(),
        to_hosts: Vec::new(),
        site_hosts: Vec::new(),
    })
    .await?;
    match got.error.as_str() {
        "" => Ok((200, got.html)),
        "check" => bail!(
            "{}'s browser check didn't let Ichioshi through",
            site.name()
        ),
        e => bail!("{} wasn't readable ({e})", site.name()),
    }
}

/// HTML's text ("Lamp Street &#8211; Night" as "Lamp Street – Night").
fn html_text(html: &str) -> String {
    let doc = dom_query::Document::from(format!("<body>{html}</body>").as_str());
    let text = doc.select("body").text();
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The VNDB visual novels a page links ("vndb.org/v17" → 17).
fn vndb_ids(html: &str) -> Vec<u32> {
    static LINK: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"vndb\.org/v(\d+)\b").unwrap());
    let mut out: Vec<u32> = Vec::new();
    for c in LINK.captures_iter(html) {
        if let Ok(id) = c[1].parse()
            && !out.contains(&id)
        {
            out.push(id);
        }
    }
    out
}

/// Posts the site's search finds for `words`: its REST API's (WordPress's);
/// it giving none, or not answering as one, its search page's (read in the
/// browser past a check: quietly, or shown).
pub async fn search(
    http: &reqwest::Client,
    site: FreeSite,
    words: &str,
    quiet: bool,
) -> Result<Vec<Post>> {
    let q: String = url::form_urlencoded::byte_serialize(words.as_bytes()).collect();
    let api = format!(
        "{}/wp-json/wp/v2/posts?search={q}&per_page=20&_fields=id,link,title,date,content",
        site.site()
    );
    match site.api().then(|| read(http, site, &api, Browser::Never)) {
        None => {}
        Some(asked) => match asked.await {
            Ok((200, body)) => {
                if let Ok(Value::Array(items)) = serde_json::from_str::<Value>(&body) {
                    let posts = api_posts(&items);
                    if !posts.is_empty() {
                        return Ok(posts);
                    }
                }
            }
            Ok((status, _)) => tracing::info!("{}: its API said {status}", site.name()),
            Err(e) => tracing::info!("{}: its API: {e:#}", site.name()),
        },
    }
    let page = format!("{}/?s={q}", site.site());
    let browser = if quiet {
        Browser::Quietly
    } else {
        Browser::Shown
    };
    let (status, html) = read(http, site, &page, browser).await?;
    if status >= 400 {
        bail!("{}'s search said {status}", site.name());
    }
    Ok(search_page(&html, site))
}

/// WordPress's posts, as its REST API lists them.
fn api_posts(items: &[Value]) -> Vec<Post> {
    (items.iter())
        .filter_map(|i| {
            let url = i["link"].as_str()?.to_owned();
            let title = html_text(i["title"]["rendered"].as_str()?);
            (!title.is_empty()).then(|| Post {
                title,
                url,
                vndb: vndb_ids(i["content"]["rendered"].as_str().unwrap_or_default()),
                date: (i["date"].as_str().unwrap_or_default().chars())
                    .take(10)
                    .collect(),
            })
        })
        .collect()
}

/// Whether an address is a post's (not the site's front, a category's, a
/// tag's, an author's, a page of a list, or WordPress's own).
fn a_post(site: FreeSite, u: &url::Url) -> bool {
    let path = u.path().to_ascii_lowercase();
    site.has(u)
        && path != "/"
        && u.query().is_none_or(|q| !q.contains("s="))
        && ![
            "/category/",
            "/tag/",
            "/page/",
            "/author/",
            "/wp-",
            "/feed",
            "/genre/",
        ]
        .iter()
        .any(|w| path.contains(w))
}

/// A search page's posts: each article's title link (its date beside),
/// else (a card, Kimochi Gaming's: the whole of it one link, its title a
/// heading inside, its date written out) its first link to a post; with
/// no articles, each heading's link to a post.
pub fn search_page(html: &str, site: FreeSite) -> Vec<Post> {
    static WRITTEN: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(
            r"\b(Jan|Feb|Mar|Apr|May|Jun|Jul|Aug|Sep|Oct|Nov|Dec)[a-z]*\.? (\d{1,2}), (\d{4})\b",
        )
        .unwrap()
    });
    let doc = dom_query::Document::from(html);
    let Ok(base) = url::Url::parse(site.site()) else {
        return Vec::new();
    };
    let to_post = |href: &str| base.join(href.trim()).ok().filter(|u| a_post(site, u));
    let mut out: Vec<Post> = Vec::new();
    let take = |out: &mut Vec<Post>, u: url::Url, title: String, date: String| {
        let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
        if title.is_empty() || out.iter().any(|p| p.url == u.as_str()) {
            return;
        }
        out.push(Post {
            title,
            url: u.to_string(),
            vndb: Vec::new(),
            date,
        });
    };
    let heading = "h1 a[href], h2 a[href], h3 a[href], .entry-title a[href], .post-title a[href], \
                   a[rel=\"bookmark\"]";
    for art in doc.select("article").iter() {
        let titled = art.select(heading).first();
        let a = if titled.exists() {
            titled
        } else {
            let mut links = art.select("a[href]").iter();
            match links.find(|a| a.attr("href").and_then(|h| to_post(&h)).is_some()) {
                Some(a) => a,
                None => continue,
            }
        };
        let Some(u) = a.attr("href").and_then(|h| to_post(&h)) else {
            continue;
        };
        let date = (art.select("time[datetime]").attr("datetime"))
            .map(|d| d.chars().take(10).collect())
            .or_else(|| {
                let text = art.text();
                let c = WRITTEN.captures(&text)?;
                let months = "JanFebMarAprMayJunJulAugSepOctNovDec";
                let m = months.find(&c[1])? / 3 + 1;
                Some(format!("{}-{m:02}-{:02}", &c[3], c[2].parse::<u32>().ok()?))
            })
            .unwrap_or_default();
        let title = [a.attr("title"), a.attr("aria-label")]
            .into_iter()
            .flatten()
            .map(|t| t.to_string())
            .find(|t| !t.trim().is_empty())
            .or_else(|| {
                let h = a.select("h1, h2, h3, h4").first();
                h.exists().then(|| h.text().to_string())
            })
            .unwrap_or_else(|| a.text().to_string());
        take(&mut out, u, title, date);
    }
    if out.is_empty() {
        for a in doc.select("h2 a[href], h3 a[href]").iter() {
            let Some(u) = a.attr("href").and_then(|h| to_post(&h)) else {
                continue;
            };
            take(&mut out, u, a.text().to_string(), String::new());
        }
    }
    out
}

// ── Whose post it is ────────────────────────────────────────────────────

/// A title's words, lower-cased, without punctuation ("Lamp Street:
/// Night" → ["lamp", "street", "night"]).
fn words(t: &str) -> Vec<String> {
    t.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// What's said after a game's title in a post's ("English Patched").
const NOTES: &[&[&str]] = &[
    &["english", "patched"],
    &["english", "patch"],
    &["english", "translation"],
    &["english", "translated"],
    &["machine", "translated"],
    &["machine", "translation"],
    &["fan", "translated"],
    &["fan", "translation"],
    &["mtl"],
    &["eng"],
    &["english"],
    &["japanese"],
    &["uncensored"],
    &["complete"],
    &["final"],
    &["all", "dlc"],
    &["dlc"],
    &["free", "download"],
    &["download"],
    &["pc"],
];

/// A version's word ("v1", "ver", "version").
fn version_word(w: &str) -> bool {
    w == "ver"
        || w == "version"
        || (w.len() > 1 && w.starts_with('v') && w[1..].chars().all(|c| c.is_ascii_digit()))
}

/// A title's words without its notes and version at its end ("Lamp Street
/// English Patched v1 02" → "Lamp Street").
fn without_notes(mut w: Vec<String>) -> Vec<String> {
    loop {
        if let Some(i) = w.iter().rposition(|x| version_word(x))
            && i > 0
            && w[i + 1..]
                .iter()
                .all(|x| x.chars().all(|c| c.is_ascii_digit()))
        {
            w.truncate(i);
            continue;
        }
        let note = NOTES.iter().find(|n| {
            w.len() > n.len()
                && w[w.len() - n.len()..]
                    .iter()
                    .zip(n.iter())
                    .all(|(a, b)| a == b)
        });
        match note {
            Some(n) => w.truncate(w.len() - n.len()),
            None => return w,
        }
    }
}

/// A post's title's names: the whole, and each side of " – ", " / ", " | "
/// or " ~ ", bracketed notes taken out; each as it is, and without what's
/// said after it.
fn names(title: &str) -> Vec<Vec<String>> {
    static BRACKETS: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"\[[^\]]*\]|\([^)]*\)|\{[^}]*\}|【[^】]*】|（[^）]*）").unwrap()
    });
    static SIDES: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"\s[–—―\-/|~]\s|～").unwrap());
    let bare = BRACKETS.replace_all(title, " ");
    let mut out: Vec<Vec<String>> = Vec::new();
    let pieces = std::iter::once(bare.as_ref()).chain(SIDES.split(&bare));
    for piece in pieces {
        let w = words(piece);
        for name in [w.clone(), without_notes(w)] {
            if !name.is_empty() && !out.contains(&name) {
                out.push(name);
            }
        }
    }
    out
}

/// Whether a post is visual novel `vn`'s: it links its VNDB page (linking
/// another's: not), or, linking none, one of its names is one of `titles`
/// (its English, romanized, original and releases' titles).
pub fn is_its(post: &Post, vn: u32, titles: &[&str]) -> bool {
    if !post.vndb.is_empty() {
        return post.vndb.contains(&vn);
    }
    let names = names(&post.title);
    (titles.iter())
        .map(|t| words(t))
        .filter(|t| !t.is_empty())
        .any(|t| names.contains(&t))
}

/// A visual novel's posts on a site: searched for by each of `queries` in
/// turn (its English, romanized, original titles), those that are its (by
/// `titles`) from the first search that finds any.
pub async fn find(
    http: &reqwest::Client,
    site: FreeSite,
    vn: u32,
    queries: &[String],
    titles: &[String],
) -> Result<Vec<Post>> {
    let titles: Vec<&str> = titles.iter().map(String::as_str).collect();
    let mut asked: Vec<String> = Vec::new();
    for q in queries {
        let q = words(q).into_iter().take(10).collect::<Vec<_>>().join(" ");
        if q.is_empty() || asked.contains(&q) {
            continue;
        }
        let posts = search(http, site, &q, true).await?;
        asked.push(q);
        let mine: Vec<Post> = (posts.into_iter())
            .filter(|p| is_its(p, vn, &titles))
            .collect();
        if !mine.is_empty() {
            return Ok(mine);
        }
    }
    Ok(Vec::new())
}

// ── A post's links ──────────────────────────────────────────────────────

/// How a link's file host address is had.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Via {
    /// It's the host's address.
    Host,
    /// The site's own page for it (Kimochi Gaming's: a countdown and a
    /// Cloudflare Turnstile check), which gives the host's address only to
    /// a browser: passed in one, out of sight, then followed.
    Page,
    /// The site's own form for it (Ryuugames' buttons: the post's and the
    /// button's ids, sent to its "processing" page), whose answer has the
    /// host's address in it: sent for you, as its page's script sends it.
    Form,
}

/// A link of a post's on a file host.
#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    /// The file host's address; or the site's own page for it
    /// (`Via::Page`); or its form's address, what's sent in its query
    /// (`Via::Form`).
    pub url: String,
    pub host: Host,
    pub via: Via,
    /// The download it's in, as the post says ("Windows", "English
    /// version"; "" when it doesn't): a post's downloads are each a whole
    /// game, one of them taken.
    pub group: String,
    /// A patch (its words or its download's say so), put in over the game.
    pub patch: bool,
}

/// What a post's page has: its links on file hosts (in its order), the
/// passwords it gives its archives, its own pages it links as downloads
/// (followed when it has no links itself), and the hosts it names that
/// Ichioshi doesn't know.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PostPage {
    pub links: Vec<Link>,
    pub passwords: Vec<String>,
    pub more: Vec<String>,
    pub unknown: Vec<String>,
}

impl PostPage {
    /// The links to download: those of the download it's best to take (see
    /// `pick`; the first, when none says), and the patches beside it.
    pub fn wanted(&self) -> (Vec<Link>, Vec<Link>) {
        let games: Vec<&Link> = self.links.iter().filter(|l| !l.patch).collect();
        if games.is_empty() {
            return (self.links.clone(), Vec::new());
        }
        let mut groups: Vec<&str> = Vec::new();
        for l in &games {
            if !groups.contains(&l.group.as_str()) {
                groups.push(&l.group);
            }
        }
        let best = (0..groups.len())
            .max_by_key(|&i| (pick(groups[i]), std::cmp::Reverse(i)))
            .map_or("", |i| groups[i]);
        let main = (games.into_iter())
            .filter(|l| l.group == best)
            .cloned()
            .collect();
        // (A patch in another game's download: that one's, not this.)
        let others: Vec<&str> = groups.into_iter().filter(|g| *g != best).collect();
        let patches = (self.links.iter())
            .filter(|l| l.patch && !others.contains(&l.group.as_str()))
            .cloned()
            .collect();
        (main, patches)
    }
}

/// How much a download's words make it the one to take (a post's
/// downloads, each a whole game: Windows' over Android's or a Mac's,
/// English over Japanese).
fn pick(group: &str) -> i32 {
    let w = words(group);
    let says = |any: &[&str]| w.iter().any(|x| any.contains(&x.as_str()));
    let mut score = 0;
    if says(&["english", "eng", "en"]) {
        score += 2;
    }
    if says(&["japanese", "jp", "jpn", "jap", "raw"]) {
        score -= 1;
    }
    if says(&["windows", "win", "pc"]) {
        score += 1;
    }
    if says(&[
        "android", "apk", "mac", "macos", "osx", "linux", "ios", "iphone",
    ]) {
        score -= 3;
    }
    score
}

/// Whether words say a patch ("English Patch"; not "English Patched", the
/// game with it).
fn says_patch(text: &str) -> bool {
    words(text).iter().any(|w| w == "patch" || w == "patches")
}

/// A file host's address carried in a link's query (as is, or in base64):
/// a redirecting page's ("/go/?url=aHR0cHM6Ly9…").
fn carried(u: &url::Url) -> Option<String> {
    use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD_INDIFFERENT};
    for (_, v) in u.query_pairs() {
        let v = v.trim().to_owned();
        let decoded = [
            STANDARD.decode(&v).ok(),
            URL_SAFE_NO_PAD_INDIFFERENT.decode(&v).ok(),
        ]
        .into_iter()
        .flatten()
        .filter_map(|b| String::from_utf8(b).ok());
        for c in std::iter::once(v.clone()).chain(decoded) {
            if c.starts_with("http") && filehosts::host_of(&c).is_some() {
                return Some(c);
            }
        }
    }
    None
}

/// The words a link is under in a post's downloads ("Windows", "Download
/// English version"): the nearest label before it, or before what it's in
/// (below `top`), that isn't links (or buttons) itself; a few words at
/// most (a paragraph before it isn't its label).
fn group_of(a: &dom_query::NodeRef<'_>, top: &dom_query::NodeRef<'_>) -> String {
    let mut at = *a;
    for _ in 0..8 {
        if at.id == top.id {
            break;
        }
        let mut before = at.prev_element_sibling();
        while let Some(b) = before {
            let link = |n: &dom_query::NodeRef<'_>| n.has_name("a") || n.has_name("button");
            let links = link(&b) || b.descendants_it().any(|d| link(&d));
            let text = b.text().split_whitespace().collect::<Vec<_>>().join(" ");
            if !links && !text.is_empty() {
                return if text.chars().count() <= 60 {
                    text
                } else {
                    String::new()
                };
            }
            before = b.prev_element_sibling();
        }
        match at.parent() {
            Some(p) => at = p,
            None => break,
        }
    }
    String::new()
}

/// A post's page read (see PostPage): its article (its comments, sidebars,
/// related posts and the site's header and footer left out); its download
/// section's links only, when it has one with links (Kimochi Gaming's: its
/// own pages, each for the host its words name, under the download's
/// label), else all the article's (an old post's, its quotes escaped:
/// href=\"…\"); and its buttons that send the site a form (Ryuugames':
/// each for the host its words name, under the download's label and its
/// server's).
pub fn post_page(html: &str, page: &str, site: FreeSite) -> PostPage {
    static ADDRESS: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r#"https?://[^\s"'<>\\]+"#).unwrap());
    static TAG: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"<[^>]*>").unwrap());
    // (Ryuugames' buttons' script: `form.action = "…/processing/"`, then
    // its fields.)
    static FORM_ACTION: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r#"(?s)form\.action\s*=\s*["']([^"']+)["'].{0,800}?ryuu_sl_action"#)
            .unwrap()
    });
    // ("Password: x", "Pass rar: x", "Password (for extracting) = x".)
    static PASSWORD: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(
            r#"(?i)\b(?:pass(?:word)?|pwd?)\b(?:\s*\(?\s*(?:for\s+)?(?:rar|zip|7z|7-zip|unrar|extract(?:ing|ion)?|archives?)\s*\)?)?\s*(?:is\s*)?[:：=]\s*["'“「]?([^\s"'”」<>]{2,64})"#,
        )
        .unwrap()
    });
    let doc = dom_query::Document::from(html);
    doc.select(
        "#comments, .comments-area, .comment-list, .comments, #respond, .related-posts, \
         .jp-relatedposts, .yarpp-related, .td_block_related_posts, .sidebar, #sidebar, \
         aside, body > header, body > footer, #masthead, #colophon, #site-header, \
         #site-footer, nav, .material-symbols-outlined, .material-icons",
    )
    .remove();
    let root = [
        "article .entry-content",
        ".entry-content",
        ".post-content",
        ".td-post-content",
        "article",
        "main",
        "body",
    ]
    .iter()
    .map(|s| doc.select(s).first())
    .find(|s| s.exists());
    let Some(root) = root else {
        return PostPage::default();
    };
    let Ok(base) = url::Url::parse(page) else {
        return PostPage::default();
    };
    let mut out = PostPage::default();
    // (The site's password for its archives, on its copy button: Kimochi
    // Gaming's.)
    for p in doc.select("[data-archive-password]").iter() {
        let p = p.attr("data-archive-password").unwrap_or_default();
        let p = p.trim();
        if !p.is_empty() && !out.passwords.iter().any(|x| x == p) {
            out.passwords.push(p.to_owned());
        }
    }
    let section = root.select("#downloads, .downloads").first();
    let in_section = section.select("a[href]").exists();
    let scope = if in_section { section } else { root.clone() };
    let Some(top) = scope.nodes().first().copied() else {
        return out;
    };
    let add = |link: Link, out: &mut PostPage| {
        if !out.links.iter().any(|l| l.url == link.url) {
            out.links.push(link);
        }
    };
    for a in scope.select("a[href]").iter() {
        let Some(href) = a.attr("href") else { continue };
        // (An old post's quotes, escaped: href=\"…\".)
        let href = href.trim().trim_matches(['\\', '"', '\'']);
        let Ok(u) = base.join(href) else {
            continue;
        };
        let text = a.text().split_whitespace().collect::<Vec<_>>().join(" ");
        // (Labels only in a download section: elsewhere, the paragraph
        // before a link isn't what it is.)
        let group = (a.nodes().first())
            .filter(|_| in_section)
            .map(|n| group_of(n, &top))
            .unwrap_or_default();
        let patch = says_patch(&text) || says_patch(&group);
        let link = |url: String, host: Host, via: Via| Link {
            url,
            host,
            via,
            group: group.clone(),
            patch,
        };
        let path = u.path().to_ascii_lowercase();
        // (The site's own page for a file on a host its words name.)
        let own = site.has(&u) && u.path() != base.path() && path.contains("/download/");
        if let Some(host) = filehosts::host_of(u.as_str()) {
            add(link(u.to_string(), host, Via::Host), &mut out);
        } else if let Some(c) = carried(&u) {
            let host = filehosts::host_of(&c).unwrap_or(Host::Shortener);
            add(link(c, host, Via::Host), &mut out);
        } else if let Some(host) = filehosts::host_named(&text).filter(|_| own) {
            add(link(u.to_string(), host, Via::Page), &mut out);
        } else if own && in_section {
            if !text.is_empty() && !out.unknown.contains(&text) {
                out.unknown.push(text);
            }
        } else if site.has(&u)
            && u.path() != base.path()
            && (path.contains("download") || text.to_ascii_lowercase().contains("download"))
            && !out.more.contains(&u.to_string())
            && out.more.len() < 3
        {
            out.more.push(u.to_string());
        }
    }
    // (Ryuugames' buttons, each for the host its words name: its form,
    // sent where its page's script sends it, under its download's label
    // and its server's.)
    let action = (FORM_ACTION.captures(html))
        .and_then(|c| base.join(&c[1]).ok())
        .or_else(|| base.join("/processing/").ok());
    for b in scope.select("button[data-link-key][data-post-id]").iter() {
        let text = b.text().split_whitespace().collect::<Vec<_>>().join(" ");
        let (Some(host), Some(mut u)) = (filehosts::host_named(&text), action.clone()) else {
            if !text.is_empty() && !out.unknown.contains(&text) {
                out.unknown.push(text);
            }
            continue;
        };
        u.query_pairs_mut()
            .append_pair("ryuu_sl_action", "process")
            .append_pair("post_id", &b.attr("data-post-id").unwrap_or_default())
            .append_pair(
                "shortcode_id",
                &b.attr("data-shortcode-id").unwrap_or_default(),
            )
            .append_pair("link_key", &b.attr("data-link-key").unwrap_or_default());
        let Some(n) = b.nodes().first() else { continue };
        let server = group_of(n, &top);
        let section = (n.ancestors_it(None))
            .find(|a| a.has_class("ryuu-sl-server-group"))
            .map(|g| group_of(&g, &top))
            .unwrap_or_default();
        let group = [section, server]
            .into_iter()
            .filter(|w| !w.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        let patch = says_patch(&text) || says_patch(&group);
        add(
            Link {
                url: u.to_string(),
                host,
                via: Via::Form,
                group,
                patch,
            },
            &mut out,
        );
    }
    // (Addresses written out, not linked.)
    for m in ADDRESS.find_iter(&scope.html()) {
        let link = m
            .as_str()
            .trim_end_matches(['.', ',', ')', ';'])
            .replace("&amp;", "&");
        if let Some(host) = filehosts::host_of(&link) {
            add(
                Link {
                    url: link,
                    host,
                    via: Via::Host,
                    group: String::new(),
                    patch: false,
                },
                &mut out,
            );
        }
    }
    // (Its words, not its scripts': Kimochi Gaming's copy button's has
    // "var pass = btn.getAttribute(…)".)
    root.select("script, style, noscript, template").remove();
    let text = html_text(&TAG.replace_all(&root.html(), " "));
    for c in PASSWORD.captures_iter(&text) {
        let p = c[1].trim_end_matches(['.', ',', ';', ')', ']']).to_owned();
        let none = ["none", "no", "n/a", "na", "-", "nothing"];
        if !p.is_empty()
            && !none.contains(&p.to_lowercase().as_str())
            && !out.passwords.contains(&p)
        {
            out.passwords.push(p);
        }
    }
    out
}

/// Links, each host's together (in the post's order: a game's parts), the
/// best host first.
pub fn by_host(links: &[Link]) -> Vec<(Host, Vec<Link>)> {
    let mut out: Vec<(Host, Vec<Link>)> = Vec::new();
    for l in links {
        match out.iter_mut().find(|(h, _)| *h == l.host) {
            Some((_, ls)) => ls.push(l.clone()),
            None => out.push((l.host, vec![l.clone()])),
        }
    }
    out.sort_by_key(|(h, _)| *h);
    out
}

/// What a post's download gave: its files (in the order they came, the
/// game's, then its patches'), the passwords to try on its archives, and
/// the host the game came from.
#[derive(Debug)]
pub struct Fetched {
    pub files: Vec<PathBuf>,
    pub passwords: Vec<String>,
    pub host: Host,
}

/// A post's files downloaded into `dir`, nothing shown: its page read (in
/// the browser, out of sight, past its check), then the download it's best
/// to take (see PostPage::wanted), each host's links in turn, best first
/// (a site's own page for one passed out of sight: see `unlock`), until one
/// host's all come (the rest of a host that failed cleared away;
/// `progress` started again for the next); then its patches, from the
/// first of their hosts that gives them.
pub async fn download(
    http: &reqwest::Client,
    site: FreeSite,
    post: &str,
    debrid: Option<&crate::debrid::Client>,
    dir: &Path,
    progress: &Progress,
) -> Result<Fetched> {
    let (status, html) = read(http, site, post, Browser::Quietly).await?;
    if status >= 400 {
        bail!("{}'s page for it said {status}", site.name());
    }
    let mut page = post_page(&html, post, site);
    if page.links.is_empty() {
        for more in std::mem::take(&mut page.more) {
            let Ok((200, html)) = read(http, site, &more, Browser::Quietly).await else {
                continue;
            };
            let next = post_page(&html, &more, site);
            page.links.extend(next.links);
            page.passwords.extend(next.passwords);
            page.unknown.extend(next.unknown);
        }
    }
    if page.links.is_empty() {
        if !page.unknown.is_empty() {
            bail!(
                "its page on {} has its links only on hosts Ichioshi doesn't know ({})",
                site.name(),
                page.unknown.join(", ")
            );
        }
        bail!(
            "its page on {} has no download links Ichioshi knows (open it in your browser)",
            site.name()
        );
    }
    let mut passwords = page.passwords.clone();
    for p in site.passwords() {
        if !passwords.iter().any(|x| x == p) {
            passwords.push((*p).to_owned());
        }
    }
    let (games, patches) = page.wanted();
    let mut failed: Vec<String> = Vec::new();
    let mut all_gone = true;
    let mut got = None;
    for (host, links) in by_host(&games) {
        progress.total.store(0, Ordering::Relaxed);
        progress.done.store(0, Ordering::Relaxed);
        let _ = std::fs::remove_dir_all(dir);
        match fetch_host(http, site, post, &links, debrid, dir, progress).await {
            Ok(files) => {
                got = Some((host, files));
                break;
            }
            Err(e) if progress.cancel.load(Ordering::Relaxed) => return Err(e),
            Err(e) => {
                tracing::info!("{}: {}: {e:#}", site.name(), host.name());
                all_gone &= filehosts::is_gone(&e);
                failed.push(format!("{}: {e:#}", host.name()));
            }
        }
    }
    let Some((host, mut files)) = got else {
        let _ = std::fs::remove_dir_all(dir);
        // (Each of its links' files gone from its host: its download there
        // is dead, whoever asks.)
        if all_gone && !failed.is_empty() {
            bail!(
                "its download on {} is dead, its file gone from where it was ({}): another \
                 source's may work",
                site.name(),
                failed.join("; ")
            )
        }
        bail!("none of its links worked ({})", failed.join("; "))
    };
    for (patch_host, links) in by_host(&patches) {
        match fetch_host(http, site, post, &links, debrid, dir, progress).await {
            Ok(more) => {
                files.extend(more);
                break;
            }
            Err(e) if progress.cancel.load(Ordering::Relaxed) => return Err(e),
            Err(e) => tracing::info!("{}: its patch, {}: {e:#}", site.name(), patch_host.name()),
        }
    }
    Ok(Fetched {
        files,
        passwords,
        host,
    })
}

/// What passes a site's own page for a file, run in the browser every half
/// second until it says "sent": its form (the one with Cloudflare's
/// Turnstile widget, or a download form), sent with its own button once
/// the browser's check has given its answer and the page's countdown has
/// let the button be pressed. Until then, what it's waiting on:
/// "checking" (Turnstile's answer), "waiting" (its button, still off), or
/// "none" (no such form). Its ads' windows and pages aren't opened.
pub const PASS_SCRIPT: &str = r#"(function () {
  var forms = Array.prototype.filter.call(document.forms, function (f) {
    return f.querySelector('.cf-turnstile, [name="cf-turnstile-response"]') ||
      /download/i.test((f.getAttribute('action') || '') + ' ' + f.id + ' ' + f.className);
  });
  var f = forms[0];
  if (!f) return 'none';
  if (f.getAttribute('data-ichioshi-sent')) return 'sent';
  var check = f.querySelector('[name="cf-turnstile-response"]');
  if (f.querySelector('.cf-turnstile') && !(check && check.value)) return 'checking';
  var b = f.querySelector('button[type="submit"], input[type="submit"], button:not([type])');
  if (b && b.disabled) return 'waiting';
  f.setAttribute('data-ichioshi-sent', '1');
  if (b) b.click(); else if (f.requestSubmit) f.requestSubmit(); else f.submit();
  return 'sent';
})()"#;

/// A site's own page's file host address (Kimochi Gaming's: a countdown,
/// then Cloudflare's Turnstile check, then its "Download File" button):
/// the page opened in the browser out of sight (on the phone, its web
/// view; on a computer, the sign-in window, hidden), its check done by the
/// browser itself, its button pressed once it's ready (PASS_SCRIPT), and
/// where it sends the browser taken. Nothing's shown: a check that wants
/// you (not passed by itself in time) fails, and the next host is tried.
async fn unlock(site: FreeSite, link: &Link) -> Result<String> {
    let for_it = || format!("{}'s page for its {} link", site.name(), link.host.name());
    if !crate::web_sign_in::may_browse() {
        bail!("{} can't be opened here (no browser)", for_it());
    }
    let got = crate::web_sign_in::browse(crate::web_sign_in::Browse {
        url: link.url.clone(),
        mode: "pass".into(),
        cookies: Default::default(),
        cookie_urls: Vec::new(),
        timeout_secs: 45,
        quiet: true,
        save_to: String::new(),
        script: PASS_SCRIPT.into(),
        to_hosts: Vec::new(),
        site_hosts: Vec::new(),
    })
    .await
    .with_context(for_it)?;
    match got.error.as_str() {
        "" => {}
        "check" => bail!("{}: its check didn't let Ichioshi through", for_it()),
        e => bail!("{}: {e}", for_it()),
    }
    // (Sent on to the host; or its answer a page of the site's, with the
    // host's address in it.)
    let to = Some(got.download)
        .filter(|d| !d.is_empty())
        .or_else(|| host_in(&got.html, &got.url))
        .with_context(|| format!("{} didn't give the host's address", for_it()))?;
    if filehosts::host_of(&to).is_none() {
        bail!("{} sent Ichioshi to {to}, not to a file host", for_it());
    }
    Ok(to)
}

/// A file host's address in a page: a link to one, a refresh to one, or
/// one its form carries (see `given`).
fn host_in(html: &str, at: &str) -> Option<String> {
    static REFRESH: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r#"(?i)url\s*=\s*['"]?([^'"\s]+)"#).unwrap());
    let base = url::Url::parse(at).ok();
    let doc = dom_query::Document::from(html);
    let refresh = (doc.select("meta[http-equiv]").iter())
        .filter(|m| (m.attr("http-equiv")).is_some_and(|e| e.eq_ignore_ascii_case("refresh")))
        .filter_map(|m| {
            let content = m.attr("content")?;
            Some(REFRESH.captures(&content)?[1].to_owned())
        });
    let links =
        (doc.select("a[href]").iter()).filter_map(|a| a.attr("href").map(|h| h.trim().to_owned()));
    for h in refresh.collect::<Vec<_>>().into_iter().chain(links) {
        let u = (base.as_ref())
            .and_then(|b| b.join(&h).ok())
            .map_or(h, |u| u.to_string());
        if u.starts_with("http") && filehosts::host_of(&u).is_some() {
            return Some(u);
        }
    }
    given(html)
}

/// A post's form link's file host address: its form sent (from the post's
/// page, as its script sends it), the answer's (Ryuugames': a page with
/// its own form, carrying it in base64; or sent on, straight to the host).
async fn sent(http: &reqwest::Client, site: FreeSite, post: &str, link: &Link) -> Result<String> {
    let mut to = url::Url::parse(&link.url)?;
    let form: Vec<(String, String)> = to.query_pairs().into_owned().collect();
    to.set_query(None);
    let resp = http
        .post(local(to.as_str()))
        .header(reqwest::header::USER_AGENT, crate::ddl::AGENT)
        .header(reqwest::header::REFERER, post)
        .form(&form)
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .with_context(|| format!("couldn't reach {}", site.name()))?;
    let landed = resp.url().to_string();
    if filehosts::host_of(&landed).is_some() {
        return Ok(landed);
    }
    let status = resp.status().as_u16();
    if resp.headers().contains_key("cf-mitigated") {
        bail!("{} asks for a browser check", site.name());
    }
    let html = resp.text().await.unwrap_or_default();
    given(&html).with_context(|| {
        format!(
            "{}'s page for its {} link didn't give its address (it said {status})",
            site.name(),
            link.host.name()
        )
    })
}

/// The file host address a page's form carries in a field: as is, in
/// base64, or in base64 JSON's "url" (Ryuugames': {"url": …, "post_id": …}).
fn given(html: &str) -> Option<String> {
    let doc = dom_query::Document::from(html);
    for field in doc.select("form input[value]").iter() {
        let v = field.attr("value").unwrap_or_default().trim().to_owned();
        let decoded = (base64::engine::general_purpose::STANDARD.decode(&v).ok())
            .and_then(|b| String::from_utf8(b).ok());
        for c in std::iter::once(v).chain(decoded) {
            let c = match serde_json::from_str::<Value>(&c) {
                Ok(j) => j["url"].as_str().unwrap_or_default().to_owned(),
                Err(_) => c,
            };
            if c.starts_with("http") && filehosts::host_of(&c).is_some() {
                return Some(c);
            }
        }
    }
    None
}

/// A host's links' files, all downloaded into `dir` (a shown link's, once
/// you've passed its page; a form link's, its form sent).
async fn fetch_host(
    http: &reqwest::Client,
    site: FreeSite,
    post: &str,
    links: &[Link],
    debrid: Option<&crate::debrid::Client>,
    dir: &Path,
    progress: &Progress,
) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    for l in links {
        let url = match l.via {
            Via::Host => l.url.clone(),
            Via::Page => unlock(site, l).await?,
            Via::Form => sent(http, site, post, l).await?,
        };
        files.extend(filehosts::files(http, &url, debrid).await?);
    }
    let mut paths = Vec::new();
    for f in &files {
        paths.push(filehosts::download(http, f, dir, progress).await?);
    }
    Ok(paths)
}

// ── Setting it up ───────────────────────────────────────────────────────

/// A file's part number in a set ("x.part2.rar" → 2, "x.7z.002" → 2,
/// "x.r00" → 2; "x.rar", "x.part1.rar" → 1), and the set's name.
pub(crate) fn part_of(path: &Path) -> (String, u32) {
    static PART: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(?i)^(.*?)(?:\.part0*(\d+)\.rar|\.r(\d\d)|\.(\d{3}))$").unwrap()
    });
    static RAR: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"(?i)^(.*)\.rar$").unwrap());
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    if let Some(c) = PART.captures(&name) {
        let set = c[1].to_lowercase();
        if let Some(n) = c.get(2) {
            return (set, n.as_str().parse().unwrap_or(1));
        }
        if let Some(n) = c.get(3) {
            return (set, n.as_str().parse::<u32>().unwrap_or(0) + 2);
        }
        if let Some(n) = c.get(4) {
            return (set, n.as_str().parse().unwrap_or(1));
        }
    }
    if let Some(c) = RAR.captures(&name) {
        return (c[1].to_lowercase(), 1);
    }
    (name.to_lowercase(), 1)
}

/// A post's files made ready to set up (blocking: a split archive's
/// pieces, ".7z.001" and on, joined into one): each set's first file, the
/// biggest set's (the game) first, then the rest (patches, put in over it)
/// in the order they came. A set's other parts stay beside its first.
pub fn arrange(files: Vec<PathBuf>) -> Result<Vec<PathBuf>> {
    use std::io::Write;
    // (Split pieces, ".001": joined.)
    let mut files = files;
    let split: Vec<PathBuf> = (files.iter())
        .filter(|f| {
            f.extension().is_some_and(|e| {
                e.len() == 3 && e.to_string_lossy().chars().all(|c| c.is_ascii_digit())
            })
        })
        .cloned()
        .collect();
    let mut sets: Vec<PathBuf> = Vec::new();
    for f in &split {
        let whole = f.with_extension("");
        if !sets.contains(&whole) {
            sets.push(whole);
        }
    }
    for whole in sets {
        let mut pieces: Vec<&PathBuf> = (split.iter())
            .filter(|f| f.with_extension("") == whole)
            .collect();
        pieces.sort();
        if pieces.len() < 2
            && !pieces
                .first()
                .is_some_and(|p| p.extension().is_some_and(|e| e == "001"))
        {
            continue;
        }
        let mut out = std::io::BufWriter::new(
            std::fs::File::create(&whole)
                .with_context(|| format!("couldn't join {}", whole.display()))?,
        );
        for p in &pieces {
            std::io::copy(&mut std::fs::File::open(p)?, &mut out)?;
        }
        out.flush()?;
        let at = files
            .iter()
            .position(|f| f == pieces[0])
            .unwrap_or(files.len());
        files.retain(|f| !pieces.contains(&f));
        files.insert(at.min(files.len()), whole);
        for p in pieces {
            let _ = std::fs::remove_file(p);
        }
    }
    // (Each set: its first file, its size all its parts'.)
    let mut firsts: Vec<(String, PathBuf, u64)> = Vec::new();
    let mut sizes: std::collections::HashMap<String, u64> = Default::default();
    for f in &files {
        let (set, n) = part_of(f);
        *sizes.entry(set.clone()).or_default() += std::fs::metadata(f).map_or(0, |m| m.len());
        let form = crate::vn::install::form_of(f).unwrap_or(crate::vn::install::Form::Other);
        if n == 1 && form != crate::vn::install::Form::Other {
            firsts.push((set, f.clone(), 0));
        }
    }
    if firsts.is_empty() {
        bail!("what it downloaded isn't an archive or an installer Ichioshi knows");
    }
    for (set, _, size) in &mut firsts {
        *size = sizes.get(set).copied().unwrap_or(0);
    }
    let game = (0..firsts.len())
        .max_by_key(|&i| (firsts[i].2, std::cmp::Reverse(i)))
        .unwrap_or(0);
    let first = firsts.remove(game);
    Ok(std::iter::once(first.1)
        .chain(firsts.into_iter().map(|(_, f, _)| f))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock_http::{Resp, mock, reply};
    use serde_json::json;

    /// Posts matched to a visual novel: by the VNDB page they link (another's:
    /// not), else by a title, its notes, version and bracketed parts left
    /// out, each side of a dash; never by a title's beginning alone.
    #[test]
    fn posts_matched_to_a_visual_novel() {
        let post = |title: &str, vndb: &[u32]| Post {
            title: title.into(),
            url: "https://kimochi.info/x/".into(),
            vndb: vndb.to_vec(),
            date: String::new(),
        };
        let titles = ["Lamp Street", "Ranpu Doori", "ランプ通り"];
        let yes = [
            "Lamp Street",
            "Lamp Street [English Patched] [Lantern Works]",
            "[230412][Lantern Works] Lamp Street (English) v1.02",
            "Ranpu Doori – Lamp Street",
            "ランプ通り / Lamp Street Machine Translated",
            "Lamp Street English Patch Final",
            "Lamp Street Ver 1.03 + All DLC",
            // (Kimochi Gaming's: a version and its DLsite number after it,
            // or a note in brackets.)
            "Lamp Street v1.02 [RJ01000001]",
            "ランプ通り (ENGLISH UPDATE)",
            "Lamp Street [v1.0]",
            // (Ryuugames': its language in brackets, its versions in
            // parentheses; "Free Download" after a Japanese title.)
            "[ENG] Lamp Street Uncensored (V26.12.03) (V1.4.0 Full)",
            "Ranpu Doori Free Download",
        ];
        for t in yes {
            assert!(is_its(&post(t, &[]), 17, &titles), "{t}");
        }
        let no = [
            "Lamp Street 2",
            "Lamp Street 2 (v0.7)",
            "[ENG] Lamp Street 2 Uncensored (V1.0 Full)",
            "Lamp Street: Night Edition",
            "Night Tide",
            "Lamp",
        ];
        for t in no {
            assert!(!is_its(&post(t, &[]), 17, &titles), "{t}");
        }
        assert!(is_its(&post("Anything", &[17]), 17, &titles));
        assert!(
            !is_its(&post("Lamp Street", &[18]), 17, &titles),
            "another's page"
        );
        // (A title that is a note's word, as it is.)
        assert!(is_its(&post("Final [English]", &[]), 9, &["Final"]));
    }

    /// A search page's posts (each article's title link and date; not its
    /// categories, tags, pages or the site's others), and the REST API's
    /// (titles' entities read, VNDB links found).
    #[test]
    fn search_pages_and_the_api_read() {
        let html = r#"<html><body><header><h2><a href="https://kimochi.info/">Kimochi</a></h2></header>
          <article class="post"><h2 class="entry-title"><a href="https://kimochi.info/lamp-street/" rel="bookmark">Lamp Street [English]</a></h2>
            <time datetime="2026-11-26T10:00:00+00:00">Nov 26</time><a href="/category/eroge/">Eroge</a></article>
          <article class="post"><h2 class="entry-title"><a href="/night-tide/">Night Tide</a></h2></article>
          <article><h2><a href="https://elsewhere.example/x/">Elsewhere</a></h2></article>
          <a href="/page/2/">Next</a></body></html>"#;
        let posts = search_page(html, FreeSite::Kimochi);
        assert_eq!(
            posts
                .iter()
                .map(|p| (p.title.as_str(), p.url.as_str(), p.date.as_str()))
                .collect::<Vec<_>>(),
            [
                (
                    "Lamp Street [English]",
                    "https://kimochi.info/lamp-street/",
                    "2026-11-26"
                ),
                ("Night Tide", "https://kimochi.info/night-tide/", ""),
            ]
        );
        assert_eq!(posts[0].slug(), "lamp-street");
        let items = json!([{"id": 5, "link": "https://www.ryuugames.com/lamp-street/", "date": "2026-11-20T08:00:00",
            "title": {"rendered": "Lamp Street &#8211; Ranpu Doori"},
            "content": {"rendered": "<p><a href=\"https://vndb.org/v17\">VNDB</a></p>"}}]);
        let posts = api_posts(items.as_array().unwrap());
        assert_eq!(posts[0].title, "Lamp Street – Ranpu Doori");
        assert_eq!(
            (posts[0].vndb.as_slice(), posts[0].date.as_str()),
            (&[17][..], "2026-11-20")
        );
    }

    /// Kimochi Gaming's search page, as it is (its REST API being closed):
    /// each card's post, its title from the card's link, its date as
    /// written; not the site's pages, nor the next page of results.
    #[test]
    fn kimochi_search_page_read() {
        let html = include_str!("testdata/kimochi-search.html");
        let posts = search_page(html, FreeSite::Kimochi);
        assert_eq!(
            posts
                .iter()
                .map(|p| (p.title.as_str(), p.url.as_str(), p.date.as_str()))
                .collect::<Vec<_>>(),
            [
                (
                    "Lamp Street v1.02 [RJ01000001]",
                    "https://kimochi.info/lamp-street-v1-02-rj01000001",
                    "2026-11-12"
                ),
                (
                    "Lamp Street 2 (v0.7)",
                    "https://kimochi.info/lamp-street-2",
                    "2025-02-03"
                ),
                (
                    "ランプ通り (ENGLISH UPDATE)",
                    "https://kimochi.info/%e3%83%a9%e3%83%b3%e3%83%97%e9%80%9a%e3%82%8a",
                    "2021-11-22"
                ),
            ]
        );
        assert_eq!(posts[0].slug(), "lamp-street-v1-02-rj01000001");
        let titles = ["Lamp Street", "ランプ通り"];
        let mine: Vec<&str> = (posts.iter())
            .filter(|p| is_its(p, 17, &titles))
            .map(|p| p.title.as_str())
            .collect();
        assert_eq!(
            mine,
            [
                "Lamp Street v1.02 [RJ01000001]",
                "ランプ通り (ENGLISH UPDATE)"
            ]
        );
    }

    /// Kimochi Gaming's posts, as they are: a post's download section (its
    /// own pages, each for the host its words name: passed out of sight;
    /// under each download's label), the English Windows one taken, not
    /// Android's or the Japanese one; its archives' password from its copy
    /// button; not its sidebar's links. An old post: its links in its text,
    /// its quotes escaped, a host's link straight out, "Password:" beside
    /// it. An old post's game behind a link shortener, its patch on a host,
    /// "Pass rar:".
    #[test]
    fn kimochi_posts_read() {
        let html = include_str!("testdata/kimochi-post.html");
        let url = "https://kimochi.info/lamp-street-v1-02-rj01000001";
        let page = post_page(html, url, FreeSite::Kimochi);
        let read: Vec<(&str, Host, Via, &str)> = (page.links.iter())
            .map(|l| {
                let token = l.url.trim_start_matches("https://kimochi.info/download/");
                (&token[..4], l.host, l.via, l.group.as_str())
            })
            .collect();
        let english = "Download English version";
        assert_eq!(
            read,
            [
                ("a1a1", Host::GoogleDrive, Via::Page, "Android"),
                ("b2b2", Host::Mega, Via::Page, "Download Japanese version"),
                ("c3c3", Host::GoogleDrive, Via::Page, english),
                ("d4d4", Host::Pixeldrain, Via::Page, english),
                ("e5e5", Host::Workupload, Via::Page, english),
            ]
        );
        assert!(page.links.iter().all(|l| !l.patch));
        assert_eq!(page.passwords, ["kimochi.info"]);
        assert!(page.more.is_empty() && page.unknown.is_empty());
        let (games, patches) = page.wanted();
        assert!(patches.is_empty());
        let hosts: Vec<(Host, usize)> = (by_host(&games).into_iter())
            .map(|(h, l)| (h, l.len()))
            .collect();
        assert_eq!(
            hosts,
            [
                (Host::Pixeldrain, 1),
                (Host::GoogleDrive, 1),
                (Host::Workupload, 1)
            ]
        );
        assert!(games.iter().all(|l| l.group == "Download English version"));

        let html = include_str!("testdata/kimochi-post-old.html");
        let page = post_page(html, "https://kimochi.info/night-tide", FreeSite::Kimochi);
        assert_eq!(
            page.links,
            [Link {
                url: "https://mega.nz/#!NtTd0001!AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8"
                    .into(),
                host: Host::Mega,
                via: Via::Host,
                group: String::new(),
                patch: false,
            }]
        );
        assert_eq!(page.passwords, ["kimochi.info"]);

        // (An old post's other form: a window with its buttons.)
        let html = r#"<html><body><main><div class="prose">
            <div id="id01" class="w3-modal"><div class="w3-container">
            <p><a href="http://ouo.io/AbCd12" target="_blank"><button class="w3-btn">Download</button></a>&nbsp;<a href="http://www.mediafire.com/file/mfpatch01/LampStreetEnglish.rar" target="_blank"><button class="w3-btn">English Patch</button></a>&nbsp;</p>
            <p class="w3-large"><span class="w3-text-red">Pass rar: <b>kimochi.info</b></span></p>
            </div></div></div></main></body></html>"#;
        let page = post_page(html, "https://kimochi.info/lamp-street", FreeSite::Kimochi);
        let read: Vec<(&str, Host, bool)> = (page.links.iter())
            .map(|l| (l.url.as_str(), l.host, l.patch))
            .collect();
        assert_eq!(
            read,
            [
                ("http://ouo.io/AbCd12", Host::Shortener, false),
                (
                    "http://www.mediafire.com/file/mfpatch01/LampStreetEnglish.rar",
                    Host::Mediafire,
                    true
                ),
            ]
        );
        assert_eq!(page.passwords, ["kimochi.info"]);
        let (games, patches) = page.wanted();
        assert_eq!((games.len(), patches.len()), (1, 1));
        assert_eq!(games[0].host, Host::Shortener);
    }

    /// Which of a post's downloads is taken: English over Japanese, Windows
    /// over Android or a Mac; none saying, the first; a patch beside it
    /// (not another download's).
    #[test]
    fn a_posts_download_picked() {
        let link = |group: &str, host: Host, patch: bool| Link {
            url: format!("https://kimochi.info/download/{group}-{}/", host.name()),
            host,
            via: Via::Page,
            group: group.into(),
            patch,
        };
        let page = |links: Vec<Link>| PostPage {
            links,
            ..Default::default()
        };
        let taken = |p: &PostPage| {
            let (games, patches) = p.wanted();
            let g: Vec<String> = games.iter().map(|l| l.group.clone()).collect();
            let p: Vec<String> = patches.iter().map(|l| l.group.clone()).collect();
            (g, p)
        };
        let p = page(vec![
            link("JP", Host::GoogleDrive, false),
            link("ENG", Host::GoogleDrive, false),
            link("ENG", Host::Mediafire, false),
        ]);
        assert_eq!(taken(&p).0, ["ENG", "ENG"]);
        let p = page(vec![
            link("Android", Host::Pixeldrain, false),
            link("Windows", Host::Pixeldrain, false),
            link("Mac", Host::Pixeldrain, false),
        ]);
        assert_eq!(taken(&p).0, ["Windows"]);
        let p = page(vec![
            link("Download", Host::Pixeldrain, false),
            link("Mirror", Host::Mega, false),
        ]);
        assert_eq!(taken(&p).0, ["Download"]);
        let p = page(vec![
            link("Windows", Host::Pixeldrain, false),
            link("English Patch", Host::Pixeldrain, true),
            link("Android", Host::Pixeldrain, false),
        ]);
        assert_eq!(
            taken(&p),
            (vec!["Windows".to_owned()], vec!["English Patch".to_owned()])
        );
        // (Only a patch: it's what's downloaded.)
        let p = page(vec![link("English Patch", Host::Mega, true)]);
        assert_eq!(taken(&p).0, ["English Patch"]);
        assert!(says_patch("English Patch v2") && !says_patch("English Patched"));
    }

    /// A post's page: its links on file hosts, in its order (one carried
    /// in a redirect's query, in base64; one written out; a magnet), not
    /// its comments' or sidebar's; the password it says; its own download
    /// page; grouped by host, the best first.
    #[test]
    fn a_posts_links_and_password() {
        let html = r#"<html><body><header><a href="https://mega.nz/file/HEAD#k">ad</a></header>
          <article><div class="entry-content">
            <p>Developer: Lantern Works</p>
            <p><strong>Password:</strong> lamp.example</p>
            <h3>Download</h3>
            <p><a href="https://mega.nz/file/P1#k1">Part 1</a> | <a href="https://mega.nz/file/P2#k2">Part 2</a></p>
            <p><a href="https://pixeldrain.com/u/aa">Part 1</a> <a href="https://pixeldrain.com/u/bb">Part 2</a></p>
            <p><a href="https://kimochi.info/go/?url=aHR0cHM6Ly9nb2ZpbGUuaW8vZC9nZg==">Gofile</a></p>
            <p>Mirror: https://www.mediafire.com/file/mm/Lamp.rar/file</p>
            <p><a href="magnet:?xt=urn:btih:abc">Torrent</a> <a href="https://kimochi.info/download/lamp-street/">All downloads</a></p>
          </div></article>
          <aside><a href="https://pixeldrain.com/u/side">Popular</a></aside>
          <div id="comments"><a href="https://gofile.io/d/comment">reupload?</a> Password: nope</div>
        </body></html>"#;
        let page = post_page(html, "https://kimochi.info/lamp-street/", FreeSite::Kimochi);
        assert_eq!(
            page.links
                .iter()
                .map(|l| l.url.as_str())
                .collect::<Vec<_>>(),
            [
                "https://mega.nz/file/P1#k1",
                "https://mega.nz/file/P2#k2",
                "https://pixeldrain.com/u/aa",
                "https://pixeldrain.com/u/bb",
                "https://gofile.io/d/gf",
                "magnet:?xt=urn:btih:abc",
                "https://www.mediafire.com/file/mm/Lamp.rar/file",
            ]
        );
        assert_eq!(page.passwords, ["lamp.example"]);
        assert_eq!(page.more, ["https://kimochi.info/download/lamp-street/"]);
        let hosts: Vec<(Host, usize)> = by_host(&page.links)
            .into_iter()
            .map(|(h, l)| (h, l.len()))
            .collect();
        assert_eq!(
            hosts,
            [
                (Host::Pixeldrain, 2),
                (Host::Mediafire, 1),
                (Host::Mega, 2),
                (Host::Gofile, 1),
                (Host::Torrent, 1)
            ]
        );
    }

    /// A post's files ready to set up: split pieces joined; RAR parts left
    /// beside their first; the biggest set (the game) first, a patch after.
    #[test]
    fn files_arranged() {
        let dir = tempfile::tempdir().unwrap();
        let put = |name: &str, body: &[u8]| {
            let p = dir.path().join(name);
            std::fs::write(&p, body).unwrap();
            p
        };
        let rar = b"Rar!\x1a\x07\x01\x00";
        let patch = put("Lamp Patch.zip", b"PK\x03\x04patch");
        let p1 = put("Lamp.part1.rar", &[&rar[..], &[0u8; 100]].concat());
        let p2 = put("Lamp.part2.rar", &[0u8; 100]);
        let got = arrange(vec![patch.clone(), p1.clone(), p2.clone()]).unwrap();
        assert_eq!(got, [p1.clone(), patch.clone()]);

        let s1 = put("Tide.7z.001", b"7z\xBC\xAF\x27\x1C");
        let s2 = put("Tide.7z.002", b"rest");
        let got = arrange(vec![s1.clone(), s2.clone()]).unwrap();
        let whole = dir.path().join("Tide.7z");
        assert_eq!(got, std::slice::from_ref(&whole));
        assert_eq!(std::fs::read(&whole).unwrap(), b"7z\xBC\xAF\x27\x1Crest");
        assert!(!s1.exists() && !s2.exists());
        assert_eq!(part_of(Path::new("x.r00")), ("x".into(), 2));
        assert_eq!(part_of(Path::new("X.Part01.RAR")), ("x".into(), 1));
        assert!(arrange(vec![put("readme.txt", b"hello")]).is_err());
    }

    /// A post found and downloaded against stand-in sites: its search (the
    /// API's answer, matched by VNDB; the first title finding none), its
    /// page's links (Pixeldrain's, one gone: Buzzheavier's parts instead),
    /// its password and the site's after it.
    #[test]
    fn a_post_found_and_downloaded() {
        let _net = crate::mock_http::mocked();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let page = r#"<article><div class="entry-content"><p>Password: lamp.example</p>
            <a href="https://pixeldrain.com/u/p1">1</a><a href="https://pixeldrain.com/u/gone">2</a>
            <a href="https://buzzheavier.com/b1">Part 1</a> <a href="https://buzzheavier.com/b2">Part 2</a>
            </div></article>"#;
        let base = rt.block_on(mock(move |req| {
            let path = req.target.split('?').next().unwrap_or("").to_owned();
            match path.as_str() {
                "/www.ryuugames.com/wp-json/wp/v2/posts" => {
                    let q = req.query()["search"].clone();
                    if q == "lamp street" {
                        reply(200, json!([]))
                    } else {
                        assert_eq!(q, "ranpu doori");
                        reply(200, json!([
                            {"link": "https://www.ryuugames.com/ranpu-doori/", "title": {"rendered": "Ranpu Doori"},
                             "content": {"rendered": "<a href=\"https://vndb.org/v17\">VNDB</a>"}},
                            {"link": "https://www.ryuugames.com/ranpu-doori-2/", "title": {"rendered": "Ranpu Doori 2"},
                             "content": {"rendered": "<a href=\"https://vndb.org/v18\">VNDB</a>"}}]))
                    }
                }
                "/www.ryuugames.com/" => Resp::html(200, "<html><body>nothing found</body></html>"),
                "/www.ryuugames.com/ranpu-doori/" => Resp::html(200, page),
                "/pixeldrain.com/api/file/p1/info" => {
                    reply(200, json!({"name": "Lamp.part1.rar", "size": 4}))
                }
                "/pixeldrain.com/api/file/gone/info" => {
                    reply(404, json!({"success": false, "message": "The file could not be found"}))
                }
                "/buzzheavier.com/b1/download" | "/buzzheavier.com/b2/download" => {
                    let n = &path["/buzzheavier.com/".len().."/buzzheavier.com/".len() + 2];
                    Resp {
                        status: 204,
                        headers: vec![("hx-redirect".into(), format!("https://dl.buzzheavier.com/f/{n}"))],
                        body: Vec::new(),
                    }
                }
                "/dl.buzzheavier.com/f/b1" | "/dl.buzzheavier.com/f/b2" => {
                    let part = if path.ends_with("b1") { 1 } else { 2 };
                    let mut r = Resp::binary(200, if part == 1 { b"Rar!".to_vec() } else { b"more".to_vec() });
                    r.headers.push((
                        "Content-Disposition".into(),
                        format!("attachment; filename=\"Lamp.part{part}.rar\""),
                    ));
                    r
                }
                other => panic!("asked {other}"),
            }
        }));
        *BASE.lock().unwrap() = Some(base.clone());
        *filehosts::BASE.lock().unwrap() = Some(base);
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                *BASE.lock().unwrap() = None;
                *filehosts::BASE.lock().unwrap() = None;
            }
        }
        let _reset = Reset;
        let http = reqwest::Client::new();
        let queries = ["Lamp Street".to_owned(), "Ranpu Doori".to_owned()];
        let posts = rt
            .block_on(find(&http, FreeSite::Ryuugames, 17, &queries, &queries))
            .unwrap();
        assert_eq!(posts.len(), 1);
        assert_eq!(posts[0].url, "https://www.ryuugames.com/ranpu-doori/");
        let dir = tempfile::tempdir().unwrap();
        let progress = Progress::default();
        let got = rt
            .block_on(download(
                &http,
                FreeSite::Ryuugames,
                &posts[0].url,
                None,
                &dir.path().join("dl"),
                &progress,
            ))
            .unwrap();
        assert_eq!(got.host, Host::Buzzheavier);
        assert_eq!(
            got.files
                .iter()
                .map(|f| f.file_name().unwrap().to_string_lossy().into_owned())
                .collect::<Vec<_>>(),
            ["Lamp.part1.rar", "Lamp.part2.rar"]
        );
        assert_eq!(got.passwords[0], "lamp.example");
        assert!(got.passwords.contains(&"ryuugames.com".to_owned()));
        assert_eq!(progress.done.load(Ordering::Relaxed), 8);
    }

    /// A Kimochi Gaming post found and downloaded against a stand-in site
    /// (its search page and post page as they are), nothing shown: its
    /// links each its own page, passed in the browser out of sight (a
    /// stand-in browser, asked quietly with PASS_SCRIPT), where it sends the
    /// browser taken (off the site; or a link in its answer's page); the
    /// English download's best host first (Pixeldrain's file gone: Google
    /// Drive's next), the site's password. A page whose check didn't let
    /// the browser through, one sending it elsewhere, one too slow: each
    /// host tried in turn, and all said.
    #[test]
    fn a_kimochi_post_found_and_downloaded() {
        use crate::web_sign_in::{Browse, Browsed, set_browser};
        static ASKED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
        static FAILING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        let _one = crate::web_sign_in::TEST_BROWSER
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        set_browser(|b: Browse| {
            Box::pin(async move {
                assert_eq!(
                    (b.mode.as_str(), b.quiet, b.script.as_str()),
                    ("pass", true, PASS_SCRIPT)
                );
                ASKED.lock().unwrap().push(b.url.clone());
                let token = b.url.trim_start_matches("https://kimochi.info/download/");
                let sent_on = |to: &str| Browsed {
                    url: b.url.clone(),
                    download: to.into(),
                    ..Default::default()
                };
                let failing = FAILING.load(Ordering::Relaxed);
                Ok(match &token[..4] {
                    "d4d4" if failing => Browsed {
                        error: "check".into(),
                        ..Default::default()
                    },
                    "d4d4" => sent_on("https://pixeldrain.com/u/kgone"),
                    "c3c3" if failing => sent_on("https://ads.example/win"),
                    // (Its answer a page of its own, with the host's link.)
                    "c3c3" => Browsed {
                        url: "https://kimochi.info/download/file/".into(),
                        html: r#"<p>Your file:</p><a href="https://drive.google.com/file/d/kdrive/view?usp=drive_link">Open</a>"#.into(),
                        ..Default::default()
                    },
                    "e5e5" => Browsed {
                        error: "it took too long".into(),
                        ..Default::default()
                    },
                    other => panic!("passed {other}"),
                })
            })
        });
        let _net = crate::mock_http::mocked();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let base = rt.block_on(mock(move |req| {
            let path = req.target.split('?').next().unwrap_or("").to_owned();
            match path.as_str() {
                "/kimochi.info/" => {
                    assert_eq!(req.query()["s"], "lamp street");
                    Resp::html(200, include_str!("testdata/kimochi-search.html"))
                }
                "/kimochi.info/lamp-street-v1-02-rj01000001" => {
                    Resp::html(200, include_str!("testdata/kimochi-post.html"))
                }
                "/pixeldrain.com/api/file/kgone/info" => reply(
                    404,
                    json!({"success": false, "value": "not_found", "message": "The entity you requested could not be found"}),
                ),
                "/drive.usercontent.google.com/download" => {
                    assert_eq!(req.query()["id"], "kdrive");
                    let mut r = Resp::binary(200, b"Rar!\x1a\x07\x01\x00lamp".to_vec());
                    r.headers.push((
                        "Content-Disposition".into(),
                        "attachment; filename=\"LampStreet.rar\"".into(),
                    ));
                    r
                }
                other => panic!("asked {other}"),
            }
        }));
        *BASE.lock().unwrap() = Some(base.clone());
        *filehosts::BASE.lock().unwrap() = Some(base);
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                *BASE.lock().unwrap() = None;
                *filehosts::BASE.lock().unwrap() = None;
                crate::web_sign_in::clear_browser();
            }
        }
        let _reset = Reset;
        let http = reqwest::Client::new();
        let titles = ["Lamp Street".to_owned(), "ランプ通り".to_owned()];
        let posts = rt
            .block_on(find(&http, FreeSite::Kimochi, 17, &titles[..1], &titles))
            .unwrap();
        assert_eq!(posts.len(), 2, "{posts:?}");
        assert_eq!(
            posts[0].url,
            "https://kimochi.info/lamp-street-v1-02-rj01000001"
        );
        let dir = tempfile::tempdir().unwrap();
        let progress = Progress::default();
        let got = rt
            .block_on(download(
                &http,
                FreeSite::Kimochi,
                &posts[0].url,
                None,
                &dir.path().join("dl"),
                &progress,
            ))
            .unwrap();
        assert_eq!(got.host, Host::GoogleDrive);
        assert_eq!(
            got.files
                .iter()
                .map(|f| f.file_name().unwrap().to_string_lossy().into_owned())
                .collect::<Vec<_>>(),
            ["LampStreet.rar"]
        );
        assert_eq!(got.passwords, ["kimochi.info"]);
        let asked: Vec<String> = std::mem::take(&mut *ASKED.lock().unwrap());
        assert_eq!(asked.len(), 2);
        assert!(asked[0].contains("/d4d4") && asked[1].contains("/c3c3"));

        // (None passed: each host tried, each said.)
        FAILING.store(true, Ordering::Relaxed);
        let e = rt
            .block_on(download(
                &http,
                FreeSite::Kimochi,
                &posts[0].url,
                None,
                &dir.path().join("dl"),
                &progress,
            ))
            .unwrap_err();
        let e = format!("{e:#}");
        assert!(
            e.contains("Pixeldrain link: its check didn't let Ichioshi through")
                && e.contains("sent Ichioshi to https://ads.example/win, not to a file host")
                && e.contains("Workupload link: it took too long"),
            "{e}"
        );
        assert_eq!(ASKED.lock().unwrap().len(), 3);
    }

    /// A Kimochi Gaming game in two parts on Google Drive (two links under
    /// one download, as its posts have them), its names hidden behind its
    /// password (kimochi.info, on its copy button, whose script isn't read
    /// as another), downloaded and opened: Google naming each part in
    /// UTF-8 ("ランプ通り.part1.rar", which reading the header as ASCII
    /// lost, both parts then saved as "download", the second over the
    /// first); or naming neither (both kept, "download (2)" beside, then
    /// named as RAR names them by their headers).
    #[test]
    fn a_kimochi_game_in_parts_downloaded_and_opened() {
        use crate::web_sign_in::{Browse, Browsed, set_browser};
        static NAMED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
        let dir = tempfile::tempdir().unwrap();
        // (The game: a RAR in two parts, its names hidden too.)
        let body: Vec<u8> = (0..150_000u32).map(|i| (i * 7 % 251) as u8).collect();
        let mut b = rars::Builder::new(rars::ArchiveVersion::Rar50)
            .password(Some(b"kimochi.info".to_vec()))
            .header_encryption(true)
            .store(true)
            .volume_size(Some(100_000));
        b.add_bytes(
            b"Night Tide/NightTide.exe".to_vec(),
            body.clone(),
            None,
            None,
        )
        .unwrap();
        std::fs::create_dir_all(dir.path().join("made")).unwrap();
        let made = b
            .write_volumes_to_path(
                &dir.path().join("made/NightTide.part1.rar"),
                false,
                &rars::WriterResources::default(),
                None,
            )
            .unwrap();
        assert_eq!(made.len(), 2, "{made:?}");
        let parts: Vec<Vec<u8>> = made.iter().map(|p| std::fs::read(p).unwrap()).collect();
        let page = r#"<html><body><main><article><h1>Night Tide</h1>
            <section id="downloads"><h2>DOWNLOAD</h2><div><div><span>folder_zip</span><span>Download</span></div>
            <div><a target="_blank" href="https://kimochi.info/download/p1p1.aa.bb/"><div>Google Drive</div></a>
            <a target="_blank" href="https://kimochi.info/download/p2p2.cc.dd/"><div>Google Drive</div></a></div></div></section>
            <section class="archive-password-note"><p>Archive password</p><code>kimochi.info</code>
            <button type="button" data-archive-password="kimochi.info" aria-label="Copy archive password">Copy</button></section>
            <script>(function () { var btn = document.querySelector('.archive-password-note button[data-archive-password]');
              var pass = btn.getAttribute('data-archive-password') || ''; })();</script>
            </article></main></body></html>"#;
        let _one = crate::web_sign_in::TEST_BROWSER
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        set_browser(|b: Browse| {
            Box::pin(async move {
                let id = if b.url.contains("/p1p1") { "p1" } else { "p2" };
                Ok(Browsed {
                    url: b.url.clone(),
                    download: format!("https://drive.google.com/file/d/{id}/view?usp=drive_link"),
                    ..Default::default()
                })
            })
        });
        let _net = crate::mock_http::mocked();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let base = rt.block_on(mock(move |req| {
            let path = req.target.split('?').next().unwrap_or("").to_owned();
            match path.as_str() {
                "/kimochi.info/night-tide" => Resp::html(200, page),
                "/drive.usercontent.google.com/download" => {
                    let n = if req.query()["id"] == "p1" { 1 } else { 2 };
                    let mut r = Resp::binary(200, parts[n - 1].clone());
                    if NAMED.load(Ordering::Relaxed) {
                        // (As Google writes it: the name as it is, then
                        // encoded.)
                        let name = format!("ランプ通り.part{n}.rar");
                        let enc: String =
                            url::form_urlencoded::byte_serialize(name.as_bytes()).collect();
                        r.headers.push((
                            "Content-Disposition".into(),
                            format!("attachment; filename=\"{name}\"; filename*=UTF-8''{enc}"),
                        ));
                    }
                    r
                }
                other => panic!("asked {other}"),
            }
        }));
        *BASE.lock().unwrap() = Some(base.clone());
        *filehosts::BASE.lock().unwrap() = Some(base);
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                *BASE.lock().unwrap() = None;
                *filehosts::BASE.lock().unwrap() = None;
                crate::web_sign_in::clear_browser();
            }
        }
        let _reset = Reset;
        let http = reqwest::Client::new();
        for (named, names) in [
            (true, ["ランプ通り.part1.rar", "ランプ通り.part2.rar"]),
            (false, ["download.part1.rar", "download.part2.rar"]),
        ] {
            NAMED.store(named, Ordering::Relaxed);
            let dl = dir.path().join(format!("dl-{named}"));
            let got = rt
                .block_on(download(
                    &http,
                    FreeSite::Kimochi,
                    "https://kimochi.info/night-tide",
                    None,
                    &dl,
                    &Progress::default(),
                ))
                .unwrap();
            assert_eq!(got.passwords, ["kimochi.info"]);
            assert_eq!(got.files.len(), 2);
            let files = crate::vn::install::name_rar_parts(got.files, &got.passwords);
            let files = arrange(files).unwrap();
            let file_names: Vec<String> = (files.iter())
                .map(|f| f.file_name().unwrap().to_string_lossy().into_owned())
                .collect();
            assert_eq!(file_names, names[..1], "{named}");
            let mut on_disk: Vec<String> = (std::fs::read_dir(&dl).unwrap())
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            on_disk.sort();
            assert_eq!(on_disk, names, "{named}");
            let out = dir.path().join(format!("out-{named}"));
            crate::vn::install::unpack(&files[0], &out, &got.passwords)
                .unwrap_or_else(|e| panic!("{named}: {e:#}"));
            assert_eq!(
                std::fs::read(out.join("Night Tide/NightTide.exe")).unwrap(),
                body
            );
        }
    }

    /// A host's address in a site's answer page: a link to one (not the
    /// site's own), a refresh to one, one its form carries; none: none.
    #[test]
    fn a_hosts_address_in_a_page() {
        let at = "https://kimochi.info/download/file/";
        let got = |html: &str| host_in(html, at);
        assert_eq!(
            got(r#"<a href="/faqs/">FAQ</a><a href="https://mega.nz/file/x#k">Get it</a>"#)
                .as_deref(),
            Some("https://mega.nz/file/x#k")
        );
        assert_eq!(
            got(r#"<meta http-equiv="Refresh" content="0; URL='https://pixeldrain.com/u/abc'">"#)
                .as_deref(),
            Some("https://pixeldrain.com/u/abc")
        );
        assert_eq!(
            got(r#"<form><input type="hidden" name="u" value="aHR0cHM6Ly9waXhlbGRyYWluLmNvbS91L2FiYw=="></form>"#)
                .as_deref(),
            Some("https://pixeldrain.com/u/abc")
        );
        assert_eq!(
            got(r#"<p>Verification failed.</p><a href="/">Home</a>"#),
            None
        );
    }

    /// A Ryuugames post, as it is: no links, its buttons (each sends the
    /// site a form, for the host its words name), under its download's
    /// label and each server's; its password; not its VIP link, its related
    /// posts' or its sidebar's; a host Ichioshi doesn't know, said. The
    /// first server's taken (the others: the same game, on the same hosts).
    #[test]
    fn ryuugames_post_read() {
        let html = include_str!("testdata/ryuugames-post.html");
        let url = "https://www.ryuugames.com/eng-night-tide-free-download/";
        let page = post_page(html, url, FreeSite::Ryuugames);
        assert_eq!(
            page.links[0].url,
            "https://www.ryuugames.com/processing/?ryuu_sl_action=process&post_id=100001\
             &shortcode_id=ryuu1&link_key=1a_1"
        );
        let read: Vec<(String, Host, Via, &str)> = (page.links.iter())
            .map(|l| {
                let key = (url::Url::parse(&l.url).unwrap().query_pairs())
                    .find(|(k, _)| k == "link_key")
                    .map(|(_, v)| v.into_owned())
                    .unwrap_or_default();
                (key, l.host, l.via, l.group.as_str())
            })
            .collect();
        let (one, two, three) = (
            "PC+Android SERVER1",
            "PC+Android SERVER2",
            "PC+Android SERVER3",
        );
        let want = [
            ("1a_1", Host::Mediafire, one),
            ("1a_2", Host::Mega, one),
            ("1a_3", Host::Buzzheavier, one),
            ("1a_4", Host::Pixeldrain, one),
            ("1a_5", Host::Datanodes, one),
            ("1b_1", Host::Mega, two),
            ("1b_2", Host::Buzzheavier, two),
            ("1b_3", Host::Datanodes, two),
            ("1c_1", Host::Mediafire, three),
            ("1c_2", Host::Mega, three),
            ("1c_3", Host::Pixeldrain, three),
        ]
        .map(|(k, h, g)| (k.to_owned(), h, Via::Form, g));
        assert_eq!(read, want);
        assert!(page.links.iter().all(|l| !l.patch));
        assert_eq!(page.passwords, ["ryuugames.com"]);
        assert!(page.more.is_empty(), "{:?}", page.more);
        assert_eq!(page.unknown, ["VikingFile"]);
        let (games, patches) = page.wanted();
        assert!(patches.is_empty());
        let hosts: Vec<(Host, usize)> = (by_host(&games).into_iter())
            .map(|(h, l)| (h, l.len()))
            .collect();
        assert_eq!(
            hosts,
            [
                (Host::Pixeldrain, 1),
                (Host::Buzzheavier, 1),
                (Host::Mediafire, 1),
                (Host::Mega, 1),
                (Host::Datanodes, 1)
            ]
        );

        // (Its "processing" page's answer: the host's address, in base64
        // JSON, in its own form.)
        assert_eq!(
            given(include_str!("testdata/ryuugames-processing.html")).as_deref(),
            Some("https://www.mediafire.com/file/nt0mf0001/%5BRyuugames%5D+NT_V1.0.rar/file")
        );
        assert_eq!(
            given("<form><input name=\"to\" value=\"https://pixeldrain.com/u/x\"></form>")
                .as_deref(),
            Some("https://pixeldrain.com/u/x")
        );
        assert_eq!(given("<p>This link has expired.</p>"), None);
    }

    /// A Ryuugames post downloaded against a stand-in site (its post page
    /// and its "processing" page as they are): each button's form sent as
    /// its page's script sends it, from the post; the best host first:
    /// Pixeldrain's file gone, Buzzheavier's answer without its address,
    /// Mediafire's given and downloaded; the site's password.
    #[test]
    fn a_ryuugames_post_downloaded() {
        const POST: &str = "https://www.ryuugames.com/eng-night-tide-free-download/";
        static SENT: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
        let _net = crate::mock_http::mocked();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let base = rt.block_on(mock(move |req| {
            let path = req.target.split('?').next().unwrap_or("").to_owned();
            match path.as_str() {
                "/www.ryuugames.com/eng-night-tide-free-download/" => {
                    Resp::html(200, include_str!("testdata/ryuugames-post.html"))
                }
                "/www.ryuugames.com/processing/" => {
                    assert_eq!(req.method, "POST");
                    assert_eq!(req.headers["referer"], POST);
                    let form = req.form();
                    assert_eq!(form["ryuu_sl_action"], "process");
                    assert_eq!(form["post_id"], "100001");
                    assert_eq!(form["shortcode_id"], "ryuu1");
                    let key = form["link_key"].clone();
                    SENT.lock().unwrap().push(key.clone());
                    match key.as_str() {
                        "1a_4" => {
                            let carried = base64::engine::general_purpose::STANDARD
                                .encode(r#"{"url":"https:\/\/pixeldrain.com\/u\/ntgone","post_id":100001}"#);
                            Resp::html(
                                200,
                                &format!(r#"<form id="continueForm" method="POST"><input type="hidden" name="host" value="{carried}"></form>"#),
                            )
                        }
                        "1a_3" => Resp::html(200, "<html><body><p>This link has expired.</p></body></html>"),
                        "1a_1" => Resp::html(200, include_str!("testdata/ryuugames-processing.html")),
                        other => panic!("sent {other}"),
                    }
                }
                "/pixeldrain.com/api/file/ntgone/info" => reply(
                    404,
                    json!({"success": false, "value": "not_found", "message": "The entity you requested could not be found"}),
                ),
                p if p.starts_with("/www.mediafire.com/file/nt0mf0001/") => Resp::html(
                    200,
                    r#"<html><body><a class="input popsok" aria-label="Download file" href="https://download1.mediafire.com/nt0/nt0mf0001/NT_V1.0.rar" id="downloadButton">Download (339MB)</a></body></html>"#,
                ),
                "/download1.mediafire.com/nt0/nt0mf0001/NT_V1.0.rar" => {
                    let mut r = Resp::binary(200, b"Rar!\x1a\x07\x01\x00tide".to_vec());
                    r.headers.push((
                        "Content-Disposition".into(),
                        "attachment; filename=\"NT_V1.0.rar\"".into(),
                    ));
                    r
                }
                other => panic!("asked {other}"),
            }
        }));
        *BASE.lock().unwrap() = Some(base.clone());
        *filehosts::BASE.lock().unwrap() = Some(base);
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                *BASE.lock().unwrap() = None;
                *filehosts::BASE.lock().unwrap() = None;
            }
        }
        let _reset = Reset;
        let http = reqwest::Client::new();
        let dir = tempfile::tempdir().unwrap();
        let progress = Progress::default();
        let got = rt
            .block_on(download(
                &http,
                FreeSite::Ryuugames,
                POST,
                None,
                &dir.path().join("dl"),
                &progress,
            ))
            .unwrap();
        assert_eq!(got.host, Host::Mediafire);
        assert_eq!(
            got.files
                .iter()
                .map(|f| f.file_name().unwrap().to_string_lossy().into_owned())
                .collect::<Vec<_>>(),
            ["NT_V1.0.rar"]
        );
        assert_eq!(got.passwords, ["ryuugames.com"]);
        assert_eq!(*SENT.lock().unwrap(), ["1a_4", "1a_3", "1a_1"]);
    }

    /// Kimochi Gaming as it is (network): its search page read (its REST
    /// API closed), its posts found (ICHIOSHI_TEST_KIMOCHI: the words
    /// searched for); the first's page: its links (its own pages, each
    /// naming its host), its password the site's.
    #[tokio::test]
    #[ignore = "network"]
    #[allow(
        clippy::await_holding_lock,
        reason = "the lock orders whole tests, each on its own runtime"
    )]
    async fn kimochi_as_it_is() {
        let _net = crate::mock_http::real();
        let http = reqwest::Client::new();
        let words =
            std::env::var("ICHIOSHI_TEST_KIMOCHI").unwrap_or_else(|_| "english patch".into());
        let posts = search(&http, FreeSite::Kimochi, &words, true)
            .await
            .unwrap();
        eprintln!("{} posts", posts.len());
        assert!(!posts.is_empty());
        for p in &posts {
            assert!(!p.title.is_empty() && p.url.starts_with("https://kimochi.info/"));
        }
        let post = &posts[0];
        let (status, html) = read(&http, FreeSite::Kimochi, &post.url, Browser::Never)
            .await
            .unwrap();
        assert_eq!(status, 200);
        let page = post_page(&html, &post.url, FreeSite::Kimochi);
        let links: Vec<(&str, Via, &str)> = (page.links.iter())
            .map(|l| (l.host.name(), l.via, l.group.as_str()))
            .collect();
        eprintln!("links {links:?}, unknown {:?}", page.unknown);
        assert!(page.passwords.iter().any(|p| p == "kimochi.info"));
    }

    /// Ryuugames as it is (network): its search, a post's page and one of
    /// its buttons' forms sent, to the host link it gives (the host's own
    /// metadata, and the first 4 KB of its file: an archive's start; not
    /// downloaded); or its browser check turning Ichioshi away, said as
    /// such.
    #[tokio::test]
    #[ignore = "network"]
    #[allow(
        clippy::await_holding_lock,
        reason = "the lock orders whole tests, each on its own runtime"
    )]
    async fn ryuugames_as_it_is() {
        let _net = crate::mock_http::real();
        let http = reqwest::Client::new();
        let words = std::env::var("ICHIOSHI_TEST_RYUUGAMES").unwrap_or_else(|_| "english".into());
        let posts = match search(&http, FreeSite::Ryuugames, &words, true).await {
            Ok(posts) => posts,
            Err(e) => {
                eprintln!("{e:#}");
                assert!(format!("{e:#}").contains("browser check"), "{e:#}");
                return;
            }
        };
        let linked = posts.iter().filter(|p| !p.vndb.is_empty()).count();
        eprintln!("{} posts, {linked} linking VNDB", posts.len());
        assert!(!posts.is_empty());
        let post = &posts[0];
        let (status, html) = read(&http, FreeSite::Ryuugames, &post.url, Browser::Never)
            .await
            .unwrap();
        assert_eq!(status, 200);
        let page = post_page(&html, &post.url, FreeSite::Ryuugames);
        let links: Vec<(&str, Via, &str, bool)> = (page.links.iter())
            .map(|l| (l.host.name(), l.via, l.group.as_str(), l.patch))
            .collect();
        eprintln!(
            "links {links:?}, passwords {:?}, more {:?}, unknown {:?}",
            page.passwords, page.more, page.unknown
        );
        assert!(page.passwords.iter().any(|p| p == "ryuugames.com"));
        // (Each host Ichioshi downloads from by itself in turn, the first
        // two of the download taken: its button's form sent, the host's
        // own metadata asked, until one gives its file.)
        let (games, _) = page.wanted();
        for (host, links) in by_host(&games).into_iter().take(2) {
            let link = &links[0];
            assert_eq!(link.via, Via::Form);
            let to = match sent(&http, FreeSite::Ryuugames, &post.url, link).await {
                Ok(to) => to,
                Err(e) => {
                    eprintln!("its {} button: {e:#}", host.name());
                    continue;
                }
            };
            // (Its own host's link, or one through a link shortener.)
            let to_host = filehosts::host_of(&to);
            assert!(
                to_host == Some(host) || to_host == Some(Host::Shortener),
                "{to}"
            );
            let files = match filehosts::files(&http, &to, None).await {
                Ok(files) => files,
                Err(e) => {
                    eprintln!("its {} button gave its link; {e:#}", host.name());
                    continue;
                }
            };
            eprintln!(
                "its {} button gave its link: {} file(s), named {}, sized {}",
                host.name(),
                files.len(),
                files[0].name.is_some(),
                files[0].size.is_some()
            );
            let mut resp = http
                .get(&files[0].url)
                .header(reqwest::header::USER_AGENT, crate::ddl::AGENT)
                .header(reqwest::header::RANGE, "bytes=0-4095")
                .send()
                .await
                .unwrap();
            let mut start = Vec::new();
            while start.len() < 4096 {
                match resp.chunk().await.unwrap() {
                    Some(c) => start.extend_from_slice(&c),
                    None => break,
                }
            }
            drop(resp);
            let archive = [&b"Rar!"[..], b"7z\xbc\xaf", b"PK\x03\x04"]
                .iter()
                .any(|m| start.starts_with(m));
            eprintln!(
                "its first {} bytes: an archive's start, {archive}",
                start.len().min(4096)
            );
            assert!(archive);
            break;
        }
    }
}
