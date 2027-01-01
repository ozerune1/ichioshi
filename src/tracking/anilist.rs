//! AniList: sign-in (OAuth authorization code), the list, and saving entries,
//! through its GraphQL API.

use std::collections::HashMap;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::queue::{Fields, Kept};
use super::{About, Endpoints, Entry, Listing, Service, SignedOut, SiteError, Status, callback};
use crate::media::MediaKind;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct User {
    pub id: u64,
    pub name: String,
}

pub struct SignedIn {
    pub token: String,
    pub expires_at: i64,
    pub user: User,
}

/// Sign in (OAuth's authorization code grant): `open` gets the page to
/// show in the browser; AniList sends the browser back here with a code,
/// which the client's secret turns into a token. (AniList refuses the
/// implicit grant to clients made for it: "unsupported_grant_type".)
pub async fn sign_in(
    http: &reqwest::Client,
    ep: &Endpoints,
    client_id: &str,
    client_secret: &str,
    cancel: &AtomicBool,
    open: impl FnOnce(String),
) -> Result<SignedIn> {
    let listener = callback::listen(ep.port).await?;
    let redirect = format!("http://127.0.0.1:{}/anilist", listener.local_addr()?.port());
    let url = url::Url::parse_with_params(
        &ep.anilist_auth,
        &[
            ("client_id", client_id),
            ("redirect_uri", &redirect),
            ("response_type", "code"),
        ],
    )?;
    open(url.to_string());
    let started = Instant::now();
    let code = loop {
        let (stream, req) = callback::next(&listener, cancel, started).await?;
        match (req.method.as_str(), req.path.as_str()) {
            ("GET", "/anilist") if req.query.contains_key("error") => {
                callback::respond(
                    stream,
                    "200 OK",
                    "Sign-in was canceled. You can close this tab.",
                    None,
                )
                .await;
                let why = req
                    .query
                    .get("error_description")
                    .or(req.query.get("error"))
                    .cloned()
                    .unwrap_or_default();
                bail!("AniList sign-in didn't complete ({why})");
            }
            ("GET", "/anilist") => match req.query.get("code").filter(|c| !c.is_empty()) {
                Some(code) => {
                    callback::respond(stream, "200 OK", callback::DONE, None).await;
                    break code.clone();
                }
                None => {
                    callback::respond(
                        stream,
                        "400 Bad Request",
                        "AniList didn't send a sign-in code. Start again from the app.",
                        None,
                    )
                    .await
                }
            },
            _ => callback::respond(stream, "404 Not Found", "Not found.", None).await,
        }
    };
    let resp = http
        .post(&ep.anilist_token)
        .header("Accept", "application/json")
        .json(&json!({
            "grant_type": "authorization_code",
            "client_id": client_id,
            "client_secret": client_secret,
            "redirect_uri": redirect,
            "code": code,
        }))
        .send()
        .await
        .context("couldn't reach AniList")?;
    let status = resp.status();
    let body: Value = resp
        .json()
        .await
        .with_context(|| format!("unexpected response from AniList (HTTP {status})"))?;
    let Some(token) = body["access_token"].as_str().filter(|t| !t.is_empty()) else {
        let why = ["hint", "message", "error"]
            .iter()
            .find_map(|k| body[*k].as_str())
            .unwrap_or("no token");
        bail!("AniList refused the sign-in ({why}); check the client ID and secret");
    };
    let token = token.to_owned();
    let expires_in = body["expires_in"].as_i64().unwrap_or(31_536_000);
    let session = Session::new(http.clone(), ep.anilist_api.clone(), token.clone(), 0);
    let user = session.viewer().await?;
    Ok(SignedIn {
        token,
        expires_at: chrono::Utc::now().timestamp() + expires_in,
        user,
    })
}

fn status_from(s: &str) -> Option<Status> {
    Some(match s {
        "CURRENT" => Status::Watching,
        "PLANNING" => Status::Planning,
        "COMPLETED" => Status::Completed,
        "REPEATING" => Status::Rewatching,
        "PAUSED" => Status::Paused,
        "DROPPED" => Status::Dropped,
        _ => return None,
    })
}

fn status_name(s: Status) -> &'static str {
    match s {
        Status::Watching => "CURRENT",
        Status::Planning => "PLANNING",
        Status::Completed => "COMPLETED",
        Status::Rewatching => "REPEATING",
        Status::Paused => "PAUSED",
        Status::Dropped => "DROPPED",
    }
}

