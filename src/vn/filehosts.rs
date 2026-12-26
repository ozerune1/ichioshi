//! File hosts a download site's posts link to (Kimochi Gaming's,
//! Ryuugames'): a link turned into the files it gives, and each file
//! downloaded. Pixeldrain, Buzzheavier, Google Drive, Mediafire and Mega
//! (its files decrypted as they come, as Mega's own apps do) by Ichioshi
//! itself; the rest (Gofile, 1fichier, Rapidgator…), and any of those
//! whose own way fails (Mega's transfer limit), through your debrid service
//! when you have one. A link through ouo.io is passed in the browser, out
//! of sight, to the host it leads to; one through another shortener wants
//! you on its page, and a torrent isn't fetched from here: both said.

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::Duration;

use aes::Aes128;
use aes::cipher::{BlockDecrypt, BlockEncrypt, KeyInit, generic_array::GenericArray};
use anyhow::{Context, Result, anyhow, bail};
use base64::Engine;
use serde_json::{Value, json};

use crate::vn::gog::Progress;

/// A stand-in for the hosts, for tests (each host a path under it).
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

/// A file host (in the order they're tried: those Ichioshi downloads from
/// by itself first, then those a debrid service fetches from).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Host {
    Pixeldrain,
    Buzzheavier,
    GoogleDrive,
    Mediafire,
    Mega,
    Gofile,
    OneFichier,
    Rapidgator,
    Krakenfiles,
    Akirabox,
    Datanodes,
    Katfile,
    Uploadhaven,
    Workupload,
    /// A link shortener's page (ouo.io…), which wants you.
    Shortener,
    /// A torrent (a magnet, or a .torrent file).
    Torrent,
}

/// The hosts by their addresses (a subdomain's the same host).
const HOSTS: &[(&str, Host)] = &[
    ("pixeldrain.com", Host::Pixeldrain),
    ("pixeldrain.net", Host::Pixeldrain),
    ("pixeldra.in", Host::Pixeldrain),
    ("buzzheavier.com", Host::Buzzheavier),
    ("bzzhr.co", Host::Buzzheavier),
    ("drive.google.com", Host::GoogleDrive),
    ("drive.usercontent.google.com", Host::GoogleDrive),
    ("mediafire.com", Host::Mediafire),
    ("mega.nz", Host::Mega),
    ("mega.co.nz", Host::Mega),
    ("gofile.io", Host::Gofile),
    ("1fichier.com", Host::OneFichier),
    ("rapidgator.net", Host::Rapidgator),
    ("rg.to", Host::Rapidgator),
    ("krakenfiles.com", Host::Krakenfiles),
    ("akirabox.com", Host::Akirabox),
    ("akirabox.to", Host::Akirabox),
    ("datanodes.to", Host::Datanodes),
    ("katfile.com", Host::Katfile),
    ("uploadhaven.com", Host::Uploadhaven),
    ("workupload.com", Host::Workupload),
    ("ouo.io", Host::Shortener),
    ("ouo.press", Host::Shortener),
    ("shrinkme.io", Host::Shortener),
    ("shrinke.me", Host::Shortener),
    ("exe.io", Host::Shortener),
    ("exey.io", Host::Shortener),
    ("adf.ly", Host::Shortener),
    ("linkvertise.com", Host::Shortener),
    ("link-to.net", Host::Shortener),
    ("shorte.st", Host::Shortener),
    ("bc.vc", Host::Shortener),
    ("cuty.io", Host::Shortener),
    ("gplinks.co", Host::Shortener),
];

impl Host {
    pub fn name(self) -> &'static str {
        match self {
            Host::Pixeldrain => "Pixeldrain",
            Host::Buzzheavier => "Buzzheavier",
            Host::GoogleDrive => "Google Drive",
            Host::Mediafire => "Mediafire",
            Host::Mega => "Mega",
            Host::Gofile => "Gofile",
            Host::OneFichier => "1fichier",
            Host::Rapidgator => "Rapidgator",
            Host::Krakenfiles => "KrakenFiles",
            Host::Akirabox => "AkiraBox",
            Host::Datanodes => "DataNodes",
            Host::Katfile => "Katfile",
            Host::Uploadhaven => "UploadHaven",
            Host::Workupload => "Workupload",
            Host::Shortener => "a link shortener",
            Host::Torrent => "a torrent",
        }
    }

    /// Whether a debrid service may fetch from it.
    fn debrid_fetches(self) -> bool {
        !matches!(self, Host::Shortener | Host::Torrent)
    }
}

/// The host a link's words name (a site's button to its own page for it:
/// "Google Drive", "Mega.nz", "MediaFire"; none: not one Ichioshi knows).
pub fn host_named(text: &str) -> Option<Host> {
    let w: Vec<String> = (text.split(|c: char| !c.is_alphanumeric()))
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect();
    let first = w.first()?.as_str();
    Some(match first {
        "google" if w.get(1).is_some_and(|d| d == "drive") => Host::GoogleDrive,
        "gdrive" | "drive" => Host::GoogleDrive,
        "mega" | "meganz" => Host::Mega,
        "pixeldrain" => Host::Pixeldrain,
        "buzzheavier" => Host::Buzzheavier,
        "mediafire" => Host::Mediafire,
        "gofile" => Host::Gofile,
        "1fichier" => Host::OneFichier,
        "rapidgator" => Host::Rapidgator,
        "krakenfiles" => Host::Krakenfiles,
        "akirabox" => Host::Akirabox,
        "datanodes" => Host::Datanodes,
        "katfile" => Host::Katfile,
        "uploadhaven" => Host::Uploadhaven,
        "workupload" => Host::Workupload,
        "torrent" | "magnet" => Host::Torrent,
        _ => return None,
    })
}

/// The host a link is on (none: not a file host Ichioshi knows).
pub fn host_of(link: &str) -> Option<Host> {
    if link.starts_with("magnet:") {
        return Some(Host::Torrent);
    }
    let u = url::Url::parse(link).ok()?;
    if !matches!(u.scheme(), "http" | "https") {
        return None;
    }
    let host = u.host_str()?.to_ascii_lowercase();
    let host = host.trim_start_matches("www.");
    if u.path().to_ascii_lowercase().ends_with(".torrent") {
        return Some(Host::Torrent);
    }
    // (Google's documents' site: its downloads only, not its documents.)
    if host == "docs.google.com" {
        return (u.path() == "/uc").then_some(Host::GoogleDrive);
    }
    (HOSTS.iter())
        .find(|(h, _)| host == *h || host.ends_with(&format!(".{h}")))
        .map(|(_, k)| *k)
}

/// A file a link gives: where it's downloaded from, its name and size when
/// known, what's sent with it, and (Mega's) the key and counter its bytes
/// are decrypted with.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct File {
    pub url: String,
    pub name: Option<String>,
    pub size: Option<u64>,
    pub headers: Vec<(String, String)>,
    pub mega: Option<([u8; 16], [u8; 16])>,
}

impl File {
    fn at(url: impl Into<String>) -> File {
        File {
            url: url.into(),
            ..Default::default()
        }
    }
}

/// What passes ouo.io's pages (see web_sign_in::Browse's "pass"), run every
/// half second on each: its button (#btn-main, "I'm a Human", then "Get
/// Link"; or, by another name, the one in the form that leads on, to its
/// /go/ or /xreallcygo/ page) pressed once the page turns it on (its
/// countdown done, its own check ready), as you'd press it, the page's
/// script then doing what it does; pressed again if, a few seconds on,
/// nothing came of it (an ad's script took the press), three times at
/// most. "next": pressed, the pages it leads to passed the same way, until
/// one sends the browser on to the file's host; "waiting": its button
/// still off; "none": no button.
pub const OUO_SCRIPT: &str = r#"(function () {
  var b = document.getElementById('btn-main') || document.querySelector(
    '#form-captcha button, #form-go button, form[action*="/go/"] button, form[action*="/xreallcygo/"] button');
  if (!b) return 'none';
  if (b.disabled || b.classList.contains('disabled') || b.getAttribute('aria-disabled') === 'true') return 'waiting';
  var at = +(b.getAttribute('data-ichioshi-at') || 0);
  var n = +(b.getAttribute('data-ichioshi-n') || 0);
  if ((at && Date.now() - at < 5000) || n >= 3) return 'next';
  b.setAttribute('data-ichioshi-at', String(Date.now()));
  b.setAttribute('data-ichioshi-n', String(n + 1));
  b.click();
  return 'next';
})()"#;

/// The file hosts' addresses (a shortener's page may send the browser on
/// to one of these, not to its ads').
pub fn destinations() -> Vec<String> {
    (HOSTS.iter())
        .filter(|(_, h)| *h != Host::Shortener)
        .map(|(d, _)| (*d).to_owned())
        .collect()
}

