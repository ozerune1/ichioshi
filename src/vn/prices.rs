//! What a visual novel costs at the stores selling it, as each says
//! (without signing in): its price now, and on sale its price before and
//! how much off. In US dollars where the store says them (DLsite's from its
//! own conversion of its yen), else in the store's own money (a Japanese
//! store's yen).
//!
//! - Steam: its store's API (several apps at once).
//! - GOG: its prices API.
//! - JAST: its shop's API (cents).
//! - itch.io: a game's data.json.
//! - DLsite: its product info (what its pages show), from whichever of its
//!   sections lists the work.
//! - MangaGamer, Johren: the price on its (all-ages) product page.
//! - Denpasoft: WooCommerce's Store API (its price, and before a sale),
//!   read in a browser (its bot check turns away anything else).
//! - Every other store: the price its product page gives machines (the
//!   schema.org Product's offer search engines read, or a shop's price meta
//!   tags), 18+ stores and pages as any other: a store's age check passed
//!   as its own "Yes" would (its cookie, or the gate's own link or form
//!   followed), your session there sent when you're signed in; a page
//!   refused (Cloudflare's check, or any other), read in a browser,
//!   quietly.
//!
//! What's on sale (Discover's "On sale"): Steam's and GOG's searches of
//! their visual novels, DLsite's search, the WooCommerce stores' Store API
//! (Denpasoft, Kagura Games, Sekai Project), Nutaku's and FAKKU's
//! catalogues sorted by discount, Johren's lists of games (both its
//! sides'), Gyutto's search of its special prices, Digiket's limited-time
//! special prices, Getchu's special price corner, Game Jolt's visual
//! novels' sale prices, MangaGamer's list of what's on sale, JAST's shop's
//! search of what's discounted, itch.io's list of visual novels on sale.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde_json::Value;

/// A stand-in for the stores' hosts, for tests (each host a path under it).
#[cfg_attr(not(test), allow(dead_code))]
pub static BASE: Mutex<Option<String>> = Mutex::new(None);

fn local(url: &str) -> String {
    #[cfg(test)]
    if let Some(b) = BASE.lock().unwrap().clone() {
        return url.replacen("https://", &format!("{b}/"), 1);
    }
    url.to_owned()
}

/// A price: now, and before a sale (with its percent off), in the
/// currency's smallest unit (cents; a yen).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Price {
    pub now: i64,
    pub was: Option<i64>,
    pub off: Option<u8>,
    /// Converted from another currency (DLsite's yen).
    pub about: bool,
    /// Its currency's code, when not US dollars ("JPY").
    pub currency: String,
}

impl Price {
    /// From a price now and before (cents): on sale when it's less.
    pub fn of(now: i64, was: Option<i64>, off: Option<f64>) -> Price {
        let was = was.filter(|w| *w > now);
        let off = match (was, off) {
            (Some(_), Some(p)) if p >= 0.5 => Some(p.round().min(100.0) as u8),
            (Some(w), _) if w > 0 => Some((((w - now) as f64 / w as f64) * 100.0).round() as u8),
            _ => None,
        };
        Price {
            now,
            was,
            off: off.filter(|o| *o > 0),
            about: false,
            currency: String::new(),
        }
    }

    /// The same, in another currency ("JPY"; US dollars: "").
    pub fn in_currency(mut self, code: &str) -> Price {
        let code = code.trim().to_uppercase();
        self.currency = if code == "USD" { String::new() } else { code };
        self
    }

    pub fn free(&self) -> bool {
        self.now == 0
    }

    /// Its price now, said ("$4.49", "Free", "≈ $6.89").
    pub fn now_said(&self) -> String {
        if self.free() {
            return "Free".into();
        }
        let p = money(self.now, &self.currency);
        if self.about { format!("≈ {p}") } else { p }
    }

    /// Before the sale ("$14.99"), and its percent off ("-70%").
    pub fn sale_said(&self) -> Option<(String, String)> {
        Some((money(self.was?, &self.currency), format!("-{}%", self.off?)))
    }
}

/// How many decimal places a currency's amounts have (yen and won none).
fn decimals(currency: &str) -> u32 {
    match currency {
        "JPY" | "KRW" | "VND" | "CLP" | "ISK" => 0,
        _ => 2,
    }
}

/// An amount in a currency's smallest unit, said ("$14.99", "¥3,980",
/// "€9.99", "12.50 CHF").
pub fn money(amount: i64, currency: &str) -> String {
    let places = decimals(currency);
    let whole = amount / 10i64.pow(places);
    let mut digits = whole.abs().to_string();
    if places == 0 {
        // (Thousands set apart: "3,980".)
        let mut grouped = String::new();
        for (i, c) in digits.chars().enumerate() {
            if i > 0 && (digits.len() - i).is_multiple_of(3) {
                grouped.push(',');
            }
            grouped.push(c);
        }
        digits = grouped;
    } else {
        digits = format!("{digits}.{:02}", (amount % 10i64.pow(places)).abs());
    }
    match currency {
        "" | "USD" => format!("${digits}"),
        "JPY" => format!("¥{digits}"),
        "EUR" => format!("€{digits}"),
        "GBP" => format!("£{digits}"),
        "KRW" => format!("₩{digits}"),
        c => format!("{digits} {c}"),
    }
}

/// A store's page, as prices are asked for: its store (VNDB's name for it)
/// and address.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Page {
    pub store: String,
    pub url: String,
}

/// Whether a store's price can be asked for: every store's web page (its
/// own API's, or what its product page gives machines).
pub fn priced(store: &str, url: &str) -> bool {
    let _ = store;
    url.starts_with("https://") || url.starts_with("http://")
}

/// The prices of `pages` (none for a page whose store said none, or
/// couldn't be asked), all at once: Steam's together (steam_page_prices),
/// each other's on its own (price_of): for tests; the app asks each
/// apart, to show each as it comes.
///
/// `sessions`: your sessions at stores you're signed in to (by host, the
/// Cookie header), sent with their pages (Johren 18+'s, past its gate).
#[cfg(test)]
pub async fn prices(
    http: &reqwest::Client,
    pages: &[Page],
    gog_ids: &HashMap<String, u64>,
    sessions: &HashMap<String, String>,
) -> HashMap<String, Result<Option<Price>, String>> {
    let steam: Vec<Page> = pages
        .iter()
        .filter(|p| p.store == "Steam")
        .cloned()
        .collect();
    let mut out = steam_page_prices(http, &steam).await;
    for p in pages.iter().filter(|p| p.store != "Steam") {
        out.insert(p.url.clone(), price_of(http, p, gog_ids, sessions).await);
    }
    out
}

/// Steam's pages' prices, asked together.
pub async fn steam_page_prices(
    http: &reqwest::Client,
    pages: &[Page],
) -> HashMap<String, Result<Option<Price>, String>> {
    let mut out = HashMap::new();
    let steam: Vec<(String, u32)> = (pages.iter())
        .filter_map(|p| Some((p.url.clone(), steam_app(&p.url)?)))
        .collect();
    if steam.is_empty() {
        return out;
    }
    match steam_prices(http, &steam.iter().map(|(_, a)| *a).collect::<Vec<_>>()).await {
        Ok(found) => {
            for (url, app) in &steam {
                out.insert(url.clone(), Ok(found.get(app).cloned()));
            }
        }
        Err(e) => {
            for (url, _) in &steam {
                out.insert(url.clone(), Err(format!("{e:#}")));
            }
        }
    }
    out
}

/// A store's page's price (not Steam's: see steam_page_prices).
pub async fn price_of(
    http: &reqwest::Client,
    p: &Page,
    gog_ids: &HashMap<String, u64>,
    sessions: &HashMap<String, String>,
) -> Result<Option<Price>, String> {
    let got = match p.store.as_str() {
        "GOG" => match gog_ids.get(&p.url) {
            Some(id) => gog_price(http, *id).await,
            None => Ok(None),
        },
        "JAST Store" => jast_price(http, &p.url).await,
        "Itch.io" => itch_price(http, &p.url).await,
        // (Its info API, else its work's page.)
        "DLsite" => match dlsite_price(http, &p.url).await {
            Ok(None) | Err(_) => page_price(http, &p.url, sessions).await,
            got => got,
        },
        "MangaGamer" => match mangagamer_price(http, &p.url).await {
            Ok(None) => page_price(http, &p.url, sessions).await,
            got => got,
        },
        // (Its 18+ side's pages: as any store's, with your session.)
        "Johren" => match johren_price(http, &p.url).await {
            Ok(None) => page_price(http, &p.url, sessions).await,
            got => got,
        },
        "Denpasoft" => denpasoft_price(&p.url).await,
        _ => page_price(http, &p.url, sessions).await,
    };
    got.map_err(|e| format!("{e:#}"))
}

async fn get(http: &reqwest::Client, url: &str) -> Result<reqwest::Response> {
    let mut req = http
        .get(local(url))
        .header("Accept-Language", "en-US,en;q=0.8")
        .timeout(Duration::from_secs(30));
    // (A store's age check passed, as its own button would.)
    if let Some(c) = age_cookie(url) {
        req = req.header(reqwest::header::COOKIE, c);
    }
    let resp = req.send().await?;
    if !resp.status().is_success() {
        bail!("{}", resp.status());
    }
    Ok(resp)
}

fn steam_app(url: &str) -> Option<u32> {
    let rest = url.split("/app/").nth(1)?;
    rest.split('/').next()?.parse().ok()
}

/// Steam's prices for apps (US): those it sells (a free one: free; one it
/// doesn't sell: none).
async fn steam_prices(http: &reqwest::Client, apps: &[u32]) -> Result<HashMap<u32, Price>> {
    let mut out = HashMap::new();
    for chunk in apps.chunks(50) {
        let ids: Vec<String> = chunk.iter().map(u32::to_string).collect();
        let url = format!(
            "https://store.steampowered.com/api/appdetails?appids={}&cc=us&filters=price_overview",
            ids.join(",")
        );
        let v: Value = get(http, &url).await?.json().await?;
        for app in chunk {
            let p = &v[app.to_string()]["data"]["price_overview"];
            if let Some(now) = p["final"].as_i64() {
                let was = p["initial"].as_i64();
                let off = p["discount_percent"].as_f64();
                out.insert(*app, Price::of(now, was, off));
            }
        }
    }
    Ok(out)
}

/// "19.99 USD" as cents.
fn cents_of(s: &str) -> Option<i64> {
    let number = s.split_whitespace().next()?;
    // (GOG's: in cents already, "1999 USD".)
    number.parse::<i64>().ok()
}

async fn gog_price(http: &reqwest::Client, id: u64) -> Result<Option<Price>> {
    let url = format!("https://api.gog.com/products/{id}/prices?countryCode=US");
    let v: Value = get(http, &url).await?.json().await?;
    let p = (v["_embedded"]["prices"].as_array().into_iter().flatten())
        .find(|p| p["currency"]["code"] == "USD");
    let Some(p) = p else {
        return Ok(None);
    };
    let now = p["finalPrice"]
        .as_str()
        .and_then(cents_of)
        .context("GOG gave no price")?;
    let was = p["basePrice"].as_str().and_then(cents_of);
    Ok(Some(Price::of(now, was, None)))
}

async fn jast_price(http: &reqwest::Client, url: &str) -> Result<Option<Price>> {
    let code = url
        .split("/games/")
        .nth(1)
        .and_then(|r| r.split('/').next())
        .context("not a JAST game's page")?;
    let api = format!("https://app.jaststore.com/api/v2/shop/products/{code}");
    let resp = http
        .get(local(&api))
        .header("Accept", "application/json")
        .timeout(Duration::from_secs(30))
        .send()
        .await?;
    if resp.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    let v: Value = resp.error_for_status()?.json().await?;
    let variant = &v["variants"][0];
    let Some(now) = variant["price"].as_i64() else {
        return Ok(None);
    };
    Ok(Some(Price::of(
        now,
        variant["originalPrice"].as_i64(),
        variant["discount"].as_f64(),
    )))
}

/// Visual novels on sale at Steam (its store's search: the "Visual Novel"
/// tag's specials, a hundred a page): each app, and its price.
pub async fn steam_sales(http: &reqwest::Client) -> Result<Vec<(String, Price)>> {
    let mut out = Vec::new();
    let mut start = 0;
    // (Up to 3000: a big sale's.)
    while start < 3000 {
        let url = format!(
            "https://store.steampowered.com/search/results/?query&start={start}&count=100&specials=1&tags=3799&infinite=1&cc=us&l=english"
        );
        let v: Value = get(http, &url).await?.json().await?;
        let page = steam_sale_page(v["results_html"].as_str().unwrap_or_default());
        let total = v["total_count"].as_u64().unwrap_or(0) as usize;
        let none = page.is_empty();
        out.extend(page);
        start += 100;
        if none || start >= total {
            break;
        }
    }
    Ok(out)
}

/// A page of Steam's search's results: each app (one app's, not a
/// bundle's) on sale, and its price ("-10%", "$17.99" before, "$16.19").
fn steam_sale_page(html: &str) -> Vec<(String, Price)> {
    let mut out = Vec::new();
    for part in html.split("data-ds-appid=\"").skip(1) {
        let Some((app, rest)) = part.split_once('"') else {
            continue;
        };
        if app.contains(',') || app.is_empty() {
            continue;
        }
        // (Its own row only: up to the next result.)
        let row = rest.split("</a>").next().unwrap_or(rest);
        let class_text = |class: &str| -> Option<&str> {
            let at = row.find(&format!("class=\"{class}\""))?;
            let after = &row[at..];
            let text = &after[after.find('>')? + 1..];
            Some(text[..text.find('<')?].trim())
        };
        let (Some(was), Some(now)) = (
            class_text("discount_original_price").and_then(dollars_of),
            class_text("discount_final_price").and_then(dollars_of),
        ) else {
            continue;
        };
        let off = class_text("discount_pct").and_then(|p| {
            p.trim_start_matches('-')
                .trim_end_matches('%')
                .parse::<f64>()
                .ok()
        });
        let price = Price::of(now, Some(was), off);
        if price.off.is_some() {
            out.push((app.to_owned(), price));
        }
    }
    out
}

