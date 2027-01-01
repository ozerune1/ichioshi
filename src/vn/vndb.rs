//! VNDB (vndb.org), the visual novel database, through its API ("Kana",
//! api.vndb.org/kana): visual novels found (by words, or listed by
//! popularity, rating or release), one's details (its releases: their
//! platforms, languages, age rating and stores — Steam's app IDs, GOG's
//! slugs), and your VNDB list (with a token you make on VNDB: its labels
//! and vote, read and changed). Asked politely (its limit is 200 requests
//! in 5 minutes).

use std::collections::HashSet;
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use regex::Regex;
use serde_json::{Value, json};

use crate::net::Throttle;

static ASKED: Throttle = Throttle::new(Duration::from_millis(350));

/// A stand-in for the API, for tests.
#[cfg_attr(not(test), allow(dead_code))]
pub static BASE: Mutex<Option<String>> = Mutex::new(None);

fn base() -> String {
    #[cfg(test)]
    {
        if let Some(b) = BASE.lock().unwrap().clone() {
            return b;
        }
        if std::env::var_os("ONLINE_QUERY").is_none() {
            return "http://127.0.0.1:9".to_owned();
        }
    }
    "https://api.vndb.org/kana".to_owned()
}

const AGENT: &str = concat!(
    "Ichioshi/",
    env!("CARGO_PKG_VERSION"),
    " (https://github.com/ozerune1/ichioshi)"
);

/// A visual novel, as VNDB has it.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Vn {
    /// Its number ("v17" is 17).
    pub id: u32,
    /// Its English title when it has one (an official one first), else
    /// its main title, as VNDB writes it (romanized).
    pub title: String,
    /// Its main title, romanized, when the English one is shown
    /// ("Lampu Doori" beside "Lamp Street").
    pub romaji: Option<String>,
    /// Its title in its own script ("シュタインズ・ゲート").
    pub alttitle: Option<String>,
    pub cover: Option<String>,
    /// How explicit, how violent its cover is (0 none, 1 suggestive or
    /// some, 2 explicit or extreme: VNDB's users' average).
    pub cover_sexual: f32,
    pub cover_violence: f32,
    /// "2009-10-15" (or a year, "2009").
    pub released: Option<String>,
    pub length_minutes: Option<u32>,
    /// Out of 100; how many voted.
    pub rating: Option<f32>,
    pub votes: u32,
    /// Its description, as plain text (VNDB's markup taken out).
    pub description: Option<String>,
    pub developers: Vec<String>,
    /// Its tags, most fitting first (no spoilers, no sexual ones).
    pub tags: Vec<String>,
    /// Languages it's in ("en", "ja") and platforms ("win", "and").
    pub languages: Vec<String>,
    pub platforms: Vec<String>,
    /// The language it was made in.
    pub olang: Option<String>,
    /// Whether it's only released for adults (none: not asked of VNDB).
    pub adults_only: Option<bool>,
}

impl Vn {
    /// Its page on VNDB.
    pub fn url(&self) -> String {
        format!("https://vndb.org/v{}", self.id)
    }

    /// Its cover may be shown with 18+ off (not explicit).
    pub fn cover_safe(&self) -> bool {
        self.cover_sexual < 1.0
    }

    /// Whether it's 18+, as far as it's known: only released for adults, or
    /// with an explicit cover (what Discover leaves out with 18+ off).
    pub fn is_adult(&self) -> bool {
        self.adults_only == Some(true) || !self.cover_safe()
    }

    /// Its year ("2009").
    pub fn year(&self) -> Option<&str> {
        self.released.as_deref().and_then(|r| r.get(..4))
    }

    /// "About 30 hours".
    pub fn length_label(&self) -> Option<String> {
        let m = self.length_minutes?;
        Some(if m < 120 {
            format!("{m} min")
        } else {
            format!("{} h", (m + 30) / 60)
        })
    }
}

/// One release of a visual novel: an edition, a translation, a port.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Release {
    pub id: u32,
    pub title: String,
    pub released: Option<String>,
    pub platforms: Vec<String>,
    pub languages: Vec<String>,
    /// The youngest it's for (18: adults only).
    pub minage: Option<u8>,
    pub official: bool,
    pub patch: bool,
    pub freeware: bool,
    /// Its Steam app, its GOG product (by its slug, "lamp_street", and its
    /// number).
    pub steam: Option<u32>,
    pub gog: Option<String>,
    pub gog_id: Option<u64>,
    /// Its JAST product (its code, "abcd001").
    pub jast: Option<String>,
    /// Its itch.io page ("maker/game"), MangaGamer product ("1234"),
    /// Johren game ("lamp-street"), DLsite work ("RJ01234567").
    pub itch: Option<String>,
    pub mangagamer: Option<String>,
    pub johren: Option<String>,
    pub dlsite: Option<String>,
    /// Its Denpasoft product (its page's slug, "lamp-street").
    pub denpasoft: Option<String>,
    /// Its Kagura Games product and Nutaku game (their pages' slugs).
    pub kagura: Option<String>,
    pub nutaku: Option<String>,
    /// Its links (a patch's page, its stores): their labels ("Official
    /// website") and addresses.
    pub links: Vec<(String, String)>,
}

/// Whether a visual novel's only released for adults, by its releases: one
/// for 18 and up, none for anyone younger. (As Discover asks VNDB.)
pub fn adults_only(releases: &[Release]) -> bool {
    let any = |f: fn(u8) -> bool| releases.iter().any(|r| r.minage.is_some_and(f));
    any(|m| m == 18) && !any(|m| m < 18)
}

/// How a list of visual novels is ordered.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum Sort {
    /// The most voted on.
    #[default]
    Popular,
    TopRated,
    Newest,
}

impl Sort {
    pub const ALL: [Sort; 3] = [Sort::Popular, Sort::TopRated, Sort::Newest];

    pub fn name(self) -> &'static str {
        match self {
            Sort::Popular => "Popular",
            Sort::TopRated => "Top rated",
            Sort::Newest => "Newest",
        }
    }

    fn field(self) -> &'static str {
        match self {
            Sort::Popular => "votecount",
            Sort::TopRated => "rating",
            Sort::Newest => "released",
        }
    }
}

/// What's asked of VNDB: words (none: everything), the order, a language
/// it must be in, and whether 18+ ones may be in it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Ask {
    pub words: String,
    pub sort: Sort,
    pub language: Option<String>,
    pub adult: bool,
    /// Its original language (VNDB's code).
    pub olang: Option<String>,
    /// Released from, and up to, these years.
    pub from_year: Option<u16>,
    pub to_year: Option<u16>,
    /// Its length (1, very short, to 5, very long), each wanted or not.
    pub lengths: Vec<(u8, Choice)>,
    /// Platforms (VNDB's codes: "win"), each wanted or not.
    pub platforms: Vec<(String, Choice)>,
    /// Tags (VNDB's: "g96", with their names), each wanted or not.
    pub tags: Vec<(String, String, Choice)>,
    /// How it's rated (10 to 100).
    pub ratings: Scores,
    /// Its development: 0 finished, 1 still being made.
    pub devstatus: Option<u8>,
    /// Your VNDB list's labels (their numbers), each wanted or not, and
    /// whose list (your user: "u7").
    pub labels: Vec<(u8, Choice)>,
    pub user: Option<String>,
    /// Only those on sale (at Steam or GOG): their ids, as found (sorted).
    pub on_sale: bool,
    pub sale_ids: Vec<u32>,
}

pub use crate::browse::{Choice, Scores};

/// Lengths, as VNDB has them (its numbers, their names).
pub const LENGTHS: [(u8, &str); 5] = [
    (1, "Very short (< 2 h)"),
    (2, "Short (2–10 h)"),
    (3, "Medium (10–30 h)"),
    (4, "Long (30–50 h)"),
    (5, "Very long (> 50 h)"),
];

/// Platforms to narrow by (VNDB's codes, their names).
pub const PLATFORMS: [(&str, &str); 9] = [
    ("win", "Windows"),
    ("lin", "Linux"),
    ("mac", "macOS"),
    ("and", "Android"),
    ("ios", "iOS"),
    ("swi", "Switch"),
    ("ps4", "PS4"),
    ("psv", "PS Vita"),
    ("web", "Browser"),
];

/// Tags offered without looking for them (as AniList's genres are), and
/// the 18+ ones offered with 18+ on.
pub const COMMON_TAGS: [(&str, &str); 20] = [
    ("g96", "Romance"),
    ("g104", "Comedy"),
    ("g147", "Drama"),
    ("g19", "Mystery"),
    ("g7", "Horror"),
    ("g2", "Fantasy"),
    ("g105", "Science Fiction"),
    ("g454", "Slice of Life"),
    ("g12", "Action"),
    ("g789", "Thriller"),
    ("g249", "Time Travel"),
    ("g47", "School"),
    ("g596", "Nakige"),
    ("g693", "Utsuge"),
    ("g709", "Kinetic Novel"),
    ("g148", "Multiple Endings"),
    ("g542", "Otome Game"),
    ("g97", "Girl x Girl Romance"),
    ("g98", "Boy x Boy Romance"),
    ("g134", "Female Protagonist"),
];
pub const ADULT_TAGS: [(&str, &str); 1] = [("g214", "Nukige")];

