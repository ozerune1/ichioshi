//! A GOG game's saves kept in step with GOG's cloud storage, as GOG Galaxy
//! keeps them (the protocol is Galaxy's, as Heroic's gogdl uses it).
//!
//! A game's Galaxy client (its id and secret, in its build's manifest) is
//! what its saves are stored under, with a token for it from your GOG
//! sign-in. Where they are on disk: GOG's own folders for the game, when
//! its publisher turned GOG's cloud saves on; otherwise (if you turn it on
//! for the game) where Ludusavi's manifest says the game keeps them, stored
//! under Ichioshi's own folder in the game's storage ([`OWN`]).
//!
//! Syncing goes both ways: a file changed on one side only goes to the
//! other, and one changed on both (since the last sync) is settled by which
//! is newer. Nothing is deleted on either side.

use std::collections::{BTreeSet, HashMap};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use md5::{Digest, Md5};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// GOG's addresses (tests point them at a stand-in).
#[derive(Clone, Debug)]
pub struct Urls {
    pub content: String,
    pub remote_config: String,
    pub auth: String,
    pub cloud: String,
}

impl Default for Urls {
    fn default() -> Self {
        Self {
            content: "https://content-system.gog.com".into(),
            remote_config: "https://remote-config.gog.com".into(),
            auth: "https://auth.gog.com".into(),
            cloud: "https://cloudstorage.gog.com".into(),
        }
    }
}

/// Who's asking, as Galaxy says it (GOG's storage expects it).
const AGENT: &str = "GOGGalaxyCommunicationService/2.0.13.27 (Windows_32bit) dont_sync_marker/true installation_source/gog";
/// The hash of a file Galaxy deleted (an empty one's): skipped.
const DELETED: &str = "aadd86936a80ee8a369579c3926f1b3c";
/// Where Galaxy keeps a game's saves when GOG names no folders (the Galaxy
/// SDK's storage).
const SDK_STORAGE: &str =
    "<?APPLICATION_DATA_LOCAL?>/GOG.com/Galaxy/Applications/<?CLIENT_ID?>/Storage/Shared/Files";
/// The folder in a game's GOG storage that Ichioshi's own syncing (for
/// games GOG doesn't sync) keeps its saves in.
pub const OWN: &str = "ichioshi";

/// A game's Galaxy client: what its saves are stored under.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Client {
    pub id: String,
    pub secret: String,
}

/// A game's Galaxy client, from its (Windows) build's manifest.
pub async fn client(http: &reqwest::Client, urls: &Urls, product: u64) -> Result<Client> {
    let builds: Value = http
        .get(format!(
            "{}/products/{product}/os/windows/builds?generation=2",
            urls.content
        ))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await
        .context("GOG's list of its builds")?;
    let link = builds["items"][0]["link"]
        .as_str()
        .context("GOG has no Windows build of it")?;
    let bytes = http
        .get(link)
        .send()
        .await?
        .error_for_status()?
        .bytes()
        .await?;
    let meta: Value = serde_json::from_slice(&inflate(&bytes)).context("its build's manifest")?;
    let id = meta["clientId"].as_str().unwrap_or_default();
    let secret = meta["clientSecret"].as_str().unwrap_or_default();
    if id.is_empty() || secret.is_empty() {
        bail!("its build names no Galaxy client (GOG can't store its saves)");
    }
    Ok(Client {
        id: id.into(),
        secret: secret.into(),
    })
}

/// Zlib's, undone (GOG's manifests are compressed); as it is otherwise.
fn inflate(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    match flate2::read::ZlibDecoder::new(bytes).read_to_end(&mut out) {
        Ok(_) => out,
        Err(_) => bytes.to_vec(),
    }
}

