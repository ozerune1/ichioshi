//! MyAnimeList: sign-in (OAuth with PKCE, which MyAnimeList only does
//! "plain"), the list, and saving entries, through its v2 API.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};

use super::queue::{Fields, Kept};
use super::{Endpoints, Entry, Listing, Service, SignedOut, SiteError, Status, callback};
use crate::media::MediaKind;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tokens {
    pub access: String,
    pub refresh: String,
    /// Unix time.
    pub expires_at: i64,
}

#[derive(Deserialize)]
struct TokenReply {
    access_token: String,
    refresh_token: String,
    #[serde(default = "month")]
    expires_in: i64,
}

fn month() -> i64 {
    31 * 24 * 3600
}

fn random(bytes: usize) -> Result<String> {
    let mut buf = vec![0u8; bytes];
    ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut buf)
        .map_err(|_| anyhow!("no secure randomness available"))?;
    Ok(URL_SAFE_NO_PAD.encode(buf))
}

/// Sign in: `open` gets the page to show in the browser; then wait for
/// MyAnimeList to send it back here with a code, and swap that for tokens.
/// Returns them and the user's name.
pub async fn sign_in(
    http: &reqwest::Client,
    ep: &Endpoints,
    client_id: &str,
    client_secret: &str,
    cancel: &AtomicBool,
    open: impl FnOnce(String),
) -> Result<(Tokens, String)> {
    let listener = callback::listen(ep.port).await?;
    let redirect = format!("http://127.0.0.1:{}/mal", listener.local_addr()?.port());
    // Plain PKCE: the challenge is the verifier (43–128 URL-safe characters).
    let verifier = random(48)?;
    let state = random(16)?;
    let url = url::Url::parse_with_params(
        &ep.mal_auth,
        &[
            ("response_type", "code"),
            ("client_id", client_id),
            ("code_challenge", &verifier),
            ("code_challenge_method", "plain"),
            ("state", &state),
            ("redirect_uri", &redirect),
        ],
    )?;
    open(url.to_string());
    let started = Instant::now();
    let code = loop {
        let (stream, req) = callback::next(&listener, cancel, started).await?;
        if req.path != "/mal" {
            callback::respond(stream, "404 Not Found", "Not found.", None).await;
            continue;
        }
        if req.query.get("state") != Some(&state) {
            callback::respond(
                stream,
                "400 Bad Request",
                "This sign-in doesn't match the app's. Start again from the app.",
                None,
            )
            .await;
            continue;
        }
        if let Some(error) = req.query.get("error") {
            callback::respond(
                stream,
                "200 OK",
                "Sign-in was canceled. You can close this tab.",
                None,
            )
            .await;
            bail!("MyAnimeList sign-in didn't complete ({error})");
        }
        match req.query.get("code") {
            Some(code) => {
                callback::respond(stream, "200 OK", callback::DONE, None).await;
                break code.clone();
            }
            None => callback::respond(stream, "400 Bad Request", "No sign-in code.", None).await,
        }
    };
    let mut form = vec![
        ("client_id", client_id),
        ("grant_type", "authorization_code"),
        ("code", &code),
        ("redirect_uri", &redirect),
        ("code_verifier", &verifier),
    ];
    if !client_secret.is_empty() {
        form.push(("client_secret", client_secret));
    }
    let tokens = token_request(http, &ep.mal_token, &form).await?;
    let session = Session::new(
        http.clone(),
        ep.clone(),
        client_id.into(),
        client_secret.into(),
        tokens.clone(),
    );
    let name = session.me().await?;
    Ok((tokens, name))
}

/// What an error's body says: MyAnimeList's `message` (or `error`), if it's
/// one of its own, not a page for a browser.
fn said(body: &str) -> String {
    let v: serde_json::Value = serde_json::from_str(body).unwrap_or_default();
    ["message", "error"]
        .iter()
        .filter_map(|k| v[k].as_str())
        .find(|s| !s.trim().is_empty())
        .unwrap_or_default()
        .chars()
        .take(200)
        .collect()
}

async fn refused(resp: reqwest::Response) -> SiteError {
    let status = resp.status().as_u16();
    let wait = resp
        .headers()
        .get("retry-after")
        .and_then(|v| v.to_str().ok()?.parse().ok())
        .map(Duration::from_secs);
    SiteError {
        service: Service::Mal,
        status,
        said: said(&resp.text().await.unwrap_or_default()),
        wait,
    }
}