impl Ask {
    /// Whether it's narrowed beyond its sort and language (and words).
    pub fn narrowed(&self) -> bool {
        self.olang.is_some()
            || self.from_year.is_some()
            || self.to_year.is_some()
            || !self.lengths.is_empty()
            || !self.platforms.is_empty()
            || !self.tags.is_empty()
            || self.ratings.narrowed()
            || self.devstatus.is_some()
            || !self.labels.is_empty()
            || self.on_sale
    }

    /// All its narrowing let go.
    pub fn clear_narrowing(&mut self) {
        let keep = Ask {
            words: std::mem::take(&mut self.words),
            sort: self.sort,
            language: self.language.take(),
            adult: self.adult,
            user: self.user.take(),
            ..Default::default()
        };
        *self = keep;
    }

    /// Its VNDB filters for the narrowing.
    fn narrowing(&self) -> Vec<Value> {
        let mut out = Vec::new();
        if self.on_sale {
            out.push(match self.sale_ids.as_slice() {
                // (None on sale: nothing.)
                [] => json!(["and", ["id", "=", "v1"], ["id", "!=", "v1"]]),
                [one] => json!(["id", "=", format!("v{one}")]),
                ids => json!(
                    std::iter::once(json!("or"))
                        .chain(ids.iter().map(|i| json!(["id", "=", format!("v{i}")])))
                        .collect::<Vec<_>>()
                ),
            });
        }
        if let Some(l) = &self.olang {
            out.push(json!(["olang", "=", l]));
        }
        if let Some(y) = self.from_year {
            out.push(json!(["released", ">=", format!("{y}-01-01")]));
        }
        if let Some(y) = self.to_year {
            out.push(json!(["released", "<=", format!("{y}-12-31")]));
        }
        // Wanted: any of them (a length, a platform); not wanted: none.
        let any_of = |key: &str, wanted: Vec<Value>| -> Option<Value> {
            match wanted.len() {
                0 => None,
                1 => Some(json!([key, "=", wanted[0]])),
                _ => Some(json!(
                    std::iter::once(json!("or"))
                        .chain(wanted.into_iter().map(|w| json!([key, "=", w])))
                        .collect::<Vec<_>>()
                )),
            }
        };
        let (want, not): (Vec<_>, Vec<_>) = self
            .lengths
            .iter()
            .partition(|(_, c)| *c == Choice::Include);
        out.extend(any_of(
            "length",
            want.iter().map(|(n, _)| json!(n)).collect(),
        ));
        out.extend(not.iter().map(|(n, _)| json!(["length", "!=", n])));
        let (want, not): (Vec<_>, Vec<_>) = self
            .platforms
            .iter()
            .partition(|(_, c)| *c == Choice::Include);
        out.extend(any_of(
            "platform",
            want.iter().map(|(p, _)| json!(p)).collect(),
        ));
        out.extend(not.iter().map(|(p, _)| json!(["platform", "!=", p])));
        // Tags: every one wanted, none not.
        for (id, _, c) in &self.tags {
            let op = if *c == Choice::Include { "=" } else { "!=" };
            out.push(json!(["tag", op, id]));
        }
        // (Those not rated are left out by either.)
        if let Some(r) = self.ratings.min {
            out.push(json!(["rating", ">=", r]));
        }
        if let Some(r) = self.ratings.max {
            out.push(json!(["rating", "<=", r]));
        }
        if let Some(d) = self.devstatus {
            out.push(json!(["devstatus", "=", d]));
        }
        if let Some(user) = &self.user {
            let (want, not): (Vec<_>, Vec<_>) =
                self.labels.iter().partition(|(_, c)| *c == Choice::Include);
            out.extend(any_of(
                "label",
                want.iter().map(|(l, _)| json!([user, l])).collect(),
            ));
            out.extend(not.iter().map(|(l, _)| json!(["label", "!=", [user, l]])));
        }
        out
    }
}

/// The next of a three-way choice in a list: off, wanted, not wanted, off.
pub fn cycle<K: PartialEq + Clone>(list: &mut Vec<(K, Choice)>, key: &K) {
    match list.iter().position(|(k, _)| k == key) {
        None => list.push((key.clone(), Choice::Include)),
        Some(i) if list[i].1 == Choice::Include => list[i].1 = Choice::Exclude,
        Some(i) => {
            list.remove(i);
        }
    }
}

/// VNDB's tags whose names have `words` (the most used first; 18+ ones
/// only when asked).
pub async fn find_tags(
    http: &reqwest::Client,
    words: &str,
    adult: bool,
) -> Result<Vec<(String, String)>> {
    let body = json!({"filters": ["search", "=", words.trim()], "fields": "id, name, category",
                      "sort": "vn_count", "reverse": true, "results": 12});
    let v = ask(http, reqwest::Method::POST, "/tag", Some(body), None).await?;
    Ok((v["results"].as_array().into_iter().flatten())
        .filter(|t| adult || t["category"] != "ero")
        .filter_map(|t| Some((t["id"].as_str()?.to_owned(), t["name"].as_str()?.to_owned())))
        .collect())
}

const VN_FIELDS: &str = "id, title, alttitle, titles.lang, titles.title, titles.official, \
     released, length_minutes, rating, votecount, \
     image.url, image.sexual, image.violence, developers.name, tags.name, tags.rating, \
     tags.spoiler, tags.category, languages, platforms, olang";

/// An API request: `path` ("/vn"), its body; `token` for your list's.
async fn ask(
    http: &reqwest::Client,
    method: reqwest::Method,
    path: &str,
    body: Option<Value>,
    token: Option<&str>,
) -> Result<Value> {
    let mut tries = 0;
    loop {
        ASKED.wait().await;
        let mut req = http
            .request(method.clone(), format!("{}{path}", base()))
            .header(reqwest::header::USER_AGENT, AGENT)
            .timeout(Duration::from_secs(30));
        if let Some(t) = token {
            req = req.header(reqwest::header::AUTHORIZATION, format!("token {t}"));
        }
        if let Some(b) = &body {
            req = req.json(b);
        }
        let resp = req.send().await.context("couldn't reach VNDB")?;
        let status = resp.status();
        // Asked too much: a while (longer each time), then again.
        if status == reqwest::StatusCode::TOO_MANY_REQUESTS && tries < 5 {
            tries += 1;
            ASKED.hold(Duration::from_secs(10 * tries));
            continue;
        }
        let text = resp.text().await.unwrap_or_default();
        if status == reqwest::StatusCode::UNAUTHORIZED {
            bail!("VNDB rejected your token (create a new one on VNDB, with list access)");
        }
        if !status.is_success() {
            let why = text.trim();
            bail!(
                "VNDB returned HTTP {status}{}",
                if why.is_empty() {
                    String::new()
                } else {
                    format!(": {}", why.chars().take(200).collect::<String>())
                }
            );
        }
        if text.trim().is_empty() {
            return Ok(Value::Null);
        }
        return serde_json::from_str(&text).context("VNDB sent an unexpected response");
    }
}

/// VNDB's description markup ("[url=…]text[/url]", "[spoiler]…[/spoiler]",
/// "[b]…[/b]") as plain text: links their words, spoilers left out.
pub fn plain(markup: &str) -> String {
    static SPOILER: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?is)\[spoiler\].*?\[/spoiler\]").unwrap());
    static TAG: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\[/?(?:url(?:=[^\]]*)?|b|i|u|s|quote|raw|code)\]").unwrap()
    });
    let t = SPOILER.replace_all(markup, "");
    let t = TAG.replace_all(&t, "");
    t.trim().to_owned()
}

/// A visual novel's English title (VNDB's titles): an official one first.
fn english_title(v: &Value) -> Option<String> {
    let titles = v["titles"].as_array()?;
    let english: Vec<&Value> = titles.iter().filter(|t| t["lang"] == "en").collect();
    english
        .iter()
        .find(|t| t["official"] == true)
        .or(english.first())
        .and_then(|t| t["title"].as_str())
        .map(str::to_owned)
        .filter(|t| !t.trim().is_empty())
}

fn vn_of(v: &Value) -> Option<Vn> {
    let id = v["id"].as_str()?.strip_prefix('v')?.parse().ok()?;
    let strings = |key: &str| -> Vec<String> {
        (v[key].as_array().into_iter().flatten())
            .filter_map(|x| x.as_str().map(str::to_owned))
            .collect()
    };
    let mut tags: Vec<(f64, String)> = (v["tags"].as_array().into_iter().flatten())
        .filter(|t| t["spoiler"].as_f64().unwrap_or(0.0) < 1.0)
        .filter(|t| t["category"].as_str() != Some("ero"))
        .filter_map(|t| {
            Some((
                t["rating"].as_f64().unwrap_or(0.0),
                t["name"].as_str()?.to_owned(),
            ))
        })
        .collect();
    tags.sort_by(|a, b| b.0.total_cmp(&a.0));
    let main = v["title"].as_str().unwrap_or_default().to_owned();
    let english = english_title(v).filter(|e| *e != main);
    Some(Vn {
        id,
        title: english.clone().unwrap_or_else(|| main.clone()),
        romaji: english.is_some().then_some(main),
        alttitle: v["alttitle"].as_str().map(str::to_owned),
        cover: v["image"]["url"].as_str().map(str::to_owned),
        cover_sexual: v["image"]["sexual"].as_f64().unwrap_or(0.0) as f32,
        cover_violence: v["image"]["violence"].as_f64().unwrap_or(0.0) as f32,
        released: v["released"].as_str().map(str::to_owned),
        length_minutes: v["length_minutes"].as_u64().map(|m| m as u32),
        rating: v["rating"].as_f64().map(|r| r as f32),
        votes: v["votecount"].as_u64().unwrap_or(0) as u32,
        description: v["description"]
            .as_str()
            .map(plain)
            .filter(|d| !d.is_empty()),
        developers: (v["developers"].as_array().into_iter().flatten())
            .filter_map(|d| d["name"].as_str().map(str::to_owned))
            .collect(),
        tags: tags.into_iter().map(|(_, n)| n).take(12).collect(),
        languages: strings("languages"),
        platforms: strings("platforms"),
        olang: v["olang"].as_str().map(str::to_owned),
        adults_only: None,
    })
}

