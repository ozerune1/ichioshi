//! Signing in to a store on its own page (its captcha and all): on a
//! computer in Ichioshi's sign-in window (ichioshi-web, beside the app: the
//! system's web view), on the phone in its own (the phone app's). What
//! comes back is the store's session: its cookies, by address (a bot
//! check's pass among them, Cloudflare's), and the browser's User-Agent,
//! which Ichioshi then speaks with to that store (a check's pass holds only
//! for the browser that earned it).

use std::collections::BTreeMap;
use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

/// A store's sign-in page: where it starts, what's in the address once
/// you're signed in ("!login": once it has left the pages with "login" in
/// their address; "cookie:x": once a cookie named x… is set), and the
/// addresses whose cookies are its session. Never done on a bot check's
/// page ("Just a moment…"): once it's past it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    pub title: String,
    pub start: String,
    pub done: String,
    pub cookie_urls: Vec<String>,
    /// Cookies put in before it opens (by address, "a=b; c=d"): the
    /// session you have, so signing in again is only getting past its
    /// check again.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub preload: BTreeMap<String, String>,
}

impl Page {
    /// Opened with the session you have, when it can tell you're signed
    /// in from its cookies ("cookie:x"; one telling by the address would
    /// never see you sign in).
    pub fn with_session(mut self, s: Option<&Session>) -> Page {
        if let Some(s) = s.filter(|_| self.done.starts_with("cookie:")) {
            self.preload = (s.cookies.iter())
                .filter(|(_, c)| !c.is_empty())
                .map(|(u, c)| (u.clone(), c.clone()))
                .collect();
        }
        self
    }
}

/// A store's session: its cookies, by address ("name=value; ..." each),
/// and the User-Agent of the browser they're from (said to the store with
/// them).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Session {
    pub cookies: BTreeMap<String, String>,
    pub user_agent: Option<String>,
}

impl Session {
    /// The Cookie header for `url` (its address's, else the first's).
    pub fn header_for(&self, url: &str) -> Option<String> {
        let host = url::Url::parse(url).ok()?.host_str()?.to_owned();
        (self.cookies.iter())
            .find(|(u, _)| {
                url::Url::parse(u)
                    .ok()
                    .and_then(|u| u.host_str().map(str::to_owned))
                    == Some(host.clone())
            })
            .or(self.cookies.iter().next())
            .map(|(_, c)| c.clone())
            .filter(|c| !c.is_empty())
    }

    /// From what a sign-in window said: {"cookies": {url: [[name, value],
    /// ...]}, "userAgent": ...} (the computer's), or {url: "a=b; c=d",
    /// "userAgent": ...} (the phone's).
    pub fn from_said(v: &serde_json::Value) -> Session {
        let mut cookies = BTreeMap::new();
        let all = v.get("cookies").unwrap_or(v);
        let user_agent = (v["userAgent"].as_str())
            .map(str::trim)
            .filter(|u| !u.is_empty())
            .map(str::to_owned);
        for (url, list) in all.as_object().into_iter().flatten() {
            if url == "userAgent" {
                continue;
            }
            let pairs: Vec<(String, String)> = match list {
                serde_json::Value::Array(a) => a
                    .iter()
                    .filter_map(|p| Some((p[0].as_str()?.to_owned(), p[1].as_str()?.to_owned())))
                    .collect(),
                serde_json::Value::String(s) => s
                    .split(';')
                    .filter_map(|p| {
                        let (n, v) = p.trim().split_once('=')?;
                        Some((n.to_owned(), v.to_owned()))
                    })
                    .collect(),
                _ => Vec::new(),
            };
            let header = pairs
                .into_iter()
                .map(|(n, v)| format!("{n}={v}"))
                .collect::<Vec<_>>()
                .join("; ");
            cookies.insert(url.clone(), header);
        }
        Session {
            cookies,
            user_agent,
        }
    }

    /// All its addresses' cookies together (a store whose session is on
    /// its whole domain, its file servers' too: DLsite's), each name once.
    pub fn header_merged(&self) -> Option<String> {
        let mut seen = std::collections::HashSet::new();
        let all: Vec<String> = (self.cookies.values())
            .flat_map(|h| h.split(';'))
            .map(|c| c.trim().to_owned())
            .filter(|c| !c.is_empty())
            .filter(|c| seen.insert(c.split('=').next().unwrap_or_default().to_owned()))
            .collect();
        (!all.is_empty()).then(|| all.join("; "))
    }

    pub fn is_empty(&self) -> bool {
        self.cookies.values().all(String::is_empty)
    }
}

/// Where the sign-in window is: beside this program.
pub fn window_program() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let name = if cfg!(windows) {
        "ichioshi-web.exe"
    } else {
        "ichioshi-web"
    };
    let p = exe.parent()?.join(name);
    p.is_file().then_some(p)
}

// ── Its engine: the system's WebKitGTK, or GNOME's Flatpak runtime's ────

