//! Playing an episode on the phone: where from (its file, an offline copy,
//! Jellyfin's stream, or a direct-download site's) and where to start, for
//! the UI's player; and how far it got, saved. One from a site that plays
//! it only in its own player (YouTube's channels) goes to the UI as
//! "play_web": that player's page, shown in the app's web view. So does
//! an anime's trailer (AniList's, a YouTube video), with nothing to keep.

use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use super::Core;
use crate::app::party_ui::{PartyAction, PlayerCmd, Role, Watching};
use crate::app::watching::episode_files;
use crate::app::{App, Page};
use crate::ddl::youtube;

/// Play episode `episode` of series `id`: the UI gets "play" with where
/// from (or the app says why it can't). In a watch party, the host's
/// episode waits until everyone has it.
pub(super) fn play(app: &mut App, core: &mut Core, id: u64, episode: u32) {
    if app.party_play(id, episode) {
        return;
    }
    let emit = core.emit.clone();
    open(
        app,
        core,
        id,
        episode,
        None,
        Arc::new(move |p| emit("play", p)),
    );
}

/// What to play goes to the UI's player (or, the party's, straight to the
/// phone's player: see `party_poll`).
type Deliver = Arc<dyn Fn(Value) + Send + Sync>;

/// Play it: from where you left it, or (`party`) where the party's player
/// is, playing or paused, and at its speed (none: your own).
fn open(
    app: &mut App,
    core: &mut Core,
    id: u64,
    episode: u32,
    party: Option<(Option<f64>, bool, Option<f64>)>,
    deliver: Deliver,
) {
    // From the Storage page: its file here, whichever library it's from.
    let kept = if app.played_aside(id) {
        match app.aside_file(id, episode) {
            Some(path) => Some(path),
            None => return,
        }
    } else if own_file(app, id, episode) {
        None
    } else {
        // (Not in the library shown, but the other has it here.)
        app.play_others(id, episode)
    };
    // (Streamed from its page: into the library to keep its progress.)
    if kept.is_none() && !app.on_servers(id) && app.playable_task(id, episode).is_some() {
        app.add_to_library_to_watch(id);
    }
    let Some(series) = app.played_series(id) else {
        return;
    };
    let title = series.title().to_owned();
    let start = match party {
        Some((Some(at), _, _)) => at,
        _ => series
            .watched
            .get(&episode)
            .and_then(crate::library::Watch::resume_at)
            .unwrap_or(0.0),
    };
    let paused = party.is_some_and(|(_, playing, _)| !playing);
    let speed = party.and_then(|(_, _, speed)| speed);
    // Following the host's player, only the host controls it.
    let role = if party.is_some() && !matches!(app.party.role, Some(Role::Host(_))) {
        "member"
    } else {
        ""
    };
    let name = series
        .details
        .as_ref()
        .and_then(|d| d.episode(episode))
        .and_then(|e| e.title.clone())
        .unwrap_or_else(|| format!("Episode {episode}"));
    // The languages (the series' own, or everyone's) and the player's
    // settings; the episodes either side.
    let prefs = series
        .prefs
        .clone()
        .unwrap_or_else(|| app.settings.prefs.clone());
    let alang = mpv_lang(&prefs.audio);
    let slang = prefs.subtitles.as_deref().map(mpv_lang).unwrap_or_default();
    let p = &app.settings.player;
    let (skip_openings, skip_endings) = (p.skip_openings, p.skip_endings);
    // (What's queued in your watch party comes first.)
    let next = app.party_up_next().is_some() || neighbour(app, id, episode, true).is_some();
    let prev = neighbour(app, id, episode, false);
    // AniSkip's marks of where its opening and ending are (by its
    // MyAnimeList ID), for the player to skip by when the file doesn't
    // say: asked for first (a moment at most).
    let mal = app.mal_id(id);
    let (http, rt) = (app.http.clone(), core.rt.clone());
    let (web_title, web_name) = (title.clone(), name.clone());
    // (The player's drawn in it too: its key and colors, as JSON.)
    let theme = app.settings.theme.css().to_string();
    // `subs`: a stream's subtitle files (JSON: path, and language);
    // `styles`: where its subtitles' styles are read from, for small
    // dialogue to be made bigger.
    let send = move |url: String, kind: &str, subs: String, styles: Styles| {
        let mut request = json!({
                "subFiles": subs,
                "id": id,
                "episode": episode,
                "title": title,
                "name": name,
                "url": url,
                "kind": kind,
                "start": start,
                "alang": alang,
                "slang": slang,
                "skipOpenings": skip_openings,
                "skipEndings": skip_endings,
                "hasNext": next,
                "hasPrev": prev.is_some(),
                "party": role,
                "paused": paused,
                "speed": speed,
                "theme": theme,
        });
        let deliver = deliver.clone();
        let http = http.clone();
        rt.spawn(async move {
            let overrides = crate::sub_size::mpv_overrides(&styles.headers().await);
            if !overrides.is_empty() {
                tracing::info!("subtitles' dialogue made bigger: {overrides}");
                request["subStyles"] = json!(overrides);
            }
            if let Some(mal) = mal {
                let asked = crate::aniskip::times(&http, mal, episode);
                if let Ok(Ok(marks)) =
                    tokio::time::timeout(std::time::Duration::from_millis(2500), asked).await
                {
                    let marks: Vec<serde_json::Value> = marks
                        .iter()
                        .map(|m| {
                            json!({
                                "kind": match m.kind {
                                    crate::aniskip::Kind::Opening => "op",
                                    crate::aniskip::Kind::Ending => "ed",
                                    crate::aniskip::Kind::Recap => "recap",
                                },
                                "start": m.start,
                                "end": m.end,
                                "length": m.length,
                            })
                        })
                        .collect();
                    request["skips"] = json!(serde_json::Value::Array(marks).to_string());
                }
            }
            deliver(request);
        });
    };
    if let Some(path) = kept {
        send(
            path.display().to_string(),
            "file",
            String::new(),
            Styles::File(path),
        );
        return;
    }
    // On the servers: its offline copy, else Jellyfin's stream.
    if app.on_servers(id) {
        if let Some(path) = app.offline_copy(id, episode) {
            send(
                path.display().to_string(),
                "file",
                String::new(),
                Styles::File(path.clone()),
            );
            return;
        }
        let Some(j) = app.jellyfin() else {
            app.set_error("Sign in to Jellyfin in Settings to watch from your servers");
            return;
        };
        let item = series
            .remote
            .as_ref()
            .and_then(|r| r.episodes.get(&episode)?.jellyfin.clone());
        let Some(item) = item else {
            app.set_error(format!(
                "Jellyfin doesn't have episode {episode} yet. It'll appear after Jellyfin's next \
                 library scan"
            ));
            return;
        };
        app.set_info("Opening from Jellyfin…");
        let waker = app.ctx.clone();
        core.rt.spawn(async move {
            match j.playable(&item).await {
                Ok(p) => {
                    // (Its styles, for small dialogue to be made bigger:
                    // a few small requests, not waited on for long.)
                    let asked = j.subtitle_headers(&p);
                    let headers = tokio::time::timeout(std::time::Duration::from_secs(3), asked)
                        .await
                        .unwrap_or_default();
                    send(
                        j.stream_url(&p),
                        "stream",
                        String::new(),
                        Styles::Read(headers),
                    )
                }
                Err(e) => tracing::warn!("couldn't open it from Jellyfin: {e:#}"),
            }
            waker.request_repaint();
        });
        return;
    }
    let busy = app.busy_files();
    if let Some(path) = episode_files(series, &busy).remove(&episode) {
        send(
            path.display().to_string(),
            "file",
            String::new(),
            Styles::File(path),
        );
        return;
    }
    // Not on disk: streamed from a direct-download site.
    let Some(task) = app.playable_task(id, episode) else {
        app.set_error(format!("Episode {episode} isn't in the library"));
        return;
    };
    app.set_info(format!("Finding episode {episode} to stream…"));
    let (emit, waker) = (core.emit.clone(), app.ctx.clone());
    core.rt.spawn(async move {
        match task.await {
            // Its site's own player, in the app's web view.
            Ok(p) if p.site.embedded() => {
                let errors = youtube_errors();
                emit("note", json!(p.note()));
                emit(
                    "play_web",
                    json!({
                        "id": id,
                        "episode": episode,
                        "title": web_title,
                        "name": web_name,
                        "url": p.url,
                        "page": p.page,
                        "site": p.site.name(),
                        "start": start,
                        "errors": errors,
                        "error": youtube::error_text(0),
                    }),
                );
            }
            Ok(p) => {
                let subs: Vec<Value> = (p.subs.iter())
                    .map(|(lang, f)| json!({"path": f, "lang": lang}))
                    .collect();
                emit("note", json!(p.note()));
                let files = p.subs.iter().map(|(_, f)| f.clone()).collect();
                send(
                    p.url,
                    "stream",
                    Value::Array(subs).to_string(),
                    Styles::Files(files),
                );
            }
            Err(e) => emit(
                "note",
                json!(format!("Couldn't stream episode {episode}: {e}")),
            ),
        }
        waker.request_repaint();
    });
}

