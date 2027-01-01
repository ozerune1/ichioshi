use std::collections::HashMap;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use super::queue::{Fields, Kept};
use super::*;
use crate::media::MediaKind;
use crate::mock_http::{Req, mock, reply};

fn endpoints(server: &str) -> Endpoints {
    Endpoints {
        anilist_auth: format!("{server}/anilist/authorize"),
        anilist_token: format!("{server}/anilist/token"),
        anilist_api: format!("{server}/graphql"),
        mal_auth: format!("{server}/mal/authorize"),
        mal_token: format!("{server}/mal/token"),
        mal_api: format!("{server}/mal/api"),
        port: 0,
    }
}

fn query_of(url: &str) -> HashMap<String, String> {
    url::Url::parse(url)
        .unwrap()
        .query_pairs()
        .into_owned()
        .collect()
}

#[test]
fn changes_entries() {
    let watching = Entry {
        status: Status::Watching,
        score: 0.0,
        progress: 3,
        ..Default::default()
    };
    let done = Change::Status(Status::Completed)
        .apply(Some(&watching), Some(12))
        .unwrap();
    assert_eq!(
        done,
        Entry {
            status: Status::Completed,
            score: 0.0,
            progress: 12,
            ..Default::default()
        }
    );
    assert_eq!(
        Change::Progress(40)
            .apply(Some(&watching), Some(12))
            .unwrap()
            .progress,
        12
    );
    assert_eq!(
        Change::Progress(40).apply(Some(&watching), None).unwrap(),
        Entry {
            progress: 40,
            ..watching.clone()
        }
    );
    // Counted up to the last episode: completed, as on both sites.
    let last = Change::Progress(12).apply(Some(&watching), Some(12));
    assert_eq!(last.unwrap().status, Status::Completed);
    // (Counting down from it isn't finishing it.)
    let back = Change::Progress(11).apply(Some(&done), Some(12)).unwrap();
    assert_eq!((back.status, back.progress), (Status::Completed, 11));
    assert_eq!(Change::Remove.apply(Some(&watching), Some(12)), None);
    let scored = Change::Score(7.5).apply(Some(&watching), None).unwrap();
    assert_eq!(scored.score, 7.5);
    let new = Change::Status(Status::Planning)
        .apply(None, Some(12))
        .unwrap();
    assert_eq!(
        new,
        Entry {
            status: Status::Planning,
            score: 0.0,
            progress: 0,
            ..Default::default()
        }
    );
    assert_eq!(
        (score_text(0.0), score_text(8.0), score_text(7.5)),
        ("–".into(), "8".into(), "7.5".into())
    );
}

#[test]
fn watched_episodes_move_entries_along() {
    let e = |status, score, progress| Entry {
        status,
        score,
        progress,
        ..Default::default()
    };
    let watched =
        |entry: Option<Entry>, n, total| Change::Watched(n).apply(entry.as_ref(), total).unwrap();
    use Status::*;
    // Plan to watch, on hold or dropped: watching now; the score stays.
    assert_eq!(
        watched(Some(e(Planning, 8.0, 0)), 1, Some(12)),
        e(Watching, 8.0, 1)
    );
    assert_eq!(
        watched(Some(e(Paused, 0.0, 4)), 5, Some(12)),
        e(Watching, 0.0, 5)
    );
    assert_eq!(
        watched(Some(e(Dropped, 3.0, 2)), 3, None),
        e(Watching, 3.0, 3)
    );
    // Never back (an old episode again changes nothing).
    assert_eq!(
        watched(Some(e(Watching, 7.0, 6)), 2, Some(12)),
        e(Watching, 7.0, 6)
    );
    assert_eq!(
        watched(Some(e(Completed, 9.0, 12)), 3, Some(12)),
        e(Completed, 9.0, 12)
    );
    // The last episode completes it, rewatching too.
    assert_eq!(
        watched(Some(e(Watching, 8.0, 11)), 12, Some(12)),
        e(Completed, 8.0, 12)
    );
    assert_eq!(
        watched(Some(e(Rewatching, 8.0, 5)), 12, Some(12)),
        e(Completed, 8.0, 12)
    );
    // The last one was watched before it was known to be the last.
    assert_eq!(
        watched(Some(e(Watching, 8.0, 12)), 12, Some(12)),
        e(Completed, 8.0, 12)
    );
    // Not on the list: added, watching.
    assert_eq!(watched(None, 1, Some(12)), e(Watching, 0.0, 1));
    assert_eq!(watched(None, 1, Some(1)), e(Completed, 0.0, 1));
}

