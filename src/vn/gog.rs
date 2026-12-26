//! GOG: signing in (GOG's own sign-in page, as its Galaxy client and other
//! launchers use it; the address it ends on pasted back), the games you
//! own, and a game's files — from GOG's content system (what Galaxy
//! installs from: each file in compressed chunks, no installer to run), or
//! its installers when that has none.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde_json::Value;

/// GOG Galaxy's client, as launchers sign in with it.
const CLIENT_ID: &str = "46899977096215655";
const CLIENT_SECRET: &str = "9d85c43b1482497dbbce61f6e4aa173a433796eeae2ca8c5f6129f2dc4de46d9";
/// Where GOG's sign-in ends (its address has the code).
pub const REDIRECT: &str = "https://embed.gog.com/on_login_success?origin=client";

/// A stand-in for GOG's hosts, for tests (each host a path under it).
#[cfg_attr(not(test), allow(dead_code))]
pub static BASE: Mutex<Option<String>> = Mutex::new(None);

fn host(name: &str) -> String {
    local(&format!("https://{name}"))
}

/// An address GOG gave, at the stand-in in tests.
fn local(url: &str) -> String {
    #[cfg(test)]
    if let Some(b) = BASE.lock().unwrap().clone() {
        return url.replacen("https://", &format!("{b}/"), 1);
    }
    url.to_owned()
}

/// GOG's sign-in page.
pub fn sign_in_url() -> String {
    let mut u = url::Url::parse("https://auth.gog.com/auth").unwrap();
    u.query_pairs_mut()
        .append_pair("client_id", CLIENT_ID)
        .append_pair("redirect_uri", REDIRECT)
        .append_pair("response_type", "code")
        .append_pair("layout", "client2");
    u.into()
}

/// The code in what's pasted: the address the sign-in ended on, or the
/// code itself.
pub fn code_of(pasted: &str) -> Option<String> {
    let p = pasted.trim();
    if p.is_empty() {
        return None;
    }
    if let Ok(u) = url::Url::parse(p) {
        return u
            .query_pairs()
            .find(|(k, _)| k == "code")
            .map(|(_, v)| v.into_owned())
            .filter(|c| !c.is_empty());
    }
    (!p.contains(char::is_whitespace) && p.len() > 10).then(|| p.to_owned())
}

/// Being signed in: the tokens, when they run out.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Tokens {
    pub access: String,
    pub refresh: String,
    /// Unix time.
    pub expires_at: i64,
    pub user_id: String,
}

impl Tokens {
    /// Whether it needs refreshing (within a minute of running out).
    pub fn stale(&self) -> bool {
        chrono::Utc::now().timestamp() + 60 >= self.expires_at
    }
}

async fn token_of(http: &reqwest::Client, grant: &[(&str, &str)]) -> Result<Tokens> {
    let mut q = vec![("client_id", CLIENT_ID), ("client_secret", CLIENT_SECRET)];
    q.extend_from_slice(grant);
    let resp = http
        .get(format!("{}/token", host("auth.gog.com")))
        .query(&q)
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .context("couldn't reach GOG")?;
    let status = resp.status();
    let v: Value = resp.json().await.unwrap_or_default();
    let Some(access) = v["access_token"].as_str() else {
        let why = v["error_description"]
            .as_str()
            .or(v["error"].as_str())
            .unwrap_or("");
        bail!(
            "GOG didn't sign you in ({status}{}{why})",
            if why.is_empty() { "" } else { ": " }
        );
    };
    Ok(Tokens {
        access: access.to_owned(),
        refresh: v["refresh_token"].as_str().unwrap_or_default().to_owned(),
        expires_at: chrono::Utc::now().timestamp() + v["expires_in"].as_i64().unwrap_or(3600),
        user_id: match &v["user_id"] {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        },
    })
}

/// Signed in with the sign-in's code.
pub async fn sign_in(http: &reqwest::Client, code: &str) -> Result<Tokens> {
    token_of(
        http,
        &[
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", REDIRECT),
        ],
    )
    .await
}

/// New tokens for old.
pub async fn refresh(http: &reqwest::Client, refresh: &str) -> Result<Tokens> {
    token_of(
        http,
        &[("grant_type", "refresh_token"), ("refresh_token", refresh)],
    )
    .await
}

async fn get(http: &reqwest::Client, url: &str, access: Option<&str>) -> Result<reqwest::Response> {
    let mut req = http.get(url).timeout(Duration::from_secs(60));
    if let Some(a) = access {
        req = req.bearer_auth(a);
    }
    let resp = req.send().await.context("couldn't reach GOG")?;
    let status = resp.status();
    if status == reqwest::StatusCode::UNAUTHORIZED {
        bail!("GOG signed you out (sign in again in Settings)");
    }
    if !status.is_success() {
        bail!("GOG returned HTTP {status}");
    }
    Ok(resp)
}

