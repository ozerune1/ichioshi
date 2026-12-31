//! Downloads: Sonarr's and Radarr's queues (on your servers), episodes
//! being saved offline, and what's downloading on the phone itself.

use std::collections::HashMap;

use librqbit::TorrentStatsState;
use serde_json::{Value, json};

use super::ui::Ui;
use crate::app::downloads_play::CardFile;
use crate::app::offline_ui::{OfflineAction, Saving};
use crate::app::servers_ui::{ServersAction, ago};
use crate::app::{Action, EngineState, Picked, fmt_bytes, fmt_duration, fmt_speed};
use crate::engine::TorrentHandle;
use crate::servers::arr::{Kind, Queued};

/// Things picked (to remove together): each card's key, and what it is.
type Picks = HashMap<String, Picked>;

pub(super) fn page(ui: &mut Ui) -> Value {
    let app = ui.app;
    let mut picks = Picks::new();
    let mut sections = Vec::new();
    if app.servers_mode() {
        let s = &app.servers;
        for kind in [Kind::Sonarr, Kind::Radarr] {
            let set = match kind {
                Kind::Sonarr => s.config.sonarr.is_set(),
                Kind::Radarr => s.config.radarr.is_set(),
            };
            if !set {
                continue;
            }
            let items: Vec<&Queued> = s
                .queue
                .iter()
                .filter(|(k, _)| *k == kind)
                .map(|(_, q)| q)
                .collect();
            let cards: Vec<Value> = items
                .iter()
                .map(|q| {
                    let key = format!("q{}{}", kind.name(), q.id);
                    picks.insert(key.clone(), Picked::Queued(kind, q.id));
                    queued(ui, kind, q, key)
                })
                .collect();
            sections.push(json!({
                "title": kind.name(),
                "note": match items.len() { 1 => "1 in queue".to_owned(), n => format!("{n} in \
                                                                                        queue") },
                "empty": items.is_empty().then(|| format!("Nothing in {}'s queue.", kind.name())),
                "cards": cards,
                "queue": true,
            }));
        }
        let saving = &app.offline.jobs;
        if !saving.is_empty() {
            let cards: Vec<Value> = saving.iter().map(|j| offline(ui, j)).collect();
            sections.push(json!({
                "title": "Saving offline",
                "note": format!("{} from Jellyfin", saving.len()),
                "cards": cards,
            }));
        }
    }
    // What's downloading here.
    let usenet = app.usenet.manager.views();
    let debrid = app.debrid.manager.views();
    let streams = app.streams.views();
    let chapters = app.manga.jobs.views();
    let torrents = app.engine().map(|e| e.torrents()).unwrap_or_default();
    let mut own = Vec::new();
    for v in &usenet {
        let key = format!("u{}", v.job.id);
        picks.insert(key.clone(), Picked::Usenet(v.job.id));
        own.push(usenet_card(ui, v, key));
    }
    for v in &debrid {
        let key = format!("d{}", v.job.id);
        picks.insert(key.clone(), Picked::Debrid(v.job.id));
        own.push(debrid_card(ui, v, key));
    }
    for v in &streams {
        let key = format!("s{}", v.job.id);
        picks.insert(key.clone(), Picked::Stream(v.job.id));
        own.push(stream_card(ui, v, key));
    }
    for v in &chapters {
        let key = format!("m{}", v.job.id);
        picks.insert(key.clone(), Picked::Chapter(v.job.id));
        own.push(chapter_card(ui, v, key));
    }
    // (Visual novels' games, by visual novel.)
    let mut games: Vec<u32> = app.vn.downloads.keys().copied().collect();
    games.sort_unstable();
    for id in games {
        let key = format!("g{id}");
        picks.insert(key.clone(), Picked::Game(id));
        own.push(game_card(ui, id, key));
    }
    for (id, handle) in torrents.iter().rev() {
        let key = format!("t{id}");
        picks.insert(key.clone(), Picked::Torrent(*id));
        own.push(torrent_card(ui, *id, handle, key));
    }
    let order = match (app.usenet.active(), app.debrid.service()) {
        (true, Some(s)) => format!("from Usenet first, then {s}"),
        (true, None) => "from Usenet first, then BitTorrent".to_owned(),
        (false, Some(s)) => format!("via {s}"),
        (false, None) => "as torrents · not seeded, except in a watch party".to_owned(),
    };
    let mut notes = Vec::new();
    match &app.engine {
        EngineState::Starting => {
            notes.push(json!({"text": "Restoring downloads…", "tone": "muted"}))
        }
        EngineState::Failed(e) => {
            notes.push(json!({"text": format!("The torrent engine failed: {e}"), "tone": "error"}))
        }
        EngineState::WaitingForVpn(reason) => notes.push(json!({"text": reason, "tone": "warn"})),
        _ => {}
    }
    if !own.is_empty() || !app.servers_mode() {
        sections.push(json!({
            "title": if app.servers_mode() { "On this phone" } else { "" },
            "note": format!("{} active · {order}", app.active_downloads()),
            "cards": own,
            "empty": (own.is_empty() && !matches!(app.engine, EngineState::Starting | EngineState::WaitingForVpn(_)))
                .then(|| "Nothing downloading. Finished downloads go into your library.".to_owned()),
        }));
    }
    let summary = if app.servers_mode() {
        let s = &app.servers;
        format!(
            "{} queued on your servers · {}",
            s.queue.len(),
            match s.queue_read {
                Some(t) => format!("updated {}", ago(t)),
                None => "updating…".into(),
            }
        )
    } else {
        format!("{} active · {order}", app.active_downloads())
    };
    let set_up = (app.servers_mode() && !app.servers.config.any())
        .then(|| "Set up Sonarr or Radarr in More › Library to see their queues.".to_owned());
    let remove = ui.input(move |app, keys| {
        let items: Vec<Picked> = keys
            .split(',')
            .filter_map(|k| picks.get(k).cloned())
            .collect();
        if !items.is_empty() {
            app.perform(Action::AskRemoveMany(items));
        }
    });
    json!({
        "kind": "downloads",
        "summary": summary,
        "set_up": set_up,
        "notes": notes,
        "sections": sections,
        "remove_many": remove,
    })
}