/// A page (from 1) of visual novels: those asked for, and whether there
/// are more. 18+ ones (only released for adults, or an explicit cover) left
/// out unless asked.
pub async fn find(http: &reqwest::Client, a: &Ask, page: u32) -> Result<(Vec<Vn>, bool)> {
    let mut filters = vec![json!([
        "votecount",
        ">=",
        if a.words.trim().is_empty() { 20 } else { 0 }
    ])];
    if !a.words.trim().is_empty() {
        filters.push(json!(["search", "=", a.words.trim()]));
    }
    if let Some(l) = &a.language {
        filters.push(json!(["lang", "=", l]));
    }
    if a.sort == Sort::Newest {
        filters.push(json!(["released", "<=", "today"]));
    }
    filters.extend(a.narrowing());
    // 18+ off: those only released for adults left out (one with an
    // all-ages release stays).
    if !a.adult {
        filters.push(json!([
            "or",
            ["release", "=", ["minage", "<", 18]],
            ["release", "!=", ["minage", "=", 18]]
        ]));
    }
    let body = json!({
        "filters": std::iter::once(json!("and")).chain(filters).collect::<Vec<_>>(),
        "fields": VN_FIELDS,
        // (Words: the best matches first.)
        "sort": if a.words.trim().is_empty() { a.sort.field() } else { "searchrank" },
        "reverse": a.words.trim().is_empty(),
        "results": 40,
        "page": page,
    });
    let v = ask(http, reqwest::Method::POST, "/vn", Some(body), None).await?;
    let list = (v["results"].as_array().into_iter().flatten())
        .filter_map(vn_of)
        .filter(|vn| a.adult || vn.cover_safe())
        .map(|vn| Vn {
            adults_only: (!a.adult).then_some(false),
            ..vn
        })
        .collect();
    Ok((list, v["more"].as_bool().unwrap_or(false)))
}

/// Those only released for adults, of up to 100 visual novels (`these`:
/// the filter that picks them).
async fn only_for_adults(http: &reqwest::Client, these: &Value) -> Result<HashSet<u32>> {
    let body = json!({
        "filters": [
            "and",
            these,
            ["release", "=", ["minage", "=", 18]],
            ["release", "!=", ["minage", "<", 18]],
        ],
        "fields": "id",
        "results": 100,
    });
    let v = ask(http, reqwest::Method::POST, "/vn", Some(body), None).await?;
    Ok((v["results"].as_array().into_iter().flatten())
        .filter_map(|r| r["id"].as_str()?.strip_prefix('v')?.parse().ok())
        .collect())
}

/// Visual novels by their numbers (your list's, the library's), and whether
/// each is only released for adults. And those to ask of again: VNDB didn't
/// answer, or not whether they are.
pub async fn by_ids(http: &reqwest::Client, ids: &[u32]) -> Result<(Vec<Vn>, Vec<u32>)> {
    let mut out = Vec::new();
    // (A part VNDB didn't answer: said, to be asked again; the rest kept.)
    let mut unanswered = Vec::new();
    let mut failed = None;
    for chunk in ids.chunks(100) {
        let mut filters = vec![json!("or")];
        filters.extend(chunk.iter().map(|id| json!(["id", "=", format!("v{id}")])));
        let these = match chunk.len() {
            1 => filters.remove(1),
            _ => json!(filters),
        };
        let body = json!({"filters": these, "fields": VN_FIELDS, "results": 100});
        match ask(http, reqwest::Method::POST, "/vn", Some(body), None).await {
            Ok(v) => {
                let adults = match only_for_adults(http, &these).await {
                    Ok(ids) => Some(ids),
                    Err(e) => {
                        tracing::warn!("VNDB: which visual novels are 18+: {e:#}");
                        unanswered.extend_from_slice(chunk);
                        None
                    }
                };
                out.extend(
                    (v["results"].as_array().into_iter().flatten())
                        .filter_map(vn_of)
                        .map(|vn| Vn {
                            adults_only: adults.as_ref().map(|a| a.contains(&vn.id)),
                            ..vn
                        }),
                );
            }
            Err(e) => {
                tracing::warn!("VNDB: visual novels' details, a part: {e:#}");
                unanswered.extend_from_slice(chunk);
                failed = Some(e);
            }
        }
    }
    if let (true, Some(e)) = (out.is_empty(), failed) {
        return Err(e);
    }
    Ok((out, unanswered))
}

fn release_of(r: &Value) -> Option<Release> {
    let id = r["id"].as_str()?.strip_prefix('r')?.parse().ok()?;
    let link = |name: &str| {
        (r["extlinks"].as_array().into_iter().flatten())
            .find(|e| e["name"].as_str() == Some(name))
            .and_then(|e| e["id"].as_str().map(str::to_owned))
    };
    Some(Release {
        id,
        title: r["title"].as_str().unwrap_or_default().to_owned(),
        released: r["released"].as_str().map(str::to_owned),
        platforms: (r["platforms"].as_array().into_iter().flatten())
            .filter_map(|p| p.as_str().map(str::to_owned))
            .collect(),
        languages: (r["languages"].as_array().into_iter().flatten())
            .filter_map(|l| l["lang"].as_str().map(str::to_owned))
            .collect(),
        minage: r["minage"].as_u64().map(|m| m as u8),
        official: r["official"].as_bool().unwrap_or(true),
        patch: r["patch"].as_bool().unwrap_or(false),
        freeware: r["freeware"].as_bool().unwrap_or(false),
        steam: link("steam").and_then(|s| s.parse().ok()),
        gog: link("gog"),
        gog_id: link("gogdb").and_then(|s| s.parse().ok()),
        jast: link("jastusa"),
        itch: link("itch"),
        mangagamer: link("mg"),
        johren: link("johren"),
        dlsite: link("dlsite"),
        denpasoft: link("denpa"),
        kagura: link("kagura"),
        nutaku: link("nutaku"),
        links: (r["extlinks"].as_array().into_iter().flatten())
            .filter_map(|e| {
                let url = e["url"].as_str()?;
                // (Its own pages only: ones that aren't web pages aren't kept.)
                (url.starts_with("https://") || url.starts_with("http://")).then(|| {
                    (
                        e["label"].as_str().unwrap_or("Link").to_owned(),
                        url.to_owned(),
                    )
                })
            })
            .collect(),
    })
}

/// A visual novel's details: it (with its description) and its releases.
pub async fn details(http: &reqwest::Client, id: u32) -> Result<(Vn, Vec<Release>)> {
    let body = json!({
        "filters": ["id", "=", format!("v{id}")],
        "fields": format!("{VN_FIELDS}, description"),
    });
    let v = ask(http, reqwest::Method::POST, "/vn", Some(body), None).await?;
    let vn = (v["results"].as_array().into_iter().flatten())
        .find_map(vn_of)
        .with_context(|| format!("VNDB has no entry v{id}"))?;
    let body = json!({
        "filters": ["vn", "=", ["id", "=", format!("v{id}")]],
        "fields": "id, title, released, platforms, languages.lang, minage, official, patch, \
                   freeware, extlinks.name, extlinks.id, extlinks.label, extlinks.url",
        "sort": "released",
        "results": 100,
    });
    let r = ask(http, reqwest::Method::POST, "/release", Some(body), None).await?;
    let releases: Vec<Release> = (r["results"].as_array().into_iter().flatten())
        .filter_map(release_of)
        .collect();
    let vn = Vn {
        adults_only: Some(adults_only(&releases)),
        ..vn
    };
    Ok((vn, releases))
}

/// A screenshot of a visual novel, as VNDB has it.
#[derive(Clone, Debug, PartialEq)]
pub struct Screenshot {
    pub url: String,
    /// How explicit it is (as a cover's: Vn::cover_sexual).
    pub sexual: f32,
    /// Its size.
    pub width: u32,
    pub height: u32,
}

impl Screenshot {
    /// It may be shown with 18+ off (as a cover may: Vn::cover_safe).
    pub fn safe(&self) -> bool {
        self.sexual < 1.0
    }
}

/// A visual novel's screenshots, in VNDB's order.
pub async fn screenshots(http: &reqwest::Client, id: u32) -> Result<Vec<Screenshot>> {
    let body = json!({
        "filters": ["id", "=", format!("v{id}")],
        "fields": "screenshots.url, screenshots.sexual, screenshots.dims",
    });
    let v = ask(http, reqwest::Method::POST, "/vn", Some(body), None).await?;
    Ok(screenshots_of(&v))
}