async fn json(http: &reqwest::Client, url: &str, access: Option<&str>) -> Result<Value> {
    get(http, url, access)
        .await?
        .json()
        .await
        .context("GOG sent an unexpected response")
}

/// Your name on GOG.
pub async fn user_name(http: &reqwest::Client, access: &str) -> Result<String> {
    let v = json(
        http,
        &format!("{}/userData.json", host("embed.gog.com")),
        Some(access),
    )
    .await?;
    Ok(v["username"].as_str().unwrap_or("GOG").to_owned())
}

/// A game you own on GOG.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Owned {
    pub id: u64,
    pub title: String,
    /// Its store page's name ("lamp_street"), as VNDB links it.
    pub slug: String,
}

/// The games you own.
pub async fn owned(http: &reqwest::Client, access: &str) -> Result<Vec<Owned>> {
    let mut out = Vec::new();
    let mut page = 1;
    loop {
        let url = format!(
            "{}/account/getFilteredProducts?mediaType=1&page={page}",
            host("embed.gog.com")
        );
        let v = json(http, &url, Some(access)).await?;
        for p in v["products"].as_array().into_iter().flatten() {
            let Some(id) = p["id"].as_u64() else { continue };
            let slug = p["slug"].as_str().map(str::to_owned).unwrap_or_else(|| {
                // ("/en/game/lamp_street")
                p["url"]
                    .as_str()
                    .and_then(|u| u.rsplit('/').next())
                    .unwrap_or_default()
                    .to_owned()
            });
            out.push(Owned {
                id,
                title: p["title"].as_str().unwrap_or_default().to_owned(),
                slug,
            });
        }
        let pages = v["totalPages"].as_u64().unwrap_or(1);
        if page as u64 >= pages || page >= 100 {
            break;
        }
        page += 1;
    }
    Ok(out)
}

// ── The content system (Galaxy's) ──────────────────────────────────────

/// A build of a game, for an OS.
#[derive(Clone, Debug, PartialEq)]
pub struct Build {
    pub id: String,
    pub os: String,
    pub version: String,
    /// Its manifest.
    link: String,
}

/// A game's builds for `os` ("windows", "osx", "linux"): the newest first
/// (only those Galaxy's newer format has).
pub async fn builds(
    http: &reqwest::Client,
    access: Option<&str>,
    product: u64,
    os: &str,
) -> Result<Vec<Build>> {
    let url = format!(
        "{}/products/{product}/os/{os}/builds?generation=2",
        host("content-system.gog.com")
    );
    let v = json(http, &url, access).await?;
    Ok((v["items"].as_array().into_iter().flatten())
        .filter(|b| b["generation"].as_u64() == Some(2))
        .filter(|b| b["public"].as_bool() != Some(false))
        .filter(|b| b["branch"].is_null())
        .filter_map(|b| {
            Some(Build {
                id: b["build_id"]
                    .as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| b["build_id"].to_string()),
                os: os.to_owned(),
                version: b["version_name"].as_str().unwrap_or_default().to_owned(),
                link: b["link"].as_str()?.to_owned(),
            })
        })
        .collect())
}

/// A file of a build, and the chunks it's made of.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DepotFile {
    /// Where it goes (relative, with "/").
    pub path: String,
    pub chunks: Vec<Chunk>,
    pub executable: bool,
    /// Its part of the depot's small files' container, when it's there.
    pub in_container: Option<(u64, u64)>,
    /// The product whose depot it's in (whose link to ask for).
    pub product: u64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Chunk {
    pub compressed_md5: String,
    pub size: u64,
    pub compressed_size: u64,
}

impl DepotFile {
    pub fn size(&self) -> u64 {
        match self.in_container {
            Some((_, size)) if self.chunks.is_empty() => size,
            _ => self.chunks.iter().map(|c| c.size).sum(),
        }
    }
}

/// What a build is: its folder's name, its files, and the small files'
/// containers (by product).
#[derive(Clone, Debug, Default)]
pub struct Contents {
    pub install_dir: String,
    pub files: Vec<DepotFile>,
    pub containers: Vec<(u64, Vec<Chunk>)>,
    /// The product it's for (its `goggame-<id>.info` says how it starts).
    pub base_product: u64,
}

impl Contents {
    pub fn size(&self) -> u64 {
        self.files.iter().map(DepotFile::size).sum()
    }