/// Where a link through a shortener leads (a file host's address): ouo.io's
/// (or ouo.press's, the same) pages passed in the browser, out of sight (on
/// the phone, its web view; on a computer, the sign-in window, hidden):
/// Cloudflare's check done by the browser itself, its buttons pressed as
/// they turn on (OUO_SCRIPT), until it sends the browser on to a file host
/// (its ads' pages and windows kept away). Nothing's shown: a check that
/// wants you fails, said. Another shortener: said as wanting you.
async fn through_shortener(link: &str) -> Result<String> {
    let mut u = url::Url::parse(link).context("its link isn't a valid address")?;
    let via = u.host_str().unwrap_or_default().to_owned();
    let ouo = OUO_NAMES.contains(&via.trim_start_matches("www."));
    if !ouo {
        bail!("its link uses a link shortener ({via}) that needs you to visit its page");
    }
    // (ouo.press is ouo.io: its pages, and the cookie its check leaves, there.)
    let _ = u.set_host(Some("ouo.io"));
    let _ = u.set_scheme("https");
    let for_it = || format!("its link uses a link shortener ({via})");
    if !crate::web_sign_in::may_browse() {
        bail!(
            "{}, whose page can't be opened (there's no browser)",
            for_it()
        );
    }
    let got = crate::web_sign_in::browse(crate::web_sign_in::Browse {
        url: u.to_string(),
        mode: "pass".into(),
        cookies: Default::default(),
        cookie_urls: Vec::new(),
        timeout_secs: 75,
        quiet: true,
        save_to: String::new(),
        script: OUO_SCRIPT.into(),
        to_hosts: destinations(),
        site_hosts: OUO_NAMES.iter().map(|&h| h.to_owned()).collect(),
    })
    .await
    .with_context(for_it)?;
    match got.error.as_str() {
        "" => {}
        "check" => bail!("{}, which blocked Ichioshi with a browser check", for_it()),
        "its page had no download form" => {
            bail!(
                "{}, whose page had no button to press ({})",
                for_it(),
                page_said(&got)
            )
        }
        "it took too long" => bail!("{}, whose pages took too long", for_it()),
        e => bail!("{}, whose page: {e}", for_it()),
    }
    // (Sent on to the host; or its last page a link to it.)
    let to = Some(got.download)
        .filter(|d| !d.is_empty())
        .or_else(|| host_link_in(&got.html))
        .with_context(|| format!("{}, whose pages didn't lead to a file host", for_it()))?;
    match host_of(&to) {
        Some(Host::Shortener) | None => {
            bail!("{}, whose pages led to {to}, not to a file host", for_it())
        }
        Some(_) => Ok(to),
    }
}

/// ouo.io's names (its pages may send the browser from one to the other).
const OUO_NAMES: [&str; 2] = ["ouo.io", "ouo.press"];

/// What page a browser gave up on, said: its address (host and path), its
/// title and the start of its text, or that it was blank.
fn page_said(b: &crate::web_sign_in::Browsed) -> String {
    let at = b.url.split(['?', '#']).next().unwrap_or_default();
    let at = at.split_once("://").map_or(at, |(_, rest)| rest);
    let at = at.trim_end_matches('/');
    let title = b.title.trim();
    let mut text: String = b.text.trim().chars().take(100).collect();
    if text.chars().count() < b.text.trim().chars().count() {
        text.push('…');
    }
    let blank = at.is_empty() || at.starts_with("about:") || b.url.starts_with("about:");
    match (title.is_empty(), text.is_empty() || text == title) {
        _ if blank && title.is_empty() && text.is_empty() => "a blank page".to_owned(),
        (true, true) => format!("at {at}, an empty page"),
        (false, true) => format!("at {at}: “{title}”"),
        (true, false) => format!("at {at}: “{text}”"),
        (false, false) => format!("at {at}: “{title}”, “{text}”"),
    }
}

/// The first link in a page to a file host (not to a shortener).
fn host_link_in(html: &str) -> Option<String> {
    let doc = dom_query::Document::from(html);
    (doc.select("a[href]").iter())
        .filter_map(|a| a.attr("href").map(|h| h.trim().to_owned()))
        .find(|h| h.starts_with("http") && host_of(h).is_some_and(|x| x != Host::Shortener))
}

/// The files a link gives (a folder's, or a list's, each), by its host's
/// own way; that failing, or a host Ichioshi doesn't download from by
/// itself, through `debrid`.
/// A host's answer that the file isn't there to be had (taken down, or
/// not shared openly any more): its link is dead, and a debrid service
/// can't have it either.
#[derive(Debug)]
pub struct Gone(String);

