//! The stores Ichioshi reads with your session there, signed in on their
//! own pages (web_sign_in): MangaGamer (its Game Library page), Johren (your
//! profile, and each game's page; its 18+ side apart) and DLsite (its Play
//! API, as DLsite's own apps use it) and Denpasoft (its WooCommerce
//! account's Downloads page). The games you own there, and their
//! files (a game's parts, or a patch's), downloaded with your session.

use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::web_sign_in::{Page, Session};

/// A stand-in for the stores' hosts, for tests (each host a path under it).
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

/// The Cookie header for an address of a store's (MangaGamer's with its
/// age check passed).
fn cookie_for(s: &Session, shop: Shop, url: &str) -> Option<String> {
    // (DLsite's session is on all of dlsite.com: its file server's too.)
    if shop == Shop::Dlsite {
        return s.header_merged();
    }
    // (A WooCommerce store's session only to it: not to where its files
    // are.)
    if let Some(base) = shop.woocommerce() {
        let host = url::Url::parse(url).ok()?.host_str()?.to_owned();
        if !same_site(&host, base) {
            return None;
        }
    }
    let c = s.header_for(url);
    if shop == Shop::MangaGamer {
        return Some(match c {
            Some(c) => format!("{c}; agechk=true"),
            None => "agechk=true".into(),
        });
    }
    c
}

/// A request as the browser your session is from (its User-Agent: a bot
/// check's pass, Cloudflare's, holds only for it).
fn as_browser(req: reqwest::RequestBuilder, s: &Session) -> reqwest::RequestBuilder {
    match &s.user_agent {
        Some(ua) => req.header(reqwest::header::USER_AGENT, ua),
        None => req,
    }
}

/// Whether an answer is a bot check's (Cloudflare's: its challenge, or its
/// block), not the store's.
fn bot_check(resp: &reqwest::Response) -> bool {
    let h = resp.headers();
    let said = |name: &str| {
        (h.get(name))
            .and_then(|v| v.to_str().ok())
            .map(str::to_lowercase)
    };
    let cloudflare = said("server").is_some_and(|s| s.contains("cloudflare"));
    said("cf-mitigated").is_some_and(|m| m.contains("challenge"))
        || (cloudflare && matches!(resp.status().as_u16(), 403 | 429 | 503))
}

/// What to say when a store's bot check stopped Ichioshi.
pub fn bot_check_said(shop: Shop) -> String {
    format!(
        "{0}'s browser check (Cloudflare) blocked Ichioshi. Tap \"Sign in again\" next to {0} \
         (Settings › Lists)",
        shop.name()
    )
}

/// A store read with your session there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Shop {
    MangaGamer,
    Johren,
    /// Johren's 18+ side (johren.games), signed in to apart.
    Johren18,
    Dlsite,
    Denpasoft,
    KaguraGames,
    SekaiProject,
    Nutaku,
}

/// Whether a host is a site's (its own, or one of its subdomains):
/// "www.kaguragames.com" of "https://www.kaguragames.com".
fn same_site(host: &str, base: &str) -> bool {
    let site = url::Url::parse(base)
        .ok()
        .and_then(|u| u.host_str().map(str::to_owned))
        .unwrap_or_default();
    let bare = site.trim_start_matches("www.");
    host == site || host == bare || host.ends_with(&format!(".{bare}"))
}

impl Shop {
    pub const ALL: [Shop; 8] = [
        Shop::MangaGamer,
        Shop::Johren,
        Shop::Johren18,
        Shop::Dlsite,
        Shop::Denpasoft,
        Shop::KaguraGames,
        Shop::SekaiProject,
        Shop::Nutaku,
    ];

    /// A WooCommerce store's site (its account's Downloads page read the
    /// same way for each): Denpasoft's, Kagura Games', Sekai Project's.
    pub fn woocommerce(self) -> Option<&'static str> {
        match self {
            Shop::Denpasoft => Some("https://denpasoft.com"),
            Shop::KaguraGames => Some("https://www.kaguragames.com"),
            Shop::SekaiProject => Some("https://sekaiproject.com"),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Shop::MangaGamer => "MangaGamer",
            Shop::Johren => "Johren",
            Shop::Johren18 => "Johren 18+",
            Shop::Dlsite => "DLsite",
            Shop::Denpasoft => "Denpasoft",
            Shop::KaguraGames => "Kagura Games",
            Shop::SekaiProject => "Sekai Project",
            Shop::Nutaku => "Nutaku",
        }
    }

    /// Its key (in a game's record: "mangagamer:1234").
    pub fn key(self) -> &'static str {
        match self {
            Shop::MangaGamer => "mangagamer",
            Shop::Johren => "johren",
            Shop::Johren18 => "johren18",
            Shop::Dlsite => "dlsite",
            Shop::Denpasoft => "denpasoft",
            Shop::KaguraGames => "kagura",
            Shop::SekaiProject => "sekai",
            Shop::Nutaku => "nutaku",
        }
    }

    pub fn of_key(key: &str) -> Option<Shop> {
        Shop::ALL.into_iter().find(|s| s.key() == key)
    }

    /// VNDB's name for its links ("title:…" for a store VNDB doesn't
    /// link: its games found by their names only).
    pub fn vndb_link(self) -> &'static str {
        match self {
            Shop::MangaGamer => "mg",
            Shop::Johren | Shop::Johren18 => "johren",
            Shop::Dlsite => "dlsite",
            Shop::Denpasoft => "denpa",
            Shop::KaguraGames => "kagura",
            Shop::SekaiProject => "title:sekai",
            Shop::Nutaku => "nutaku",
        }
    }

    /// What signing in to it gives, said.
    pub fn about(self) -> &'static str {
        match self {
            Shop::MangaGamer => {
                "The games and patches in Your Game Library, downloaded and set up here."
            }
            Shop::Johren => {
                "The games and patches in your profile, downloaded and set up here (except those \
                 that need Johren's launcher)."
            }
            Shop::Johren18 => "Johren's 18+ site (johren.games), with a separate sign-in.",
            Shop::Dlsite => {
                "The games in your DLsite library (as listed in DLsite Play), downloaded and set \
                 up here."
            }
            Shop::Denpasoft => {
                "The games and patches in your Denpasoft account, downloaded and set up here."
            }
            Shop::KaguraGames => {
                "The games and patches in your Kagura Games account, downloaded and set up here."
            }
            Shop::SekaiProject => {
                "The downloads in your Sekai Project account, downloaded and set up here."
            }
            Shop::Nutaku => {
                "The PC games in your Nutaku library, downloaded and set up here (browser and \
                 mobile games stay on Nutaku)."
            }
        }
    }

    /// Whether it's only shown with 18+ on (Denpasoft and Nutaku sell only
    /// 18+ games).
    pub fn adult(self) -> bool {
        matches!(self, Shop::Johren18 | Shop::Denpasoft | Shop::Nutaku)
    }

    /// Its own sign-in page, and when you're signed in.
    pub fn page(self) -> Page {
        let (start, done, cookies): (&str, &str, &[&str]) = match self {
            Shop::MangaGamer => (
                "https://www.mangagamer.com/mypage_index.php",
                "!login",
                &["https://www.mangagamer.com/"],
            ),
            Shop::Johren => (
                "https://www.johren.net/login/?url=/profile/",
                "johren.net/profile",
                &["https://www.johren.net/"],
            ),
            Shop::Johren18 => (
                "https://www.johren.games/index/verify/?backUrl=%2Fprofile%2F",
                "johren.games/profile",
                &["https://www.johren.games/"],
            ),
            // (Play's own sign-in: through DLsite's, back to Play, its
            // session made there.)
            Shop::Dlsite => (
                "https://play.dlsite.com/login/",
                "!login",
                &[
                    "https://play.dlsite.com/",
                    "https://www.dlsite.com/",
                    "https://download.dlsite.com/",
                ],
            ),
            // (WooCommerce's sign-in form sends you back to the page it was
            // on, the same address: signed in once WordPress's sign-in
            // cookie is there.)
            Shop::Denpasoft => (
                "https://denpasoft.com/my-account/downloads/",
                "cookie:wordpress_logged_in_",
                &["https://denpasoft.com/"],
            ),
            Shop::KaguraGames => (
                "https://www.kaguragames.com/my-account/downloads/",
                "cookie:wordpress_logged_in_",
                &["https://www.kaguragames.com/"],
            ),
            Shop::SekaiProject => (
                "https://sekaiproject.com/my-account/downloads/",
                "cookie:wordpress_logged_in_",
                &["https://sekaiproject.com/"],
            ),
            // (Its own form, or Google's: signed in once back on Nutaku,
            // past its login pages.)
            Shop::Nutaku => (
                "https://www.nutaku.net/login/",
                "!login@www.nutaku.net",
                &["https://www.nutaku.net/"],
            ),
        };
        Page {
            title: format!("Sign in to {}", self.name()),
            start: start.into(),
            done: done.into(),
            cookie_urls: cookies.iter().map(|c| (*c).to_owned()).collect(),
            preload: Default::default(),
        }
    }
}

/// A game (or patch) you own at a store.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Item {
    /// Its code as VNDB links it (MangaGamer's product code, Johren's
    /// game's name, DLsite's work number).
    pub code: String,
    pub title: String,
    /// Its page at the store.
    pub page: String,
    /// Its files, when the list said them (MangaGamer's).
    pub files: Vec<File>,
}

impl Item {
    /// Whether it's a patch for a game (by its name: a patch, a DLC or
    /// add-on, one "for Steam").
    pub fn is_patch(&self) -> bool {
        is_patch_name(&self.title)
    }

    /// Whether it's a demo, not the game: by its name, its code (a store's
    /// slug, "lamp-street-demo") or its files' names.
    pub fn is_demo(&self) -> bool {
        let file_named = |f: &File| {
            let last = (f.url.split(['?', '#']).next().unwrap_or_default())
                .rsplit('/')
                .next()
                .unwrap_or_default()
                .to_owned();
            is_demo_name(&f.name) || is_demo_name(&last)
        };
        is_demo_name(&self.title) || is_demo_name(&self.code) || self.files.iter().any(file_named)
    }

    /// Its name to find its visual novel by: a demo's without "Demo".
    pub fn title_to_match(&self) -> String {
        without_demo(&self.title)
    }
}

/// Whether a store's name for something says it's a demo of a game (not
/// the game): "Demo" as a word ("Lamp Street Demo", "lamp-street-demo",
/// "LampStreet_Demo.rar"; not "Demon"), a trial version, 体験版.
pub fn is_demo_name(name: &str) -> bool {
    static DEMO: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(
            r"(?i)(^|[^\p{L}\p{N}])(demo|free trial|trial (version|edition|ver))([^\p{L}\p{N}]|$)",
        )
        .unwrap()
    });
    let words = name.replace(['-', '_', '.'], " ");
    DEMO.is_match(&words) || name.contains("体験版") || name.contains("お試し版")
}