    /// Only the files of the products `keep` keeps (the game's, its DLC
    /// wanted).
    pub fn only(&mut self, keep: impl Fn(u64) -> bool) {
        self.files.retain(|f| keep(f.product));
        self.containers.retain(|(p, _)| keep(*p));
    }

    /// The products it has files of (the game's, and its DLC's).
    pub fn products(&self) -> Vec<u64> {
        let mut p: Vec<u64> = self.files.iter().map(|f| f.product).collect();
        p.sort_unstable();
        p.dedup();
        p
    }

    /// A DLC taken out of a game in `dir`: its files deleted, but for those
    /// a product kept (`kept`) has too (the DLC's had replaced them): those
    /// are what's to be downloaded again, the kept product's.
    pub fn take_out(&self, dlc: u64, kept: &[u64], dir: &Path) -> Result<Contents> {
        let theirs: std::collections::HashSet<&str> = (self.files.iter())
            .filter(|f| kept.contains(&f.product))
            .map(|f| f.path.as_str())
            .collect();
        let mut again: Vec<String> = Vec::new();
        for f in self.files.iter().filter(|f| f.product == dlc) {
            if theirs.contains(f.path.as_str()) {
                again.push(f.path.clone());
            } else {
                match std::fs::remove_file(dir.join(&f.path)) {
                    Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
                    _ => {}
                }
            }
        }
        let mut back = self.clone();
        back.files
            .retain(|f| kept.contains(&f.product) && again.contains(&f.path));
        back.containers.retain(|(p, _)| kept.contains(p));
        Ok(back)
    }
}

/// Everything you own on GOG: games and DLC (their products).
pub async fn owned_ids(
    http: &reqwest::Client,
    access: &str,
) -> Result<std::collections::HashSet<u64>> {
    let v = json(
        http,
        &format!("{}/user/data/games", host("embed.gog.com")),
        Some(access),
    )
    .await?;
    Ok((v["owned"].as_array().into_iter().flatten())
        .filter_map(Value::as_u64)
        .collect())
}

/// A game's DLC on GOG.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Dlc {
    pub id: u64,
    pub title: String,
    /// Its store page's name ("lamp_street_unrated").
    pub slug: String,
}

impl Dlc {
    pub fn store_url(&self) -> String {
        format!("https://www.gog.com/en/game/{}", self.slug)
    }
}

/// A game's DLC (GOG's store's list of it).
pub async fn dlcs(http: &reqwest::Client, product: u64) -> Result<Vec<Dlc>> {
    let url = format!(
        "{}/products/{product}?expand=expanded_dlcs",
        host("api.gog.com")
    );
    let v = json(http, &url, None).await?;
    Ok((v["expanded_dlcs"].as_array().into_iter().flatten())
        .filter_map(|d| {
            Some(Dlc {
                id: d["id"].as_u64()?,
                title: d["title"].as_str().unwrap_or("DLC").to_owned(),
                slug: d["slug"].as_str().unwrap_or_default().to_owned(),
            })
        })
        .collect())
}

/// Galaxy's manifests are zlib'd JSON (or, some, plain).
fn unzlib(bytes: &[u8]) -> Result<Value> {
    let mut out = Vec::new();
    let text = if flate2::read::ZlibDecoder::new(bytes)
        .read_to_end(&mut out)
        .is_ok()
    {
        out
    } else {
        bytes.to_vec()
    };
    serde_json::from_slice(&text).context("couldn't read GOG's manifest")
}

/// "ab/cd/abcd…": where a chunk or manifest is.
fn galaxy_path(hash: &str) -> String {
    match (hash.get(..2), hash.get(2..4)) {
        (Some(a), Some(b)) => format!("{a}/{b}/{hash}"),
        _ => hash.to_owned(),
    }
}

fn chunks_of(v: &Value) -> Vec<Chunk> {
    (v.as_array().into_iter().flatten())
        .filter_map(|c| {
            Some(Chunk {
                compressed_md5: c["compressedMd5"].as_str()?.to_owned(),
                size: c["size"].as_u64().unwrap_or(0),
                compressed_size: c["compressedSize"].as_u64().unwrap_or(0),
            })
        })
        .collect()
}

/// Whether a depot of these languages is wanted, for `language` ("en").
fn language_fits(languages: &[&str], language: &str) -> bool {
    languages.is_empty()
        || languages.iter().any(|l| {
            *l == "*" || l.eq_ignore_ascii_case(language) || l.split('-').next() == Some(language)
        })
}

