//! A Steam game's files, downloaded as Steam's client downloads them:
//! its app's details say which depots it has (for which OS, language and
//! architecture) and how it starts; each depot's manifest (from Steam's
//! content servers, with a code a CM gives) lists its files and their
//! chunks; each chunk is AES-encrypted with the depot's key, and
//! compressed (LZMA, Zstandard or zip).

use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use anyhow::{Context, Result, bail};

use super::gog::{Progress, safe_relative};
use super::keyvalues::Kv;
use super::protobuf::Message;
use super::steam_cm::{self, Cm, Login};

// ── Chunks: decrypted, decompressed, checked ───────────────────────────

/// Steam's symmetric encryption, undone: the first block is the IV
/// (itself encrypted, ECB), the rest AES-256-CBC with PKCS #7 padding.
pub fn decrypt(key: &[u8], data: &[u8]) -> Result<Vec<u8>> {
    use aes::cipher::{BlockDecrypt, KeyInit, generic_array::GenericArray};
    if key.len() != 32 || data.len() < 32 || !data.len().is_multiple_of(16) {
        bail!("encrypted data that can't be");
    }
    let aes = aes::Aes256::new(GenericArray::from_slice(key));
    let mut iv = GenericArray::clone_from_slice(&data[..16]);
    aes.decrypt_block(&mut iv);
    let mut prev: [u8; 16] = iv.into();
    let mut out = Vec::with_capacity(data.len() - 16);
    for block in data[16..].chunks(16) {
        let mut b = GenericArray::clone_from_slice(block);
        aes.decrypt_block(&mut b);
        for (o, p) in b.iter_mut().zip(prev.iter()) {
            *o ^= p;
        }
        out.extend_from_slice(&b);
        prev.copy_from_slice(block);
    }
    let pad = *out.last().unwrap_or(&0) as usize;
    if pad == 0
        || pad > 16
        || pad > out.len()
        || out[out.len() - pad..].iter().any(|b| *b as usize != pad)
    {
        bail!("encrypted data that didn't decrypt (the wrong key?)");
    }
    out.truncate(out.len() - pad);
    Ok(out)
}

/// The checksum Steam gives a chunk: Adler-32, but started at 0.
pub fn adler(data: &[u8]) -> u32 {
    let (mut a, mut b) = (0u32, 0u32);
    for chunk in data.chunks(5552) {
        for x in chunk {
            a += *x as u32;
            b += a;
        }
        a %= 65521;
        b %= 65521;
    }
    a | (b << 16)
}

/// A chunk's data decompressed: "VZa" (LZMA), "VSZa" (Zstandard), or a
/// zip with one file in it.
pub fn decompress(data: &[u8], size: usize) -> Result<Vec<u8>> {
    if data.starts_with(b"VSZa") {
        // "VSZa", a CRC, the Zstandard frame, then a footer.
        let mut out = Vec::with_capacity(size);
        let mut d = ruzstd::decoding::StreamingDecoder::new(data.get(8..).unwrap_or_default())
            .map_err(|e| anyhow::anyhow!("a chunk wasn't readable: {e}"))?;
        d.read_to_end(&mut out).context("a chunk wasn't readable")?;
        return Ok(out);
    }
    if data.starts_with(b"VZa") {
        // "VZa", a CRC, LZMA's properties (5 bytes) and its data; then the
        // data's CRC, its size, and "zv".
        if data.len() < 12 + 10 || !data.ends_with(b"zv") {
            bail!("a chunk wasn't readable");
        }
        let n = data.len();
        let size = u32::from_le_bytes(data[n - 6..n - 2].try_into().unwrap()) as u64;
        let mut input = Vec::with_capacity(n - 17);
        input.extend_from_slice(&data[7..12]);
        input.extend_from_slice(&data[12..n - 10]);
        let mut out = Vec::with_capacity(size as usize);
        let options = lzma_rs::decompress::Options {
            unpacked_size: lzma_rs::decompress::UnpackedSize::UseProvided(Some(size)),
            ..Default::default()
        };
        lzma_rs::lzma_decompress_with_options(&mut &input[..], &mut out, &options)
            .map_err(|e| anyhow::anyhow!("a chunk wasn't readable: {e}"))?;
        return Ok(out);
    }
    if data.starts_with(b"PK\x03\x04") {
        let mut zip =
            zip::ZipArchive::new(std::io::Cursor::new(data)).context("a chunk wasn't readable")?;
        let mut f = zip.by_index(0).context("a chunk wasn't readable")?;
        let mut out = Vec::with_capacity(size);
        f.read_to_end(&mut out).context("a chunk wasn't readable")?;
        return Ok(out);
    }
    bail!("a chunk in a form Ichioshi doesn't know")
}

// ── Manifests ──────────────────────────────────────────────────────────