/// What YouTube's player's errors mean (by code; any other).
fn youtube_errors() -> serde_json::Map<String, Value> {
    [2, 5, 100, 101, 150, 153]
        .into_iter()
        .map(|c| (c.to_string(), json!(youtube::error_text(c))))
        .collect()
}

/// An anime's trailer (the one chosen): a YouTube video goes to the UI as
/// "play_web" (YouTube's own player, how far it got not kept); one on
/// another site opens on its page there.
pub(super) fn trailer(app: &mut App, core: &mut Core, id: u64) {
    let Some((trailer, title)) = app.trailer(id) else {
        app.set_error("Neither AniList nor MyAnimeList has a trailer for this");
        return;
    };
    let Some(video) = trailer.youtube() else {
        app.ctx.open_url(&trailer.page());
        app.set_info(format!("The trailer is open on {}", trailer.site_name()));
        return;
    };
    let name = trailer.label().to_owned();
    let task = app.youtube_player_task(video, &format!("{title} – {name}"));
    let page = trailer.page();
    let (emit, waker) = (core.emit.clone(), app.ctx.clone());
    core.rt.spawn(async move {
        match task.await {
            Ok(url) => emit(
                "play_web",
                json!({
                    "trailer": true,
                    "id": id,
                    "title": title,
                    "name": name,
                    "url": url,
                    "page": page,
                    "site": "YouTube",
                    "start": 0,
                    "errors": youtube_errors(),
                    "error": youtube::error_text(0),
                }),
            ),
            Err(e) => emit("note", json!(format!("Couldn't play the trailer: {e}"))),
        }
        waker.request_repaint();
    });
}

