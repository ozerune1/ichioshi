//! Steam: signing in (Steam's own sign-in page, OpenID: Ichioshi learns
//! only your Steam ID, never your password), the games you own (your
//! profile's list, when its game details are public; or with a Web API key
//! of yours), which are installed here, and installing or starting one
//! through Steam itself.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};

use crate::tracking::callback;

/// The port Steam's sign-in comes back to.
pub const PORT: u16 = 47343;

/// A stand-in for Steam's sites, for tests (each host a path under it).
#[cfg_attr(not(test), allow(dead_code))]
pub static BASE: Mutex<Option<String>> = Mutex::new(None);

fn host(name: &str) -> String {
    #[cfg(test)]
    if let Some(b) = BASE.lock().unwrap().clone() {
        return format!("{b}/{name}");
    }
    format!("https://{name}")
}

const OPENID: &str = "http://specs.openid.net/auth/2.0";

/// Steam's sign-in page, coming back to `back`.
pub fn sign_in_url(back: &str) -> String {
    let realm = url::Url::parse(back)
        .map(|u| format!("{}://{}/", u.scheme(), u.host_str().unwrap_or("127.0.0.1")))
        .unwrap_or_default();
    let realm = match url::Url::parse(back).ok().and_then(|u| u.port()) {
        Some(p) => format!("{}:{p}/", realm.trim_end_matches('/')),
        None => realm,
    };
    let mut u = url::Url::parse(&format!("{}/openid/login", host("steamcommunity.com"))).unwrap();
    u.query_pairs_mut()
        .append_pair("openid.ns", OPENID)
        .append_pair("openid.mode", "checkid_setup")
        .append_pair("openid.return_to", back)
        .append_pair("openid.realm", &realm)
        .append_pair("openid.identity", &format!("{OPENID}/identifier_select"))
        .append_pair("openid.claimed_id", &format!("{OPENID}/identifier_select"));
    u.into()
}

/// The Steam ID in what Steam's sign-in came back with
/// ("https://steamcommunity.com/openid/id/7656…").
pub fn id_of(claimed: &str) -> Option<u64> {
    claimed
        .strip_prefix("https://steamcommunity.com/openid/id/")
        .and_then(|id| id.trim_end_matches('/').parse().ok())
}

/// Steam says it was its own sign-in (not something made up).
async fn verify(
    http: &reqwest::Client,
    params: &std::collections::HashMap<String, String>,
) -> Result<()> {
    let mut form: Vec<(String, String)> = params
        .iter()
        .filter(|(k, _)| k.starts_with("openid."))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    for (k, v) in &mut form {
        if k == "openid.mode" {
            *v = "check_authentication".into();
        }
    }
    let text = http
        .post(format!("{}/openid/login", host("steamcommunity.com")))
        .form(&form)
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .context("couldn't reach Steam")?
        .text()
        .await
        .unwrap_or_default();
    if !text.lines().any(|l| l.trim() == "is_valid:true") {
        bail!("Steam didn't confirm the sign-in");
    }
    Ok(())
}

/// Sign in: Steam's page opened (by `open`), its answer waited for on this
/// computer, and checked with Steam. Your Steam ID.
pub async fn sign_in(
    http: &reqwest::Client,
    port: u16,
    cancel: &AtomicBool,
    open: impl FnOnce(String),
) -> Result<u64> {
    let listener = callback::listen(port).await?;
    let port = listener.local_addr()?.port();
    let back = format!("http://127.0.0.1:{port}/steam");
    open(sign_in_url(&back));
    let started = Instant::now();
    loop {
        let (stream, req) = callback::next(&listener, cancel, started).await?;
        if req.path != "/steam" {
            callback::respond(stream, "404 Not Found", "Not found.", None).await;
            continue;
        }
        if req.query.get("openid.mode").map(String::as_str) == Some("cancel") {
            callback::respond(stream, "200 OK", "Signing in was cancelled.", None).await;
            bail!("signing in to Steam was cancelled");
        }
        let Some(id) = req.query.get("openid.claimed_id").and_then(|c| id_of(c)) else {
            callback::respond(
                stream,
                "400 Bad Request",
                "Steam didn't say who you are.",
                None,
            )
            .await;
            bail!("Steam didn't say who you are");
        };
        match verify(http, &req.query).await {
            Ok(()) => {
                callback::respond(stream, "200 OK", callback::DONE, None).await;
                return Ok(id);
            }
            Err(e) => {
                callback::respond(stream, "400 Bad Request", "Steam didn't confirm it.", None)
                    .await;
                return Err(e);
            }
        }
    }
}