const PAYLOAD: u32 = 0x71F6_17D0;
const METADATA: u32 = 0x1F48_12BE;
const SIGNATURE: u32 = 0x1B81_B817;
const END: u32 = 0x32C4_15AB;

/// A file's flags (Steam's EDepotFileFlag).
const EXECUTABLE: u32 = 32;
const DIRECTORY: u32 = 64;
const SYMLINK: u32 = 512;

/// A depot's files at one version.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Manifest {
    pub depot: u32,
    pub gid: u64,
    pub files: Vec<File>,
    pub names_encrypted: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct File {
    pub name: String,
    pub size: u64,
    pub flags: u32,
    pub chunks: Vec<Chunk>,
    pub link: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Chunk {
    pub id: Vec<u8>,
    pub checksum: u32,
    pub offset: u64,
    pub size: u32,
}

impl Chunk {
    pub fn hex(&self) -> String {
        self.id.iter().map(|b| format!("{b:02x}")).collect()
    }
}

/// A manifest as the content servers send it (zipped, or not).
pub fn parse_manifest(data: &[u8]) -> Result<Manifest> {
    let raw;
    let data = if data.starts_with(b"PK\x03\x04") {
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(data))
            .context("Steam's manifest wasn't readable")?;
        let mut f = zip
            .by_index(0)
            .context("Steam's manifest wasn't readable")?;
        let mut out = Vec::new();
        f.read_to_end(&mut out)?;
        raw = out;
        &raw[..]
    } else {
        data
    };
    let mut at = 0;
    let mut m = Manifest::default();
    while let Some(magic) = data.get(at..at + 4) {
        let magic = u32::from_le_bytes(magic.try_into().unwrap());
        at += 4;
        if magic == END {
            break;
        }
        let Some(len) = data.get(at..at + 4) else {
            bail!("Steam's manifest was cut short");
        };
        let len = u32::from_le_bytes(len.try_into().unwrap()) as usize;
        at += 4;
        let Some(section) = data.get(at..at + len) else {
            bail!("Steam's manifest was cut short");
        };
        at += len;
        match magic {
            PAYLOAD => {
                let p = Message::parse(section)?;
                for f in p.messages(1) {
                    let mut chunks: Vec<Chunk> = f
                        .messages(6)
                        .iter()
                        .map(|c| Chunk {
                            id: c.bytes(1).unwrap_or_default().to_vec(),
                            checksum: c.u32(2).unwrap_or(0),
                            offset: c.u64(3).unwrap_or(0),
                            size: c.u32(4).unwrap_or(0),
                        })
                        .collect();
                    chunks.sort_by_key(|c| c.offset);
                    m.files.push(File {
                        name: f.string(1).unwrap_or_default(),
                        size: f.u64(2).unwrap_or(0),
                        flags: f.u32(3).unwrap_or(0),
                        chunks,
                        link: f.string(7).unwrap_or_default(),
                    });
                }
            }
            METADATA => {
                let md = Message::parse(section)?;
                m.depot = md.u32(1).unwrap_or(0);
                m.gid = md.u64(2).unwrap_or(0);
                m.names_encrypted = md.bool(4).unwrap_or(false);
            }
            SIGNATURE => {}
            _ => {}
        }
    }
    Ok(m)
}

impl Manifest {
    /// Its files' names decrypted (with the depot's key), if they're
    /// encrypted.
    pub fn decrypt_names(&mut self, key: &[u8]) -> Result<()> {
        use base64::Engine;
        if !self.names_encrypted {
            return Ok(());
        }
        for f in &mut self.files {
            for (name, what) in [(&mut f.name, "name"), (&mut f.link, "link")] {
                if name.is_empty() {
                    continue;
                }
                let clean: String = name.chars().filter(|c| !c.is_whitespace()).collect();
                let bytes = base64::engine::general_purpose::STANDARD
                    .decode(clean)
                    .with_context(|| {
                        format!("a file's {what} in Steam's manifest wasn't readable")
                    })?;
                let plain = decrypt(key, &bytes)?;
                *name = String::from_utf8_lossy(&plain)
                    .trim_end_matches('\0')
                    .to_owned();
            }
        }
        self.names_encrypted = false;
        Ok(())
    }
}

// ── What to download: the depots for here, and how the game starts ─────

/// A game's depots for here, and how it starts.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    /// Steam's name for its OS ("windows", "linux", "macos").
    pub os: String,
    pub install_dir: String,
    /// Each depot, and its manifest (public's).
    pub depots: Vec<(u32, u64)>,
    pub exe: PathBuf,
    pub args: String,
    pub working_dir: PathBuf,
    /// Its build's number (public's).
    pub build: String,
}

/// Steam's name for one of `play`'s OSes ("osx": "macos").
pub fn steam_os(os: &str) -> &str {
    if os == "osx" { "macos" } else { os }
}