/// The folders GOG syncs a game's saves from (each: its name in the
/// storage, and where it is, in Galaxy's terms: "<?SAVED_GAMES?>/…"), or
/// none: its publisher didn't turn GOG's cloud saves on.
pub async fn gog_folders(
    http: &reqwest::Client,
    urls: &Urls,
    client: &Client,
) -> Result<Option<Vec<(String, String)>>> {
    let config: Value = http
        .get(format!(
            "{}/components/galaxy_client/clients/{}?component_version=2.0.45",
            urls.remote_config, client.id
        ))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await
        .context("GOG's settings for the game")?;
    let storage = &config["content"]["Windows"]["cloudStorage"];
    if storage["enabled"].as_bool() != Some(true) {
        return Ok(None);
    }
    let mut folders: Vec<(String, String)> = storage["locations"]
        .as_array()
        .map(|l| {
            l.iter()
                .filter_map(|l| {
                    Some((
                        l["name"].as_str()?.to_owned(),
                        l["location"].as_str()?.to_owned(),
                    ))
                })
                .collect()
        })
        .unwrap_or_default();
    if folders.is_empty() {
        folders.push((
            "saves".into(),
            SDK_STORAGE.replace("<?CLIENT_ID?>", &client.id),
        ));
    }
    Ok(Some(folders))
}

/// A token for the game's client, from your GOG sign-in's refresh token:
/// the token and your GOG user's id.
pub async fn token(
    http: &reqwest::Client,
    urls: &Urls,
    refresh: &str,
    client: &Client,
) -> Result<(String, String)> {
    let reply = http
        .get(format!("{}/token", urls.auth))
        .query(&[
            ("client_id", client.id.as_str()),
            ("client_secret", client.secret.as_str()),
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh),
            ("without_new_session", "1"),
        ])
        .send()
        .await?;
    if !reply.status().is_success() {
        bail!(
            "GOG wouldn't sign in for the game (HTTP {}); sign in to GOG again",
            reply.status().as_u16()
        );
    }
    let v: Value = reply.json().await?;
    let access = v["access_token"].as_str().context("GOG gave no token")?;
    let user = match &v["user_id"] {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => bail!("GOG gave no user"),
    };
    Ok((access.into(), user))
}

/// Where a Windows game's folders are: its own and its user's.
#[derive(Clone, Debug, PartialEq)]
pub struct Places {
    pub install: PathBuf,
    pub profile: PathBuf,
    pub roaming: PathBuf,
    pub local: PathBuf,
    pub local_low: PathBuf,
    pub documents: PathBuf,
    pub saved_games: PathBuf,
    pub public: PathBuf,
    pub program_data: PathBuf,
}

impl Places {
    /// In a Wine prefix (its drive C:, its user `user`).
    pub fn wine(drive_c: &Path, user: &str, install: &Path) -> Self {
        let profile = drive_c.join("users").join(user);
        Self {
            install: install.to_owned(),
            roaming: profile.join("AppData/Roaming"),
            local: profile.join("AppData/Local"),
            local_low: profile.join("AppData/LocalLow"),
            documents: profile.join("Documents"),
            saved_games: profile.join("Saved Games"),
            public: drive_c.join("users/Public"),
            program_data: drive_c.join("ProgramData"),
            profile,
        }
    }

    /// A Wine prefix's user: the one its users folder has (Public aside),
    /// else `fallback` (the one it will have).
    pub fn wine_user(drive_c: &Path, fallback: &str) -> String {
        std::fs::read_dir(drive_c.join("users"))
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().is_dir())
            .filter_map(|e| e.file_name().into_string().ok())
            .find(|n| !n.eq_ignore_ascii_case("public"))
            .unwrap_or_else(|| fallback.to_owned())
    }

    /// On Windows itself.
    pub fn windows(install: &Path) -> Self {
        let env = |k: &str| std::env::var_os(k).map(PathBuf::from);
        let profile = env("USERPROFILE")
            .or_else(dirs::home_dir)
            .unwrap_or_default();
        Self {
            install: install.to_owned(),
            roaming: env("APPDATA").unwrap_or_else(|| profile.join("AppData/Roaming")),
            local: env("LOCALAPPDATA").unwrap_or_else(|| profile.join("AppData/Local")),
            local_low: profile.join("AppData/LocalLow"),
            documents: dirs::document_dir().unwrap_or_else(|| profile.join("Documents")),
            saved_games: profile.join("Saved Games"),
            public: env("PUBLIC").unwrap_or_else(|| PathBuf::from(r"C:\Users\Public")),
            program_data: env("ProgramData").unwrap_or_else(|| PathBuf::from(r"C:\ProgramData")),
            profile,
        }
    }

    /// A folder by GOG's name for it ("SAVED_GAMES").
    fn gog(&self, name: &str) -> Option<&Path> {
        Some(match name {
            "INSTALL" => &self.install,
            "SAVED_GAMES" => &self.saved_games,
            "APPLICATION_DATA_ROAMING" => &self.roaming,
            "APPLICATION_DATA_LOCAL" => &self.local,
            "APPLICATION_DATA_LOCAL_LOW" => &self.local_low,
            "DOCUMENTS" => &self.documents,
            _ => return None,
        })
    }

    /// A folder by Ludusavi's name for it ("winAppData").
    fn ludusavi(&self, name: &str) -> Option<PathBuf> {
        Some(match name {
            "base" => self.install.clone(),
            "root" => self.install.parent()?.to_owned(),
            "home" => self.profile.clone(),
            "winAppData" => self.roaming.clone(),
            "winLocalAppData" => self.local.clone(),
            "winLocalAppDataLow" => self.local_low.clone(),
            "winDocuments" => self.documents.clone(),
            "winPublic" => self.public.clone(),
            "winProgramData" => self.program_data.clone(),
            _ => return None,
        })
    }
}