async fn token_request(http: &reqwest::Client, url: &str, form: &[(&str, &str)]) -> Result<Tokens> {
    let resp = http
        .post(url)
        .form(form)
        .send()
        .await
        .context("couldn't reach MyAnimeList")?;
    let status = resp.status();
    if !status.is_success() {
        let text = resp.text().await.unwrap_or_default();
        if text.contains("invalid_grant") || status == reqwest::StatusCode::UNAUTHORIZED {
            return Err(SignedOut.into());
        }
        return Err(SiteError {
            service: Service::Mal,
            status: status.as_u16(),
            said: said(&text),
            wait: None,
        }
        .into());
    }
    let r: TokenReply = resp
        .json()
        .await
        .context("unexpected response from MyAnimeList")?;
    Ok(Tokens {
        access: r.access_token,
        refresh: r.refresh_token,
        expires_at: chrono::Utc::now().timestamp() + r.expires_in,
    })
}

fn status_from(s: &str, rewatching: bool) -> Option<Status> {
    Some(match s {
        "watching" | "reading" => Status::Watching,
        "plan_to_watch" | "plan_to_read" => Status::Planning,
        "completed" if rewatching => Status::Rewatching,
        "completed" => Status::Completed,
        "on_hold" => Status::Paused,
        "dropped" => Status::Dropped,
        _ => return None,
    })
}

fn status_name(s: Status, kind: MediaKind) -> &'static str {
    let manga = kind.is_book();
    match s {
        Status::Watching if manga => "reading",
        Status::Planning if manga => "plan_to_read",
        Status::Watching => "watching",
        Status::Planning => "plan_to_watch",
        // MyAnimeList: rewatching is "completed", rewatching.
        Status::Completed | Status::Rewatching => "completed",
        Status::Paused => "on_hold",
        Status::Dropped => "dropped",
    }
}

/// What's asked for of an entry beyond what comes anyway.
const MORE: &str = "start_date,finish_date,comments";

/// An entry as MyAnimeList says it (an anime's, or a manga's: chapters
/// read, and rereading).
#[derive(Deserialize)]
struct ListStatus {
    status: Option<String>,
    #[serde(default)]
    score: u32,
    #[serde(default)]
    num_episodes_watched: u32,
    #[serde(default)]
    is_rewatching: bool,
    #[serde(default)]
    num_chapters_read: u32,
    #[serde(default)]
    num_volumes_read: u32,
    #[serde(default)]
    is_rereading: bool,
    /// "2027-01-31", "2027-01" or "2027".
    #[serde(default)]
    start_date: Option<String>,
    #[serde(default)]
    finish_date: Option<String>,
    /// Your notes ("" without any; none: it didn't say).
    #[serde(default)]
    comments: Option<String>,
}

impl ListStatus {
    fn entry(&self) -> Option<Entry> {
        let day = |d: &Option<String>| d.clone().filter(|d| !d.is_empty());
        Some(Entry {
            status: status_from(
                self.status.as_deref()?,
                self.is_rewatching || self.is_rereading,
            )?,
            score: self.score as f32,
            progress: self.num_episodes_watched.max(self.num_chapters_read),
            volumes: self.num_volumes_read,
            started: day(&self.start_date),
            finished: day(&self.finish_date),
            notes: self.comments.clone().unwrap_or_default(),
        })
    }
}

/// A signed-in MyAnimeList account; tokens are refreshed as needed.
pub struct Session {
    http: reqwest::Client,
    ep: Endpoints,
    client_id: String,
    client_secret: String,
    tokens: tokio::sync::Mutex<Tokens>,
    refreshed: AtomicBool,
}

impl Session {
    pub fn new(
        http: reqwest::Client,
        ep: Endpoints,
        client_id: String,
        client_secret: String,
        tokens: Tokens,
    ) -> Self {
        Self {
            http,
            ep,
            client_id,
            client_secret,
            tokens: tokio::sync::Mutex::new(tokens),
            refreshed: AtomicBool::new(false),
        }
    }

    /// New tokens, once, after a refresh (to save).
    pub fn take_refreshed(&self) -> Option<Tokens> {
        if !self.refreshed.load(Ordering::Relaxed) {
            return None;
        }
        let tokens = self.tokens.try_lock().ok()?;
        self.refreshed.store(false, Ordering::Relaxed);
        Some(tokens.clone())
    }

    async fn refresh(&self, tokens: &mut Tokens) -> Result<()> {
        let mut form = vec![
            ("client_id", self.client_id.as_str()),
            ("grant_type", "refresh_token"),
            ("refresh_token", tokens.refresh.as_str()),
        ];
        if !self.client_secret.is_empty() {
            form.push(("client_secret", &self.client_secret));
        }
        *tokens = token_request(&self.http, &self.ep.mal_token, &form).await?;
        self.refreshed.store(true, Ordering::Relaxed);
        Ok(())
    }