/// GNOME's Flatpak runtime, got from Flathub for the sign-in window where
/// the system has no WebKitGTK 4.1 (SteamOS): the one it was tried with.
pub const GNOME_RUNTIME: &str = "org.gnome.Platform//51";
/// About how much getting it downloads (said before you do).
pub const GNOME_RUNTIME_SIZE: &str = "about 450 MB";

/// How the sign-in window runs on this computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Engine {
    /// By itself, with the system's web view.
    System,
    /// In a Flatpak runtime that has WebKitGTK 4.1 (its ref, as Flatpak
    /// lists it): the system has none (SteamOS).
    Flatpak(String),
    /// Neither: no WebKitGTK 4.1 here, nor a runtime with it
    /// (`flatpak`: whether Flatpak is here, to get GNOME's).
    Missing { flatpak: bool },
}

impl Engine {
    /// Why the sign-in window can't run, when it can't.
    pub fn missing(&self) -> Option<String> {
        match self {
            Engine::Missing { flatpak: true } => Some(
                "Ichioshi's browser needs WebKitGTK, which this system doesn't have. Download the \
                 GNOME runtime, which includes it, in Settings › Built-in browser"
                    .into(),
            ),
            Engine::Missing { flatpak: false } => Some(
                "Ichioshi's browser needs WebKitGTK 4.1. Install webkit2gtk-4.1 with your package \
                 manager"
                    .into(),
            ),
            _ => None,
        }
    }
}

/// How the sign-in window (`program`) runs here: by itself, if the
/// system's WebKitGTK is there (always, but on Linux); else in a Flatpak
/// runtime with WebKitGTK 4.1, if one's installed (the newest GNOME one);
/// else not. (Asks the system: run off the UI's thread, but for once.)
pub fn engine(program: &std::path::Path) -> Engine {
    static BY_ITSELF: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if !cfg!(any(target_os = "linux", target_os = "freebsd"))
        || *BY_ITSELF.get_or_init(|| starts_by_itself(program))
    {
        return Engine::System;
    }
    flatpak_engine()
}

/// Whether the system can start `program` (the sign-in window): run with
/// nothing to do, it says how it's used, unless the system can't load it
/// (its WebKitGTK isn't there): then the loader says so, with 127.
fn starts_by_itself(program: &std::path::Path) -> bool {
    std::process::Command::new(program)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .output()
        .map_or(true, |out| {
            !libraries_missing(out.status.code(), &out.stderr)
        })
}

/// The sign-in window in a Flatpak runtime with WebKitGTK 4.1, if one's
/// installed (found once; looked for again while there's none).
fn flatpak_engine() -> Engine {
    static RUNTIME: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
    let mut known = RUNTIME.lock().unwrap();
    if known.is_none() {
        *known = flatpak_runtime();
    }
    match known.clone() {
        Some(r) => Engine::Flatpak(r),
        None => Engine::Missing {
            flatpak: std::process::Command::new("flatpak")
                .arg("--version")
                .output()
                .is_ok_and(|o| o.status.success()),
        },
    }
}

/// Whether a program didn't start for want of a library (the loader's
/// "error while loading shared libraries", and 127).
fn libraries_missing(code: Option<i32>, stderr: &[u8]) -> bool {
    code == Some(127)
        && String::from_utf8_lossy(stderr).contains("error while loading shared libraries")
}

/// The installed Flatpak runtime with WebKitGTK 4.1 in it: the newest
/// of GNOME's (the user's or the system's installation) that has it.
fn flatpak_runtime() -> Option<String> {
    let out = std::process::Command::new("flatpak")
        .args(["list", "--runtime", "--columns=ref,installation"])
        .output()
        .ok()?;
    let listed = String::from_utf8_lossy(&out.stdout);
    let mut gnome = gnome_runtimes(&listed);
    gnome.sort_by_key(|g| std::cmp::Reverse(g.0));
    gnome.into_iter().find_map(|(_, r, installation)| {
        let at = std::process::Command::new("flatpak")
            .arg("info")
            .arg(format!("--{installation}"))
            .arg("--show-location")
            .arg(&r)
            .output()
            .ok()?;
        let files = PathBuf::from(String::from_utf8_lossy(&at.stdout).trim()).join("files/lib");
        let has = (std::fs::read_dir(files).into_iter().flatten().flatten())
            .any(|d| d.path().join("libwebkit2gtk-4.1.so.0").exists());
        has.then_some(r)
    })
}

/// GNOME's runtimes in `flatpak list`'s lines (ref, installation): each
/// its version, ref and installation ("user" or "system").
fn gnome_runtimes(listed: &str) -> Vec<(u32, String, String)> {
    (listed.lines())
        .filter_map(|line| {
            let mut cols = line.split('\t');
            let r = cols.next()?.trim();
            let installation = cols.next().unwrap_or("user").trim();
            let mut parts = r.trim_start_matches("runtime/").split('/');
            (parts.next()? == "org.gnome.Platform").then_some(())?;
            let _arch = parts.next()?;
            let version = parts.next()?.parse().ok()?;
            let installation = match installation {
                "system" => "system",
                _ => "user",
            };
            Some((version, r.to_owned(), installation.to_owned()))
        })
        .collect()
}