/// Your profile's name (none: it's private).
pub async fn profile_name(http: &reqwest::Client, id: u64) -> Result<String> {
    let text = http
        .get(format!(
            "{}/profiles/{id}?xml=1",
            host("steamcommunity.com")
        ))
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .context("couldn't reach Steam")?
        .text()
        .await?;
    let doc = xml(&text).context("Steam's answer wasn't readable")?;
    Ok(doc
        .descendants()
        .find(|n| n.has_tag_name("steamID"))
        .and_then(|n| n.text())
        .unwrap_or("Steam")
        .trim()
        .to_owned())
}

/// Steam's store's own sign-in page (in Ichioshi's sign-in window): signed
/// in there, its session reads the games you own, private ones too.
pub fn store_page() -> crate::web_sign_in::Page {
    crate::web_sign_in::Page {
        title: "Sign in to Steam".into(),
        start: "https://store.steampowered.com/login/?redir=account%2F".into(),
        done: "store.steampowered.com/account".into(),
        cookie_urls: vec!["https://store.steampowered.com/".into()],
    }
}

/// Whose a store session is: its sign-in cookie's Steam ID
/// ("steamLoginSecure=7656…%7C%7C…").
pub fn id_of_session(s: &crate::web_sign_in::Session) -> Option<u64> {
    let cookies = s.header_for("https://store.steampowered.com/")?;
    let value = cookies
        .split(';')
        .filter_map(|c| c.trim().split_once('='))
        .find(|(n, _)| *n == "steamLoginSecure")?
        .1;
    let digits: String = value.chars().take_while(char::is_ascii_digit).collect();
    digits
        .parse()
        .ok()
        .filter(|id| *id > 76_561_197_960_265_728)
}

/// The games you own, as Steam's store has them for your session there
/// (its own data for you: private ones too).
async fn owned_by_session(
    http: &reqwest::Client,
    s: &crate::web_sign_in::Session,
) -> Result<Vec<u32>> {
    let url = "https://store.steampowered.com/dynamicstore/userdata/";
    let mut req = http.get(format!(
        "{}/dynamicstore/userdata/",
        host("store.steampowered.com")
    ));
    if let Some(c) = s.header_for(url) {
        req = req.header(reqwest::header::COOKIE, c);
    }
    let v: serde_json::Value = req
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .context("couldn't reach Steam")?
        .error_for_status()?
        .json()
        .await
        .context("Steam's answer wasn't readable")?;
    let apps: Vec<u32> = (v["rgOwnedApps"].as_array().into_iter().flatten())
        .filter_map(|a| a.as_u64().map(|a| a as u32))
        .collect();
    // (None at all: the session has run out, Steam's store answering as to
    // anyone.)
    if apps.is_empty() {
        bail!("Steam signed you out of its store: sign in to Steam again (Lists)");
    }
    Ok(apps)
}