/// A place a game's saves are in: its files go in the storage under
/// `cloud` ("saves/…"); on disk, under `dir`, all of them, or those
/// `pattern` (a glob, relative to `dir`) matches.
#[derive(Clone, Debug, PartialEq)]
pub struct Spot {
    pub cloud: String,
    pub dir: PathBuf,
    pub pattern: Option<String>,
}

/// One of GOG's folders for a game ("saves", "<?SAVED_GAMES?>/Game").
pub fn gog_spot(name: &str, location: &str, places: &Places) -> Option<Spot> {
    let rest = location.strip_prefix("<?")?;
    let (key, rest) = rest.split_once("?>")?;
    let mut dir = places.gog(key)?.to_owned();
    for part in rest.split(['/', '\\']).filter(|p| !p.is_empty()) {
        dir.push(part);
    }
    let name = name.trim_matches('/');
    (!name.is_empty()).then(|| Spot {
        cloud: name.to_owned(),
        dir,
        pattern: None,
    })
}

/// One of the manifest's save paths for a game ("<base>/savedata",
/// "<winAppData>/Maker/Game/*.sav"), kept under Ichioshi's own folder in
/// the game's storage, by the folder it's in ("ichioshi/base/…").
pub fn own_spot(path: &str, places: &Places) -> Option<Spot> {
    let rest = path.strip_prefix('<')?;
    let (key, rest) = rest.split_once('>')?;
    let dir = places.ludusavi(key)?;
    let game = places.install.file_name()?.to_string_lossy().into_owned();
    let user = places.profile.file_name()?.to_string_lossy().into_owned();
    let pattern = rest
        .trim_start_matches(['/', '\\'])
        .replace('\\', "/")
        .replace("<game>", &glob::Pattern::escape(&game))
        .replace("<osUserName>", &glob::Pattern::escape(&user))
        .replace("<storeUserId>", "*");
    // (Other places, "<xdgData>" or the registry, aren't a Windows game's
    // here.)
    if pattern.contains('<') {
        return None;
    }
    Some(Spot {
        cloud: format!("{OWN}/{key}"),
        dir,
        pattern: (!pattern.is_empty()).then_some(pattern),
    })
}

/// A file on disk, as last synced: the hash the storage has for it, and
/// its time and size here.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    pub hash: String,
    pub mtime: i64,
    pub size: u64,
}

/// A game's saves syncing: what's known of it, kept between syncs.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    /// Its Galaxy client (asked of GOG once).
    pub client: Option<Client>,
    /// GOG's own folders for it, when it has them; when GOG was last asked.
    pub gog: Option<Vec<(String, String)>>,
    pub asked: i64,
    /// The manifest's save paths for it (for Ichioshi's own syncing), and
    /// when the manifest was last looked in.
    pub paths: Vec<String>,
    pub looked: i64,
    /// Each file synced (its name in the storage), as it was then.
    pub files: HashMap<String, Record>,
    /// When it was last synced, and how that went ("" when well).
    pub synced: i64,
    pub error: String,
    /// Played since it was last synced (synced when Ichioshi next can).
    pub pending: bool,
}