    /// Send a request with the access token (refreshed first if it's about
    /// to run out, and once more if it's refused).
    async fn send(
        &self,
        build: impl Fn(&str) -> reqwest::RequestBuilder,
    ) -> Result<reqwest::Response> {
        let mut tokens = self.tokens.lock().await;
        let left = tokens.expires_at - chrono::Utc::now().timestamp();
        if left < 24 * 3600
            && let Err(e) = self.refresh(&mut tokens).await
        {
            // (Still good for now: refreshed another time.)
            if left < 60 {
                return Err(e);
            }
            tracing::warn!("refreshing MyAnimeList's sign-in: {e:#}");
        }
        let resp = build(&tokens.access)
            .send()
            .await
            .context("couldn't reach MyAnimeList")?;
        if resp.status() != reqwest::StatusCode::UNAUTHORIZED {
            return Ok(resp);
        }
        self.refresh(&mut tokens).await?;
        let resp = build(&tokens.access)
            .send()
            .await
            .context("couldn't reach MyAnimeList")?;
        if resp.status() == reqwest::StatusCode::UNAUTHORIZED {
            return Err(SignedOut.into());
        }
        Ok(resp)
    }

    async fn json<T: serde::de::DeserializeOwned>(resp: reqwest::Response) -> Result<T> {
        let status = resp.status();
        if !status.is_success() {
            return Err(refused(resp).await.into());
        }
        resp.json()
            .await
            .context("unexpected response from MyAnimeList")
    }

    /// The user's name.
    pub async fn me(&self) -> Result<String> {
        #[derive(Deserialize)]
        struct Me {
            name: String,
        }
        let url = format!("{}/users/@me", self.ep.mal_api);
        let me: Me = Self::json(self.send(|t| self.http.get(&url).bearer_auth(t)).await?).await?;
        Ok(me.name)
    }

    /// The whole anime (or manga) list, by MyAnimeList ID (anime and manga
    /// are numbered apart: the same number can be both).
    pub async fn list(&self, kind: MediaKind) -> Result<Listing> {
        #[derive(Deserialize)]
        struct Node {
            id: u64,
        }
        #[derive(Deserialize)]
        struct Item {
            node: Node,
            list_status: ListStatus,
        }
        #[derive(Deserialize, Default)]
        struct Paging {
            next: Option<String>,
        }
        #[derive(Deserialize)]
        struct Page {
            data: Vec<Item>,
            #[serde(default)]
            paging: Paging,
        }
        let mut out = Listing::default();
        let mut next = Some(format!(
            "{}/users/@me/{}list?fields=list_status%7B{MORE}%7D&limit=1000&nsfw=true",
            self.ep.mal_api,
            kind.key()
        ));
        let mut pages = 0;
        while let Some(url) = next.take() {
            pages += 1;
            if pages > 100 {
                break;
            }
            let page: Page = crate::net::retrying(|| async {
                Self::json(self.send(|t| self.http.get(&url).bearer_auth(t)).await?).await
            })
            .await?;
            for item in page.data {
                if let Some(entry) = item.list_status.entry() {
                    out.entries.insert(item.node.id, entry);
                }
            }
            next = page.paging.next;
        }
        Ok(out)
    }

    /// Save what changed of an entry (adding the anime, or manga, to the
    /// list if it isn't on it): the entry as MyAnimeList has it now.
    pub async fn save(&self, kind: MediaKind, mal_id: u64, f: &Fields) -> Result<Entry> {
        let entry = self.save_fields(kind, mal_id, f).await?;
        // A date that's still to come is ignored, and a day starts there
        // after it does for most of the world: then it's the day it is
        // there that's saved.
        let there = (chrono::Utc::now() - chrono::TimeDelta::hours(8)).date_naive();
        let early = |asked: &Option<Option<String>>, has: &Option<String>| {
            has.is_none()
                && (asked.as_ref().and_then(Option::as_ref))
                    .and_then(|d| d.parse::<chrono::NaiveDate>().ok())
                    .is_some_and(|d| d > there)
        };
        if !early(&f.started, &entry.started) && !early(&f.finished, &entry.finished) {
            return Ok(entry);
        }
        // (The rest is saved, whatever comes of this.)
        let Ok((Some(now), _)) = self.entry(kind, mal_id).await else {
            return Ok(entry);
        };
        let day = |is: bool| is.then(|| Some(there.to_string()));
        let again = Fields {
            started: day(early(&f.started, &now.started)),
            finished: day(early(&f.finished, &now.finished)),
            ..Default::default()
        };
        if !again.any() {
            return Ok(now);
        }
        match self.save_fields(kind, mal_id, &again).await {
            Ok(e) => Ok(e),
            Err(e) => {
                tracing::warn!("saving a date on MyAnimeList: {e:#}");
                Ok(now)
            }
        }
    }