/// The games you own: with a session at Steam's store (signed in on its
/// page), its own data; with your Web API key, Steam's API; else your
/// profile's list (its game details must be public).
pub async fn owned(
    http: &reqwest::Client,
    id: u64,
    key: Option<&str>,
    session: Option<&crate::web_sign_in::Session>,
) -> Result<Vec<u32>> {
    if let Some(s) = session.filter(|s| !s.is_empty()) {
        return owned_by_session(http, s).await;
    }
    if let Some(key) = key.filter(|k| !k.trim().is_empty()) {
        let v: serde_json::Value = http
            .get(format!(
                "{}/IPlayerService/GetOwnedGames/v1/",
                host("api.steampowered.com")
            ))
            .query(&[
                ("key", key.trim()),
                ("steamid", &id.to_string()),
                ("include_played_free_games", "1"),
                ("format", "json"),
            ])
            .timeout(Duration::from_secs(30))
            .send()
            .await
            .context("couldn't reach Steam")?
            .error_for_status()
            .context("Steam didn't take your Web API key")?
            .json()
            .await?;
        return Ok((v["response"]["games"].as_array().into_iter().flatten())
            .filter_map(|g| g["appid"].as_u64().map(|a| a as u32))
            .collect());
    }
    let resp = http
        .get(format!(
            "{}/profiles/{id}/games?tab=all&xml=1",
            host("steamcommunity.com")
        ))
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .context("couldn't reach Steam")?;
    // (Steam sends those not signed in to its sign-in page now: a profile's
    // games are listed only with a Web API key.)
    if resp.url().path().starts_with("/login") {
        bail!(
            "Steam now lists a profile's games only with a Web API key: add yours in Lists \
             (from steamcommunity.com/dev/apikey)"
        );
    }
    let text = resp.text().await?;
    let doc = xml(&text)
        .context("Steam didn't list your games (are your profile's game details public?)")?;
    if let Some(e) = doc.descendants().find(|n| n.has_tag_name("error")) {
        bail!(
            "Steam didn't list your games: {} (make your profile's game details public, or add a Web API key)",
            e.text().unwrap_or("").trim()
        );
    }
    Ok(doc
        .descendants()
        .filter(|n| n.has_tag_name("appID"))
        .filter_map(|n| n.text()?.trim().parse().ok())
        .collect())
}

/// Steam's XML (its profile's games come with a DTD now: allowed).
fn xml(text: &str) -> Result<roxmltree::Document<'_>, roxmltree::Error> {
    roxmltree::Document::parse_with_options(
        text,
        roxmltree::ParsingOptions {
            allow_dtd: true,
            ..Default::default()
        },
    )
}

/// Where Steam keeps its things here.
fn roots() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(home) = dirs::home_dir() {
        out.push(home.join(".local/share/Steam"));
        out.push(home.join(".steam/steam"));
        out.push(home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam"));
        out.push(home.join("Library/Application Support/Steam"));
    }
    out.push(PathBuf::from(r"C:\Program Files (x86)\Steam"));
    out.push(PathBuf::from(r"C:\Program Files\Steam"));
    out
}

/// Steam's library folders under `root` (its `libraryfolders.vdf`).
fn library_folders(root: &Path) -> Vec<PathBuf> {
    let mut out = vec![root.to_owned()];
    let Ok(text) = std::fs::read_to_string(root.join("steamapps/libraryfolders.vdf")) else {
        return out;
    };
    for line in text.lines() {
        let parts: Vec<&str> = line.split('"').collect();
        // 	"path"		"/mnt/games/SteamLibrary"
        if parts.len() >= 5 && parts[1] == "path" {
            out.push(PathBuf::from(parts[3].replace("\\\\", "\\")));
        }
    }
    out
}

/// The Steam games installed here.
pub fn installed() -> HashSet<u32> {
    installed_under(&roots())
}

pub fn installed_under(roots: &[PathBuf]) -> HashSet<u32> {
    let mut out = HashSet::new();
    let mut seen = HashSet::new();
    for root in roots.iter().filter(|r| r.is_dir()) {
        for lib in library_folders(root) {
            let lib = lib.canonicalize().unwrap_or(lib);
            if !seen.insert(lib.clone()) {
                continue;
            }
            let Ok(dir) = std::fs::read_dir(lib.join("steamapps")) else {
                continue;
            };
            for e in dir.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                if let Some(id) = name
                    .strip_prefix("appmanifest_")
                    .and_then(|n| n.strip_suffix(".acf"))
                    .and_then(|n| n.parse().ok())
                {
                    out.insert(id);
                }
            }
        }
    }
    out
}