fn screenshots_of(v: &Value) -> Vec<Screenshot> {
    (v["results"].as_array().into_iter().flatten())
        .flat_map(|vn| vn["screenshots"].as_array().into_iter().flatten())
        .filter_map(|s| {
            let dim = |i: usize| s["dims"].get(i).and_then(Value::as_u64).unwrap_or(0) as u32;
            Some(Screenshot {
                url: s["url"].as_str()?.to_owned(),
                sexual: s["sexual"].as_f64().unwrap_or(0.0) as f32,
                width: dim(0),
                height: dim(1),
            })
        })
        .collect()
}

/// Titles looked for on VNDB before (so not again each time): the codes
/// looked for, and what each was found to be.
#[derive(Clone, Debug, Default)]
pub struct Searched {
    pub codes: std::collections::HashSet<String>,
    pub found: std::collections::HashMap<String, u32>,
    /// Only a patch's name looked for (a store of all sorts of games:
    /// itch.io's).
    pub patches_only: bool,
}

/// The visual novels VNDB links to these codes at a store (`link`: its
/// link's name, "steam", "gog"), by its releases' links; those it doesn't,
/// left out.
pub async fn linked(
    http: &reqwest::Client,
    link: &str,
    codes: &[String],
) -> Result<std::collections::HashMap<String, u32>> {
    let mut out = std::collections::HashMap::new();
    // (A hundred at once: VNDB's time for a question of links grows
    // slowly with how many it has (50 cost it nearly 2 seconds, 300 about
    // 3, its limit).)
    for chunk in codes.chunks(100) {
        let links: Vec<Value> = (chunk.iter())
            .map(|code| json!(["extlink", "=", [link, code]]))
            .collect();
        let filters = if links.len() == 1 {
            links[0].clone()
        } else {
            json!(
                std::iter::once(json!("or"))
                    .chain(links)
                    .collect::<Vec<_>>()
            )
        };
        for page in 1..=10 {
            let body = json!({"filters": filters, "fields": "vns.id, extlinks.name, extlinks.id",
                              "results": 100, "page": page});
            let v = ask(http, reqwest::Method::POST, "/release", Some(body), None).await?;
            for r in v["results"].as_array().into_iter().flatten() {
                let Some(vn) = (r["vns"].as_array().into_iter().flatten())
                    .find_map(|v| v["id"].as_str()?.strip_prefix('v')?.parse().ok())
                else {
                    continue;
                };
                for e in r["extlinks"].as_array().into_iter().flatten() {
                    // (Steam's are numbers.)
                    let code = match &e["id"] {
                        Value::String(s) => s.clone(),
                        Value::Number(n) => n.to_string(),
                        _ => continue,
                    };
                    if e["name"] == link {
                        out.entry(code).or_insert(vn);
                    }
                }
            }
            if !v["more"].as_bool().unwrap_or(false) {
                break;
            }
        }
    }
    Ok(out)
}

/// The visual novels of a store's games you own, by their codes there (as
/// VNDB's links to the store, `link`, have them): VNDB's links first
/// (`products`: their codes and names); one VNDB doesn't link (a patch sold
/// for a game from another store, often), by its name, its "patch" words
/// left out, when VNDB's best match has that title.
pub async fn of_store(
    http: &reqwest::Client,
    link: &str,
    products: &[(String, String)],
    before: &Searched,
) -> Result<(std::collections::HashMap<String, u32>, Vec<String>)> {
    let mut searched_now = Vec::new();
    let codes: Vec<String> = products.iter().map(|(c, _)| c.clone()).collect();
    // (A store VNDB doesn't link, "title:…": its games found by name only.)
    let mut out = if link.starts_with("title:") {
        std::collections::HashMap::new()
    } else {
        linked(http, link, &codes).await?
    };
    for (code, name) in products {
        if out.contains_key(code) {
            continue;
        }
        // (Looked for before: what it was found to be, not again.)
        if before.codes.contains(code) {
            if let Some(id) = before.found.get(code) {
                out.insert(code.clone(), *id);
            }
            continue;
        }
        if before.patches_only && !name.to_lowercase().contains("patch") {
            continue;
        }
        searched_now.push(code.clone());
        let words = bare_title(name);
        if words.is_empty() {
            continue;
        }
        let body = json!({"filters": ["search", "=", words], "fields": "title, alttitle",
                          "sort": "searchrank", "results": 1});
        let Ok(v) = ask(http, reqwest::Method::POST, "/vn", Some(body), None).await else {
            continue;
        };
        let Some(best) = v["results"].as_array().and_then(|r| r.first()) else {
            continue;
        };
        let same = [&best["title"], &best["alttitle"]]
            .iter()
            .filter_map(|t| t.as_str())
            .any(|t| squeezed(t) == squeezed(&words));
        if same
            && let Some(id) = best["id"]
                .as_str()
                .and_then(|i| i.strip_prefix('v')?.parse().ok())
        {
            out.insert(code.clone(), id);
        }
    }
    Ok((out, searched_now))
}

/// A store's name for a game without its patch and edition words ("Lamp
/// Street 18+ Patch (Steam)" → "Lamp Street").
pub fn bare_title(name: &str) -> String {
    let mut t = name.to_owned();
    for (open, close) in [('(', ')'), ('[', ']')] {
        while let (Some(a), Some(b)) = (t.find(open), t.find(close)) {
            if b < a {
                break;
            }
            t.replace_range(a..=b, " ");
        }
    }
    const WORDS: &[&str] = &[
        "18+ patch",
        "adult patch",
        "all-ages patch",
        "restoration patch",
        "patch",
        "digital edition",
        "steam version",
        "for steam",
        "18+",
    ];
    // (ASCII's lowercase: the same length, so its places are t's.)
    let mut lower = t.to_ascii_lowercase();
    for w in WORDS {
        while let Some(i) = lower.find(w) {
            t.replace_range(i..i + w.len(), " ");
            lower.replace_range(i..i + w.len(), " ");
        }
    }
    t.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .trim_matches(|c: char| c == '-' || c == ':' || c == '–' || c.is_whitespace())
        .to_owned()
}

/// A title as compared: its letters and digits, lowercase.
fn squeezed(t: &str) -> String {
    t.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// A part of VNDB's releases linked to a store (`link`: "steam", "gog"):
/// the 100 after release number `after` — each store page's (its app, its
/// slug) visual novels — the last one's number, and whether there are
/// more. Read part after part, it's VNDB's whole list of a store's games
/// (each part costing it the same), kept by whoever asks (the app's owned
/// games: matched there, not asked one by one).
pub async fn linked_page(
    http: &reqwest::Client,
    link: &str,
    after: u32,
) -> Result<(Vec<(String, Vec<u32>)>, u32, bool)> {
    // (The first part: from the start; "r0" isn't a release VNDB takes.)
    let filters = if after == 0 {
        json!(["extlink", "=", link])
    } else {
        json!([
            "and",
            ["extlink", "=", link],
            ["id", ">", format!("r{after}")]
        ])
    };
    let body = json!({
        "filters": filters,
        "fields": "vns.id, extlinks.name, extlinks.id",
        "sort": "id",
        "results": 100,
    });
    let v = ask(http, reqwest::Method::POST, "/release", Some(body), None).await?;
    let mut out = Vec::new();
    let mut last = after;
    for r in v["results"].as_array().into_iter().flatten() {
        if let Some(n) = r["id"]
            .as_str()
            .and_then(|i| i.strip_prefix('r')?.parse().ok())
        {
            last = last.max(n);
        }
        let vns: Vec<u32> = (r["vns"].as_array().into_iter().flatten())
            .filter_map(|v| v["id"].as_str()?.strip_prefix('v')?.parse().ok())
            .collect();
        for e in r["extlinks"].as_array().into_iter().flatten() {
            if e["name"] != link {
                continue;
            }
            let id = match &e["id"] {
                Value::String(s) => s.clone(),
                Value::Number(n) => n.to_string(),
                _ => continue,
            };
            out.push((id, vns.clone()));
        }
    }
    Ok((out, last, v["more"].as_bool().unwrap_or(false)))
}

/// Your VNDB account, as your token says: its user ID ("u123"), name, and
/// whether it may change your list.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Account {
    pub user: String,
    pub name: String,
    pub can_write: bool,
}

pub async fn account(http: &reqwest::Client, token: &str) -> Result<Account> {
    let v = ask(http, reqwest::Method::GET, "/authinfo", None, Some(token)).await?;
    let perms: Vec<&str> = (v["permissions"].as_array().into_iter().flatten())
        .filter_map(|p| p.as_str())
        .collect();
    if !perms.contains(&"listread") {
        bail!("this token can't read your list (create one with list access on VNDB)");
    }
    Ok(Account {
        user: v["id"]
            .as_str()
            .context("VNDB didn't say who you are")?
            .to_owned(),
        name: v["username"].as_str().unwrap_or_default().to_owned(),
        can_write: perms.contains(&"listwrite"),
    })
}

/// Where a visual novel is on your list: its label, and your vote.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum Label {
    Playing,
    Finished,
    Stalled,
    Dropped,
    #[default]
    Wishlist,
}

impl Label {
    pub const ALL: [Label; 5] = [
        Label::Playing,
        Label::Finished,
        Label::Stalled,
        Label::Dropped,
        Label::Wishlist,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Label::Playing => "Playing",
            Label::Finished => "Finished",
            Label::Stalled => "Stalled",
            Label::Dropped => "Dropped",
            Label::Wishlist => "Wishlist",
        }
    }

    /// VNDB's label number.
    pub fn id(self) -> u64 {
        match self {
            Label::Playing => 1,
            Label::Finished => 2,
            Label::Stalled => 3,
            Label::Dropped => 4,
            Label::Wishlist => 5,
        }
    }

    fn of(id: u64) -> Option<Label> {
        Label::ALL.into_iter().find(|l| l.id() == id)
    }
}