/// A date as AniList has it, which may be only a part of one.
#[derive(Deserialize)]
struct Fuzzy {
    year: Option<i32>,
    month: Option<u32>,
    day: Option<u32>,
}

impl Fuzzy {
    /// "2027-01-31", "2027-01" or "2027" (a year it hasn't got is 0000:
    /// there's a date, if not a whole one).
    fn text(&self) -> Option<String> {
        let (y, m) = (self.year.unwrap_or(0), self.month.unwrap_or(0));
        match (self.year, self.month, self.day) {
            (None, None, None) => None,
            (_, _, Some(d)) => Some(format!("{y:04}-{m:02}-{d:02}")),
            (_, Some(m), None) => Some(format!("{y:04}-{m:02}")),
            (Some(y), None, None) => Some(format!("{y:04}")),
        }
    }
}

/// A day as AniList takes it (none: cleared).
fn fuzzy(day: Option<&str>) -> Value {
    let mut parts = day
        .unwrap_or_default()
        .split('-')
        .map(|p| p.parse::<u32>().ok());
    let mut next = || parts.next().flatten().filter(|n| *n > 0);
    json!({ "year": next(), "month": next(), "day": next() })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawEntry {
    media_id: Option<u64>,
    status: Option<String>,
    #[serde(default)]
    progress: Option<u32>,
    #[serde(default)]
    score: Option<f32>,
    #[serde(default)]
    progress_volumes: Option<u32>,
    #[serde(default)]
    started_at: Option<Fuzzy>,
    #[serde(default)]
    completed_at: Option<Fuzzy>,
    #[serde(default)]
    notes: Option<String>,
}

impl RawEntry {
    fn entry(&self) -> Option<Entry> {
        Some(Entry {
            status: status_from(self.status.as_deref()?)?,
            score: self.score.unwrap_or(0.0),
            progress: self.progress.unwrap_or(0),
            volumes: self.progress_volumes.unwrap_or(0),
            started: self.started_at.as_ref().and_then(Fuzzy::text),
            finished: self.completed_at.as_ref().and_then(Fuzzy::text),
            notes: self.notes.clone().unwrap_or_default(),
        })
    }
}

/// A signed-in AniList account.
pub struct Session {
    http: reqwest::Client,
    api: String,
    token: String,
    pub user_id: u64,
}

impl Session {
    pub fn new(http: reqwest::Client, api: String, token: String, user_id: u64) -> Self {
        Self {
            http,
            api,
            token,
            user_id,
        }
    }

    async fn graphql<T: DeserializeOwned>(&self, query: &str, variables: Value) -> Result<T> {
        graphql(&self.http, &self.api, Some(&self.token), query, variables).await
    }

    /// Comment on a forum thread (replying to a comment, if `parent`): the
    /// new comment's ID.
    pub async fn comment(&self, thread: u64, parent: Option<u64>, text: &str) -> Result<u64> {
        let v: Value = self
            .graphql(
                "mutation ($thread: Int, $parent: Int, $comment: String) { \
                 SaveThreadComment(threadId: $thread, parentCommentId: $parent, \
                 comment: $comment) { id } }",
                json!({ "thread": thread, "parent": parent, "comment": text }),
            )
            .await?;
        v["SaveThreadComment"]["id"]
            .as_u64()
            .context("AniList didn't confirm the change")
    }

    pub async fn viewer(&self) -> Result<User> {
        #[derive(Deserialize)]
        struct Data {
            #[serde(rename = "Viewer")]
            viewer: User,
        }
        let d: Data = self
            .graphql("query { Viewer { id name } }", json!({}))
            .await?;
        Ok(d.viewer)
    }

    /// The whole anime (or manga) list, by AniList ID, and what's on it.
    pub async fn list(&self, kind: MediaKind) -> Result<Listing> {
        const QUERY: &str = "query ($user: Int, $chunk: Int, $type: MediaType) { MediaListCollection(userId: $user, type: $type, chunk: $chunk, perChunk: 500) \
            { hasNextChunk lists { entries { mediaId status progress progressVolumes score(format: POINT_10_DECIMAL) \
            startedAt { year month day } completedAt { year month day } notes \
            media { idMal isAdult episodes chapters title { romaji english } } } } } }";
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Collection {
            #[serde(default)]
            has_next_chunk: bool,
            #[serde(default)]
            lists: Vec<List>,
        }
        #[derive(Deserialize)]
        struct List {
            #[serde(default)]
            entries: Vec<Item>,
        }
        #[derive(Deserialize)]
        struct Item {
            #[serde(flatten)]
            entry: RawEntry,
            media: Option<Media>,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Media {
            id_mal: Option<u64>,
            #[serde(default)]
            is_adult: Option<bool>,
            episodes: Option<u32>,
            chapters: Option<u32>,
            title: Option<Title>,
        }
        #[derive(Deserialize)]
        struct Title {
            romaji: Option<String>,
            english: Option<String>,
        }
        #[derive(Deserialize)]
        struct Data {
            #[serde(rename = "MediaListCollection")]
            collection: Collection,
        }
        let mut out = Listing::default();
        for chunk in 1..=200 {
            let d: Data = crate::net::retrying(|| {
                self.graphql(
                    QUERY,
                    json!({"user": self.user_id, "chunk": chunk, "type": kind.anilist_type()}),
                )
            })
            .await?;
            for item in d.collection.lists.into_iter().flat_map(|l| l.entries) {
                let (Some(id), Some(entry)) = (item.entry.media_id, item.entry.entry()) else {
                    continue;
                };
                out.entries.insert(id, entry);
                if let Some(m) = item.media {
                    let title = m.title.and_then(|t| t.english.or(t.romaji));
                    out.about.insert(
                        id,
                        About {
                            title: title.unwrap_or_default(),
                            episodes: m.episodes.or(m.chapters),
                            mal: m.id_mal,
                            adult: m.is_adult.unwrap_or(false),
                        },
                    );
                }
            }
            if !d.collection.has_next_chunk {
                break;
            }
        }
        Ok(out)
    }

    /// Save what changed of an entry (adding the title to the list if it
    /// isn't on it): the entry as AniList has it now.
    pub async fn save(&self, kind: MediaKind, media_id: u64, f: &Fields) -> Result<Entry> {
        // (Variables left out are left as they are.)
        const MUTATION: &str = "mutation ($media: Int, $status: MediaListStatus, $score: Int, $progress: Int, \
            $volumes: Int, $started: FuzzyDateInput, $completed: FuzzyDateInput, \
            $notes: String) { SaveMediaListEntry(mediaId: $media, status: $status, scoreRaw: $score, \
            progress: $progress, progressVolumes: $volumes, startedAt: $started, completedAt: $completed, notes: $notes) \
            { mediaId status progress progressVolumes score(format: POINT_10_DECIMAL) \
            startedAt { year month day } completedAt { year month day } notes } }";
        #[derive(Deserialize)]
        struct Data {
            #[serde(rename = "SaveMediaListEntry")]
            saved: RawEntry,
        }
        let mut vars = json!({ "media": media_id });
        if let Some(s) = f.status {
            vars["status"] = json!(status_name(s));
        }
        if let Some(s) = f.score {
            vars["score"] = json!((s * 10.0).round() as i64);
        }
        if let Some(n) = f.progress {
            vars["progress"] = json!(n);
        }
        if let Some(n) = f.volumes {
            vars["volumes"] = json!(n);
        }
        if let Some(d) = &f.started {
            vars["started"] = fuzzy(d.as_deref());
        }
        if let Some(d) = &f.finished {
            vars["completed"] = fuzzy(d.as_deref());
        }
        if let Some(n) = &f.notes {
            vars["notes"] = json!(n);
        }
        let d: Data = self.graphql(MUTATION, vars).await?;
        let entry = d
            .saved
            .entry()
            .ok_or_else(|| anyhow!("AniList didn't confirm the change"))?;
        match f.missed(&entry, kind) {
            Some(says) => Err(Kept {
                service: Service::AniList,
                entry,
                says,
            }
            .into()),
            None => Ok(entry),
        }
    }

    /// Take a title off the list (fine if it isn't on it).
    pub async fn remove(&self, media_id: u64) -> Result<()> {
        #[derive(Deserialize)]
        struct Id {
            id: u64,
        }
        #[derive(Deserialize)]
        struct Found {
            #[serde(rename = "MediaList")]
            entry: Option<Id>,
        }
        #[derive(Deserialize)]
        struct Deleted {
            deleted: Option<bool>,
        }
        #[derive(Deserialize)]
        struct Done {
            #[serde(rename = "DeleteMediaListEntry")]
            done: Option<Deleted>,
        }
        // Entries are deleted by their own ID, not the title's.
        let found: Result<Found> = self
            .graphql(
                "query ($user: Int, $media: Int) { MediaList(userId: $user, mediaId: $media) { id } }",
                json!({"user": self.user_id, "media": media_id}),
            )
            .await;
        let id = match found {
            Ok(Found { entry: Some(e) }) => e.id,
            Ok(Found { entry: None }) => return Ok(()),
            Err(e) if not_found(&e) => return Ok(()),
            Err(e) => return Err(e),
        };
        let done: Result<Done> = self
            .graphql(
                "mutation ($id: Int) { DeleteMediaListEntry(id: $id) { deleted } }",
                json!({ "id": id }),
            )
            .await;
        match done {
            Ok(d) if d.done.as_ref().and_then(|d| d.deleted) == Some(true) => Ok(()),
            Ok(_) => Err(anyhow!("AniList didn't confirm the change")),
            Err(e) if not_found(&e) => Ok(()),
            Err(e) => Err(e),
        }
    }
}

fn not_found(e: &anyhow::Error) -> bool {
    e.downcast_ref::<SiteError>()
        .is_some_and(|e| e.status == 404)
}

/// MyAnimeList's IDs for AniList's (no sign-in needed).
pub async fn mal_ids(http: &reqwest::Client, api: &str, ids: &[u64]) -> Result<HashMap<u64, u64>> {
    // (Anime and manga alike: AniList's IDs are one numbering.)
    const QUERY: &str =
        "query ($ids: [Int]) { Page(perPage: 50) { media(id_in: $ids) { id idMal } } }";
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Media {
        id: u64,
        id_mal: Option<u64>,
    }
    #[derive(Deserialize)]
    struct Page {
        media: Vec<Media>,
    }
    #[derive(Deserialize)]
    struct Data {
        #[serde(rename = "Page")]
        page: Page,
    }
    let mut out = HashMap::new();
    for chunk in ids.chunks(50) {
        let d: Data = graphql(http, api, None, QUERY, json!({ "ids": chunk })).await?;
        out.extend(
            d.page
                .media
                .into_iter()
                .filter_map(|m| Some((m.id, m.id_mal?))),
        );
    }
    Ok(out)
}

async fn graphql<T: DeserializeOwned>(
    http: &reqwest::Client,
    api: &str,
    token: Option<&str>,
    query: &str,
    variables: Value,
) -> Result<T> {
    let mut req = http
        .post(api)
        .header("Accept", "application/json")
        .json(&crate::seadex::anilist_body(query, variables));
    if let Some(t) = token {
        req = req.bearer_auth(t);
    }
    let resp = req.send().await.context("couldn't reach AniList")?;
    let status = resp.status();
    let failed = |said: String, wait| SiteError {
        service: Service::AniList,
        status: status.as_u16(),
        said,
        wait,
    };
    let wait = resp
        .headers()
        .get("retry-after")
        .and_then(|v| v.to_str().ok()?.parse().ok())
        .map(Duration::from_secs);
    if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
        return Err(failed(String::new(), Some(wait.unwrap_or(Duration::from_secs(60)))).into());
    }
    let body: Value = match resp.json().await {
        Ok(b) => b,
        Err(_) if !status.is_success() => return Err(failed(String::new(), wait).into()),
        Err(e) => return Err(e).context("unexpected response from AniList"),
    };
    let errors: Vec<&str> = body
        .get("errors")
        .and_then(Value::as_array)
        .map(|e| {
            e.iter()
                .filter_map(|e| e.get("message")?.as_str())
                .collect()
        })
        .unwrap_or_default();
    let auth = errors.iter().any(|m| {
        let m = m.to_ascii_lowercase();
        m.contains("invalid token") || m.contains("unauthorized")
    });
    if status == reqwest::StatusCode::UNAUTHORIZED || (token.is_some() && auth) {
        return Err(SignedOut.into());
    }
    if !errors.is_empty() || !status.is_success() {
        return Err(failed(errors.join("; "), wait).into());
    }
    serde_json::from_value(body.get("data").cloned().unwrap_or(Value::Null))
        .context("unexpected response from AniList")
}