/// A build's contents in `language` (its depots of it, and those of all).
pub async fn contents(http: &reqwest::Client, build: &Build, language: &str) -> Result<Contents> {
    let bytes = get(http, &local(&build.link), None).await?.bytes().await?;
    let m = unzlib(&bytes)?;
    let base_product = match &m["baseProductId"] {
        Value::String(s) => s.parse().unwrap_or(0),
        v => v.as_u64().unwrap_or(0),
    };
    let mut out = Contents {
        install_dir: m["installDirectory"].as_str().unwrap_or("Game").to_owned(),
        base_product,
        ..Default::default()
    };
    let depots: Vec<&Value> = m["depots"].as_array().into_iter().flatten().collect();
    // English when nothing's in the language asked for.
    let any_fits = depots.iter().any(|d| {
        let l: Vec<&str> = (d["languages"].as_array().into_iter().flatten())
            .filter_map(|l| l.as_str())
            .collect();
        !l.contains(&"*") && language_fits(&l, language)
    });
    let language = if any_fits { language } else { "en" };
    for d in depots {
        let languages: Vec<&str> = (d["languages"].as_array().into_iter().flatten())
            .filter_map(|l| l.as_str())
            .collect();
        if !language_fits(&languages, language) {
            continue;
        }
        let product = match &d["productId"] {
            Value::String(s) => s.parse().unwrap_or(base_product),
            v => v.as_u64().unwrap_or(base_product),
        };
        let Some(hash) = d["manifest"].as_str() else {
            continue;
        };
        let url = format!(
            "{}/content-system/v2/meta/{}",
            host("cdn.gog.com"),
            galaxy_path(hash)
        );
        let bytes = get(http, &url, None).await?.bytes().await?;
        let depot = unzlib(&bytes)?;
        let depot = &depot["depot"];
        for item in depot["items"].as_array().into_iter().flatten() {
            if item["type"].as_str() != Some("DepotFile") {
                continue;
            }
            let Some(path) = item["path"].as_str() else {
                continue;
            };
            let flags: Vec<&str> = (item["flags"].as_array().into_iter().flatten())
                .filter_map(|f| f.as_str())
                .collect();
            out.files.push(DepotFile {
                path: path.replace('\\', "/").trim_start_matches('/').to_owned(),
                chunks: chunks_of(&item["chunks"]),
                executable: flags.contains(&"executable"),
                in_container: item["sfcRef"]["offset"]
                    .as_u64()
                    .zip(item["sfcRef"]["size"].as_u64()),
                product,
            });
        }
        if let Some(c) = depot["smallFilesContainer"]["chunks"].as_array() {
            out.containers
                .push((product, chunks_of(&Value::Array(c.clone()))));
        }
    }
    if out.files.is_empty() {
        bail!("GOG's build has no files in that language");
    }
    Ok(out)
}

/// Where a product's chunks are downloaded from (GOG's CDNs, signed for
/// you: only for what you own).
#[derive(Clone, Debug)]
pub struct Link {
    format: String,
    params: serde_json::Map<String, Value>,
}

impl Link {
    /// A chunk's address.
    pub fn chunk(&self, compressed_md5: &str) -> String {
        let mut params = self.params.clone();
        let path = params
            .get("path")
            .and_then(|p| p.as_str())
            .unwrap_or("")
            .trim_end_matches('/');
        let path = format!("{path}/{}", galaxy_path(compressed_md5));
        params.insert("path".into(), Value::String(path));
        let mut url = self.format.clone();
        for (k, v) in &params {
            let v = match v {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            };
            url = url.replace(&format!("{{{k}}}"), &v);
        }
        url
    }
}

pub async fn secure_link(http: &reqwest::Client, access: &str, product: u64) -> Result<Link> {
    let url = format!(
        "{}/products/{product}/secure_link?_version=2&generation=2&path=/",
        host("content-system.gog.com")
    );
    let v = json(http, &url, Some(access)).await?;
    let mut urls: Vec<&Value> = v["urls"].as_array().into_iter().flatten().collect();
    urls.sort_by_key(|u| std::cmp::Reverse(u["priority"].as_i64().unwrap_or(0)));
    let u = urls
        .into_iter()
        .find(|u| u["fallback_only"].as_bool() != Some(true))
        .or_else(|| v["urls"].get(0))
        .context("GOG didn't provide a download (do you own it?)")?;
    Ok(Link {
        format: u["url_format"]
            .as_str()
            .unwrap_or("{base_url}{path}")
            .to_owned(),
        params: u["parameters"].as_object().cloned().unwrap_or_default(),
    })
}

/// How a download's going: bytes done of all, why it's waiting (to try
/// again), and whether it's been stopped.
#[derive(Default)]
pub struct Progress {
    pub total: AtomicU64,
    pub done: AtomicU64,
    pub cancel: AtomicBool,
    pub note: Mutex<Option<String>>,
}