/// Where an episode's subtitles' styles (ASS headers) are read from.
enum Styles {
    /// A Matroska file on the phone.
    File(std::path::PathBuf),
    /// Read already (Jellyfin's file, by track).
    Read(std::collections::HashMap<u64, Vec<u8>>),
    /// A stream's own subtitle files.
    Files(Vec<std::path::PathBuf>),
}

impl Styles {
    async fn headers(self) -> std::collections::HashMap<u64, Vec<u8>> {
        match self {
            // (A few small reads from its start.)
            Styles::File(path) => crate::mkv::subtitle_headers(&crate::mkv::FileAt(path))
                .await
                .unwrap_or_default(),
            Styles::Read(headers) => headers,
            Styles::Files(files) => (0u64..)
                .zip(files)
                .filter_map(|(i, f)| {
                    Some((i, crate::sub_size::file_header(&std::fs::read(f).ok()?)?))
                })
                .collect(),
        }
    }
}

/// How far the player got with an episode; then the next or previous one
/// (`then`: "next", "prev", or "auto": it ended, and there's another, if
/// autoplay's on). `ended`: it was played to its end.
#[allow(clippy::too_many_arguments)]
pub(super) fn played(
    app: &mut App,
    core: &mut Core,
    id: u64,
    episode: u32,
    position: f64,
    duration: f64,
    then: Option<&str>,
    ended: bool,
) {
    if duration > 0.0 {
        let done = position >= duration * 0.9;
        app.save_watch(id, episode, position, duration, done);
    }
    let ended = ended || then == Some("auto");
    let on = then == Some("next") || (ended && app.settings.player.autoplay);
    // In your watch party, what's queued is next (it may have been queued
    // while this played: the player didn't know). It's waited for in the
    // waiting room, if someone hasn't got it yet.
    if let Some(id) = app.party_up_next().map(|q| q.id).filter(|_| on) {
        app.party_action(PartyAction::StartQueued(id));
        return to_party(app);
    }
    let partys = (app.party_episode()).is_some_and(|e| (e.series, e.episode) == (id, episode));
    let go = match then {
        Some("next") => neighbour(app, id, episode, true),
        Some("prev") => neighbour(app, id, episode, false),
        Some("auto") if app.settings.player.autoplay => neighbour(app, id, episode, true),
        _ => None,
    };
    if let Some(n) = go {
        play(app, core, id, n);
    }
    // Over, with nothing after it, or the next one waits for someone.
    let waits = matches!(&app.party.role, Some(Role::Host(h)) if h.starting);
    if partys && (waits || (ended && go.is_none())) {
        to_party(app);
    }
}