impl State {
    pub fn load(path: &Path) -> Self {
        std::fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        crate::fsutil::write_private(path, serde_json::to_string_pretty(self)?.as_bytes())
    }
}

/// What a sync did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Done {
    pub up: usize,
    pub down: usize,
}

/// A file here: where it is, its time (seconds) and size.
struct Local {
    path: PathBuf,
    mtime: i64,
    size: u64,
}

/// A file in the storage: its hash and time.
struct Cloud {
    hash: String,
    time: i64,
}

fn mtime_of(meta: &std::fs::Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs() as i64)
}

/// Every file under `dir` (its path, relative, with "/").
fn walk(dir: &Path, base: &Path, out: &mut Vec<(String, PathBuf)>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let path = e.path();
        if path.is_dir() {
            walk(&path, base, out);
        } else if path.is_file()
            && let Ok(rel) = path.strip_prefix(base)
        {
            let rel: Vec<String> = rel
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect();
            out.push((rel.join("/"), path));
        }
    }
}

/// A spot's files here (their paths relative to it).
fn spot_files(spot: &Spot) -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    match &spot.pattern {
        None => walk(&spot.dir, &spot.dir, &mut out),
        Some(p) => {
            let full = format!("{}/{p}", glob::Pattern::escape(&spot.dir.to_string_lossy()));
            for hit in glob::glob(&full).into_iter().flatten().flatten() {
                if hit.is_dir() {
                    walk(&hit, &spot.dir, &mut out);
                } else if hit.is_file()
                    && let Ok(rel) = hit.strip_prefix(&spot.dir)
                {
                    let rel: Vec<String> = rel
                        .components()
                        .map(|c| c.as_os_str().to_string_lossy().into_owned())
                        .collect();
                    out.push((rel.join("/"), hit));
                }
            }
        }
    }
    out
}

/// Whether a file in the storage, `rel` under a spot, is one of its
/// (its pattern matches it, or a folder it's in).
fn in_spot(spot: &Spot, rel: &str) -> bool {
    let Some(p) = &spot.pattern else {
        return true;
    };
    let Ok(pattern) = glob::Pattern::new(p) else {
        return false;
    };
    let options = glob::MatchOptions {
        require_literal_separator: true,
        ..Default::default()
    };
    let mut prefix = String::new();
    for part in rel.split('/') {
        if !prefix.is_empty() {
            prefix.push('/');
        }
        prefix.push_str(part);
        if pattern.matches_with(&prefix, options) {
            return true;
        }
    }
    false
}

/// A path in the storage, its parts escaped.
fn escape(name: &str) -> String {
    let mut out = String::new();
    for (i, part) in name.split('/').enumerate() {
        if i > 0 {
            out.push('/');
        }
        for b in part.bytes() {
            if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
                out.push(b as char);
            } else {
                out.push_str(&format!("%{b:02X}"));
            }
        }
    }
    out
}

fn parse_time(s: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(s.trim())
        .ok()
        .map(|t| t.timestamp())
}

fn format_time(secs: i64) -> String {
    chrono::DateTime::from_timestamp(secs, 0)
        .unwrap_or_default()
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, false)
}

/// A game's storage, as asked: GOG's address, the game's token and your
/// user, its client.
struct Store<'a> {
    http: &'a reqwest::Client,
    urls: &'a Urls,
    access: &'a str,
    user: &'a str,
    client: &'a Client,
}

impl Store<'_> {
    /// A file's address in it (`name`, or none: the list of them).
    fn at(&self, name: Option<&str>) -> String {
        let base = format!("{}/v1/{}/{}", self.urls.cloud, self.user, self.client.id);
        match name {
            Some(n) => format!("{base}/{}", escape(n)),
            None => base,
        }
    }
}

/// The game's files in the storage (all of its folders').
async fn cloud_files(store: &Store<'_>) -> Result<HashMap<String, Cloud>> {
    let reply = store
        .http
        .get(store.at(None))
        .bearer_auth(store.access)
        .header("User-Agent", AGENT)
        .header("Accept", "application/json")
        .send()
        .await?;
    if reply.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(HashMap::new());
    }
    if !reply.status().is_success() {
        bail!(
            "GOG's storage wouldn't list its saves (HTTP {})",
            reply.status().as_u16()
        );
    }
    let list: Vec<Value> = reply.json().await.context("GOG's list of its saves")?;
    Ok(list
        .iter()
        .filter_map(|f| {
            let name = f["name"].as_str()?.to_owned();
            let hash = f["hash"].as_str().unwrap_or_default().to_owned();
            let time = f["last_modified"]
                .as_str()
                .and_then(parse_time)
                .unwrap_or(0);
            Some((name, Cloud { hash, time }))
        })
        .collect())
}