impl Progress {
    pub fn fraction(&self) -> f32 {
        let total = self.total.load(Ordering::Relaxed);
        if total == 0 {
            return 0.0;
        }
        self.done.load(Ordering::Relaxed) as f32 / total as f32
    }

    /// Why it's waiting, when it is ("couldn't reach it (…); trying again
    /// in 20 s").
    pub fn note(&self) -> Option<String> {
        self.note.lock().unwrap().clone()
    }

    /// `wait` waited out, `why` said meanwhile, before a download that
    /// failed for a passing reason is tried again (an error if it's
    /// cancelled meanwhile).
    pub async fn wait_to_retry(&self, why: &anyhow::Error, wait: Duration) -> Result<()> {
        let again = crate::net::said_wait(wait);
        tracing::warn!("downloading: {why:#}; trying again {again}");
        *self.note.lock().unwrap() =
            Some(format!("{}. Trying again {again}", crate::net::brief(why)));
        crate::net::wait_unless(wait, &self.cancel).await;
        *self.note.lock().unwrap() = None;
        if self.cancel.load(Ordering::Relaxed) {
            bail!("cancelled");
        }
        Ok(())
    }
}

/// A chunk of a build, tried again while the connection fails it (each
/// is fetched whole: up to about half an hour of failures in a row). Not
/// the client GOG's asked with (its 30 seconds a request, and four chunks
/// come at once: a slower connection never got one), but one that waits
/// as long as bytes keep coming.
async fn chunk_bytes(link: &Link, c: &Chunk, progress: &Progress) -> Result<Vec<u8>> {
    let http = crate::net::download_client();
    let mut retries = crate::net::Retries::downloads();
    loop {
        let r = async {
            let url = local(&link.chunk(&c.compressed_md5));
            let resp = http.get(&url).send().await.context("couldn't reach GOG")?;
            let status = resp.status();
            if crate::net::passing_status(status.as_u16()) {
                return Err(crate::net::Passing(format!("GOG returned HTTP {status}")).into());
            }
            if !status.is_success() {
                bail!("GOG returned HTTP {status}");
            }
            let bytes = resp.bytes().await.context("a chunk was cut off")?;
            let mut out = Vec::with_capacity(c.size as usize);
            flate2::read::ZlibDecoder::new(&bytes[..])
                .read_to_end(&mut out)
                // (Most likely cut short: fetched again.)
                .map_err(|_| crate::net::Passing("couldn't read a chunk".into()))?;
            if c.size != 0 && out.len() as u64 != c.size {
                return Err(crate::net::Passing("a chunk was the wrong size".into()).into());
            }
            anyhow::Ok(out)
        }
        .await;
        match r {
            Ok(b) => return Ok(b),
            Err(e) if progress.cancel.load(Ordering::Relaxed) => return Err(e),
            Err(e) if crate::net::passing(&e) => match retries.after(false) {
                Some(wait) => progress.wait_to_retry(&e, wait).await?,
                None => return Err(e),
            },
            Err(e) => return Err(e),
        }
    }
}