fn queue_status(q: &Queued) -> (&'static str, &'static str) {
    let failed = q.state.starts_with("failed") || q.status == "failed";
    let s = match (q.state.as_str(), q.status.as_str()) {
        _ if failed => "Failed",
        ("importPending", _) => "Waiting to import",
        ("importing", _) => "Importing",
        ("imported", _) => "Imported",
        (_, "queued") => "Queued",
        (_, "paused") => "Paused",
        (_, "delay") => "Delayed (by a delay profile)",
        (_, "completed") => "Downloaded",
        (_, "warning") => "Downloading (warning)",
        _ => "Downloading",
    };
    let tone = if failed {
        "error"
    } else if q.problem.is_some() || q.state == "importPending" {
        "warn"
    } else {
        "good"
    };
    (s, tone)
}

/// "00:12:34" (or "1.02:03:04", with days) as "12 min left".
fn time_left(t: &str) -> Option<String> {
    let (days, hms) = match t.split_once('.') {
        Some((d, rest)) if !d.contains(':') => (d.parse::<u64>().ok()?, rest),
        _ => (0, t),
    };
    let mut p = hms.split(':').map(|x| x.parse::<f64>().ok());
    let (h, m, s) = (p.next()??, p.next()??, p.next()??);
    let secs = days as f64 * 86_400.0 + h * 3600.0 + m * 60.0 + s;
    Some(format!("{} left", fmt_duration(secs)))
}