/// Visual novels on sale at GOG (its catalogue's discounted games and
/// packs, tagged or of the genre "Visual Novel"): each one's slug, and its
/// price.
pub async fn gog_sales(http: &reqwest::Client) -> Result<Vec<(String, Price)>> {
    let mut out: Vec<(String, Price)> = Vec::new();
    for filter in ["tags=is%3Avisual-novel", "genres=in%3Avisual-novel"] {
        for page in 1..=40 {
            let url = format!(
                "https://catalog.gog.com/v1/catalog?limit=48&discounted=eq%3Atrue&productType=in%3Agame%2Cpack&{filter}&page={page}&countryCode=US&locale=en-US&currencyCode=USD"
            );
            let v: Value = get(http, &url).await?.json().await?;
            for (slug, price) in gog_sale_page(&v) {
                if !out.iter().any(|(s, _)| *s == slug) {
                    out.push((slug, price));
                }
            }
            if page as u64 >= v["pages"].as_u64().unwrap_or(0) {
                break;
            }
        }
    }
    Ok(out)
}

/// A page of GOG's catalogue: each product's slug and its price (its
/// final and base money, its discount).
fn gog_sale_page(v: &Value) -> Vec<(String, Price)> {
    (v["products"].as_array().into_iter().flatten())
        .filter_map(|p| {
            let slug = p["slug"].as_str()?.to_owned();
            let money = |m: &Value| -> Option<i64> { dollars_of(m["amount"].as_str()?) };
            let now = money(&p["price"]["finalMoney"])?;
            let was = money(&p["price"]["baseMoney"]);
            let off = (p["price"]["discount"].as_str()).and_then(|d| {
                d.trim_start_matches('-')
                    .trim_end_matches('%')
                    .parse::<f64>()
                    .ok()
            });
            let price = Price::of(now, was, off);
            price.off.is_some().then_some((slug, price))
        })
        .collect()
}

/// A game on sale at a store: its code there (as VNDB's links to the
/// store have it: a slug, DLsite's work number), its name, its price.
#[derive(Clone, Debug, PartialEq)]
pub struct OnSale {
    pub code: String,
    pub name: String,
    pub price: Price,
}

/// Games on sale at a WooCommerce store (Denpasoft, Kagura Games, Sekai
/// Project: `site`, its address), as its Store API lists them (a hundred
/// a page); turned away (Cloudflare's check), read in a browser.
pub async fn woocommerce_sales(http: &reqwest::Client, site: &str) -> Result<Vec<OnSale>> {
    let mut out = Vec::new();
    for page in 1..=5 {
        let url = format!(
            "{site}/wp-json/wc/store/v1/products?on_sale=true&per_page=100&page={page}&_fields=slug,name,on_sale,prices"
        );
        let text = match get(http, &url).await {
            Ok(resp) => resp.text().await?,
            Err(_) => in_browser(&url, "page", &[]).await?,
        };
        let (sales, listed) =
            store_api_sales(&text).context("its store didn't list what's on sale")?;
        out.extend(sales);
        if listed < 100 {
            break;
        }
    }
    Ok(out)
}

/// A WooCommerce Store API page of products (as it answers, or as a
/// browser shows it): those on sale, and how many it listed.
pub fn store_api_sales(page: &str) -> Option<(Vec<OnSale>, usize)> {
    let v = json_of_page(page)?;
    let list = v.as_array()?;
    let mut out = Vec::new();
    for product in list {
        let Some(slug) = product["slug"].as_str().filter(|s| !s.is_empty()) else {
            continue;
        };
        let Some(price) = store_api_product_price(product) else {
            continue;
        };
        if price.off.is_none() {
            continue;
        }
        // (Its name as HTML has it: "&#8211;" and the like.)
        let name = dom_query::Document::from(product["name"].as_str().unwrap_or_default())
            .select("body")
            .text()
            .trim()
            .to_owned();
        out.push(OnSale {
            code: slug.to_owned(),
            name,
            price,
        });
    }
    Some((out, list.len()))
}

/// JSON as a store answered it, or as a browser shows it (its page's
/// text).
fn json_of_page(page: &str) -> Option<Value> {
    if let Ok(v) = serde_json::from_str(page.trim()) {
        return Some(v);
    }
    let text = dom_query::Document::from(page)
        .select("body")
        .text()
        .to_string();
    serde_json::from_str(text.trim()).ok()
}

/// Nutaku's games for computers on sale (one page of them, as its
/// catalogue lists them).
pub async fn nutaku_sales(http: &reqwest::Client) -> Result<Vec<OnSale>> {
    let url = "https://www.nutaku.net/games/genre/tag/pc/os/dev/pub/lang/on-sale/price/features/status/ranking/";
    Ok(nutaku_sale_page(&get(http, url).await?.text().await?))
}

/// Nutaku's catalogue's cards: each game's slug, its name, its price now
/// and before ("$ 16.99", "$ 25.00"), its percent off ("32% off").
fn nutaku_sale_page(html: &str) -> Vec<OnSale> {
    let doc = dom_query::Document::from(html);
    let mut out = Vec::new();
    for card in doc.select("div.card-game a.card").iter() {
        let href = card.attr("href").unwrap_or_default().to_string();
        let Some(slug) = href
            .split("/games/")
            .nth(1)
            .map(|r| r.trim_matches('/'))
            .filter(|s| !s.is_empty() && !s.contains('/'))
        else {
            continue;
        };
        let old = card.select(".old-price").text().to_string();
        let shown = card.select(".price").text().to_string();
        let (Some(was), Some(now)) = (dollars_of(&old), dollars_of(&shown.replace(&old, "")))
        else {
            continue;
        };
        let off = card
            .select(".discount-tag")
            .text()
            .split('%')
            .next()
            .and_then(|p| p.trim().parse::<f64>().ok());
        let price = Price::of(now, Some(was), off);
        if price.off.is_some() {
            out.push(OnSale {
                code: slug.to_owned(),
                name: card.select(".general-title").text().trim().to_owned(),
                price,
            });
        }
    }
    out
}

/// FAKKU's games on sale: its games sorted by discount (those on sale,
/// all on its first page so far), page after page until one has none on
/// sale or isn't there.
pub async fn fakku_sales(http: &reqwest::Client) -> Result<Vec<OnSale>> {
    let mut out: Vec<OnSale> = Vec::new();
    for page in 1..=10 {
        let html = match page {
            1 => get(http, "https://www.fakku.net/games/sort_discount").await?,
            n => match get(
                http,
                &format!("https://www.fakku.net/games/sort_discount+page_{n}"),
            )
            .await
            {
                Ok(resp) => resp,
                Err(_) => break,
            },
        };
        let found = fakku_sale_page(&html.text().await?);
        if found.is_empty() {
            break;
        }
        for s in found {
            if !out.iter().any(|o| o.code == s.code) {
                out.push(s);
            }
        }
    }
    Ok(out)
}

/// A page of FAKKU's games: each card's game (its slug, its name) and,
/// on sale, its price before (crossed out) and now.
fn fakku_sale_page(html: &str) -> Vec<OnSale> {
    let doc = dom_query::Document::from(html);
    let mut out = Vec::new();
    for card in doc.select("div.content-card").iter() {
        let Some(link) = card
            .select("a[href^='/games/']")
            .iter()
            .find_map(|a| a.attr("href").map(|h| h.to_string()))
        else {
            continue;
        };
        let slug = link
            .trim_start_matches("/games/")
            .trim_matches('/')
            .to_owned();
        if slug.is_empty() || slug.contains('/') {
            continue;
        }
        // (Its badge: the price before, crossed out, then now's.)
        let parts: Vec<String> = card
            .select(".js-purchase-product > div")
            .iter()
            .map(|d| d.text().trim().to_owned())
            .collect();
        let crossed = card
            .select(".js-purchase-product > div")
            .iter()
            .position(|d| d.has_class("line-through"));
        let Some(at) = crossed else {
            continue;
        };
        let (Some(was), Some(now)) = (
            dollars_of(&parts[at]),
            parts.get(at + 1).and_then(|t| dollars_of(t)),
        ) else {
            continue;
        };
        let price = Price::of(now, Some(was), None);
        if price.off.is_none() {
            continue;
        }
        let name = card
            .select(&format!("a[href='{link}'][title]"))
            .attr("title")
            .map(|t| t.to_string())
            .unwrap_or_default();
        out.push(OnSale {
            code: slug,
            name,
            price,
        });
    }
    out
}

/// Visual novels on sale at DLsite: its adventure games and digital
/// novels with a discount (DLsite's search: those in English, then the
/// most popular in any language), their prices from its product info (in
/// dollars, by its own conversion).
pub async fn dlsite_sales(http: &reqwest::Client) -> Result<Vec<OnSale>> {
    const SEARCH: &str = "https://www.dlsite.com/maniax/fsr/ajax/=/language/jp/work_type%5B0%5D/ADV/work_type%5B1%5D/DNV/is_discount/1";
    let mut listed: Vec<(String, String)> = Vec::new();
    for (filter, pages) in [("/options%5B0%5D/ENG", 10), ("", 2)] {
        for page in 1..=pages {
            let url = format!("{SEARCH}{filter}/per_page/100/page/{page}/show_type/1/order/trend");
            let v: Value = get(http, &url).await?.json().await?;
            for (id, name) in dlsite_sale_page(v["search_result"].as_str().unwrap_or_default()) {
                if !listed.iter().any(|(i, _)| *i == id) {
                    listed.push((id, name));
                }
            }
            let count = v["page_info"]["count"].as_u64().unwrap_or(0);
            if page * 100 >= count {
                break;
            }
        }
    }
    let mut out = Vec::new();
    for chunk in listed.chunks(100) {
        let ids: Vec<&str> = chunk.iter().map(|(i, _)| i.as_str()).collect();
        let info = format!(
            "https://www.dlsite.com/maniax/product/info/ajax?product_id={}",
            ids.join(",")
        );
        let v: Value = get(http, &info).await?.json().await?;
        for (id, name) in chunk {
            if let Some(price) = dlsite_info_price(&v[id.as_str()])
                && price.off.is_some()
            {
                out.push(OnSale {
                    code: id.clone(),
                    name: name.clone(),
                    price,
                });
            }
        }
    }
    Ok(out)
}

/// DLsite's search's results: each work listed (its number, its name)
/// whose price now is less than its usual one.
fn dlsite_sale_page(html: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for part in html.split("data-product_id=\"").skip(1) {
        let Some((id, rest)) = part.split_once('"') else {
            continue;
        };
        // (Its own element's attributes only.)
        let tag = rest.split('>').next().unwrap_or_default();
        let attr = |name: &str| -> Option<String> {
            let at = tag.find(&format!("{name}=\""))? + name.len() + 2;
            let value = &tag[at..];
            Some(value[..value.find('"')?].to_owned())
        };
        let (Some(price), Some(usual)) = (
            attr("data-price").and_then(|p| p.parse::<u64>().ok()),
            attr("data-official_price").and_then(|p| p.parse::<u64>().ok()),
        ) else {
            continue;
        };
        if price >= usual || out.iter().any(|(i, _)| i == id) {
            continue;
        }
        let name = dom_query::Document::from(attr("data-work_name").unwrap_or_default())
            .select("body")
            .text()
            .trim()
            .to_owned();
        out.push((id.to_owned(), name));
    }
    out
}

/// Johren's games on sale: its two sides' lists of every game, each on
/// one page, with each one's prices (its dollars taken): its 18+ side's
/// (johren.games, where VNDB's links to Johren go) and its all-ages
/// side's (johren.net: other games, laid out the same, their slugs as
/// VNDB's links have them too).
pub async fn johren_sales(http: &reqwest::Client) -> Result<Vec<OnSale>> {
    let mut out: Vec<OnSale> = Vec::new();
    for site in ["www.johren.games", "www.johren.net"] {
        let url = format!(
            "https://{site}/games/download/all-genres/all-tags/all-soft/all-devs/all-pubs/ranking/"
        );
        for s in johren_sale_page(&get(http, &url).await?.text().await?) {
            if !out.iter().any(|o| o.code == s.code) {
                out.push(s);
            }
        }
    }
    Ok(out)
}

/// Johren's list of games: each one's slug, its name and, on sale, its
/// price before ("established"), now and its percent off ("-20%").
fn johren_sale_page(html: &str) -> Vec<OnSale> {
    let doc = dom_query::Document::from(html);
    let mut out: Vec<OnSale> = Vec::new();
    for item in doc.select("li").iter() {
        let Some(href) = item.select("a[href^='/games/download/']").attr("href") else {
            continue;
        };
        let slug = href
            .trim_start_matches("/games/download/")
            .trim_matches('/')
            .to_owned();
        if slug.is_empty() || slug.contains('/') || out.iter().any(|o| o.code == slug) {
            continue;
        }
        let usd =
            |class: &str| dollars_of(&item.select(&format!("{class}[data-currency='USD']")).text());
        let (Some(was), Some(now)) = (
            usd(".application-games-price-established"),
            usd(".application-games-result-price"),
        ) else {
            continue;
        };
        let off = percent_of(&item.select(".application-games-price-discount-rate").text());
        let price = Price::of(now, Some(was), off);
        if price.off.is_some() {
            out.push(OnSale {
                code: slug,
                name: item
                    .select(".application-games-title")
                    .text()
                    .trim()
                    .to_owned(),
                price,
            });
        }
    }
    out
}