/// A name without its "Demo" ("Lamp Street (Free Demo)": "Lamp Street").
pub fn without_demo(name: &str) -> String {
    let demo = regex::Regex::new(
        r"(?i)[\s(\[\-–—:]*\b(free\s+)?(demo|trial\s+(version|edition|ver\.?)|free\s+trial)(\s+version)?\b[\s)\]]*",
    )
    .unwrap();
    let out = demo
        .replace_all(name, " ")
        .replace("体験版", " ")
        .replace("お試し版", " ");
    let out = out.split_whitespace().collect::<Vec<_>>().join(" ");
    if out.is_empty() { name.to_owned() } else { out }
}

/// Whether a store's name for something says it's a patch for a game (not
/// the game): "patch", "DLC", "add-on", "for Steam".
pub fn is_patch_name(name: &str) -> bool {
    let t = name.to_lowercase();
    ["patch", "dlc", "add-on", "addon", "for steam"]
        .iter()
        .any(|w| t.contains(w))
}

/// One of its files (a part of the game, or of the patch).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct File {
    pub name: String,
    pub url: String,
}

/// Its text, without tags and with its entities (the common ones) read.
fn text_of(html: &str) -> String {
    let no_tags = regex::Regex::new(r"<[^>]*>")
        .unwrap()
        .replace_all(html, " ");
    no_tags
        .replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&nbsp;", " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// A product link's text, when it's the product's name (not "Write a
/// review", "View", a rating, or a picture with no text).
fn product_name(inner: &str) -> Option<String> {
    let name = text_of(inner)
        .replace("&#8211;", "–")
        .replace("&#8217;", "’")
        .replace("&#8216;", "‘");
    let generic = regex::Regex::new(
        r"(?i)^((write|leave|add|read|see)( a| the| all)? reviews?|reviews?( \(\d+\))?|rated .*|view( product)?|details|more( info)?|see more|buy again|order again|downloads?|play|product)$",
    )
    .unwrap();
    (!name.is_empty() && !generic.is_match(&name)).then_some(name)
}

/// A name made from a product's slug ("lamp-street-demo": "Lamp Street
/// Demo"), when its page names it nowhere.
fn name_of_slug(slug: &str) -> String {
    (slug.split(['-', '_']))
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut c = w.chars();
            c.next()
                .map(|f| f.to_uppercase().chain(c).collect::<String>())
                .unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// A page read with your session (the store's address's cookies); signed
/// out (sent to its sign-in page): said so. Its connection cut off or
/// refused (as some stores' defences do to all but a browser, and some
/// networks to an app): read in a browser instead, with your session.
async fn page_with(http: &reqwest::Client, s: &Session, url: &str, shop: Shop) -> Result<String> {
    let mut req = as_browser(http.get(local(url)), s).timeout(Duration::from_secs(60));
    if let Some(c) = cookie_for(s, shop, url) {
        req = req.header(reqwest::header::COOKIE, c);
    }
    let resp = match req.send().await {
        Ok(resp) => resp,
        Err(e) if crate::web_sign_in::may_browse() => {
            tracing::warn!("{}: {e:#}; reading it in a browser", shop.name());
            let got = in_browser(s, shop, url, "page").await.map_err(|b| {
                anyhow::anyhow!(
                    "couldn't reach {}: {e:#} (nor in a browser: {b:#})",
                    shop.name()
                )
            })?;
            return page_read(shop, &got.url, got.html);
        }
        Err(e) => return Err(e).with_context(|| format!("couldn't reach {}", shop.name())),
    };
    if bot_check(&resp) {
        bail!("{}", bot_check_said(shop));
    }
    let at = resp.url().to_string();
    if !resp.status().is_success() && !signed_out_at(&at) {
        bail!(
            "{} didn't provide its page ({})",
            shop.name(),
            resp.status()
        );
    }
    page_read(shop, &at, resp.text().await?)
}

/// Whether an address is a store's sign-in page (where it sends you
/// signed out).
fn signed_out_at(url: &str) -> bool {
    url.contains("login") || url.contains("verify")
}

/// A page read (where it ended up, its HTML): a sign-in page instead,
/// said so.
fn page_read(shop: Shop, at: &str, html: String) -> Result<String> {
    // (WooCommerce shows its sign-in form at the page's own address.)
    if signed_out_at(at) || (shop.woocommerce().is_some() && woocommerce_signed_out(&html)) {
        bail!(
            "{} signed you out; sign in again (Settings › Lists)",
            shop.name()
        );
    }
    Ok(html)
}

// ── MangaGamer ──────────────────────────────────────────────────────────

/// MangaGamer's Game Library (mypage_index.php, page by page): your games,
/// each with its download buttons (its archive's parts).
pub async fn mangagamer_owned(http: &reqwest::Client, s: &Session) -> Result<Vec<Item>> {
    let mut out: Vec<Item> = Vec::new();
    for page in 1..=25 {
        let url = format!("https://www.mangagamer.com/mypage_index.php?page={page}");
        let html = page_with(http, s, &url, Shop::MangaGamer).await?;
        let found = mangagamer_page(&html);
        let new: Vec<Item> = found
            .into_iter()
            .filter(|i| !out.iter().any(|o| o.code == i.code))
            .collect();
        if new.is_empty() {
            break;
        }
        out.extend(new);
    }
    Ok(out)
}

/// A Game Library page's games and their download buttons.
pub fn mangagamer_page(html: &str) -> Vec<Item> {
    let link = regex::Regex::new(
        r#"(?is)<a[^>]*href="[^"]*detail\.php\?[^"]*product_code=(\d+)[^"]*"[^>]*>(.*?)</a>"#,
    )
    .unwrap();
    let button =
        regex::Regex::new(r#"(?is)<input[^>]*onclick="([^"]*S3_download[^"]*)"[^>]*>"#).unwrap();
    let value = regex::Regex::new(r#"(?is)value="([^"]*)""#).unwrap();
    let code_in = regex::Regex::new(r"product_code=(\d+)").unwrap();
    let href_in = regex::Regex::new(r"location\.href\s*=\s*'([^']+)'").unwrap();
    let mut items: Vec<Item> = Vec::new();
    for c in link.captures_iter(html) {
        let code = c[1].to_owned();
        let title = text_of(&c[2]);
        let title = title.trim_end_matches("(download)").trim().to_owned();
        if title.is_empty() || items.iter().any(|i| i.code == code) {
            continue;
        }
        items.push(Item {
            page: format!("https://www.mangagamer.com/r18/detail.php?product_code={code}"),
            code,
            title,
            files: Vec::new(),
        });
    }
    for b in button.captures_iter(html) {
        let onclick = b[1].replace("&amp;", "&");
        let (Some(code), Some(href)) = (code_in.captures(&onclick), href_in.captures(&onclick))
        else {
            continue;
        };
        let whole = b.get(0).map_or("", |m| m.as_str());
        let name = value
            .captures(whole)
            .map(|v| text_of(&v[1]))
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| "Download".into());
        let href = href[1].to_owned();
        let url = if href.starts_with("http") {
            href
        } else {
            format!(
                "https://www.mangagamer.com/{}",
                href.trim_start_matches('/')
            )
        };
        if let Some(i) = items.iter_mut().find(|i| i.code == code[1]) {
            i.files.push(File { name, url });
        }
    }
    items
}

// ── Denpasoft ───────────────────────────────────────────────────────────

/// Your games at Denpasoft: its account's Downloads page, and if that
/// has none, the other pages of your account its menu has that might
/// (a library, your games, your orders and each order's page, where
/// WooCommerce lists an order's downloads too), up to four.
///
/// Read in a browser (a web view: see web_sign_in::browse): Denpasoft's
/// bot check (Cloudflare's) turns away anything else, even with the
/// browser's pass and User-Agent. Nothing found: what each page read
/// looked like is said (its address, title and links counted: never its
/// content), to find where Denpasoft keeps your games.
pub async fn woocommerce_owned(s: &Session, shop: Shop) -> Result<Vec<Item>> {
    let base = shop.woocommerce().context("not a WooCommerce store")?;
    let start = format!("{base}/my-account/downloads/");
    let first = in_browser(s, shop, &start, "page").await?;
    if woocommerce_signed_out(&first.html) || first.url.contains("customer-logout") {
        bail!(
            "{} signed you out; sign in again (Settings › Lists)",
            shop.name()
        );
    }
    let mut items = woocommerce_downloads(&first.html, base);
    if !items.is_empty() {
        return Ok(items);
    }
    let mut read = vec![page_outline(&first.url, &first.html, true)];
    let mut seen = vec![start.clone(), first.url.clone()];
    let mut next: std::collections::VecDeque<String> = account_pages(&first.html, base).into();
    // (Whether your orders' page says you've made none.)
    let mut no_orders = false;
    let mut left = 4;
    while left > 0 {
        let Some(url) = next.pop_front() else {
            break;
        };
        if seen.contains(&url) {
            continue;
        }
        seen.push(url.clone());
        left -= 1;
        let got = match in_browser(s, shop, &url, "page").await {
            Ok(got) => got,
            Err(e) => {
                read.push(format!("{} ({e:#})", path_of(&url)));
                continue;
            }
        };
        if path_of(&got.url).contains("/my-account/orders") && says_none(&got.html) {
            no_orders = true;
        }
        for found in woocommerce_downloads(&got.html, base) {
            match items.iter_mut().find(|i| i.code == found.code) {
                Some(i) => {
                    for f in found.files {
                        if !i.files.iter().any(|x| x.url == f.url) {
                            i.files.push(f);
                        }
                    }
                }
                None => items.push(found),
            }
        }
        read.push(page_outline(&got.url, &got.html, false));
        // (An orders page: its orders' own pages, the newest first.)
        next.extend(order_pages(&got.html, base).into_iter().take(3));
    }
    // (None to find: the store says you've no downloads and no orders.)
    if items.is_empty() && says_none(&first.html) && no_orders {
        tracing::info!("{}: no games: it says you've no orders", shop.name());
        return Ok(Vec::new());
    }
    if items.is_empty() {
        tracing::warn!(
            "{}: no games in what was read: {}",
            shop.name(),
            read.join(" | ")
        );
        bail!(
            "found no games in your {} account. Read: {}",
            shop.name(),
            read.join(" | ")
        );
    }
    Ok(items)
}

/// An address's path (no host, query or fragment).
fn path_of(url: &str) -> String {
    url::Url::parse(url).map_or_else(|_| url.to_owned(), |u| u.path().to_owned())
}

/// Every link's address on a page (made whole, its entities read).
fn links_of(html: &str, base: &str) -> Vec<(String, String)> {
    let a = regex::Regex::new(r#"(?is)<a\b([^>]*)>(.*?)</a>"#).unwrap();
    let href = regex::Regex::new(r#"(?is)\bhref\s*=\s*["']([^"']+)["']"#).unwrap();
    let base = url::Url::parse(base).ok();
    a.captures_iter(html)
        .filter_map(|c| {
            let raw = href.captures(&c[1])?[1]
                .replace("&amp;", "&")
                .replace("&#038;", "&");
            let whole = match &base {
                Some(b) => b.join(&raw).ok()?.to_string(),
                None => raw,
            };
            Some((whole, c[2].to_owned()))
        })
        .collect()
}

/// The pages of your account its menu has that might list your games:
/// a library, your games, downloads, orders, purchases.
pub fn account_pages(html: &str, base: &str) -> Vec<String> {
    let wanted = regex::Regex::new(r"(?i)librar|game|download|order|purchase").unwrap();
    let mut out: Vec<String> = Vec::new();
    for (url, _) in links_of(html, &format!("{base}/")) {
        let Ok(u) = url::Url::parse(&url) else {
            continue;
        };
        let on_site = (u.host_str()).is_some_and(|h| same_site(h, base));
        let path = u.path().trim_end_matches('/');
        let last = path.rsplit('/').next().unwrap_or_default();
        if !on_site
            || !path.contains("/my-account/")
            || path.contains("view-order")
            || !wanted.is_match(last)
        {
            continue;
        }
        let page = format!("https://{}{}/", u.host_str().unwrap_or_default(), path);
        if !out.contains(&page) {
            out.push(page);
        }
    }
    out
}

/// An orders page's orders (their own pages).
pub fn order_pages(html: &str, base: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for (url, _) in links_of(html, &format!("{base}/")) {
        if url.contains("/my-account/view-order/") {
            let page = url.split(['?', '#']).next().unwrap_or(&url).to_owned();
            if !out.contains(&page) {
                out.push(page);
            }
        }
    }
    out
}

/// What a page read looked like, said without its content: its path and
/// title, how many tables, links to products and download links it has,
/// the hosts other download-looking links go to, whether it says there's
/// nothing; and (the first page's) the account menu's pages.
/// Whether a WooCommerce account's page says it has none of what it
/// lists (downloads, orders).
fn says_none(html: &str) -> bool {
    let lower = html.to_lowercase();
    lower.contains("no downloads available") || lower.contains("no order has been made")
}

pub fn page_outline(url: &str, html: &str, menu: bool) -> String {
    let title = regex::Regex::new(r"(?is)<title[^>]*>(.*?)</title>")
        .unwrap()
        .captures(html)
        .map(|c| text_of(&c[1]))
        .unwrap_or_default();
    let links = links_of(html, url);
    let downloads = (links.iter())
        .filter(|(u, _)| u.contains("download_file="))
        .count();
    let products = (links.iter())
        .filter(|(u, _)| u.contains("/product/"))
        .count();
    let mut hosts: Vec<String> = Vec::new();
    for (u, _) in &links {
        let l = u.to_lowercase();
        let path = l.split(['?', '#']).next().unwrap_or(&l);
        let looks = path.contains("download")
            || [".zip", ".7z", ".rar", ".exe"]
                .iter()
                .any(|e| path.ends_with(e));
        if looks
            && !l.contains("download_file=")
            && !l.contains("/my-account/")
            && let Some(h) = url::Url::parse(u)
                .ok()
                .and_then(|u| u.host_str().map(str::to_owned))
            && !hosts.contains(&h)
        {
            hosts.push(h);
        }
    }
    let tables = html.matches("<table").count();
    let mut said = format!(
        "{} \"{}\": {tables} tables, {products} product links, {downloads} download links",
        path_of(url),
        title
    );
    if !hosts.is_empty() {
        said.push_str(&format!(", other download links to {}", hosts.join(", ")));
    }
    if says_none(html) {
        said.push_str(", says there are none");
    }
    if html
        .to_lowercase()
        .contains("woocommerce-myaccount-navigation")
    {
        said.push_str(", the account's menu");
    } else {
        said.push_str(", no account menu");
    }
    if menu {
        let mut pages: Vec<String> = Vec::new();
        for (u, _) in &links {
            if let Some((_, rest)) = u.split_once("/my-account/") {
                let page = rest.split(['/', '?', '#']).next().unwrap_or_default();
                let page = if page.is_empty() {
                    "(the account)"
                } else {
                    page
                };
                if !pages.iter().any(|p| p == page) {
                    pages.push(page.to_owned());
                }
            }
        }
        if !pages.is_empty() {
            said.push_str(&format!("; account pages: {}", pages.join(", ")));
        }
    }
    said
}

/// A store's page read in a browser with your session there ("page": its
/// HTML; "download": where a download link really goes).
async fn in_browser(
    s: &Session,
    shop: Shop,
    url: &str,
    mode: &str,
) -> Result<crate::web_sign_in::Browsed> {
    let got = crate::web_sign_in::browse(crate::web_sign_in::Browse {
        url: url.to_owned(),
        mode: mode.to_owned(),
        cookies: (s.cookies.iter())
            .filter(|(_, c)| !c.is_empty())
            .map(|(u, c)| (u.clone(), c.clone()))
            .collect(),
        cookie_urls: shop.page().cookie_urls,
        timeout_secs: 45,
        quiet: false,
        save_to: String::new(),
        script: String::new(),
        to_hosts: Vec::new(),
        site_hosts: Vec::new(),
    })
    .await
    .with_context(|| format!("couldn't read {}'s page", shop.name()))?;
    match got.error.as_str() {
        "" => Ok(got),
        "check" => bail!("{}", bot_check_said(shop)),
        e => bail!("{} didn't provide its page: {e}", shop.name()),
    }
}

/// Whether a WooCommerce account page is its sign-in form (not your
/// account's).
pub fn woocommerce_signed_out(html: &str) -> bool {
    html.contains("woocommerce-form-login") && !html.contains("woocommerce-MyAccount-navigation")
}

/// A page's games and their files, as WooCommerce lists downloads
/// (its Downloads page, an order's page) or as any page links them.
///
/// Each download link (WooCommerce's, "?download_file=<the product's
/// number>", or a link to an archive or installer) goes with the product
/// linked in the same part of the page: the nearest element around it
/// that has a product link, whichever comes first in it, the link or the
/// file (a row, a card, a list item). An element that also holds another
/// product's download is past its own: there, a WooCommerce file with no
/// product of its own is said by its product's number, never put under
/// the next game's (a plain archive link, the product linked last before
/// it). Files of different products never go together; a part with
/// several products' links and no other product's file (a list under
/// headings) takes the one linked last before the file.
pub fn woocommerce_downloads(html: &str, site: &str) -> Vec<Item> {
    use std::collections::HashMap;
    let product_id = regex::Regex::new(r"[?&]download_file=(\d+)").unwrap();
    let slug_of = regex::Regex::new(r"/product/([^/?#]+)").unwrap();
    let base = url::Url::parse(&format!("{site}/")).unwrap();
    let doc = dom_query::Document::from(html);
    let anchors = doc.select("a[href]");

    // Each link: what it is, and the elements around it.
    enum What {
        Product { slug: String, name: Option<String> },
        File { id: Option<String>, name: String },
        Other,
    }
    struct Link {
        url: String,
        what: What,
        around: Vec<dom_query::NodeId>,
    }
    let mut links: Vec<Link> = Vec::new();
    for a in anchors.nodes() {
        let Some(href) = a.attr("href") else {
            continue;
        };
        let Ok(u) = base.join(href.trim()) else {
            continue;
        };
        let url = u.to_string();
        let path = u.path().to_lowercase();
        let text = text_of(&a.text());
        let id = product_id.captures(&url).map(|c| c[1].to_owned());
        let archive = [".zip", ".7z", ".rar", ".exe"]
            .iter()
            .any(|e| path.ends_with(e));
        let what = if id.is_some() || archive {
            What::File {
                id,
                name: if text.is_empty() {
                    "Download".into()
                } else {
                    text
                },
            }
        } else if let Some(slug) = slug_of.captures(&path) {
            What::Product {
                slug: slug[1].to_owned(),
                name: u
                    .fragment()
                    .is_none()
                    .then(|| product_name(&a.inner_html()))
                    .flatten(),
            }
        } else {
            What::Other
        };
        let around = a.ancestors_it(None).map(|n| n.id).collect();
        links.push(Link { url, what, around });
    }
    // (Each product's name: the first of its links that says one.)
    let mut names: HashMap<String, String> = HashMap::new();
    for l in &links {
        if let What::Product {
            slug,
            name: Some(name),
        } = &l.what
        {
            names.entry(slug.clone()).or_insert_with(|| name.clone());
        }
    }
    let inside = |l: &Link, el: &dom_query::NodeId| l.around.contains(el);

    // Each file's product: by what's around it.
    let mut items: Vec<Item> = Vec::new();
    // (Which item each product number went to, and each slug's number.)
    let mut by_id: HashMap<String, usize> = HashMap::new();
    let mut slug_ids: HashMap<String, String> = HashMap::new();
    for (k, l) in links.iter().enumerate() {
        let What::File { id, name } = &l.what else {
            continue;
        };
        let mut slug: Option<String> = None;
        for el in &l.around {
            let here: Vec<(usize, &Link)> = (links.iter().enumerate())
                .filter(|(_, x)| inside(x, el))
                .collect();
            let others = here.iter().any(|(_, x)| {
                matches!(&x.what, What::File { id: Some(other), .. } if Some(other) != id.as_ref())
            });
            let products: Vec<(usize, &str)> = (here.iter())
                .filter_map(|(j, x)| match &x.what {
                    What::Product { slug, .. } => Some((*j, slug.as_str())),
                    _ => None,
                })
                .collect();
            let mut distinct: Vec<&str> = products.iter().map(|(_, s)| *s).collect();
            distinct.sort_unstable();
            distinct.dedup();
            if distinct.len() == 1 && !others {
                slug = Some(distinct[0].to_owned());
                break;
            }
            if distinct.len() > 1 && !others {
                // (Several products' links here, none another's file: the
                // one linked last before it, else first after it.)
                slug = (products.iter().rev())
                    .find(|(j, _)| *j < k)
                    .or_else(|| products.iter().find(|(j, _)| *j > k))
                    .map(|(_, s)| (*s).to_owned());
                break;
            }
            if others {
                break;
            }
        }
        // (A plain link to an archive, no product's number, in a part of
        // the page with others': the product linked last before it, as a
        // list under headings has it. WooCommerce's own links, numbered,
        // aren't guessed at: by their number.)
        if slug.is_none() && id.is_none() {
            slug = (links[..k].iter().rev()).find_map(|x| match &x.what {
                What::Product { slug, .. } => Some(slug.clone()),
                _ => None,
            });
        }
        // (A product number already given to another slug's files: this
        // file's own product, said by its number.)
        if let (Some(s), Some(id)) = (&slug, id) {
            match slug_ids.get(s) {
                Some(theirs) if theirs != id => slug = None,
                _ => {
                    slug_ids.insert(s.clone(), id.clone());
                }
            }
        }
        let code = match (&slug, id) {
            (Some(s), _) => s.clone(),
            (None, Some(id)) => format!("product-{id}"),
            (None, None) => (l.url.split(['?', '#']).next().unwrap_or_default())
                .rsplit('/')
                .next()
                .unwrap_or("file")
                .to_owned(),
        };
        let at = match id.as_ref().and_then(|id| by_id.get(id)) {
            Some(i) => *i,
            None => match items.iter().position(|i| i.code == code) {
                Some(i) => i,
                None => {
                    let title = match &slug {
                        Some(s) => names.get(s).cloned().unwrap_or_else(|| name_of_slug(s)),
                        None => name.clone(),
                    };
                    let page = match &slug {
                        Some(s) => format!("{site}/product/{s}/"),
                        None => format!("{site}/my-account/downloads/"),
                    };
                    items.push(Item {
                        code,
                        title,
                        page,
                        files: Vec::new(),
                    });
                    items.len() - 1
                }
            },
        };
        if let Some(id) = id {
            by_id.insert(id.clone(), at);
        }
        if !items[at].files.iter().any(|f| f.url == l.url) {
            items[at].files.push(File {
                name: name.clone(),
                url: l.url.clone(),
            });
        }
    }
    items
}

// ── Nutaku ──────────────────────────────────────────────────────────────

/// Your games at Nutaku: its game library (/members/mygames/), each game
/// by its page's slug (as VNDB links Nutaku's), its name from its link's
/// text or picture. Nothing there: what the page looked like, said.
pub async fn nutaku_owned(http: &reqwest::Client, s: &Session) -> Result<Vec<Item>> {
    let url = "https://www.nutaku.net/members/mygames/";
    let html = page_with(http, s, url, Shop::Nutaku).await?;
    let items = nutaku_library(&html);
    if items.is_empty() {
        let read = page_outline(url, &html, false);
        tracing::warn!("Nutaku: no games in its library page: {read}");
        bail!("found no games in your Nutaku library. Read: {read}");
    }
    Ok(items)
}

/// A Nutaku library page's games: its links to games' pages
/// (/games/<slug>/), not to its lists of games (genres, tags), each once.
pub fn nutaku_library(html: &str) -> Vec<Item> {
    let game = regex::Regex::new(r"^/(?:[a-z]{2}/)?games/([a-z0-9][a-z0-9-]*)/?$").unwrap();
    let lists = ["genre", "tag", "platform", "directory"];
    let doc = dom_query::Document::from(html);
    let base = url::Url::parse("https://www.nutaku.net/").unwrap();
    // (Its own part of the page, past its menus: its main, else its body.)
    let main = doc.select("main");
    let area = if main.exists() {
        main
    } else {
        doc.select("body")
    };
    let mut items: Vec<Item> = Vec::new();
    for a in area.select("a[href]").iter() {
        let Some(href) = a.attr("href") else {
            continue;
        };
        let Ok(u) = base.join(href.trim()) else {
            continue;
        };
        if !u.host_str().is_some_and(|h| h.ends_with("nutaku.net")) {
            continue;
        }
        let Some(c) = game.captures(u.path()) else {
            continue;
        };
        let code = c[1].to_owned();
        if lists.contains(&code.as_str()) {
            continue;
        }
        let mut title = text_of(&a.text());
        if title.is_empty() {
            title = (a.select("img").attr("alt").or(a.attr("title")))
                .map(|t| text_of(&t))
                .unwrap_or_default();
        }
        match items.iter_mut().find(|i| i.code == code) {
            Some(i) if i.title.is_empty() => i.title = title,
            Some(_) => {}
            None => items.push(Item {
                page: format!("https://www.nutaku.net/games/{code}/"),
                code,
                title,
                files: Vec::new(),
            }),
        }
    }
    for i in &mut items {
        if i.title.is_empty() {
            i.title = name_of_slug(&i.code);
        }
    }
    items
}

/// A Nutaku game's files: its page's downloads (for the computer), as
/// any page's are read (see johren_page_files).
pub async fn nutaku_files(http: &reqwest::Client, s: &Session, item: &Item) -> Result<Vec<File>> {
    let html = page_with(http, s, &item.page, Shop::Nutaku).await?;
    let files: Vec<File> = johren_page_files(&html, "https://www.nutaku.net", &item.page)
        .into_iter()
        // (Its phone app's file, Nutaku's own store app: not the game's for
        // a computer.)
        .filter(|f| {
            let u = f.url.to_lowercase();
            !u.ends_with(".apk") && !u.contains("nutakuclient")
        })
        .collect();
    if files.is_empty() {
        tracing::info!(
            "Nutaku: no download on {}'s page: {}",
            item.code,
            page_outline(&item.page, &html, false)
        );
        bail!(
            "its Nutaku page has no computer download (it may only be playable in a browser or in \
             Nutaku's app)"
        );
    }
    Ok(files)
}

// ── Johren ──────────────────────────────────────────────────────────────

fn johren_base(shop: Shop) -> &'static str {
    if shop == Shop::Johren18 {
        "https://www.johren.games"
    } else {
        "https://www.johren.net"
    }
}

/// Your games at Johren (your profile's).
pub async fn johren_owned(http: &reqwest::Client, s: &Session, shop: Shop) -> Result<Vec<Item>> {
    let base = johren_base(shop);
    let html = page_with(http, s, &format!("{base}/profile/"), shop).await?;
    Ok(johren_profile(&html, base))
}

/// A profile page's games (their pages' links, their names).
pub fn johren_profile(html: &str, base: &str) -> Vec<Item> {
    let link = regex::Regex::new(
        r#"(?is)<a[^>]*href="(?:https://www\.johren\.(?:net|games))?/games/download/([a-z0-9][a-z0-9\-]*)/?"[^>]*>(.*?)</a>"#,
    )
    .unwrap();
    let alt = regex::Regex::new(r#"(?is)(?:alt|title)="([^"]+)""#).unwrap();
    let mut items: Vec<Item> = Vec::new();
    for c in link.captures_iter(html) {
        let code = c[1].to_owned();
        let inner = &c[2];
        let mut title = text_of(inner);
        if title.is_empty() {
            title = alt
                .captures(c.get(0).map_or("", |m| m.as_str()))
                .map(|a| text_of(&a[1]))
                .unwrap_or_default();
        }
        if let Some(i) = items.iter_mut().find(|i| i.code == code) {
            if i.title.is_empty() {
                i.title = title;
            }
            continue;
        }
        items.push(Item {
            page: format!("{base}/games/download/{code}/"),
            code,
            title,
            files: Vec::new(),
        });
    }
    for i in &mut items {
        if i.title.is_empty() {
            i.title = i.code.replace('-', " ");
        }
    }
    items
}

/// A Johren game's files: its page's download links (an archive's, or
/// one sending on to it).
pub async fn johren_files(
    http: &reqwest::Client,
    s: &Session,
    shop: Shop,
    item: &Item,
) -> Result<Vec<File>> {
    let html = page_with(http, s, &item.page, shop).await?;
    let files = johren_page_files(&html, johren_base(shop), &item.page);
    if files.is_empty() {
        tracing::info!(
            "Johren: no download on {}'s page ({} links)",
            item.code,
            html.matches("href=").count()
        );
        bail!("its page has no download Ichioshi supports (it may need Johren's launcher)");
    }
    Ok(files)
}

/// A game page's download links: an archive's or installer's, or one with
/// "download" in it (not the page itself, nor a store page).
pub fn johren_page_files(html: &str, base: &str, page: &str) -> Vec<File> {
    let tag = regex::Regex::new(r#"(?is)<(a|button)\b([^>]*)>(.*?)</(?:a|button)>"#).unwrap();
    let attr =
        regex::Regex::new(r#"(?is)\b(?:href|data-href|data-url|data-download-url)="([^"]+)""#)
            .unwrap();
    let mut out: Vec<File> = Vec::new();
    for t in tag.captures_iter(html) {
        let Some(a) = attr.captures(&t[2]) else {
            continue;
        };
        let raw = a[1].replace("&amp;", "&");
        let url = if raw.starts_with("http") {
            raw
        } else if raw.starts_with('/') {
            format!("{base}{raw}")
        } else {
            continue;
        };
        let path = url.split('?').next().unwrap_or(&url).to_lowercase();
        let archive = [".zip", ".7z", ".rar", ".exe"]
            .iter()
            .any(|e| path.ends_with(e));
        let sends_on = path.contains("download")
            && !path.contains("/games/download/")
            && url.trim_end_matches('/') != page.trim_end_matches('/');
        if !(archive || sends_on) || out.iter().any(|f| f.url == url) {
            continue;
        }
        let mut name = text_of(&t[3]);
        if name.is_empty() {
            name = path
                .rsplit('/')
                .find(|s| !s.is_empty())
                .unwrap_or("Download")
                .to_owned();
        }
        out.push(File { name, url });
    }
    out
}

// ── DLsite ──────────────────────────────────────────────────────────────

const PLAY: &str = "https://play.dlsite.com/api/v3/";

/// DLsite's work kinds that are games (its work_type codes; DNV: a
/// digital novel).
const GAMES: &[&str] = &[
    "ACN", "ADV", "PZL", "QIZ", "RPG", "SLN", "STG", "TBL", "TYP", "ETC", "GAM", "DNV",
];

async fn play_get(http: &reqwest::Client, s: &Session, path: &str) -> Result<reqwest::Response> {
    let url = format!("{PLAY}{path}");
    let mut req = as_browser(http.get(local(&url)), s).timeout(Duration::from_secs(60));
    if let Some(c) = cookie_for(s, Shop::Dlsite, &url) {
        req = req.header(reqwest::header::COOKIE, c);
    }
    let resp = req.send().await.context("couldn't reach DLsite")?;
    if resp.status() == reqwest::StatusCode::UNAUTHORIZED {
        bail!("DLsite signed you out; sign in again (Settings › Lists)");
    }
    Ok(resp)
}

/// Your games at DLsite (its Play library's works that are games).
pub async fn dlsite_owned(http: &reqwest::Client, s: &Session) -> Result<Vec<Item>> {
    let sales: Value = play_get(http, s, "content/sales?last=0")
        .await?
        .error_for_status()?
        .json()
        .await?;
    let worknos: Vec<String> = (sales.as_array().into_iter().flatten())
        .filter_map(|w| w["workno"].as_str().map(str::to_owned))
        .collect();
    let mut out = Vec::new();
    for chunk in worknos.chunks(50) {
        let url = format!("{PLAY}content/works");
        let mut req = as_browser(http.post(local(&url)), s)
            .json(&json!(chunk))
            .timeout(Duration::from_secs(60));
        if let Some(c) = cookie_for(s, Shop::Dlsite, &url) {
            req = req.header(reqwest::header::COOKIE, c);
        }
        let v: Value = req
            .send()
            .await
            .context("couldn't reach DLsite")?
            .error_for_status()?
            .json()
            .await?;
        out.extend(dlsite_works(&v));
    }
    Ok(out)
}

/// Play's works that are games.
pub fn dlsite_works(v: &Value) -> Vec<Item> {
    (v["works"].as_array().into_iter().flatten())
        .filter(|w| GAMES.contains(&w["work_type"].as_str().unwrap_or("")))
        .filter_map(|w| {
            let code = w["workno"].as_str()?.to_owned();
            let name = &w["name"];
            let title = (name["en_US"].as_str())
                .or(name["ja_JP"].as_str())
                .or(name.as_str())
                .unwrap_or(&code)
                .to_owned();
            Some(Item {
                page: format!("https://www.dlsite.com/home/work/=/product_id/{code}.html"),
                code,
                title,
                files: Vec::new(),
            })
        })
        .collect()
}

/// Where an address sends on to (its Location), with your session there.
async fn sends_to(
    s: &Session,
    url: &str,
    got: &mut Vec<(String, String)>,
) -> Result<(reqwest::StatusCode, Option<String>)> {
    let http = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()?;
    let mut req = as_browser(http.get(local(url)), s).timeout(Duration::from_secs(60));
    if let Some(c) = with_got(cookie_for(s, Shop::Dlsite, url), got) {
        req = req.header(reqwest::header::COOKIE, c);
    }
    let resp = req.send().await.context("couldn't reach DLsite")?;
    // (Cookies it sets on the way kept, as a browser would: its file
    // server, CloudFront, lets the file through with those it sets.)
    for c in resp.headers().get_all(reqwest::header::SET_COOKIE) {
        let Some((name, value)) = (c.to_str().ok())
            .and_then(|c| c.split(';').next())
            .and_then(|c| c.trim().split_once('='))
        else {
            continue;
        };
        got.retain(|(n, _)| n != name);
        got.push((name.to_owned(), value.to_owned()));
    }
    let location = (resp.headers().get(reqwest::header::LOCATION))
        .and_then(|l| l.to_str().ok())
        .and_then(|l| url::Url::parse(url).ok()?.join(l).ok())
        .map(String::from);
    Ok((resp.status(), location))
}

/// A Cookie header with those set on the way added (theirs in place of
/// the session's of the same name).
fn with_got(c: Option<String>, got: &[(String, String)]) -> Option<String> {
    let mut all: Vec<String> = c
        .into_iter()
        .flat_map(|c| {
            c.split(';')
                .map(|p| p.trim().to_owned())
                .collect::<Vec<_>>()
        })
        .filter(|p| {
            let name = p.split('=').next().unwrap_or_default();
            !p.is_empty() && !got.iter().any(|(n, _)| n == name)
        })
        .collect();
    all.extend(got.iter().map(|(n, v)| format!("{n}={v}")));
    (!all.is_empty()).then(|| all.join("; "))
}

/// A DLsite work's files: one, or its parts (its split page's), and its
/// serial number when it has one (said).
pub async fn dlsite_files(
    http: &reqwest::Client,
    s: &Session,
    item: &Item,
) -> Result<(Vec<File>, Option<String>)> {
    let (status, to) = sends_to(
        s,
        &format!("{PLAY}download?workno={}", item.code),
        &mut Vec::new(),
    )
    .await?;
    if status == reqwest::StatusCode::UNAUTHORIZED {
        bail!("DLsite signed you out; sign in again (Settings › Lists)");
    }
    let to = to.with_context(|| format!("DLsite didn't provide a download ({status})"))?;
    if to.contains("/split/") {
        let html = page_with(http, s, &to, Shop::Dlsite).await?;
        let files = dlsite_split(&html, &item.code);
        if files.is_empty() {
            bail!("DLsite's page didn't list the download's parts");
        }
        return Ok((files, None));
    }
    if to.contains("/serial/") {
        let html = page_with(http, s, &to, Shop::Dlsite).await?;
        let serial = dlsite_serial(&html);
        let file = format!(
            "https://www.dlsite.com/home/download/=/product_id/{}.html",
            item.code
        );
        return Ok((
            vec![File {
                name: item.code.clone(),
                url: file,
            }],
            serial,
        ));
    }
    Ok((
        vec![File {
            name: item.code.clone(),
            url: to,
        }],
        None,
    ))
}

/// A split page's parts (/home/download/=/number/N/product_id/ID.html),
/// in order.
pub fn dlsite_split(html: &str, code: &str) -> Vec<File> {
    let part = regex::Regex::new(r#"/home/download/=/number/(\d+)/product_id/([A-Z]{2}\d+)\.html"#)
        .unwrap();
    let mut parts: Vec<(u32, String)> = part
        .captures_iter(html)
        .filter(|c| &c[2] == code)
        .filter_map(|c| Some((c[1].parse().ok()?, c.get(0)?.as_str().to_owned())))
        .collect();
    parts.sort();
    parts.dedup();
    parts
        .into_iter()
        .map(|(n, path)| File {
            name: format!("Part {n}"),
            url: format!("https://www.dlsite.com{path}"),
        })
        .collect()
}

/// A serial page's serial number (the table after シリアル番号).
pub fn dlsite_serial(html: &str) -> Option<String> {
    let after = html.split("シリアル番号").nth(1)?;
    let td = regex::Regex::new(r"(?is)<td[^>]*>(.*?)</td>").unwrap();
    td.captures(after)
        .map(|c| text_of(&c[1]))
        .filter(|s| !s.is_empty())
}

/// A file's download: sent on by hand (each address with its own
/// session's cookies: a client would drop them going to another host),
/// the last address asked.
pub async fn download_request(
    http: &reqwest::Client,
    s: &Session,
    shop: Shop,
    url: &str,
) -> Result<reqwest::RequestBuilder> {
    let mut at = url.to_owned();
    let mut got = Vec::new();
    if shop == Shop::Dlsite {
        // (Through DLsite's own pages; not the file's host, whose answer is
        // the file.)
        for _ in 0..8 {
            let host = url::Url::parse(&at)
                .ok()
                .and_then(|u| u.host_str().map(str::to_owned));
            if !matches!(host.as_deref(), Some("www.dlsite.com" | "play.dlsite.com")) {
                break;
            }
            match sends_to(s, &at, &mut got).await? {
                (status, Some(next)) if status.is_redirection() => at = next,
                _ => break,
            }
        }
    }
    let mut voice = s.clone();
    if shop.woocommerce().is_some() {
        // (Its link followed in a browser, past its check, to where the
        // file really is: fetched from there.)
        let b = in_browser(s, shop, url, "download").await?;
        if b.download.is_empty() {
            bail!("{}'s link led to no file", shop.name());
        }
        at = b.download;
        if !b.user_agent.is_empty() {
            voice.user_agent = Some(b.user_agent);
        }
    }
    let mut req = as_browser(http.get(local(&at)), &voice);
    if let Some(c) = with_got(cookie_for(s, shop, &at), &got) {
        req = req.header(reqwest::header::COOKIE, c);
    }
    Ok(req)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// MangaGamer's Game Library, as luducat's rules read it: a row's game
    /// (its detail link, "(download)" after its name) and its download
    /// buttons (S3_download, then where it goes).
    #[test]
    fn mangagamer_library_page() {
        let html = r##"<table width="660" bordercolor="#ccc">
          <tr><td><a href="r18/detail.php?goods_type=1&product_code=1207">Lamp Street (download)</a></td>
              <td><input type="button" value="Download Part 1" onclick="S3_download('x');location.href='download_s3.php?product_code=1207&amp;series=1'"></td>
              <td><input type="button" value="Download Part 2" onclick="S3_download('x');location.href='download_s3.php?product_code=1207&amp;series=2'"></td></tr>
          <tr><td><a href="detail.php?product_code=1300">Lamp Street 18+ Patch (download)</a></td>
              <td><input type="button" value="Download" onclick="S3_download('y');location.href='download_s3.php?product_code=1300&amp;series=1'"></td></tr>
        </table>"##;
        let items = mangagamer_page(html);
        assert_eq!(items.len(), 2);
        assert_eq!(
            (items[0].code.as_str(), items[0].title.as_str()),
            ("1207", "Lamp Street")
        );
        assert_eq!(items[0].files.len(), 2);
        assert_eq!(
            items[0].files[1],
            File {
                name: "Download Part 2".into(),
                url: "https://www.mangagamer.com/download_s3.php?product_code=1207&series=2".into()
            }
        );
        assert!(items[1].is_patch() && !items[0].is_patch());
        assert!(is_patch_name("Lamp Street vol.1 R18 DLC for Steam"));
    }

    /// WooCommerce's Downloads table (its order-downloads template): a row
    /// a file, its product's link and the file's; a product's files kept
    /// together, under its slug.
    #[test]
    fn denpasoft_downloads_page() {
        let html = r#"<nav class="woocommerce-MyAccount-navigation"></nav>
        <table class="woocommerce-table woocommerce-table--order-downloads shop_table">
          <thead><tr><th class="download-product">Product</th><th class="download-file">Download</th></tr></thead>
          <tr><td class="download-product" data-title="Product"><a href="https://denpasoft.com/product/lamp-street/">Lamp Street &#8211; Deluxe</a></td>
              <td class="download-remaining">&infin;</td>
              <td class="download-file" data-title="Download"><a href="https://denpasoft.com/?download_file=11&#038;order=wc_order_a&#038;email=me%40example.com&#038;key=k1" class="woocommerce-MyAccount-downloads-file button alt">Lamp Street Part 1</a></td></tr>
          <tr><td class="download-product" data-title="Product"><a href="https://denpasoft.com/product/lamp-street/">Lamp Street &#8211; Deluxe</a></td>
              <td class="download-file" data-title="Download"><a href="/?download_file=11&amp;order=wc_order_a&amp;key=k2" class="woocommerce-MyAccount-downloads-file button alt">Lamp Street Part 2</a></td></tr>
          <tr><td class="download-product"><a href="https://denpasoft.com/product/night-tide-patch/">Night Tide 18+ Patch</a></td>
              <td class="download-file"><a href="https://denpasoft.com/?download_file=12&amp;key=k3"></a></td></tr>
        </table>"#;
        assert!(!woocommerce_signed_out(html));
        assert!(woocommerce_signed_out(
            r#"<form class="woocommerce-form woocommerce-form-login login" method="post">"#
        ));
        let items = woocommerce_downloads(html, "https://denpasoft.com");
        assert_eq!(items.len(), 2);
        assert_eq!(
            (items[0].code.as_str(), items[0].title.as_str()),
            ("lamp-street", "Lamp Street – Deluxe")
        );
        assert_eq!(items[0].files.len(), 2);
        assert_eq!(
            items[0].files[0].url,
            "https://denpasoft.com/?download_file=11&order=wc_order_a&email=me%40example.com&key=k1"
        );
        assert_eq!(
            items[0].files[1],
            File {
                name: "Lamp Street Part 2".into(),
                url: "https://denpasoft.com/?download_file=11&order=wc_order_a&key=k2".into()
            }
        );
        assert_eq!(items[1].files[0].name, "Download");
        assert!(items[1].is_patch() && !items[0].is_patch());
        assert_eq!(Shop::of_key("denpasoft"), Some(Shop::Denpasoft));
        assert!(is_patch_name("Lamp Street Add-on Scenes") && !is_patch_name("Lamp Street Deluxe"));
    }
    /// The WooCommerce stores read alike: Kagura Games' Downloads page,
    /// its products' pages on its own site; each store's session sent only
    /// to its own site (www. or not), not to where its files are.
    #[test]
    fn woocommerce_stores_alike() {
        use crate::web_sign_in::{Browse, Browsed, set_browser};
        let _net = crate::mock_http::mocked();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let _one = crate::web_sign_in::TEST_BROWSER
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        set_browser(|b: Browse| {
            Box::pin(async move {
                assert_eq!(b.url, "https://www.kaguragames.com/my-account/downloads/");
                assert_eq!(b.cookie_urls, ["https://www.kaguragames.com/"]);
                Ok(Browsed {
                    url: b.url.clone(),
                    html: r#"<nav class="woocommerce-MyAccount-navigation"></nav><table><tr>
                      <td><a href="https://www.kaguragames.com/product/night-tide/">Night Tide</a></td>
                      <td><a href="https://www.kaguragames.com/?download_file=9&amp;key=k">NightTide.zip</a></td></tr></table>"#
                        .into(),
                    ..Default::default()
                })
            })
        });
        struct Unset;
        impl Drop for Unset {
            fn drop(&mut self) {
                crate::web_sign_in::clear_browser();
            }
        }
        let _unset = Unset;
        let me =
            Session::from_said(&json!({"https://www.kaguragames.com/": "wordpress_logged_in_k=1"}));
        let owned = rt
            .block_on(woocommerce_owned(&me, Shop::KaguraGames))
            .unwrap();
        assert_eq!(owned.len(), 1);
        assert_eq!(
            (owned[0].code.as_str(), owned[0].page.as_str()),
            (
                "night-tide",
                "https://www.kaguragames.com/product/night-tide/"
            )
        );
        assert!(same_site(
            "www.kaguragames.com",
            "https://www.kaguragames.com"
        ));
        assert!(same_site("kaguragames.com", "https://www.kaguragames.com"));
        assert!(same_site("dl.sekaiproject.com", "https://sekaiproject.com"));
        assert!(!same_site("files.example", "https://sekaiproject.com"));
        assert!(
            cookie_for(
                &me,
                Shop::KaguraGames,
                "https://www.kaguragames.com/?download_file=9"
            )
            .is_some()
        );
        assert_eq!(
            cookie_for(&me, Shop::KaguraGames, "https://files.example/night.zip"),
            None
        );
        assert_eq!(Shop::of_key("sekai"), Some(Shop::SekaiProject));
        assert!(Shop::SekaiProject.vndb_link().starts_with("title:"));
        assert!(!Shop::KaguraGames.adult() && Shop::Nutaku.adult());
    }

    /// Nutaku's game library: its games' links in its main part (not its
    /// menus' genres and tags), each once, named by its picture when its
    /// link has no words.
    #[test]
    fn nutaku_library_read() {
        let html = r#"<header><a href="/games/">Games</a><a href="/games/genre/tag/platform/os/">PC Games</a>
            <a href="/games/hot-pick/">Hot pick</a></header>
          <main><h1>My Games</h1>
            <div class="card"><a href="https://www.nutaku.net/games/lamp-street/"><img alt="Lamp Street" src="x.jpg"></a>
              <a href="/games/lamp-street/">Lamp Street</a></div>
            <div class="card"><a href="/en/games/night-tide/"><img src="y.jpg"></a></div>
            <a href="/games/genre/">All genres</a></main>"#;
        let items = nutaku_library(html);
        let got: Vec<(&str, &str)> = items
            .iter()
            .map(|i| (i.code.as_str(), i.title.as_str()))
            .collect();
        assert_eq!(
            got,
            [("lamp-street", "Lamp Street"), ("night-tide", "Night Tide")]
        );
        assert_eq!(items[0].page, "https://www.nutaku.net/games/lamp-street/");
    }

    /// A store's page whose connection is cut off or refused (as Nutaku's
    /// was, on a phone): read in the browser instead, with your session
    /// there.
    #[test]
    fn nutaku_read_in_a_browser_when_cut_off() {
        use crate::web_sign_in::{Browse, Browsed, set_browser};
        let _net = crate::mock_http::mocked();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let _one = crate::web_sign_in::TEST_BROWSER
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        // (Nothing listens there: refused.)
        *BASE.lock().unwrap() = Some("http://127.0.0.1:9".into());
        set_browser(|b: Browse| {
            Box::pin(async move {
                assert_eq!(b.url, "https://www.nutaku.net/members/mygames/");
                assert!(b.cookies.values().any(|c| c.contains("NUTAKUID=me")));
                Ok(Browsed {
                    url: b.url.clone(),
                    html: r#"<main><a href="/games/lamp-street/">Lamp Street</a></main>"#.into(),
                    ..Default::default()
                })
            })
        });
        struct Unset;
        impl Drop for Unset {
            fn drop(&mut self) {
                crate::web_sign_in::clear_browser();
                *BASE.lock().unwrap() = None;
            }
        }
        let _unset = Unset;
        let http = reqwest::Client::new();
        let me = Session::from_said(&json!({"https://www.nutaku.net/": "NUTAKUID=me"}));
        let owned = rt.block_on(nutaku_owned(&http, &me)).unwrap();
        let codes: Vec<&str> = owned.iter().map(|i| i.code.as_str()).collect();
        assert_eq!(codes, ["lamp-street"]);
        // (No browser either: said, both ways.)
        crate::web_sign_in::clear_browser();
        let said = rt.block_on(nutaku_owned(&http, &me)).unwrap_err();
        assert!(
            format!("{said:#}").starts_with("couldn't reach Nutaku"),
            "{said:#}"
        );
    }

    /// A Nutaku game's files: its page's download for a computer, not its
    /// phone app's (nor Nutaku's own store app); none: said so.
    #[test]
    fn nutaku_game_files() {
        use crate::mock_http::{Resp, mock};
        let _net = crate::mock_http::mocked();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let server = rt.block_on(mock(|req| {
            let cookie = req.headers.get("cookie").cloned().unwrap_or_default();
            assert!(cookie.contains("NUTAKUID=me"), "{cookie}");
            match req.target.split('?').next().unwrap() {
                "/www.nutaku.net/games/lamp-street/" => Resp::html(200, r#"<a class="btn" href="https://dl.nutaku.example/lamp/LampStreet_v1.2.zip">Download for Windows</a>
                    <a href="https://dl.nutaku.example/lamp/LampStreet.apk">Download Android App</a>
                    <a href="https://cdn-updater.nutaku.net/android/live/nutakuclientlatest.apk">Install Android Store</a>"#),
                "/www.nutaku.net/games/night-tide/" => Resp::html(200, r#"<a href="/games/night-tide/play/">Play now</a>"#),
                other => panic!("unexpected {other}"),
            }
        }));
        *BASE.lock().unwrap() = Some(server);
        let _reset = Reset;
        let http = reqwest::Client::new();
        let me = Session::from_said(&json!({"https://www.nutaku.net/": "NUTAKUID=me"}));
        let item = |code: &str| Item {
            code: code.into(),
            title: code.into(),
            page: format!("https://www.nutaku.net/games/{code}/"),
            files: Vec::new(),
        };
        let files = rt
            .block_on(nutaku_files(&http, &me, &item("lamp-street")))
            .unwrap();
        let urls: Vec<&str> = files.iter().map(|f| f.url.as_str()).collect();
        assert_eq!(urls, ["https://dl.nutaku.example/lamp/LampStreet_v1.2.zip"]);
        let none = rt
            .block_on(nutaku_files(&http, &me, &item("night-tide")))
            .unwrap_err()
            .to_string();
        assert!(none.contains("no computer download"), "{none}");
    }

    /// Each game's download ahead of its own name and "Write a review"
    /// (the next game's links after it): every file with its own game, a
    /// demo with the demo, the full game with the full game, never the
    /// one before's; and with nothing around each game to tell them apart,
    /// its files said by their product's number, not put under another's.
    #[test]
    fn denpasoft_downloads_ahead_of_their_names() {
        let cards = r#"<div class="downloads">
          <div class="entry">
            <a class="button" href="https://denpasoft.com/?download_file=31&amp;key=a">LampStreet_Demo.rar</a>
            <h4><a href="https://denpasoft.com/product/lamp-street-demo/">Lamp Street Demo</a></h4>
            <a href="https://denpasoft.com/product/lamp-street-demo/">Write a review</a>
          </div>
          <div class="entry">
            <a class="button" href="https://denpasoft.com/?download_file=32&amp;key=b">NightTide.rar</a>
            <h4><a href="https://denpasoft.com/product/night-tide/">Night Tide</a></h4>
            <a href="https://denpasoft.com/product/night-tide/">Write a review</a>
          </div></div>"#;
        let items = woocommerce_downloads(cards, "https://denpasoft.com");
        let got: Vec<(&str, &str, &str)> = (items.iter())
            .map(|i| (i.code.as_str(), i.title.as_str(), i.files[0].name.as_str()))
            .collect();
        assert_eq!(
            got,
            [
                (
                    "lamp-street-demo",
                    "Lamp Street Demo",
                    "LampStreet_Demo.rar"
                ),
                ("night-tide", "Night Tide", "NightTide.rar")
            ]
        );
        assert!(items[0].is_demo() && !items[1].is_demo());
        assert!(items.iter().all(|i| i.files.len() == 1));

        let flat = r#"<div>
            <a href="/?download_file=31&amp;key=a">LampStreet_Demo.rar</a>
            <a href="/product/lamp-street-demo/">Lamp Street Demo</a>
            <a href="/?download_file=32&amp;key=b">NightTide.rar</a>
            <a href="/product/night-tide/">Night Tide</a></div>"#;
        let items = woocommerce_downloads(flat, "https://denpasoft.com");
        let got: Vec<(&str, &str)> = (items.iter())
            .map(|i| (i.code.as_str(), i.files[0].name.as_str()))
            .collect();
        assert_eq!(
            got,
            [
                ("product-31", "LampStreet_Demo.rar"),
                ("product-32", "NightTide.rar")
            ]
        );
        assert!(items[0].is_demo() && !items[1].is_demo());
    }

    /// A demo told from the game by its name, its slug or its file's name
    /// ("Demon" and "Trial" in a title aren't), its "Demo" left out to find
    /// its visual novel; and a product named by its page's own link, not
    /// "Write a review" (nor its reviews), else by its slug.
    #[test]
    fn demos_and_product_names() {
        for demo in [
            "Lamp Street Demo",
            "Lamp Street (Free Demo)",
            "lamp-street-demo",
            "LampStreet_Demo_v1.rar",
            "Night Tide - Trial Version",
            "ランプ通り 体験版",
        ] {
            assert!(is_demo_name(demo), "{demo}");
        }
        for game in [
            "Lamp Street",
            "Demon Lamp",
            "The Lamp Trial",
            "Demolition Tide",
        ] {
            assert!(!is_demo_name(game), "{game}");
        }
        assert_eq!(without_demo("Lamp Street Demo"), "Lamp Street");
        assert_eq!(without_demo("Lamp Street (Free Demo)"), "Lamp Street");
        assert_eq!(without_demo("Night Tide - Trial Version"), "Night Tide");
        assert_eq!(without_demo("ランプ通り 体験版"), "ランプ通り");
        assert_eq!(without_demo("Demon Lamp"), "Demon Lamp");

        let page = r#"<table><tr>
          <td><a href="https://denpasoft.com/product/lamp-street-demo/"><img src="x.jpg"></a>
              <a href="https://denpasoft.com/product/lamp-street-demo/">Lamp Street Demo</a></td>
          <td><a href="https://denpasoft.com/product/lamp-street-demo/#reviews">Lamp Street Demo reviews</a>
              <a href="https://denpasoft.com/product/lamp-street-demo/">Write a review</a></td>
          <td><a href="/?download_file=3&amp;key=a">LampStreet_Demo.rar</a></td></tr>
          <tr><td><a href="https://denpasoft.com/product/night-tide/">Write a review</a></td>
          <td><a href="/?download_file=4&amp;key=b">Download</a></td></tr></table>"#;
        let items = woocommerce_downloads(page, "https://denpasoft.com");
        let named: Vec<(&str, &str)> = (items.iter())
            .map(|i| (i.code.as_str(), i.title.as_str()))
            .collect();
        assert_eq!(
            named,
            [
                ("lamp-street-demo", "Lamp Street Demo"),
                ("night-tide", "Night Tide")
            ]
        );
        assert!(items[0].is_demo() && !items[1].is_demo());
        assert_eq!(items[0].title_to_match(), "Lamp Street");
    }

    /// Downloads however a page lays them out: a list with a product's
    /// link above its files (archives, or WooCommerce's links); a product
    /// listed again after another; files with no product linked, under
    /// their product's number.
    #[test]
    fn denpasoft_downloads_laid_out_otherwise() {
        let list = r#"<header><a href="/product/featured-one/">Featured</a></header>
          <div class="library">
            <h3><a href="https://denpasoft.com/product/lamp-street/">Lamp Street</a></h3>
            <ul><li><a href="https://cdn.example/lamp/LampStreet_Part1.zip">Part 1</a></li>
                <li><a href="https://cdn.example/lamp/LampStreet_Part2.zip">Part 2</a></li></ul>
            <h3><a href="https://denpasoft.com/product/night-tide/">Night Tide</a></h3>
            <ul><li><a href="/?download_file=7&amp;key=a">Night Tide (Windows)</a></li></ul>
          </div>"#;
        let items = woocommerce_downloads(list, "https://denpasoft.com");
        let codes: Vec<&str> = items.iter().map(|i| i.code.as_str()).collect();
        assert_eq!(codes, ["lamp-street", "night-tide"]);
        assert_eq!(items[0].files.len(), 2);
        assert_eq!(
            items[0].files[1].url,
            "https://cdn.example/lamp/LampStreet_Part2.zip"
        );
        assert_eq!(
            items[1].files[0].url,
            "https://denpasoft.com/?download_file=7&key=a"
        );

        let again = r#"<table>
          <tr><td><a href="/product/lamp-street/">Lamp Street</a></td><td><a href="/?download_file=11&amp;key=a">Part 1</a></td></tr>
          <tr><td><a href="/product/night-tide/">Night Tide</a></td><td><a href="/?download_file=12&amp;key=b">Game</a></td></tr>
          <tr><td><a href="/product/lamp-street/">Lamp Street</a></td><td><a href="/?download_file=11&amp;key=c">Part 2</a></td></tr>
        </table>"#;
        let items = woocommerce_downloads(again, "https://denpasoft.com");
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].files.len(), 2, "{items:?}");

        let unnamed = r#"<table>
          <tr><td>Lamp Street</td><td><a href="/?download_file=11&amp;key=a">Lamp Street</a></td></tr>
          <tr><td>Night Tide</td><td><a href="/?download_file=12&amp;key=b">Night Tide</a></td></tr>
        </table>"#;
        let items = woocommerce_downloads(unnamed, "https://denpasoft.com");
        let codes: Vec<&str> = items.iter().map(|i| i.code.as_str()).collect();
        assert_eq!(codes, ["product-11", "product-12"]);
        assert_eq!(items[1].title, "Night Tide");
        assert!(woocommerce_downloads("<p>nothing here</p>", "https://denpasoft.com").is_empty());
    }

    /// The account's pages worth reading (from its menu), an orders page's
    /// orders, and what a page looked like, said without its content.
    #[test]
    fn denpasoft_account_pages_and_outline() {
        let page = r#"<html><head><title>My account – Store</title></head><body>
          <nav class="woocommerce-MyAccount-navigation"><ul>
            <li><a href="https://denpasoft.com/my-account/">Dashboard</a></li>
            <li><a href="https://denpasoft.com/my-account/orders/">Orders</a></li>
            <li><a href="https://denpasoft.com/my-account/downloads/">Downloads</a></li>
            <li><a href="https://denpasoft.com/my-account/game-library/?x=1">Library</a></li>
            <li><a href="https://denpasoft.com/my-account/edit-account/">Account details</a></li>
            <li><a href="https://denpasoft.com/my-account/customer-logout/?_wpnonce=n">Log out</a></li>
          </ul></nav>
          <div class="woocommerce-Message woocommerce-info">No downloads available yet.</div>
          <a href="https://denpasoft.com/my-account/view-order/42/">#42</a>
          <a href="https://files.example/get/download?id=3">x</a></body></html>"#;
        assert_eq!(
            account_pages(page, "https://denpasoft.com"),
            [
                "https://denpasoft.com/my-account/orders/",
                "https://denpasoft.com/my-account/downloads/",
                "https://denpasoft.com/my-account/game-library/",
            ]
        );
        assert_eq!(
            order_pages(page, "https://denpasoft.com"),
            ["https://denpasoft.com/my-account/view-order/42/"]
        );
        let said = page_outline("https://denpasoft.com/my-account/downloads/", page, true);
        assert_eq!(
            said,
            "/my-account/downloads/ \"My account – Store\": 0 tables, 0 product links, \
             0 download links, other download links to files.example, says there are none, \
             the account's menu; account pages: (the account), orders, downloads, \
             game-library, edit-account, customer-logout, view-order"
        );
    }

    #[test]
    fn johren_profile_and_game_page() {
        let profile = r#"<div><a href="/games/download/lamp-street-en/"><img alt="Lamp Street" src="x.jpg"></a>
            <a href="https://www.johren.net/games/download/lamp-street-en/">Lamp Street</a>
            <a href="/games/download/night-tide-patch/">Night Tide 18+ Patch</a>
            <a href="/games/list/">More games</a></div>"#;
        let items = johren_profile(profile, "https://www.johren.net");
        let got: Vec<(&str, &str)> = items
            .iter()
            .map(|i| (i.code.as_str(), i.title.as_str()))
            .collect();
        assert_eq!(
            got,
            [
                ("lamp-street-en", "Lamp Street"),
                ("night-tide-patch", "Night Tide 18+ Patch")
            ]
        );
        let page = r#"<a href="/games/download/lamp-street-en/">Lamp Street</a>
            <a class="btn" href="/download/file/?id=77&amp;t=x">Download Now</a>
            <a href="https://cdn.example/lamp.zip">Mirror</a>
            <a href="/games/list/">Others</a>"#;
        let files = johren_page_files(
            page,
            "https://www.johren.net",
            "https://www.johren.net/games/download/lamp-street-en/",
        );
        let got: Vec<(&str, &str)> = files
            .iter()
            .map(|f| (f.name.as_str(), f.url.as_str()))
            .collect();
        assert_eq!(
            got,
            [
                (
                    "Download Now",
                    "https://www.johren.net/download/file/?id=77&t=x"
                ),
                ("Mirror", "https://cdn.example/lamp.zip")
            ]
        );
    }

    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            *BASE.lock().unwrap() = None;
        }
    }

    /// DLsite with your session: its library's games, a split work's
    /// parts, each part sent on (by hand) to the file, each address with its
    /// own cookies.
    #[test]
    fn dlsite_with_your_session() {
        use crate::mock_http::{Resp, mock};
        let _net = crate::mock_http::mocked();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let server = rt.block_on(mock(|req| {
            let cookie = req.headers.get("cookie").cloned().unwrap_or_default();
            let path = req.target.split('?').next().unwrap().to_owned();
            match path.as_str() {
                "/play.dlsite.com/api/v3/content/sales" => {
                    // (DLsite's whole session.)
                    assert_eq!(
                        cookie,
                        "dl=d; play_session=p; cf_clearance=no; __DLsite_SID=w"
                    );
                    Resp::html(
                        200,
                        r#"[{"workno":"RJ01207","sales_date":"2024"},{"workno":"RJ01300"}]"#,
                    )
                }
                "/play.dlsite.com/api/v3/content/works" => Resp::html(
                    200,
                    r#"{"works":[
                    {"workno":"RJ01207","work_type":"ADV","name":{"en_US":"Lamp Street"}},
                    {"workno":"RJ01300","work_type":"SOU","name":{"ja_JP":"voice"}}]}"#,
                ),
                "/play.dlsite.com/api/v3/download" => Resp {
                    status: 302,
                    headers: vec![(
                        "Location".into(),
                        "https://www.dlsite.com/home/download/split/=/product_id/RJ01207.html"
                            .into(),
                    )],
                    body: Vec::new(),
                },
                "/www.dlsite.com/home/download/split/=/product_id/RJ01207.html" => {
                    assert!(cookie.contains("__DLsite_SID=w"), "{cookie}");
                    Resp::html(
                        200,
                        r#"<a href="/home/download/=/number/1/product_id/RJ01207.html">1</a>
                        <a href="/home/download/=/number/2/product_id/RJ01207.html">2</a>"#,
                    )
                }
                "/www.dlsite.com/home/download/=/number/1/product_id/RJ01207.html" => Resp {
                    status: 302,
                    headers: vec![
                        (
                            "Location".into(),
                            "https://download.dlsite.com/get/=/type/work/file/RJ01207.part1.exe/_/1"
                                .into(),
                        ),
                        (
                            "Set-Cookie".into(),
                            "CloudFront-Signature=sig; Domain=.dlsite.com; Path=/; Secure".into(),
                        ),
                        (
                            "Set-Cookie".into(),
                            "CloudFront-Policy=pol; Domain=.dlsite.com; Path=/".into(),
                        ),
                    ],
                    body: Vec::new(),
                },
                other => panic!("unexpected {other}"),
            }
        }));
        *BASE.lock().unwrap() = Some(server.clone());
        let _reset = Reset;
        let http = reqwest::Client::new();
        let session = Session::from_said(&json!({
            "https://play.dlsite.com/": "play_session=p; cf_clearance=no",
            "https://www.dlsite.com/": "__DLsite_SID=w",
            "https://download.dlsite.com/": "dl=d"}));
        let owned = rt.block_on(dlsite_owned(&http, &session)).unwrap();
        assert_eq!(owned.len(), 1, "games only");
        let (files, serial) = rt
            .block_on(dlsite_files(&http, &session, &owned[0]))
            .unwrap();
        assert_eq!((files.len(), serial), (2, None));
        let req = rt
            .block_on(download_request(
                &http,
                &session,
                Shop::Dlsite,
                &files[0].url,
            ))
            .unwrap()
            .build()
            .unwrap();
        assert_eq!(
            req.url().as_str(),
            format!("{server}/download.dlsite.com/get/=/type/work/file/RJ01207.part1.exe/_/1")
        );
        // (Its file server gets the session, and the cookies set on the
        // way to it: CloudFront answered 403 without.)
        let cookie = req.headers()["cookie"].to_str().unwrap();
        assert!(cookie.contains("__DLsite_SID=w"), "{cookie}");
        assert!(
            cookie.contains("CloudFront-Signature=sig") && cookie.contains("CloudFront-Policy=pol"),
            "{cookie}"
        );
        assert!(!cookie.contains("Domain="), "{cookie}");
    }

    /// Denpasoft with your session, read in a browser (its check turns
    /// away anything else): its Downloads page read; its sign-in form:
    /// signed out; its check not passed: said so; a download link followed
    /// to where the file is, fetched as the browser, Denpasoft's cookies
    /// kept to Denpasoft.
    #[test]
    fn denpasoft_in_a_browser() {
        use crate::web_sign_in::{Browse, Browsed, set_browser};
        let _net = crate::mock_http::mocked();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let ua = "Mozilla/5.0 (Linux; Android 15; wv) Chrome/140";
        let _one = crate::web_sign_in::TEST_BROWSER
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        set_browser(move |b: Browse| {
            Box::pin(async move {
                assert_eq!(b.cookie_urls, ["https://denpasoft.com/"]);
                let session = b.cookies.get("https://denpasoft.com/").cloned();
                let html = |h: &str| Browsed {
                    url: b.url.clone(),
                    html: h.into(),
                    user_agent: ua.into(),
                    ..Default::default()
                };
                Ok(match (b.mode.as_str(), session.as_deref()) {
                    (_, Some("blocked=1")) => Browsed {
                        error: "check".into(),
                        ..Default::default()
                    },
                    ("download", Some(_)) => {
                        assert!(b.url.contains("download_file=5"), "{}", b.url);
                        Browsed {
                            url: b.url.clone(),
                            download: "https://files.example/night-tide.zip?sig=1".into(),
                            user_agent: ua.into(),
                            ..Default::default()
                        }
                    }
                    ("page", Some(_)) => html(
                        r#"<nav class="woocommerce-MyAccount-navigation"></nav><table><tr>
                    <td class="download-product"><a href="https://denpasoft.com/product/night-tide/">Night Tide</a></td>
                    <td class="download-file"><a href="https://denpasoft.com/?download_file=5&amp;key=k">Night Tide</a></td></tr></table>"#,
                    ),
                    _ => html(
                        r#"<form class="woocommerce-form woocommerce-form-login login" method="post">"#,
                    ),
                })
            })
        });
        struct Unset;
        impl Drop for Unset {
            fn drop(&mut self) {
                crate::web_sign_in::clear_browser();
            }
        }
        let _unset = Unset;
        let said = |c: &str| {
            Session::from_said(&json!({"https://denpasoft.com/": c, "userAgent": "older"}))
        };
        let me = said("wordpress_logged_in_a=1; cf_clearance=pass");
        let owned = rt
            .block_on(woocommerce_owned(&me, Shop::Denpasoft))
            .unwrap();
        assert_eq!(owned.len(), 1);
        assert_eq!(owned[0].code, "night-tide");
        let checked = rt
            .block_on(woocommerce_owned(&said("blocked=1"), Shop::Denpasoft))
            .unwrap_err()
            .to_string();
        assert!(checked.contains("browser check"), "{checked}");
        let out = rt
            .block_on(woocommerce_owned(&Session::default(), Shop::Denpasoft))
            .unwrap_err()
            .to_string();
        assert!(out.contains("signed you out"), "{out}");
        let http = reqwest::Client::new();
        let req = rt
            .block_on(download_request(
                &http,
                &me,
                Shop::Denpasoft,
                &owned[0].files[0].url,
            ))
            .unwrap()
            .build()
            .unwrap();
        assert_eq!(
            req.url().as_str(),
            "https://files.example/night-tide.zip?sig=1"
        );
        assert_eq!(
            req.headers()["user-agent"],
            ua,
            "the browser's, as it is now"
        );
        assert!(
            req.headers().get("cookie").is_none(),
            "Denpasoft's session stays with Denpasoft"
        );
    }

    /// Nothing on Denpasoft's Downloads page: its account's other pages
    /// read (its orders, then an order's page, where the games are); and
    /// nowhere: what was read, said.
    #[test]
    fn denpasoft_looks_further() {
        use crate::web_sign_in::{Browse, Browsed, set_browser};
        let _net = crate::mock_http::mocked();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let asked = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let log = asked.clone();
        let _one = crate::web_sign_in::TEST_BROWSER
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        set_browser(move |b: Browse| {
            log.lock().unwrap().push(b.url.clone());
            let empty = b.cookies.values().any(|c| c.contains("empty=1"));
            let no_orders = b.cookies.values().any(|c| c.contains("no_orders=1"));
            Box::pin(async move {
                let nav = r#"<nav class="woocommerce-MyAccount-navigation">
                    <a href="https://denpasoft.com/my-account/orders/">Orders</a>
                    <a href="https://denpasoft.com/my-account/downloads/">Downloads</a></nav>"#;
                let html = match b.url.as_str() {
                    "https://denpasoft.com/my-account/downloads/" => format!(
                        "<title>Downloads</title>{nav}<div class=\"woocommerce-info\">No downloads available yet.</div>"
                    ),
                    "https://denpasoft.com/my-account/orders/" if no_orders => format!(
                        "<title>Orders</title>{nav}<div class=\"woocommerce-info\">No order has been made yet.</div>"
                    ),
                    "https://denpasoft.com/my-account/orders/" if !empty => format!(
                        r#"{nav}<a href="https://denpasoft.com/my-account/view-order/9/">#9</a>"#
                    ),
                    "https://denpasoft.com/my-account/view-order/9/" => format!(
                        r#"{nav}<table><tr><td><a href="https://denpasoft.com/product/night-tide/">Night Tide</a></td>
                        <td><a href="https://denpasoft.com/?download_file=5&amp;order=wc_order_x&amp;key=k">Night Tide</a></td></tr></table>"#
                    ),
                    _ => format!("<title>Orders</title>{nav}"),
                };
                Ok(Browsed {
                    url: b.url.clone(),
                    html,
                    ..Default::default()
                })
            })
        });
        struct Unset;
        impl Drop for Unset {
            fn drop(&mut self) {
                crate::web_sign_in::clear_browser();
            }
        }
        let _unset = Unset;
        let me = Session::from_said(&json!({"https://denpasoft.com/": "wordpress_logged_in_a=1"}));
        let owned = rt
            .block_on(woocommerce_owned(&me, Shop::Denpasoft))
            .unwrap();
        assert_eq!(owned.len(), 1);
        assert_eq!(owned[0].code, "night-tide");
        assert_eq!(
            *asked.lock().unwrap(),
            [
                "https://denpasoft.com/my-account/downloads/",
                "https://denpasoft.com/my-account/orders/",
                "https://denpasoft.com/my-account/view-order/9/",
            ]
        );
        let none = Session::from_said(
            &json!({"https://denpasoft.com/": "wordpress_logged_in_a=1; empty=1"}),
        );
        let said = rt
            .block_on(woocommerce_owned(&none, Shop::Denpasoft))
            .unwrap_err()
            .to_string();
        assert!(said.starts_with("found no games in your Denpasoft account. Read: /my-account/downloads/ \"Downloads\""), "{said}");
        assert!(said.contains("says there are none"), "{said}");
        assert!(said.contains("| /my-account/orders/ \"Orders\""), "{said}");
        // An account with no orders (as it says): no games, none missed.
        let new = Session::from_said(
            &json!({"https://denpasoft.com/": "wordpress_logged_in_a=1; no_orders=1"}),
        );
        let owned = rt
            .block_on(woocommerce_owned(&new, Shop::Denpasoft))
            .unwrap();
        assert!(owned.is_empty());
    }

    #[test]
    fn dlsite_works_parts_and_serial() {
        let works = json!({"works": [
            {"workno": "RJ01207", "work_type": "ADV", "name": {"en_US": "Lamp Street", "ja_JP": "ランプ通り"}},
            {"workno": "RJ01300", "work_type": "SOU", "name": {"ja_JP": "A voice drama"}},
            {"workno": "RJ01400", "work_type": "DNV", "name": {"ja_JP": "夜の潮"}}]});
        let items = dlsite_works(&works);
        let got: Vec<(&str, &str)> = items
            .iter()
            .map(|i| (i.code.as_str(), i.title.as_str()))
            .collect();
        assert_eq!(got, [("RJ01207", "Lamp Street"), ("RJ01400", "夜の潮")]);
        let split = r#"<a href="/home/download/=/number/2/product_id/RJ01207.html">2</a>
            <a href="/home/download/=/number/1/product_id/RJ01207.html">1</a>
            <a href="/home/download/=/number/1/product_id/RJ09999.html">other</a>"#;
        let parts = dlsite_split(split, "RJ01207");
        assert_eq!(parts.len(), 2);
        assert_eq!(
            parts[0].url,
            "https://www.dlsite.com/home/download/=/number/1/product_id/RJ01207.html"
        );
        let serial =
            "<h2>シリアル番号</h2><table><tr><th>Serial</th><td> ABCD-1234 </td></tr></table>";
        assert_eq!(dlsite_serial(serial).as_deref(), Some("ABCD-1234"));
    }
}