fn list_has(list: Option<&str>, os: &str) -> bool {
    match list.map(str::trim).filter(|l| !l.is_empty()) {
        None => true,
        Some(l) => l.split(',').any(|o| o.trim().eq_ignore_ascii_case(os)),
    }
}

/// A path from Steam (written with either slash).
fn path_of(s: &str) -> PathBuf {
    safe_relative(s).unwrap_or_default()
}

/// What to download of an app (its details from a CM) for one of `oses`
/// (the best first), in `language`, of the depots you have
/// (`owned`: your licenses' apps and depots).
pub fn plan(
    app: &Kv,
    id: u32,
    oses: &[&str],
    language: &str,
    owned: &HashSet<u32>,
) -> Result<Plan> {
    let common_os = app.str_at(&["common", "oslist"]);
    let depots = app.get("depots").cloned().unwrap_or_default();
    let mut any_owned = false;
    let mut tried = Vec::new();
    for os in oses.iter().map(|o| steam_os(o)) {
        if !list_has(common_os, os) {
            continue;
        }
        tried.push(os);
        // Its depots for this OS, with a public build, yours.
        let mut picked: Vec<(u32, u64, &Kv)> = Vec::new();
        for (key, d) in &depots.children {
            let Ok(depot) = key.parse::<u32>() else {
                continue;
            };
            if d.get("depotfromapp").is_some() || d.str("sharedinstall") == Some("1") {
                continue;
            }
            let manifest = d
                .get("manifests")
                .and_then(|m| m.get("public"))
                .and_then(|p| p.value.as_deref().or_else(|| p.str("gid")))
                .and_then(|g| g.trim().parse::<u64>().ok());
            let Some(manifest) = manifest else { continue };
            if !owned.contains(&depot) {
                continue;
            }
            any_owned = true;
            let config = d.get("config");
            let get = |k: &str| config.and_then(|c| c.str(k));
            if !list_has(get("oslist"), os) || get("lowviolence") == Some("1") {
                continue;
            }
            picked.push((depot, manifest, d));
        }
        let arch = |d: &Kv| d.str_at(&["config", "osarch"]).unwrap_or("").to_owned();
        if picked.iter().any(|(_, _, d)| arch(d) == "64") {
            picked.retain(|(_, _, d)| arch(d) != "32");
        }
        let lang = |d: &Kv| d.str_at(&["config", "language"]).unwrap_or("").to_owned();
        let mut wanted: Vec<(u32, u64, &Kv)> = picked
            .iter()
            .filter(|(_, _, d)| lang(d).is_empty() || lang(d).eq_ignore_ascii_case(language))
            .cloned()
            .collect();
        // (None in the language wanted: those in the game's own, as Steam
        // installs them.)
        if !picked
            .iter()
            .any(|(_, _, d)| lang(d).eq_ignore_ascii_case(language))
            && let Some(base) = depots
                .str("baselanguages")
                .and_then(|b| b.split(',').next())
                .map(str::trim)
                .filter(|b| !b.is_empty())
        {
            wanted.extend(
                picked
                    .iter()
                    .filter(|(_, _, d)| lang(d).eq_ignore_ascii_case(base))
                    .cloned(),
            );
        }
        // (Its depots for some OSes: one for this one wanted, not just the
        // ones for any OS.)
        let for_os = |d: &Kv| {
            d.str_at(&["config", "oslist"])
                .is_some_and(|l| !l.trim().is_empty())
        };
        let any_for_os = depots.children.iter().any(|(_, d)| for_os(d));
        if wanted.is_empty() || any_for_os && !wanted.iter().any(|(_, _, d)| for_os(d)) {
            continue;
        }
        let Some((exe, args, working_dir)) = launch(app, os) else {
            continue;
        };
        let install_dir = app
            .str_at(&["config", "installdir"])
            .or_else(|| app.str_at(&["common", "name"]))
            .unwrap_or("Game")
            .to_owned();
        return Ok(Plan {
            os: os.to_owned(),
            install_dir,
            depots: wanted.iter().map(|(d, m, _)| (*d, *m)).collect(),
            exe,
            args,
            working_dir,
            build: app
                .str_at(&["depots", "branches", "public", "buildid"])
                .unwrap_or_default()
                .to_owned(),
        });
    }
    if !any_owned {
        bail!("your Steam account has none of app {id}'s files (do you own it?)");
    }
    bail!(
        "Steam has no build of it that plays here (looked for {})",
        tried.join(", ")
    )
}