impl std::fmt::Display for Gone {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Gone {}

/// A host's "it's gone" (see Gone).
fn gone(said: &str) -> anyhow::Error {
    anyhow::Error::new(Gone(said.to_owned()))
}

/// Whether an error is (or wraps) a host's "it's gone" (see Gone).
pub fn is_gone(e: &anyhow::Error) -> bool {
    e.downcast_ref::<Gone>().is_some()
}

pub async fn files(
    http: &reqwest::Client,
    link: &str,
    debrid: Option<&crate::debrid::Client>,
) -> Result<Vec<File>> {
    let host = host_of(link).context("it's on a file host Ichioshi doesn't support")?;
    let own = match host {
        Host::Pixeldrain => Some(pixeldrain(http, link).await),
        Host::Buzzheavier => Some(buzzheavier(http, link).await),
        Host::GoogleDrive => Some(google_drive(http, link).await),
        Host::Mediafire => Some(mediafire(http, link).await),
        Host::Mega => Some(mega(http, link).await),
        Host::Shortener => {
            let to = through_shortener(link).await?;
            let led_to = host_of(&to).map_or("a file host", Host::name);
            return Box::pin(files(http, &to, debrid))
                .await
                .map_err(|e| e.context(format!("its link led to {led_to}")));
        }
        Host::Torrent => bail!("it's a torrent, which can't be downloaded from the site's page"),
        _ => None,
    };
    let own = match own {
        Some(Ok(files)) => return Ok(files),
        // (Gone from it, or not shared openly: a debrid service can't
        // have it either.)
        Some(Err(e)) if is_gone(&e) => return Err(e),
        Some(Err(e)) => Some(e),
        None => None,
    };
    let Some(d) = debrid.filter(|_| host.debrid_fetches()) else {
        return Err(own.unwrap_or_else(|| {
            anyhow!(
                "downloading from {} needs a debrid service (Settings › Downloading)",
                host.name()
            )
        }));
    };
    if let Some(e) = &own {
        tracing::info!("{}: {e:#}; asking {}", host.name(), d.provider.name());
    }
    match d.unlock(link).await {
        Ok(got) => Ok(got
            .into_iter()
            .map(|u| File {
                url: u.url,
                name: u.name,
                size: u.size,
                ..Default::default()
            })
            .collect()),
        Err(de) => Err(match own {
            // (The service's own answer names it already: not again.)
            Some(e) => {
                let name = d.provider.name();
                let said = format!("{de:#}");
                if said.starts_with(name) {
                    anyhow!("{e:#}; {said}")
                } else {
                    anyhow!("{e:#}; {name}: {said}")
                }
            }
            None => de,
        }),
    }
}

/// A host's answer, as JSON (an error's too: what it says).
async fn json_of(http: &reqwest::Client, url: &str, host: Host) -> Result<(u16, Value)> {
    let resp = http
        .get(local(url))
        .header(reqwest::header::USER_AGENT, crate::ddl::AGENT)
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .with_context(|| format!("couldn't reach {}", host.name()))?;
    let status = resp.status().as_u16();
    let text = resp.text().await.unwrap_or_default();
    Ok((status, serde_json::from_str(&text).unwrap_or(Value::Null)))
}

/// A link's path's parts ("/u/abc" → ["u", "abc"]).
fn segments(u: &url::Url) -> Vec<String> {
    (u.path_segments().into_iter().flatten())
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

// ── Pixeldrain ──────────────────────────────────────────────────────────

/// Pixeldrain's file ("/u/<id>") or list ("/l/<id>"): by its API.
async fn pixeldrain(http: &reqwest::Client, link: &str) -> Result<Vec<File>> {
    const API: &str = "https://pixeldrain.com/api";
    let u = url::Url::parse(link)?;
    let parts = segments(&u);
    let said = |v: &Value| {
        v["message"]
            .as_str()
            .unwrap_or("the file wasn't found")
            .to_owned()
    };
    let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
    match parts.as_slice() {
        ["u", id, ..] | ["api", "file", id, ..] => {
            let (status, info) =
                json_of(http, &format!("{API}/file/{id}/info"), Host::Pixeldrain).await?;
            if status >= 400 || info["success"] == false {
                bail!("Pixeldrain: {}", said(&info));
            }
            Ok(vec![File {
                url: format!("{API}/file/{id}?download"),
                name: info["name"].as_str().map(str::to_owned),
                size: info["size"].as_u64(),
                ..Default::default()
            }])
        }
        ["l", id, ..] | ["api", "list", id, ..] => {
            let (status, list) =
                json_of(http, &format!("{API}/list/{id}"), Host::Pixeldrain).await?;
            if status >= 400 || list["success"] == false {
                bail!("Pixeldrain: {}", said(&list));
            }
            let files: Vec<File> = (list["files"].as_array().into_iter().flatten())
                .filter_map(|f| {
                    Some(File {
                        url: format!("{API}/file/{}?download", f["id"].as_str()?),
                        name: f["name"].as_str().map(str::to_owned),
                        size: f["size"].as_u64(),
                        ..Default::default()
                    })
                })
                .collect();
            if files.is_empty() {
                bail!("Pixeldrain's list has no files");
            }
            Ok(files)
        }
        _ => bail!("this isn't a link to a Pixeldrain file or list"),
    }
}

// ── Buzzheavier ─────────────────────────────────────────────────────────

/// Buzzheavier's file: its download button's answer says where the file is
/// (htmx's "hx-redirect").
async fn buzzheavier(http: &reqwest::Client, link: &str) -> Result<Vec<File>> {
    let u = url::Url::parse(link)?;
    let id = segments(&u)
        .into_iter()
        .next()
        .context("this isn't a link to a Buzzheavier file")?;
    let asked = u.join(&format!("/{id}/download"))?;
    let resp = http
        .get(local(asked.as_str()))
        .header(reqwest::header::USER_AGENT, crate::ddl::AGENT)
        .header(reqwest::header::REFERER, link)
        .header("HX-Request", "true")
        .header("HX-Current-URL", link)
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .context("couldn't reach Buzzheavier")?;
    let status = resp.status();
    // (Its bot check, Cloudflare's: not got past.)
    if resp.headers().contains_key("cf-mitigated") {
        bail!("Buzzheavier asks for a browser check");
    }
    let to = (resp.headers().get("hx-redirect"))
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let url = match to {
        Some(to) => u.join(&to)?.to_string(),
        // (Sent on to the file itself.)
        None if status.is_success() && !is_page(&resp) && resp.url().path() != asked.path() => {
            resp.url().to_string()
        }
        None if status.as_u16() == 404 => return Err(gone("the file is no longer on Buzzheavier")),
        None => bail!("Buzzheavier didn't provide the file ({status})"),
    };
    Ok(vec![File {
        url,
        headers: vec![("Referer".into(), link.to_owned())],
        ..Default::default()
    }])
}

// ── Google Drive ────────────────────────────────────────────────────────

/// A Google Drive file's ID ("/file/d/<id>/view", "?id=<id>").
fn drive_id(u: &url::Url) -> Option<String> {
    let parts = segments(u);
    if let Some(i) = parts.iter().position(|p| p == "d")
        && parts.get(i.wrapping_sub(1)).is_some_and(|p| p == "file")
    {
        return parts.get(i + 1).cloned();
    }
    u.query_pairs()
        .find(|(k, _)| k == "id")
        .map(|(_, v)| v.into_owned())
}

/// Where a Google Drive file's link downloads it from: its ID's address,
/// with its resource key when the link has one (a file shared by link
/// before Google's 2021 change, whose links since carry its key: without
/// it, Google wants a sign-in, as for a file not shared).
fn drive_download(u: &url::Url, id: &str) -> String {
    let mut to = url::Url::parse("https://drive.usercontent.google.com/download").unwrap();
    to.query_pairs_mut()
        .append_pair("id", id)
        .append_pair("export", "download")
        .append_pair("confirm", "t");
    if let Some((_, key)) = u.query_pairs().find(|(k, _)| k == "resourcekey") {
        to.query_pairs_mut().append_pair("resourcekey", &key);
    }
    to.to_string()
}

/// A Google Drive file shared openly: downloaded from its own address,
/// past the page saying it's too big to be scanned for viruses (its form's
/// address, with its fields).
async fn google_drive(http: &reqwest::Client, link: &str) -> Result<Vec<File>> {
    let u = url::Url::parse(link)?;
    if u.path().contains("/folders/") {
        bail!("this is a Google Drive folder, which Ichioshi can't download from");
    }
    let id = drive_id(&u).context("this isn't a link to a Google Drive file")?;
    let first = drive_download(&u, &id);
    let resp = http
        .get(local(&first))
        .header(reqwest::header::USER_AGENT, crate::ddl::AGENT)
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .context("couldn't reach Google Drive")?;
    if resp.status().as_u16() == 404 {
        return Err(gone(
            "the file is no longer on Google Drive, or isn't shared publicly",
        ));
    }
    if !is_page(&resp) {
        return Ok(vec![File::at(first)]);
    }
    let page = resp.text().await.unwrap_or_default();
    drive_form(&page).ok_or_else(|| {
        if page.contains("Too many users") || page.contains("quota") {
            anyhow!(
                "Google Drive says this file has been downloaded too often lately; try again \
                 later"
            )
        } else if page.contains("accounts.google.com") {
            gone(
                "Google Drive needs a sign-in for this file: it isn't shared publicly, or it was \
                 removed",
            )
        } else {
            anyhow!("Google Drive showed a page instead of the file")
        }
    })
}

/// Google Drive's "can't scan it for viruses" page: where its form sends
/// you (its fields in the address), and the file's name, as the page says
/// it ("Lamp.part1.rar (2.1G) is too large for Google to scan…").
fn drive_form(page: &str) -> Option<Vec<File>> {
    let doc = dom_query::Document::from(page);
    let form = doc.select("form#download-form, form[action*=\"download\"]");
    let action = form.attr("action")?;
    let name = (doc.select(".uc-name-size a").first().text().trim())
        .to_owned()
        .chars()
        .filter(|c| !c.is_control())
        .collect::<String>();
    let mut to = url::Url::parse(action.trim()).ok()?;
    {
        let mut q = to.query_pairs_mut();
        for input in form.select("input[name]").iter() {
            let (Some(name), value) = (input.attr("name"), input.attr("value")) else {
                continue;
            };
            q.append_pair(name.trim(), value.as_deref().unwrap_or("").trim());
        }
    }
    Some(vec![File {
        name: (!name.is_empty()).then_some(name),
        ..File::at(to.to_string())
    }])
}

// ── Mediafire ───────────────────────────────────────────────────────────

/// A Mediafire file (its page's download button), or a folder's files.
async fn mediafire(http: &reqwest::Client, link: &str) -> Result<Vec<File>> {
    let u = url::Url::parse(link)?;
    let parts = segments(&u);
    if parts.first().is_some_and(|p| p == "folder") {
        let key = parts
            .get(1)
            .context("this isn't a link to a Mediafire folder")?;
        return mediafire_folder(http, key).await;
    }
    Ok(vec![mediafire_file(http, link, None, None).await?])
}

/// A Mediafire file's page: its download button's address (in its href,
/// or, scrambled, in base64).
async fn mediafire_file(
    http: &reqwest::Client,
    page: &str,
    name: Option<String>,
    size: Option<u64>,
) -> Result<File> {
    let resp = http
        .get(local(page))
        .header(reqwest::header::USER_AGENT, crate::ddl::AGENT)
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .context("couldn't reach Mediafire")?;
    // (Its bot check, as it can answer from a data centre: 403, "Just a
    // moment...".)
    if resp.headers().contains_key("cf-mitigated") {
        bail!("Mediafire asks for a browser check");
    }
    let html = resp.text().await.unwrap_or_default();
    let url = mediafire_button(&html).ok_or_else(|| {
        if html.contains("File Removed") || html.contains("Invalid or Deleted File") {
            gone("the file is no longer on Mediafire")
        } else {
            anyhow!("Mediafire's page had no download button")
        }
    })?;
    Ok(File {
        url,
        name,
        size,
        ..Default::default()
    })
}

/// Where a Mediafire page's download button goes.
fn mediafire_button(html: &str) -> Option<String> {
    let doc = dom_query::Document::from(html);
    let button = doc.select("a#downloadButton, a[aria-label=\"Download file\"]");
    let href = button
        .attr("href")
        .map(|h| h.trim().to_owned())
        .filter(|h| h.starts_with("http"));
    href.or_else(|| {
        let scrambled = button.attr("data-scrambled-url")?;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(scrambled.trim())
            .ok()?;
        String::from_utf8(bytes)
            .ok()
            .filter(|h| h.starts_with("http"))
    })
}

/// A Mediafire folder's files (its own, not its folders'), by its API.
async fn mediafire_folder(http: &reqwest::Client, key: &str) -> Result<Vec<File>> {
    let api = format!(
        "https://www.mediafire.com/api/1.5/folder/get_content.php?folder_key={key}\
         &content_type=files&response_format=json&chunk=1"
    );
    let (_, v) = json_of(http, &api, Host::Mediafire).await?;
    let listed = &v["response"]["folder_content"]["files"];
    let Some(listed) = listed.as_array().filter(|l| !l.is_empty()) else {
        bail!(
            "Mediafire's folder lists no files ({})",
            v["response"]["message"].as_str().unwrap_or("empty")
        );
    };
    let mut out = Vec::new();
    for f in listed {
        let page = (f["links"]["normal_download"].as_str().map(str::to_owned))
            .or_else(|| {
                f["quickkey"]
                    .as_str()
                    .map(|k| format!("https://www.mediafire.com/file/{k}/file"))
            })
            .context("Mediafire's folder listed a file with no page")?;
        let size = (f["size"].as_str().and_then(|s| s.parse().ok())).or(f["size"].as_u64());
        let name = f["filename"].as_str().map(str::to_owned);
        out.push(mediafire_file(http, &page, name, size).await?);
    }
    Ok(out)
}

// ── Mega ────────────────────────────────────────────────────────────────

/// Mega's API.
const MEGA_API: &str = "https://g.api.mega.co.nz/cs";

/// A Mega link: a file (its handle and key), or a folder (its handle, its
/// key, and the one file or subfolder in it the link is to).
#[derive(Clone, Debug, PartialEq)]
enum MegaLink {
    File {
        id: String,
        key: String,
    },
    Folder {
        id: String,
        key: String,
        only: Option<String>,
    },
}

/// A Mega link read: new ("/file/<id>#<key>", "/folder/<id>#<key>/file/<h>")
/// or old ("#!<id>!<key>", "#F!<id>!<key>!<h>").
fn mega_link(link: &str) -> Option<MegaLink> {
    let u = url::Url::parse(link).ok()?;
    let frag = u.fragment().unwrap_or("");
    let parts = segments(&u);
    let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
    match parts.as_slice() {
        ["file", id] if !frag.is_empty() => Some(MegaLink::File {
            id: (*id).to_owned(),
            key: frag.to_owned(),
        }),
        ["folder", id] if !frag.is_empty() => {
            let mut bits = frag.split('/');
            let key = bits.next()?.to_owned();
            let only = match (bits.next(), bits.next()) {
                (Some("file" | "folder"), Some(h)) if !h.is_empty() => Some(h.to_owned()),
                _ => None,
            };
            Some(MegaLink::Folder {
                id: (*id).to_owned(),
                key,
                only,
            })
        }
        [] => {
            let bits: Vec<&str> = frag.split('!').collect();
            match bits.as_slice() {
                ["", id, key] => Some(MegaLink::File {
                    id: (*id).to_owned(),
                    key: (*key).to_owned(),
                }),
                ["F", id, key, rest @ ..] => Some(MegaLink::Folder {
                    id: (*id).to_owned(),
                    key: (*key).to_owned(),
                    only: rest
                        .first()
                        .filter(|h| !h.is_empty())
                        .map(|h| (*h).to_owned()),
                }),
                _ => None,
            }
        }
        _ => None,
    }
}

/// Mega's base64 (URL-safe, padding or not).
fn mega_b64(s: &str) -> Option<Vec<u8>> {
    base64::engine::general_purpose::URL_SAFE_NO_PAD_INDIFFERENT
        .decode(s.trim().trim_end_matches('='))
        .ok()
}

/// A file's key (32 bytes) as Mega makes it: its AES key (the two halves
/// together) and its counter's start (the second half's first 8 bytes).
fn mega_file_key(key: &[u8]) -> Option<([u8; 16], [u8; 16])> {
    if key.len() != 32 {
        return None;
    }
    let mut k = [0u8; 16];
    for i in 0..16 {
        k[i] = key[i] ^ key[i + 16];
    }
    let mut iv = [0u8; 16];
    iv[..8].copy_from_slice(&key[16..24]);
    Some((k, iv))
}

/// A file's (or folder's) attributes, decrypted (AES-CBC, its key, a zero
/// IV): its name.
fn mega_name(at: &str, key: &[u8; 16]) -> Option<String> {
    let mut data = mega_b64(at)?;
    if data.is_empty() || data.len() % 16 != 0 {
        return None;
    }
    let cipher = Aes128::new(GenericArray::from_slice(key));
    let mut prev = [0u8; 16];
    for block in data.chunks_mut(16) {
        let was: [u8; 16] = block.try_into().ok()?;
        cipher.decrypt_block(GenericArray::from_mut_slice(block));
        for (b, p) in block.iter_mut().zip(prev) {
            *b ^= p;
        }
        prev = was;
    }
    let text = String::from_utf8_lossy(&data);
    let json = text.trim_end_matches('\0').strip_prefix("MEGA")?;
    let v: Value = serde_json::from_str(json).ok()?;
    v["n"].as_str().map(str::to_owned)
}

/// A folder's file's key, decrypted with the folder's (AES-ECB).
fn mega_unwrap(enc: &[u8], key: &[u8; 16]) -> Vec<u8> {
    let cipher = Aes128::new(GenericArray::from_slice(key));
    let mut out = enc.to_vec();
    for block in out.as_chunks_mut::<16>().0 {
        cipher.decrypt_block(GenericArray::from_mut_slice(block));
    }
    out
}

/// What Mega's error numbers mean.
fn mega_error(code: i64) -> String {
    match code {
        -2 => "Mega rejected the link (check that it's complete)".into(),
        -9 => "the file is no longer on Mega".into(),
        -11 => "Mega refused the request".into(),
        -16 => "Mega has removed the file".into(),
        -17 => "Mega's transfer limit was reached; try another host, or try again later".into(),
        -18 => "Mega can't provide the file right now; try again later".into(),
        other => format!("Mega returned an error: {other}"),
    }
}

/// One command to Mega's API (in a folder's, `folder`), its answer; tried
/// again while Mega says it's busy.
async fn mega_api(http: &reqwest::Client, cmd: Value, folder: Option<&str>) -> Result<Value> {
    let seq = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() % 1_000_000_000)
        .unwrap_or(1);
    let mut url = format!("{MEGA_API}?id={seq}");
    if let Some(f) = folder {
        url.push_str(&format!("&n={f}"));
    }
    for wait in [1u64, 2, 4, 8, 0] {
        let resp = http
            .post(local(&url))
            .json(&json!([cmd]))
            .timeout(Duration::from_secs(30))
            .send()
            .await
            .context("couldn't reach Mega")?;
        let text = resp.text().await.unwrap_or_default();
        let v: Value = serde_json::from_str(&text).context("Mega sent an unexpected response")?;
        let first = match &v {
            Value::Array(a) => a.first().cloned().unwrap_or(Value::Null),
            other => other.clone(),
        };
        match first.as_i64() {
            // (Busy: again, a little later.)
            Some(-3) if wait > 0 => tokio::time::sleep(Duration::from_secs(wait)).await,
            Some(code) if code < 0 => bail!("{}", mega_error(code)),
            _ => return Ok(first),
        }
    }
    bail!("Mega is busy; try again later")
}

/// A Mega file's, or a folder's files' (all, or the one the link is to, or
/// those in its subfolder), download addresses and keys.
async fn mega(http: &reqwest::Client, link: &str) -> Result<Vec<File>> {
    let what = mega_link(link)
        .context("this isn't a Mega link Ichioshi can read (its key may be missing)")?;
    match what {
        MegaLink::File { id, key } => {
            let key = mega_b64(&key).context("the link's Mega key is incomplete")?;
            let (k, iv) = mega_file_key(&key).context("the link's Mega key is incomplete")?;
            let got = mega_api(http, json!({"a": "g", "g": 1, "ssl": 2, "p": id}), None).await?;
            let url = got["g"].as_str().filter(|g| !g.is_empty());
            Ok(vec![File {
                url: url.context("Mega gave no address for the file")?.to_owned(),
                name: got["at"].as_str().and_then(|a| mega_name(a, &k)),
                size: got["s"].as_u64(),
                mega: Some((k, iv)),
                ..Default::default()
            }])
        }
        MegaLink::Folder { id, key, only } => {
            let key: [u8; 16] = (mega_b64(&key).and_then(|k| k.try_into().ok()))
                .context("the link's Mega key is incomplete")?;
            let listed =
                mega_api(http, json!({"a": "f", "c": 1, "ca": 1, "r": 1}), Some(&id)).await?;
            let mut files = mega_folder(&listed, &key, only.as_deref());
            if files.is_empty() {
                bail!("Mega's folder has no files Ichioshi could read");
            }
            let mut out = Vec::new();
            for (handle, name, size, k, iv) in files.drain(..) {
                let got = mega_api(
                    http,
                    json!({"a": "g", "g": 1, "ssl": 2, "n": handle}),
                    Some(&id),
                )
                .await?;
                let url = got["g"].as_str().filter(|g| !g.is_empty());
                out.push(File {
                    url: url.context("Mega gave no address for a file")?.to_owned(),
                    name: Some(name),
                    size: got["s"].as_u64().or(Some(size)),
                    mega: Some((k, iv)),
                    ..Default::default()
                });
            }
            Ok(out)
        }
    }
}

/// A Mega folder's listing read: its files (those under `only`, when
/// given: one file, or a subfolder's), each with its handle, name, size,
/// key and counter, in their folders' order and then by name.
type MegaFile = (String, String, u64, [u8; 16], [u8; 16]);
fn mega_folder(listed: &Value, key: &[u8; 16], only: Option<&str>) -> Vec<MegaFile> {
    struct Node {
        h: String,
        p: String,
        folder: bool,
        name: String,
        size: u64,
        key: Option<([u8; 16], [u8; 16])>,
    }
    let mut nodes: Vec<Node> = Vec::new();
    for n in listed["f"].as_array().into_iter().flatten() {
        let (Some(h), Some(t)) = (n["h"].as_str(), n["t"].as_u64()) else {
            continue;
        };
        if t > 1 {
            continue;
        }
        // ("owner:key", one or more: each the node's key under its owner's.)
        let enc = (n["k"].as_str().unwrap_or_default().split('/'))
            .filter_map(|part| part.split_once(':').map(|(_, k)| k))
            .find_map(mega_b64);
        let Some(enc) = enc else { continue };
        let plain = mega_unwrap(&enc, key);
        let (folder, node_key) = match (t, plain.len()) {
            (0, 32) => (false, mega_file_key(&plain)),
            (1, 16) => {
                let k: [u8; 16] = plain.as_slice().try_into().unwrap_or_default();
                (true, Some((k, [0u8; 16])))
            }
            _ => continue,
        };
        let Some(node_key) = node_key else { continue };
        let name = (n["a"].as_str())
            .and_then(|a| mega_name(a, &node_key.0))
            .unwrap_or_else(|| h.to_owned());
        nodes.push(Node {
            h: h.to_owned(),
            p: n["p"].as_str().unwrap_or_default().to_owned(),
            folder,
            name,
            size: n["s"].as_u64().unwrap_or(0),
            key: (!folder).then_some(node_key),
        });
    }
    // (A node's path: its folders' names, from the top.)
    let path = |n: &Node| -> (Vec<String>, bool) {
        let mut names = vec![n.name.clone()];
        let mut under = only.is_none() || only == Some(n.h.as_str());
        let mut at = n.p.clone();
        for _ in 0..64 {
            let Some(parent) = nodes.iter().find(|x| x.h == at) else {
                break;
            };
            under |= only == Some(parent.h.as_str());
            names.push(parent.name.clone());
            at = parent.p.clone();
        }
        names.reverse();
        (names, under)
    };
    let mut files: Vec<(Vec<String>, MegaFile)> = (nodes.iter())
        .filter(|n| !n.folder)
        .filter_map(|n| {
            let (names, under) = path(n);
            let (k, iv) = n.key?;
            under.then(|| (names, (n.h.clone(), n.name.clone(), n.size, k, iv)))
        })
        .collect();
    files.sort_by(|a, b| a.0.cmp(&b.0));
    files.into_iter().map(|(_, f)| f).collect()
}

/// AES-128 in counter mode (Mega's files: a 128-bit counter, big-endian,
/// from its start), applied as the bytes come.
struct Ctr {
    cipher: Aes128,
    counter: u128,
    pad: [u8; 16],
    used: usize,
}

impl Ctr {
    fn new(key: [u8; 16], iv: [u8; 16]) -> Ctr {
        Ctr {
            cipher: Aes128::new(GenericArray::from_slice(&key)),
            counter: u128::from_be_bytes(iv),
            pad: [0; 16],
            used: 16,
        }
    }