/// Gyutto's PC games on sale (its search's "special price" ones, sixty a
/// page, the newest first): in yen.
pub async fn gyutto_sales(http: &reqwest::Client) -> Result<Vec<OnSale>> {
    let mut out: Vec<OnSale> = Vec::new();
    for page in 1..=4 {
        let url = format!(
            "https://gyutto.com/search/search_list.php?mode=search&set_category_flag=1&category_id=6&sub_category_id=_6&search_flag%5B0%5D=2&search_keyword=&pageID={page}"
        );
        let found = gyutto_sale_page(&get(http, &url).await?.text().await?);
        let more = found.len() >= 60;
        for s in found {
            if !out.iter().any(|o| o.code == s.code) {
                out.push(s);
            }
        }
        if !more {
            break;
        }
    }
    Ok(out)
}

/// A page of Gyutto's search: each item's number, its name, and on sale
/// its price before (struck out) and now ("<s>7,480円</s>→5,236円").
fn gyutto_sale_page(html: &str) -> Vec<OnSale> {
    let doc = dom_query::Document::from(html);
    let mut out = Vec::new();
    for item in doc.select("dl.ItemBox").iter() {
        let link = item.select("a[href*='/i/item']");
        let Some(code) = link
            .attr("href")
            .and_then(|h| h.split("/i/item").nth(1).map(digits_of))
            .filter(|c| !c.is_empty())
        else {
            continue;
        };
        let shown = item.select(".DefiPrice");
        let (Some(was), Some(now)) = (
            yen_of(&shown.select("s").text()),
            shown.text().rsplit('→').next().and_then(yen_of),
        ) else {
            continue;
        };
        let price = Price::of(now, Some(was), None).in_currency("JPY");
        if price.off.is_some() {
            out.push(OnSale {
                code,
                name: link
                    .select("img")
                    .attr("alt")
                    .unwrap_or_default()
                    .trim()
                    .to_owned(),
                price,
            });
        }
    }
    out
}

/// Digiket's games on sale (its lists of what's on a limited-time special
/// price, a hundred a page): its commercial games', its doujin adventure
/// games' and visual novels'. In yen.
pub async fn digiket_sales(http: &reqwest::Client) -> Result<Vec<OnSale>> {
    // (Its genres by name, in Shift JIS: アドベンチャーゲーム, ビジュアルノベル.)
    const ADVENTURE: &str = "%83A%83h%83x%83%93%83%60%83%83%81%5B%83Q%81%5B%83%80";
    const NOVEL: &str = "%83r%83W%83%85%83A%83%8B%83m%83x%83%8B";
    let lists = [
        ("game/result/_data/camp=on".to_owned(), 2),
        (format!("a/result/_data/camp=on/genre={ADVENTURE}"), 1),
        (format!("a/result/_data/camp=on/genre={NOVEL}"), 1),
    ];
    let mut out: Vec<OnSale> = Vec::new();
    for (list, pages) in lists {
        for page in 0..pages {
            let url = format!("https://www.digiket.com/{list}/limit=100/page={page}/");
            let found = digiket_sale_page(&get(http, &url).await?.text().await?);
            let more = found.len() >= 100;
            for s in found {
                if !out.iter().any(|o| o.code == s.code) {
                    out.push(s);
                }
            }
            if !more {
                break;
            }
        }
    }
    Ok(out)
}

/// A page of Digiket's lists: each work's number (as VNDB's links have
/// it: "ITM0013980"'s 13980), its name, its price now and before (struck
/// out), its percent off ("50%OFF").
fn digiket_sale_page(html: &str) -> Vec<OnSale> {
    let doc = dom_query::Document::from(html);
    let mut out = Vec::new();
    for item in doc.select("div.item-box").iter() {
        let Some(code) = item
            .select("a[href*='ID=ITM']")
            .attr("href")
            .and_then(|h| h.split("ID=ITM").nth(1).map(digits_of))
            .and_then(|d| d.parse::<u64>().ok())
        else {
            continue;
        };
        let (Some(now), Some(was)) = (
            yen_of(&item.select(".item-price strong").text()),
            yen_of(&item.select(".item_price2 s").text()),
        ) else {
            continue;
        };
        let off = percent_of(&item.select(".item-title_prcent").text());
        let price = Price::of(now, Some(was), off).in_currency("JPY");
        if price.off.is_some() {
            out.push(OnSale {
                code: code.to_string(),
                name: item.select(".item_name a").text().trim().to_owned(),
                price,
            });
        }
    }
    out
}

/// Getchu's games on sale: its special price corner (its own editions,
/// most with its extras), all on one page. In yen.
pub async fn getchu_sales(http: &reqwest::Client) -> Result<Vec<OnSale>> {
    let url = "https://www.getchu.com/sale/special_price.html?limit=150&disp_type=list";
    Ok(getchu_sale_page(&get(http, url).await?.text().await?))
}

/// Getchu's special price corner: each item's number, its name (which
/// says its percent off: "＜特価セール：30％引き＞"), its price now; the
/// price before, from those.
fn getchu_sale_page(html: &str) -> Vec<OnSale> {
    let said = regex::Regex::new(r"特価セール[：:]\s*([0-9]+)\s*[％%]").unwrap();
    let doc = dom_query::Document::from(html);
    let mut out: Vec<OnSale> = Vec::new();
    for row in doc.select("tr").iter() {
        let Some(code) = row
            .select("a[href*='soft.phtml?id=']")
            .attr("href")
            .and_then(|h| h.split("id=").nth(1).map(digits_of))
            .filter(|c| !c.is_empty())
        else {
            continue;
        };
        let name = row.select("dt").text().trim().to_owned();
        let off = said
            .captures(&name)
            .and_then(|c| c[1].parse::<f64>().ok())
            .filter(|o| *o > 0.0 && *o < 100.0);
        let (Some(now), Some(off)) = (
            yen_of(&row.select(".demo_trial_list-price1 label").text()),
            off,
        ) else {
            continue;
        };
        let was = (now as f64 * 100.0 / (100.0 - off)).round() as i64;
        let price = Price::of(now, Some(was), Some(off)).in_currency("JPY");
        if price.off.is_some() && !out.iter().any(|o| o.code == code) {
            out.push(OnSale { code, name, price });
        }
    }
    out
}

/// Game Jolt's visual novels on sale: its most popular ones (its API's
/// list of the games it tags so, a page at a time), those with a sale
/// price (it can't list only those).
pub async fn gamejolt_sales(http: &reqwest::Client) -> Result<Vec<OnSale>> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or_default();
    let mut out = Vec::new();
    for page in 1..=8 {
        let url = format!(
            "https://gamejolt.com/site-api/web/discover/games?section=best&tag=visualnovel&page={page}"
        );
        let v: Value = get(http, &url).await?.json().await?;
        let games = v["payload"]["games"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        out.extend(gamejolt_on_sale(&games, now));
        if (games.len() as u64) < v["payload"]["perPage"].as_u64().unwrap_or(36) {
            break;
        }
    }
    Ok(out)
}