/// A file up to the storage (compressed, as Galaxy does): its hash there.
async fn upload(store: &Store<'_>, name: &str, local: &Local) -> Result<String> {
    let data =
        std::fs::read(&local.path).with_context(|| format!("reading {}", local.path.display()))?;
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::new(6));
    gz.write_all(&data)?;
    let body = gz.finish()?;
    let hash: String = Md5::digest(&body)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let reply = store
        .http
        .put(store.at(Some(name)))
        .bearer_auth(store.access)
        .header("User-Agent", AGENT)
        .header("X-Object-Meta-User-Agent", AGENT)
        .header("X-Object-Meta-LocalLastModified", format_time(local.mtime))
        .header("Etag", &hash)
        .header("Content-Encoding", "gzip")
        .body(body)
        .send()
        .await?;
    if !reply.status().is_success() {
        let status = reply.status().as_u16();
        bail!("GOG's storage didn't take {name} (HTTP {status})");
    }
    Ok(hash)
}

/// A file down from the storage, to `path` (with its time there).
async fn download(store: &Store<'_>, name: &str, path: &Path, time: i64) -> Result<Local> {
    let reply = store
        .http
        .get(store.at(Some(name)))
        .bearer_auth(store.access)
        .header("User-Agent", AGENT)
        .send()
        .await?;
    if !reply.status().is_success() {
        bail!(
            "GOG's storage didn't give {name} (HTTP {})",
            reply.status().as_u16()
        );
    }
    let gzipped = reply
        .headers()
        .get("content-encoding")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.contains("gzip"));
    let time = reply
        .headers()
        .get("x-object-meta-locallastmodified")
        .and_then(|v| v.to_str().ok())
        .and_then(parse_time)
        .unwrap_or(time);
    let bytes = reply.bytes().await?;
    let data = if gzipped {
        let mut out = Vec::new();
        flate2::read::GzDecoder::new(&bytes[..])
            .read_to_end(&mut out)
            .with_context(|| format!("unpacking {name}"))?;
        out
    } else {
        bytes.to_vec()
    };
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let part = path.with_extension("ichioshi-part");
    std::fs::write(&part, &data)?;
    if time > 0 {
        let when = UNIX_EPOCH + Duration::from_secs(time as u64);
        std::fs::File::options()
            .write(true)
            .open(&part)?
            .set_modified(when)?;
    }
    std::fs::rename(&part, path)?;
    let meta = std::fs::metadata(path)?;
    Ok(Local {
        path: path.to_owned(),
        mtime: mtime_of(&meta),
        size: meta.len(),
    })
}