/// A visual novel on your list.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct ListEntry {
    pub label: Option<Label>,
    /// 10 to 100.
    pub vote: Option<u8>,
    /// The day it was started, and finished ("2027-01-31").
    pub started: Option<String>,
    pub finished: Option<String>,
    /// Your notes on it.
    pub notes: Option<String>,
}

impl ListEntry {
    /// As VNDB's list gives it: which visual novel, and its entry.
    fn of(e: &Value) -> Option<(u32, Self)> {
        let id = e["id"].as_str()?.strip_prefix('v')?.parse().ok()?;
        let label = (e["labels"].as_array().into_iter().flatten())
            .filter_map(|l| Label::of(l["id"].as_u64()?))
            .min_by_key(|l| l.id());
        let text = |k: &str| e[k].as_str().filter(|d| !d.is_empty()).map(str::to_owned);
        let entry = Self {
            label,
            vote: e["vote"].as_u64().map(|v| v as u8),
            started: text("started"),
            finished: text("finished"),
            notes: text("notes"),
        };
        Some((id, entry))
    }

    /// The start and finish dates that putting it under `label` on `day`
    /// fills in: started when you begin playing it, finished when you
    /// finish one you were playing. Never over one it has, nor when it's
    /// played again (its dates are of the first time).
    pub fn days_for(&self, label: Label, day: &str) -> (Option<String>, Option<String>) {
        let going = matches!(
            self.label,
            Some(Label::Playing | Label::Stalled | Label::Dropped)
        );
        let starts = label == Label::Playing
            && self.started.is_none()
            && self.label != Some(Label::Finished);
        let ends = label == Label::Finished && self.finished.is_none() && going;
        (starts.then(|| day.to_owned()), ends.then(|| day.to_owned()))
    }
}

/// What's asked for of an entry on your list.
const ENTRY: &str = "id, vote, labels.id, started, finished, notes";

/// Your list: each visual novel on it (by number), its label and vote.
pub async fn list(
    http: &reqwest::Client,
    token: &str,
    user: &str,
) -> Result<Vec<(u32, ListEntry)>> {
    let mut out = Vec::new();
    for page in 1..=50 {
        let body = json!({
            "user": user,
            "fields": ENTRY,
            "results": 100,
            "page": page,
        });
        let v = ask(
            http,
            reqwest::Method::POST,
            "/ulist",
            Some(body),
            Some(token),
        )
        .await?;
        let entries = v["results"].as_array().into_iter().flatten();
        out.extend(entries.filter_map(ListEntry::of));
        if !v["more"].as_bool().unwrap_or(false) {
            break;
        }
    }
    Ok(out)
}

/// A visual novel's entry on your list, as it is there now (none: it isn't
/// on it).
pub async fn entry(
    http: &reqwest::Client,
    token: &str,
    user: &str,
    id: u32,
) -> Result<Option<ListEntry>> {
    let body = json!({
        "user": user,
        "fields": ENTRY,
        "filters": ["id", "=", format!("v{id}")],
        "results": 1,
    });
    let v = ask(
        http,
        reqwest::Method::POST,
        "/ulist",
        Some(body),
        Some(token),
    )
    .await?;
    Ok((v["results"].as_array().into_iter().flatten())
        .filter_map(ListEntry::of)
        .find(|(n, _)| *n == id)
        .map(|(_, e)| e))
}

/// What to change of an entry on your list (none: left as it is).
#[derive(Clone, Debug, Default)]
pub struct Set {
    /// (The others are taken off.)
    pub label: Option<Label>,
    /// 0: taken off.
    pub vote: Option<u8>,
    pub started: Option<String>,
    pub finished: Option<String>,
    /// Empty: taken off.
    pub notes: Option<String>,
}

/// Put a visual novel on your list, or change it there.
pub async fn set(http: &reqwest::Client, token: &str, id: u32, to: &Set) -> Result<()> {
    let mut body = serde_json::Map::new();
    if let Some(l) = to.label {
        body.insert("labels_set".into(), json!([l.id()]));
        let others: Vec<u64> = Label::ALL
            .iter()
            .filter(|o| **o != l)
            .map(|o| o.id())
            .collect();
        body.insert("labels_unset".into(), json!(others));
    }
    for (key, day) in [("started", &to.started), ("finished", &to.finished)] {
        if let Some(day) = day {
            body.insert(key.into(), json!(day));
        }
    }
    if let Some(n) = &to.notes {
        // (Null is how VNDB clears them.)
        body.insert("notes".into(), json!(Some(n).filter(|n| !n.is_empty())));
    }
    match to.vote {
        Some(0) => {
            body.insert("vote".into(), Value::Null);
        }
        Some(v) => {
            body.insert("vote".into(), json!(v.clamp(10, 100)));
        }
        None => {}
    }
    ask(
        http,
        reqwest::Method::PATCH,
        &format!("/ulist/v{id}"),
        Some(Value::Object(body)),
        Some(token),
    )
    .await?;
    Ok(())
}

/// Take a visual novel off your list.
pub async fn remove(http: &reqwest::Client, token: &str, id: u32) -> Result<()> {
    ask(
        http,
        reqwest::Method::DELETE,
        &format!("/ulist/v{id}"),
        None,
        Some(token),
    )
    .await?;
    Ok(())
}

/// A release on its day (the library's calendar): it, and the visual
/// novels it's of.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Dated {
    pub release: Release,
    pub vns: Vec<DatedVn>,
}

/// A visual novel a release is of, as VNDB names it: its number, main
/// title, cover, and how explicit that is (0 to 2).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DatedVn {
    pub id: u32,
    pub title: String,
    pub cover: Option<String>,
    pub cover_sexual: f32,
}

