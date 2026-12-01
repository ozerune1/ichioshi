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
    // (Denpasoft's session only to Denpasoft: not to where its files are.)
    if shop == Shop::Denpasoft {
        let host = url::Url::parse(url).ok()?.host_str()?.to_owned();
        if host != "denpasoft.com" && !host.ends_with(".denpasoft.com") {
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
        "{0}'s browser check (Cloudflare's) stopped Ichioshi: tap \"Sign in again\" by {0} \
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
}

impl Shop {
    pub const ALL: [Shop; 5] = [
        Shop::MangaGamer,
        Shop::Johren,
        Shop::Johren18,
        Shop::Dlsite,
        Shop::Denpasoft,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Shop::MangaGamer => "MangaGamer",
            Shop::Johren => "Johren",
            Shop::Johren18 => "Johren 18+",
            Shop::Dlsite => "DLsite",
            Shop::Denpasoft => "Denpasoft",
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
        }
    }

    pub fn of_key(key: &str) -> Option<Shop> {
        Shop::ALL.into_iter().find(|s| s.key() == key)
    }

    /// VNDB's name for its links.
    pub fn vndb_link(self) -> &'static str {
        match self {
            Shop::MangaGamer => "mg",
            Shop::Johren | Shop::Johren18 => "johren",
            Shop::Dlsite => "dlsite",
            Shop::Denpasoft => "denpa",
        }
    }

    /// What signing in to it gives, said.
    pub fn about(self) -> &'static str {
        match self {
            Shop::MangaGamer => {
                "Your Game Library's games and patches, downloaded and set up here."
            }
            Shop::Johren => {
                "Your profile's games and patches, downloaded and set up here (those only Johren's \
                 own launcher installs stay there)."
            }
            Shop::Johren18 => "Johren's 18+ side (johren.games), signed in to apart.",
            Shop::Dlsite => {
                "Your DLsite library's games (as DLsite Play lists them), downloaded and set up here."
            }
            Shop::Denpasoft => {
                "Your Denpasoft account's downloads (its games and patches), downloaded and set up \
                 here."
            }
        }
    }

    /// Whether it's only shown with 18+ on (Denpasoft sells only 18+
    /// games).
    pub fn adult(self) -> bool {
        matches!(self, Shop::Johren18 | Shop::Denpasoft)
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

/// A page read with your session (the store's address's cookies); signed
/// out (sent to its sign-in page): said so.
async fn page_with(http: &reqwest::Client, s: &Session, url: &str, shop: Shop) -> Result<String> {
    let mut req = as_browser(http.get(local(url)), s).timeout(Duration::from_secs(60));
    if let Some(c) = cookie_for(s, shop, url) {
        req = req.header(reqwest::header::COOKIE, c);
    }
    let resp = req
        .send()
        .await
        .with_context(|| format!("couldn't reach {}", shop.name()))?;
    if bot_check(&resp) {
        bail!("{}", bot_check_said(shop));
    }
    let at = resp.url().to_string();
    if at.contains("login") || at.contains("verify") {
        bail!(
            "{} signed you out: sign in again (Settings › Lists)",
            shop.name()
        );
    }
    if !resp.status().is_success() {
        bail!("{} didn't give its page ({})", shop.name(), resp.status());
    }
    let html = resp.text().await?;
    // (WooCommerce shows its sign-in form at the page's own address.)
    if shop == Shop::Denpasoft && woocommerce_signed_out(&html) {
        bail!("Denpasoft signed you out: sign in again (Settings › Lists)");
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

/// Your games at Denpasoft: its account's Downloads page (WooCommerce's:
/// a row a file, with its product's link).
///
/// Read in a browser (a web view: see web_sign_in::browse): Denpasoft's
/// bot check (Cloudflare's) turns away anything else, even with the
/// browser's pass and User-Agent.
pub async fn denpasoft_owned(s: &Session) -> Result<Vec<Item>> {
    let got = in_browser(
        s,
        Shop::Denpasoft,
        "https://denpasoft.com/my-account/downloads/",
        "page",
    )
    .await?;
    if woocommerce_signed_out(&got.html) || got.url.contains("customer-logout") {
        bail!("Denpasoft signed you out: sign in again (Settings › Lists)");
    }
    Ok(denpasoft_downloads(&got.html))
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
    })
    .await
    .with_context(|| format!("couldn't read {}'s page", shop.name()))?;
    match got.error.as_str() {
        "" => Ok(got),
        "check" => bail!("{}", bot_check_said(shop)),
        e => bail!("{} didn't give its page: {e}", shop.name()),
    }
}

/// Whether a WooCommerce account page is its sign-in form (not your
/// account's).
pub fn woocommerce_signed_out(html: &str) -> bool {
    html.contains("woocommerce-form-login") && !html.contains("woocommerce-MyAccount-navigation")
}

/// A WooCommerce Downloads page's products (by their pages' slugs, as
/// VNDB links Denpasoft's) and each one's files (its rows' links).
pub fn denpasoft_downloads(html: &str) -> Vec<Item> {
    let row = regex::Regex::new(r"(?is)<tr\b[^>]*>(.*?)</tr>").unwrap();
    let product = regex::Regex::new(
        r#"(?is)<td[^>]*download-product[^>]*>.*?<a[^>]*href="([^"]*/product/([^/"?#]+)/?[^"]*)"[^>]*>(.*?)</a>"#,
    )
    .unwrap();
    let file = regex::Regex::new(
        r#"(?is)<td[^>]*download-file[^>]*>.*?<a[^>]*href="([^"]+)"[^>]*>(.*?)</a>"#,
    )
    .unwrap();
    let mut items: Vec<Item> = Vec::new();
    for r in row.captures_iter(html) {
        let (Some(p), Some(f)) = (product.captures(&r[1]), file.captures(&r[1])) else {
            continue;
        };
        let code = p[2].to_lowercase();
        let url = f[1].replace("&amp;", "&").replace("&#038;", "&");
        let url = if url.starts_with("http") {
            url
        } else {
            format!("https://denpasoft.com/{}", url.trim_start_matches('/'))
        };
        let mut name = text_of(&f[2]);
        if name.is_empty() {
            name = "Download".into();
        }
        let i = match items.iter().position(|i| i.code == code) {
            Some(i) => i,
            None => {
                items.push(Item {
                    page: format!("https://denpasoft.com/product/{code}/"),
                    title: text_of(&p[3])
                        .replace("&#8211;", "–")
                        .replace("&#8217;", "’"),
                    code,
                    files: Vec::new(),
                });
                items.len() - 1
            }
        };
        if !items[i].files.iter().any(|x| x.url == url) {
            items[i].files.push(File { name, url });
        }
    }
    items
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
        bail!("its page has no download Ichioshi knows (it may need Johren's own launcher)");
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
        bail!("DLsite signed you out: sign in again (Settings › Lists)");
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
        bail!("DLsite signed you out: sign in again (Settings › Lists)");
    }
    let to = to.with_context(|| format!("DLsite gave no download for it ({status})"))?;
    if to.contains("/split/") {
        let html = page_with(http, s, &to, Shop::Dlsite).await?;
        let files = dlsite_split(&html, &item.code);
        if files.is_empty() {
            bail!("DLsite's page of its parts had none");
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
    if shop == Shop::Denpasoft {
        // (Its link followed in a browser, past its check, to where the
        // file really is: fetched from there.)
        let b = in_browser(s, shop, url, "download").await?;
        if b.download.is_empty() {
            bail!("Denpasoft's link led to no file");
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
        let items = denpasoft_downloads(html);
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
        let owned = rt.block_on(denpasoft_owned(&me)).unwrap();
        assert_eq!(owned.len(), 1);
        assert_eq!(owned[0].code, "night-tide");
        let checked = rt
            .block_on(denpasoft_owned(&said("blocked=1")))
            .unwrap_err()
            .to_string();
        assert!(checked.contains("browser check"), "{checked}");
        let out = rt
            .block_on(denpasoft_owned(&Session::default()))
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