/// The game's saves synced with its storage, both ways (see the module's
/// notes); `state` keeps how each file was.
pub async fn sync(
    http: &reqwest::Client,
    urls: &Urls,
    access: &str,
    user: &str,
    client: &Client,
    spots: &[Spot],
    state: &mut State,
) -> Result<Done> {
    // Here: each spot's files, by their names in the storage.
    let mut here: HashMap<String, Local> = HashMap::new();
    for spot in spots {
        for (rel, path) in spot_files(spot) {
            let Ok(meta) = std::fs::metadata(&path) else {
                continue;
            };
            here.insert(
                format!("{}/{rel}", spot.cloud),
                Local {
                    path,
                    mtime: mtime_of(&meta),
                    size: meta.len(),
                },
            );
        }
    }
    // There: the storage's, of these spots (where each goes here).
    let store = Store {
        http,
        urls,
        access,
        user,
        client,
    };
    let mut there: HashMap<String, (Cloud, PathBuf)> = HashMap::new();
    for (name, file) in cloud_files(&store).await? {
        if file.hash == DELETED {
            continue;
        }
        let spot = spots.iter().find(|s| {
            name.strip_prefix(&s.cloud)
                .and_then(|r| r.strip_prefix('/'))
                .is_some_and(|rel| !rel.is_empty() && in_spot(s, rel))
        });
        let Some(spot) = spot else {
            continue;
        };
        let rel = &name[spot.cloud.len() + 1..];
        // (Never outside its folder.)
        if rel.split('/').any(|p| p == ".." || p.is_empty()) {
            continue;
        }
        let mut path = spot.dir.clone();
        path.extend(rel.split('/'));
        there.insert(name, (file, path));
    }

    let names: BTreeSet<String> = here.keys().chain(there.keys()).cloned().collect();
    let mut done = Done::default();
    for name in names {
        let record = state.files.get(&name);
        let local = here.get(&name);
        let cloud = there.get(&name);
        let local_changed =
            local.is_some_and(|l| record.is_none_or(|r| r.mtime != l.mtime || r.size != l.size));
        let cloud_changed = cloud.is_some_and(|(c, _)| record.is_none_or(|r| r.hash != c.hash));
        let up = match (local, cloud) {
            (Some(_), None) => true,
            (None, Some(_)) => false,
            (Some(l), Some((c, _))) => match (local_changed, cloud_changed) {
                (false, false) => continue,
                (true, false) => true,
                (false, true) => false,
                // Changed on both sides: the newer.
                (true, true) => l.mtime > c.time,
            },
            (None, None) => continue,
        };
        if up {
            let l = local.expect("here");
            let hash = upload(&store, &name, l).await?;
            state.files.insert(
                name,
                Record {
                    hash,
                    mtime: l.mtime,
                    size: l.size,
                },
            );
            done.up += 1;
        } else {
            let (c, path) = cloud.expect("there");
            let l = download(&store, &name, path, c.time).await?;
            state.files.insert(
                name,
                Record {
                    hash: c.hash.clone(),
                    mtime: l.mtime,
                    size: l.size,
                },
            );
            done.down += 1;
        }
    }
    state.synced = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    state.error.clear();
    Ok(done)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock_http::{Req, Resp, mock, reply};
    use std::sync::{Arc, Mutex};

    fn places(root: &Path) -> Places {
        Places::wine(&root.join("drive_c"), "xuser", &root.join("Game"))
    }

    #[test]
    fn gog_and_own_spots_from_their_paths() {
        let p = places(Path::new("/p"));
        assert_eq!(
            gog_spot("saves", "<?SAVED_GAMES?>/Maker\\Game", &p),
            Some(Spot {
                cloud: "saves".into(),
                dir: PathBuf::from("/p/drive_c/users/xuser/Saved Games/Maker/Game"),
                pattern: None,
            })
        );
        assert_eq!(gog_spot("saves", "<?NOWHERE?>/x", &p), None);
        assert_eq!(
            own_spot("<base>/savedata", &p),
            Some(Spot {
                cloud: "ichioshi/base".into(),
                dir: PathBuf::from("/p/Game"),
                pattern: Some("savedata".into()),
            })
        );
        assert_eq!(
            own_spot("<winAppData>/Maker/<game>/<storeUserId>/*.sav", &p),
            Some(Spot {
                cloud: "ichioshi/winAppData".into(),
                dir: PathBuf::from("/p/drive_c/users/xuser/AppData/Roaming"),
                pattern: Some("Maker/Game/*/*.sav".into()),
            })
        );
        assert_eq!(own_spot("<xdgData>/game", &p), None);
        assert_eq!(own_spot("<home>/<xdgConfig>/x", &p), None);
    }

    #[test]
    fn a_spots_files_by_its_pattern() {
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path().join("Game");
        std::fs::create_dir_all(game.join("savedata/slots")).unwrap();
        std::fs::write(game.join("savedata/a.dat"), "a").unwrap();
        std::fs::write(game.join("savedata/slots/b.dat"), "b").unwrap();
        std::fs::write(game.join("game.exe"), "x").unwrap();
        let spot = own_spot("<base>/savedata", &places(dir.path())).unwrap();
        let mut files: Vec<String> = spot_files(&spot).into_iter().map(|(r, _)| r).collect();
        files.sort();
        assert_eq!(files, ["savedata/a.dat", "savedata/slots/b.dat"]);
        assert!(in_spot(&spot, "savedata/slots/b.dat"));
        assert!(!in_spot(&spot, "game.exe"));
        assert_eq!(escape("saves/My Save #1.dat"), "saves/My%20Save%20%231.dat");
    }

    /// GOG's storage, standing in: files by name (their gzip and time).
    #[derive(Default)]
    struct Storage {
        files: HashMap<String, (Vec<u8>, String)>,
        puts: Vec<Req>,
    }

    async fn stand_in(storage: Arc<Mutex<Storage>>) -> Urls {
        let s = storage.clone();
        let base = mock(move |r: &Req| {
            let mut st = s.lock().unwrap();
            let path = r.target.split('?').next().unwrap().to_owned();
            if path == "/v1/48/C1" && r.method == "GET" {
                let list: Vec<Value> = st
                    .files
                    .iter()
                    .map(|(n, (body, t))| {
                        serde_json::json!({"name": n, "hash": Md5::digest(body).iter().map(|b| format!("{b:02x}")).collect::<String>(), "last_modified": t})
                    })
                    .collect();
                return reply(200, Value::Array(list));
            }
            if let Some(name) = path.strip_prefix("/v1/48/C1/") {
                let name = name.replace("%20", " ");
                if r.method == "PUT" {
                    let t = r.headers["x-object-meta-locallastmodified"].clone();
                    st.files.insert(name, (r.body.clone(), t));
                    st.puts.push(r.clone());
                    return Resp::html(201, "");
                }
                if let Some((body, t)) = st.files.get(&name) {
                    let mut resp = Resp::binary(200, body.clone());
                    resp.headers.push(("Content-Encoding".into(), "gzip".into()));
                    resp.headers.push(("X-Object-Meta-LocalLastModified".into(), t.clone()));
                    return resp;
                }
            }
            Resp::html(404, "")
        })
        .await;
        Urls {
            content: base.clone(),
            remote_config: base.clone(),
            auth: base.clone(),
            cloud: base,
        }
    }

    fn gz(data: &[u8]) -> Vec<u8> {
        let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::new(6));
        e.write_all(data).unwrap();
        e.finish().unwrap()
    }

    #[test]
    fn saves_go_both_ways_and_the_newer_wins() {
        let _net = crate::mock_http::mocked();
        tokio::runtime::Runtime::new()
            .unwrap()
            .block_on(both_ways());
    }

    async fn both_ways() {
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path().join("Game");
        std::fs::create_dir_all(game.join("savedata")).unwrap();
        std::fs::write(game.join("savedata/here.dat"), "made here").unwrap();
        let storage = Arc::new(Mutex::new(Storage::default()));
        storage.lock().unwrap().files.insert(
            "ichioshi/base/savedata/there.dat".into(),
            (gz(b"made there"), "2020-01-02T03:04:05+00:00".into()),
        );
        // (Not this game's place: left alone.)
        storage.lock().unwrap().files.insert(
            "saves/other.dat".into(),
            (gz(b"x"), "2020-01-02T03:04:05+00:00".into()),
        );
        let urls = stand_in(storage.clone()).await;
        let http = reqwest::Client::new();
        let client = Client {
            id: "C1".into(),
            secret: "S".into(),
        };
        let spots = vec![own_spot("<base>/savedata", &places(dir.path())).unwrap()];
        let mut state = State::default();

        let done = sync(&http, &urls, "T", "48", &client, &spots, &mut state)
            .await
            .unwrap();
        assert_eq!(done, Done { up: 1, down: 1 });
        // Down: its contents, and its time from the storage.
        let there = game.join("savedata/there.dat");
        assert_eq!(std::fs::read_to_string(&there).unwrap(), "made there");
        assert_eq!(mtime_of(&std::fs::metadata(&there).unwrap()), 1_577_934_245);
        assert!(!game.join("other.dat").exists());
        // Up: compressed, with Galaxy's headers.
        {
            let st = storage.lock().unwrap();
            let put = &st.puts[0];
            assert!(put.target.ends_with("/ichioshi/base/savedata/here.dat"));
            assert_eq!(put.headers["content-encoding"], "gzip");
            assert_eq!(put.headers["authorization"], "Bearer T");
            assert!(put.headers["user-agent"].starts_with("GOGGalaxy"));
            let mut out = String::new();
            flate2::read::GzDecoder::new(&put.body[..])
                .read_to_string(&mut out)
                .unwrap();
            assert_eq!(out, "made here");
        }

        // Nothing changed: nothing goes.
        let done = sync(&http, &urls, "T", "48", &client, &spots, &mut state)
            .await
            .unwrap();
        assert_eq!(done, Done::default());

        // Changed here: up; changed there: down.
        std::fs::write(game.join("savedata/here.dat"), "played more").unwrap();
        let later = SystemTime::now() + Duration::from_secs(5);
        std::fs::File::options()
            .write(true)
            .open(game.join("savedata/here.dat"))
            .unwrap()
            .set_modified(later)
            .unwrap();
        storage.lock().unwrap().files.insert(
            "ichioshi/base/savedata/there.dat".into(),
            (gz(b"played there"), "2021-01-01T00:00:00+00:00".into()),
        );
        let done = sync(&http, &urls, "T", "48", &client, &spots, &mut state)
            .await
            .unwrap();
        assert_eq!(done, Done { up: 1, down: 1 });
        assert_eq!(std::fs::read_to_string(&there).unwrap(), "played there");
    }

    #[test]
    fn a_games_client_and_gogs_folders_for_it() {
        let _net = crate::mock_http::mocked();
        tokio::runtime::Runtime::new()
            .unwrap()
            .block_on(client_and_folders());
    }

    async fn client_and_folders() {
        let manifest = {
            let mut e = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
            e.write_all(br#"{"clientId":"C1","clientSecret":"S1"}"#)
                .unwrap();
            e.finish().unwrap()
        };
        let base: Arc<Mutex<String>> = Arc::default();
        let b = base.clone();
        let url = mock(move |r: &Req| {
            let path = r.target.split('?').next().unwrap();
            match path {
                "/products/7/os/windows/builds" => {
                    reply(200, serde_json::json!({"items": [{"link": format!("{}/meta/x", b.lock().unwrap())}]}))
                }
                "/meta/x" => Resp::binary(200, manifest.clone()),
                "/components/galaxy_client/clients/C1" => reply(
                    200,
                    serde_json::json!({"content": {"Windows": {"cloudStorage": {"enabled": true,
                        "locations": [{"name": "saves", "location": "<?SAVED_GAMES?>/Game"}]}}}}),
                ),
                "/components/galaxy_client/clients/C2" => reply(
                    200,
                    serde_json::json!({"content": {"Windows": {"cloudStorage": {"enabled": false}}}}),
                ),
                "/components/galaxy_client/clients/C3" => reply(
                    200,
                    serde_json::json!({"content": {"Windows": {"cloudStorage": {"enabled": true, "locations": []}}}}),
                ),
                "/token" => {
                    let q = r.query();
                    assert_eq!(q["client_id"], "C1");
                    assert_eq!(q["refresh_token"], "R");
                    assert_eq!(q["without_new_session"], "1");
                    reply(200, serde_json::json!({"access_token": "A", "user_id": "48"}))
                }
                _ => Resp::html(404, ""),
            }
        })
        .await;
        *base.lock().unwrap() = url.clone();
        let urls = Urls {
            content: url.clone(),
            remote_config: url.clone(),
            auth: url.clone(),
            cloud: url,
        };
        let http = reqwest::Client::new();
        let c = client(&http, &urls, 7).await.unwrap();
        assert_eq!(
            c,
            Client {
                id: "C1".into(),
                secret: "S1".into()
            }
        );
        assert_eq!(
            gog_folders(&http, &urls, &c).await.unwrap(),
            Some(vec![("saves".into(), "<?SAVED_GAMES?>/Game".into())])
        );
        let off = Client {
            id: "C2".into(),
            secret: String::new(),
        };
        assert_eq!(gog_folders(&http, &urls, &off).await.unwrap(), None);
        let sdk = Client {
            id: "C3".into(),
            secret: String::new(),
        };
        assert_eq!(
            gog_folders(&http, &urls, &sdk).await.unwrap().unwrap()[0].1,
            "<?APPLICATION_DATA_LOCAL?>/GOG.com/Galaxy/Applications/C3/Storage/Shared/Files"
        );
        assert_eq!(
            token(&http, &urls, "R", &c).await.unwrap(),
            ("A".into(), "48".into())
        );
    }
}