/// Back to the watch party's waiting room.
fn to_party(app: &mut App) {
    app.cancel_listing();
    app.page = Page::Party;
}

/// The next (or previous) episode there is to play: on disk, or on
/// Jellyfin (or saved from it).
fn neighbour(app: &App, id: u64, episode: u32, forward: bool) -> Option<u32> {
    // (From the Storage page: of the episodes here.)
    if let Some(files) = app.aside_files(id) {
        return if forward {
            files.range(episode + 1..).next().map(|(e, _)| *e)
        } else {
            files.range(..episode).next_back().map(|(e, _)| *e)
        };
    }
    let series = app.library.find(id)?;
    let there: std::collections::BTreeSet<u32> = match &series.remote {
        Some(r) => r
            .episodes
            .iter()
            .filter(|(n, e)| e.jellyfin.is_some() || app.offline_copy(id, **n).is_some())
            .map(|(n, _)| *n)
            .collect(),
        None => episode_files(series, &app.busy_files())
            .into_keys()
            .collect(),
    };
    // (Those the other library has here too.)
    let there: std::collections::BTreeSet<u32> = (there.into_iter())
        .chain(
            app.others_files(id)
                .into_iter()
                .flat_map(|f| f.keys().copied()),
        )
        .collect();
    let on_disk = if forward {
        there.range(episode + 1..).next().copied()
    } else {
        there.range(..episode).next_back().copied()
    };
    // Or streamed: the one right after (or before), if the sites have it.
    match (on_disk, app.stream_neighbour(id, episode, forward)) {
        (Some(d), Some(s)) => Some(if forward { d.min(s) } else { d.max(s) }),
        (d, s) => d.or(s),
    }
}

/// Whether the library shown has an episode's file (or offline copy).
fn own_file(app: &App, id: u64, episode: u32) -> bool {
    if app.on_servers(id) {
        return app.offline_copy(id, episode).is_some();
    }
    (app.library.find(id))
        .is_some_and(|s| episode_files(s, &app.busy_files()).contains_key(&episode))
}