/// The releases out from `from` to `to` ("2026-11-30", both days in),
/// oldest first: those of these visual novels (each release once), or
/// with none given, every one in `lang` (VNDB's code, "en"). A date VNDB
/// knows only the month or year of isn't on a day: left out.
pub async fn releases_between(
    http: &reqwest::Client,
    from: &str,
    to: &str,
    of: Option<&[u32]>,
    lang: &str,
) -> Result<Vec<Dated>> {
    let days = [
        json!(["released", ">=", from]),
        json!(["released", "<=", to]),
    ];
    let asks: Vec<Value> = match of {
        Some(ids) => ids
            .chunks(100)
            .map(|chunk| {
                let one = |id: &u32| json!(["id", "=", format!("v{id}")]);
                let vns = if chunk.len() == 1 {
                    one(&chunk[0])
                } else {
                    let mut or = vec![json!("or")];
                    or.extend(chunk.iter().map(one));
                    json!(or)
                };
                json!(["and", ["vn", "=", vns], days[0], days[1]])
            })
            .collect(),
        None => vec![json!(["and", days[0], days[1], ["lang", "=", lang]])],
    };
    let mut out: Vec<Dated> = Vec::new();
    for filters in asks {
        // (A busy week of everything: five hundred at most.)
        for page in 1..=5 {
            let body = json!({
                "filters": filters,
                "fields": "id, title, released, platforms, languages.lang, minage, official, \
                           patch, freeware, vns.id, vns.title, vns.image.url, vns.image.sexual",
                "sort": "released",
                "results": 100,
                "page": page,
            });
            let v = ask(http, reqwest::Method::POST, "/release", Some(body), None).await?;
            for r in v["results"].as_array().into_iter().flatten() {
                let Some(release) = release_of(r) else {
                    continue;
                };
                let on_a_day = (release.released.as_deref())
                    .is_some_and(|d| chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d").is_ok());
                if !on_a_day || out.iter().any(|d| d.release.id == release.id) {
                    continue;
                }
                let vns = (r["vns"].as_array().into_iter().flatten())
                    .filter_map(|v| {
                        Some(DatedVn {
                            id: v["id"].as_str()?.strip_prefix('v')?.parse().ok()?,
                            title: v["title"].as_str().unwrap_or_default().to_owned(),
                            cover: v["image"]["url"].as_str().map(str::to_owned),
                            cover_sexual: v["image"]["sexual"].as_f64().unwrap_or(0.0) as f32,
                        })
                    })
                    .collect();
                out.push(Dated { release, vns });
            }
            if !v["more"].as_bool().unwrap_or(false) {
                break;
            }
        }
    }
    out.sort_by(|a, b| a.release.released.cmp(&b.release.released));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock_http::{Resp, mock};

    /// A visual novel's screenshots read as VNDB gives them: how explicit
    /// each is, its size; one with no address left out.
    #[test]
    fn screenshots_read() {
        let v = json!({"results": [{"id": "v17", "screenshots": [
            {"url": "https://t.vndb.org/sf/01/101.jpg", "sexual": 0, "violence": 0.4,
             "dims": [1280, 720]},
            {"url": "https://t.vndb.org/sf/02/102.jpg", "sexual": 1.6, "violence": 0,
             "dims": [800, 600]},
            {"sexual": 0}
        ]}]});
        let shots = screenshots_of(&v);
        assert_eq!(shots.len(), 2);
        assert_eq!(shots[0].url, "https://t.vndb.org/sf/01/101.jpg");
        assert_eq!((shots[0].width, shots[0].height), (1280, 720));
        assert!(shots[0].safe() && !shots[1].safe());
        assert!(screenshots_of(&json!({"results": []})).is_empty());
    }

    /// A visual novel's English title shown (an official one first), its
    /// romanized main title kept beside it; with no English title, its
    /// main title as before.
    #[test]
    fn english_titles_first() {
        let v = json!({"id": "v17", "title": "Ranpu Doori", "alttitle": "ランプ通り",
            "titles": [{"lang": "ja", "title": "ランプ通り", "official": true},
                       {"lang": "en", "title": "Lamp Road (fan)", "official": false},
                       {"lang": "en", "title": "Lamp Street", "official": true}]});
        let vn = vn_of(&v).unwrap();
        assert_eq!(
            (
                vn.title.as_str(),
                vn.romaji.as_deref(),
                vn.alttitle.as_deref()
            ),
            ("Lamp Street", Some("Ranpu Doori"), Some("ランプ通り"))
        );
        let only = json!({"id": "v18", "title": "Night Tide", "titles": [{"lang": "en", "title": "Night Tide", "official": true}]});
        let vn = vn_of(&only).unwrap();
        assert_eq!(
            (vn.title.as_str(), vn.romaji.as_deref()),
            ("Night Tide", None)
        );
        let none = json!({"id": "v19", "title": "Yoru no Shio", "titles": [{"lang": "ja", "title": "夜の潮", "official": true}]});
        assert_eq!(vn_of(&none).unwrap().title, "Yoru no Shio");
    }

    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            *BASE.lock().unwrap() = None;
        }
    }

    #[test]
    fn plain_text_of_markup() {
        assert_eq!(
            plain("A [url=/v1]tale[/url] of [b]lamps[/b].[spoiler] It ends.[/spoiler]"),
            "A tale of lamps."
        );
    }

    /// VNDB's list of a store's games, part after part (each after the
    /// last release seen): each store page's visual novels.
    #[test]
    fn a_stores_games_part_after_part() {
        let _net = crate::mock_http::mocked();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let server = rt.block_on(mock(|req| {
            let body: Value = serde_json::from_slice(&req.body).unwrap();
            assert_eq!(body["sort"], "id");
            let first = body["filters"][0] == "extlink";
            match body["filters"][2][2].as_str() {
                _ if first => Resp::html(200, r#"{"more":true,"results":[
                    {"id":"r5","vns":[{"id":"v17"}],"extlinks":[{"name":"steam","id":"500140"},{"name":"gog","id":"lamp_street"}]},
                    {"id":"r9","vns":[{"id":"v18"}],"extlinks":[{"name":"steam","id":500141}]}]}"#),
                Some("r9") => Resp::html(200, r#"{"more":false,"results":[]}"#),
                other => panic!("unexpected {other:?}"),
            }
        }));
        *BASE.lock().unwrap() = Some(server);
        let _reset = Reset;
        let http = reqwest::Client::new();
        let (found, last, more) = rt.block_on(linked_page(&http, "steam", 0)).unwrap();
        assert_eq!(
            found,
            [
                ("500140".to_owned(), vec![17]),
                ("500141".to_owned(), vec![18])
            ]
        );
        assert_eq!((last, more), (9, true));
        let (found, last, more) = rt.block_on(linked_page(&http, "steam", 9)).unwrap();
        assert!(found.is_empty() && last == 9 && !more);
    }

    /// The calendar's releases: a week's, of your visual novels (asked by
    /// the hundred, each release once) or everything in a language; one
    /// VNDB dates only by month left out.
    #[test]
    fn releases_of_a_week() {
        let _net = crate::mock_http::mocked();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let asked: std::sync::Arc<std::sync::Mutex<Vec<Value>>> = Default::default();
        let log = asked.clone();
        let server = rt.block_on(mock(move |req| {
            let body: Value = serde_json::from_slice(&req.body).unwrap();
            log.lock().unwrap().push(body["filters"].clone());
            let release = |id: &str, on: &str, vn: &str| {
                json!({"id": id, "title": format!("Lamp Street {id}"), "released": on,
                    "patch": id == "r2", "languages": [{"lang": "en"}], "platforms": ["win"],
                    "vns": [{"id": vn, "title": "Ranpu Doori",
                             "image": {"url": "https://img.example/v17.jpg", "sexual": 0.2}}]})
            };
            let results = if body["page"] == 1 {
                vec![
                    release("r2", "2026-12-03", "v17"),
                    release("r1", "2026-11-30", "v17"),
                    release("r3", "2026-12", "v17"),
                ]
            } else {
                vec![release("r1", "2026-11-30", "v17")]
            };
            Resp::html(
                200,
                &json!({"more": body["page"] == 1, "results": results}).to_string(),
            )
        }));
        *BASE.lock().unwrap() = Some(server);
        let _reset = Reset;
        let http = reqwest::Client::new();
        let ids: Vec<u32> = (1..=101).collect();
        let found = rt
            .block_on(releases_between(
                &http,
                "2026-11-30",
                "2026-12-06",
                Some(&ids),
                "en",
            ))
            .unwrap();
        let got: Vec<(u32, &str, bool)> = found
            .iter()
            .map(|d| {
                (
                    d.release.id,
                    d.release.released.as_deref().unwrap(),
                    d.release.patch,
                )
            })
            .collect();
        assert_eq!(got, [(1, "2026-11-30", false), (2, "2026-12-03", true)]);
        assert_eq!(
            found[0].vns,
            [DatedVn {
                id: 17,
                title: "Ranpu Doori".into(),
                cover: Some("https://img.example/v17.jpg".into()),
                cover_sexual: 0.2,
            }]
        );
        let filters = asked.lock().unwrap().clone();
        // A hundred, then one: each its two pages.
        assert_eq!(filters.len(), 4);
        assert_eq!(filters[0][1][2][0], "or");
        assert_eq!(filters[0][1][2][100], json!(["id", "=", "v100"]));
        assert_eq!(filters[2][1][2], json!(["id", "=", "v101"]));
        assert_eq!(filters[0][2], json!(["released", ">=", "2026-11-30"]));
        // Everything, in English.
        asked.lock().unwrap().clear();
        rt.block_on(releases_between(
            &http,
            "2026-11-30",
            "2026-12-06",
            None,
            "en",
        ))
        .unwrap();
        assert_eq!(
            asked.lock().unwrap()[0],
            json!([
                "and",
                ["released", ">=", "2026-11-30"],
                ["released", "<=", "2026-12-06"],
                ["lang", "=", "en"]
            ])
        );
    }

    /// Visual novels' details asked by the hundred: a hundred VNDB didn't
    /// answer are said (to be asked again), the rest kept.
    #[test]
    fn details_in_part() {
        let _net = crate::mock_http::mocked();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let server = rt.block_on(mock(|req| {
            let body: Value = serde_json::from_slice(&req.body).unwrap();
            let first = body["filters"][1][2]
                .as_str()
                .unwrap_or_default()
                .to_owned();
            if first == "v101" {
                return Resp::html(500, "busy");
            }
            Resp::html(
                200,
                &json!({"results": [{"id": first, "title": "Lamp Street"}]}).to_string(),
            )
        }));
        *BASE.lock().unwrap() = Some(server);
        let _reset = Reset;
        let http = reqwest::Client::new();
        let ids: Vec<u32> = (1..=150).collect();
        let (found, unanswered) = rt.block_on(by_ids(&http, &ids)).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].id, 1);
        assert_eq!(unanswered, (101..=150).collect::<Vec<u32>>());
    }

    /// Read by their numbers, visual novels are marked as only for adults
    /// or not, as VNDB answers; not answered: read all the same, to be
    /// asked of again.
    #[test]
    fn by_ids_says_which_are_for_adults() {
        let _net = crate::mock_http::mocked();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let busy = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let server = rt.block_on(mock({
            let busy = busy.clone();
            move |req| {
                let body: Value = serde_json::from_slice(&req.body).unwrap();
                if body["filters"][0] == "and" {
                    if busy.load(std::sync::atomic::Ordering::Relaxed) {
                        return Resp::html(500, "busy");
                    }
                    assert_eq!(
                        body["filters"],
                        json!([
                            "and",
                            ["or", ["id", "=", "v17"], ["id", "=", "v18"]],
                            ["release", "=", ["minage", "=", 18]],
                            ["release", "!=", ["minage", "<", 18]]
                        ])
                    );
                    return Resp::html(200, &json!({"results": [{"id": "v18"}]}).to_string());
                }
                let of = |id: &str, title: &str| json!({"id": id, "title": title});
                Resp::html(
                    200,
                    &json!({"results": [of("v17", "Lamp Street"), of("v18", "Night Tide")]})
                        .to_string(),
                )
            }
        }));
        *BASE.lock().unwrap() = Some(server);
        let _reset = Reset;
        let http = reqwest::Client::new();
        let marks = |found: &[Vn]| -> Vec<(u32, Option<bool>, bool)> {
            (found.iter())
                .map(|v| (v.id, v.adults_only, v.is_adult()))
                .collect()
        };
        let (found, unanswered) = rt.block_on(by_ids(&http, &[17, 18])).unwrap();
        assert_eq!(
            marks(&found),
            [(17, Some(false), false), (18, Some(true), true)]
        );
        assert!(unanswered.is_empty());
        busy.store(true, std::sync::atomic::Ordering::Relaxed);
        let (found, unanswered) = rt.block_on(by_ids(&http, &[17, 18])).unwrap();
        assert_eq!(marks(&found), [(17, None, false), (18, None, false)]);
        assert_eq!(unanswered, [17, 18]);

        // By its releases, the same; and an explicit cover is 18+ too.
        let of = |ages: &[Option<u8>]| {
            let all: Vec<Release> = (ages.iter())
                .map(|&minage| Release {
                    minage,
                    ..Default::default()
                })
                .collect();
            adults_only(&all)
        };
        assert!(of(&[Some(18), None]) && !of(&[Some(18), Some(17)]));
        assert!(!of(&[]) && !of(&[None, Some(12)]));
        let vn = Vn {
            cover_sexual: 1.5,
            adults_only: Some(false),
            ..Default::default()
        };
        assert!(vn.is_adult());
    }

    /// VNDB's own answer (its API, over the network): of its visual novels
    /// by number, some only for adults, some not, as their releases say.
    /// With ONLINE_QUERY set (any), as `live_vndb`.
    #[test]
    #[ignore = "network"]
    fn live_only_for_adults() {
        if std::env::var_os("ONLINE_QUERY").is_none() {
            return;
        }
        let _net = crate::mock_http::mocked();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let http = reqwest::Client::new();
        let ids: Vec<u32> = (1..=30).collect();
        let (found, unanswered) = rt.block_on(by_ids(&http, &ids)).unwrap();
        assert!(unanswered.is_empty());
        let (adults, others): (Vec<&Vn>, Vec<&Vn>) =
            found.iter().partition(|v| v.adults_only == Some(true));
        println!("{} only for adults, {} not", adults.len(), others.len());
        assert!(adults.len() > 3 && others.len() > 3);
        for v in [adults[0], adults[1], others[0], others[1]] {
            let (read, _) = rt.block_on(details(&http, v.id)).unwrap();
            assert_eq!(read.adults_only, v.adults_only, "v{}", v.id);
        }
    }

    /// Discover narrowed: each choice as VNDB's filter (lengths and
    /// platforms: any wanted, none not; tags: all wanted, none not; your
    /// list's labels: your user's).
    #[test]
    fn discover_narrowed_as_vndbs_filters() {
        let mut a = Ask {
            olang: Some("ja".into()),
            from_year: Some(2010),
            to_year: Some(2015),
            ratings: Scores {
                min: Some(70),
                max: Some(85),
            },
            devstatus: Some(0),
            user: Some("u7".into()),
            ..Default::default()
        };
        assert!(a.narrowed());
        cycle(&mut a.lengths, &3);
        cycle(&mut a.lengths, &4);
        cycle(&mut a.lengths, &5);
        cycle(&mut a.lengths, &5);
        cycle(&mut a.platforms, &"win".to_owned());
        a.tags
            .push(("g96".into(), "Romance".into(), Choice::Include));
        a.tags.push(("g7".into(), "Horror".into(), Choice::Exclude));
        cycle(&mut a.labels, &2);
        let got = serde_json::to_string(&a.narrowing()).unwrap();
        assert_eq!(
            got,
            serde_json::to_string(&json!([
                ["olang", "=", "ja"],
                ["released", ">=", "2010-01-01"],
                ["released", "<=", "2015-12-31"],
                ["or", ["length", "=", 3], ["length", "=", 4]],
                ["length", "!=", 5],
                ["platform", "=", "win"],
                ["tag", "=", "g96"],
                ["tag", "!=", "g7"],
                ["rating", ">=", 70],
                ["rating", "<=", 85],
                ["devstatus", "=", 0],
                ["label", "=", ["u7", 2]]
            ]))
            .unwrap()
        );
        // (Round again: let go.)
        cycle(&mut a.labels, &2);
        cycle(&mut a.labels, &2);
        assert!(a.labels.is_empty());
        a.clear_narrowing();
        assert!(!a.narrowed() && a.user.as_deref() == Some("u7"));
    }

    /// On sale: those found on sale, by id (none found: nothing).
    #[test]
    fn on_sale_narrows_by_id() {
        let mut a = Ask {
            on_sale: true,
            ..Default::default()
        };
        assert!(a.narrowed());
        assert_eq!(
            serde_json::to_string(&a.narrowing()).unwrap(),
            r#"[["and",["id","=","v1"],["id","!=","v1"]]]"#
        );
        a.sale_ids = vec![17, 2002];
        assert_eq!(
            serde_json::to_string(&a.narrowing()).unwrap(),
            r#"[["or",["id","=","v17"],["id","=","v2002"]]]"#
        );
        a.clear_narrowing();
        assert!(!a.on_sale && a.sale_ids.is_empty());
    }

    #[test]
    fn a_stores_name_without_its_patch_words() {
        assert_eq!(bare_title("Lamp Street 18+ Patch (Steam)"), "Lamp Street");
        assert_eq!(
            bare_title("Lamp Street: Night - Adult Patch"),
            "Lamp Street: Night"
        );
        assert_eq!(bare_title("Night Tide [Digital Edition]"), "Night Tide");
        assert_eq!(bare_title("İzmir Lights Patch"), "İzmir Lights");
        assert_eq!(squeezed("Lamp Street!"), squeezed("lamp-street"));
    }

    /// JAST's games' visual novels: VNDB's links to JAST; one it doesn't
    /// link, by its name (when VNDB's best match is that title).
    #[test]
    fn jasts_games_visual_novels() {
        let _net = crate::mock_http::mocked();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let server = rt.block_on(mock(|req| {
            let body: Value = serde_json::from_slice(&req.body).unwrap();
            match req.target.as_str() {
                "/release" => {
                    assert!(body["filters"].to_string().contains("jastusa"));
                    Resp::html(200, r#"{"more":false,"results":[
                        {"vns":[{"id":"v17"}],"extlinks":[{"name":"jastusa","id":"lamp001"},{"name":"steam","id":"5"}]}]}"#)
                }
                "/vn" => match body["filters"][2].as_str() {
                    Some("Lamp Street Night") => Resp::html(200, r#"{"results":[{"id":"v18","title":"Lamp Street: Night"}]}"#),
                    Some("Night Tide") => Resp::html(200, r#"{"results":[{"id":"v19","title":"Night Tide Remembered"}]}"#),
                    other => panic!("unexpected search {other:?}"),
                },
                other => panic!("unexpected {other}"),
            }
        }));
        *BASE.lock().unwrap() = Some(server);
        let _reset = Reset;
        let http = reqwest::Client::new();
        let products = [
            ("lamp001".to_owned(), "Lamp Street".to_owned()),
            (
                "lampn_patch".to_owned(),
                "Lamp Street Night 18+ Patch".to_owned(),
            ),
            ("tide002".to_owned(), "Night Tide (Steam)".to_owned()),
        ];
        let (found, searched) = rt
            .block_on(of_store(&http, "jastusa", &products, &Searched::default()))
            .unwrap();
        assert_eq!(found.get("lamp001"), Some(&17));
        assert_eq!(found.get("lampn_patch"), Some(&18));
        assert_eq!(found.get("tide002"), None, "not the same title: not taken");
        assert_eq!(searched, ["lampn_patch", "tide002"]);
        // Looked for before: not again (the stand-in would panic), what was
        // found kept; a store of all sorts' (itch.io's): only patches.
        let before = Searched {
            codes: searched.into_iter().collect(),
            found: [("lampn_patch".to_owned(), 18)].into(),
            patches_only: false,
        };
        let (again, none) = rt
            .block_on(of_store(&http, "jastusa", &products, &before))
            .unwrap();
        assert_eq!(
            (again.get("lampn_patch"), again.get("tide002")),
            (Some(&18), None)
        );
        assert!(none.is_empty());
        let patches = Searched {
            patches_only: true,
            ..Default::default()
        };
        let (_, looked) = rt
            .block_on(of_store(&http, "jastusa", &products[2..], &patches))
            .unwrap();
        assert!(looked.is_empty(), "not a patch: not looked for");
    }

    /// Found, its details (its releases' stores), your list read and
    /// changed: as VNDB answers.
    #[test]
    fn reads_vndb() {
        let _net = crate::mock_http::mocked();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let server = rt.block_on(mock(|req| {
            let body: Value = serde_json::from_slice(&req.body).unwrap_or_default();
            let path = req.target.split('?').next().unwrap();
            match (req.method.as_str(), path) {
                ("POST", "/vn") if body["filters"].to_string().contains("search") => {
                    assert_eq!(body["sort"], "searchrank");
                    Resp::html(200, &json!({"more": false, "results": [
                        {"id": "v17", "title": "Lamp Street", "alttitle": "ランプ通り",
                         "image": {"url": "https://t.vndb.org/cv/1.jpg", "sexual": 0.0, "violence": 0.0},
                         "rating": 81.5, "votecount": 900, "length_minutes": 1800, "released": "2012-03-01",
                         "developers": [{"name": "Lantern Works"}],
                         "tags": [{"name": "Mystery", "rating": 2.5, "spoiler": 0, "category": "cont"},
                                  {"name": "A twist", "rating": 2.9, "spoiler": 2, "category": "cont"},
                                  {"name": "Romance", "rating": 2.8, "spoiler": 0, "category": "cont"}],
                         "languages": ["en", "ja"], "platforms": ["win"], "olang": "ja"},
                        {"id": "v18", "title": "Plum Lantern",
                         "image": {"url": "https://t.vndb.org/cv/2.jpg", "sexual": 2.0, "violence": 0.0}}
                    ]}).to_string())
                }
                ("POST", "/vn") => Resp::html(200, &json!({"results": [
                    {"id": "v17", "title": "Lamp Street", "description": "A [b]long[/b] night.",
                     "image": {"url": "https://t.vndb.org/cv/1.jpg", "sexual": 0.0}}]}).to_string()),
                ("POST", "/release") => Resp::html(200, &json!({"results": [
                    {"id": "r5", "title": "Lamp Street", "platforms": ["win"], "languages": [{"lang": "en"}],
                     "minage": 12, "official": true, "patch": false, "freeware": false,
                     "extlinks": [{"name": "steam", "id": "500140"}, {"name": "gog", "id": "lamp_street"}, {"name": "gogdb", "id": "1207"}]},
                    {"id": "r9", "title": "Lamp Street Spanish Patch", "released": "2024-02-01", "platforms": ["win"],
                     "languages": [{"lang": "es"}], "minage": 18, "official": false, "patch": true, "freeware": true,
                     "extlinks": [{"name": "website", "label": "Official website", "url": "https://patches.example/lamp"},
                                  {"name": "x", "label": "Odd", "url": "mailto:someone@example.com"}]}
                ]}).to_string()),
                ("GET", "/authinfo") => {
                    assert_eq!(req.headers.get("authorization").map(String::as_str), Some("token tok"));
                    Resp::html(200, &json!({"id": "u7", "username": "reader", "permissions": ["listread", "listwrite"]}).to_string())
                }
                ("POST", "/ulist") => Resp::html(200, &json!({"more": false, "results": [
                    {"id": "v17", "vote": 80, "labels": [{"id": 2}, {"id": 7}],
                     "started": "2026-12-05", "finished": null, "notes": "The bridge!"}]}).to_string()),
                ("PATCH", "/ulist/v17") => {
                    if let Some(n) = body.get("notes") {
                        assert!(n.is_null(), "cleared, and nothing else said");
                        assert_eq!(body.as_object().unwrap().len(), 1);
                        return Resp::html(204, "");
                    }
                    assert_eq!(body["labels_set"], json!([1]));
                    assert_eq!(body["vote"], json!(90));
                    assert_eq!(body["started"], json!("2027-01-02"));
                    assert!(body.get("finished").is_none(), "left as it is");
                    Resp::html(204, "")
                }
                other => panic!("unexpected {other:?}"),
            }
        }));
        *BASE.lock().unwrap() = Some(server);
        let _reset = Reset;
        let http = reqwest::Client::new();
        let a = Ask {
            words: "lamp".into(),
            ..Default::default()
        };
        let (found, more) = rt.block_on(find(&http, &a, 1)).unwrap();
        assert!(!more);
        assert_eq!(found.len(), 1, "the explicit cover's left out");
        let v = &found[0];
        assert_eq!(
            (v.id, v.url().as_str(), v.year()),
            (17, "https://vndb.org/v17", Some("2012"))
        );
        assert_eq!(v.tags, ["Romance", "Mystery"], "no spoilers, best first");
        assert_eq!(v.length_label().as_deref(), Some("30 h"));
        let with_adult = Ask { adult: true, ..a };
        assert_eq!(rt.block_on(find(&http, &with_adult, 1)).unwrap().0.len(), 2);

        let (vn, releases) = rt.block_on(details(&http, 17)).unwrap();
        assert_eq!(vn.description.as_deref(), Some("A long night."));
        assert_eq!(releases[0].steam, Some(500140));
        assert_eq!(releases[0].gog.as_deref(), Some("lamp_street"));
        assert_eq!(releases[0].gog_id, Some(1207));
        // A patch: its page kept (what isn't a web page left out).
        assert!(releases[1].patch && !releases[1].official);
        assert_eq!(
            releases[1].links,
            [(
                "Official website".to_owned(),
                "https://patches.example/lamp".to_owned()
            )]
        );

        let me = rt.block_on(account(&http, "tok")).unwrap();
        assert_eq!((me.user.as_str(), me.can_write), ("u7", true));
        let l = rt.block_on(list(&http, "tok", "u7")).unwrap();
        let entry = ListEntry {
            label: Some(Label::Finished),
            vote: Some(80),
            started: Some("2026-12-05".into()),
            finished: None,
            notes: Some("The bridge!".into()),
        };
        assert_eq!(l, [(17, entry.clone())]);
        let now = |id| rt.block_on(super::entry(&http, "tok", "u7", id)).unwrap();
        assert_eq!((now(17), now(18)), (Some(entry), None));
        let to = Set {
            label: Some(Label::Playing),
            vote: Some(90),
            started: Some("2027-01-02".into()),
            ..Default::default()
        };
        rt.block_on(set(&http, "tok", 17, &to)).unwrap();
        let clear = Set {
            notes: Some(String::new()),
            ..Default::default()
        };
        rt.block_on(set(&http, "tok", 17, &clear)).unwrap();
    }

    /// Playing one starts it, finishing one you were playing finishes it;
    /// what the list has stays.
    #[test]
    fn labels_fill_in_dates() {
        let e = |label| ListEntry {
            label,
            ..Default::default()
        };
        let day = || Some("2027-01-02".to_owned());
        let days = |e: &ListEntry, to| e.days_for(to, "2027-01-02");
        assert_eq!(days(&e(None), Label::Playing), (day(), None));
        assert_eq!(
            days(&e(Some(Label::Wishlist)), Label::Playing),
            (day(), None)
        );
        assert_eq!(
            days(&e(Some(Label::Playing)), Label::Finished),
            (None, day())
        );
        assert_eq!(
            days(&e(Some(Label::Stalled)), Label::Finished),
            (None, day())
        );
        // Finished some other time, or played again.
        assert_eq!(days(&e(None), Label::Finished), (None, None));
        assert_eq!(
            days(&e(Some(Label::Finished)), Label::Playing),
            (None, None)
        );
        assert_eq!(days(&e(Some(Label::Playing)), Label::Stalled), (None, None));
        let dated = ListEntry {
            started: Some("2020-01-01".into()),
            finished: Some("2020-01-05".into()),
            ..e(Some(Label::Playing))
        };
        assert_eq!(days(&dated, Label::Playing), (None, None));
        assert_eq!(days(&dated, Label::Finished), (None, None));
    }

    /// The real VNDB: a search, and a visual novel's releases (counts only).
    #[test]
    #[ignore = "network"]
    fn live_vndb() {
        let Ok(q) = std::env::var("ONLINE_QUERY") else {
            return;
        };
        let rt = tokio::runtime::Runtime::new().unwrap();
        let http = reqwest::Client::new();
        let a = Ask {
            words: q,
            ..Default::default()
        };
        let (found, _) = rt.block_on(find(&http, &a, 1)).unwrap();
        println!("{} found; first v{}", found.len(), found[0].id);
        let (vn, releases) = rt.block_on(details(&http, found[0].id)).unwrap();
        println!(
            "{} releases, {} on Steam, {} on GOG; {} tags",
            releases.len(),
            releases.iter().filter(|r| r.steam.is_some()).count(),
            releases.iter().filter(|r| r.gog.is_some()).count(),
            vn.tags.len()
        );
        assert!(!releases.is_empty());
        let (popular, more) = rt.block_on(find(&http, &Ask::default(), 1)).unwrap();
        let adult = Ask {
            adult: true,
            ..Default::default()
        };
        println!(
            "with 18+: {}",
            rt.block_on(find(&http, &adult, 1)).unwrap().0.len()
        );
        println!("popular: {} ({more})", popular.len());
        assert!(popular.len() >= 20);
    }

    /// The real VNDB, for the library's calendar: this week's releases in
    /// English, then one of their visual novels' alone (counts and dates
    /// only). A few requests. With ONLINE_QUERY set (any), as `live_vndb`.
    #[test]
    #[ignore = "network"]
    fn live_releases_between() {
        if std::env::var_os("ONLINE_QUERY").is_none() {
            return;
        }
        let rt = tokio::runtime::Runtime::new().unwrap();
        let http = reqwest::Client::new();
        let today = chrono::Local::now().date_naive();
        let (from, to) = (
            (today - chrono::Days::new(7)).to_string(),
            today.to_string(),
        );
        let all = rt
            .block_on(releases_between(&http, &from, &to, None, "en"))
            .unwrap();
        let days: std::collections::BTreeSet<&str> = (all.iter())
            .filter_map(|d| d.release.released.as_deref())
            .collect();
        println!(
            "{} releases in English {from} to {to}, on {} days; {} patches, {} 18+",
            all.len(),
            days.len(),
            all.iter().filter(|d| d.release.patch).count(),
            all.iter().filter(|d| d.release.minage == Some(18)).count()
        );
        assert!(!all.is_empty());
        assert!(
            days.iter()
                .all(|d| (from.as_str()..=to.as_str()).contains(d))
        );
        let one = all[0].vns[0].id;
        let mine = rt
            .block_on(releases_between(&http, &from, &to, Some(&[one]), "en"))
            .unwrap();
        println!("v{one}: {} of them", mine.len());
        assert!(!mine.is_empty());
        assert!(mine.iter().all(|d| d.vns.iter().any(|v| v.id == one)));
    }
}