/// Download a build's files into `dir` (files already there whole are
/// kept: an interrupted download goes on where it was).
pub async fn download(
    http: &reqwest::Client,
    access: &str,
    contents: &Contents,
    dir: &Path,
    progress: Arc<Progress>,
) -> Result<()> {
    use std::collections::HashMap;
    progress.total.store(contents.size(), Ordering::Relaxed);
    progress.done.store(0, Ordering::Relaxed);
    let mut links: HashMap<u64, Link> = HashMap::new();
    let mut products: Vec<u64> = contents.files.iter().map(|f| f.product).collect();
    products.sort_unstable();
    products.dedup();
    for p in products {
        let link = match secure_link(http, access, p).await {
            Ok(l) => l,
            // (A DLC's depot: the game's link.)
            Err(_) if p != contents.base_product => {
                secure_link(http, access, contents.base_product).await?
            }
            Err(e) => return Err(e),
        };
        links.insert(p, link);
    }
    // The small files' containers, when files are only in them.
    let mut containers: HashMap<u64, Vec<u8>> = HashMap::new();
    for (product, chunks) in &contents.containers {
        let needed = contents
            .files
            .iter()
            .any(|f| f.product == *product && f.chunks.is_empty() && f.in_container.is_some());
        if !needed {
            continue;
        }
        let link = links.get(product).context("no link")?;
        let mut all = Vec::new();
        for c in chunks {
            all.extend(chunk_bytes(link, c, &progress).await?);
        }
        containers.insert(*product, all);
    }
    for f in &contents.files {
        if progress.cancel.load(Ordering::Relaxed) {
            bail!("cancelled");
        }
        let to = dir.join(
            safe_relative(&f.path)
                .with_context(|| format!("a file's path isn't safe: {}", f.path))?,
        );
        let size = f.size();
        if std::fs::metadata(&to).is_ok_and(|m| m.len() == size) {
            progress.done.fetch_add(size, Ordering::Relaxed);
            continue;
        }
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let part = to.with_extension("ichioshi-part");
        if f.chunks.is_empty() {
            let (offset, len) = f.in_container.unwrap_or((0, 0));
            let bytes = containers
                .get(&f.product)
                .and_then(|c| c.get(offset as usize..(offset + len) as usize))
                .unwrap_or_default();
            std::fs::write(&part, bytes)?;
            progress.done.fetch_add(len, Ordering::Relaxed);
        } else {
            use tokio::io::AsyncWriteExt;
            let link = links.get(&f.product).context("no link")?;
            let mut out = tokio::fs::File::create(&part).await?;
            // A few chunks at once.
            use n0_future::StreamExt;
            let mut pending = chunks_in_order(link, &f.chunks, &progress);
            while let Some(bytes) = pending.next().await {
                if progress.cancel.load(Ordering::Relaxed) {
                    bail!("cancelled");
                }
                let bytes = bytes?;
                out.write_all(&bytes).await?;
                progress
                    .done
                    .fetch_add(bytes.len() as u64, Ordering::Relaxed);
            }
            out.flush().await?;
        }
        std::fs::rename(&part, &to)?;
        #[cfg(unix)]
        if f.executable || f.path.ends_with(".sh") {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&to, std::fs::Permissions::from_mode(0o755));
        }
    }
    Ok(())
}

/// A file's chunks, fetched a few at a time, in order.
fn chunks_in_order<'a>(
    link: &'a Link,
    chunks: &'a [Chunk],
    progress: &'a Progress,
) -> impl n0_future::Stream<Item = Result<Vec<u8>>> + Unpin + 'a {
    use n0_future::BufferedStreamExt;
    Box::pin(
        n0_future::stream::iter(chunks.iter().map(move |c| chunk_bytes(link, c, progress)))
            .buffered_ordered(4),
    )
}

/// A path from GOG, made safe to put under a folder (none of "..", no
/// root).
pub fn safe_relative(path: &str) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for part in path.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => return None,
            p if p.contains(':') => return None,
            p => out.push(p),
        }
    }
    (!out.as_os_str().is_empty()).then_some(out)
}

// ── Installers (the older way) ─────────────────────────────────────────

/// An installer of a game: for an OS and a language; its files' links.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Installer {
    pub os: String,
    pub language: String,
    pub version: String,
    /// Each file (its size, its link).
    pub files: Vec<(u64, String)>,
}

/// A game's installers.
pub async fn installers(
    http: &reqwest::Client,
    access: &str,
    product: u64,
) -> Result<Vec<Installer>> {
    let url = format!(
        "{}/products/{product}?expand=downloads",
        host("api.gog.com")
    );
    let v = json(http, &url, Some(access)).await?;
    Ok((v["downloads"]["installers"]
        .as_array()
        .into_iter()
        .flatten())
    .map(|i| Installer {
        os: i["os"].as_str().unwrap_or("windows").to_owned(),
        language: i["language"].as_str().unwrap_or("en").to_owned(),
        version: i["version"].as_str().unwrap_or_default().to_owned(),
        files: (i["files"].as_array().into_iter().flatten())
            .filter_map(|f| {
                Some((
                    f["size"].as_u64().unwrap_or(0),
                    f["downlink"].as_str()?.to_owned(),
                ))
            })
            .collect(),
    })
    .collect())
}

/// Where an installer's file really is (a link GOG signs for you).
pub async fn downlink(http: &reqwest::Client, access: &str, link: &str) -> Result<String> {
    let v = json(http, link, Some(access)).await?;
    v["downlink"]
        .as_str()
        .map(str::to_owned)
        .context("GOG gave no link to the installer")
}

