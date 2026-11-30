//! JAST's store (jaststore.com): signing in (your email and password, sent
//! once; JAST's token kept, not them), the games you own, and each one's
//! files: its game's builds, its patches and its extras, each downloaded
//! from a link JAST makes for it. As JAST's own site does it (its shop's
//! API), and as the Playnite JAST library (MIT) reads it.

use std::sync::Mutex;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const API: &str = "https://app.jaststore.com/api/v2/";

/// A stand-in for JAST's API, for tests.
#[cfg_attr(not(test), allow(dead_code))]
pub static BASE: Mutex<Option<String>> = Mutex::new(None);

fn api(path: &str) -> String {
    #[cfg(test)]
    if let Some(b) = BASE.lock().unwrap().clone() {
        return format!("{b}/{path}");
    }
    format!("{API}{path}")
}

/// Signed in: JAST's token (and the one that renews it).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tokens {
    pub token: String,
    pub refresh: String,
}

impl Tokens {
    /// Whether it has run out (or will in a minute), as its token says
    /// (a JWT's "exp"; one that doesn't say: no).
    pub fn stale(&self) -> bool {
        use base64::Engine;
        let Some(payload) = self.token.split('.').nth(1) else {
            return false;
        };
        let Ok(bytes) =
            base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(payload.trim_end_matches('='))
        else {
            return false;
        };
        let exp = serde_json::from_slice::<Value>(&bytes)
            .ok()
            .and_then(|v| v["exp"].as_u64());
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        exp.is_some_and(|e| e < now + 60)
    }
}

/// A game you own at JAST.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Product {
    /// Its product code ("abcd001": as VNDB links it).
    pub code: String,
    pub name: String,
    pub game_id: u64,
    /// Its languages' file lists: the language (JAST's: "en_US", "ja",
    /// "zh_Hans", "zh_Hant") and the list's number.
    pub translations: Vec<(String, u64)>,
}

impl Product {
    /// The file list to use: English's, else the first.
    pub fn translation(&self) -> Option<u64> {
        (self.translations.iter())
            .find(|(l, _)| l == "en_US")
            .or(self.translations.first())
            .map(|(_, id)| *id)
    }

    /// Its page on JAST's store.
    pub fn store_url(&self) -> String {
        format!("https://jaststore.com/games/{}", self.code)
    }
}

/// What a file is: the game itself, a patch for it, or an extra.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Game,
    Patch,
    Extra,
}

/// One of a game's files.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct File {
    pub kind: Kind,
    pub game_id: u64,
    pub link_id: u64,
    /// JAST's name for it ("Game", "18+ Patch (Steam)").
    pub label: String,
    /// For: "windows", "linux", "mac" (none said: any).
    pub platforms: Vec<String>,
    pub version: String,
}

impl File {
    /// Whether it's for `os` ("windows", "linux", "mac").
    pub fn for_os(&self, os: &str) -> bool {
        self.platforms.is_empty() || self.platforms.iter().any(|p| p == os)
    }
}

/// JAST's answer: its JSON, or what went wrong (said).
async fn answer(resp: reqwest::Response, what: &str) -> Result<Value> {
    let status = resp.status();
    if status == reqwest::StatusCode::UNAUTHORIZED {
        bail!("JAST signed you out: sign in to JAST again (Settings › Lists)");
    }
    if !status.is_success() {
        bail!("JAST didn't give {what} ({status})");
    }
    resp.json().await.context("JAST's answer wasn't readable")
}

/// Signs in to JAST with your email and password.
pub async fn sign_in(http: &reqwest::Client, email: &str, password: &str) -> Result<Tokens> {
    let resp = http
        .post(api("shop/customers/token"))
        .header("Accept", "application/json")
        .json(&json!({"email": email.trim(), "password": password, "remember_me": 1}))
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .context("couldn't reach JAST")?;
    if resp.status() == reqwest::StatusCode::UNAUTHORIZED {
        bail!("JAST says that email or password is wrong");
    }
    tokens_of(&answer(resp, "a sign-in").await?)
}

fn tokens_of(v: &Value) -> Result<Tokens> {
    Ok(Tokens {
        token: (v["token"].as_str())
            .context("JAST gave no token")?
            .to_owned(),
        refresh: v["refresh_token"].as_str().unwrap_or_default().to_owned(),
    })
}

