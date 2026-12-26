//! Steam: signing in (Steam's own sign-in page, OpenID: Ichioshi learns
//! only your Steam ID, never your password), the games you own (your
//! profile's list, when its game details are public; or with a Web API key
//! of yours), which are installed here, and installing or starting one
//! through Steam itself.

use std::collections::{HashMap, HashSet};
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
    let doc = xml(&text).context("Steam sent an unexpected response")?;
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
        preload: Default::default(),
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
        .context("Steam sent an unexpected response")?;
    let apps: Vec<u32> = (v["rgOwnedApps"].as_array().into_iter().flatten())
        .filter_map(|a| a.as_u64().map(|a| a as u32))
        .collect();
    // (None at all: the session has run out, Steam's store answering as to
    // anyone.)
    if apps.is_empty() {
        bail!("Steam's store signed you out; sign in to Steam again (Lists)");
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
            .context("Steam rejected your Web API key")?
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
            "Steam only lists a profile's games with a Web API key. Add yours in Lists (from \
             steamcommunity.com/dev/apikey)"
        );
    }
    let text = resp.text().await?;
    let doc = xml(&text).context(
        "Steam didn't list your games (check that your profile's game details are public)",
    )?;
    if let Some(e) = doc.descendants().find(|n| n.has_tag_name("error")) {
        bail!(
            "Steam didn't list your games: {}. Make your profile's game details public, or add a \
             Web API key",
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
pub(crate) fn roots() -> Vec<PathBuf> {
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

/// Steam's playtime here (its own record, `userdata/<account>/config/
/// localconfig.vdf`): each app's minutes and when last played (Unix time),
/// of the account `id` (a SteamID; none: each account's, the most of
/// them).
pub fn playtimes(id: Option<u64>) -> HashMap<u32, (u32, i64)> {
    playtimes_under(&roots(), id)
}

pub fn playtimes_under(roots: &[PathBuf], id: Option<u64>) -> HashMap<u32, (u32, i64)> {
    // (Its folder's name: the account's number, a SteamID's low half.)
    let account = id.map(|i| (i & 0xffff_ffff).to_string());
    let mut out: HashMap<u32, (u32, i64)> = HashMap::new();
    for root in roots {
        let Ok(users) = std::fs::read_dir(root.join("userdata")) else {
            continue;
        };
        for user in users.flatten() {
            if account
                .as_deref()
                .is_some_and(|a| user.file_name().to_string_lossy() != a)
            {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(user.path().join("config/localconfig.vdf"))
            else {
                continue;
            };
            let v = Vdf::parse(&text);
            let apps = ["UserLocalConfigStore", "Software", "Valve", "Steam", "apps"]
                .iter()
                .try_fold(&v, |v, k| v.block(k));
            for (app, block) in apps.map(|a| a.blocks()).into_iter().flatten() {
                let Ok(app) = app.parse::<u32>() else {
                    continue;
                };
                let num = |k: &str| {
                    block
                        .text(k)
                        .and_then(|t| t.parse::<i64>().ok())
                        .unwrap_or(0)
                };
                let (minutes, last) = (num("Playtime") as u32, num("LastPlayed"));
                if minutes == 0 && last == 0 {
                    continue;
                }
                let e = out.entry(app).or_default();
                *e = (e.0.max(minutes), e.1.max(last));
            }
        }
    }
    out
}

/// Valve's KeyValues text (a .vdf): "key" "value", or "key" { … }.
#[derive(Debug, Default)]
pub struct Vdf(Vec<(String, VdfValue)>);

#[derive(Debug)]
pub enum VdfValue {
    Text(String),
    Block(Vdf),
}

impl Vdf {
    pub fn parse(text: &str) -> Vdf {
        let mut tokens = vdf_tokens(text).into_iter();
        Vdf::read(&mut tokens)
    }

    fn read(tokens: &mut impl Iterator<Item = Option<String>>) -> Vdf {
        let mut out = Vec::new();
        while let Some(t) = tokens.next() {
            // (None: a brace; "}" ends this block, "{" without a key is skipped.)
            let Some(key) = t else {
                return Vdf(out);
            };
            match tokens.next() {
                Some(Some(value)) => out.push((key, VdfValue::Text(value))),
                Some(None) => out.push((key, VdfValue::Block(Vdf::read(tokens)))),
                None => break,
            }
        }
        Vdf(out)
    }

    /// A block by its key (any case).
    pub fn block(&self, key: &str) -> Option<&Vdf> {
        self.0.iter().find_map(|(k, v)| match v {
            VdfValue::Block(b) if k.eq_ignore_ascii_case(key) => Some(b),
            _ => None,
        })
    }

    /// A value by its key (any case).
    pub fn text(&self, key: &str) -> Option<&str> {
        self.0.iter().find_map(|(k, v)| match v {
            VdfValue::Text(t) if k.eq_ignore_ascii_case(key) => Some(t.as_str()),
            _ => None,
        })
    }

    /// Its blocks, with their keys.
    pub fn blocks(&self) -> impl Iterator<Item = (&str, &Vdf)> {
        self.0.iter().filter_map(|(k, v)| match v {
            VdfValue::Block(b) => Some((k.as_str(), b)),
            _ => None,
        })
    }

    /// Its values, with their keys.
    #[cfg(test)]
    pub fn texts(&self) -> impl Iterator<Item = (&str, &str)> {
        self.0.iter().filter_map(|(k, v)| match v {
            VdfValue::Text(t) => Some((k.as_str(), t.as_str())),
            _ => None,
        })
    }

    /// A block by its key (any case), to change; one added if there's none.
    pub fn block_mut(&mut self, key: &str) -> &mut Vdf {
        let at = (self.0.iter())
            .position(|(k, v)| matches!(v, VdfValue::Block(_)) && k.eq_ignore_ascii_case(key));
        let at = at.unwrap_or_else(|| {
            self.0
                .push((key.to_owned(), VdfValue::Block(Vdf::default())));
            self.0.len() - 1
        });
        match &mut self.0[at].1 {
            VdfValue::Block(b) => b,
            VdfValue::Text(_) => unreachable!("found as a block"),
        }
    }

    /// `value` under `key`: in place of the one there (any case), else
    /// after the others.
    pub fn put(&mut self, key: &str, value: VdfValue) {
        match self.0.iter_mut().find(|(k, _)| k.eq_ignore_ascii_case(key)) {
            Some(entry) => entry.1 = value,
            None => self.0.push((key.to_owned(), value)),
        }
    }

    /// What's under `key` (any case), taken out.
    pub fn take(&mut self, key: &str) -> Option<VdfValue> {
        let at = self
            .0
            .iter()
            .position(|(k, _)| k.eq_ignore_ascii_case(key))?;
        Some(self.0.remove(at).1)
    }

    /// Written as Steam writes it: a tab between key and value, a tab more
    /// for each block in.
    pub fn to_text(&self) -> String {
        let mut out = String::new();
        self.write(&mut out, 0);
        out
    }

    fn write(&self, out: &mut String, depth: usize) {
        let said = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
        let tabs = "\t".repeat(depth);
        for (k, v) in &self.0 {
            match v {
                VdfValue::Text(t) => {
                    out.push_str(&format!("{tabs}\"{}\"\t\t\"{}\"\n", said(k), said(t)));
                }
                VdfValue::Block(b) => {
                    out.push_str(&format!("{tabs}\"{}\"\n{tabs}{{\n", said(k)));
                    b.write(out, depth + 1);
                    out.push_str(&format!("{tabs}}}\n"));
                }
            }
        }
    }
}

/// A .vdf's tokens: its quoted (or bare) strings, and None for each brace
/// ("{" opening, "}" closing: told apart by where they come).
fn vdf_tokens(text: &str) -> Vec<Option<String>> {
    let mut out = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '{' | '}' => out.push(None),
            '"' => {
                let mut s = String::new();
                while let Some(c) = chars.next() {
                    match c {
                        '\\' => {
                            if let Some(n) = chars.next() {
                                s.push(match n {
                                    'n' => '\n',
                                    't' => '\t',
                                    other => other,
                                });
                            }
                        }
                        '"' => break,
                        other => s.push(other),
                    }
                }
                out.push(Some(s));
            }
            '/' if chars.peek() == Some(&'/') => {
                for c in chars.by_ref() {
                    if c == '\n' {
                        break;
                    }
                }
            }
            c if c.is_whitespace() => {}
            c => {
                let mut s = String::from(c);
                while let Some(&n) = chars.peek() {
                    if n.is_whitespace() || n == '{' || n == '}' || n == '"' {
                        break;
                    }
                    s.push(n);
                    chars.next();
                }
                out.push(Some(s));
            }
        }
    }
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
    /// Steam's own record of your playtime (localconfig.vdf): each app's
    /// minutes and when last played, the account's asked for only.
    #[test]
    fn playtime_from_steams_record() {
        let dir = tempfile::tempdir().unwrap();
        let config = |account: &str, text: &str| {
            let d = dir.path().join("userdata").join(account).join("config");
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("localconfig.vdf"), text).unwrap();
        };
        config(
            "22",
            r#""UserLocalConfigStore"
{
	"Software"
	{
		"Valve"
		{
			"Steam"
			{
				"apps"
				{
					"700"
					{
						"LastPlayed"		"1764500000"
						"Playtime2wks"		"30"
						"Playtime"		"754"
						"cloud" { "last_sync_state" "synchronized" }
					}
					"701" { "LastPlayed" "0" }
					"702"
					{
						"Playtime"		"5"
					}
				}
			}
		}
	}
	"friends" { "PersonaName" "a \"quoted\" name" }
}"#,
        );
        config(
            "33",
            r#""UserLocalConfigStore" { "Software" { "Valve" { "Steam" { "Apps" { "700" { "Playtime" "9999" } } } } } }"#,
        );
        let roots = [dir.path().to_owned()];
        let mine = playtimes_under(&roots, Some(76561197960265728 + 22));
        assert_eq!(mine.get(&700), Some(&(754, 1764500000)));
        assert_eq!(mine.get(&702), Some(&(5, 0)));
        assert!(!mine.contains_key(&701), "never played");
        // (No account said: each's, the most.)
        assert_eq!(
            playtimes_under(&roots, None).get(&700),
            Some(&(9999, 1764500000))
        );
    }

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