/// What starts a game GOG installed: its `goggame-<id>.info`'s primary
/// task (the file, its arguments, where it runs from; relative to `dir`).
pub fn play_task(dir: &Path, product: u64) -> Option<(PathBuf, String, PathBuf)> {
    let mut infos: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let n = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            n.starts_with("goggame-") && n.ends_with(".info")
        })
        .collect();
    // The game's own first.
    infos.sort_by_key(|p| {
        !p.to_string_lossy()
            .contains(&format!("goggame-{product}.info"))
    });
    for info in infos {
        let Ok(text) = std::fs::read_to_string(&info) else {
            continue;
        };
        let Ok(v) = serde_json::from_str::<Value>(&text) else {
            continue;
        };
        let tasks: Vec<&Value> = (v["playTasks"].as_array().into_iter().flatten())
            .filter(|t| t["type"].as_str() == Some("FileTask"))
            .collect();
        let task = tasks
            .iter()
            .find(|t| t["isPrimary"].as_bool() == Some(true))
            .or(tasks.first());
        if let Some(t) = task
            && let Some(exe) = t["path"].as_str().and_then(safe_relative)
        {
            let working = t["workingDir"]
                .as_str()
                .and_then(safe_relative)
                .unwrap_or_default();
            let args = t["arguments"].as_str().unwrap_or_default().to_owned();
            return Some((exe, args, working));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A DLC taken out: its own files deleted; one it had replaced (the
    /// game's too) left, to be downloaded again as the game's; the game's
    /// own untouched. And a build narrowed to the products wanted.
    #[test]
    fn a_dlc_taken_out() {
        let dir = tempfile::tempdir().unwrap();
        for f in ["data.xp3", "patch.xp3", "script.txt"] {
            std::fs::write(dir.path().join(f), f).unwrap();
        }
        let file = |path: &str, product: u64| DepotFile {
            path: path.into(),
            product,
            ..Default::default()
        };
        let mut c = Contents {
            files: vec![
                file("data.xp3", 1207),
                file("script.txt", 1207),
                file("patch.xp3", 1300),
                file("data.xp3", 1300),
                file("other.txt", 1400),
            ],
            base_product: 1207,
            ..Default::default()
        };
        let back = c.take_out(1300, &[1207], dir.path()).unwrap();
        assert!(!dir.path().join("patch.xp3").exists());
        assert!(dir.path().join("data.xp3").exists() && dir.path().join("script.txt").exists());
        assert_eq!(back.files, [file("data.xp3", 1207)]);
        assert_eq!(c.products(), [1207, 1300, 1400]);
        c.only(|p| p != 1400);
        assert_eq!(c.products(), [1207, 1300]);
    }
    use crate::mock_http::{Resp, mock};
    use std::io::Write;

    fn zlib(b: &[u8]) -> Vec<u8> {
        let mut e = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        e.write_all(b).unwrap();
        e.finish().unwrap()
    }

    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            *BASE.lock().unwrap() = None;
        }
    }

    #[test]
    fn reads_what_the_sign_in_ends_on() {
        assert_eq!(
            code_of("https://embed.gog.com/on_login_success?origin=client&code=abcDEF123456789")
                .as_deref(),
            Some("abcDEF123456789")
        );
        assert_eq!(
            code_of("abcDEF123456789").as_deref(),
            Some("abcDEF123456789")
        );
        assert_eq!(
            code_of("https://embed.gog.com/on_login_success?origin=client"),
            None
        );
        assert!(sign_in_url().contains("client_id=46899977096215655"));
        assert_eq!(safe_relative("..\\x"), None);
        assert_eq!(
            safe_relative("Game\\Data\\a.pak"),
            Some(PathBuf::from("Game/Data/a.pak"))
        );
    }

    /// Signed in, what you own, a build's files downloaded from its chunks
    /// (and one from the small files' container), and how it starts.
    #[test]
    fn downloads_a_game_from_gog() {
        let _net = crate::mock_http::mocked();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let exe = b"MZ pretend game".to_vec();
        let (a, b) = exe.split_at(5);
        let (ca, cb) = (zlib(a), zlib(b));
        let info = br#"{"playTasks":[{"type":"FileTask","isPrimary":true,"path":"Lamp.exe","workingDir":"","arguments":"-w"}]}"#.to_vec();
        let container = zlib(&info);
        let manifest = zlib(
            serde_json::json!({
                "baseProductId": "1207",
                "installDirectory": "Lamp Street",
                "depots": [
                    {"productId": "1207", "languages": ["*"], "manifest": "aabbccdd"},
                    {"productId": "1207", "languages": ["ja-JP"], "manifest": "eeff0011"}
                ]
            })
            .to_string()
            .as_bytes(),
        );
        let depot = zlib(
            serde_json::json!({"depot": {"items": [
                {"type": "DepotFile", "path": "Lamp.exe", "flags": ["executable"], "chunks": [
                    {"compressedMd5": "11aa", "size": 5, "compressedSize": ca.len()},
                    {"compressedMd5": "22bb", "size": exe.len() - 5, "compressedSize": cb.len()}]},
                {"type": "DepotFile", "path": "goggame-1207.info", "chunks": [], "sfcRef": {"offset": 0, "size": info.len()}},
                {"type": "DepotDirectory", "path": "saves"}
            ], "smallFilesContainer": {"chunks": [{"compressedMd5": "33cc", "size": info.len(), "compressedSize": container.len()}]}}})
            .to_string()
            .as_bytes(),
        );
        let server = rt.block_on(mock(move |req| {
            let path = req.target.split('?').next().unwrap().to_owned();
            let auth = req.headers.get("authorization").cloned().unwrap_or_default();
            match path.as_str() {
                "/auth.gog.com/token" => {
                    assert!(req.target.contains("code=thecode"));
                    Resp::html(200, r#"{"access_token":"acc","refresh_token":"ref","expires_in":3600,"user_id":"48"}"#)
                }
                "/embed.gog.com/account/getFilteredProducts" => {
                    assert_eq!(auth, "Bearer acc");
                    Resp::html(200, r#"{"totalPages":1,"products":[{"id":1207,"title":"Lamp Street","slug":"lamp_street"}]}"#)
                }
                "/content-system.gog.com/products/1207/os/windows/builds" => Resp::html(
                    200,
                    r#"{"items":[{"build_id":"55","generation":2,"public":true,"branch":null,"version_name":"1.2","link":"https://cdn.gog.com/content-system/v2/meta/ab/cd/abcd"}]}"#,
                ),
                "/content-system.gog.com/products/1207/secure_link" => {
                    assert_eq!(auth, "Bearer acc");
                    Resp::html(200, r#"{"urls":[{"url_format":"{base_url}/token={token}{path}","priority":1,"parameters":{"base_url":"https://cdn.gog.com/store","token":"t","path":"/1207"}}]}"#)
                }
                "/cdn.gog.com/content-system/v2/meta/ab/cd/abcd" => Resp::binary(200, manifest.clone()),
                "/cdn.gog.com/content-system/v2/meta/aa/bb/aabbccdd" => Resp::binary(200, depot.clone()),
                "/cdn.gog.com/store/token=t/1207/11/aa/11aa" => Resp::binary(200, ca.clone()),
                "/cdn.gog.com/store/token=t/1207/22/bb/22bb" => Resp::binary(200, cb.clone()),
                "/cdn.gog.com/store/token=t/1207/33/cc/33cc" => Resp::binary(200, container.clone()),
                other => panic!("unexpected {other}"),
            }
        }));
        *BASE.lock().unwrap() = Some(server);
        let _reset = Reset;
        let http = reqwest::Client::new();
        let t = rt.block_on(sign_in(&http, "thecode")).unwrap();
        assert_eq!(
            (t.access.as_str(), t.user_id.as_str(), t.stale()),
            ("acc", "48", false)
        );
        let owned = rt.block_on(owned(&http, &t.access)).unwrap();
        assert_eq!(owned[0].slug, "lamp_street");
        let builds = rt
            .block_on(builds(&http, Some("acc"), 1207, "windows"))
            .unwrap();
        assert_eq!(builds[0].version, "1.2");
        let c = rt.block_on(contents(&http, &builds[0], "en")).unwrap();
        assert_eq!(c.install_dir, "Lamp Street");
        assert_eq!(c.files.len(), 2, "the Japanese depot's left out");
        let dir = tempfile::tempdir().unwrap();
        let p = Arc::new(Progress::default());
        rt.block_on(download(&http, "acc", &c, dir.path(), p.clone()))
            .unwrap();
        assert_eq!(std::fs::read(dir.path().join("Lamp.exe")).unwrap(), exe);
        assert_eq!(p.fraction(), 1.0);
        let (exe, args, _) = play_task(dir.path(), 1207).unwrap();
        assert_eq!((exe, args.as_str()), (PathBuf::from("Lamp.exe"), "-w"));
    }

    /// GOG's real content system: a free game's builds and files (their
    /// names and sizes only; nothing's downloaded).
    #[test]
    #[ignore = "network"]
    fn live_builds() {
        let Ok(id) = std::env::var("GOG_PRODUCT") else {
            return;
        };
        let rt = tokio::runtime::Runtime::new().unwrap();
        let http = reqwest::Client::new();
        let id: u64 = id.parse().unwrap();
        for os in ["windows", "linux", "osx"] {
            let b = rt.block_on(builds(&http, None, id, os)).unwrap_or_default();
            println!("{os}: {} builds", b.len());
            if let Some(b) = b.first() {
                let c = rt.block_on(contents(&http, b, "en")).unwrap();
                println!(
                    "  {} files, {} MB, in {:?}",
                    c.files.len(),
                    c.size() >> 20,
                    c.install_dir
                );
            }
        }
    }
}