/// Its token, renewed if it has run out (and whether it was).
pub async fn fresh(http: &reqwest::Client, t: Tokens) -> Result<(Tokens, bool)> {
    if !t.stale() {
        return Ok((t, false));
    }
    if t.refresh.is_empty() {
        bail!("JAST signed you out: sign in to JAST again (Settings › Lists)");
    }
    let resp = http
        .get(api("shop/authentication-refresh"))
        .query(&[("refresh_token", t.refresh.as_str())])
        .header("Accept", "application/json")
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .context("couldn't reach JAST")?;
    let mut renewed = tokens_of(&answer(resp, "a new sign-in").await?)?;
    if renewed.refresh.is_empty() {
        renewed.refresh = t.refresh;
    }
    Ok((renewed, true))
}

/// The games you own at JAST.
pub async fn owned(http: &reqwest::Client, token: &str) -> Result<Vec<Product>> {
    let mut out = Vec::new();
    for page in 1..=50 {
        let resp = http
            .get(api("shop/account/user-games"))
            .query(&[
                ("localeCode", "en_US"),
                ("phrase", ""),
                ("page", &page.to_string()),
                ("itemsPerPage", "100"),
            ])
            .bearer_auth(token)
            .header("Accept", "application/json")
            .timeout(Duration::from_secs(60))
            .send()
            .await
            .context("couldn't reach JAST")?;
        // (Past the last page: not found.)
        if resp.status() == reqwest::StatusCode::NOT_FOUND {
            break;
        }
        let v = answer(resp, "your games").await?;
        let products = v["products"].as_array().cloned().unwrap_or_default();
        out.extend(products.iter().filter_map(product_of));
        let pages = v["pages"].as_u64().unwrap_or(1);
        if products.is_empty() || page >= pages {
            break;
        }
    }
    Ok(out)
}

fn product_of(p: &Value) -> Option<Product> {
    let variant = &p["variant"];
    let code = variant["productCode"].as_str()?.to_owned();
    let translations = (p["game"]["translations"].as_object().into_iter().flatten())
        .filter_map(|(locale, t)| Some((locale.clone(), t["id"].as_u64()?)))
        .collect();
    Some(Product {
        code,
        name: variant["productName"]
            .as_str()
            .unwrap_or_default()
            .to_owned(),
        game_id: variant["gameId"].as_u64().unwrap_or_default(),
        translations,
    })
}

/// A game's files (its file list's: see Product::translation).
pub async fn files(http: &reqwest::Client, token: &str, translation: u64) -> Result<Vec<File>> {
    let resp = http
        .get(api(&format!(
            "shop/account/game-translations/{translation}"
        )))
        .bearer_auth(token)
        .header("Accept", "application/json")
        .timeout(Duration::from_secs(60))
        .send()
        .await
        .context("couldn't reach JAST")?;
    let v = answer(resp, "the game's files").await?;
    let mut out = Vec::new();
    for (key, kind) in [
        ("gamePathLinks", Kind::Game),
        ("gamePatchLinks", Kind::Patch),
        ("gameExtraLinks", Kind::Extra),
    ] {
        for l in v[key].as_array().into_iter().flatten() {
            let (Some(game_id), Some(link_id)) = (l["gameId"].as_u64(), l["gameLinkId"].as_u64())
            else {
                continue;
            };
            out.push(File {
                kind,
                game_id,
                link_id,
                label: l["label"].as_str().unwrap_or("File").trim().to_owned(),
                platforms: (l["platforms"].as_array().into_iter().flatten())
                    .filter_map(|p| p.as_str())
                    .map(|p| p.to_lowercase())
                    .collect(),
                version: l["version"].as_str().unwrap_or_default().to_owned(),
            });
        }
    }
    Ok(out)
}

