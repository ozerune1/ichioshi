//! AniList and MyAnimeList for tests: each keeps its lists, changes only
//! what it's told to, and can be out of order.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use super::{Config, Endpoints, mal};
use crate::mock_http::{Req, Resp, mock, reply};

/// A title both have: its IDs, its name and how many episodes.
pub(crate) type Title = (u64, u64, &'static str, u32);

#[derive(Default)]
pub(crate) struct Sites {
    pub titles: Vec<Title>,
    /// Each one's entries, by its own IDs: status, progress, score.
    pub anilist: BTreeMap<u64, (String, u32, f64)>,
    pub mal: BTreeMap<u64, (String, u32, u32)>,
    /// Their start and finish dates, by site ("mal") and ID.
    pub days: BTreeMap<(&'static str, u64), (Value, Value)>,
    /// Your notes, the same way.
    pub notes: BTreeMap<(&'static str, u64), String>,
    /// MyAnimeList answers every change with this error.
    pub mal_down: Option<u16>,
    /// MyAnimeList says yes, but completes nothing.
    pub mal_wont_complete: bool,
    /// Changes as they came: "mal 11 num_watched_episodes=5 status=watching".
    pub changes: Vec<String>,
    /// How many times each list was read.
    pub reads: BTreeMap<&'static str, u32>,
}

pub(crate) type Shared = Arc<Mutex<Sites>>;

pub(crate) async fn serve(sites: Shared) -> String {
    mock(move |req| {
        let mut s = sites.lock().unwrap();
        if req.target.starts_with("/graphql") {
            anilist(&mut s, req)
        } else if req.target.starts_with("/mal/api/") {
            myanimelist(&mut s, req)
        } else {
            reply(404, json!({}))
        }
    })
    .await
}

/// While it's kept, what the app looks up about shows goes to `server` too
/// (which knows nothing), not to the real sites.
pub(crate) struct Offline(#[allow(dead_code)] std::sync::RwLockWriteGuard<'static, ()>);

pub(crate) fn offline(server: &str) -> Offline {
    let guard = crate::mock_http::mocked();
    use crate::seadex::{ANILIST_BASE, KITSU_BASE, SEADEX_BASE};
    for base in [&ANILIST_BASE, &KITSU_BASE, &SEADEX_BASE] {
        *base.lock().unwrap() = Some(format!("{server}/none"));
    }
    Offline(guard)
}

impl Drop for Offline {
    fn drop(&mut self) {
        use crate::seadex::{ANILIST_BASE, KITSU_BASE, SEADEX_BASE};
        for base in [&ANILIST_BASE, &KITSU_BASE, &SEADEX_BASE] {
            *base.lock().unwrap() = None;
        }
    }
}

/// Signed in to both, at `server`.
pub(crate) fn signed_in(server: &str) -> (Config, Endpoints) {
    let mut config = Config::default();
    config.anilist.token = Some("al".into());
    config.anilist.user = Some(super::anilist::User {
        id: 77,
        name: "jo".into(),
    });
    config.mal.client_id = "abc".into();
    config.mal.tokens = Some(mal::Tokens {
        access: "m".into(),
        refresh: "r".into(),
        expires_at: chrono::Utc::now().timestamp() + 30 * 86_400,
    });
    config.mal.user = Some("jo_mal".into());
    let endpoints = Endpoints {
        anilist_auth: format!("{server}/x"),
        anilist_token: format!("{server}/x"),
        anilist_api: format!("{server}/graphql"),
        mal_auth: format!("{server}/x"),
        mal_token: format!("{server}/x"),
        mal_api: format!("{server}/mal/api"),
        port: 0,
    };
    (config, endpoints)
}

fn anilist(s: &mut Sites, req: &Req) -> Resp {
    let body: Value = serde_json::from_slice(&req.body).unwrap_or_default();
    let q = body["query"].as_str().unwrap_or_default();
    let v = &body["variables"];
    let (days, notes) = (s.days.clone(), s.notes.clone());
    let entry = |id: u64, e: &(String, u32, f64)| {
        let d = days.get(&("anilist", id)).cloned().unwrap_or_default();
        json!({"mediaId": id, "status": e.0, "progress": e.1, "score": e.2,
            "startedAt": d.0, "completedAt": d.1, "notes": notes.get(&("anilist", id))})
    };
    if q.contains("MediaListCollection") {
        *s.reads.entry("anilist").or_default() += 1;
        let entries: Vec<Value> = (s.anilist.iter())
            .filter(|_| v["type"] == "ANIME")
            .map(|(id, e)| {
                let mut out = entry(*id, e);
                if let Some((_, mal, name, n)) = s.titles.iter().find(|t| t.0 == *id) {
                    out["media"] = json!({"idMal": mal, "isAdult": false, "episodes": n,
                        "title": {"romaji": null, "english": name}});
                }
                out
            })
            .collect();
        return reply(
            200,
            json!({"data": {"MediaListCollection":
                {"hasNextChunk": false, "lists": [{"entries": entries}]}}}),
        );
    }
    if q.contains("DeleteMediaListEntry") {
        let id = v["id"].as_u64().unwrap() - 1000;
        s.changes.push(format!("anilist {id} deleted"));
        let deleted = s.anilist.remove(&id).is_some();
        return reply(
            200,
            json!({"data": {"DeleteMediaListEntry": {"deleted": deleted}}}),
        );
    }
    if q.contains("MediaList(") {
        let id = v["media"].as_u64().unwrap();
        return match s.anilist.contains_key(&id) {
            true => reply(200, json!({"data": {"MediaList": {"id": id + 1000}}})),
            false => reply(404, json!({"errors": [{"message": "Not Found."}]})),
        };
    }
    if q.contains("SaveMediaListEntry") {
        let id = v["media"].as_u64().unwrap();
        let sent: Vec<String> = (v.as_object().unwrap().iter())
            .filter(|(k, _)| *k != "media")
            .map(|(k, v)| format!("{k}={}", v.to_string().trim_matches('"')))
            .collect();
        s.changes.push(format!("anilist {id} {}", sent.join(" ")));
        let e = s.anilist.entry(id).or_insert(("CURRENT".into(), 0, 0.0));
        if let Some(x) = v["status"].as_str() {
            e.0 = x.to_owned();
        }
        if let Some(n) = v["progress"].as_u64() {
            e.1 = n as u32;
        }
        if let Some(n) = v["score"].as_f64() {
            e.2 = n / 10.0;
        }
        let mut said = entry(id, e);
        let d = s.days.entry(("anilist", id)).or_default();
        for (sent, has, at) in [
            (&v["started"], &mut d.0, "startedAt"),
            (&v["completed"], &mut d.1, "completedAt"),
        ] {
            if !sent.is_null() {
                *has = sent.clone();
                said[at] = sent.clone();
            }
        }
        if let Some(n) = v["notes"].as_str() {
            s.notes.insert(("anilist", id), n.to_owned());
            said["notes"] = json!(n);
        }
        return reply(200, json!({"data": {"SaveMediaListEntry": said}}));
    }
    if q.contains("idMal") {
        let media: Vec<Value> = (s.titles.iter())
            .map(|(id, mal, ..)| json!({"id": id, "idMal": mal}))
            .collect();
        return reply(200, json!({"data": {"Page": {"media": media}}}));
    }
    reply(404, json!({}))
}

fn myanimelist(s: &mut Sites, req: &Req) -> Resp {
    let (days, notes) = (s.days.clone(), s.notes.clone());
    let said = |id: u64, e: &(String, u32, u32)| {
        let d = days.get(&("mal", id)).cloned().unwrap_or_default();
        json!({"status": e.0, "num_episodes_watched": e.1, "score": e.2, "is_rewatching": false,
            "start_date": d.0, "finish_date": d.1,
            "comments": notes.get(&("mal", id)).cloned().unwrap_or_default()})
    };
    let path = req.target.split('?').next().unwrap();
    if path.ends_with("/animelist") {
        *s.reads.entry("mal").or_default() += 1;
        let data: Vec<Value> = (s.mal.iter())
            .map(|(id, e)| json!({"node": {"id": id}, "list_status": said(*id, e)}))
            .collect();
        return reply(200, json!({"data": data, "paging": {}}));
    }
    if path.ends_with("/mangalist") {
        return reply(200, json!({"data": [], "paging": {}}));
    }
    let Some(id) = path.split('/').nth(4).and_then(|s| s.parse::<u64>().ok()) else {
        return reply(404, json!({}));
    };
    if req.method == "GET" {
        let total = s.titles.iter().find(|t| t.1 == id).map_or(0, |t| t.3);
        let mut out = json!({"id": id, "num_episodes": total});
        if let Some(e) = s.mal.get(&id) {
            out["my_list_status"] = said(id, e);
        }
        return reply(200, out);
    }
    if let Some(status) = s.mal_down {
        s.changes.push(format!("mal {id} failed"));
        return reply(status, json!({"error": "oops"}));
    }
    if req.method == "DELETE" {
        s.changes.push(format!("mal {id} deleted"));
        return match s.mal.remove(&id) {
            Some(_) => reply(200, json!([])),
            None => reply(404, json!({"error": "not_found"})),
        };
    }
    let mut form: Vec<(String, String)> = req.form().into_iter().collect();
    form.sort();
    let sent: Vec<String> = form.iter().map(|(k, v)| format!("{k}={v}")).collect();
    s.changes.push(format!("mal {id} {}", sent.join(" ")));
    let wont = s.mal_wont_complete;
    let d = s.days.entry(("mal", id)).or_default();
    let note = s.notes.entry(("mal", id)).or_default();
    let e = s.mal.entry(id).or_insert(("watching".into(), 0, 0));
    for (k, v) in form {
        match k.as_str() {
            "status" if wont && v == "completed" => {}
            "status" => e.0 = v,
            "num_watched_episodes" => e.1 = v.parse().unwrap(),
            "score" => e.2 = v.parse().unwrap(),
            "start_date" => d.0 = json!(v),
            "finish_date" => d.1 = json!(v),
            "comments" => *note = v,
            _ => {}
        }
    }
    let mut out = said(id, e);
    (out["start_date"], out["finish_date"]) = (d.0.clone(), d.1.clone());
    out["comments"] = json!(note);
    reply(200, out)
}
