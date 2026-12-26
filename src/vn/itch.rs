//! itch.io: its official API (api.itch.io), with an API key of yours
//! (made on itch.io's API keys page, pasted in Lists; as Lutris signs in):
//! the games you own (your download keys), each one's uploads (its builds,
//! patches and extras), and their downloads.

use std::sync::Mutex;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;

const API: &str = "https://api.itch.io/";

/// Where API keys are made.
pub const KEYS_PAGE: &str = "https://itch.io/user/settings/api-keys";

/// A stand-in for itch.io's API, for tests.
#[cfg_attr(not(test), allow(dead_code))]
pub static BASE: Mutex<Option<String>> = Mutex::new(None);

fn api(path: &str) -> String {
    #[cfg(test)]
    if let Some(b) = BASE.lock().unwrap().clone() {
        return format!("{b}/{path}");
    }
    format!("{API}{path}")
}

/// A game you own on itch.io.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Game {
    pub id: u64,
    /// Your download key for it.
    pub key_id: u64,
    pub title: String,
    /// Its page ("https://maker.itch.io/lamp-street").
    pub url: String,
}

impl Game {
    /// Its code as VNDB links it ("maker/lamp-street").
    pub fn code(&self) -> Option<String> {
        code_of(&self.url)
    }
}

/// A page's code as VNDB links it: its maker's and its own name.
pub fn code_of(url: &str) -> Option<String> {
    let u = url::Url::parse(url).ok()?;
    let maker = u.host_str()?.strip_suffix(".itch.io")?;
    let name = u.path_segments()?.find(|s| !s.is_empty())?;
    Some(format!("{maker}/{name}"))
}

/// What an upload is: the game, a patch for it, or an extra.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Game,
    Patch,
    Extra,
}

/// One of a game's uploads.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Upload {
    pub id: u64,
    pub kind: Kind,
    /// Its name (its display name, else its file's).
    pub name: String,
    pub size: u64,
    /// For: "windows", "linux", "mac" (none said: any).
    pub platforms: Vec<String>,
    pub demo: bool,
}

impl Upload {
    pub fn for_os(&self, os: &str) -> bool {
        self.platforms.is_empty() || self.platforms.iter().any(|p| p == os)
    }
}

async fn get(
    http: &reqwest::Client,
    key: &str,
    path: &str,
    query: &[(&str, String)],
) -> Result<Value> {
    let resp = http
        .get(api(path))
        .query(query)
        .bearer_auth(key)
        .timeout(Duration::from_secs(60))
        .send()
        .await
        .context("couldn't reach itch.io")?;
    let status = resp.status();
    if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
        bail!("itch.io rejected your API key; create a new one on its API keys page");
    }
    if !status.is_success() {
        bail!("itch.io didn't answer ({status})");
    }
    let v: Value = resp
        .json()
        .await
        .context("itch.io sent an unexpected response")?;
    if let Some(e) = v["errors"].as_array().and_then(|e| e.first()) {
        bail!(
            "itch.io: {}",
            e.as_str().unwrap_or("the request was refused")
        );
    }
    Ok(v)
}

/// Whose key it is (your name on itch.io).
pub async fn profile(http: &reqwest::Client, key: &str) -> Result<String> {
    let v = get(http, key.trim(), "profile", &[]).await?;
    let user = &v["user"];
    Ok((user["display_name"].as_str())
        .filter(|n| !n.is_empty())
        .or(user["username"].as_str())
        .unwrap_or("itch.io")
        .to_owned())
}

/// The games you own (games only: not tools, comics or soundtracks).
pub async fn owned(http: &reqwest::Client, key: &str) -> Result<Vec<Game>> {
    let mut out = Vec::new();
    for page in 1..=200 {
        let v = get(
            http,
            key,
            "profile/owned-keys",
            &[("page", page.to_string())],
        )
        .await?;
        let keys = v["owned_keys"].as_array().cloned().unwrap_or_default();
        for k in &keys {
            let g = &k["game"];
            let classification = g["classification"].as_str().unwrap_or("game");
            if classification != "game" {
                continue;
            }
            let (Some(id), Some(key_id)) = (g["id"].as_u64(), k["id"].as_u64()) else {
                continue;
            };
            out.push(Game {
                id,
                key_id,
                title: g["title"].as_str().unwrap_or_default().to_owned(),
                url: g["url"].as_str().unwrap_or_default().to_owned(),
            });
        }
        let per_page = v["per_page"].as_u64().unwrap_or(50) as usize;
        if keys.len() < per_page.max(1) {
            break;
        }
    }
    Ok(out)
}