/// How an app starts on `os`: its launch option's program, arguments and
/// folder (the default one; a 64-bit one over a 32-bit one).
fn launch(app: &Kv, os: &str) -> Option<(PathBuf, String, PathBuf)> {
    let options = app.at(&["config", "launch"])?;
    let mut found: Vec<(i32, &Kv)> = Vec::new();
    for (_, l) in &options.children {
        let exe = l.str("executable").unwrap_or("").trim();
        if exe.is_empty() || exe.contains("://") {
            continue;
        }
        let lower = exe.to_ascii_lowercase();
        if [".pdf", ".txt", ".html", ".htm", ".url"]
            .iter()
            .any(|e| lower.ends_with(e))
        {
            continue;
        }
        let config = l.get("config");
        let get = |k: &str| config.and_then(|c| c.str(k));
        if !list_has(get("oslist"), os) || get("betakey").is_some_and(|b| !b.is_empty()) {
            continue;
        }
        let kind = l.str("type").unwrap_or("").to_ascii_lowercase();
        let rank = match kind.as_str() {
            "default" => 0,
            "" | "none" => 1,
            "option1" | "option2" | "option3" => 2,
            "server" | "editor" | "manual" | "bench" | "vr" | "othervr" | "openvroverlay"
            | "osvr" | "openxr" => continue,
            _ => 3,
        };
        let rank = rank * 2 + if get("osarch") == Some("32") { 1 } else { 0 };
        found.push((rank, l));
    }
    found.sort_by_key(|(r, _)| *r);
    let (_, l) = found.first()?;
    Some((
        path_of(l.str("executable").unwrap_or_default()),
        l.str("arguments").unwrap_or_default().trim().to_owned(),
        path_of(l.str("workingdir").unwrap_or_default()),
    ))
}

// ── Downloading ─────────────────────────────────────────────────────────

/// A game downloaded: where, how it starts, and what of Steam's it is.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Got {
    pub os: String,
    pub dir: PathBuf,
    pub exe: PathBuf,
    pub args: String,
    pub working_dir: PathBuf,
    pub build: String,
}

/// A manifest and the depot's key, to download its files with.
struct Depot {
    id: u32,
    key: Vec<u8>,
    manifest: Manifest,
}

async fn get_bytes(http: &reqwest::Client, url: &str) -> Result<Vec<u8>> {
    let r = http
        .get(url)
        .timeout(Duration::from_secs(120))
        .send()
        .await
        .context("couldn't reach Steam's content server")?
        .error_for_status()
        .context("Steam's content server said no")?;
    Ok(r.bytes().await?.to_vec())
}

/// A depot's manifest, from the first of `servers` that has it.
async fn fetch_manifest(
    http: &reqwest::Client,
    servers: &[String],
    depot: u32,
    gid: u64,
    code: u64,
) -> Result<Manifest> {
    let mut last = None;
    for server in servers.iter().take(5) {
        let url = if code != 0 {
            format!("{server}/depot/{depot}/manifest/{gid}/5/{code}")
        } else {
            format!("{server}/depot/{depot}/manifest/{gid}/5")
        };
        match get_bytes(http, &url).await.and_then(|b| parse_manifest(&b)) {
            Ok(m) => return Ok(m),
            Err(e) => last = Some(e),
        }
    }
    Err(last
        .unwrap_or_else(|| anyhow::anyhow!("no server"))
        .context(format!("couldn't get depot {depot}'s list of files")))
}

/// A chunk's data: downloaded (from one server, then the next if that
/// fails), decrypted, decompressed and checked.
async fn chunk_data(
    http: &reqwest::Client,
    servers: &[String],
    depot: u32,
    key: &[u8],
    chunk: &Chunk,
) -> Result<Vec<u8>> {
    let mut last = None;
    for attempt in 0..servers.len().clamp(1, 4) + 1 {
        let server = &servers[attempt % servers.len()];
        let url = format!("{server}/depot/{depot}/chunk/{}", chunk.hex());
        let got = async {
            let raw = get_bytes(http, &url).await?;
            let plain = decrypt(key, &raw)?;
            let data = decompress(&plain, chunk.size as usize)?;
            if data.len() != chunk.size as usize || adler(&data) != chunk.checksum {
                bail!("a chunk of the game came damaged");
            }
            anyhow::Ok(data)
        }
        .await;
        match got {
            Ok(d) => return Ok(d),
            Err(e) => {
                last = Some(e);
                tokio::time::sleep(Duration::from_millis(500 * attempt as u64)).await;
            }
        }
    }
    Err(last.unwrap_or_else(|| anyhow::anyhow!("no server")))
}

/// A chunk's data, and where in its file it goes.
async fn chunk_at(
    http: &reqwest::Client,
    servers: &[String],
    depot: u32,
    key: &[u8],
    chunk: &Chunk,
) -> Result<(u64, Vec<u8>)> {
    chunk_data(http, servers, depot, key, chunk)
        .await
        .map(|d| (chunk.offset, d))
}