/// A browser signing in: AniList sends it back with a code.
async fn anilist_browser(url: String, code: &str) {
    let q = query_of(&url);
    assert_eq!(q["response_type"], "code");
    assert_eq!(q["client_id"], "1234");
    let resp = reqwest::get(format!("{}?code={code}", q["redirect_uri"]))
        .await
        .unwrap();
    assert!(resp.status().is_success());
}

#[tokio::test]
async fn anilist_signs_in_reads_and_saves() {
    let seen: Arc<Mutex<Vec<Value>>> = Arc::default();
    let log = seen.clone();
    let server = mock(move |req: &Req| {
        let body: Value = serde_json::from_slice(&req.body).unwrap_or_default();
        // The code, with the client's secret, for a token.
        if req.target == "/anilist/token" {
            assert_eq!(body["grant_type"], "authorization_code");
            assert_eq!(body["client_id"], "1234");
            assert_eq!(body["client_secret"], "s3cret");
            assert!(body["redirect_uri"].as_str().unwrap().starts_with("http://127.0.0.1:"));
            return if body["code"] == "c0de" {
                reply(200, json!({"token_type": "Bearer", "expires_in": 31536000,
                    "access_token": "tok", "refresh_token": "r"}))
            } else {
                reply(400, json!({"error": "invalid_request",
                    "hint": "Authorization code has expired"}))
            };
        }
        let query = body["query"].as_str().unwrap_or("").to_owned();
        let vars = body["variables"].clone();
        log.lock().unwrap().push(body.clone());
        let authed = req.headers.get("authorization").map(String::as_str) == Some("Bearer tok");
        if query.contains("Viewer") {
            return if authed {
                reply(200, json!({"data": {"Viewer": {"id": 77, "name": "jake"}}}))
            } else {
                reply(401, json!({"errors": [{"message": "Invalid token"}], "data": null}))
            };
        }
        if query.contains("MediaListCollection") {
            assert!(authed);
            assert_eq!(vars["user"], 77);
            return match vars["chunk"].as_u64() {
                Some(1) => reply(200, json!({"data": {"MediaListCollection": {"hasNextChunk": true, "lists": [
                    {"entries": [{"mediaId": 1, "status": "CURRENT", "progress": 3, "score": 7.5,
                        "startedAt": {"year": 2026, "month": 12, "day": 5},
                        "completedAt": {"year": null, "month": null, "day": null},
                        "notes": "The bridge!", "media": {
                        "idMal": 52991, "isAdult": false, "episodes": 12, "chapters": null,
                        "title": {"romaji": "Ranpu-dori", "english": "Lamp Street"}}}]}]}}})),
                _ => reply(200, json!({"data": {"MediaListCollection": {"hasNextChunk": false, "lists": [
                    {"entries": [{"mediaId": 2, "status": "COMPLETED", "progress": 12, "score": 9}]},
                    {"entries": [{"mediaId": 3, "status": "REPEATING", "progress": 1, "score": 0}]}]}}})),
            };
        }
        if query.contains("SaveMediaListEntry") {
            assert!(authed);
            let score = vars["score"].as_f64().unwrap() / 10.0;
            return reply(200, json!({"data": {"SaveMediaListEntry": {"mediaId": vars["media"], "status": vars["status"],
                "progress": vars["progress"], "score": score}}}));
        }
        if query.contains("idMal") {
            return reply(200, json!({"data": {"Page": {"media": [{"id": 1, "idMal": 52991}, {"id": 2, "idMal": null}]}}}));
        }
        reply(404, json!({}))
    })
    .await;
    let ep = endpoints(&server);
    let http = reqwest::Client::new();

    // Sign in, the browser handing the token back.
    let cancel = AtomicBool::new(false);
    let (url_tx, url_rx) = tokio::sync::oneshot::channel();
    let browser = tokio::spawn(async move { anilist_browser(url_rx.await.unwrap(), "c0de").await });
    let signed = anilist::sign_in(&http, &ep, "1234", "s3cret", &cancel, move |url| {
        url_tx.send(url).unwrap();
    })
    .await
    .unwrap();
    browser.await.unwrap();
    assert_eq!(
        (
            signed.token.as_str(),
            signed.user.name.as_str(),
            signed.user.id
        ),
        ("tok", "jake", 77)
    );
    assert!(signed.expires_at > chrono::Utc::now().timestamp() + 300 * 24 * 3600);

    // The list, in two chunks.
    let session = anilist::Session::new(http.clone(), ep.anilist_api.clone(), "tok".into(), 77);
    let listing = session.list(MediaKind::Anime).await.unwrap();
    let list = listing.entries;
    assert_eq!(list.len(), 3);
    assert_eq!(
        listing.about[&1],
        About {
            title: "Lamp Street".into(),
            episodes: Some(12),
            mal: Some(52991),
            adult: false,
        }
    );
    assert_eq!(
        list[&1],
        Entry {
            status: Status::Watching,
            score: 7.5,
            progress: 3,
            started: Some("2026-12-05".into()),
            notes: "The bridge!".into(),
            ..Default::default()
        }
    );
    assert_eq!(list[&2].status, Status::Completed);
    assert_eq!(list[&3].status, Status::Rewatching);

    // Saving: the score goes as 0–100.
    let saved = session
        .save(
            MediaKind::Anime,
            1,
            &Fields {
                status: Some(Status::Paused),
                score: Some(8.5),
                progress: Some(4),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(
        saved,
        Entry {
            status: Status::Paused,
            score: 8.5,
            progress: 4,
            ..Default::default()
        }
    );
    let last = seen.lock().unwrap().last().unwrap()["variables"].clone();
    assert_eq!(
        last,
        json!({"media": 1, "status": "PAUSED", "score": 85, "progress": 4})
    );

    // MyAnimeList IDs.
    let ids = anilist::mal_ids(&http, &ep.anilist_api, &[1, 2])
        .await
        .unwrap();
    assert_eq!(ids, HashMap::from([(1, 52991)]));

    // A dead token: signed out.
    let stale = anilist::Session::new(http.clone(), ep.anilist_api.clone(), "old".into(), 77);
    let err = stale.viewer().await.unwrap_err();
    assert!(err.is::<SignedOut>(), "{err:#}");
}

#[tokio::test]
async fn anilist_sign_in_can_be_refused() {
    let ep = endpoints("http://127.0.0.1:9");
    let cancel = AtomicBool::new(false);
    let (url_tx, url_rx) = tokio::sync::oneshot::channel::<String>();
    let browser = tokio::spawn(async move {
        let q = query_of(&url_rx.await.unwrap());
        reqwest::get(format!("{}?error=access_denied", q["redirect_uri"]))
            .await
            .unwrap();
    });
    let result = anilist::sign_in(
        &reqwest::Client::new(),
        &ep,
        "1234",
        "s3cret",
        &cancel,
        move |url| {
            url_tx.send(url).unwrap();
        },
    )
    .await;
    browser.await.unwrap();
    let err = result.err().expect("refused");
    assert!(format!("{err:#}").contains("access_denied"));
}

/// A code AniList won't trade (expired, or the wrong secret): it says why.
#[tokio::test]
async fn anilist_sign_in_reports_a_refused_code() {
    let server = mock(|req: &Req| {
        assert_eq!(req.target, "/anilist/token");
        reply(
            400,
            json!({"error": "invalid_client", "message": "Client authentication failed"}),
        )
    })
    .await;
    let ep = endpoints(&server);
    let cancel = AtomicBool::new(false);
    let (url_tx, url_rx) = tokio::sync::oneshot::channel::<String>();
    let browser = tokio::spawn(async move { anilist_browser(url_rx.await.unwrap(), "c0de").await });
    let result = anilist::sign_in(
        &reqwest::Client::new(),
        &ep,
        "1234",
        "wrong",
        &cancel,
        move |url| {
            url_tx.send(url).unwrap();
        },
    )
    .await;
    browser.await.unwrap();
    let err = format!("{:#}", result.err().expect("refused"));
    assert!(
        err.contains("Client authentication failed") && err.contains("secret"),
        "{err}"
    );
}

#[tokio::test]
async fn mal_signs_in_with_pkce_refreshes_and_saves() {
    let challenge: Arc<Mutex<String>> = Arc::default();
    let seen_challenge = challenge.clone();
    let patches: Arc<Mutex<Vec<HashMap<String, String>>>> = Arc::default();
    let log = patches.clone();
    let server = mock(move |req: &Req| {
        let path = req.target.split('?').next().unwrap().to_owned();
        let auth = req.headers.get("authorization").cloned().unwrap_or_default();
        match (req.method.as_str(), path.as_str()) {
            ("POST", "/mal/token") => {
                let f = req.form();
                assert_eq!(f["client_id"], "abc");
                assert!(!f.contains_key("client_secret"), "no secret for this client");
                match f["grant_type"].as_str() {
                    "authorization_code" => {
                        assert_eq!(f["code"], "c1");
                        assert_eq!(f["code_verifier"], *seen_challenge.lock().unwrap(), "plain PKCE");
                        assert!(f["redirect_uri"].ends_with("/mal"));
                        // Short-lived: refreshed before the next request.
                        reply(200, json!({"token_type": "Bearer", "access_token": "a1", "refresh_token": "r1", "expires_in": 60}))
                    }
                    "refresh_token" if f["refresh_token"] == "r1" => {
                        reply(200, json!({"token_type": "Bearer", "access_token": "a2", "refresh_token": "r2", "expires_in": 2678400}))
                    }
                    _ => reply(400, json!({"error": "invalid_grant"})),
                }
            }
            ("GET", "/mal/api/users/@me") if auth.starts_with("Bearer a") => reply(200, json!({"id": 5, "name": "jake"})),
            ("GET", "/mal/api/users/@me/animelist") => {
                assert_eq!(auth, "Bearer a2");
                let q = req.query();
                if !q.contains_key("offset") {
                    assert_eq!(q["fields"], "list_status{start_date,finish_date,comments}");
                    let next = format!("http://{}/mal/api/users/@me/animelist?offset=1000", req.headers["host"]);
                    reply(200, json!({"data": [{"node": {"id": 52991}, "list_status": {"status": "watching", "score": 8, "num_episodes_watched": 3, "is_rewatching": false, "start_date": "2026-12", "comments": "The lamps"}}],
                        "paging": {"next": next}}))
                } else {
                    reply(200, json!({"data": [{"node": {"id": 1}, "list_status": {"status": "completed", "score": 0, "num_episodes_watched": 26, "is_rewatching": true}}],
                        "paging": {}}))
                }
            }
            ("PATCH", "/mal/api/anime/52991/my_list_status") => {
                let f = req.form();
                log.lock().unwrap().push(f.clone());
                reply(200, json!({"status": f["status"], "score": f["score"].parse::<u32>().unwrap(),
                    "num_episodes_watched": f["num_watched_episodes"].parse::<u32>().unwrap(), "is_rewatching": f["is_rewatching"] == "true"}))
            }
            _ => reply(404, json!({})),
        }
    })
    .await;
    let ep = endpoints(&server);
    let http = reqwest::Client::new();
    let cancel = AtomicBool::new(false);
    let (url_tx, url_rx) = tokio::sync::oneshot::channel::<String>();
    let browser = tokio::spawn(async move {
        let q = query_of(&url_rx.await.unwrap());
        assert_eq!(
            (
                q["response_type"].as_str(),
                q["code_challenge_method"].as_str()
            ),
            ("code", "plain")
        );
        assert!(q["code_challenge"].len() >= 43);
        *challenge.lock().unwrap() = q["code_challenge"].clone();
        let redirect = &q["redirect_uri"];
        // Someone else's sign-in: refused, and still waiting.
        let wrong = reqwest::get(format!("{redirect}?code=evil&state=wrong"))
            .await
            .unwrap();
        assert_eq!(wrong.status(), 400);
        let ok = reqwest::get(format!("{redirect}?code=c1&state={}", q["state"]))
            .await
            .unwrap();
        assert!(ok.text().await.unwrap().contains("Signed in"));
    });
    let (tokens, name) = mal::sign_in(&http, &ep, "abc", "", &cancel, move |url| {
        url_tx.send(url).unwrap();
    })
    .await
    .unwrap();
    browser.await.unwrap();
    assert_eq!(
        (
            tokens.access.as_str(),
            tokens.refresh.as_str(),
            name.as_str()
        ),
        ("a1", "r1", "jake")
    );

    // About to expire: refreshed first. The list comes in two pages.
    let session = mal::Session::new(
        http.clone(),
        ep.clone(),
        "abc".into(),
        String::new(),
        tokens,
    );
    let list = session.list(MediaKind::Anime).await.unwrap().entries;
    assert_eq!(
        list[&52991],
        Entry {
            status: Status::Watching,
            score: 8.0,
            progress: 3,
            started: Some("2026-12".into()),
            notes: "The lamps".into(),
            ..Default::default()
        }
    );
    assert_eq!(
        list[&1].status,
        Status::Rewatching,
        "completed and rewatching"
    );
    let refreshed = session.take_refreshed().expect("new tokens to save");
    assert_eq!(refreshed.access, "a2");
    assert!(session.take_refreshed().is_none(), "once");

    // Saving: whole-number scores; rewatching is "completed" + rewatching.
    let saved = session
        .save(
            MediaKind::Anime,
            52991,
            &Fields {
                status: Some(Status::Rewatching),
                score: Some(7.5),
                progress: Some(2),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(
        saved,
        Entry {
            status: Status::Rewatching,
            score: 8.0,
            progress: 2,
            ..Default::default()
        }
    );
    let sent = patches.lock().unwrap().last().unwrap().clone();
    assert_eq!(sent["status"], "completed");
    assert_eq!(sent["is_rewatching"], "true");
    assert_eq!(sent["score"], "8");
    assert_eq!(sent["num_watched_episodes"], "2");
}

#[tokio::test]
async fn mal_signs_out_when_the_tokens_are_dead() {
    let server = mock(|req: &Req| match req.target.split('?').next().unwrap() {
        "/mal/token" => reply(400, json!({"error": "invalid_grant"})),
        _ => reply(401, json!({"error": "invalid_token"})),
    })
    .await;
    let tokens = mal::Tokens {
        access: "a".into(),
        refresh: "r".into(),
        expires_at: chrono::Utc::now().timestamp() + 999_999,
    };
    let session = mal::Session::new(
        reqwest::Client::new(),
        endpoints(&server),
        "abc".into(),
        String::new(),
        tokens,
    );
    let err = session.list(MediaKind::Anime).await.unwrap_err();
    assert!(err.is::<SignedOut>(), "{err:#}");
}

/// Your own API client wins; without one, the build's (if it has one).
#[test]
fn own_client_else_the_built_in_one() {
    let built_in = ("ichioshi".to_owned(), "its secret".to_owned());
    assert_eq!(
        super::client(" mine ", " shh ", Some(&built_in)),
        Some(("mine".to_owned(), "shh".to_owned()))
    );
    assert_eq!(
        super::client("", "", Some(&built_in)),
        Some(built_in.clone())
    );
    assert_eq!(
        super::client("  ", "stray", Some(&built_in)),
        Some(built_in)
    );
    assert_eq!(super::client("", "", None), None);
}

/// Manga lists: AniList's by its MANGA type; MyAnimeList's from its
/// manga list (chapters read, reading, rereading), saved to its manga.
#[tokio::test]
async fn manga_lists_read_and_save() {
    let asked: Arc<Mutex<Vec<Value>>> = Arc::default();
    let log = asked.clone();
    type Patches = Vec<(String, HashMap<String, String>)>;
    let patches: Arc<Mutex<Patches>> = Arc::default();
    let plog = patches.clone();
    let server = mock(move |req: &Req| {
        let path = req.target.split('?').next().unwrap().to_owned();
        match (req.method.as_str(), path.as_str()) {
            ("POST", "/graphql") => {
                let body: Value = serde_json::from_slice(&req.body).unwrap();
                log.lock().unwrap().push(body["variables"].clone());
                reply(200, json!({"data": {"MediaListCollection": {"hasNextChunk": false, "lists": [
                    {"entries": [{"mediaId": 30001, "status": "CURRENT", "progress": 12, "score": 9.0}]}]}}}))
            }
            ("GET", "/mal/api/users/@me/mangalist") => reply(200, json!({"data": [
                {"node": {"id": 5}, "list_status": {"status": "reading", "score": 7, "num_chapters_read": 40, "is_rereading": false}},
                {"node": {"id": 6}, "list_status": {"status": "plan_to_read", "score": 0, "num_chapters_read": 0}},
                {"node": {"id": 7}, "list_status": {"status": "completed", "score": 0, "num_chapters_read": 90, "is_rereading": true}}],
                "paging": {}})),
            ("PATCH", p) if p.starts_with("/mal/api/manga/") => {
                let f = req.form();
                plog.lock().unwrap().push((p.to_owned(), f.clone()));
                reply(200, json!({"status": f["status"], "score": f["score"].parse::<u32>().unwrap(),
                    "num_chapters_read": f["num_chapters_read"].parse::<u32>().unwrap(),
                    "is_rereading": f["is_rereading"] == "true"}))
            }
            _ => reply(404, json!({})),
        }
    })
    .await;
    let ep = endpoints(&server);
    let http = reqwest::Client::new();
    let anilist = anilist::Session::new(http.clone(), ep.anilist_api.clone(), "tok".into(), 77);
    let list = anilist.list(MediaKind::Manga).await.unwrap().entries;
    assert_eq!(list[&30001].progress, 12);
    assert_eq!(asked.lock().unwrap()[0]["type"], "MANGA");

    let mal = mal::Session::new(
        http,
        ep,
        "abc".into(),
        String::new(),
        mal::Tokens {
            access: "a".into(),
            refresh: "r".into(),
            expires_at: chrono::Utc::now().timestamp() + 86_400,
        },
    );
    let list = mal.list(MediaKind::Manga).await.unwrap().entries;
    assert_eq!(
        list[&5],
        Entry {
            status: Status::Watching,
            score: 7.0,
            progress: 40,
            ..Default::default()
        },
        "reading, 40 chapters in"
    );
    assert_eq!(list[&6].status, Status::Planning);
    assert_eq!(
        list[&7].status,
        Status::Rewatching,
        "completed and rereading"
    );

    let saved = mal
        .save(
            MediaKind::Manga,
            5,
            &Fields {
                status: Some(Status::Planning),
                score: Some(0.0),
                progress: Some(41),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(saved.progress, 41);
    let (path, sent) = patches.lock().unwrap().last().unwrap().clone();
    assert_eq!(path, "/mal/api/manga/5/my_list_status");
    assert_eq!(sent["status"], "plan_to_read");
    assert_eq!(sent["num_chapters_read"], "41");
    assert_eq!(sent["is_rereading"], "false");
    assert!(!sent.contains_key("num_watched_episodes"));
}

#[test]
fn volumes_read_move_entries_along() {
    let planned = Entry {
        status: Status::Planning,
        score: 0.0,
        progress: 0,
        volumes: 1,
        ..Default::default()
    };
    let e = Change::Volumes(3).apply(Some(&planned), None).unwrap();
    assert_eq!((e.status, e.volumes, e.progress), (Status::Watching, 3, 0));
    assert_eq!(
        Change::Volumes(2).apply(Some(&e), None),
        Some(e),
        "never back"
    );
}

/// A site that keeps its list, as MyAnimeList does: what's left out of a
/// change stays, a title it won't complete stays as it was, and deleting
/// what isn't there is "not found".
#[tokio::test]
async fn mal_changes_are_partial_checked_and_removed() {
    type List = HashMap<u64, HashMap<String, String>>;
    let entry = |status: &str, n: &str, score: &str| {
        HashMap::from([
            ("status".to_owned(), status.to_owned()),
            ("num_watched_episodes".to_owned(), n.to_owned()),
            ("score".to_owned(), score.to_owned()),
        ])
    };
    let list: Arc<Mutex<List>> = Arc::new(Mutex::new(HashMap::from([
        (1, entry("watching", "11", "8")),
        // Still airing, say: it won't be completed.
        (2, entry("watching", "5", "0")),
        // Counted with fewer episodes there.
        (3, entry("watching", "1", "0")),
    ])));
    let site = list.clone();
    let server = mock(move |req: &Req| {
        let path = req.target.split('?').next().unwrap().to_owned();
        let Some(id) = path.split('/').nth(4).and_then(|s| s.parse::<u64>().ok()) else {
            return reply(404, json!({}));
        };
        let mut list = site.lock().unwrap();
        let said = |e: &HashMap<String, String>| {
            json!({"status": e["status"], "is_rewatching": false,
                "score": e["score"].parse::<u32>().unwrap(),
                "num_episodes_watched": e["num_watched_episodes"].parse::<u32>().unwrap()})
        };
        match req.method.as_str() {
            "PATCH" if id == 9 => reply(
                400,
                json!({"message": "invalid status", "error": "bad_request"}),
            ),
            "PATCH" if id == 8 => reply(504, json!("<html>Gateway</html>")),
            "PATCH" => {
                let e = list.entry(id).or_default();
                for (k, v) in req.form() {
                    if (id, k.as_str(), v.as_str()) == (2, "status", "completed") {
                        continue;
                    }
                    e.insert(k, v);
                }
                if id == 3 {
                    e.insert("num_watched_episodes".into(), "10".into());
                }
                reply(200, said(e))
            }
            "GET" => reply(
                200,
                json!({"id": id, "num_episodes": 10, "my_list_status": said(&list[&id])}),
            ),
            "DELETE" if list.remove(&id).is_some() => reply(200, json!([])),
            _ => reply(404, json!({"error": "not_found", "message": ""})),
        }
    })
    .await;
    let s = mal::Session::new(
        reqwest::Client::new(),
        endpoints(&server),
        "abc".into(),
        String::new(),
        mal::Tokens {
            access: "a".into(),
            refresh: "r".into(),
            expires_at: chrono::Utc::now().timestamp() + 86_400 * 20,
        },
    );
    let done = |n| Fields {
        status: Some(Status::Completed),
        progress: Some(n),
        ..Default::default()
    };
    // The score, not sent, stays.
    let e = s.save(MediaKind::Anime, 1, &done(12)).await.unwrap();
    assert_eq!(
        (e.status, e.progress, e.score),
        (Status::Completed, 12, 8.0)
    );
    assert!(!list.lock().unwrap()[&1].contains_key("num_volumes_read"));
    // It answered, but didn't do it: said, with what it has.
    let err = s.save(MediaKind::Anime, 2, &done(12)).await.unwrap_err();
    let kept = err.downcast_ref::<Kept>().expect("kept");
    assert_eq!(kept.entry.status, Status::Watching);
    assert_eq!(
        trouble(Service::Mal, &err),
        "MyAnimeList still says Watching"
    );
    // All it has of them: as good as asked.
    let all = Fields {
        progress: Some(12),
        ..Default::default()
    };
    assert_eq!(
        s.save(MediaKind::Anime, 3, &all).await.unwrap().progress,
        10
    );
    // Refused, or in trouble.
    let err = s.save(MediaKind::Anime, 9, &done(1)).await.unwrap_err();
    assert!(!err.downcast_ref::<SiteError>().unwrap().passing());
    assert_eq!(
        trouble(Service::Mal, &err),
        "MyAnimeList refused: invalid status"
    );
    let err = s.save(MediaKind::Anime, 8, &done(1)).await.unwrap_err();
    assert!(err.downcast_ref::<SiteError>().unwrap().passing());
    assert_eq!(
        trouble(Service::Mal, &err),
        "MyAnimeList is having trouble (HTTP 504)"
    );
    // Off the list, twice: fine.
    s.remove(MediaKind::Anime, 1).await.unwrap();
    assert!(!list.lock().unwrap().contains_key(&1));
    s.remove(MediaKind::Anime, 1).await.unwrap();
}

/// AniList deletes entries by their own IDs, and says when to come back.
#[tokio::test]
async fn anilist_removes_entries_and_asks_to_wait() {
    let gone: Arc<Mutex<Vec<Value>>> = Arc::default();
    let log = gone.clone();
    let server = mock(move |req: &Req| {
        let body: Value = serde_json::from_slice(&req.body).unwrap();
        let (q, vars) = (body["query"].as_str().unwrap(), &body["variables"]);
        if q.contains("DeleteMediaListEntry") {
            log.lock().unwrap().push(vars["id"].clone());
            reply(
                200,
                json!({"data": {"DeleteMediaListEntry": {"deleted": true}}}),
            )
        } else if q.contains("MediaList(") && vars["media"] == 5 {
            assert_eq!(vars["user"], 77);
            reply(200, json!({"data": {"MediaList": {"id": 5550}}}))
        } else if q.contains("MediaList(") {
            reply(
                404,
                json!({"errors": [{"message": "Not Found.", "status": 404}], "data": null}),
            )
        } else {
            reply(429, json!({"errors": [{"message": "Too Many Requests."}]}))
        }
    })
    .await;
    let s = anilist::Session::new(
        reqwest::Client::new(),
        format!("{server}/graphql"),
        "tok".into(),
        77,
    );
    s.remove(5).await.unwrap();
    assert_eq!(*gone.lock().unwrap(), [json!(5550)]);
    s.remove(6).await.expect("not on the list: nothing to do");
    assert_eq!(gone.lock().unwrap().len(), 1);
    let f = Fields {
        score: Some(8.0),
        ..Default::default()
    };
    let err = s.save(MediaKind::Anime, 5, &f).await.unwrap_err();
    let e = err.downcast_ref::<SiteError>().unwrap();
    assert!(e.passing() && e.wait == Some(Duration::from_secs(60)));
    assert_eq!(
        trouble(Service::AniList, &err),
        "AniList is getting too many requests"
    );
}

/// Dates as each site takes them: filled in, and cleared; a part of one
/// read as a date; and a day that's still to come at MyAnimeList saved as
/// the day it is there.
#[tokio::test]
async fn dates_go_as_each_site_takes_them() {
    type Patches = Vec<HashMap<String, String>>;
    let asked: Arc<Mutex<Vec<Value>>> = Arc::default();
    let patches: Arc<Mutex<Patches>> = Arc::default();
    let (alog, mlog) = (asked.clone(), patches.clone());
    let tomorrow = (chrono::Utc::now() + chrono::TimeDelta::days(1))
        .date_naive()
        .to_string();
    let ahead = tomorrow.clone();
    let server = mock(move |req: &Req| {
        if req.target.starts_with("/graphql") {
            let body: Value = serde_json::from_slice(&req.body).unwrap();
            alog.lock().unwrap().push(body["variables"].clone());
            return reply(
                200,
                json!({"data": {"SaveMediaListEntry": {"mediaId": 1, "status": "COMPLETED",
                    "progress": 1, "score": 0, "startedAt": body["variables"]["started"],
                    "completedAt": {"year": 2026, "month": 3, "day": null}}}}),
            );
        }
        let mut log = mlog.lock().unwrap();
        if req.method == "PATCH" {
            log.push(req.form());
        }
        // (The last one it took: it ignores a day that's still to come.)
        let started = (log.iter().rev())
            .filter_map(|f| f.get("start_date"))
            .find(|d| **d != ahead);
        let said = json!({"status": "watching", "num_episodes_watched": 1, "start_date": started});
        reply(
            200,
            match req.method.as_str() {
                "PATCH" => said,
                _ => json!({"id": 11, "num_episodes": 12, "my_list_status": said}),
            },
        )
    })
    .await;
    let ep = endpoints(&server);
    let http = reqwest::Client::new();
    let anilist = anilist::Session::new(http.clone(), ep.anilist_api.clone(), "tok".into(), 77);
    let f = |started: Option<&str>| Fields {
        started: Some(started.map(str::to_owned)),
        ..Default::default()
    };
    let e = anilist
        .save(MediaKind::Anime, 1, &f(Some("2027-01-31")))
        .await
        .unwrap();
    assert_eq!(
        (e.started.as_deref(), e.finished.as_deref()),
        (Some("2027-01-31"), Some("2026-03"))
    );
    let e = anilist.save(MediaKind::Anime, 1, &f(None)).await.unwrap();
    assert_eq!(e.started, None);
    let note = Fields {
        notes: Some("The bridge!".into()),
        ..Default::default()
    };
    anilist.save(MediaKind::Anime, 1, &note).await.unwrap();
    assert_eq!(
        *asked.lock().unwrap(),
        [
            json!({"media": 1, "started": {"year": 2027, "month": 1, "day": 31}}),
            json!({"media": 1, "started": {"year": null, "month": null, "day": null}}),
            json!({"media": 1, "notes": "The bridge!"}),
        ]
    );

    let mal = mal::Session::new(
        http,
        ep,
        "abc".into(),
        String::new(),
        mal::Tokens {
            access: "a".into(),
            refresh: "r".into(),
            expires_at: chrono::Utc::now().timestamp() + 86_400 * 20,
        },
    );
    let sent = || {
        let mut log = patches.lock().unwrap();
        (log.drain(..).map(|f| f["start_date"].clone())).collect::<Vec<_>>()
    };
    let e = mal.save(MediaKind::Anime, 11, &f(None)).await.unwrap();
    assert_eq!((e.started, sent()), (None, vec![String::new()]));
    let e = mal
        .save(MediaKind::Anime, 11, &f(Some(&tomorrow)))
        .await
        .unwrap();
    let days = sent();
    assert_eq!(days.len(), 2, "sent again");
    assert_eq!(days[0], tomorrow);
    assert!(days[1] < tomorrow);
    assert_eq!(e.started.as_ref(), Some(&days[1]));
    mal.save(MediaKind::Anime, 11, &note).await.unwrap();
    assert_eq!(
        patches.lock().unwrap().pop(),
        Some(HashMap::from([(
            "comments".to_owned(),
            "The bridge!".to_owned()
        )]))
    );
}

#[test]
fn days_are_said() {
    assert_eq!(
        days_text(Some("2026-12-05"), Some("2027-01-31")).as_deref(),
        Some("Started 5 Dec 2026 · Finished 31 Jan 2027")
    );
    assert_eq!(
        days_text(Some("2026-12"), None).as_deref(),
        Some("Started Dec 2026")
    );
    assert_eq!(
        days_text(None, Some("2026")).as_deref(),
        Some("Finished 2026")
    );
    assert_eq!(days_text(Some("0000-12-05"), None), None);
    assert_eq!(days_text(None, None), None);
}