/// Where a file really is (a link JAST makes for you).
pub async fn link(http: &reqwest::Client, token: &str, file: &File) -> Result<String> {
    let resp = http
        .post(api("shop/account/user-games/generate-link"))
        .bearer_auth(token)
        .header("Accept", "application/json")
        .json(&json!({
            "downloaded": true,
            "gameLinkId": file.link_id,
            "gameId": file.game_id,
            "type": "default",
        }))
        .timeout(Duration::from_secs(60))
        .send()
        .await
        .context("couldn't reach JAST")?;
    let v = answer(resp, "a download link").await?;
    v["url"]
        .as_str()
        .map(str::to_owned)
        .context("JAST gave no download link")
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

    fn jwt(exp: u64) -> String {
        use base64::Engine;
        let e = |s: &str| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(s);
        format!(
            "{}.{}.sig",
            e(r#"{"alg":"none"}"#),
            e(&format!(r#"{{"exp":{exp}}}"#))
        )
    }

    #[test]
    fn a_token_runs_out() {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let t = |token: String| Tokens {
            token,
            refresh: String::new(),
        };
        assert!(t(jwt(now - 10)).stale());
        assert!(!t(jwt(now + 3600)).stale());
        assert!(!t("opaque".into()).stale());
    }

    #[test]
    fn signs_in_lists_and_links_files() {
        let _net = crate::mock_http::mocked();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let server = rt.block_on(mock(move |req| {
            let path = req.target.split('?').next().unwrap().to_owned();
            let auth = req.headers.get("authorization").cloned().unwrap_or_default();
            let body: Value = serde_json::from_slice(&req.body).unwrap_or(Value::Null);
            match (req.method.as_str(), path.as_str()) {
                ("POST", "/shop/customers/token") if body["password"] == "right" => Resp::html(
                    200,
                    r#"{"token":"tok","customer":"/api/v2/shop/customers/9","refresh_token":"ref"}"#,
                ),
                ("POST", "/shop/customers/token") => {
                    Resp::html(401, r#"{"code":401,"message":"Invalid credentials."}"#)
                }
                ("GET", "/shop/account/user-games") => {
                    assert_eq!(auth, "Bearer tok");
                    if req.target.contains("page=1&") {
                        Resp::html(200, r#"{"products":[
                            {"game":{"translations":{"ja":{"id":11},"en_US":{"id":10}}},
                             "variant":{"productName":"Lamp Street","productCode":"lamp001","gameId":79}},
                            {"game":{"translations":{"en_US":{"id":12}}},
                             "variant":{"productName":"Lamp Street 18+ Patch","productCode":"lamp001_patch","gameId":80}}
                        ],"total":3,"pages":2}"#)
                    } else {
                        Resp::html(200, r#"{"products":[
                            {"game":{"translations":{}},"variant":{"productName":"Night Tide","productCode":"tide002","gameId":81}}
                        ],"total":3,"pages":2}"#)
                    }
                }
                ("GET", "/shop/account/game-translations/10") => Resp::html(200, r#"{
                    "gamePathLinks":[{"gameId":79,"gameLinkId":501,"label":"Game","platforms":["Windows"],"version":"1.1"},
                                     {"gameId":79,"gameLinkId":502,"label":"Game (Linux)","platforms":["Linux"],"version":"1.1"}],
                    "gamePatchLinks":[{"gameId":79,"gameLinkId":503,"label":"18+ Patch (Steam) ","platforms":["Windows"],"version":""}],
                    "gameExtraLinks":[{"gameId":79,"gameLinkId":504,"label":"Soundtrack","platforms":[]}]}"#),
                ("POST", "/shop/account/user-games/generate-link") => {
                    assert_eq!((body["gameId"].as_u64(), body["gameLinkId"].as_u64()), (Some(79), Some(503)));
                    Resp::html(200, r#"{"url":"https://dl.example/patch.zip?sig=1"}"#)
                }
                other => panic!("unexpected {other:?}"),
            }
        }));
        *BASE.lock().unwrap() = Some(server);
        let _reset = Reset;
        let http = reqwest::Client::new();
        let wrong = rt
            .block_on(sign_in(&http, "me@example.com", "wrong"))
            .unwrap_err();
        assert_eq!(
            wrong.to_string(),
            "JAST says that email or password is wrong"
        );
        let t = rt
            .block_on(sign_in(&http, " me@example.com ", "right"))
            .unwrap();
        assert_eq!((t.token.as_str(), t.refresh.as_str()), ("tok", "ref"));
        let (t, renewed) = rt.block_on(fresh(&http, t)).unwrap();
        assert!(!renewed, "an opaque token isn't known to have run out");
        let owned = rt.block_on(owned(&http, &t.token)).unwrap();
        let codes: Vec<&str> = owned.iter().map(|p| p.code.as_str()).collect();
        assert_eq!(codes, ["lamp001", "lamp001_patch", "tide002"]);
        assert_eq!(owned[0].translation(), Some(10), "English's list first");
        assert_eq!(owned[2].translation(), None);
        let files = rt.block_on(files(&http, &t.token, 10)).unwrap();
        assert_eq!(files.len(), 4);
        assert_eq!(files[2].kind, Kind::Patch);
        assert_eq!(files[2].label, "18+ Patch (Steam)");
        assert!(files[0].for_os("windows") && !files[0].for_os("linux"));
        assert!(files[3].for_os("linux"), "none said: any");
        let url = rt.block_on(link(&http, &t.token, &files[2])).unwrap();
        assert_eq!(url, "https://dl.example/patch.zip?sig=1");
    }
}