    /// One that starts `offset` bytes into the file (a download resumed).
    fn at(key: [u8; 16], iv: [u8; 16], offset: u64) -> Ctr {
        let mut c = Ctr::new(key, iv);
        c.counter = c.counter.wrapping_add(u128::from(offset / 16));
        c.apply(&mut [0u8; 16][..(offset % 16) as usize]);
        c
    }

    fn apply(&mut self, data: &mut [u8]) {
        for b in data {
            if self.used == 16 {
                self.pad = self.counter.to_be_bytes();
                self.cipher
                    .encrypt_block(GenericArray::from_mut_slice(&mut self.pad));
                self.counter = self.counter.wrapping_add(1);
                self.used = 0;
            }
            *b ^= self.pad[self.used];
            self.used += 1;
        }
    }
}

// ── Downloading ─────────────────────────────────────────────────────────

/// Whether an answer is a web page (not a file).
fn is_page(resp: &reqwest::Response) -> bool {
    (resp.headers().get(reqwest::header::CONTENT_TYPE))
        .and_then(|v| v.to_str().ok())
        .is_some_and(|t| t.starts_with("text/html"))
}

/// The file's name, as an answer's Content-Disposition says it (its
/// UTF-8 one first). Its bytes read as UTF-8: Google Drive writes a name
/// that isn't plain ASCII as it is in the plain one ("filename=\"ランプ.rar\""),
/// which an ASCII-only reading of the header lost, the name with it.
fn disposition_name(resp: &reqwest::Response) -> Option<String> {
    let v = resp.headers().get(reqwest::header::CONTENT_DISPOSITION)?;
    let v = String::from_utf8_lossy(v.as_bytes());
    let star = v.split(';').map(str::trim).find_map(|p| {
        let enc = p.strip_prefix("filename*=")?;
        let enc = enc.split_once("''").map_or(enc, |(_, n)| n);
        url::form_urlencoded::parse(format!("x={}", enc.replace('+', "%2B")).as_bytes())
            .next()
            .map(|(_, n)| n.into_owned())
    });
    star.or_else(|| {
        v.split(';').map(str::trim).find_map(|p| {
            p.strip_prefix("filename=")
                .map(|n| n.trim_matches('"').to_owned())
        })
    })
    .filter(|n| !n.is_empty())
}

/// A file downloaded into `dir` (its name: the host's, else the answer's,
/// else its address's; one already there kept, this one named beside it,
/// "x (2).rar": a game's parts never written over one another), its size
/// added to `progress`'s total; Mega's decrypted as it comes; stopped when
/// it's cancelled. A host that can't be reached, or drops the connection,
/// is tried again (see [`save`]).
pub async fn download(
    http: &reqwest::Client,
    f: &File,
    dir: &Path,
    progress: &Progress,
) -> Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let ask = || {
        let mut req = http
            .get(local(&f.url))
            .header(reqwest::header::USER_AGENT, crate::ddl::AGENT)
            .timeout(Duration::from_secs(6 * 3600));
        for (k, v) in &f.headers {
            req = req.header(k.as_str(), v.as_str());
        }
        Some(req)
    };
    let resp = answer(&ask, progress)
        .await
        .context("couldn't reach the file's host")?;
    let status = resp.status();
    if status.as_u16() == 509 {
        bail!(
            "the host's transfer limit was reached (probably Mega's); try another host, or try \
             again later"
        );
    }
    if !status.is_success() {
        let said = resp.text().await.unwrap_or_default();
        if said.contains("captcha") {
            bail!(
                "the host wants a captcha because the file has been downloaded a lot; try another \
                 host"
            );
        }
        bail!("the host returned HTTP {status}");
    }
    if is_page(&resp) {
        bail!("the host sent a web page instead of the file");
    }
    if let Some(len) = resp.content_length().or(f.size) {
        progress.total.fetch_add(len, Ordering::Relaxed);
    }
    let name = (f.name.clone())
        .or_else(|| disposition_name(&resp))
        .or_else(|| {
            (resp.url().path_segments())
                .and_then(|mut s| s.next_back().map(str::to_owned))
                .map(|n| {
                    url::form_urlencoded::parse(format!("x={n}").as_bytes())
                        .next()
                        .map_or(n.clone(), |(_, v)| v.into_owned())
                })
        })
        .filter(|n| !n.trim().is_empty())
        .unwrap_or_else(|| "download".into());
    let path = free_path(&dir.join(crate::engine::sanitize_folder_name(&name)));
    save(resp, &ask, &path, f.mega, progress).await?;
    Ok(path)
}