/// The command starting the sign-in window (`program`) as `engine` says,
/// its arguments to follow. In a Flatpak runtime, it has the network, the
/// display, sound and the GPU, its own folder to read, and only `writes`
/// to write to (a download's folder); it ends with Ichioshi.
pub fn window_command(
    program: &std::path::Path,
    engine: &Engine,
    writes: &[&std::path::Path],
) -> Result<std::process::Command> {
    if let Some(why) = engine.missing() {
        bail!(why);
    }
    let Engine::Flatpak(runtime) = engine else {
        return Ok(std::process::Command::new(program));
    };
    let mut c = std::process::Command::new("flatpak");
    c.arg("run").arg("--die-with-parent").args([
        "--share=network",
        "--share=ipc",
        "--socket=x11",
        "--socket=wayland",
        "--socket=pulseaudio",
        "--device=dri",
    ]);
    if let Some(dir) = program.parent() {
        c.arg(format!("--filesystem={}:ro", dir.display()));
    }
    for dir in writes {
        c.arg(format!("--filesystem={}", dir.display()));
    }
    c.arg(format!("--command={}", program.display()))
        .arg(runtime);
    Ok(c)
}

/// How the sign-in window runs here, asked off this thread.
async fn engine_here(program: &std::path::Path) -> Engine {
    let program = program.to_owned();
    tokio::task::spawn_blocking(move || engine(&program))
        .await
        .unwrap_or(Engine::System)
}

/// GNOME's Flatpak runtime got from Flathub (for you: in your own
/// installation, Flathub added there if it isn't), for the sign-in window
/// on a system without WebKitGTK; how it then runs.
pub async fn get_gnome_runtime(program: PathBuf) -> Result<Engine> {
    let flatpak = |args: &[&str]| {
        let mut c = tokio::process::Command::new("flatpak");
        c.args(args).stdin(std::process::Stdio::null());
        c
    };
    let said = |out: &std::process::Output| {
        let err = String::from_utf8_lossy(&out.stderr);
        (err.lines().rev())
            .map(str::trim)
            .find(|l| !l.is_empty())
            .unwrap_or("it stopped")
            .to_owned()
    };
    let out = flatpak(&[
        "remote-add",
        "--user",
        "--if-not-exists",
        "flathub",
        "https://dl.flathub.org/repo/flathub.flatpakrepo",
    ])
    .output()
    .await
    .context("Flatpak didn't start")?;
    if !out.status.success() {
        bail!("Flathub couldn't be added: {}", said(&out));
    }
    let out = flatpak(&[
        "install",
        "--user",
        "--noninteractive",
        "-y",
        "flathub",
        GNOME_RUNTIME,
    ])
    .output()
    .await
    .context("Flatpak didn't start")?;
    if !out.status.success() {
        bail!("Flatpak couldn't download it: {}", said(&out));
    }
    match engine_here(&program).await {
        Engine::Missing { .. } => bail!("it's installed, but doesn't include WebKitGTK 4.1"),
        e => Ok(e),
    }
}

/// Signs in on a computer: the sign-in window, until you're signed in (or
/// close it: "closed").
pub async fn on_a_computer(page: &Page) -> Result<Session> {
    Ok(Session::from_said(&window(page).await?))
}

/// The sign-in window, until it's done (or closed: "closed"): what it said.
async fn window(page: &Page) -> Result<serde_json::Value> {
    let program = window_program()
        .context("Ichioshi's sign-in window (ichioshi-web) is missing from the app's folder")?;
    let engine = engine_here(&program).await;
    let out = tokio::process::Command::from(window_command(&program, &engine, &[])?)
        .env(
            "ICHIOSHI_WEB_COOKIES",
            serde_json::to_string(&page.preload).unwrap_or_default(),
        )
        .arg(&page.title)
        .arg(&page.start)
        .arg(&page.done)
        .args(&page.cookie_urls)
        .kill_on_drop(true)
        .output()
        .await
        .context("the sign-in window didn't start")?;
    match out.status.code() {
        Some(0) => {}
        Some(2) => bail!("closed"),
        _ => {
            let said = String::from_utf8_lossy(&out.stderr);
            let mut why = said.lines().last().unwrap_or("it stopped").to_owned();
            if cfg!(target_os = "linux")
                && engine == Engine::System
                && (why.contains("webkit") || why.is_empty() || !out.status.success())
            {
                why.push_str(
                    " (it needs WebKitGTK 4.1; install webkit2gtk-4.1 with your package manager)",
                );
            }
            bail!("the sign-in window couldn't open: {why}");
        }
    }
    serde_json::from_slice(&out.stdout).context("the sign-in window sent an unexpected response")
}

