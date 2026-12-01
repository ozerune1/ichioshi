//! Signing in to a store on its own page (its captcha and all): on a
//! computer in Ichioshi's sign-in window (ichioshi-web, beside the app: the
//! system's web view), on the phone in its own (the phone app's). What
//! comes back is the store's session: its cookies, by address. Cloudflare's
//! own cookies are never kept: Ichioshi doesn't stand in for the browser
//! that passed its check.

use std::collections::BTreeMap;
use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

/// A store's sign-in page: where it starts, what's in the address once
/// you're signed in ("!login": once it has left the pages with "login" in
/// their address; "cookie:x": once a cookie named x… is set), and the addresses whose cookies are its session.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    pub title: String,
    pub start: String,
    pub done: String,
    pub cookie_urls: Vec<String>,
}

/// A store's session: its cookies, by address ("name=value; ..." each).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Session {
    pub cookies: BTreeMap<String, String>,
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
    /// ...]}} (the computer's), or {url: "a=b; c=d"} (the phone's).
    pub fn from_said(v: &serde_json::Value) -> Session {
        let mut cookies = BTreeMap::new();
        let all = v.get("cookies").unwrap_or(v);
        for (url, list) in all.as_object().into_iter().flatten() {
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
                .filter(|(n, _)| !cloudflares(n))
                .map(|(n, v)| format!("{n}={v}"))
                .collect::<Vec<_>>()
                .join("; ");
            cookies.insert(url.clone(), header);
        }
        Session { cookies }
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

/// Whether a cookie is Cloudflare's own (its check's pass): never kept.
pub fn cloudflares(name: &str) -> bool {
    name == "cf_clearance" || name.starts_with("__cf") || name.starts_with("_cf")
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
    let program = window_program()
        .context("Ichioshi's sign-in window (ichioshi-web) isn't beside the app")?;
    let out = tokio::process::Command::new(program)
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
    let v: serde_json::Value =
        serde_json::from_slice(&out.stdout).context("the sign-in window said nothing readable")?;
    Ok(Session::from_said(&v))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_from_either_window_without_cloudflares() {
        let computer = serde_json::json!({"url": "https://store.example/mypage", "cookies": {
            "https://store.example/": [["PHPSESSID", "abc"], ["cf_clearance", "pass"], ["remember", "1"]],
            "https://play.store.example/": []}});
        let s = Session::from_said(&computer);
        assert_eq!(
            s.header_for("https://store.example/library?page=2")
                .as_deref(),
            Some("PHPSESSID=abc; remember=1")
        );
        assert_eq!(
            s.header_for("https://play.store.example/api").as_deref(),
            None
        );
        let phone =
            serde_json::json!({"https://store.example/": "PHPSESSID=abc; __cf_bm=x; remember=1"});
        assert_eq!(
            Session::from_said(&phone).cookies,
            s.cookies
                .clone()
                .into_iter()
                .filter(|(_, c)| !c.is_empty())
                .collect()
        );
        assert!(Session::default().is_empty());
    }
}
