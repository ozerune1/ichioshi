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

/// Signs in on a computer: the sign-in window, until you're signed in (or
/// close it: "closed").
pub async fn on_a_computer(page: &Page) -> Result<Session> {
    Ok(Session::from_said(&window(page).await?))
}

/// Whether a page can be shown to you to follow (see `follow`): on a
/// computer, the sign-in window beside the app.
pub fn can_follow() -> bool {
    BROWSER.lock().unwrap().is_none() && window_program().is_some()
}

/// A site's page that sends you on once you've passed its check and pressed
/// its button (a download site's own page for a file, which gives the file
/// host's address only to you), shown to you on a computer in the sign-in
/// window: the address it sent you to, off the site (or "closed"). Not on
/// the phone: its web view for reading isn't one you see.
pub async fn follow(title: &str, start: &str) -> Result<String> {
    if BROWSER.lock().unwrap().is_some() {
        bail!("the phone can't show you that page");
    }
    let u = url::Url::parse(start).context("it isn't a page's address")?;
    let origin = format!("{}://{}/", u.scheme(), u.host_str().unwrap_or_default());
    let page = Page {
        title: title.to_owned(),
        start: start.to_owned(),
        done: format!("!{origin}"),
        cookie_urls: Vec::new(),
        preload: BTreeMap::new(),
    };
    let v = window(&page).await?;
    (v["url"].as_str())
        .filter(|to| !to.starts_with(&origin))
        .map(str::to_owned)
        .context("the page didn't send you anywhere")
}

/// The sign-in window, until it's done (or closed: "closed"): what it said.
async fn window(page: &Page) -> Result<serde_json::Value> {
    let program = window_program()
        .context("Ichioshi's sign-in window (ichioshi-web) isn't beside the app")?;
    let out = tokio::process::Command::new(program)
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
                && (why.contains("webkit") || why.is_empty() || !out.status.success())
            {
                why.push_str(
                    " (it needs WebKitGTK 4.1: webkit2gtk-4.1 from your system's packages)",
                );
            }
            bail!("the sign-in window couldn't open: {why}");
        }
    }
    serde_json::from_slice(&out.stdout).context("the sign-in window said nothing readable")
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
    /// it's sent on to, off the store's host, or the download's own).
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
        .context("Ichioshi's sign-in window (ichioshi-web) isn't beside the app")?;
    let out = tokio::process::Command::new(program)
        .env(
            "ICHIOSHI_WEB_COOKIES",
            serde_json::to_string(&b.cookies).unwrap_or_default(),
        )
        .env("ICHIOSHI_WEB_READ", &b.mode)
        .env("ICHIOSHI_WEB_QUIET", if b.quiet { "1" } else { "" })
        .env("ICHIOSHI_WEB_SAVE_TO", &b.save_to)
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
    serde_json::from_slice(&out.stdout).context("the browser said nothing readable")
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
                        error: "it showed a page, not a file (404)".into(),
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
        assert!(failed.contains("not a file"), "{failed}");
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
}