fn queued(ui: &mut Ui, kind: Kind, q: &Queued, key: String) -> Value {
    let app = ui.app;
    let found = crate::servers::build::queued_episode(&app.library.series, kind, q);
    let series = found.map(|(s, _)| s);
    let title = series
        .map(|s| s.title().to_owned())
        .or_else(|| q.show.clone())
        .unwrap_or_else(|| q.title.clone());
    let which = match (found, kind) {
        (_, Kind::Radarr) => "Movie".to_owned(),
        (Some((_, n)), _) => format!("Episode {n}"),
        (None, _) => match (q.season, q.number) {
            (Some(s), Some(e)) => format!("S{s:02}E{e:02}"),
            _ => "Episode".to_owned(),
        },
    };
    let which = match &q.episode_title {
        Some(t) if kind == Kind::Sonarr => format!("{which} · {t}"),
        _ => which,
    };
    let (status, tone) = queue_status(q);
    let mut detail = vec![format!("{:.0}%", q.fraction() * 100.0), status.to_owned()];
    if let Some(t) = q.time_left.as_deref().and_then(time_left)
        && q.left > 0.0
    {
        detail.push(t);
    }
    if q.size > 0.0 {
        detail.push(fmt_bytes(q.size as u64));
    }
    if let Some(quality) = &q.quality {
        detail.push(quality.clone());
    }
    if let Some(client) = &q.client {
        detail.push(match q.protocol.as_str() {
            "" => client.clone(),
            p => format!("{client} ({p})"),
        });
    }
    let mut buttons = Vec::new();
    if let Some(s) = series {
        buttons.push(ui.button("Open series", Some(Action::OpenSeries(s.anilist_id))));
    }
    if let Some(d) = q
        .download_id
        .clone()
        .filter(|_| q.state.starts_with("import") || q.problem.is_some())
    {
        buttons.push(ui.button(
            "Import…",
            Some(Action::Import(crate::app::import_ui::ImportAction::Open {
                kind,
                owner: q.owner,
                anilist: series.map(|s| s.anilist_id),
                download: Some(d),
            })),
        ));
    }
    let remove = ui.button(
        "Remove…",
        Some(Action::Servers(ServersAction::AskRemoveQueued {
            kind,
            id: q.id,
            title: q.title.clone(),
        })),
    );
    json!({
        "key": key,
        "source": kind.name(),
        "tone": tone,
        "title": title,
        "which": which,
        "fraction": q.fraction(),
        "detail": detail.join(" · "),
        "release": q.title,
        "problem": q.problem,
        "cover": series.and_then(|s| s.cover.clone().or(s.details.as_ref().and_then(|d| d.cover.clone()))),
        "buttons": buttons,
        "remove": remove,
    })
}

fn offline(ui: &mut Ui, j: &crate::app::offline_ui::OfflineJob) -> Value {
    let app = ui.app;
    let series = app.library.find(j.anilist);
    let len = j.len.load(std::sync::atomic::Ordering::Relaxed);
    let have = j.have.load(std::sync::atomic::Ordering::Relaxed);
    let speed = *j.speed.lock().unwrap();
    let note = j.note();
    let (status, tone) = match &j.state {
        Saving::Waiting => ("Waiting".to_owned(), "muted"),
        // (Tried again by itself, a while after the connection dropped.)
        Saving::Getting if note.is_some() => {
            let note = note.unwrap_or_default();
            if len == 0 {
                (note, "warn")
            } else {
                (format!("{:.0}% · {note}", j.fraction() * 100.0), "warn")
            }
        }
        Saving::Getting if len == 0 => ("Requesting it from Jellyfin…".to_owned(), "accent"),
        Saving::Getting => {
            let mut s = format!(
                "{:.0}% · {} of {}",
                j.fraction() * 100.0,
                fmt_bytes(have),
                fmt_bytes(len)
            );
            if speed > 0.0 {
                s += &format!(
                    " · {} · {} left",
                    fmt_speed(speed / 1_048_576.0),
                    fmt_duration((len - have.min(len)) as f64 / speed)
                );
            }
            (s, "accent")
        }
        Saving::Failed(e) => (format!("Couldn't save it: {e}"), "error"),
    };
    let mut buttons = Vec::new();
    if matches!(j.state, Saving::Failed(_)) {
        buttons.push(ui.button("Retry", Some(Action::Offline(OfflineAction::Retry(j.id)))));
    }
    buttons.push(ui.button("Stop", Some(Action::Offline(OfflineAction::Cancel(j.id)))));
    json!({
        "source": "Jellyfin",
        "tone": tone,
        "title": series.map_or("An episode", |s| s.title()),
        "which": format!("Episode {}", j.episode),
        "fraction": j.fraction(),
        "detail": status,
        "cover": series.and_then(|s| s.cover.clone().or(s.details.as_ref().and_then(|d| d.cover.clone()))),
        "buttons": buttons,
    })
}