/// Where Steam installed a game here (its library folder's
/// steamapps/common/<its installdir>).
pub fn install_dir(app: u32) -> Option<PathBuf> {
    install_dir_under(&roots(), app)
}

pub fn install_dir_under(roots: &[PathBuf], app: u32) -> Option<PathBuf> {
    for root in roots.iter().filter(|r| r.is_dir()) {
        for lib in library_folders(root) {
            let manifest = lib.join(format!("steamapps/appmanifest_{app}.acf"));
            let Ok(text) = std::fs::read_to_string(&manifest) else {
                continue;
            };
            for line in text.lines() {
                let parts: Vec<&str> = line.split('"').collect();
                // 	"installdir"		"Lamp Street"
                if parts.len() >= 5 && parts[1].eq_ignore_ascii_case("installdir") {
                    let dir = lib.join("steamapps/common").join(parts[3]);
                    if dir.is_dir() {
                        return Some(dir);
                    }
                }
            }
        }
    }
    None
}

/// Whether Steam is installed here.
pub fn present() -> bool {
    roots().iter().any(|r| r.is_dir())
}

/// Steam: install a game; start it; its store page.
pub fn install_uri(app: u32) -> String {
    format!("steam://install/{app}")
}

pub fn run_uri(app: u32) -> String {
    format!("steam://rungameid/{app}")
}