/// A game's uploads.
pub async fn uploads(http: &reqwest::Client, key: &str, game: &Game) -> Result<Vec<Upload>> {
    let v = get(
        http,
        key,
        &format!("games/{}/uploads", game.id),
        &[("download_key_id", game.key_id.to_string())],
    )
    .await?;
    const EXTRAS: &[&str] = &["soundtrack", "book", "video", "documentation", "other"];
    Ok((v["uploads"].as_array().into_iter().flatten())
        .filter_map(|u| {
            let id = u["id"].as_u64()?;
            let filename = u["filename"].as_str().unwrap_or_default();
            let name = (u["display_name"].as_str())
                .filter(|n| !n.is_empty())
                .unwrap_or(filename)
                .to_owned();
            let kind_name = u["type"].as_str().unwrap_or("default");
            let lower = format!("{name} {filename}").to_lowercase();
            let kind = if crate::vn::shop::is_patch_name(&lower) || kind_name == "mod" {
                Kind::Patch
            } else if EXTRAS.contains(&kind_name) {
                Kind::Extra
            } else {
                Kind::Game
            };
            // (Its platforms: its traits, or its p_ flags.)
            let traits: Vec<&str> = (u["traits"].as_array().into_iter().flatten())
                .filter_map(|t| t.as_str())
                .collect();
            let platforms = [
                ("p_windows", "windows"),
                ("p_linux", "linux"),
                ("p_osx", "mac"),
            ]
            .into_iter()
            .filter(|(flag, _)| traits.contains(flag) || u[*flag].as_bool() == Some(true))
            .map(|(_, os)| os.to_owned())
            .collect();
            Some(Upload {
                id,
                kind,
                name,
                size: u["size"].as_u64().unwrap_or_default(),
                platforms,
                demo: u["demo"].as_bool().unwrap_or(false) || traits.contains(&"demo"),
            })
        })
        .collect())
}

/// An upload's download (itch.io sends it on to the file), asked with
/// your key.
pub fn download(
    http: &reqwest::Client,
    key: &str,
    game: &Game,
    upload: &Upload,
) -> reqwest::RequestBuilder {
    http.get(api(&format!("uploads/{}/download", upload.id)))
        .query(&[("download_key_id", game.key_id.to_string())])
        .bearer_auth(key)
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
    fn a_pages_code_as_vndb_links_it() {
        assert_eq!(
            code_of("https://lantern-works.itch.io/lamp-street"),
            Some("lantern-works/lamp-street".into())
        );
        assert_eq!(code_of("https://itch.io/games"), None);
    }

    #[test]
    fn owned_games_and_their_uploads() {
        let _net = crate::mock_http::mocked();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let server = rt.block_on(mock(|req| {
            assert_eq!(req.headers.get("authorization").map(String::as_str), Some("Bearer key1"));
            let path = req.target.split('?').next().unwrap().to_owned();
            match path.as_str() {
                "/profile" => Resp::html(200, r#"{"user":{"username":"reader","display_name":""}}"#),
                "/profile/owned-keys" if req.target.contains("page=1") => Resp::html(200, r#"{"per_page":2,"owned_keys":[
                    {"id":501,"game":{"id":77,"title":"Lamp Street","url":"https://lantern-works.itch.io/lamp-street","classification":"game"}},
                    {"id":502,"game":{"id":78,"title":"Lamp Street OST","url":"https://lantern-works.itch.io/ost","classification":"soundtrack"}}]}"#),
                "/profile/owned-keys" => Resp::html(200, r#"{"per_page":2,"owned_keys":[
                    {"id":503,"game":{"id":79,"title":"Night Tide","url":"https://harbor.itch.io/night-tide"}}]}"#),
                "/games/77/uploads" => {
                    assert!(req.target.contains("download_key_id=501"));
                    Resp::html(200, r#"{"uploads":[
                        {"id":9001,"filename":"LampStreet-win.zip","type":"default","size":1200,"p_windows":true},
                        {"id":9002,"filename":"LampStreet-linux.zip","display_name":"Lamp Street (Linux)","type":"default","traits":["p_linux"]},
                        {"id":9003,"filename":"adult-patch.zip","type":"default","p_windows":true},
                        {"id":9004,"filename":"ost.zip","type":"soundtrack"},
                        {"id":9005,"filename":"demo.zip","type":"default","demo":true,"p_windows":true}]}"#)
                }
                other => panic!("unexpected {other}"),
            }
        }));
        *BASE.lock().unwrap() = Some(server.clone());
        let _reset = Reset;
        let http = reqwest::Client::new();
        assert_eq!(rt.block_on(profile(&http, " key1 ")).unwrap(), "reader");
        let owned = rt.block_on(owned(&http, "key1")).unwrap();
        let titles: Vec<&str> = owned.iter().map(|g| g.title.as_str()).collect();
        assert_eq!(titles, ["Lamp Street", "Night Tide"], "games only");
        assert_eq!(
            owned[0].code().as_deref(),
            Some("lantern-works/lamp-street")
        );
        let up = rt.block_on(uploads(&http, "key1", &owned[0])).unwrap();
        assert_eq!(up.len(), 5);
        assert_eq!(
            (up[0].kind, up[0].platforms.clone()),
            (Kind::Game, vec!["windows".to_owned()])
        );
        assert_eq!(
            (up[1].name.as_str(), up[1].for_os("linux")),
            ("Lamp Street (Linux)", true)
        );
        assert_eq!(up[2].kind, Kind::Patch);
        assert_eq!(up[3].kind, Kind::Extra);
        assert!(up[4].demo);
        let req = download(&http, "key1", &owned[0], &up[0]).build().unwrap();
        assert_eq!(
            req.url().as_str(),
            format!("{server}/uploads/9001/download?download_key_id=501")
        );
    }
}
