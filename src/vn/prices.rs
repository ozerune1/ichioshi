//! What a visual novel costs at the stores selling it, as each says
//! (without signing in): its price now, and on sale its price before and
//! how much off. In US dollars (DLsite's from its own conversion of its
//! yen). Stores whose pages are behind a check (Cloudflare's, an age
//! gate) are left without a price.
//!
//! - Steam: its store's API (several apps at once).
//! - GOG: its prices API.
//! - JAST: its shop's API (cents).
//! - itch.io: a game's data.json.
//! - DLsite: its product info (what its pages show).
//! - MangaGamer, Johren: the price on its (all-ages) product page.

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

/// A price: now, and before a sale (with its percent off), in cents.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Price {
    pub now: i64,
    pub was: Option<i64>,
    pub off: Option<u8>,
    /// Converted from another currency (DLsite's yen).
    pub about: bool,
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
        }
    }

    pub fn free(&self) -> bool {
        self.now == 0
    }

    /// Its price now, said ("$4.49", "Free", "≈ $6.89").
    pub fn now_said(&self) -> String {
        if self.free() {
            return "Free".into();
        }
        let p = dollars(self.now);
        if self.about { format!("≈ {p}") } else { p }
    }

    /// Before the sale ("$14.99"), and its percent off ("-70%").
    pub fn sale_said(&self) -> Option<(String, String)> {
        Some((dollars(self.was?), format!("-{}%", self.off?)))
    }
}

/// Cents as dollars ("$14.99").
pub fn dollars(cents: i64) -> String {
    format!("${}.{:02}", cents / 100, cents % 100)
}

/// A store's page, as prices are asked for: its store (VNDB's name for it)
/// and address.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Page {
    pub store: String,
    pub url: String,
}

/// Whether a store's price can be asked for (others: none shown).
pub fn priced(store: &str, url: &str) -> bool {
    match store {
        "Steam" | "GOG" | "JAST Store" | "Itch.io" | "DLsite" | "MangaGamer" => true,
        // (Johren's all-ages pages; its 18+ ones are behind an age gate.)
        "Johren" => true,
        _ => {
            let _ = url;
            false
        }
    }
}

/// The prices of `pages` (none for a page whose store said none, or
/// couldn't be asked): Steam's asked together.
pub async fn prices(
    http: &reqwest::Client,
    pages: &[Page],
    gog_ids: &HashMap<String, u64>,
) -> HashMap<String, Result<Option<Price>, String>> {
    let mut out = HashMap::new();
    let steam: Vec<(String, u32)> = (pages.iter())
        .filter(|p| p.store == "Steam")
        .filter_map(|p| Some((p.url.clone(), steam_app(&p.url)?)))
        .collect();
    if !steam.is_empty() {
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
    }
    for p in pages.iter().filter(|p| p.store != "Steam") {
        let got = match p.store.as_str() {
            "GOG" => match gog_ids.get(&p.url) {
                Some(id) => gog_price(http, *id).await,
                None => Ok(None),
            },
            "JAST Store" => jast_price(http, &p.url).await,
            "Itch.io" => itch_price(http, &p.url).await,
            "DLsite" => dlsite_price(http, &p.url).await,
            "MangaGamer" => mangagamer_price(http, &p.url).await,
            "Johren" => johren_price(http, &p.url).await,
            _ => Ok(None),
        };
        out.insert(p.url.clone(), got.map_err(|e| format!("{e:#}")));
    }
    out
}

async fn get(http: &reqwest::Client, url: &str) -> Result<reqwest::Response> {
    let resp = http
        .get(local(url))
        .header("Accept-Language", "en-US,en;q=0.8")
        .timeout(Duration::from_secs(30))
        .send()
        .await?;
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
    let info = format!("https://www.dlsite.com/{site}/product/info/ajax?product_id={id}");
    let v: Value = get(http, &info).await?.json().await?;
    let w = &v[id];
    let (Some(price), Some(usd)) = (w["price"].as_f64(), w["currency_price"]["USD"].as_f64())
    else {
        return Ok(None);
    };
    // (In dollars, by DLsite's own conversion of its yen.)
    let rate = if price > 0.0 { usd / price } else { 0.0 };
    let now = (usd * 100.0).round() as i64;
    let was = (w["official_price"].as_f64())
        .filter(|o| *o > price)
        .map(|o| (o * rate * 100.0).round() as i64);
    let mut p = Price::of(now, was, w["discount_rate"].as_f64());
    p.about = true;
    Ok(Some(p))
}

/// MangaGamer's all-ages product page (its 18+ one's age gate isn't
/// passed): its price, on sale its price before (crossed out).
async fn mangagamer_price(http: &reqwest::Client, url: &str) -> Result<Option<Price>> {
    let code = url
        .split("product_code=")
        .nth(1)
        .context("not a MangaGamer page")?;
    let code: String = code.chars().take_while(char::is_ascii_digit).collect();
    let page = format!("https://www.mangagamer.com/detail.php?product_code={code}");
    let html = get(http, &page).await?.text().await?;
    Ok(mangagamer_page_price(&html))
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

/// Johren's all-ages page for a game (johren.net; its 18+ side's is behind
/// an age gate): its price in dollars.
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
    // (Only on its 18+ side: no price.)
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
            page("Denpasoft", "https://denpasoft.com/product/lamp/"),
        ];
        let gog_ids = [("https://www.gog.com/en/game/lamp_street".to_owned(), 1207)].into();
        let got = rt.block_on(prices(&http, &pages, &gog_ids));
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
        assert_eq!(price("https://denpasoft.com/product/lamp/"), None);
        assert!(!priced("Denpasoft", "x") && priced("Steam", "x"));
    }
}