/// How long a download may go without a byte before it's taken as
/// dropped (and tried again).
const STALLED: Duration = Duration::from_secs(90);

/// The answer to the request `ask` makes: made again while the server
/// can't be reached or says it's busy or down for a while (see
/// [`crate::net::Retries`]: about half an hour of it), what it says
/// meanwhile in `progress`'s note. Any other answer as it is.
pub(crate) async fn answer(
    ask: &impl Fn() -> Option<reqwest::RequestBuilder>,
    progress: &Progress,
) -> Result<reqwest::Response> {
    let mut retries = crate::net::Retries::downloads();
    loop {
        let req = ask().context("couldn't repeat the request")?;
        let why: anyhow::Error = match req.send().await {
            Ok(r) if !crate::net::passing_status(r.status().as_u16()) => return Ok(r),
            Ok(r) => crate::net::Passing(format!("the server returned HTTP {}", r.status())).into(),
            Err(e) => e.into(),
        };
        if progress.cancel.load(Ordering::Relaxed) || !crate::net::passing(&why) {
            return Err(why);
        }
        let Some(wait) = retries.after(false) else {
            return Err(why);
        };
        progress.wait_to_retry(&why, wait).await?;
    }
}

/// `resp`'s file written to `path` (Mega's decrypted as it comes, with its
/// key and nonce), the bytes counted in `progress`; stopped when it's
/// cancelled. A connection that drops, or goes quiet for 90 seconds, is
/// asked again (`ask`) for the rest, from where it stopped (from the start,
/// when the server won't say from where), for as long as each try gets
/// further (see [`crate::net::Retries`]); its wait said in `progress`.
pub(crate) async fn save(
    resp: reqwest::Response,
    ask: &impl Fn() -> Option<reqwest::RequestBuilder>,
    path: &Path,
    mega: Option<([u8; 16], [u8; 16])>,
    progress: &Progress,
) -> Result<()> {
    use tokio::io::{AsyncSeekExt, AsyncWriteExt};
    let len = resp.content_length();
    let mut out = tokio::io::BufWriter::with_capacity(
        1 << 20,
        tokio::fs::File::create(path)
            .await
            .with_context(|| format!("couldn't write {}", path.display()))?,
    );
    let mut have = 0u64;
    let mut ctr = mega.map(|(k, iv)| Ctr::at(k, iv, 0));
    let mut retries = crate::net::Retries::downloads();
    let mut furthest = 0u64;
    let mut first = Some(resp);
    loop {
        let tried: Result<()> = async {
            let mut resp = match first.take() {
                Some(r) => r,
                None => {
                    let req = ask().context("couldn't request the download again")?;
                    let r = (req.header(reqwest::header::RANGE, format!("bytes={have}-")))
                        .send()
                        .await?;
                    let status = r.status();
                    if status.as_u16() == 206 && starts_at(&r) == Some(have) {
                        r
                    } else if status.is_success() && !is_page(&r) {
                        // From the start: the server won't say from where.
                        out.flush().await?;
                        out.get_mut().set_len(0).await?;
                        out.get_mut().seek(std::io::SeekFrom::Start(0)).await?;
                        progress.done.fetch_sub(have, Ordering::Relaxed);
                        have = 0;
                        ctr = mega.map(|(k, iv)| Ctr::at(k, iv, 0));
                        r
                    } else if crate::net::passing_status(status.as_u16()) {
                        return Err(crate::net::Passing(format!(
                            "the server returned HTTP {status}"
                        ))
                        .into());
                    } else if status.is_success() {
                        bail!("the server sent a web page instead of the rest of the file");
                    } else {
                        bail!(
                            "the server returned HTTP {status} when asked for the rest of the \
                             file"
                        );
                    }
                }
            };
            loop {
                let chunk = tokio::select! {
                    chunk = resp.chunk() => chunk.context("the download was interrupted")?,
                    () = tokio::time::sleep(STALLED) => {
                        return Err(crate::net::Passing("the download stalled".into()).into());
                    }
                    () = crate::net::cancelled(&progress.cancel) => bail!("cancelled"),
                };
                let Some(chunk) = chunk else { break };
                let mut chunk = chunk.to_vec();
                if let Some(c) = &mut ctr {
                    c.apply(&mut chunk);
                }
                out.write_all(&chunk)
                    .await
                    .with_context(|| format!("couldn't write {}", path.display()))?;
                have += chunk.len() as u64;
                progress
                    .done
                    .fetch_add(chunk.len() as u64, Ordering::Relaxed);
            }
            if let Some(len) = len.filter(|&l| have < l) {
                return Err(crate::net::Passing(format!(
                    "the download stopped at {have} of {len} bytes"
                ))
                .into());
            }
            Ok(())
        }
        .await;
        out.flush()
            .await
            .with_context(|| format!("couldn't write {}", path.display()))?;
        let e = match tried {
            Ok(()) => return Ok(()),
            Err(e) => e,
        };
        if progress.cancel.load(Ordering::Relaxed) || !crate::net::passing(&e) {
            return Err(e);
        }
        let Some(wait) = retries.after(have > furthest) else {
            return Err(e);
        };
        furthest = furthest.max(have);
        progress.wait_to_retry(&e, wait).await?;
    }
}

/// Where an answer to a request for part of a file starts (its
/// Content-Range's first byte).
fn starts_at(resp: &reqwest::Response) -> Option<u64> {
    let v = resp.headers().get(reqwest::header::CONTENT_RANGE)?;
    let v = v.to_str().ok()?.strip_prefix("bytes ")?;
    v.split('-').next()?.trim().parse().ok()
}