// ── Reading in a browser ────────────────────────────────────────────────

/// A page read in a browser (a web view: the sign-in page's engine), for
/// a store whose bot check turns away anything else: its page, or where a
/// download link really goes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Browse {
    pub url: String,
    /// "page": its HTML; "download": where the file really is (the address
    /// it's sent on to, off the store's host, or the download's own);
    /// "pass": a site's own page for a file passed (`script` run on it
    /// until it says "sent", or on each page it leads to for as long as it
    /// says "next"), then where it sends the browser ("download": off the
    /// site; or, its answer a page of the site's, "html").
    pub mode: String,
    /// Your session there, put in first (by address, "a=b; c=d").
    pub cookies: BTreeMap<String, String>,
    /// The addresses whose cookies come back.
    pub cookie_urls: Vec<String>,
    /// How long to wait for the store's check to let it through.
    pub timeout_secs: u64,
    /// Never shown (on a computer: not even if the check wants you), for
    /// a read nobody's waiting on (a price).
    #[serde(default)]
    pub quiet: bool,
    /// "save": where the file goes (a path on this device).
    #[serde(default)]
    pub save_to: String,
    /// "pass": what passes the page, run on it every half second until it
    /// says "sent" (until then, what it's waiting on: "checking" (the
    /// page's check), "waiting", "none"); or "next": it pressed what leads
    /// on, and it's run on the pages that leads to too, until one sends the
    /// browser off the site (or, saying "none", is read as its answer).
    #[serde(default)]
    pub script: String,
    /// "pass": the only hosts off the site taken as where it sends the
    /// browser (a file host; a subdomain's the same host): sent elsewhere
    /// (an ad's), it's kept on the page. None: anywhere off the site.
    #[serde(default)]
    pub to_hosts: Vec<String>,
    /// "pass": the site's other hosts (names it also goes by, which its
    /// pages may send the browser to as its own: ouo.io's ouo.press);
    /// where it starts is the site's, "www." or not, a subdomain the same.
    #[serde(default)]
    pub site_hosts: Vec<String>,
}

/// What a browser read.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Browsed {
    /// Where it ended up.
    pub url: String,
    pub html: String,
    /// Where the file really is ("download").
    pub download: String,
    /// How big the file saved is ("save").
    pub saved: u64,
    pub user_agent: String,
    /// What went wrong, said ("check": the store's check didn't let it
    /// through).
    pub error: String,
    /// Given up on: the page's title, and the start of its text (what page
    /// it was, for the error to say).
    pub title: String,
    pub text: String,
}