pub fn store_url(app: u32) -> String {
    format!("https://store.steampowered.com/app/{app}/")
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

    #[test]
    fn reads_steam_ids_and_libraries() {
        assert_eq!(
            id_of("https://steamcommunity.com/openid/id/76561198000000417"),
            Some(76561198000000417)
        );
        assert_eq!(id_of("https://example.com/openid/id/7"), None);
        let url = sign_in_url("http://127.0.0.1:47343/steam");
        assert!(
            url.contains("openid.realm=http%3A%2F%2F127.0.0.1%3A47343%2F"),
            "{url}"
        );
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Steam");
        let other = dir.path().join("Games");
        std::fs::create_dir_all(root.join("steamapps")).unwrap();
        std::fs::create_dir_all(other.join("steamapps")).unwrap();
        std::fs::write(
            root.join("steamapps/libraryfolders.vdf"),
            format!(
                "\"libraryfolders\"\n{{\n\t\"0\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t}}\n\t\"1\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t}}\n}}\n",
                root.display(),
                other.display()
            ),
        )
        .unwrap();
        std::fs::write(
            root.join("steamapps/appmanifest_500140.acf"),
            "\"AppState\"\n{\n\t\"appid\"\t\t\"500140\"\n\t\"installdir\"\t\t\"Lamp Street\"\n}\n",
        )
        .unwrap();
        std::fs::create_dir_all(root.join("steamapps/common/Lamp Street")).unwrap();
        std::fs::write(other.join("steamapps/appmanifest_70.acf"), "").unwrap();
        let got = installed_under(std::slice::from_ref(&root));
        assert_eq!(got, HashSet::from([500140, 70]));
        // (Where Steam put it.)
        assert_eq!(
            install_dir_under(std::slice::from_ref(&root), 500140),
            Some(root.join("steamapps/common/Lamp Street"))
        );
        assert_eq!(install_dir_under(&[root], 70), None);
    }

    /// Steam's profile's games come with a DTD now: read all the same.
    #[test]
    fn steams_xml_with_a_dtd() {
        let text = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<!DOCTYPE gamesList [<!ELEMENT gamesList (games)>]>
<gamesList><games><game><appID>500140</appID></game></games></gamesList>"#;
        let doc = xml(text).unwrap();
        assert!(doc.descendants().any(|n| n.has_tag_name("appID")));
    }

    /// Signed in through Steam's page (checked with Steam), then your games.
    #[test]
    fn signs_in_and_lists_your_games() {
        let _net = crate::mock_http::mocked();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let server = rt.block_on(mock(|req| {
            let path = req.target.split('?').next().unwrap();
            match (req.method.as_str(), path) {
                ("POST", "/steamcommunity.com/openid/login") => {
                    let body = String::from_utf8_lossy(&req.body);
                    assert!(body.contains("openid.mode=check_authentication"), "{body}");
                    Resp::html(200, "ns:http://specs.openid.net/auth/2.0\nis_valid:true\n")
                }
                ("GET", "/steamcommunity.com/profiles/76561198000000417/games") => Resp::html(
                    200,
                    "<?xml version=\"1.0\"?><gamesList><games><game><appID>500140</appID></game>\
                     <game><appID>70</appID></game></games></gamesList>",
                ),
                ("GET", "/store.steampowered.com/dynamicstore/userdata/") => {
                    let signed_in = req
                        .headers
                        .get("cookie")
                        .is_some_and(|c| c.contains("steamLoginSecure=76561198000000417%7C%7Ctok"));
                    Resp::html(
                        200,
                        if signed_in {
                            r#"{"rgOwnedApps":[500140,77,70],"rgOwnedPackages":[]}"#
                        } else {
                            r#"{"rgOwnedApps":[],"rgOwnedPackages":[]}"#
                        },
                    )
                }
                ("GET", "/steamcommunity.com/profiles/76561198000000417") => Resp::html(
                    200,
                    "<?xml version=\"1.0\"?><profile><steamID><![CDATA[Reader]]></steamID></profile>",
                ),
                other => panic!("unexpected {other:?}"),
            }
        }));
        *BASE.lock().unwrap() = Some(server);
        let _reset = Reset;
        let http = reqwest::Client::new();
        let cancel = AtomicBool::new(false);
        let id = rt.block_on(async {
            let (tx, rx) = tokio::sync::oneshot::channel();
            let browser = tokio::spawn(async move {
                let url: String = rx.await.unwrap();
                let back = url::Url::parse(&url)
                    .unwrap()
                    .query_pairs()
                    .find(|(k, _)| k == "openid.return_to")
                    .unwrap()
                    .1
                    .into_owned();
                let mut to = url::Url::parse(&back).unwrap();
                to.query_pairs_mut()
                    .append_pair("openid.ns", OPENID)
                    .append_pair("openid.mode", "id_res")
                    .append_pair(
                        "openid.claimed_id",
                        "https://steamcommunity.com/openid/id/76561198000000417",
                    )
                    .append_pair("openid.sig", "x");
                reqwest::get(to).await.unwrap().text().await.unwrap()
            });
            let id = sign_in(&http, 0, &cancel, move |u| {
                let _ = tx.send(u);
            })
            .await
            .unwrap();
            assert!(browser.await.unwrap().contains("Signed in"));
            id
        });
        assert_eq!(id, 76561198000000417);
        assert_eq!(rt.block_on(profile_name(&http, id)).unwrap(), "Reader");
        let mut games = rt.block_on(owned(&http, id, None, None)).unwrap();
        games.sort();
        assert_eq!(games, [70, 500140]);
        // Signed in on Steam's store's page: its session reads what you own
        // (private games too); one that's run out is said.
        let session = crate::web_sign_in::Session::from_said(&serde_json::json!({
            "https://store.steampowered.com/": "sessionid=s; steamLoginSecure=76561198000000417%7C%7Ctok"}));
        assert_eq!(id_of_session(&session), Some(76561198000000417));
        let mut games = rt.block_on(owned(&http, id, None, Some(&session))).unwrap();
        games.sort();
        assert_eq!(games, [70, 77, 500140]);
        let gone = crate::web_sign_in::Session::from_said(&serde_json::json!({
            "https://store.steampowered.com/": "steamLoginSecure=76561198000000417%7C%7Cold"}));
        let e = rt
            .block_on(owned(&http, id, None, Some(&gone)))
            .unwrap_err();
        assert!(e.to_string().contains("sign in to Steam again"), "{e}");
    }
}