/// A file's chunks, fetched a few at a time, in order.
fn chunks_in_order<'a>(
    http: &'a reqwest::Client,
    servers: &'a [String],
    depot: u32,
    key: &'a [u8],
    chunks: &'a [Chunk],
) -> impl n0_future::Stream<Item = Result<(u64, Vec<u8>)>> + Unpin + 'a {
    use n0_future::BufferedStreamExt;
    Box::pin(
        n0_future::stream::iter(
            chunks
                .iter()
                .map(move |c| chunk_at(http, servers, depot, key, c)),
        )
        .buffered_ordered(8),
    )
}

/// What Steam has for a game, asked of a CM: its plan for here, the
/// depots' keys and manifests, and the content servers.
async fn prepare(
    http: &reqwest::Client,
    login: &Login,
    app: u32,
    oses: &[&str],
    language: &str,
) -> Result<(Plan, Vec<Depot>, Vec<String>)> {
    let mut cm = Cm::connect(http).await?;
    cm.log_on(login.steamid, &login.refresh, &login.account)
        .await
        .map_err(steam_cm::signed_in_again)?;
    let (apps, depots) = steam_cm::owned(&mut cm).await?;
    if !apps.contains(&app) {
        bail!("your Steam account doesn't own it");
    }
    let token = cm.app_tokens(&[app]).await?.get(&app).copied().unwrap_or(0);
    let info = cm.product_info(&[(app, token)], &[]).await?;
    let kv = info
        .apps
        .get(&app)
        .context("Steam didn't give its details")?;
    let owned: HashSet<u32> = apps.union(&depots).copied().collect();
    let plan = plan(kv, app, oses, language, &owned)?;
    let servers = cm.content_servers(app).await?;
    let mut keys = HashMap::new();
    let mut codes = HashMap::new();
    for (depot, gid) in &plan.depots {
        keys.insert(*depot, cm.depot_key(*depot, app).await?);
        let code = cm
            .manifest_code(app, *depot, *gid, "public")
            .await
            .unwrap_or(0);
        codes.insert(*depot, code);
    }
    cm.log_off().await;
    let mut out = Vec::new();
    for (depot, gid) in &plan.depots {
        let key = keys.remove(depot).unwrap_or_default();
        let mut manifest = fetch_manifest(http, &servers, *depot, *gid, codes[depot]).await?;
        manifest.decrypt_names(&key)?;
        out.push(Depot {
            id: *depot,
            key,
            manifest,
        });
    }
    Ok((plan, out, servers))
}