type BrowseFn = dyn Fn(
        Browse,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Browsed, String>> + Send>>
    + Send
    + Sync;

/// The phone's browser (its app's web view), set by the phone app; none:
/// the computer's (the sign-in window, hidden).
static BROWSER: std::sync::Mutex<Option<std::sync::Arc<BrowseFn>>> = std::sync::Mutex::new(None);

/// One read at a time (a browser's cookies are shared).
static BROWSING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Sets the browser pages are read in (the phone app's).
pub fn set_browser(
    f: impl Fn(
        Browse,
    )
        -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Browsed, String>> + Send>>
    + Send
    + Sync
    + 'static,
) {
    *BROWSER.lock().unwrap() = Some(std::sync::Arc::new(f));
}

/// One test at a time with a stand-in browser (tests run together, and
/// the browser is one for all): held while it's set.
#[cfg(test)]
pub static TEST_BROWSER: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The browser set aside (tests).
#[cfg(test)]
pub fn clear_browser() {
    *BROWSER.lock().unwrap() = None;
}

/// Whether pages can be read in a browser here: always, but in tests only
/// with a stand-in browser set (none is started for them).
pub fn may_browse() -> bool {
    cfg!(not(test)) || BROWSER.lock().unwrap().is_some()
}

/// Reads a page in a browser (see Browse).
pub async fn browse(b: Browse) -> Result<Browsed> {
    let _one = BROWSING.lock().await;
    let phone = BROWSER.lock().unwrap().clone();
    let got = match phone {
        Some(f) => f(b).await.map_err(|e| anyhow::anyhow!(e))?,
        None => browse_on_a_computer(&b).await?,
    };
    Ok(got)
}

/// A file downloaded by the browser itself into `to` (for a site whose
/// check turns away anything but a browser, even with its pass: Cloudflare
/// judges the client, not only its cookie), with your session there: its
/// size.
pub async fn save_in_browser(
    url: &str,
    to: &std::path::Path,
    cookies: BTreeMap<String, String>,
) -> Result<u64> {
    if let Some(dir) = to.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let got = browse(Browse {
        url: url.to_owned(),
        mode: "save".into(),
        cookies,
        cookie_urls: Vec::new(),
        timeout_secs: 4 * 3600,
        quiet: false,
        save_to: to.to_string_lossy().into_owned(),
        script: String::new(),
        to_hosts: Vec::new(),
        site_hosts: Vec::new(),
    })
    .await?;
    if !got.error.is_empty() {
        bail!("the browser couldn't download it: {}", got.error);
    }
    if got.saved == 0 {
        bail!("the browser downloaded nothing");
    }
    Ok(got.saved)
}

/// On a computer: the sign-in window, hidden (shown if the store's check
/// wants you), reading the page.
async fn browse_on_a_computer(b: &Browse) -> Result<Browsed> {
    let program = window_program()
        .context("Ichioshi's sign-in window (ichioshi-web) is missing from the app's folder")?;
    let engine = engine_here(&program).await;
    browse_with(&program, &engine, b).await
}

/// The sign-in window (`program`, run as `engine` says) reading a page.
async fn browse_with(program: &std::path::Path, engine: &Engine, b: &Browse) -> Result<Browsed> {
    // (A download's folder: one it may write to, in a Flatpak runtime.)
    let save_in = (!b.save_to.is_empty())
        .then(|| {
            std::path::Path::new(&b.save_to)
                .parent()
                .map(std::path::Path::to_owned)
        })
        .flatten();
    if let Some(dir) = &save_in {
        let _ = std::fs::create_dir_all(dir);
    }
    let writes: Vec<&std::path::Path> = save_in.as_deref().into_iter().collect();
    let out = tokio::process::Command::from(window_command(program, engine, &writes)?)
        .env(
            "ICHIOSHI_WEB_COOKIES",
            serde_json::to_string(&b.cookies).unwrap_or_default(),
        )
        .env("ICHIOSHI_WEB_READ", &b.mode)
        .env("ICHIOSHI_WEB_QUIET", if b.quiet { "1" } else { "" })
        .env("ICHIOSHI_WEB_SAVE_TO", &b.save_to)
        .env("ICHIOSHI_WEB_SCRIPT", &b.script)
        .env("ICHIOSHI_WEB_TO", b.to_hosts.join(" "))
        .env("ICHIOSHI_WEB_SITE", b.site_hosts.join(" "))
        .env("ICHIOSHI_WEB_TIMEOUT", b.timeout_secs.to_string())
        .arg("Ichioshi")
        .arg(&b.url)
        .arg("read")
        .args(&b.cookie_urls)
        .kill_on_drop(true)
        .output()
        .await
        .context("the sign-in window didn't start")?;
    if out.status.code() == Some(2) {
        bail!("closed");
    }
    if !out.status.success() {
        let said = String::from_utf8_lossy(&out.stderr);
        bail!(
            "the browser couldn't read it: {}",
            said.lines().last().unwrap_or("it stopped")
        );
    }
    serde_json::from_slice(&out.stdout).context("the browser sent an unexpected response")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_from_either_window() {
        let ua = "Mozilla/5.0 (Linux; Android 15) Chrome/140";
        let computer = serde_json::json!({"url": "https://store.example/mypage", "userAgent": ua,
            "cookies": {
            "https://store.example/": [["PHPSESSID", "abc"], ["cf_clearance", "pass"], ["remember", "1"]],
            "https://play.store.example/": []}});
        let s = Session::from_said(&computer);
        assert_eq!(
            s.header_for("https://store.example/library?page=2")
                .as_deref(),
            Some("PHPSESSID=abc; cf_clearance=pass; remember=1")
        );
        assert_eq!(s.user_agent.as_deref(), Some(ua));
        assert_eq!(
            s.header_for("https://play.store.example/api").as_deref(),
            None
        );
        let phone = serde_json::json!({"https://store.example/":
            "PHPSESSID=abc; cf_clearance=pass; remember=1", "userAgent": ua});
        let p = Session::from_said(&phone);
        assert_eq!(
            p.cookies,
            s.cookies
                .clone()
                .into_iter()
                .filter(|(_, c)| !c.is_empty())
                .collect()
        );
        assert_eq!(p.user_agent.as_deref(), Some(ua));
        assert!(Session::default().is_empty());
    }

    /// A file downloaded by the browser: asked to save it at the path,
    /// with the session; its size back; a browser that couldn't, said.
    #[test]
    fn a_file_saved_by_the_browser() {
        let dir = tempfile::tempdir().unwrap();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let _one = crate::web_sign_in::TEST_BROWSER
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        set_browser(|b: Browse| {
            Box::pin(async move {
                assert_eq!(b.mode, "save");
                if b.url.contains("missing") {
                    return Ok(Browsed {
                        error: "it showed a page instead of a file (404)".into(),
                        ..Default::default()
                    });
                }
                assert_eq!(b.cookies["https://store.example/"], "session=me");
                std::fs::write(&b.save_to, b"PK patch").unwrap();
                Ok(Browsed {
                    url: b.url.clone(),
                    saved: 8,
                    ..Default::default()
                })
            })
        });
        let to = dir.path().join("dl/patch.zip");
        let cookies: BTreeMap<String, String> =
            [("https://store.example/".to_owned(), "session=me".to_owned())].into();
        let size = rt
            .block_on(save_in_browser(
                "https://files.store.example/patch.zip",
                &to,
                cookies.clone(),
            ))
            .unwrap();
        assert_eq!(
            (size, std::fs::read(&to).unwrap()),
            (8, b"PK patch".to_vec())
        );
        let failed = rt
            .block_on(save_in_browser(
                "https://files.store.example/missing.zip",
                &to,
                cookies,
            ))
            .unwrap_err()
            .to_string();
        assert!(failed.contains("a page instead of a file"), "{failed}");
        clear_browser();
    }

    /// Signing in again opens with your session, when the page tells
    /// you're signed in by a cookie (by the address: it never could).
    #[test]
    fn signing_in_again_opens_with_your_session() {
        let page = |done: &str| Page {
            title: "Sign in".into(),
            start: "https://store.example/account/".into(),
            done: done.into(),
            cookie_urls: vec!["https://store.example/".into()],
            preload: BTreeMap::new(),
        };
        let s = Session::from_said(&serde_json::json!({
            "https://store.example/": "wordpress_logged_in_x=1; cf_clearance=old"}));
        let again = page("cookie:wordpress_logged_in_").with_session(Some(&s));
        assert_eq!(
            again.preload["https://store.example/"],
            "wordpress_logged_in_x=1; cf_clearance=old"
        );
        assert!(page("!login").with_session(Some(&s)).preload.is_empty());
        assert!(
            page("cookie:x").with_session(None).preload.is_empty(),
            "a first sign-in: nothing"
        );
        let said = serde_json::to_value(page("!login")).unwrap();
        assert!(said.get("preload").is_none(), "{said}");
    }
    /// GNOME's runtimes in Flatpak's list (with each one's installation),
    /// nothing else.
    #[test]
    fn gnome_runtimes_in_flatpaks_list() {
        let listed = "org.freedesktop.Platform.GL.default/x86_64/26.08\tuser\n\
                      org.gnome.Platform/x86_64/49\tsystem\n\
                      org.gnome.Platform.Locale/x86_64/51\tuser\n\
                      org.gnome.Platform/x86_64/51\tuser\n\
                      org.gnome.Sdk/x86_64/51\tuser\n\
                      org.gnome.Platform/x86_64/master\tuser\n";
        assert_eq!(
            gnome_runtimes(listed),
            vec![
                (49, "org.gnome.Platform/x86_64/49".into(), "system".into()),
                (51, "org.gnome.Platform/x86_64/51".into(), "user".into()),
            ]
        );
    }

    /// The loader's own complaint (127) is what says the system can't
    /// start it (no WebKitGTK); the window saying how it's used, or
    /// another failure, isn't.
    #[test]
    fn a_window_the_system_cant_start() {
        let said = b"ichioshi-web: error while loading shared libraries: \
                     libwebkit2gtk-4.1.so.0: cannot open shared object file: No such file or directory\n";
        assert!(libraries_missing(Some(127), said));
        assert!(!libraries_missing(
            Some(64),
            b"usage: ichioshi-web <title> <start url>"
        ));
        assert!(!libraries_missing(
            Some(127),
            b"sh: ichioshi-web: not found"
        ));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let dir = tempfile::tempdir().unwrap();
            let script = |name: &str, body: &str| {
                let p = dir.path().join(name);
                std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
                std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
                p
            };
            let without = script(
                "without",
                "echo \"$0: error while loading shared libraries: libwebkit2gtk-4.1.so.0: \
                 cannot open shared object file\" >&2; exit 127",
            );
            assert!(!starts_by_itself(&without));
            let with = script("with", "echo 'usage: ichioshi-web' >&2; exit 64");
            assert!(starts_by_itself(&with));
        }
    }

    /// Started by itself; or in a Flatpak runtime, with the network, the
    /// display, sound and the GPU, its own folder to read, only the
    /// download's folder to write to, and its own arguments after; with
    /// neither, why (and where to get it).
    #[test]
    fn the_window_in_a_flatpak_runtime() {
        use std::path::Path;
        let program = Path::new("/home/deck/.local/bin/ichioshi-web");
        let c = window_command(program, &Engine::System, &[]).unwrap();
        assert_eq!(c.get_program(), program);
        assert_eq!(c.get_args().count(), 0);
        let save = Path::new("/home/deck/Downloads/Night Tide");
        let runtime = Engine::Flatpak("org.gnome.Platform/x86_64/51".into());
        let mut c = window_command(program, &runtime, &[save]).unwrap();
        c.arg("Ichioshi");
        assert_eq!(c.get_program(), "flatpak");
        let args: Vec<String> = (c.get_args())
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            args,
            [
                "run",
                "--die-with-parent",
                "--share=network",
                "--share=ipc",
                "--socket=x11",
                "--socket=wayland",
                "--socket=pulseaudio",
                "--device=dri",
                "--filesystem=/home/deck/.local/bin:ro",
                "--filesystem=/home/deck/Downloads/Night Tide",
                "--command=/home/deck/.local/bin/ichioshi-web",
                "org.gnome.Platform/x86_64/51",
                "Ichioshi",
            ]
        );
        let e = window_command(program, &Engine::Missing { flatpak: true }, &[]).unwrap_err();
        assert!(e.to_string().contains("Settings › Built-in browser"), "{e}");
        let e = window_command(program, &Engine::Missing { flatpak: false }, &[]).unwrap_err();
        assert!(e.to_string().contains("webkit2gtk-4.1"), "{e}");
    }

    /// The real sign-in window (`cargo build -p ichioshi-web` first), out
    /// of sight, passing a stand-in of a link shortener's pages with
    /// ouo.io's script, as they'd be passed for a download: its link sends
    /// it on to another of the site's names; there, its button is put on
    /// the page only after the page has drawn a while (animation frames,
    /// which a hidden page never gets), and the next page's countdown runs
    /// only while it's shown; that page's button sends it to the file's
    /// host, where it's taken as the file's address. A page with no button:
    /// given up on, with what page it was. As the system runs it, and in
    /// GNOME's Flatpak runtime too if one's installed. Needs a display
    /// (xvfb-run):
    /// `cargo test -p ichioshi a_shorteners_pages_passed_out_of_sight -- --ignored`
    #[test]
    #[ignore]
    fn a_shorteners_pages_passed_out_of_sight() {
        use std::io::{BufRead, Write};
        let program =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/debug/ichioshi-web");
        assert!(
            program.is_file(),
            "build it first: cargo build -p ichioshi-web"
        );
        // (Its names, and the file host's, all this computer.)
        let server = std::net::TcpListener::bind("0.0.0.0:0").unwrap();
        let port = server.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for mut stream in server.incoming().flatten() {
                let mut first = String::new();
                let mut host = String::new();
                let mut reader = std::io::BufReader::new(stream.try_clone().unwrap());
                let _ = reader.read_line(&mut first);
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) <= 2 {
                        break;
                    }
                    if let Some(h) = line.to_lowercase().strip_prefix("host:") {
                        host = h.trim().split(':').next().unwrap_or_default().to_owned();
                    }
                }
                let path = first.split(' ').nth(1).unwrap_or_default().to_owned();
                let page = |body: &str| {
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\n\
                         Connection: close\r\n\r\n{body}",
                        body.len()
                    )
                };
                let sent_to = |to: String| {
                    format!(
                        "HTTP/1.1 302 Found\r\nLocation: {to}\r\nContent-Length: 0\r\n\
                         Connection: close\r\n\r\n"
                    )
                };
                let answer = match (host.as_str(), path.as_str()) {
                    ("127.0.0.1", "/AbCd") => sent_to(format!("http://localhost:{port}/AbCd")),
                    ("localhost", "/AbCd") => page(
                        "<!doctype html><title>Lamp Street</title><div id=at>wait</div>\
                         <script>var n = 0; function f() {\
                         if (document.visibilityState === 'visible') n++;\
                         if (n < 30) return requestAnimationFrame(f);\
                         document.getElementById('at').innerHTML = '<form method=post \
                         action=/go/AbCd id=form-captcha><button id=btn-main>I\\'m a Human\
                         </button></form>'; } requestAnimationFrame(f);</script>",
                    ),
                    ("localhost", "/go/AbCd") => page(
                        "<!doctype html><title>Lamp Street</title><form method=post \
                         action=/xreallcygo/AbCd id=form-go><button id=btn-main disabled>\
                         Get Link</button></form><script>var left = 3;\
                         var t = setInterval(function () { if (document.hidden) return;\
                         if (--left <= 0) { clearInterval(t);\
                         document.getElementById('btn-main').disabled = false; } }, 100);\
                         </script>",
                    ),
                    ("localhost", "/xreallcygo/AbCd") => {
                        sent_to(format!("http://127.0.0.2:{port}/file/Lamp.zip"))
                    }
                    (_, "/Nothing") => page(
                        "<!doctype html><title>Access denied</title><p>You can't \
                         <b>see</b>\n this page.</p>",
                    ),
                    _ => "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n".to_owned(),
                };
                let _ = stream.write_all(answer.as_bytes());
            }
        });
        let pass = |url: String, timeout_secs: u64| Browse {
            url,
            mode: "pass".into(),
            cookies: BTreeMap::new(),
            cookie_urls: Vec::new(),
            timeout_secs,
            quiet: true,
            save_to: String::new(),
            script: crate::vn::filehosts::OUO_SCRIPT.into(),
            to_hosts: vec!["127.0.0.2".into()],
            site_hosts: vec!["localhost".into()],
        };
        // (Its own requests to this computer: not through a proxy.)
        for proxy in ["http_proxy", "https_proxy", "HTTP_PROXY", "HTTPS_PROXY"] {
            unsafe { std::env::remove_var(proxy) };
        }
        let rt = tokio::runtime::Runtime::new().unwrap();
        // (As the system runs it; and in GNOME's Flatpak runtime, as on a
        // Steam Deck, when one's installed here.)
        let flatpak = flatpak_engine();
        let engines = [
            Some(Engine::System),
            Some(flatpak).filter(|e| matches!(e, Engine::Flatpak(_))),
        ];
        for engine in engines.iter().flatten() {
            let got = rt
                .block_on(browse_with(
                    &program,
                    engine,
                    &pass(format!("http://127.0.0.1:{port}/AbCd"), 60),
                ))
                .unwrap();
            assert_eq!(
                (got.error.as_str(), got.download.as_str()),
                (
                    "",
                    format!("http://127.0.0.2:{port}/file/Lamp.zip").as_str()
                ),
                "{engine:?}: {got:?}"
            );
            let got = rt
                .block_on(browse_with(
                    &program,
                    engine,
                    &pass(format!("http://127.0.0.1:{port}/Nothing"), 6),
                ))
                .unwrap();
            assert_eq!(
                (got.error.as_str(), got.title.as_str(), got.text.as_str()),
                (
                    "its page had no download form",
                    "Access denied",
                    "You can't see this page."
                ),
                "{engine:?}: {got:?}"
            );
        }
    }

    /// The real sign-in window (`cargo build -p ichioshi-web` first), in
    /// GNOME's Flatpak runtime: a page read there (its script run), and a
    /// file saved by it where it's asked to (the one folder it may write
    /// to). Needs Flatpak, GNOME's runtime installed, and a display:
    /// `cargo test -p ichioshi the_window_runs_in_gnomes_runtime -- --ignored`
    #[test]
    #[ignore]
    fn the_window_runs_in_gnomes_runtime() {
        use std::io::{BufRead, Write};
        let program =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/debug/ichioshi-web");
        assert!(
            program.is_file(),
            "build it first: cargo build -p ichioshi-web"
        );
        let engine = flatpak_engine();
        assert!(matches!(engine, Engine::Flatpak(_)), "{engine:?}");
        // A page and a file, served here.
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://127.0.0.1:{}", server.local_addr().unwrap().port());
        std::thread::spawn(move || {
            for mut stream in server.incoming().flatten() {
                let mut first = String::new();
                let mut reader = std::io::BufReader::new(stream.try_clone().unwrap());
                let _ = reader.read_line(&mut first);
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) <= 2 {
                        break;
                    }
                }
                let (kind, body) = if first.contains("/file") {
                    (
                        "application/octet-stream",
                        "Lamp Street, chapter one".to_owned(),
                    )
                } else {
                    (
                        "text/html",
                        "<!doctype html><title>Night Tide</title><p id=x>as sent</p>\
                         <script>document.getElementById('x').textContent='made by its script'\
                         </script>"
                            .to_owned(),
                    )
                };
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n\
                     {}Connection: close\r\n\r\n{body}",
                    body.len(),
                    if first.contains("/file") {
                        "Content-Disposition: attachment; filename=\"chapter.bin\"\r\n"
                    } else {
                        ""
                    }
                );
            }
        });
        let read = |url: String, mode: &str, save_to: String| Browse {
            url,
            mode: mode.into(),
            cookies: BTreeMap::new(),
            cookie_urls: Vec::new(),
            timeout_secs: 60,
            quiet: true,
            save_to,
            script: String::new(),
            to_hosts: Vec::new(),
            site_hosts: Vec::new(),
        };
        // (Its own requests to this computer: not through a proxy.)
        for proxy in ["http_proxy", "https_proxy", "HTTP_PROXY", "HTTPS_PROXY"] {
            unsafe { std::env::remove_var(proxy) };
        }
        let rt = tokio::runtime::Runtime::new().unwrap();
        let page = rt
            .block_on(browse_with(
                &program,
                &engine,
                &read(base.clone(), "page", String::new()),
            ))
            .unwrap();
        assert!(page.html.contains("made by its script"), "{page:?}");
        let dir = tempfile::tempdir().unwrap();
        let to = dir.path().join("saved").join("chapter.bin");
        let saved = rt
            .block_on(browse_with(
                &program,
                &engine,
                &read(
                    format!("{base}/file"),
                    "save",
                    to.to_string_lossy().into_owned(),
                ),
            ))
            .unwrap();
        assert!(saved.error.is_empty(), "{saved:?}");
        assert_eq!(
            std::fs::read_to_string(&to).unwrap(),
            "Lamp Street, chapter one"
        );
    }
}