/// Game Jolt's games on sale at `at` (ms): each one's number, its name,
/// its price (cents) before and its sale's ("promotional") now.
fn gamejolt_on_sale(games: &[Value], at: i64) -> Vec<OnSale> {
    let mut out = Vec::new();
    for g in games {
        let Some(id) = g["id"].as_u64() else {
            continue;
        };
        let pricings = g["sellable"]["pricings"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let on = |p: &Value| {
            p["start"].as_i64().is_none_or(|s| s <= at) && p["end"].as_i64().is_none_or(|e| e > at)
        };
        let usual = pricings.iter().find(|p| p["promotional"] != true);
        let sale = pricings.iter().find(|p| p["promotional"] == true && on(p));
        let (Some(was), Some(now)) = (
            usual.and_then(|p| p["amount"].as_i64()),
            sale.and_then(|p| p["amount"].as_i64()),
        ) else {
            continue;
        };
        let price = Price::of(now, Some(was), None);
        if price.off.is_some() {
            out.push(OnSale {
                code: id.to_string(),
                name: g["title"].as_str().unwrap_or_default().to_owned(),
                price,
            });
        }
    }
    out
}

/// MangaGamer's games on sale: its list of what's on sale, twenty a page
/// (its all-ages and 18+ sides' together: the 18+ side's list's address
/// leads to it).
pub async fn mangagamer_sales(http: &reqwest::Client) -> Result<Vec<OnSale>> {
    let mut out: Vec<OnSale> = Vec::new();
    for page in 1..=10 {
        let url = format!("https://www.mangagamer.com/product_list.php?sale=1&page={page}");
        let found = mangagamer_sale_page(&get(http, &url).await?.text().await?);
        let more = found.len() >= 20;
        let before = out.len();
        for s in found {
            if !out.iter().any(|o| o.code == s.code) {
                out.push(s);
            }
        }
        // (Past its last page, its last again: none new.)
        if !more || out.len() == before {
            break;
        }
    }
    Ok(out)
}

/// A page of MangaGamer's list: each product's code (as VNDB's links
/// have it), its name, its price before (struck out) and now, as its own
/// page shows them (see mangagamer_page_price).
fn mangagamer_sale_page(html: &str) -> Vec<OnSale> {
    let doc = dom_query::Document::from(html);
    let mut out: Vec<OnSale> = Vec::new();
    for item in doc.select("a.product[href*='product_code=']").iter() {
        let Some(code) = item
            .attr("href")
            .and_then(|h| h.split("product_code=").nth(1).map(digits_of))
            .filter(|c| !c.is_empty())
        else {
            continue;
        };
        let Some(price) = mangagamer_page_price(&item.select("p[data-msrp]").html()) else {
            continue;
        };
        if price.off.is_some() && !out.iter().any(|o| o.code == code) {
            out.push(OnSale {
                code,
                name: item.select("h3").text().trim().to_owned(),
                price,
            });
        }
    }
    out
}

/// JAST's games on sale: its shop's search of its games, only those
/// discounted (as its "Show only discounted" asks; its channel named, or
/// it finds none), forty-eight a page. In cents.
pub async fn jast_sales(http: &reqwest::Client) -> Result<Vec<OnSale>> {
    let mut out: Vec<OnSale> = Vec::new();
    for page in 1..=10 {
        let url = format!(
            "https://app.jaststore.com/api/v2/shop/es?types=games&page={page}&limit=48&sale=1&state=preview,pre_order,released&localeCode=en_US&channelCode=JASTUSA&currency=USD&zone=USA"
        );
        let v: Value = http
            .get(local(&url))
            .header("Accept", "application/json")
            .timeout(Duration::from_secs(30))
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        for s in jast_sale_page(&v) {
            if !out.iter().any(|o| o.code == s.code) {
                out.push(s);
            }
        }
        if page >= v["pages"].as_u64().unwrap_or(0) {
            break;
        }
    }
    Ok(out)
}

/// A page of JAST's search: each product's code (as VNDB's links have
/// it), its name, its price (cents) before and now and its percent off
/// (its first variant's: as jast_price reads one).
fn jast_sale_page(v: &Value) -> Vec<OnSale> {
    (v["products"].as_array().into_iter().flatten())
        .filter_map(|p| {
            let code = p["code"].as_str().filter(|c| !c.is_empty())?;
            let variant = &p["variants"][0];
            let price = Price::of(
                variant["price"].as_i64()?,
                variant["originalPrice"].as_i64(),
                variant["discount"].as_f64(),
            );
            price.off.is_some().then(|| OnSale {
                code: code.to_owned(),
                name: p["name"].as_str().unwrap_or_default().trim().to_owned(),
                price,
            })
        })
        .collect()
}

/// itch.io's visual novels on sale: its list of the games of that genre
/// on sale, the most popular first, thirty-six a page. In each seller's
/// money.
pub async fn itch_sales(http: &reqwest::Client) -> Result<Vec<OnSale>> {
    let mut out: Vec<OnSale> = Vec::new();
    for page in 1..=10 {
        let url = format!("https://itch.io/games/genre-visual-novel/on-sale?page={page}");
        let (found, listed) = itch_sale_page(&get(http, &url).await?.text().await?);
        for s in found {
            if !out.iter().any(|o| o.code == s.code) {
                out.push(s);
            }
        }
        if listed < 36 {
            break;
        }
    }
    Ok(out)
}

/// A page of itch.io's list: each game's code (as VNDB's links have it:
/// "maker/lamp-street"), its name, its price now and its percent off
/// ("$7.19", "-20%"; its price before worked out from them, as the list
/// doesn't say it; one free for now ("-100%"): without it); and how many
/// games it listed.
fn itch_sale_page(html: &str) -> (Vec<OnSale>, usize) {
    let doc = dom_query::Document::from(html);
    let cells = doc.select("div.game_cell");
    let mut out: Vec<OnSale> = Vec::new();
    for cell in cells.iter() {
        let title = cell.select("a.title");
        let Some(code) = title.attr("href").and_then(|h| super::itch::code_of(&h)) else {
            continue;
        };
        let tag = cell.select(".price_tag.sale");
        let (Some(now), Some(off)) = (
            itch_money(&tag.select(".price_value").text()),
            percent_of(&tag.select(".sale_tag").text()),
        ) else {
            continue;
        };
        let price = if off >= 100.0 {
            Price {
                now: 0,
                off: Some(100),
                ..Price::default()
            }
        } else if off > 0.0 {
            let was = (now.now as f64 * 100.0 / (100.0 - off)).round() as i64;
            Price::of(now.now, Some(was), Some(off))
        } else {
            continue;
        };
        let price = Price {
            currency: now.currency,
            ..price
        };
        if price.off.is_some() && !out.iter().any(|o| o.code == code) {
            out.push(OnSale {
                code,
                name: title.text().trim().to_owned(),
                price,
            });
        }
    }
    (out, cells.length())
}

/// An amount as itch.io's list says it, in the seller's money ("$7.19",
/// "£17.50", "1.46€"); another currency's ("CA$5.00"), none.
fn itch_money(text: &str) -> Option<Price> {
    let text = text.trim();
    let text = match text.strip_suffix('€') {
        Some(amount) => format!("€{amount}"),
        None => text.to_owned(),
    };
    if !text.starts_with(['$', '£', '€', '¥']) {
        return None;
    }
    money_in(&text)
}

/// A string's leading digits ("283653?head01": "283653").
fn digits_of(s: &str) -> String {
    s.chars().take_while(char::is_ascii_digit).collect()
}

/// "7,480円", "￥10,240": the yen.
fn yen_of(s: &str) -> Option<i64> {
    let digits: String = s.chars().filter(char::is_ascii_digit).collect();
    digits.parse().ok()
}

/// "-20%", "50%OFF": the percent.
fn percent_of(s: &str) -> Option<f64> {
    let s = s.trim().trim_start_matches('-');
    s[..s.find('%')?].trim().parse().ok()
}

/// "$14.99" as cents.
fn dollars_of(s: &str) -> Option<i64> {
    let digits: String = s
        .trim()
        .trim_start_matches(['$', 'U', 'S', 'D', ' '])
        .chars()
        .filter(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    let (whole, part) = digits.split_once('.').unwrap_or((&digits, "0"));
    let part = format!("{part:0<2}");
    Some(whole.parse::<i64>().ok()? * 100 + part.get(..2)?.parse::<i64>().ok()?)
}

async fn itch_price(http: &reqwest::Client, url: &str) -> Result<Option<Price>> {
    let data = format!("{}/data.json", url.trim_end_matches('/'));
    let v: Value = get(http, &data).await?.json().await?;
    // (One that's free, or pay what you want from nothing: no price.)
    let Some(now) = v["price"].as_str().and_then(dollars_of) else {
        return Ok(Some(Price::default()));
    };
    let was = v["original_price"].as_str().and_then(dollars_of);
    let off = v["sale"]["rate"].as_f64();
    Ok(Some(Price::of(now, was, off)))
}

async fn dlsite_price(http: &reqwest::Client, url: &str) -> Result<Option<Price>> {
    let id = url
        .split("product_id/")
        .nth(1)
        .and_then(|r| r.split('.').next())
        .context("not a DLsite work's page")?;
    let site = url
        .split("dlsite.com/")
        .nth(1)
        .and_then(|r| r.split('/').next())
        .unwrap_or("home");
    // (A work is listed in one of DLsite's sections, which its link may
    // not say: its link's first, then those its number's kind has.)
    let mut sites = vec![site];
    let more: &[&str] = match id.get(..2) {
        Some("VJ") => &["pro", "soft"],
        Some("BJ") => &["books", "comic"],
        _ => &["maniax", "home", "girls", "bl"],
    };
    sites.extend(more.iter().filter(|s| **s != site));
    let mut found = Value::Null;
    for site in sites {
        let info = format!("https://www.dlsite.com/{site}/product/info/ajax?product_id={id}");
        let Ok(resp) = get(http, &info).await else {
            continue;
        };
        let v: Value = resp.json().await.unwrap_or_default();
        if v[id].is_object() {
            found = v[id].clone();
            break;
        }
    }
    Ok(dlsite_info_price(&found))
}

/// A work's price as DLsite's product info gives it: in dollars, by its
/// own conversion of its yen (now, before a sale, the percent off).
fn dlsite_info_price(w: &Value) -> Option<Price> {
    let (Some(price), Some(usd)) = (w["price"].as_f64(), w["currency_price"]["USD"].as_f64())
    else {
        return None;
    };
    let rate = if price > 0.0 { usd / price } else { 0.0 };
    let now = (usd * 100.0).round() as i64;
    let was = (w["official_price"].as_f64())
        .filter(|o| *o > price)
        .map(|o| (o * rate * 100.0).round() as i64);
    let mut p = Price::of(now, was, w["discount_rate"].as_f64());
    p.about = true;
    Some(p)
}

/// MangaGamer's product page: its all-ages one, else its 18+ one (past its
/// age check, as its own button passes it): its price, on sale its price
/// before (crossed out).
async fn mangagamer_price(http: &reqwest::Client, url: &str) -> Result<Option<Price>> {
    let code = url
        .split("product_code=")
        .nth(1)
        .context("not a MangaGamer page")?;
    let code: String = code.chars().take_while(char::is_ascii_digit).collect();
    for page in [
        format!("https://www.mangagamer.com/detail.php?product_code={code}"),
        format!("https://www.mangagamer.com/r18/detail.php?product_code={code}"),
    ] {
        let Ok(resp) = get(http, &page).await else {
            continue;
        };
        if let Some(p) = mangagamer_page_price(&resp.text().await?) {
            return Ok(Some(p));
        }
    }
    Ok(None)
}

/// A MangaGamer product page's own price (the first, before others').
pub fn mangagamer_page_price(html: &str) -> Option<Price> {
    let sale = regex::Regex::new(
        r"(?is)<del>\s*(?:<font[^>]*>)?\s*\$([0-9.]+)\s*(?:</font>)?\s*</del>\s*<br>\s*(?:<b>)?\s*\$([0-9.]+)",
    )
    .unwrap();
    let plain = regex::Regex::new(r"(?is)<b>\s*\$([0-9.]+)\s*</b>").unwrap();
    let first_sale = sale.captures(html);
    let first_plain = plain.captures(html);
    match (first_sale, first_plain) {
        (Some(s), Some(p)) if p.get(0)?.start() < s.get(0)?.start() => {
            Some(Price::of(dollars_of(&p[1])?, None, None))
        }
        (Some(s), _) => Some(Price::of(dollars_of(&s[2])?, dollars_of(&s[1]), None)),
        (None, Some(p)) => Some(Price::of(dollars_of(&p[1])?, None, None)),
        (None, None) => None,
    }
}

/// Johren's all-ages page for a game (johren.net): its price in dollars.
/// One only on its 18+ side (johren.games): none here, asked there as any
/// store's page is (see prices), with your session.
async fn johren_price(http: &reqwest::Client, url: &str) -> Result<Option<Price>> {
    let path = url
        .split(".games")
        .nth(1)
        .or(url.split(".net").nth(1))
        .context("not a Johren page")?;
    let page = format!("https://www.johren.net{path}");
    let resp = http
        .get(local(&page))
        .timeout(Duration::from_secs(30))
        .send()
        .await?;
    // (Only on its 18+ side: asked there.)
    if !resp.status().is_success() || resp.url().as_str().contains("johren.games") {
        return Ok(None);
    }
    Ok(johren_page_price(&resp.text().await?))
}

/// A Johren page's price: its first money block's dollars (two: on sale,
/// the higher before).
pub fn johren_page_price(html: &str) -> Option<Price> {
    let block = html.split("class=\"money\"").nth(1)?.split("</p>").next()?;
    let usd = regex::Regex::new(r#"data-currency="USD"[^>]*>\s*USD\s*([0-9.,]+)"#).unwrap();
    let mut amounts: Vec<i64> = usd
        .captures_iter(block)
        .filter_map(|c| dollars_of(&c[1].replace(',', "")))
        .collect();
    amounts.dedup();
    match amounts.as_slice() {
        [] => None,
        [one] => Some(Price::of(*one, None, None)),
        many => {
            let now = *many.iter().min()?;
            let was = *many.iter().max()?;
            Some(Price::of(now, Some(was), None))
        }
    }
}

// ── Any store: what its product page gives machines ────────────────────

/// The cookie a store's age check sets once you say you're 18 (its own
/// button's), for its product pages.
fn age_cookie(url: &str) -> Option<&'static str> {
    let host = url::Url::parse(url).ok()?.host_str()?.to_lowercase();
    let on = |d: &str| host == d || host.ends_with(&format!(".{d}"));
    if on("dmm.co.jp") || on("dmm.com") {
        Some("age_check_done=1")
    } else if on("getchu.com") {
        Some("getchu_adalt_flag=getchu.com")
    } else if on("dlsite.com") {
        Some("adultchecked=1")
    } else if on("melonbooks.co.jp") {
        Some("AUTH_ADULT=1")
    } else if on("mangagamer.com") {
        Some("agechk=true")
    } else if on("johren.games") {
        Some("AGE_VERIFY=1")
    } else {
        None
    }
}

/// A store's product page's price, as the page gives it to machines (see
/// price_in): asked as a browser would, with the store's age check's
/// cookie and your session there; an age check in its way, passed as its
/// "Yes" would (see age_gate); a page refused (a bot check's, or any
/// other's), read in a browser, quietly.
async fn page_price(
    http: &reqwest::Client,
    url: &str,
    sessions: &HashMap<String, String>,
) -> Result<Option<Price>> {
    let host = url::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_lowercase))
        .unwrap_or_default();
    let mut jar: Vec<String> = Vec::new();
    jar.extend(age_cookie(url).map(str::to_owned));
    jar.extend(sessions.get(&host).cloned());
    let resp = page_get(http, url, &jar).await?;
    let status = resp.status();
    if status == reqwest::StatusCode::NOT_FOUND || status == reqwest::StatusCode::GONE {
        return Ok(None);
    }
    if !status.is_success() {
        let html = in_browser(url, "page", &jar).await?;
        return Ok(price_in(url, &html));
    }
    let html = resp.text().await?;
    if let Some(p) = price_in(url, &html) {
        return Ok(Some(p));
    }
    // (An age check where its product should be: answered "Yes", and the
    // page asked for again with what that set.)
    if let Some(step) = age_gate(&html, url)
        && let Ok(set) = gate_cookies(&step, &jar).await
    {
        jar.extend(set);
        let again = page_get(http, url, &jar).await?;
        if again.status().is_success()
            && let Some(p) = price_in(url, &again.text().await?)
        {
            return Ok(Some(p));
        }
    }
    // (None in what it sent: a page that puts its price in as it runs,
    // read in the browser, quietly, after the quick ones.)
    let html = in_browser(url, "page", &jar).await?;
    Ok(price_in(url, &html))
}

/// A product page asked for as a browser would, with these cookies.
async fn page_get(http: &reqwest::Client, url: &str, jar: &[String]) -> Result<reqwest::Response> {
    const UA: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/141.0 Safari/537.36";
    let mut req = http
        .get(local(url))
        .header(reqwest::header::USER_AGENT, UA)
        .header("Accept", "text/html,application/xhtml+xml")
        .header("Accept-Language", "en-US,en;q=0.8")
        .timeout(Duration::from_secs(30));
    if !jar.is_empty() {
        req = req.header(reqwest::header::COOKIE, jar.join("; "));
    }
    Ok(req.send().await?)
}

/// A page's price: what it gives machines, else (Johren's, MangaGamer's
/// own pages) what it shows.
fn price_in(url: &str, html: &str) -> Option<Price> {
    structured_price(html)
        .or_else(|| {
            if url.contains("johren.") {
                johren_page_price(html)
            } else if url.contains("mangagamer.com") {
                mangagamer_page_price(html)
            } else {
                None
            }
        })
        .or_else(|| shown_price(html))
}

/// An amount of money in text, and its currency ("$34.99", "USD 12.99",
/// "¥3,980", "3,980円", "€9.99", "£7.50"), in its smallest unit.
fn money_in(text: &str) -> Option<Price> {
    static MONEY: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(
            r"(?:(?P<usd>US\s?\$|\$|USD\s?)\s?(?P<u>[0-9][0-9,]*(?:\.[0-9]{1,2})?))|(?:(?:¥|￥|JPY\s?)\s?(?P<y>[0-9][0-9,]*))|(?:(?P<y2>[0-9][0-9,]*)\s?円)|(?:€\s?(?P<e>[0-9][0-9.,]*))|(?:£\s?(?P<g>[0-9][0-9.,]*))",
        )
        .unwrap()
    });
    let c = MONEY.captures(text)?;
    let (amount, currency) = if let Some(m) = c.name("u") {
        (m.as_str(), "USD")
    } else if let Some(m) = c.name("y").or(c.name("y2")) {
        (m.as_str(), "JPY")
    } else if let Some(m) = c.name("e") {
        (m.as_str(), "EUR")
    } else {
        (c.name("g")?.as_str(), "GBP")
    };
    let now = amount_of(&Value::String(amount.replace(',', "")), currency)?;
    Some(Price::of(now, None, None).in_currency(currency))
}

/// The price a page shows (its last resort: nothing given to machines):
/// the first element named for a price ("price", "Price" in its class or
/// id) holding an amount of money; an amount struck through in it, the
/// price before a sale.
pub fn shown_price(html: &str) -> Option<Price> {
    let doc = dom_query::Document::from(html);
    let named = doc.select(
        r#"[class*="price"], [class*="Price"], [class*="PRICE"], [id*="price"], [id*="Price"]"#,
    );
    for el in named.iter() {
        // (Points and the like aren't money: only amounts with a currency.)
        let struck = el
            .select("del, s, strike, [class*=\"old\"], [class*=\"regular\"], [class*=\"before\"]");
        let was = struck.iter().find_map(|s| money_in(&s.text()));
        let mut text = el.text().to_string();
        for s in struck.iter() {
            text = text.replacen(&*s.text(), " ", 1);
        }
        let Some(now) = money_in(&text) else {
            if let Some(w) = was {
                return Some(w);
            }
            continue;
        };
        let was = was.filter(|w| w.currency == now.currency).map(|w| w.now);
        return Some(
            Price::of(now.now, was, None).in_currency(if now.currency.is_empty() {
                "USD"
            } else {
                &now.currency
            }),
        );
    }
    None
}