/// Pause or resume, files, remux, remove (keeping or deleting).
#[allow(clippy::too_many_arguments)]
fn tools(
    ui: &mut Ui,
    anime: bool,
    pause: Option<Action>,
    resume: Option<(&'static str, Action)>,
    files: Action,
    remux: Action,
    remove: Action,
    delete: Action,
) -> Vec<Value> {
    let mut b = Vec::new();
    if let Some(a) = pause {
        b.push(ui.button("Pause", Some(a)));
    }
    if let Some((label, a)) = resume {
        b.push(ui.button(label, Some(a)));
    }
    // A manga's download: no episodes, nothing to remux.
    if anime {
        b.push(ui.button("Episodes…", Some(files)));
        b.push(ui.button("Remux…", Some(remux)));
    }
    b.push(ui.button("Remove", Some(remove)));
    b.push(json!({"danger": true, "label": "Delete…", "id": ui.act(delete)}));
    b
}

#[allow(clippy::too_many_arguments)]
fn card(
    ui: &mut Ui,
    key: String,
    source: &str,
    tone: &str,
    name: &str,
    // What it's for (its cover's): its info hash, where it's going, the
    // manga it's a chapter of.
    whose: (&str, Option<&std::path::Path>, Option<u64>),
    fraction: f32,
    detail: String,
    error: Option<String>,
    note: Option<String>,
    buttons: Vec<Value>,
    files: Vec<CardFile>,
) -> Value {
    // What's here of it plays, though the rest is still coming.
    let playable = ui.app.playable(&files);
    let play = (playable.next).map(|(label, play)| ui.button(label, Some(play)));
    let files: Vec<Value> = (files.into_iter().zip(playable.files))
        .map(|(f, play)| {
            let play = play.map(|p| ui.button("▶ Play", Some(p)));
            json!({"fraction": f.fraction, "path": f.name, "play": play})
        })
        .collect();
    json!({
        "key": key,
        "source": source,
        "tone": tone,
        "title": name,
        "play": play,
        "fraction": fraction,
        "detail": detail,
        "problem": error,
        "note": note,
        "cover": ui.app.download_cover(whose.0, whose.1, whose.2),
        "buttons": buttons,
        "files": files,
    })
}

fn torrent_card(
    ui: &mut Ui,
    id: crate::engine::TorrentId,
    handle: &TorrentHandle,
    key: String,
) -> Value {
    let stats = handle.stats();
    let name = handle.name().unwrap_or_else(|| format!("Torrent #{id}"));
    let state = match &stats.state {
        TorrentStatsState::Initializing { .. } => "Checking files",
        _ if stats.finished => "Done · not seeding",
        TorrentStatsState::Live => "Downloading",
        TorrentStatsState::Paused => "Paused",
        TorrentStatsState::Error => "Error",
    };
    let fraction = if stats.total_bytes == 0 {
        0.0
    } else {
        stats.progress_bytes as f32 / stats.total_bytes as f32
    };
    let mut detail = format!(
        "{} of {} · {state}",
        fmt_bytes(stats.progress_bytes),
        fmt_bytes(stats.total_bytes)
    );
    if let Some(live) = &stats.live
        && !stats.finished
    {
        detail.push_str(&format!(" · {}", fmt_speed(live.download_speed.mbps)));
        if let Some(eta) = &live.time_remaining {
            detail.push_str(&format!(" · {eta} left"));
        }
        detail.push_str(&format!(
            " · {}",
            crate::app::counted(live.snapshot.peer_stats.live, "peer")
        ));
    }
    let (pause, resume) = match stats.state {
        _ if stats.finished => (None, None),
        TorrentStatsState::Live => (Some(Action::Pause(handle.clone())), None),
        TorrentStatsState::Paused | TorrentStatsState::Error => {
            (None, Some(("Resume", Action::Resume(handle.clone()))))
        }
        TorrentStatsState::Initializing { .. } => (None, None),
    };
    let files = CardFile::of_torrent(handle);
    let anime = !ui.app.in_book_folders(handle.output_folder());
    let buttons = tools(
        ui,
        anime,
        pause,
        resume,
        Action::EditFiles(handle.clone()),
        Action::OpenRemux(handle.clone()),
        Action::Remove {
            id,
            delete_files: false,
        },
        Action::AskDelete {
            id,
            name: name.clone(),
        },
    );
    let hash = handle.info_hash().as_string().to_ascii_lowercase();
    card(
        ui,
        key,
        "BitTorrent",
        "blue",
        &name,
        (&hash, Some(handle.output_folder()), None),
        fraction,
        detail,
        stats.error.clone(),
        None,
        buttons,
        files,
    )
}

/// An 18+ episode from a streaming site.
/// A visual novel's game being downloaded (from GOG, Steam, JAST…).
fn game_card(ui: &mut Ui, id: u32, key: String) -> Value {
    use crate::app::vn_ui::VnAction;
    let Some(d) = ui.app.vn.downloads.get(&id) else {
        return Value::Null;
    };
    let (from, fraction, detail) = (d.from, d.progress.fraction(), d.said());
    let entry = ui.app.vn.library.find(id);
    let title = entry.map_or_else(|| format!("Visual novel {id}"), |e| e.vn.title.clone());
    let folder = entry.map(|e| e.folder.clone());
    let buttons = vec![
        ui.button("Cancel", Some(Action::Vn(VnAction::CancelDownload(id)))),
        ui.button("Open page", Some(Action::Vn(VnAction::OpenSaved(id)))),
    ];
    card(
        ui,
        key,
        from,
        "accent",
        &title,
        ("", folder.as_deref(), None),
        fraction,
        detail,
        None,
        None,
        buttons,
        Vec::new(),
    )
}

/// A manga chapter being saved (from MangaDex, or another site).
fn chapter_card(ui: &mut Ui, v: &crate::manga::jobs::View, key: String) -> Value {
    use crate::app::manga_ui::MangaAction;
    use crate::manga::jobs::Phase;
    let job = &v.job;
    let id = job.id;
    let site = crate::manga::jobs::source(&job.chapter);
    let detail = crate::manga::jobs::detail(v, " · ");
    let manga = |a: MangaAction| Some(Action::Manga(a));
    let mut buttons = Vec::new();
    match &v.live.phase {
        Phase::Queued | Phase::Starting | Phase::Downloading => {
            buttons.push(ui.button("Pause", manga(MangaAction::JobPause(id))))
        }
        Phase::Paused => buttons.push(ui.button("Resume", manga(MangaAction::JobResume(id)))),
        Phase::Failed(_) => buttons.push(ui.button("Retry", manga(MangaAction::JobResume(id)))),
        Phase::Done => {}
    }
    buttons.push(ui.button(
        "Remove",
        manga(MangaAction::JobRemove {
            job: id,
            delete_files: false,
        }),
    ));
    let fraction = v.live.fraction();
    card(
        ui,
        key,
        site,
        "warn",
        &format!("{} · {}", job.series, job.chapter.label()),
        ("", Some(&job.folder), Some(job.anilist)),
        fraction,
        detail,
        match &v.live.phase {
            Phase::Failed(e) => Some(e.clone()),
            _ => None,
        },
        None,
        buttons,
        vec![CardFile::new(fraction, job.file_name(), &job.folder)],
    )
}

fn stream_card(ui: &mut Ui, v: &crate::streams::View, key: String) -> Value {
    use crate::streams::Phase;
    let job = &v.job;
    let id = job.id;
    let site = job.episode.site.name();
    let have = v.live.done;
    let sizes = match v.live.total {
        Some(t) => format!("{} of {}", fmt_bytes(have), fmt_bytes(t)),
        None => fmt_bytes(have),
    };
    let detail = match &v.live.phase {
        // (Waiting to be tried again by itself: why, and when.)
        Phase::Starting | Phase::Downloading if v.live.note.is_some() => {
            format!("{sizes} · {}", v.live.note.as_deref().unwrap_or_default())
        }
        Phase::Queued => "Waiting for earlier episodes".to_owned(),
        Phase::Starting => format!("Loading the page on {site}…"),
        Phase::Downloading => format!("{sizes} · Downloading from {site}"),
        Phase::Done => format!("{sizes} · Done · from {site}"),
        Phase::Paused => format!("{sizes} · Paused"),
        Phase::Failed(_) => sizes,
    };
    let mut buttons = Vec::new();
    match &v.live.phase {
        Phase::Queued | Phase::Starting | Phase::Downloading => {
            buttons.push(ui.button("Pause", Some(Action::StreamPause(id))))
        }
        Phase::Paused => buttons.push(ui.button("Resume", Some(Action::StreamResume(id)))),
        Phase::Failed(_) => buttons.push(ui.button("Retry", Some(Action::StreamResume(id)))),
        Phase::Done => {}
    }
    buttons.push(ui.button(
        "Remove",
        Some(Action::StreamRemove {
            id,
            delete_files: false,
        }),
    ));
    let fraction = v.live.fraction().unwrap_or(0.0);
    card(
        ui,
        key,
        site,
        "accent",
        &job.stem(),
        ("", Some(&job.folder), None),
        fraction,
        detail,
        match &v.live.phase {
            Phase::Failed(e) => Some(e.clone()),
            _ => None,
        },
        None,
        buttons,
        vec![CardFile {
            fraction,
            name: job.episode.title.clone(),
            // (Known once it's done.)
            path: job.file.clone().unwrap_or_default(),
        }],
    )
}

fn debrid_card(ui: &mut Ui, v: &crate::debrid::jobs::View, key: String) -> Value {
    use crate::debrid::jobs::Phase;
    let job = &v.job;
    let service = job.provider.name();
    let total = job.wanted_bytes();
    let have = v.have_bytes();
    let local = if total == 0 {
        0.0
    } else {
        have as f32 / total as f32
    };
    let sizes = format!("{} of {}", fmt_bytes(have), fmt_bytes(total));
    let (fraction, detail) = match &v.live.phase {
        Phase::Adding => (0.0, format!("Sending to {service}…")),
        Phase::Remote {
            status,
            progress,
            speed,
            seeders,
        } => {
            let mut d = format!("{service} is downloading it");
            if !status.is_empty() {
                d.push_str(&format!(" · {status}"));
            }
            if let Some(s) = speed.filter(|s| *s > 0) {
                d.push_str(&format!(" · {}", fmt_speed(s as f64 / 1_048_576.0)));
            }
            if let Some(n) = seeders {
                d.push_str(&format!(" · {}", crate::app::counted(*n, "seeder")));
            }
            (progress.unwrap_or(0.0), d)
        }
        Phase::Downloading => {
            let mut d = format!("{sizes} · Downloading from {service}");
            if v.live.speed > 0.0 {
                d.push_str(&format!(" · {}", fmt_speed(v.live.speed / 1_048_576.0)));
                let left = total.saturating_sub(have) as f64 / v.live.speed;
                d.push_str(&format!(" · {} left", fmt_duration(left)));
            }
            (local, d)
        }
        Phase::Done => (local, format!("{sizes} · Done · via {service}")),
        Phase::Paused => (local, format!("{sizes} · Paused")),
        Phase::Failed(_) => (local, sizes),
    };
    let (pause, resume) = match &v.live.phase {
        Phase::Adding | Phase::Remote { .. } | Phase::Downloading => {
            (Some(Action::DebridPause(job.id)), None)
        }
        Phase::Paused => (None, Some(("Resume", Action::DebridResume(job.id)))),
        Phase::Failed(_) => (None, Some(("Retry", Action::DebridResume(job.id)))),
        Phase::Done => (None, None),
    };
    let files = job
        .files
        .iter()
        .enumerate()
        .filter(|(_, f)| f.wanted)
        .map(|(i, f)| {
            let fraction = if f.len == 0 {
                1.0
            } else {
                v.live.have[i] as f32 / f.len as f32
            };
            CardFile::new(fraction, f.path.clone(), &job.output_folder)
        })
        .collect();
    let anime = !ui.app.in_book_folders(&job.output_folder);
    let buttons = tools(
        ui,
        anime,
        pause,
        resume,
        Action::DebridEditFiles(job.id),
        Action::DebridOpenRemux(job.id),
        Action::DebridRemove {
            id: job.id,
            delete_files: false,
        },
        Action::DebridAskDelete {
            id: job.id,
            name: job.name.clone(),
        },
    );
    let error = match &v.live.phase {
        Phase::Failed(e) => Some(e.clone()),
        _ => None,
    };
    card(
        ui,
        key,
        service,
        "accent",
        &job.name,
        (&job.info_hash, Some(&job.output_folder), None),
        fraction,
        detail,
        error,
        v.live.note.clone(),
        buttons,
        files,
    )
}

fn usenet_card(ui: &mut Ui, v: &crate::usenet::jobs::View, key: String) -> Value {
    use crate::usenet::jobs::Phase;
    let job = &v.job;
    let total = job.wanted_bytes();
    let have = v.have_bytes().min(total);
    let source = v.source().unwrap_or("Usenet");
    let fraction = if total == 0 {
        0.0
    } else {
        have as f32 / total as f32
    };
    let sizes = format!("{} of {}", fmt_bytes(have), fmt_bytes(total));
    let detail = match &v.live.phase {
        Phase::Queued => format!("{sizes} · Waiting for the previous download"),
        Phase::Fetching => format!("Getting the NZB from {source}"),
        Phase::Downloading => {
            let mut d = format!("{sizes} · Downloading from Usenet ({source})");
            if v.live.speed > 0.0 {
                d.push_str(&format!(" · {}", fmt_speed(v.live.speed / 1_048_576.0)));
                d.push_str(&format!(
                    " · {} left",
                    fmt_duration(total.saturating_sub(have) as f64 / v.live.speed)
                ));
            }
            d
        }
        Phase::Repairing(what) => format!("Repairing with PAR2: {what}"),
        Phase::Done => format!("{sizes} · Done · from Usenet ({source})"),
        Phase::Paused => format!("{sizes} · Paused"),
        Phase::Failed(_) => sizes,
    };
    let mut note = v.live.note.clone();
    if v.live.missing > 0 && !matches!(v.live.phase, Phase::Done) {
        note = Some(format!(
            "Missing from all of your providers: {}. PAR2 will repair the damage",
            crate::app::counted(v.live.missing, "article")
        ));
    }
    let (pause, resume) = match &v.live.phase {
        Phase::Queued | Phase::Fetching | Phase::Downloading | Phase::Repairing(_) => {
            (Some(Action::UsenetPause(job.id)), None)
        }
        Phase::Paused => (None, Some(("Resume", Action::UsenetResume(job.id)))),
        Phase::Failed(_) => (None, Some(("Retry", Action::UsenetResume(job.id)))),
        Phase::Done => (None, None),
    };
    let files = job
        .files
        .iter()
        .enumerate()
        .filter(|(_, f)| f.wanted)
        .map(|(i, f)| {
            let fraction = if f.len == 0 {
                1.0
            } else {
                (v.live.have[i] as f32 / f.len as f32).min(1.0)
            };
            CardFile::new(fraction, f.path.clone(), &job.output_folder)
        })
        .collect();
    let anime = !ui.app.in_book_folders(&job.output_folder);
    let buttons = tools(
        ui,
        anime,
        pause,
        resume,
        Action::UsenetEditFiles(job.id),
        Action::UsenetOpenRemux(job.id),
        Action::UsenetRemove {
            id: job.id,
            delete_files: false,
        },
        Action::UsenetAskDelete {
            id: job.id,
            name: job.name.clone(),
        },
    );
    let error = match &v.live.phase {
        Phase::Failed(e) => Some(e.clone()),
        _ => None,
    };
    card(
        ui,
        key,
        "Usenet",
        "good",
        &job.name,
        (&job.info_hash, Some(&job.output_folder), None),
        fraction,
        detail,
        error,
        note,
        buttons,
        files,
    )
}