    async fn save_fields(&self, kind: MediaKind, mal_id: u64, f: &Fields) -> Result<Entry> {
        let url = self.entry_url(kind, mal_id);
        let (again_field, progress_field) = if kind.is_book() {
            ("is_rereading", "num_chapters_read")
        } else {
            ("is_rewatching", "num_watched_episodes")
        };
        // (What's left out is left as it is.)
        let mut form: Vec<(&str, String)> = Vec::new();
        if let Some(s) = f.status {
            form.push(("status", status_name(s, kind).to_owned()));
            form.push((again_field, (s == Status::Rewatching).to_string()));
        }
        if let Some(s) = f.score {
            form.push(("score", (s.round() as u32).min(10).to_string()));
        }
        if let Some(n) = f.progress {
            form.push((progress_field, n.to_string()));
        }
        if let Some(n) = f.volumes {
            form.push(("num_volumes_read", n.to_string()));
        }
        // (An empty one clears it.)
        if let Some(d) = &f.started {
            form.push(("start_date", d.clone().unwrap_or_default()));
        }
        if let Some(d) = &f.finished {
            form.push(("finish_date", d.clone().unwrap_or_default()));
        }
        if let Some(n) = &f.notes {
            form.push(("comments", n.clone()));
        }
        let saved: ListStatus = Self::json(
            self.send(|t| self.http.patch(&url).bearer_auth(t).form(&form))
                .await?,
        )
        .await?;
        let mut entry = saved.entry();
        // (It didn't say what its note is: read, not taken for gone.)
        if saved.comments.is_none()
            && entry.is_some()
            && let Ok((Some(e), _)) = self.entry(kind, mal_id).await
        {
            entry = Some(e);
        }
        if let Some(e) = &entry
            && f.missed(e, kind).is_none()
        {
            return Ok(e.clone());
        }
        // Not what was asked for: what's on the list, then? (And whether
        // it's only that MyAnimeList counts fewer episodes.)
        let (entry, total) = match self.entry(kind, mal_id).await {
            Ok((Some(e), total)) => (e, total),
            read => match entry {
                Some(e) => (e, None),
                None => {
                    read?;
                    return Err(anyhow!("MyAnimeList didn't confirm the change"));
                }
            },
        };
        let f = Fields {
            progress: f.progress.map(|p| p.min(total.unwrap_or(p))),
            ..f.clone()
        };
        match f.missed(&entry, kind) {
            Some(says) => Err(Kept {
                service: Service::Mal,
                entry,
                says,
            }
            .into()),
            None => Ok(entry),
        }
    }

    /// An entry as it is on the list now (none: it isn't on it), and how
    /// many episodes (or chapters) MyAnimeList counts.
    async fn entry(&self, kind: MediaKind, mal_id: u64) -> Result<(Option<Entry>, Option<u32>)> {
        #[derive(Deserialize)]
        struct Title {
            my_list_status: Option<ListStatus>,
            #[serde(default)]
            num_episodes: u32,
            #[serde(default)]
            num_chapters: u32,
        }
        let count = if kind.is_book() {
            "num_chapters"
        } else {
            "num_episodes"
        };
        let url = format!(
            "{}/{}/{mal_id}?fields=my_list_status%7B{MORE}%7D,{count}",
            self.ep.mal_api,
            kind.key()
        );
        let t: Title = Self::json(self.send(|t| self.http.get(&url).bearer_auth(t)).await?).await?;
        let total = t.num_episodes.max(t.num_chapters);
        Ok((
            t.my_list_status.and_then(|s| s.entry()),
            (total > 0).then_some(total),
        ))
    }

    /// Take a title off the list (fine if it isn't on it).
    pub async fn remove(&self, kind: MediaKind, mal_id: u64) -> Result<()> {
        let url = self.entry_url(kind, mal_id);
        let resp = self.send(|t| self.http.delete(&url).bearer_auth(t)).await?;
        if resp.status().is_success() || resp.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(());
        }
        Err(refused(resp).await.into())
    }

    fn entry_url(&self, kind: MediaKind, mal_id: u64) -> String {
        format!("{}/{}/{mal_id}/my_list_status", self.ep.mal_api, kind.key())
    }
}
