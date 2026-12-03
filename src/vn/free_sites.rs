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

    /// Passwords tried after the post's own (such sites' archives often
    /// have their address as theirs).
    fn passwords(self) -> &'static [&'static str] {
        match self {
            FreeSite::Kimochi => &["kimochi.info", "kimochi", "www.kimochi.info"],
            FreeSite::Ryuugames => &["ryuugames.com", "ryuugames", "www.ryuugames.com"],
        }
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
    })
    .await?;
    if !got.error.is_empty() {
        bail!("{} wasn't readable ({})", site.name(), got.error);
    }
    Ok((200, got.html))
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
    match read(http, site, &api, Browser::Never).await {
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
/// else each heading's link to a post.
pub fn search_page(html: &str, site: FreeSite) -> Vec<Post> {
    let doc = dom_query::Document::from(html);
    let Ok(base) = url::Url::parse(site.site()) else {
        return Vec::new();
    };
    let mut out: Vec<Post> = Vec::new();
    let take = |out: &mut Vec<Post>, href: &str, title: String, date: String| {
        let Ok(u) = base.join(href.trim()) else {
            return;
        };
        let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
        if title.is_empty() || !a_post(site, &u) || out.iter().any(|p| p.url == u.as_str()) {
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
    let articles = doc.select("article");
    for art in articles.iter() {
        let a = art.select(heading).first();
        let Some(href) = a.attr("href") else { continue };
        let date = (art.select("time[datetime]").attr("datetime"))
            .map(|d| d.chars().take(10).collect())
            .unwrap_or_default();
        let title = a
            .attr("title")
            .map(|t| t.to_string())
            .filter(|t| !t.trim().is_empty());
        take(
            &mut out,
            &href,
            title.unwrap_or_else(|| a.text().to_string()),
            date,
        );
    }
    if out.is_empty() {
        for a in doc.select("h2 a[href], h3 a[href]").iter() {
            let Some(href) = a.attr("href") else { continue };
            take(&mut out, &href, a.text().to_string(), String::new());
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

/// A link of a post's on a file host.
#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    pub url: String,
    pub host: Host,
}

/// What a post's page has: its links on file hosts (in its order), the
/// passwords it gives its archives, and its own pages it links as
/// downloads (followed when it has no links itself).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PostPage {
    pub links: Vec<Link>,
    pub passwords: Vec<String>,
    pub more: Vec<String>,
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

/// A post's page read (see PostPage): its article (its comments, sidebars,
/// related posts and the site's header and footer left out).
pub fn post_page(html: &str, page: &str, site: FreeSite) -> PostPage {
    static ADDRESS: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r#"https?://[^\s"'<>]+"#).unwrap());
    static TAG: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"<[^>]*>").unwrap());
    static PASSWORD: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(
            r#"(?i)\b(?:pass(?:word)?|pwd?)\b\s*(?:is\s*)?[:：=]\s*["'“「]?([^\s"'”」<>]{2,64})"#,
        )
        .unwrap()
    });
    let doc = dom_query::Document::from(html);
    doc.select(
        "#comments, .comments-area, .comment-list, .comments, #respond, .related-posts, \
         .jp-relatedposts, .yarpp-related, .sidebar, #sidebar, aside, body > header, \
         body > footer, #masthead, #colophon, nav",
    )
    .remove();
    let root = [
        "article .entry-content",
        ".entry-content",
        ".post-content",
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
    let add = |link: String, out: &mut PostPage| {
        let Some(host) = filehosts::host_of(&link) else {
            return;
        };
        if !out.links.iter().any(|l| l.url == link) {
            out.links.push(Link { url: link, host });
        }
    };
    for a in root.select("a[href]").iter() {
        let Some(href) = a.attr("href") else { continue };
        let Ok(u) = base.join(href.trim()) else {
            continue;
        };
        if filehosts::host_of(u.as_str()).is_some() || u.scheme() == "magnet" {
            add(u.to_string(), &mut out);
        } else if let Some(c) = carried(&u) {
            add(c, &mut out);
        } else if site.has(&u)
            && u.path() != base.path()
            && (u.path().to_ascii_lowercase().contains("download")
                || a.text().to_ascii_lowercase().contains("download"))
            && !out.more.contains(&u.to_string())
            && out.more.len() < 3
        {
            out.more.push(u.to_string());
        }
    }
    // (Addresses written out, not linked.)
    let html = root.html();
    for m in ADDRESS.find_iter(&html) {
        let link = m
            .as_str()
            .trim_end_matches(['.', ',', ')', ';'])
            .replace("&amp;", "&");
        add(link, &mut out);
    }
    let text = html_text(&TAG.replace_all(&html, " "));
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

/// A post's links, each host's together (in the post's order: a game's
/// parts), the best host first.
pub fn by_host(links: &[Link]) -> Vec<(Host, Vec<String>)> {
    let mut out: Vec<(Host, Vec<String>)> = Vec::new();
    for l in links {
        match out.iter_mut().find(|(h, _)| *h == l.host) {
            Some((_, urls)) => urls.push(l.url.clone()),
            None => out.push((l.host, vec![l.url.clone()])),
        }
    }
    out.sort_by_key(|(h, _)| *h);
    out
}

/// What a post's download gave: its files (in the order they came), the
/// passwords to try on its archives, and the host they came from.
#[derive(Debug)]
pub struct Fetched {
    pub files: Vec<PathBuf>,
    pub passwords: Vec<String>,
    pub host: Host,
}

/// A post's files downloaded into `dir`: its page read (shown in the
/// browser if its check wants you), then each host's links in turn, best
/// first, until one host's all come (the rest of a host that failed
/// cleared away; `progress` started again for the next).
pub async fn download(
    http: &reqwest::Client,
    site: FreeSite,
    post: &str,
    debrid: Option<&crate::debrid::Client>,
    dir: &Path,
    progress: &Progress,
) -> Result<Fetched> {
    let (status, html) = read(http, site, post, Browser::Shown).await?;
    if status >= 400 {
        bail!("{}'s page for it said {status}", site.name());
    }
    let mut page = post_page(&html, post, site);
    if page.links.is_empty() {
        for more in std::mem::take(&mut page.more) {
            let Ok((200, html)) = read(http, site, &more, Browser::Shown).await else {
                continue;
            };
            let next = post_page(&html, &more, site);
            page.links.extend(next.links);
            page.passwords.extend(next.passwords);
        }
    }
    if page.links.is_empty() {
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
    let mut failed: Vec<String> = Vec::new();
    for (host, links) in by_host(&page.links) {
        progress.total.store(0, Ordering::Relaxed);
        progress.done.store(0, Ordering::Relaxed);
        let _ = std::fs::remove_dir_all(dir);
        match fetch_host(http, &links, debrid, dir, progress).await {
            Ok(files) => {
                return Ok(Fetched {
                    files,
                    passwords,
                    host,
                });
            }
            Err(e) if progress.cancel.load(Ordering::Relaxed) => return Err(e),
            Err(e) => {
                tracing::info!("{}: {}: {e:#}", site.name(), host.name());
                failed.push(format!("{}: {e:#}", host.name()));
            }
        }
    }
    let _ = std::fs::remove_dir_all(dir);
    bail!("none of its links worked ({})", failed.join("; "))
}

/// A host's links' files, all downloaded into `dir`.
async fn fetch_host(
    http: &reqwest::Client,
    links: &[String],
    debrid: Option<&crate::debrid::Client>,
    dir: &Path,
    progress: &Progress,
) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    for l in links {
        files.extend(filehosts::files(http, l, debrid).await?);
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
fn part_of(path: &Path) -> (String, u32) {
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
        ];
        for t in yes {
            assert!(is_its(&post(t, &[]), 17, &titles), "{t}");
        }
        let no = [
            "Lamp Street 2",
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
}