/// How an age check's "Yes" is answered: its link followed, or its form
/// sent (with its fields).
#[derive(Debug, PartialEq)]
pub enum GateStep {
    Link(String),
    Form {
        post: bool,
        action: String,
        fields: Vec<(String, String)>,
    },
}

/// An age check's "Yes" on a page (none: it isn't one): on a page that
/// speaks of age or adults, a link or a form's button saying you're of age
/// or to enter ("Yes", "I am 18 or older", "Enter", "はい", "18歳以上"…).
pub fn age_gate(html: &str, url: &str) -> Option<GateStep> {
    let yes = regex::Regex::new(
        r"(?i)^\s*(yes\b.*|enter( the site| site)?|i('m| am)( over| at least)? (18|eighteen|of (legal )?age).*|(i am )?over 18.*|18\+|i agree.*|agree|continue|proceed|はい.*|18歳以上.*|入場.*|enter\s*\(18\+\))\s*$",
    )
    .unwrap();
    let base = url::Url::parse(url).ok()?;
    let doc = dom_query::Document::from(html);
    let words = doc.select("body").text().to_lowercase();
    let about_age = ["18", "age", "adult", "mature", "年齢", "成人", "歳"]
        .iter()
        .any(|w| words.contains(w));
    if !about_age {
        return None;
    }
    // Its form's button.
    for form in doc.select("form").iter() {
        let buttons = form.select(r#"button, input[type="submit"], input[type="button"]"#);
        let Some(button) = buttons.iter().find(|b| {
            let said = b.attr("value").map(|v| v.to_string()).unwrap_or_default();
            yes.is_match(&b.text()) || yes.is_match(&said)
        }) else {
            continue;
        };
        let action = form
            .attr("action")
            .map(|a| a.to_string())
            .unwrap_or_default();
        let action = base.join(&action).ok()?.to_string();
        let post = form
            .attr("method")
            .is_some_and(|m| m.eq_ignore_ascii_case("post"));
        let mut fields: Vec<(String, String)> = Vec::new();
        for input in form.select("input[name]").iter() {
            let kind = input
                .attr("type")
                .map(|t| t.to_lowercase())
                .unwrap_or_default();
            if matches!(kind.as_str(), "submit" | "button" | "image") {
                continue;
            }
            let name = input.attr("name").unwrap_or_default().to_string();
            // (A box to tick: ticked; a choice: its first.)
            if (kind == "checkbox" || kind == "radio") && fields.iter().any(|(n, _)| *n == name) {
                continue;
            }
            let value = match input.attr("value") {
                Some(v) => v.to_string(),
                None if kind == "checkbox" || kind == "radio" => "on".to_owned(),
                None => String::new(),
            };
            fields.push((name, value));
        }
        if let Some(name) = button.attr("name") {
            let value = button
                .attr("value")
                .map(|v| v.to_string())
                .unwrap_or_default();
            fields.push((name.to_string(), value));
        }
        return Some(GateStep::Form {
            post,
            action,
            fields,
        });
    }
    // Its link.
    for a in doc.select("a[href]").iter() {
        let href = a.attr("href").unwrap_or_default().to_string();
        if href.starts_with('#') || href.to_lowercase().starts_with("javascript:") {
            continue;
        }
        let title = a.attr("title").map(|t| t.to_string()).unwrap_or_default();
        if yes.is_match(a.text().trim()) || (!title.is_empty() && yes.is_match(title.trim())) {
            return Some(GateStep::Link(base.join(&href).ok()?.to_string()));
        }
    }
    None
}

/// An age check answered: the cookies it set on the way (each address's,
/// redirects followed by hand).
async fn gate_cookies(step: &GateStep, jar: &[String]) -> Result<Vec<String>> {
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()?;
    let mut got: Vec<String> = Vec::new();
    let (mut req, mut at) = match step {
        GateStep::Link(to) => (client.get(local(to)), to.clone()),
        GateStep::Form {
            post: true,
            action,
            fields,
        } => (client.post(local(action)).form(fields), action.clone()),
        GateStep::Form { action, fields, .. } => {
            (client.get(local(action)).query(fields), action.clone())
        }
    };
    for _ in 0..6 {
        let all: Vec<String> = jar.iter().chain(got.iter()).cloned().collect();
        if !all.is_empty() {
            req = req.header(reqwest::header::COOKIE, all.join("; "));
        }
        let resp = req.timeout(Duration::from_secs(30)).send().await?;
        for c in resp.headers().get_all(reqwest::header::SET_COOKIE) {
            let Some(pair) = c.to_str().ok().and_then(|c| c.split(';').next()) else {
                continue;
            };
            let name = pair.split('=').next().unwrap_or_default().trim().to_owned();
            got.retain(|g| g.split('=').next().unwrap_or_default().trim() != name);
            got.push(pair.trim().to_owned());
        }
        let next = (resp.headers().get(reqwest::header::LOCATION))
            .and_then(|l| l.to_str().ok())
            .and_then(|l| url::Url::parse(&at).ok()?.join(l).ok())
            .map(String::from);
        match next {
            Some(n) if resp.status().is_redirection() => {
                req = client.get(local(&n));
                at = n;
            }
            _ => break,
        }
    }
    Ok(got)
}

/// A page read in a browser for a price: quietly (never shown, and given
/// up on in 20 seconds), with these cookies (the store's age check's, your
/// session there).
async fn in_browser(url: &str, mode: &str, jar: &[String]) -> Result<String> {
    let mut cookies = std::collections::BTreeMap::new();
    if let Ok(u) = url::Url::parse(url)
        && !jar.is_empty()
    {
        cookies.insert(
            format!("{}://{}/", u.scheme(), u.host_str().unwrap_or_default()),
            jar.join("; "),
        );
    }
    let got = crate::web_sign_in::browse(crate::web_sign_in::Browse {
        url: url.to_owned(),
        mode: mode.to_owned(),
        cookies,
        cookie_urls: Vec::new(),
        timeout_secs: 20,
        quiet: true,
        save_to: String::new(),
        script: String::new(),
        to_hosts: Vec::new(),
        site_hosts: Vec::new(),
    })
    .await?;
    if !got.error.is_empty() {
        bail!("its page wasn't readable ({})", got.error);
    }
    Ok(got.html)
}

/// An amount said by a page ("19.99", "3,980", 19.99) in its currency's
/// smallest unit.
fn amount_of(v: &Value, currency: &str) -> Option<i64> {
    let text = match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => return None,
    };
    let clean: String = text
        .chars()
        .filter(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    let places = decimals(currency);
    let (whole, part) = clean.split_once('.').unwrap_or((&clean, ""));
    let whole: i64 = whole.parse().ok()?;
    let part = format!("{part:0<width$}", width = places as usize);
    let part: i64 = if places == 0 {
        0
    } else {
        part.get(..places as usize)?.parse().ok()?
    };
    Some(whole * 10i64.pow(places) + part)
}

/// The price a product page gives machines: its schema.org Product's offer
/// (JSON-LD: price or lowPrice, priceCurrency, a strikethrough or list
/// price before a sale), else its price meta tags (product:price:amount,
/// og:price:amount, a sale_price beside them), else its microdata
/// (itemprop="price"). None: it gives none.
pub fn structured_price(html: &str) -> Option<Price> {
    let doc = dom_query::Document::from(html);
    // JSON-LD.
    for script in doc.select(r#"script[type="application/ld+json"]"#).iter() {
        let Ok(v) = serde_json::from_str::<Value>(script.text().trim()) else {
            continue;
        };
        if let Some(p) = offer_in(&v) {
            return Some(p);
        }
    }
    // Meta tags.
    let meta = |names: &[&str]| -> Option<String> {
        names.iter().find_map(|n| {
            let sel = format!(r#"meta[property="{n}"], meta[name="{n}"], meta[itemprop="{n}"]"#);
            doc.select(&sel).attr("content").map(|c| c.to_string())
        })
    };
    let currency = meta(&[
        "product:price:currency",
        "og:price:currency",
        "priceCurrency",
    ])
    .unwrap_or_else(|| "USD".into())
    .to_uppercase();
    let amount = |names: &[&str]| meta(names).and_then(|a| amount_of(&Value::String(a), &currency));
    let price = amount(&["product:price:amount", "og:price:amount"]);
    let sale = amount(&["product:sale_price:amount"]);
    match (sale, price) {
        (Some(now), was) => return Some(Price::of(now, was, None).in_currency(&currency)),
        (None, Some(now)) => return Some(Price::of(now, None, None).in_currency(&currency)),
        _ => {}
    }
    // Microdata.
    let item = doc.select(r#"[itemprop="price"]"#);
    let said = item.attr("content").map(|c| c.to_string()).or_else(|| {
        let t = item.text().to_string();
        (!t.trim().is_empty()).then_some(t)
    })?;
    let currency = (doc.select(r#"[itemprop="priceCurrency"]"#).attr("content"))
        .map(|c| c.to_uppercase())
        .unwrap_or_else(|| "USD".into());
    let now = amount_of(&Value::String(said), &currency)?;
    Some(Price::of(now, None, None).in_currency(&currency))
}

/// The first schema.org offer in a JSON-LD value (a Product's offers, an
/// @graph's, a list's).
fn offer_in(v: &Value) -> Option<Price> {
    match v {
        Value::Array(all) => all.iter().find_map(offer_in),
        Value::Object(o) => {
            let kind = o.get("@type").map(|t| t.to_string()).unwrap_or_default();
            if kind.contains("Offer") {
                let currency = (o.get("priceCurrency").and_then(Value::as_str))
                    .or_else(|| o.get("priceSpecification")?.get("priceCurrency")?.as_str())
                    .unwrap_or("USD")
                    .to_uppercase();
                let now = (o.get("price"))
                    .or(o.get("lowPrice"))
                    .and_then(|p| amount_of(p, &currency))
                    .or_else(|| {
                        let spec = o.get("priceSpecification")?;
                        let spec = spec.as_array().and_then(|a| a.first()).unwrap_or(spec);
                        amount_of(spec.get("price")?, &currency)
                    })?;
                // (Before a sale: a strikethrough or list price.)
                let was = (o.get("priceSpecification").into_iter())
                    .flat_map(|s| s.as_array().cloned().unwrap_or_else(|| vec![s.clone()]))
                    .find(|s| {
                        let t = s
                            .get("priceType")
                            .map(|t| t.to_string())
                            .unwrap_or_default();
                        t.contains("Strikethrough") || t.contains("ListPrice")
                    })
                    .and_then(|s| amount_of(s.get("price")?, &currency));
                return Some(Price::of(now, was, None).in_currency(&currency));
            }
            for key in ["offers", "@graph", "mainEntity"] {
                if let Some(p) = o.get(key).and_then(offer_in) {
                    return Some(p);
                }
            }
            None
        }
        _ => None,
    }
}

// ── Denpasoft ───────────────────────────────────────────────────────────

/// Denpasoft's price for a product (its page's slug), from WooCommerce's
/// Store API (its price now and before a sale), read in a browser; that
/// API off, by what its product page gives machines.
async fn denpasoft_price(url: &str) -> Result<Option<Price>> {
    let slug = url
        .split("/product/")
        .nth(1)
        .and_then(|r| r.split(['/', '?', '#']).next())
        .filter(|s| !s.is_empty())
        .context("not a Denpasoft product's page")?;
    let api = format!("https://denpasoft.com/wp-json/wc/store/v1/products?slug={slug}");
    if let Ok(html) = in_browser(&api, "page", &[]).await
        && let Some(p) = store_api_price(&html)
    {
        return Ok(Some(p));
    }
    let html = in_browser(url, "page", &[]).await?;
    Ok(structured_price(&html))
}

/// A WooCommerce Store API answer's first product's price (as a browser
/// shows the JSON: its text), in its currency's smallest unit.
pub fn store_api_price(html: &str) -> Option<Price> {
    let v = json_of_page(html)?;
    let product = v.as_array().and_then(|a| a.first()).unwrap_or(&v);
    store_api_product_price(product)
}

/// A Store API product's price (its "prices": in its currency's minor
/// unit, now and its regular one).
fn store_api_product_price(product: &Value) -> Option<Price> {
    let prices = product.get("prices")?;
    let number = |k: &str| -> Option<i64> {
        match prices.get(k)? {
            Value::String(s) if !s.is_empty() => s.parse().ok(),
            Value::Number(n) => n.as_i64(),
            _ => None,
        }
    };
    let now = number("price")?;
    let was = number("regular_price");
    let currency = prices
        .get("currency_code")
        .and_then(Value::as_str)
        .unwrap_or("USD");
    // (In its minor unit already; a currency of other places, as said.)
    let unit = prices
        .get("currency_minor_unit")
        .and_then(Value::as_u64)
        .unwrap_or(2) as u32;
    let fit = |n: i64| -> i64 {
        let want = decimals(&currency.to_uppercase());
        if unit > want {
            n / 10i64.pow(unit - want)
        } else {
            n * 10i64.pow(want - unit)
        }
    };
    Some(Price::of(fit(now), was.map(fit), None).in_currency(currency))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock_http::{Resp, mock};

    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            *BASE.lock().unwrap() = None;
        }
    }

    /// Steam's search's specials (a page of its results) and GOG's
    /// catalogue's discounted products, as each gives them.
    #[test]
    fn sales_read() {
        let html = r#"<a href="https://store.steampowered.com/app/700/Lamp_Street/" data-ds-appid="700" data-ds-itemkey="App_700" class="search_result_row">
            <span class="title">Lamp Street</span>
            <div class="discount_block search_discount_block" data-price-final="1619" data-discount="10">
              <div class="discount_pct">-10%</div>
              <div class="discount_prices"><div class="discount_original_price">$17.99</div><div class="discount_final_price">$16.19</div></div>
            </div></a>
          <a href="https://store.steampowered.com/sub/9/" data-ds-packageid="9" data-ds-appid="701,702" class="search_result_row">
            <div class="discount_pct">-50%</div><div class="discount_original_price">$20.00</div><div class="discount_final_price">$10.00</div></a>
          <a href="https://store.steampowered.com/app/703/Night_Tide/" data-ds-appid="703" class="search_result_row">
            <div class="discount_block no_discount"><div class="discount_prices"><div class="discount_final_price">$9.99</div></div></div></a>"#;
        let page = steam_sale_page(html);
        assert_eq!(page.len(), 1, "an app's, on sale: {page:?}");
        assert_eq!(page[0].0, "700");
        assert_eq!(page[0].1, Price::of(1619, Some(1799), Some(10.0)));
        let gog = serde_json::json!({"pages": 1, "products": [
            {"slug": "lamp_street", "price": {"final": "$0.49", "base": "$9.99", "discount": "-95%",
              "finalMoney": {"amount": "0.49", "currency": "USD"}, "baseMoney": {"amount": "9.99", "currency": "USD"}}},
            {"slug": "night_tide", "price": {"discount": null,
              "finalMoney": {"amount": "5.99"}, "baseMoney": {"amount": "5.99"}}}]});
        let page = gog_sale_page(&gog);
        assert_eq!(
            page,
            vec![(
                "lamp_street".to_owned(),
                Price::of(49, Some(999), Some(95.0))
            )]
        );
    }

    /// The other stores' lists of what's on sale, as each gives them:
    /// only those on sale kept, with their code there and price.
    #[test]
    fn store_sales_read() {
        let nutaku = r#"<div class="games-list"><div class="card-game "><a href="https://www.nutaku.net/games/lamp-street/" class="card flx-column" data-projectId="1">
            <img alt="Lamp Street" /><span class="container"><span class="general-title">Lamp Street</span>
            <span class="flx"><span class="price fnt-medium col-green"> $ 16.99 <span class="old-price">$ 25.00</span></span></span></span>
            <span class="discount-tag flx-c"><span class="text txt-up"><span>32%&nbsp;</span><span>off</span></span></span></a></div>
            <div class="card-game "><a href="https://www.nutaku.net/games/night-tide/" class="card flx-column">
            <span class="general-title">Night Tide</span><span class="price"> $ 9.99 </span></a></div></div>"#;
        assert_eq!(
            nutaku_sale_page(nutaku),
            vec![OnSale {
                code: "lamp-street".into(),
                name: "Lamp Street".into(),
                price: Price::of(1699, Some(2500), Some(32.0)),
            }]
        );
        let fakku = r#"<div class="grid-container js-filter-content">
            <div id="content-1" class="content-card col-games group relative h-min">
              <div class="squircle"><a href="/games/lamp-street-english"><div class="absolute">On Sale</div><img alt="Lamp Street" /></a>
                <div class="rounded-md group/price-badge"><div class="js-purchase-product flex" data-variants="1">
                  <div class="flex-1 self-center text-white/70 line-through lg:text-sm">
                    $16.99</div>
                  <div class="flex-1 self-center text-white lg:text-sm">
                    $1.36</div>
                  <div class="ml-[2px] flex h-9 w-9"><svg class="icon-cart-add"></svg></div></div></div></div>
              <div class="mt-3 flex"><a class="truncate" href="/games/lamp-street-english" title="Lamp Street">Lamp Street</a></div>
            </div>
            <div id="content-2" class="content-card col-games">
              <a href="/games/night-tide-english"><img alt="Night Tide" /></a>
              <div class="js-purchase-product flex"><div class="flex-1 text-white">$9.99</div><div class="ml-[2px]"></div></div>
              <a href="/games/night-tide-english" title="Night Tide">Night Tide</a>
            </div></div>"#;
        assert_eq!(
            fakku_sale_page(fakku),
            vec![OnSale {
                code: "lamp-street-english".into(),
                name: "Lamp Street".into(),
                price: Price::of(136, Some(1699), None),
            }]
        );
        let dlsite = r#"<tr data-component="search-result-item" data-list_item_product_id="VJ01000001">
            <div hidden class="ga4_event_item_VJ01000001"data-product_id="VJ01000001"data-work_name="Lamp Street &amp; Friends"data-maker_id="VG1"data-work_type="ADV"data-price="825"data-official_price="1650"></div>
            <a data-component="search-result-title-link" href="https://www.dlsite.com/maniax/work/=/product_id/VJ01000001.html">Lamp Street</a></tr>
            <tr><div hidden data-product_id="RJ01000002"data-work_name="Night Tide"data-price="1800"data-official_price="1800"></div>
            <span data-product_id="RJ01000002">favourite</span></tr>"#;
        assert_eq!(
            dlsite_sale_page(dlsite),
            vec![("VJ01000001".to_owned(), "Lamp Street & Friends".to_owned())]
        );
        let info = serde_json::json!({"price": 825, "official_price": 1650, "discount_rate": 50,
                                      "currency_price": {"USD": 5.14}});
        let p = dlsite_info_price(&info).unwrap();
        assert_eq!(
            (p.now, p.was, p.off, p.about),
            (514, Some(1028), Some(50), true)
        );
        // (WooCommerce's Store API: as answered, and as a browser shows it.)
        let api = r#"[{"name":"Lamp Street &#8211; Deluxe","slug":"lamp-street","on_sale":true,
            "prices":{"price":"3599","regular_price":"3999","sale_price":"3599","currency_code":"USD","currency_minor_unit":2}},
            {"name":"Night Tide","slug":"night-tide","on_sale":false,
            "prices":{"price":"999","regular_price":"999","currency_code":"USD","currency_minor_unit":2}}]"#;
        let want = vec![OnSale {
            code: "lamp-street".into(),
            name: "Lamp Street – Deluxe".into(),
            price: Price::of(3599, Some(3999), None),
        }];
        assert_eq!(store_api_sales(api), Some((want.clone(), 2)));
        let shown = format!(
            "<html><body><pre>{}</pre></body></html>",
            api.replace('&', "&amp;")
        );
        assert_eq!(store_api_sales(&shown), Some((want, 2)));
        assert_eq!(
            store_api_sales("<html><body>Just a moment...</body></html>"),
            None
        );
    }

    /// The other stores' lists of what's on sale, as each lays them out:
    /// each game's code there (as VNDB's links have it), its name, its
    /// price before and now (in yen at Japan's stores); those not on sale
    /// left out.
    #[test]
    fn more_store_sales_read() {
        let johren = r#"<ul class="application-games-list">
            <li><a href="/games/download/lampstreet-ja/"><div class="application-games-info">
              <p class="application-games-title">Lamp Street</p>
              <p class="application-games-detail"><span class="application-games-price is-premium">
                <span class="application-games-price-discount-rate">-20%</span>
                <span class="application-games-price-established js-game-list-price" data-currency="USD" style="display: none">USD 14.99</span>
                <span class="application-games-price-established js-game-list-price" data-currency="JPY" style="display: none">JPY 1,573</span>
                <span class="application-games-result-price is-discount-rate js-game-list-price" data-currency="USD" style="display: none">USD 11.99</span>
                <span class="application-games-result-price is-discount-rate js-game-list-price" data-currency="JPY" style="display: none">JPY 1,258</span>
              </span></p></div></a></li>
            <li><a href="/games/download/nighttide-en-zh/"><p class="application-games-title">Night Tide</p>
              <span class="application-games-result-price js-game-list-price" data-currency="USD">USD 19.99</span></a></li>
            <li><a href="/games/download/all-genres/all-tags/">All</a></li></ul>"#;
        let got = johren_sale_page(johren);
        assert_eq!(got.len(), 1);
        assert_eq!(
            (got[0].code.as_str(), got[0].name.as_str()),
            ("lampstreet-ja", "Lamp Street")
        );
        assert_eq!(
            (got[0].price.now, got[0].price.was, got[0].price.off),
            (1199, Some(1499), Some(20))
        );

        let gyutto = r#"<ul class="ListBox"><li><dl class="ItemBox"><dd class="DefiPhotoName">
            <a href="https://gyutto.com/i/item283653"><span><img src="/x.jpg" alt="Lamp Street" /></span>Lamp Str...</a></dd>
            <dd class="DefiPrice"><s>7,480円</s>→5,236円</dd></dl></li>
            <li><dl class="ItemBox"><dd class="DefiPhotoName"><a href="https://gyutto.com/i/item1"><img alt="Night Tide" /></a></dd>
            <dd class="DefiPrice">3,850円</dd></dl></li></ul>"#;
        let got = gyutto_sale_page(gyutto);
        assert_eq!(got.len(), 1);
        assert_eq!(
            (got[0].code.as_str(), got[0].name.as_str()),
            ("283653", "Lamp Street")
        );
        let p = &got[0].price;
        assert_eq!(
            (p.now, p.was, p.off, p.currency.as_str()),
            (5236, Some(7480), Some(30), "JPY")
        );

        let digiket = r#"<div class="item-box"><span class="item-thum"><a href="/work/show/_data/ID=ITM0326722/"><img alt="x"></a></span>
            <dl><dt class="item-discount_bk"><span class="item-title_prcent">50%OFF</span></dt>
            <dt class="item-price"><strong>4620円</strong><span class="point_back">ポイント15％</span></dt>
            <dt class="item_price2"><s>9240円</s></dt>
            <dt class="item_name"><a href="/work/show/_data/ID=ITM0326722/">Lamp Street</a></dt></dl></div>
            <div class="item-box"><a href="/work/show/_data/ID=ITM0000007/">x</a><dl>
            <dt class="item-price"><strong>990円</strong></dt><dt class="item_name"><a>Night Tide</a></dt></dl></div>"#;
        let got = digiket_sale_page(digiket);
        assert_eq!(got.len(), 1);
        assert_eq!(
            (got[0].code.as_str(), got[0].name.as_str()),
            ("326722", "Lamp Street")
        );
        let p = &got[0].price;
        assert_eq!(
            (p.now, p.was, p.off, p.currency.as_str()),
            (4620, Some(9240), Some(50), "JPY")
        );

        let getchu = r#"<table><tbody><tr class="even"><td><a href="http://www.getchu.com/soft.phtml?id=1306030"><img></a>
            <dl><a href="http://www.getchu.com/soft.phtml?id=1306030"><dt>Lamp Street 通常版 ＜特価セール：30％引き＞</dt></a>
            <dd><span class="demo_trial_list-price1">特典付き：<label>￥10,240</label></span></dd></dl></td><td>2025/02/28</td></tr>
            <tr><td><a href="http://www.getchu.com/soft.phtml?id=9"><dt>Night Tide</dt></a>
            <span class="demo_trial_list-price1"><label>￥8,800</label></span></td></tr></tbody></table>"#;
        let got = getchu_sale_page(getchu);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].code, "1306030");
        assert!(got[0].name.starts_with("Lamp Street"));
        let p = &got[0].price;
        assert_eq!(
            (p.now, p.was, p.off, p.currency.as_str()),
            (10240, Some(14629), Some(30), "JPY")
        );

        let games = serde_json::json!([
            {"id": 50813, "title": "Lamp Street", "sellable": {"type": "paid", "pricings": [
                {"amount": 999, "promotional": false}, {"amount": 499, "promotional": true, "start": 1000, "end": 3000}]}},
            {"id": 7, "title": "Night Tide", "sellable": {"type": "paid", "pricings": [
                {"amount": 999, "promotional": false}, {"amount": 499, "promotional": true, "start": 5000}]}},
            {"id": 8, "title": "Paper Lantern", "sellable": {"type": "free", "pricings": []}},
            {"id": 9, "title": "Quiet Harbor", "sellable": null}]);
        let got = gamejolt_on_sale(games.as_array().unwrap(), 2000);
        assert_eq!(got.len(), 1, "a sale not yet begun, a free game: none");
        assert_eq!(
            (got[0].code.as_str(), got[0].name.as_str()),
            ("50813", "Lamp Street")
        );
        assert_eq!(
            (got[0].price.now, got[0].price.was, got[0].price.off),
            (499, Some(999), Some(50))
        );
    }

    /// MangaGamer's, JAST's and itch.io's lists of what's on sale, as each
    /// gives them: each game's code there (as VNDB's links have it), its
    /// name, its price; those not on sale left out. (Johren's all-ages
    /// list is laid out as its 18+ one: see more_store_sales_read.)
    #[test]
    fn english_store_sales_read() {
        // (Its list's products, each also in a comment, left there.)
        let mangagamer = r#"<section id="results" data-view="list" style="margin-top: 0px;">
            <!--
            <a data-nsfw="no" data-price="15.96" href="detail.php?goods_type=1&product_code=1234" data-sale="no" class="product">
            -->
            <a data-nsfw="no" data-price="15.96" href="detail.php?goods_type=1&product_code=1234" data-sale="no" data-format="digital" data-rating="adult" class="product">
            <header><div style="display:flex"><div class="pic"><img src="/user_data/x.jpg"></div>
              <div><h3 style="margin-left:10px">Lamp Street (download)<small></small></h3>
              <footer style="margin-left:10px"><span class="format">Digital</span><span class="release"><time datetime="Dec 3, 2026">Dec 3, 2026</time></span></footer></div></div></header>
            <p data-msrp="15.96" data-discount="0"><del>$19.95</del><br>$15.96</p>
            </a><br />
            <a data-price="9.95" href="detail.php?goods_type=1&product_code=77" class="product"><header><h3>Night Tide</h3></header>
            <p data-msrp="9.95" data-discount="0"><b>$9.95</b></p></a><br />
            </section>"#;
        let got = mangagamer_sale_page(mangagamer);
        assert_eq!(got.len(), 1, "{got:?}");
        assert_eq!(
            (got[0].code.as_str(), got[0].name.as_str()),
            ("1234", "Lamp Street (download)")
        );
        assert_eq!(
            (got[0].price.now, got[0].price.was, got[0].price.off),
            (1596, Some(1995), Some(20))
        );

        let jast = serde_json::json!({"products": [
            {"code": "lamp001", "name": "Lamp Street", "state": "released",
             "variants": [{"code": "lamp001", "price": 1599, "originalPrice": 1999, "discount": 20.01, "promotionEndsAt": null}]},
            {"code": "tide002", "name": "Night Tide", "state": "pre_order",
             "variants": [{"code": "tide002", "price": 1199, "originalPrice": 1199, "discount": 0.0}]},
            {"code": "paper003", "name": "Paper Lantern", "variants": []}],
            "total": 3, "pages": 1});
        assert_eq!(
            jast_sale_page(&jast),
            vec![OnSale {
                code: "lamp001".into(),
                name: "Lamp Street".into(),
                price: Price::of(1599, Some(1999), Some(20.01)),
            }]
        );

        let cell = |id: u32, url: &str, name: &str, tag: &str| {
            format!(
                r#"<div data-game_id="{id}" dir="auto" class="game_cell has_cover lazy_images"><div class="game_thumb"><a class="thumb_link game_link" href="{url}"><img/></a></div>
                <div class="game_cell_data"><div class="game_title"><a class="title game_link" data-label="game:{id}:title" href="{url}">{name}</a>{tag}</div>
                <div class="game_author"><a href="https://example.itch.io">Someone</a></div><div class="game_genre">Visual Novel</div></div></div>"#
            )
        };
        let sale = |price: &str, off: &str| {
            format!(
                r#"<a title="Pay {price} or more for this game" class="price_tag meta_tag sale" href="/s/1/a-sale"><div class="price_value">{price}</div><div class="sale_tag">{off}</div></a>"#
            )
        };
        let itch = format!(
            r#"<div class="game_grid_widget base_widget browse_game_grid">{}{}{}{}{}</div>"#,
            cell(
                1,
                "https://lampworks.itch.io/lamp-street",
                "Lamp Street",
                &sale("$7.19", "-20%")
            ),
            cell(
                2,
                "https://tidehouse.itch.io/night-tide",
                "Night Tide",
                &sale("$0", "-100%")
            ),
            cell(
                3,
                "https://paperworks.itch.io/paper-lantern",
                "Paper Lantern",
                &sale("1.46€", "-51%")
            ),
            cell(
                4,
                "https://harborsoft.itch.io/quiet-harbor",
                "Quiet Harbor",
                &sale("CA$5.00", "-50%")
            ),
            cell(
                5,
                "https://lampworks.itch.io/lamp-street-2",
                "Lamp Street 2",
                ""
            ),
        );
        let (got, listed) = itch_sale_page(&itch);
        assert_eq!(listed, 5);
        let free = Price {
            now: 0,
            off: Some(100),
            ..Price::default()
        };
        let on_sale = |code: &str, name: &str, price: Price| OnSale {
            code: code.into(),
            name: name.into(),
            price,
        };
        assert_eq!(
            got,
            [
                on_sale(
                    "lampworks/lamp-street",
                    "Lamp Street",
                    Price::of(719, Some(899), Some(20.0))
                ),
                on_sale("tidehouse/night-tide", "Night Tide", free),
                on_sale(
                    "paperworks/paper-lantern",
                    "Paper Lantern",
                    Price::of(146, Some(298), Some(51.0)).in_currency("EUR")
                ),
            ],
            "free for now: no price before; another currency's sign: left out; not on sale: left out"
        );
        assert_eq!(got[1].price.now_said(), "Free");
    }

    /// The stores' own lists of what's on sale, asked for real (those a
    /// browser needn't read).
    #[tokio::test]
    #[ignore = "asks the stores"]
    async fn store_sales_asked() {
        let http = reqwest::Client::builder()
            .user_agent("Mozilla/5.0 (X11; Linux x86_64) Chrome/141.0 Safari/537.36")
            .build()
            .unwrap();
        let dlsite = dlsite_sales(&http).await.unwrap();
        let nutaku = nutaku_sales(&http).await.unwrap();
        let fakku = fakku_sales(&http).await.unwrap();
        let sekai = woocommerce_sales(&http, "https://sekaiproject.com").await;
        let johren = johren_sales(&http).await.unwrap();
        let gyutto = gyutto_sales(&http).await.unwrap();
        let digiket = digiket_sales(&http).await.unwrap();
        let getchu = getchu_sales(&http).await.unwrap();
        // (Few of its visual novels are ever on sale: none is no fault.)
        let gamejolt = gamejolt_sales(&http).await.unwrap();
        let mangagamer = mangagamer_sales(&http).await.unwrap();
        // (Between its sales, none is no fault either.)
        let jast = jast_sales(&http).await.unwrap();
        let itch = itch_sales(&http).await.unwrap();
        eprintln!(
            "DLsite {}, Nutaku {}, FAKKU {}, Sekai Project {:?}, Johren {}, Gyutto {}, Digiket {}, Getchu {}, Game Jolt {}, MangaGamer {}, JAST {}, itch.io {}",
            dlsite.len(),
            nutaku.len(),
            fakku.len(),
            sekai.as_ref().map(Vec::len),
            johren.len(),
            gyutto.len(),
            digiket.len(),
            getchu.len(),
            gamejolt.len(),
            mangagamer.len(),
            jast.len(),
            itch.len()
        );
        for list in [
            &dlsite,
            &nutaku,
            &fakku,
            &johren,
            &gyutto,
            &digiket,
            &getchu,
            &mangagamer,
            &itch,
        ] {
            assert!(!list.is_empty());
        }
        for list in [
            &dlsite,
            &nutaku,
            &fakku,
            &johren,
            &gyutto,
            &digiket,
            &getchu,
            &gamejolt,
            &mangagamer,
            &jast,
            &itch,
        ] {
            assert!(
                list.iter()
                    .all(|s| s.price.off.is_some() && !s.code.is_empty())
            );
        }
    }

    #[test]
    fn prices_said() {
        let sale = Price::of(449, Some(1499), Some(70.0));
        assert_eq!(sale.now_said(), "$4.49");
        assert_eq!(sale.sale_said(), Some(("$14.99".into(), "-70%".into())));
        let computed = Price::of(539, Some(599), None);
        assert_eq!(computed.off, Some(10));
        assert_eq!(Price::of(1499, Some(1499), Some(0.0)).sale_said(), None);
        assert_eq!(Price::default().now_said(), "Free");
        assert_eq!(dollars_of("$14.95"), Some(1495));
        assert_eq!(dollars_of("USD 9.9"), Some(990));
        assert_eq!(cents_of("1999 USD"), Some(1999));
    }

    #[test]
    fn prices_from_pages() {
        let mg = r##"<td><font color="#FF0000"><del><font size="2">$14.95</font></del><br><b>$4.48</b></font></td>
            <p data-msrp="22.46"><del><font size="2">$29.95</font></del><br>$22.46</p>"##;
        let p = mangagamer_page_price(mg).unwrap();
        assert_eq!((p.now, p.was, p.off), (448, Some(1495), Some(70)));
        let plain = r#"<td><b>$19.95</b></td><p data-msrp="8.98"><del>$29.95</del><br>$8.98</p>"#;
        assert_eq!(mangagamer_page_price(plain).unwrap().was, None);
        let jo = r#"<p class="money"> <span class="js-game-detail-price" data-currency="USD" style="display: none">USD 46.34</span>
            <span class="js-game-detail-price" data-currency="JPY">JPY 4,865</span></p>
            <p class="money"><span data-currency="USD">USD 9.99</span></p>"#;
        assert_eq!(johren_page_price(jo).unwrap().now, 4634);
    }

    /// Each store's price, as it answers.
    #[test]
    fn prices_from_the_stores() {
        let _net = crate::mock_http::mocked();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let server = rt.block_on(mock(|req| {
            let path = req.target.split('?').next().unwrap().to_owned();
            match path.as_str() {
                "/store.steampowered.com/api/appdetails" => {
                    assert!(req.target.contains("appids=500140,77") && req.target.contains("cc=us"));
                    Resp::html(200, r#"{"500140":{"success":true,"data":{"price_overview":{"initial":1999,"final":999,"discount_percent":50}}},
                        "77":{"success":true,"data":[]}}"#)
                }
                "/api.gog.com/products/1207/prices" => Resp::html(200, r#"{"_embedded":{"prices":[
                    {"currency":{"code":"EUR"},"basePrice":"1899 EUR","finalPrice":"1899 EUR"},
                    {"currency":{"code":"USD"},"basePrice":"1999 USD","finalPrice":"1399 USD"}]}}"#),
                "/app.jaststore.com/api/v2/shop/products/lamp001" => {
                    Resp::html(200, r#"{"variants":[{"price":539,"originalPrice":599,"discount":10.02}]}"#)
                }
                "/lantern.itch.io/lamp/data.json" => {
                    Resp::html(200, r#"{"price":"$7.49","original_price":"$14.99","sale":{"rate":50}}"#)
                }
                "/www.dlsite.com/home/product/info/ajax" => Resp::html(200, r#"{"RJ01207":{"price":550,"official_price":1100,
                    "discount_rate":50,"currency_price":{"USD":3.45,"JPY":550}}}"#),
                other => panic!("unexpected {other}"),
            }
        }));
        *BASE.lock().unwrap() = Some(server);
        let _reset = Reset;
        let http = reqwest::Client::new();
        let page = |store: &str, url: &str| Page {
            store: store.into(),
            url: url.into(),
        };
        let pages = [
            page("Steam", "https://store.steampowered.com/app/500140/"),
            page("Steam", "https://store.steampowered.com/app/77/"),
            page("GOG", "https://www.gog.com/en/game/lamp_street"),
            page(
                "JAST Store",
                "https://jaststore.com/games/lamp001/lamp-street",
            ),
            page("Itch.io", "https://lantern.itch.io/lamp"),
            page(
                "DLsite",
                "https://www.dlsite.com/home/work/=/product_id/RJ01207.html",
            ),
        ];
        let gog_ids = [("https://www.gog.com/en/game/lamp_street".to_owned(), 1207)].into();
        let got = rt.block_on(prices(&http, &pages, &gog_ids, &HashMap::new()));
        let price = |url: &str| got[url].clone().unwrap();
        let steam = price("https://store.steampowered.com/app/500140/").unwrap();
        assert_eq!(
            (steam.now, steam.was, steam.off),
            (999, Some(1999), Some(50))
        );
        assert_eq!(
            price("https://store.steampowered.com/app/77/"),
            None,
            "not sold"
        );
        let gog = price("https://www.gog.com/en/game/lamp_street").unwrap();
        assert_eq!((gog.now, gog.off), (1399, Some(30)));
        let jast = price("https://jaststore.com/games/lamp001/lamp-street").unwrap();
        assert_eq!((jast.now, jast.was, jast.off), (539, Some(599), Some(10)));
        let itch = price("https://lantern.itch.io/lamp").unwrap();
        assert_eq!((itch.now, itch.off), (749, Some(50)));
        let dl = price("https://www.dlsite.com/home/work/=/product_id/RJ01207.html").unwrap();
        assert_eq!((dl.now, dl.was, dl.about), (345, Some(690), true));
        assert_eq!(dl.now_said(), "≈ $3.45");
    }
    /// Money said in its own currency: dollars, yen (no cents, thousands
    /// set apart), euros, another's code.
    #[test]
    fn money_said() {
        assert_eq!(money(1499, ""), "$14.99");
        assert_eq!(money(3980, "JPY"), "¥3,980");
        assert_eq!(money(398000, "JPY"), "¥398,000");
        assert_eq!(money(999, "EUR"), "€9.99");
        assert_eq!(money(1250, "CHF"), "12.50 CHF");
        let yen = Price::of(2980, Some(3980), None).in_currency("jpy");
        assert_eq!(
            (yen.now_said(), yen.sale_said()),
            (
                "¥2,980".to_owned(),
                Some(("¥3,980".to_owned(), "-25%".to_owned()))
            )
        );
        assert_eq!(Price::of(500, None, None).in_currency("USD").currency, "");
    }

    /// What a product page gives machines: a schema.org Product's offer
    /// (on sale, its strikethrough price before), one in an @graph, price
    /// meta tags (yen; a sale price beside them), microdata; and none.
    #[test]
    fn prices_pages_give_machines() {
        let ld = r#"<html><head><script type="application/ld+json">
          {"@context":"https://schema.org","@type":"Product","name":"Lamp Street",
           "offers":{"@type":"Offer","price":"14.99","priceCurrency":"USD",
             "priceSpecification":[{"@type":"UnitPriceSpecification","price":"14.99"},
               {"@type":"UnitPriceSpecification","priceType":"https://schema.org/StrikethroughPrice","price":"29.98"}]}}
        </script></head><body>Lamp Street</body></html>"#;
        let p = structured_price(ld).unwrap();
        assert_eq!(
            (p.now, p.was, p.off, p.currency.as_str()),
            (1499, Some(2998), Some(50), "")
        );
        let graph = r#"<script type="application/ld+json">{"@graph":[{"@type":"WebPage"},
          {"@type":"Product","offers":[{"@type":"Offer","price":12,"priceCurrency":"EUR"}]}]}</script>"#;
        assert_eq!(structured_price(graph).unwrap().now_said(), "€12.00");
        let meta = r#"<meta property="og:price:amount" content="3,980"><meta property="og:price:currency" content="JPY">
          <meta property="product:sale_price:amount" content="1,990">"#;
        let p = structured_price(meta).unwrap();
        assert_eq!(
            (p.now, p.was, p.off, p.now_said()),
            (1990, Some(3980), Some(50), "¥1,990".to_owned())
        );
        let micro = r#"<span itemprop="price" content="9.99">$9.99</span><meta itemprop="priceCurrency" content="USD">"#;
        assert_eq!(structured_price(micro).unwrap().now, 999);
        assert_eq!(structured_price("<p>Lamp Street</p>"), None);
    }

    /// WooCommerce's Store API answer, as a browser shows the JSON (in its
    /// text): the price now and before a sale, in cents (yen as yen).
    #[test]
    fn a_woocommerce_store_api_price() {
        let shown = r#"<html><head></head><body><pre>[{"id":5,"name":"Lamp Street &amp; Night",
          "prices":{"price":"1499","regular_price":"2499","sale_price":"1499","currency_code":"USD","currency_minor_unit":2}}]</pre></body></html>"#;
        let p = store_api_price(shown).unwrap();
        assert_eq!((p.now, p.was, p.off), (1499, Some(2499), Some(40)));
        let yen = r#"[{"prices":{"price":"3980","regular_price":"3980","currency_code":"JPY","currency_minor_unit":0}}]"#;
        assert_eq!(store_api_price(yen).unwrap().now_said(), "¥3,980");
        assert_eq!(store_api_price("<body><pre>[]</pre></body>"), None);
    }

    /// Prices from stores Ichioshi has no API of: their pages (with a store's
    /// age check's cookie, as its own button sets); one behind Cloudflare's
    /// check, read in a browser, quietly; Denpasoft's by WooCommerce's
    /// Store API, in a browser; DLsite's from the section that lists the
    /// work, its link's saying another.
    #[test]
    fn prices_from_any_store() {
        use crate::web_sign_in::{Browse, Browsed, set_browser};
        let _net = crate::mock_http::mocked();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let server = rt.block_on(mock(|req| {
            let path = req.target.split('?').next().unwrap().to_owned();
            let cookie = req.headers.get("cookie").cloned().unwrap_or_default();
            match path.as_str() {
                "/store.example/lamp/" => Resp::html(200, r#"<script type="application/ld+json">
                    {"@type":"Product","offers":{"@type":"Offer","price":"19.99","priceCurrency":"USD"}}</script>"#),
                "/dlsoft.dmm.co.jp/detail/lamp_0001/" => {
                    assert_eq!(cookie, "age_check_done=1");
                    Resp::html(200, r#"<meta property="og:price:amount" content="3980"><meta property="og:price:currency" content="JPY">"#)
                }
                "/checked.example/lamp/" => Resp {
                    status: 403,
                    headers: vec![("Server".into(), "cloudflare".into()), ("cf-mitigated".into(), "challenge".into())],
                    body: b"<title>Just a moment...</title>".to_vec(),
                },
                "/gone.example/lamp/" => Resp::html(404, "not here"),
                "/www.dlsite.com/home/product/info/ajax" => Resp::html(200, "[]"),
                "/www.dlsite.com/maniax/product/info/ajax" => Resp::html(200, r#"{"RJ01300":{"price":1100,
                    "official_price":1100,"currency_price":{"USD":6.89,"JPY":1100}}}"#),
                other => panic!("unexpected {other}"),
            }
        }));
        *BASE.lock().unwrap() = Some(server);
        let _reset = Reset;
        let asked = std::sync::Arc::new(std::sync::Mutex::new(Vec::<(String, bool)>::new()));
        let log = asked.clone();
        let _one = crate::web_sign_in::TEST_BROWSER
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        set_browser(move |b: Browse| {
            log.lock().unwrap().push((b.url.clone(), b.quiet));
            Box::pin(async move {
                let html = match b.url.as_str() {
                    "https://checked.example/lamp/" => r#"<meta property="product:price:amount" content="9.99">"#.to_owned(),
                    u if u.starts_with("https://denpasoft.com/wp-json/wc/store/v1/products?slug=lamp-street") => {
                        r#"<body><pre>[{"prices":{"price":"1999","regular_price":"2999","currency_code":"USD","currency_minor_unit":2}}]</pre></body>"#.to_owned()
                    }
                    other => panic!("browser asked for {other}"),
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
        let http = reqwest::Client::new();
        let page = |store: &str, url: &str| Page {
            store: store.into(),
            url: url.into(),
        };
        let pages = [
            page("Kagura Games", "https://store.example/lamp/"),
            page("DMM", "https://dlsoft.dmm.co.jp/detail/lamp_0001/"),
            page("Fakku", "https://checked.example/lamp/"),
            page("Nutaku", "https://gone.example/lamp/"),
            page("Denpasoft", "https://denpasoft.com/product/lamp-street/"),
            page(
                "DLsite",
                "https://www.dlsite.com/home/work/=/product_id/RJ01300.html",
            ),
        ];
        let got = rt.block_on(prices(&http, &pages, &HashMap::new(), &HashMap::new()));
        let said = |url: &str| {
            got[url]
                .clone()
                .unwrap()
                .map(|p| (p.now_said(), p.sale_said()))
        };
        assert_eq!(
            said("https://store.example/lamp/"),
            Some(("$19.99".into(), None))
        );
        assert_eq!(
            said("https://dlsoft.dmm.co.jp/detail/lamp_0001/"),
            Some(("¥3,980".into(), None))
        );
        assert_eq!(
            said("https://checked.example/lamp/"),
            Some(("$9.99".into(), None))
        );
        assert_eq!(said("https://gone.example/lamp/"), None);
        assert_eq!(
            said("https://denpasoft.com/product/lamp-street/"),
            Some(("$19.99".into(), Some(("$29.99".into(), "-33%".into()))))
        );
        assert_eq!(
            said("https://www.dlsite.com/home/work/=/product_id/RJ01300.html"),
            Some(("≈ $6.89".into(), None))
        );
        assert!(
            asked.lock().unwrap().iter().all(|(_, quiet)| *quiet),
            "prices read quietly"
        );
        assert!(
            priced("Denpasoft", "https://denpasoft.com/product/lamp/") && !priced("Steam", "x")
        );
    }

    /// An age check's "Yes": a form's button (its hidden fields and the
    /// button sent), a link; not a page that isn't one.
    #[test]
    fn age_checks_answered() {
        let form = r#"<body><h1>You must be 18 or older</h1>
          <form method="post" action="/age/verify"><input type="hidden" name="back" value="/product/lamp">
            <input type="checkbox" name="remember"><button name="answer" value="yes">I am 18 or older</button>
            <button name="answer" value="no">Leave</button></form></body>"#;
        assert_eq!(
            age_gate(form, "https://store.example/product/lamp"),
            Some(GateStep::Form {
                post: true,
                action: "https://store.example/age/verify".into(),
                fields: vec![
                    ("back".into(), "/product/lamp".into()),
                    ("remember".into(), "on".into()),
                    ("answer".into(), "yes".into())
                ],
            })
        );
        let link = r#"<body><p>この作品は18歳未満の方はご覧いただけません。</p>
          <a href="/age_check/?rurl=%2Flamp">はい</a><a href="https://www.example.com/">いいえ</a></body>"#;
        assert_eq!(
            age_gate(link, "https://shop.example.jp/lamp"),
            Some(GateStep::Link(
                "https://shop.example.jp/age_check/?rurl=%2Flamp".into()
            ))
        );
        assert_eq!(
            age_gate(
                r#"<body><a href="/next">Continue reading</a></body>"#,
                "https://x.example/"
            ),
            None
        );
    }

    /// No store left out: an age check answered (its form posted, the
    /// cookie it sets sent), Johren 18+'s page with your session, MangaGamer's
    /// 18+ page, a page refused by something other than Cloudflare read in
    /// the browser.
    #[test]
    fn prices_past_age_checks_and_refusals() {
        use crate::web_sign_in::{Browse, Browsed, set_browser};
        let _net = crate::mock_http::mocked();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let server = rt.block_on(mock(|req| {
            let path = req.target.split('?').next().unwrap().to_owned();
            let cookie = req.headers.get("cookie").cloned().unwrap_or_default();
            let offer = |price: &str| format!(r#"<script type="application/ld+json">{{"@type":"Product","offers":{{"@type":"Offer","price":"{price}","priceCurrency":"USD"}}}}</script>"#);
            match (req.method.as_str(), path.as_str()) {
                ("GET", "/gated.example/lamp/") if cookie.contains("over18=1") => Resp::html(200, &offer("24.99")),
                ("GET", "/gated.example/lamp/") => Resp::html(200, r#"<body><p>Adults only.</p>
                    <form method="post" action="/verify"><input type="hidden" name="to" value="/lamp/"><input type="submit" value="Enter"></form></body>"#),
                ("POST", "/gated.example/verify") => {
                    assert_eq!(String::from_utf8_lossy(&req.body), "to=%2Flamp%2F");
                    Resp { status: 302, headers: vec![("Set-Cookie".into(), "over18=1; Path=/".into()), ("Location".into(), "/lamp/".into())], body: Vec::new() }
                }
                // (Not on its all-ages side.)
                ("GET", "/www.johren.net/games/download/night-tide/") => Resp::html(404, "no"),
                ("GET", "/www.johren.games/games/download/night-tide/") => {
                    assert!(cookie.contains("johren_session=me"), "{cookie}");
                    Resp::html(200, r#"<p class="money"><span data-currency="USD">USD 12.99</span></p>"#)
                }
                ("GET", "/www.mangagamer.com/detail.php") => Resp::html(200, "<p>Not found here.</p>"),
                ("GET", "/www.mangagamer.com/r18/detail.php") => {
                    assert!(cookie.contains("agechk=true"), "{cookie}");
                    Resp::html(200, "<b>$29.95</b>")
                }
                ("GET", "/walled.example/lamp/") => Resp::html(403, "Forbidden"),
                other => panic!("unexpected {other:?}"),
            }
        }));
        *BASE.lock().unwrap() = Some(server);
        let _reset = Reset;
        let _one = crate::web_sign_in::TEST_BROWSER
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        set_browser(|b: Browse| {
            Box::pin(async move {
                assert_eq!(b.url, "https://walled.example/lamp/");
                Ok(Browsed {
                    url: b.url.clone(),
                    html: r#"<meta property="og:price:amount" content="4.99">"#.into(),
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
        let http = reqwest::Client::new();
        let page = |store: &str, url: &str| Page {
            store: store.into(),
            url: url.into(),
        };
        let pages = [
            page("Fakku", "https://gated.example/lamp/"),
            page(
                "Johren",
                "https://www.johren.games/games/download/night-tide/",
            ),
            page(
                "MangaGamer",
                "https://www.mangagamer.com/r18/detail.php?product_code=1300",
            ),
            page("Nutaku", "https://walled.example/lamp/"),
        ];
        let sessions: HashMap<String, String> = [(
            "www.johren.games".to_owned(),
            "johren_session=me".to_owned(),
        )]
        .into();
        let got = rt.block_on(prices(&http, &pages, &HashMap::new(), &sessions));
        let said = |url: &str| got[url].clone().unwrap().map(|p| p.now_said());
        assert_eq!(
            said("https://gated.example/lamp/").as_deref(),
            Some("$24.99")
        );
        assert_eq!(
            said("https://www.johren.games/games/download/night-tide/").as_deref(),
            Some("$12.99")
        );
        assert_eq!(
            said("https://www.mangagamer.com/r18/detail.php?product_code=1300").as_deref(),
            Some("$29.95")
        );
        assert_eq!(
            said("https://walled.example/lamp/").as_deref(),
            Some("$4.99")
        );
    }

    /// The price a page shows, its last resort: the first element named
    /// for a price with money in it (a struck-through amount, before a
    /// sale); yen as Japanese stores write it; points aren't money.
    #[test]
    fn prices_pages_show() {
        let sale = r#"<div class="product-price"><del>$34.95</del> <b>$15.72</b> -55%</div>"#;
        let p = shown_price(sale).unwrap();
        assert_eq!((p.now, p.was, p.off), (1572, Some(3495), Some(55)));
        let yen = r#"<div class="work_buy"><span class="price">3,980円</span><span class="point">398pt</span></div>"#;
        assert_eq!(shown_price(yen).unwrap().now_said(), "¥3,980");
        assert_eq!(
            shown_price(r#"<p id="priceBox">USD 12.99</p>"#)
                .unwrap()
                .now_said(),
            "$12.99"
        );
        assert_eq!(shown_price(r#"<p class="price-points">300pt</p>"#), None);
        assert_eq!(shown_price("<p>$5 off your next order</p>"), None);
    }

    /// A page whose price isn't in what it sends (put in as it runs):
    /// read in the browser, quietly, for it.
    #[test]
    fn a_price_put_in_as_the_page_runs() {
        use crate::web_sign_in::{Browse, Browsed, set_browser};
        let _net = crate::mock_http::mocked();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let server = rt.block_on(mock(|req| match req.target.split('?').next().unwrap() {
            "/lazy.example/lamp/" => Resp::html(200, r#"<div id="app">Loading…</div>"#),
            other => panic!("unexpected {other}"),
        }));
        *BASE.lock().unwrap() = Some(server);
        let _reset = Reset;
        let _one = crate::web_sign_in::TEST_BROWSER
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        set_browser(|b: Browse| {
            Box::pin(async move {
                assert!(b.quiet && b.url == "https://lazy.example/lamp/");
                Ok(Browsed {
                    url: b.url.clone(),
                    html: r#"<div id="app"><span class="price">$34.99</span></div>"#.into(),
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
        let http = reqwest::Client::new();
        let p = Page {
            store: "Fakku".into(),
            url: "https://lazy.example/lamp/".into(),
        };
        let got = rt
            .block_on(price_of(&http, &p, &HashMap::new(), &HashMap::new()))
            .unwrap()
            .unwrap();
        assert_eq!(got.now_said(), "$34.99");
    }
}