/// A Steam game (`app`) downloaded into `folder` (its own folder in it),
/// for the first of `oses` Steam has it for. Files already there whole
/// are kept: an interrupted download goes on where it was.
pub async fn download(
    http: &reqwest::Client,
    login: &Login,
    app: u32,
    folder: &Path,
    oses: &[&str],
    progress: Arc<Progress>,
) -> Result<Got> {
    let (plan, depots, servers) = prepare(http, login, app, oses, "english").await?;
    let name = crate::engine::sanitize_folder_name(&plan.install_dir);
    let dir = folder.join(if name.is_empty() { "Game".into() } else { name });
    std::fs::create_dir_all(&dir)?;
    // Each file once (a later depot's over an earlier one's).
    let mut files: Vec<(usize, &File)> = Vec::new();
    let mut seen: HashMap<String, usize> = HashMap::new();
    for (i, d) in depots.iter().enumerate() {
        for f in &d.manifest.files {
            let key = f.name.replace('\\', "/").to_ascii_lowercase();
            match seen.get(&key) {
                Some(at) => files[*at] = (i, f),
                None => {
                    seen.insert(key, files.len());
                    files.push((i, f));
                }
            }
        }
    }
    let total: u64 = files
        .iter()
        .filter(|(_, f)| f.flags & DIRECTORY == 0)
        .map(|(_, f)| f.size)
        .sum();
    progress.total.store(total, Ordering::Relaxed);
    progress.done.store(0, Ordering::Relaxed);
    for (i, f) in files {
        if progress.cancel.load(Ordering::Relaxed) {
            bail!("cancelled");
        }
        let depot = &depots[i];
        let Some(rel) = safe_relative(&f.name) else {
            if f.name.trim_matches(['/', '\\', '.']).is_empty() {
                continue;
            }
            bail!("a file's path isn't safe: {}", f.name);
        };
        let to = dir.join(&rel);
        if f.flags & DIRECTORY != 0 {
            std::fs::create_dir_all(&to)?;
            continue;
        }
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent)?;
        }
        if f.flags & SYMLINK != 0 || !f.link.is_empty() {
            #[cfg(unix)]
            if let Some(target) = safe_relative(&f.link) {
                let _ = std::fs::remove_file(&to);
                let _ = std::os::unix::fs::symlink(target, &to);
            }
            continue;
        }
        if std::fs::metadata(&to).is_ok_and(|m| m.is_file() && m.len() == f.size) {
            progress.done.fetch_add(f.size, Ordering::Relaxed);
            continue;
        }
        let part = to.with_file_name(format!(
            "{}.ichioshi-part",
            to.file_name().unwrap_or_default().to_string_lossy()
        ));
        {
            use tokio::io::{AsyncSeekExt, AsyncWriteExt};
            let mut out = tokio::fs::File::create(&part).await?;
            out.set_len(f.size).await?;
            // A few chunks at once.
            use n0_future::StreamExt;
            let mut pending = chunks_in_order(http, &servers, depot.id, &depot.key, &f.chunks);
            while let Some(got) = pending.next().await {
                if progress.cancel.load(Ordering::Relaxed) {
                    bail!("cancelled");
                }
                let (offset, data) = got?;
                out.seek(std::io::SeekFrom::Start(offset)).await?;
                out.write_all(&data).await?;
                progress
                    .done
                    .fetch_add(data.len() as u64, Ordering::Relaxed);
            }
            out.flush().await?;
        }
        std::fs::rename(&part, &to)?;
        #[cfg(unix)]
        if f.flags & EXECUTABLE != 0 || plan.os != "windows" && to == dir.join(&plan.exe) {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&to, std::fs::Permissions::from_mode(0o755));
        }
    }
    // The game's app, beside its program: its Steamworks calls are for it
    // (and it doesn't restart itself through Steam).
    if let Some(parent) = dir.join(&plan.exe).parent() {
        let _ = std::fs::write(parent.join("steam_appid.txt"), app.to_string());
    }
    Ok(Got {
        os: if plan.os == "macos" {
            "osx".into()
        } else {
            plan.os.clone()
        },
        exe: plan.exe,
        args: plan.args,
        working_dir: plan.working_dir,
        build: plan.build,
        dir,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::vn::keyvalues::parse_text;
    use crate::vn::protobuf::Writer;

    /// Steam's symmetric encryption (as its servers do it), for tests.
    pub(crate) fn encrypt(key: &[u8], data: &[u8]) -> Vec<u8> {
        use aes::cipher::{BlockEncrypt, KeyInit, generic_array::GenericArray};
        let aes = aes::Aes256::new(GenericArray::from_slice(key));
        let iv = [7u8; 16];
        let mut enc_iv = GenericArray::clone_from_slice(&iv);
        aes.encrypt_block(&mut enc_iv);
        let mut out = enc_iv.to_vec();
        let pad = 16 - data.len() % 16;
        let mut padded = data.to_vec();
        padded.extend(std::iter::repeat_n(pad as u8, pad));
        let mut prev = iv;
        for block in padded.chunks(16) {
            let mut b = GenericArray::clone_from_slice(block);
            for (x, p) in b.iter_mut().zip(prev.iter()) {
                *x ^= p;
            }
            aes.encrypt_block(&mut b);
            prev.copy_from_slice(&b);
            out.extend_from_slice(&b);
        }
        out
    }

    /// A chunk as Steam's servers have it: "VZa" (LZMA), encrypted.
    pub(crate) fn vz(data: &[u8]) -> Vec<u8> {
        let mut lz = Vec::new();
        lzma_rs::lzma_compress(&mut &data[..], &mut lz).unwrap();
        let mut out = b"VZa".to_vec();
        out.extend([0, 0, 0, 0]);
        out.extend(&lz[..5]);
        out.extend(&lz[13..]);
        out.extend([0u8; 4]);
        out.extend((data.len() as u32).to_le_bytes());
        out.extend(b"zv");
        out
    }

    /// A manifest, as Steam's servers send one (zipped), its names
    /// encrypted with `key`.
    pub(crate) fn manifest(
        depot: u32,
        gid: u64,
        key: &[u8],
        files: &[(&str, u32, Vec<Chunk>, u64)],
    ) -> Vec<u8> {
        use base64::Engine;
        let mut payload = Writer::new();
        for (name, flags, chunks, size) in files {
            let mut f = Writer::new()
                .string(
                    1,
                    &base64::engine::general_purpose::STANDARD
                        .encode(encrypt(key, name.as_bytes())),
                )
                .varint(2, *size)
                .varint(3, *flags as u64);
            for c in chunks {
                f = f.message(
                    6,
                    Writer::new()
                        .bytes(1, &c.id)
                        .fixed32(2, c.checksum)
                        .varint(3, c.offset)
                        .varint(4, c.size as u64)
                        .varint(5, 0),
                );
            }
            payload = payload.message(1, f);
        }
        let payload = payload.finish();
        let meta = Writer::new()
            .varint(1, depot as u64)
            .varint(2, gid)
            .bool(4, true)
            .finish();
        let mut raw = Vec::new();
        for (magic, section) in [
            (PAYLOAD, payload),
            (METADATA, meta),
            (SIGNATURE, Vec::new()),
        ] {
            raw.extend(magic.to_le_bytes());
            raw.extend((section.len() as u32).to_le_bytes());
            raw.extend(section);
        }
        raw.extend(END.to_le_bytes());
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        zip.start_file("z", zip::write::SimpleFileOptions::default())
            .unwrap();
        std::io::Write::write_all(&mut zip, &raw).unwrap();
        zip.finish().unwrap().into_inner()
    }

    #[test]
    fn reads_chunks_as_steam_sends_them() {
        let key = [3u8; 32];
        let data = b"Lamp Street, a long night; ".repeat(40);
        assert_eq!(decrypt(&key, &encrypt(&key, &data)).unwrap(), data);
        assert!(decrypt(&[4u8; 32], &encrypt(&key, &data)).is_err());
        // LZMA ("VZa").
        assert_eq!(decompress(&vz(&data), data.len()).unwrap(), data);
        // Zstandard ("VSZa"): its footer after the frame.
        let mut z = b"VSZa".to_vec();
        z.extend([0; 4]);
        z.extend(ruzstd::encoding::compress_to_vec(
            &data[..],
            ruzstd::encoding::CompressionLevel::Fastest,
        ));
        z.extend([0; 12]);
        z.extend(b"zsv");
        assert_eq!(decompress(&z, data.len()).unwrap(), data);
        // A zip.
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        zip.start_file("z", zip::write::SimpleFileOptions::default())
            .unwrap();
        std::io::Write::write_all(&mut zip, &data).unwrap();
        let zipped = zip.finish().unwrap().into_inner();
        assert_eq!(decompress(&zipped, data.len()).unwrap(), data);
        assert!(decompress(b"nothing", 7).is_err());
        // Adler-32 from 0 (Wikipedia's example's, less its start of 1).
        assert_eq!(adler(b"Wikipedia"), 0x11E60398 - 0x00090001);
    }

    #[test]
    fn reads_a_manifest_and_its_names() {
        let key = [9u8; 32];
        let chunk = Chunk {
            id: vec![0xab; 20],
            checksum: 5,
            offset: 0,
            size: 4,
        };
        let raw = manifest(
            500141,
            77,
            &key,
            &[
                ("Lamp\\Lamp.exe", EXECUTABLE, vec![chunk.clone()], 4),
                ("Lamp\\saves", DIRECTORY, vec![], 0),
            ],
        );
        let mut m = parse_manifest(&raw).unwrap();
        assert_eq!((m.depot, m.gid, m.names_encrypted), (500141, 77, true));
        m.decrypt_names(&key).unwrap();
        assert_eq!(m.files[0].name, "Lamp\\Lamp.exe");
        assert_eq!(m.files[0].chunks, std::slice::from_ref(&chunk));
        assert_eq!(m.files[1].flags, DIRECTORY);
        assert_eq!(chunk.hex(), "ab".repeat(20));
    }

    pub(crate) const APP: &str = r#"
"appinfo"
{
	"appid"	"500140"
	"common" { "name" "Lamp Street" "oslist" "windows,linux" }
	"config"
	{
		"installdir" "Lamp Street"
		"launch"
		{
			"0" { "executable" "Lamp\\Lamp.exe" "arguments" "-w" "type" "default" "config" { "oslist" "windows" } }
			"1" { "executable" "lamp.sh" "type" "default" "config" { "oslist" "linux" } }
			"2" { "executable" "Manual.pdf" "type" "manual" }
			"3" { "executable" "Lamp\\Lamp32.exe" "type" "default" "config" { "oslist" "windows" "osarch" "32" } }
			"4" { "executable" "Lamp\\Beta.exe" "config" { "oslist" "windows" "betakey" "beta" } }
		}
	}
	"depots"
	{
		"228988" { "depotfromapp" "228980" }
		"500141" { "config" { "oslist" "windows" } "manifests" { "public" { "gid" "77" "size" "4" } } }
		"500142" { "config" { "oslist" "linux" } "manifests" { "public" "78" } }
		"500143" { "config" { "oslist" "windows" "language" "japanese" } "manifests" { "public" { "gid" "79" } } }
		"500144" { "config" { "oslist" "windows" "lowviolence" "1" } "manifests" { "public" { "gid" "80" } } }
		"500145" { "manifests" { "public" { "gid" "81" } } }
		"500146" { "config" { "oslist" "windows" } "manifests" { "public" { "gid" "82" } } }
		"branches" { "public" { "buildid" "1234" } }
	}
}
"#;

    /// Steam itself, logged on to as no one: Steamworks' redistributable
    /// (app 1007, which anyone may download), its details, its Windows
    /// depot's key and manifest, and one of its files downloaded.
    #[test]
    #[ignore = "network"]
    fn live_steam_anonymously() {
        let _net = crate::mock_http::real();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let http = reqwest::Client::new();
        rt.block_on(async {
            let mut cm = Cm::connect(&http).await.unwrap();
            cm.log_on_anonymously().await.unwrap();
            let (apps, depots) = steam_cm::owned(&mut cm).await.unwrap();
            println!("{} apps, {} depots for no one", apps.len(), depots.len());
            let token = cm
                .app_tokens(&[1007])
                .await
                .unwrap()
                .get(&1007)
                .copied()
                .unwrap_or(0);
            let info = cm.product_info(&[(1007, token)], &[]).await.unwrap();
            let app = info.apps.get(&1007).expect("its details");
            println!("{:?}", app.str_at(&["common", "name"]));
            let owned: HashSet<u32> = apps.union(&depots).copied().chain([1006]).collect();
            let depot = app
                .get("depots")
                .unwrap()
                .children
                .iter()
                .find_map(|(k, d)| {
                    let id: u32 = k.parse().ok()?;
                    let gid = d.at(&["manifests", "public"])?;
                    let gid = gid
                        .value
                        .as_deref()
                        .or(gid.str("gid"))?
                        .parse::<u64>()
                        .ok()?;
                    owned.contains(&id).then_some((id, gid))
                })
                .expect("a depot of it");
            println!("depot {depot:?}");
            let key = cm.depot_key(depot.0, 1007).await.unwrap();
            let code = cm
                .manifest_code(1007, depot.0, depot.1, "public")
                .await
                .unwrap();
            let servers = cm.content_servers(1007).await.unwrap();
            println!("{servers:?}");
            cm.log_off().await;
            let mut m = fetch_manifest(&http, &servers, depot.0, depot.1, code)
                .await
                .unwrap();
            m.decrypt_names(&key).unwrap();
            let f = m
                .files
                .iter()
                .filter(|f| !f.chunks.is_empty())
                .min_by_key(|f| f.size)
                .expect("a file");
            println!("{} ({} bytes, {} chunks)", f.name, f.size, f.chunks.len());
            let data = chunk_data(&http, &servers, depot.0, &key, &f.chunks[0])
                .await
                .unwrap();
            assert_eq!(data.len(), f.chunks[0].size as usize);
        });
    }

    #[test]
    fn picks_the_depots_and_program_for_here() {
        let kv = parse_text(APP).unwrap();
        let app = kv.get("appinfo").unwrap();
        // (500146 isn't yours.)
        let owned: HashSet<u32> = [500140, 500141, 500142, 500143, 500144, 500145, 228988].into();
        let p = plan(app, 500140, &["windows"], "english", &owned).unwrap();
        assert_eq!(p.os, "windows");
        assert_eq!(p.depots, [(500141, 77), (500145, 81)]);
        assert_eq!(p.exe, PathBuf::from("Lamp/Lamp.exe"));
        assert_eq!(p.args, "-w");
        assert_eq!(p.install_dir, "Lamp Street");
        assert_eq!(p.build, "1234");
        let p = plan(app, 500140, &["linux", "windows"], "japanese", &owned).unwrap();
        assert_eq!(p.os, "linux");
        assert_eq!(p.depots, [(500142, 78), (500145, 81)]);
        assert_eq!(p.exe, PathBuf::from("lamp.sh"));
        let p = plan(app, 500140, &["windows"], "japanese", &owned).unwrap();
        assert_eq!(p.depots, [(500141, 77), (500143, 79), (500145, 81)]);
        // A game in Japanese alone: its Japanese depot, English asked for.
        let ja = APP.replace(
            "\"branches\"",
            "\"baselanguages\" \"japanese\"\n\t\t\"branches\"",
        );
        let kv_ja = parse_text(&ja).unwrap();
        let p = plan(
            kv_ja.get("appinfo").unwrap(),
            500140,
            &["windows"],
            "english",
            &owned,
        )
        .unwrap();
        assert_eq!(p.depots, [(500141, 77), (500145, 81), (500143, 79)]);
        // Its Linux depot not yours: Windows', not Linux's shared files alone.
        let no_linux: HashSet<u32> = owned.iter().copied().filter(|d| *d != 500142).collect();
        let p = plan(app, 500140, &["linux", "windows"], "english", &no_linux).unwrap();
        assert_eq!(
            (p.os.as_str(), p.depots.as_slice()),
            ("windows", &[(500141, 77), (500145, 81)][..])
        );
        // Not for macOS; none of it yours.
        assert!(plan(app, 500140, &["osx"], "english", &owned).is_err());
        let e = plan(app, 500140, &["windows"], "english", &HashSet::new()).unwrap_err();
        assert!(e.to_string().contains("do you own it"), "{e}");
    }
}