/// A path nothing's at: `path`, else beside it with a number ("x (2).rar").
fn free_path(path: &Path) -> PathBuf {
    if !path.exists() {
        return path.to_owned();
    }
    let stem = (path.file_stem()).map_or_else(String::new, |s| s.to_string_lossy().into_owned());
    let ext = (path.extension()).map(|e| format!(".{}", e.to_string_lossy()));
    (2..)
        .map(|n| path.with_file_name(format!("{stem} ({n}){}", ext.as_deref().unwrap_or(""))))
        .find(|p| !p.exists())
        .unwrap_or_else(|| path.to_owned())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::mock_http::{Resp, mock, reply};

    /// Hosts known by their addresses (a subdomain's too; Google's
    /// documents only for their downloads; a torrent by its file).
    #[test]
    fn hosts_known() {
        let cases = [
            ("https://pixeldrain.com/u/abc", Some(Host::Pixeldrain)),
            (
                "https://www.mediafire.com/file/k/x.rar/file",
                Some(Host::Mediafire),
            ),
            ("https://mega.nz/file/a#b", Some(Host::Mega)),
            (
                "https://drive.google.com/file/d/x/view",
                Some(Host::GoogleDrive),
            ),
            ("https://docs.google.com/uc?id=x", Some(Host::GoogleDrive)),
            ("https://docs.google.com/document/d/x", None),
            ("https://ouo.io/AbCd", Some(Host::Shortener)),
            ("https://dl.example/lamp.torrent", Some(Host::Torrent)),
            ("magnet:?xt=urn:btih:abc", Some(Host::Torrent)),
            ("https://gofile.io/d/x", Some(Host::Gofile)),
            ("https://workupload.com/file/x", Some(Host::Workupload)),
            ("https://notpixeldrain.com/u/x", None),
            ("https://lamp.example/", None),
        ];
        for (link, host) in cases {
            assert_eq!(host_of(link), host, "{link}");
        }
        assert!(Host::Pixeldrain < Host::Mega && Host::Mega < Host::Gofile);
        assert!(Host::Gofile < Host::Shortener);
    }

    /// Google Drive's page for a file too big to scan: its form's address,
    /// and the file's name as the page says it (none: none).
    #[test]
    fn drives_too_big_to_scan_page_read() {
        let page = r#"<p class="uc-warning-subcaption"><span class="uc-name-size"><a href="/open?id=gd">ランプ通り.part1.rar</a> (2.1G)</span> is too large for Google to scan for viruses.</p>
            <form id="download-form" action="https://drive.usercontent.google.com/download" method="get">
            <input type="submit" id="uc-download-link" value="Download anyway"/><input type="hidden" name="id" value="gd">
            <input type="hidden" name="confirm" value="t"><input type="hidden" name="uuid" value="u-1"></form>"#;
        let got = drive_form(page).unwrap();
        assert_eq!(got[0].name.as_deref(), Some("ランプ通り.part1.rar"));
        assert!(
            got[0].url.contains("id=gd") && got[0].url.contains("uuid=u-1"),
            "{}",
            got[0].url
        );
        let unnamed = page.replace("ランプ通り.part1.rar", "");
        assert_eq!(drive_form(&unnamed).unwrap()[0].name, None);
    }

    /// Hosts known by the words naming them (a site's buttons to its own
    /// page for each: Kimochi Gaming's "Google Drive", "Mega.nz",
    /// "MediaFire", "Pixeldrain", "Workupload"); not another whose name
    /// starts the same.
    #[test]
    fn hosts_named() {
        let cases = [
            ("Google Drive", Some(Host::GoogleDrive)),
            ("Mega.nz", Some(Host::Mega)),
            ("MegaNZ", Some(Host::Mega)),
            ("PixelDrain", Some(Host::Pixeldrain)),
            ("Datanodes", Some(Host::Datanodes)),
            ("VikingFile", None),
            ("MediaFire", Some(Host::Mediafire)),
            ("Pixeldrain ", Some(Host::Pixeldrain)),
            ("Workupload", Some(Host::Workupload)),
            ("Buzzheavier", Some(Host::Buzzheavier)),
            ("1fichier", Some(Host::OneFichier)),
            ("MegaUp", None),
            ("Google Photos", None),
            ("Mirror", None),
            ("", None),
        ];
        for (text, host) in cases {
            assert_eq!(host_named(text), host, "{text}");
        }
    }

    /// Mega's links read (new and old, files and folders, a folder's one
    /// file); a key made as Mega makes it.
    #[test]
    fn mega_links_and_keys() {
        assert_eq!(
            mega_link("https://mega.nz/file/AbC#KeY"),
            Some(MegaLink::File {
                id: "AbC".into(),
                key: "KeY".into()
            })
        );
        assert_eq!(
            mega_link("https://mega.nz/folder/F1#k1/file/h2"),
            Some(MegaLink::Folder {
                id: "F1".into(),
                key: "k1".into(),
                only: Some("h2".into())
            })
        );
        assert_eq!(
            mega_link("https://mega.nz/#!AbC!KeY"),
            Some(MegaLink::File {
                id: "AbC".into(),
                key: "KeY".into()
            })
        );
        assert_eq!(
            mega_link("https://mega.nz/#F!F1!k1"),
            Some(MegaLink::Folder {
                id: "F1".into(),
                key: "k1".into(),
                only: None
            })
        );
        assert_eq!(mega_link("https://mega.nz/file/AbC"), None, "no key");
        let key: Vec<u8> = (0u8..32).collect();
        let (k, iv) = mega_file_key(&key).unwrap();
        assert_eq!(k[0], 16);
        assert_eq!(k[15], 15 ^ 31);
        assert_eq!(&iv[..8], &key[16..24]);
        assert_eq!(&iv[8..], &[0u8; 8]);
    }

    /// A stand-in Mega: a file's key (32 bytes), its name encrypted as
    /// Mega does (AES-CBC, "MEGA{json}" padded), its bytes (AES-CTR).
    pub(crate) fn mega_file(key: &[u8; 32], name: &str, body: &[u8]) -> (String, Vec<u8>) {
        let (k, iv) = mega_file_key(key).unwrap();
        let mut attrs = format!("MEGA{}", json!({"n": name})).into_bytes();
        attrs.resize(attrs.len().div_ceil(16) * 16, 0);
        let cipher = Aes128::new(GenericArray::from_slice(&k));
        let mut prev = [0u8; 16];
        for block in attrs.chunks_mut(16) {
            for (b, p) in block.iter_mut().zip(prev) {
                *b ^= p;
            }
            cipher.encrypt_block(GenericArray::from_mut_slice(block));
            prev.copy_from_slice(block);
        }
        let mut data = body.to_vec();
        Ctr::new(k, iv).apply(&mut data);
        (
            base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(attrs),
            data,
        )
    }

    /// A download whose connection drops is asked for the rest from where
    /// it stopped, Mega's decrypted on from there (mid-block); one from a
    /// server that won't say where to start is begun again; a busy host is
    /// asked again. Each is all there in the end, counted once.
    #[test]
    fn dropped_downloads_go_on_where_they_stopped() {
        use crate::mock_http::CUT_AFTER;
        use std::sync::{Arc, Mutex};
        let _net = crate::mock_http::mocked();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let plain: Vec<u8> = (0..10_000u32).map(|i| (i * 7 % 251) as u8).collect();
        let key = [7u8; 32];
        let (_, sealed) = mega_file(&key, "Lamp.part1.rar", &plain);
        let asked: Arc<Mutex<Vec<String>>> = Arc::default();
        let (seen, open) = (asked.clone(), plain.clone());
        let base = rt.block_on(mock(move |req| {
            let path = req.target.split('?').next().unwrap().to_owned();
            let from: usize = (req.headers.get("range"))
                .and_then(|r| r.strip_prefix("bytes=")?.strip_suffix('-')?.parse().ok())
                .unwrap_or(0);
            let n = {
                let mut seen = seen.lock().unwrap();
                seen.push(format!("{path} {from}"));
                seen.iter()
                    .filter(|s| s.starts_with(&format!("{path} ")))
                    .count()
            };
            let (status, body, cut) = match path.as_str() {
                // (Every answer cut short, 3001 bytes in.)
                "/mega" => (
                    if from > 0 { 206 } else { 200 },
                    sealed[from..].to_vec(),
                    Some(3001),
                ),
                // (Ranges not heard: the whole of it, cut twice.)
                "/whole" => (200, open.clone(), (n <= 2).then_some(4000)),
                "/busy" if n <= 2 => (503, b"busy".to_vec(), None),
                "/busy" => (200, open.clone(), None),
                other => panic!("unexpected {other}"),
            };
            let mut headers = vec![("Content-Type".into(), "application/octet-stream".into())];
            if status == 206 {
                headers.push(("Content-Range".into(), format!("bytes {from}-9999/10000")));
            }
            if let Some(cut) = cut {
                headers.push((CUT_AFTER.into(), cut.to_string()));
            }
            Resp {
                status,
                headers,
                body,
            }
        }));
        let http = reqwest::Client::new();
        let dir = tempfile::tempdir().unwrap();
        let fetch = |path: &str, mega: Option<([u8; 16], [u8; 16])>| {
            let progress = Progress::default();
            let f = File {
                url: format!("{base}{path}"),
                name: Some(format!("{}.rar", &path[1..])),
                mega,
                ..Default::default()
            };
            let got = rt
                .block_on(download(&http, &f, dir.path(), &progress))
                .unwrap();
            assert_eq!(std::fs::read(&got).unwrap(), plain, "{path}");
            assert_eq!(progress.done.load(Ordering::Relaxed), 10_000, "{path}");
            assert_eq!(progress.note(), None, "{path}");
        };
        fetch("/mega", Some(mega_file_key(&key).unwrap()));
        fetch("/whole", None);
        fetch("/busy", None);
        assert_eq!(
            *asked.lock().unwrap(),
            [
                "/mega 0",
                "/mega 3001",
                "/mega 6002",
                "/mega 9003",
                "/whole 0",
                "/whole 4000",
                "/whole 4000",
                "/busy 0",
                "/busy 0",
                "/busy 0"
            ]
        );
    }

    /// Each host Ichioshi downloads from by itself, against stand-ins:
    /// Pixeldrain's file and list, Buzzheavier's redirect, Google Drive's
    /// virus-scan page, Mediafire's button (and scrambled one), Mega's file
    /// and folder (decrypted, named); Buzzheavier's and Mediafire's bot
    /// check, said; a host only a debrid service fetches from, said so
    /// without one; a shortener said.
    #[test]
    fn hosts_give_their_files() {
        let _net = crate::mock_http::mocked();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let file_key: [u8; 32] = core::array::from_fn(|i| (i * 7 + 3) as u8);
        let (at, enc) = mega_file(&file_key, "Lamp.part1.rar", b"Rar! lamp street");
        // (A folder: its key, and its file's key wrapped in it (AES-ECB).)
        let folder_key = [9u8; 16];
        let cipher = Aes128::new(GenericArray::from_slice(&folder_key));
        let mut wrapped = file_key.to_vec();
        for block in wrapped.as_chunks_mut::<16>().0 {
            cipher.encrypt_block(GenericArray::from_mut_slice(block));
        }
        let (folder_at, _) = {
            // (A folder's name: encrypted with its own key, no XOR.)
            let mut attrs = format!("MEGA{}", json!({"n": "Lamp"})).into_bytes();
            attrs.resize(32, 0);
            let mut prev = [0u8; 16];
            let sub = Aes128::new(GenericArray::from_slice(&[5u8; 16]));
            for block in attrs.chunks_mut(16) {
                for (b, p) in block.iter_mut().zip(prev) {
                    *b ^= p;
                }
                sub.encrypt_block(GenericArray::from_mut_slice(block));
                prev.copy_from_slice(block);
            }
            (
                base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(attrs),
                (),
            )
        };
        let mut sub_key = [5u8; 16].to_vec();
        cipher.encrypt_block(GenericArray::from_mut_slice(&mut sub_key));
        let b64 = |b: &[u8]| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b);
        let listing = json!({"f": [
            {"h": "SUB", "p": "ROOT", "t": 1, "a": folder_at, "k": format!("ROOT:{}", b64(&sub_key))},
            {"h": "FILE1", "p": "SUB", "t": 0, "s": 16, "a": at, "k": format!("ROOT:{}", b64(&wrapped))},
        ]});
        let enc2 = enc.clone();
        let base = rt.block_on(mock(move |req| {
            let path = req.target.split('?').next().unwrap_or("").to_owned();
            match path.as_str() {
                "/pixeldrain.com/api/file/pf/info" => {
                    reply(200, json!({"id": "pf", "name": "Lamp.zip", "size": 5}))
                }
                "/pixeldrain.com/api/file/gone/info" => reply(
                    404,
                    json!({"success": false, "value": "not_found", "message": "The file could not be found"}),
                ),
                "/pixeldrain.com/api/list/pl" => reply(
                    200,
                    json!({"files": [{"id": "a", "name": "Lamp.part1.rar", "size": 1}, {"id": "b", "name": "Lamp.part2.rar", "size": 2}]}),
                ),
                "/buzzheavier.com/bz/download" => {
                    assert_eq!(req.headers["hx-request"], "true");
                    Resp {
                        status: 204,
                        headers: vec![("hx-redirect".into(), "https://dl.buzzheavier.com/f/bz".into())],
                        body: Vec::new(),
                    }
                }
                // (Its bot check, as it answers from a data centre.)
                "/buzzheavier.com/bzcheck/download" => {
                    let mut r = Resp::html(403, "<title>Just a moment...</title>");
                    r.headers.push(("cf-mitigated".into(), "challenge".into()));
                    r
                }
                // (A file shared by link before Google's 2021 change: given
                // with its resource key only; one not shared openly: Google's
                // sign-in.)
                "/drive.usercontent.google.com/download"
                    if req.query().get("id").is_some_and(|i| i == "gk" || i == "gshut") =>
                {
                    let q = req.query();
                    if q["id"] == "gk" && q.get("resourcekey").is_some_and(|k| k == "0-lamp") {
                        Resp::binary(200, b"Rar! lamp".to_vec())
                    } else {
                        Resp::html(
                            200,
                            r#"<title>Sign in - Google Accounts</title><form action="https://accounts.google.com/v3/signin/identifier">"#,
                        )
                    }
                }
                "/drive.usercontent.google.com/download" if !req.query().contains_key("uuid") => {
                    Resp::html(
                        200,
                        r#"<form id="download-form" action="https://drive.usercontent.google.com/download" method="get">
                        <input type="hidden" name="id" value="gd"><input type="hidden" name="export" value="download">
                        <input type="hidden" name="confirm" value="t"><input type="hidden" name="uuid" value="u-1"></form>"#,
                    )
                }
                "/www.mediafire.com/file/mk/Lamp.7z/file" => Resp::html(
                    200,
                    r#"<a class="input popsok" aria-label="Download file" href="https://download1.mediafire.com/x/Lamp.7z" id="downloadButton">Download</a>"#,
                ),
                "/www.mediafire.com/file/mcheck/Lamp.7z/file" => {
                    let mut r = Resp::html(403, "<title>Just a moment...</title>");
                    r.headers.push(("cf-mitigated".into(), "challenge".into()));
                    r
                }
                "/www.mediafire.com/file/ms/Lamp.7z/file" => Resp::html(
                    200,
                    r#"<a id="downloadButton" href="javascript:void(0)" data-scrambled-url="aHR0cHM6Ly9kb3dubG9hZDIubWVkaWFmaXJlLmNvbS95L0xhbXAuN3o=">Download</a>"#,
                ),
                "/g.api.mega.co.nz/cs" => {
                    let cmd: Value = serde_json::from_slice(&req.body).unwrap();
                    let cmd = &cmd[0];
                    match (cmd["a"].as_str(), req.query().get("n").map(String::as_str)) {
                        (Some("g"), None) if cmd["p"] == "MF" => reply(
                            200,
                            json!([{"s": 16, "at": at, "g": "https://gfs.example/dl/MF"}]),
                        ),
                        (Some("g"), None) => reply(200, json!([-9])),
                        (Some("f"), Some("FOLD")) => reply(200, json!([listing])),
                        (Some("g"), Some("FOLD")) => {
                            assert_eq!(cmd["n"], "FILE1");
                            reply(200, json!([{"s": 16, "g": "https://gfs.example/dl/FILE1"}]))
                        }
                        _ => reply(200, json!([-2])),
                    }
                }
                "/gfs.example/dl/MF" | "/gfs.example/dl/FILE1" => Resp::binary(200, enc2.clone()),
                other => panic!("asked {other}"),
            }
        }));
        *BASE.lock().unwrap() = Some(base);
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                *BASE.lock().unwrap() = None;
            }
        }
        let _reset = Reset;
        let http = reqwest::Client::new();
        let got = |link: &str| rt.block_on(files(&http, link, None));
        let one = got("https://pixeldrain.com/u/pf").unwrap();
        assert_eq!(
            (one[0].url.as_str(), one[0].name.as_deref(), one[0].size),
            (
                "https://pixeldrain.com/api/file/pf?download",
                Some("Lamp.zip"),
                Some(5)
            )
        );
        let e = got("https://pixeldrain.com/u/gone").unwrap_err();
        assert!(format!("{e:#}").contains("could not be found"), "{e:#}");
        let list = got("https://pixeldrain.com/l/pl").unwrap();
        assert_eq!(
            list.iter().map(|f| f.url.as_str()).collect::<Vec<_>>(),
            [
                "https://pixeldrain.com/api/file/a?download",
                "https://pixeldrain.com/api/file/b?download"
            ]
        );
        let bz = got("https://buzzheavier.com/bz").unwrap();
        assert_eq!(bz[0].url, "https://dl.buzzheavier.com/f/bz");
        let e = got("https://buzzheavier.com/bzcheck").unwrap_err();
        assert!(format!("{e:#}").contains("browser check"), "{e:#}");
        let gd = got("https://drive.google.com/file/d/gd/view?usp=sharing").unwrap();
        let gd = url::Url::parse(&gd[0].url).unwrap();
        assert_eq!(gd.host_str(), Some("drive.usercontent.google.com"));
        let q: std::collections::HashMap<_, _> = gd.query_pairs().into_owned().collect();
        assert_eq!((q["id"].as_str(), q["uuid"].as_str()), ("gd", "u-1"));
        // (Its link's resource key kept: without it, Google wants a sign-in.)
        let gk =
            got("https://drive.google.com/file/d/gk/view?usp=sharing&resourcekey=0-lamp").unwrap();
        assert!(gk[0].url.contains("resourcekey=0-lamp"), "{}", gk[0].url);
        for closed in [
            "https://drive.google.com/file/d/gk/view",
            "https://drive.google.com/file/d/gshut/view",
        ] {
            let e = got(closed).unwrap_err();
            assert!(
                format!("{e:#}").contains("needs a sign-in for this file"),
                "{e:#}"
            );
            // (Its link dead: no debrid service asked.)
            assert!(is_gone(&e), "{e:#}");
        }
        let mf = got("https://www.mediafire.com/file/mk/Lamp.7z/file").unwrap();
        assert_eq!(mf[0].url, "https://download1.mediafire.com/x/Lamp.7z");
        let ms = got("https://www.mediafire.com/file/ms/Lamp.7z/file").unwrap();
        assert_eq!(ms[0].url, "https://download2.mediafire.com/y/Lamp.7z");
        let e = got("https://www.mediafire.com/file/mcheck/Lamp.7z/file").unwrap_err();
        assert!(format!("{e:#}").contains("browser check"), "{e:#}");
        assert!(!is_gone(&e), "{e:#}");

        // (Mega: its file and its folder's, decrypted and named.)
        let dir = tempfile::tempdir().unwrap();
        let progress = Progress::default();
        let key = b64(&file_key);
        let mf = got(&format!("https://mega.nz/file/MF#{key}")).unwrap();
        assert_eq!(mf[0].name.as_deref(), Some("Lamp.part1.rar"));
        let path = rt
            .block_on(download(&http, &mf[0], dir.path(), &progress))
            .unwrap();
        assert_eq!(path.file_name().unwrap(), "Lamp.part1.rar");
        assert_eq!(std::fs::read(&path).unwrap(), b"Rar! lamp street");
        assert_eq!(progress.done.load(Ordering::Relaxed), 16);
        let e = got(&format!("https://mega.nz/file/GONE#{key}")).unwrap_err();
        assert!(format!("{e:#}").contains("no longer on Mega"), "{e:#}");
        let folder = got(&format!("https://mega.nz/folder/FOLD#{}", b64(&folder_key))).unwrap();
        assert_eq!(folder.len(), 1);
        assert_eq!(folder[0].name.as_deref(), Some("Lamp.part1.rar"));
        let only_sub = got(&format!(
            "https://mega.nz/folder/FOLD#{}/folder/SUB",
            b64(&folder_key)
        ))
        .unwrap();
        assert_eq!(only_sub.len(), 1);
        let path = rt
            .block_on(download(
                &http,
                &folder[0],
                &dir.path().join("f"),
                &progress,
            ))
            .unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"Rar! lamp street");

        // (Without a debrid service: said where to set one up.)
        let e = got("https://gofile.io/d/x").unwrap_err();
        assert!(format!("{e:#}").contains("debrid service"), "{e:#}");
    }

    /// A link through ouo.io (or ouo.press, the same site): its pages
    /// passed in the browser, out of sight (OUO_SCRIPT pressing their
    /// buttons, only a file host taken as where they lead), and the
    /// host's files given; its last page a link to the host, the same.
    /// Its check wanting you, its pages not leading on in time, or leading
    /// to an ad's: said; its page with no button: which page that was.
    /// Another shortener: said as wanting you, no browser opened.
    #[test]
    fn a_link_through_ouo_passed() {
        use crate::web_sign_in::{Browse, Browsed, set_browser};
        static ASKED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
        let _one = crate::web_sign_in::TEST_BROWSER
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        set_browser(|b: Browse| {
            Box::pin(async move {
                assert_eq!(
                    (b.mode.as_str(), b.quiet, b.script.as_str()),
                    ("pass", true, OUO_SCRIPT)
                );
                let to = |h: &str| b.to_hosts.iter().any(|t| t == h);
                assert!(to("mega.nz") && to("pixeldrain.com") && !to("ouo.io"));
                assert_eq!(b.site_hosts, ["ouo.io", "ouo.press"]);
                ASKED.lock().unwrap().push(b.url.clone());
                let sent_on = |to: &str| Browsed {
                    url: b.url.clone(),
                    download: to.into(),
                    ..Default::default()
                };
                Ok(match b.url.as_str() {
                    "https://ouo.io/AbCd" => sent_on("https://pixeldrain.com/u/pf"),
                    "https://ouo.io/Page" => Browsed {
                        url: "https://ouo.io/xreallcygo/Page".into(),
                        html: r#"<a href="https://ouo.io/">ouo.io</a> <a href="https://pixeldrain.com/u/pf">Your link</a>"#.into(),
                        ..Default::default()
                    },
                    "https://ouo.io/Check" => Browsed {
                        error: "check".into(),
                        ..Default::default()
                    },
                    "https://ouo.io/Slow" => Browsed {
                        error: "it took too long".into(),
                        ..Default::default()
                    },
                    "https://ouo.io/Ad" => sent_on("https://ads.example/win"),
                    "https://ouo.io/Denied" => Browsed {
                        url: "https://ouo.io/Denied?ref=x".into(),
                        error: "its page had no download form".into(),
                        title: "Access denied".into(),
                        text: "You can't see this page.".into(),
                        ..Default::default()
                    },
                    "https://ouo.io/Blank" => Browsed {
                        url: "about:blank".into(),
                        error: "its page had no download form".into(),
                        ..Default::default()
                    },
                    other => panic!("passed {other}"),
                })
            })
        });
        let _net = crate::mock_http::mocked();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let base = rt.block_on(mock(move |req| {
            let path = req.target.split('?').next().unwrap_or("").to_owned();
            match path.as_str() {
                "/pixeldrain.com/api/file/pf/info" => {
                    reply(200, json!({"id": "pf", "name": "Lamp.zip", "size": 5}))
                }
                other => panic!("asked {other}"),
            }
        }));
        *BASE.lock().unwrap() = Some(base);
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                *BASE.lock().unwrap() = None;
                crate::web_sign_in::clear_browser();
            }
        }
        let _reset = Reset;
        let http = reqwest::Client::new();
        let got = |link: &str| rt.block_on(files(&http, link, None));
        for link in [
            "https://ouo.io/AbCd",
            "http://ouo.press/AbCd",
            "https://ouo.io/Page",
        ] {
            let f = got(link).unwrap_or_else(|e| panic!("{link}: {e:#}"));
            assert_eq!(
                (f[0].url.as_str(), f[0].name.as_deref()),
                (
                    "https://pixeldrain.com/api/file/pf?download",
                    Some("Lamp.zip")
                ),
                "{link}"
            );
        }
        for (link, says) in [
            (
                "https://ouo.io/Check",
                "(ouo.io), which blocked Ichioshi with a browser check",
            ),
            ("https://ouo.io/Slow", "whose pages took too long"),
            (
                "https://ouo.io/Ad",
                "led to https://ads.example/win, not to a file host",
            ),
            (
                "https://ouo.io/Denied",
                "(ouo.io), whose page had no button to press \
                 (at ouo.io/Denied: “Access denied”, “You can't see this page.”)",
            ),
            (
                "https://ouo.io/Blank",
                "whose page had no button to press (a blank page)",
            ),
            (
                "https://linkvertise.com/1/x",
                "(linkvertise.com) that needs you to visit its page",
            ),
        ] {
            let e = got(link).unwrap_err();
            assert!(format!("{e:#}").contains(says), "{link}: {e:#}");
        }
        assert_eq!(
            *ASKED.lock().unwrap(),
            [
                "https://ouo.io/AbCd",
                "https://ouo.io/AbCd",
                "https://ouo.io/Page",
                "https://ouo.io/Check",
                "https://ouo.io/Slow",
                "https://ouo.io/Ad",
                "https://ouo.io/Denied",
                "https://ouo.io/Blank"
            ]
        );
    }

    /// What page a browser gave up on, said: its address without its
    /// query, its title and the start of its text (cut short), whichever it
    /// had; blank, or nothing on it, said so.
    #[test]
    fn what_page_it_gave_up_on() {
        use crate::web_sign_in::Browsed;
        let page = |url: &str, title: &str, text: &str| {
            page_said(&Browsed {
                url: url.into(),
                title: title.into(),
                text: text.into(),
                ..Default::default()
            })
        };
        assert_eq!(
            page("https://ouo.io/AbCd/?x=1#y", "Night Tide", ""),
            "at ouo.io/AbCd: “Night Tide”"
        );
        assert_eq!(
            page("https://ouo.io/AbCd", "", " Please wait "),
            "at ouo.io/AbCd: “Please wait”"
        );
        assert_eq!(
            page("https://ouo.io/AbCd", "Wait", "Wait"),
            "at ouo.io/AbCd: “Wait”"
        );
        assert_eq!(
            page("https://ouo.io/AbCd", "", ""),
            "at ouo.io/AbCd, an empty page"
        );
        assert_eq!(page("about:blank", "", ""), "a blank page");
        assert_eq!(page("", "", ""), "a blank page");
        let long = "Lamp Street ".repeat(20);
        let said = page("https://ouo.io/AbCd", "", &long);
        assert!(said.ends_with("Lamp…”"), "{said}");
        assert_eq!(
            said.chars().count(),
            "at ouo.io/AbCd: “".chars().count() + 101 + 1
        );
    }

    /// A real Mega link (ICHIOSHI_TEST_MEGA, a file's: ".../file/<id>#<key>"
    /// or ".../#!<id>!<key>"; none: nothing done) read as Ichioshi reads
    /// it: its name decrypted with its key, its address given; its first
    /// few KB only (never the whole file) decrypted: an archive's or a
    /// program's start.
    #[tokio::test]
    #[ignore = "network"]
    #[allow(
        clippy::await_holding_lock,
        reason = "the lock orders whole tests, each on its own runtime"
    )]
    async fn a_real_mega_link_read() {
        let Ok(link) = std::env::var("ICHIOSHI_TEST_MEGA") else {
            eprintln!("ICHIOSHI_TEST_MEGA isn't set: nothing to read");
            return;
        };
        let _net = crate::mock_http::real();
        let http = reqwest::Client::new();
        let got = files(&http, &link, None).await.unwrap();
        assert_eq!(got.len(), 1);
        let f = &got[0];
        let name = f.name.as_deref().expect("its name, decrypted");
        let size = f.size.expect("its size");
        let ext = name.rsplit('.').next().unwrap_or_default().to_lowercase();
        eprintln!("named …{ext}, {size} bytes");
        assert!(name.contains('.') && size > 0);
        let (k, iv) = f.mega.expect("its key");
        let mut resp = http
            .get(&f.url)
            .header(reqwest::header::RANGE, "bytes=0-4095")
            .send()
            .await
            .unwrap();
        assert!(resp.status().is_success(), "{}", resp.status());
        // (Its first 4 KB, the range asked or not: the rest never read.)
        let mut head = Vec::new();
        while head.len() < 4096
            && let Some(chunk) = resp.chunk().await.unwrap()
        {
            head.extend_from_slice(&chunk);
        }
        drop(resp);
        head.truncate(4096);
        Ctr::new(k, iv).apply(&mut head);
        let starts: [&[u8]; 4] = [b"Rar!\x1a\x07", b"7z\xBC\xAF\x27\x1C", b"PK\x03\x04", b"MZ"];
        assert!(
            starts.iter().any(|s| head.starts_with(s)),
            "it starts {:02x?}",
            &head[..8.min(head.len())]
        );
    }
}