/// A language as mpv takes it: its ISO 639-2 code, and the two-letter one
/// (files tag either).
fn mpv_lang(code: &str) -> String {
    let two = match code {
        "jpn" => "ja",
        "eng" => "en",
        "spa" => "es",
        "por" => "pt",
        "fre" => "fr",
        "ger" => "de",
        "ita" => "it",
        "rus" => "ru",
        "ara" => "ar",
        "chi" => "zh",
        "kor" => "ko",
        "ind" => "id",
        "may" => "ms",
        "tha" => "th",
        "vie" => "vi",
        "pol" => "pl",
        "tur" => "tr",
        "dut" => "nl",
        "swe" => "sv",
        "hin" => "hi",
        _ => "",
    };
    if two.is_empty() {
        code.to_owned()
    } else {
        format!("{code},{two}")
    }
}

/// The watch party and the phone's player, a few times a second (from the
/// phone app, not its web UI, which sleeps while the player's open): what
/// the player's doing (`player`: from PlayerPlugin's "partyState"), and
/// what it's to do ("control", for "partyControl"). `active`: there's a
/// party (else it's asked less often).
pub(super) fn party_poll(app: &mut App, core: &mut Core, player: Option<Value>) -> Value {
    let watching = player
        .as_ref()
        .filter(|p| p["open"] == true)
        .map(|p| Watching {
            series: p["id"].as_u64().unwrap_or(0),
            episode: p["episode"].as_u64().unwrap_or(0) as u32,
            position: p["position"].as_f64().unwrap_or(0.0),
            playing: p["paused"] != true && p["ended"] != true,
            speed: p["speed"].as_f64().unwrap_or(1.0),
        });
    // Pausing, following the host: asks the host.
    if let Some(asked) = player.as_ref().and_then(|p| p["asked"].as_str()) {
        let ask = if asked == "play" {
            crate::party::Ask::Play
        } else {
            crate::party::Ask::Pause
        };
        app.party_action(PartyAction::Ask(ask));
    }
    // The chat's lines and the party's news, over the player if it's open
    // (else the app's page says them); the chat isn't on screen then.
    super::party::look(app, watching.is_some());
    // (The last few, if they came all at once.)
    let mut notes = app.party_notes();
    notes.drain(..notes.len().saturating_sub(3));
    let say = (watching.is_some() && !notes.is_empty()).then(|| notes.join("\n"));
    let mut control = match app.party_player(watching) {
        Some(PlayerCmd::Open {
            series,
            episode,
            at,
            playing,
            speed,
        }) => {
            // Straight to the phone's player (the web UI sleeps while one's
            // open); unless it's only known later, then through the UI.
            let slot: Arc<Mutex<(bool, Option<Value>)>> = Arc::default();
            let (s, emit) = (slot.clone(), core.emit.clone());
            let deliver: Deliver = Arc::new(move |p| {
                let mut s = s.lock().unwrap();
                if s.0 {
                    emit("play", p);
                } else {
                    s.1 = Some(p);
                }
            });
            open(
                app,
                core,
                series,
                episode,
                Some((at, playing, speed)),
                deliver,
            );
            let mut s = slot.lock().unwrap();
            s.0 = true;
            if let Some(p) = s.1.take() {
                return json!({"active": true, "control": Value::Null, "play": p});
            }
            Value::Null
        }
        Some(PlayerCmd::Seek(to)) => json!({"seek": to}),
        Some(PlayerCmd::Speed(speed)) => json!({"speed": speed}),
        Some(PlayerCmd::Pause) => json!({"paused": true}),
        Some(PlayerCmd::Play) => json!({"paused": false}),
        Some(PlayerCmd::Close) => {
            to_party(app);
            json!({"close": true})
        }
        None => Value::Null,
    };
    if let Some(say) = say {
        if control.is_null() {
            control = json!({});
        }
        control["say"] = json!(say);
    }
    json!({"active": app.party.role.is_some(), "control": control})
}
