//! Manga: a manga's page, and the manga library.

use serde_json::{Value, json};

use super::ui::Ui;
use crate::app::Action;
use crate::app::discover_ui::Loaded;
use crate::app::manga_ui::{MangaAction, MangaPage, facts};
use crate::app::reader_ui::ReaderAction;
use crate::manga::ReadMode;
use crate::media::MediaKind;

/// A manga's page: what it is, the library, your lists, what AniList's
/// users recommend.
pub(super) fn page(ui: &mut Ui, mp: &MangaPage) -> Value {
    let app = ui.app;
    let m = &mp.media;
    let id = m.id;
    let details = app.details(id);
    let url = MediaKind::Manga.anilist_url(id);
    let anilist = ui.edit(move |app| app.ctx.open_url(&url));
    let library = match app.manga.library.find(id) {
        Some(s) => json!({
            "in": true,
            "folder": s.folder.display().to_string(),
            "remove": ui.button("Remove", Some(Action::Manga(MangaAction::Remove(id)))),
        }),
        None => json!({
            "in": false,
            "add": ui.button("+  Add to library", Some(Action::Manga(MangaAction::Add))),
        }),
    };
    let genres = if m.genres.is_empty() {
        details.map(|d| d.genres.clone()).unwrap_or_default()
    } else {
        m.genres.clone()
    };
    json!({
        "kind": "manga",
        "id": id,
        "title": m.title(),
        "alt": m.romaji.clone().filter(|r| r != m.title()).or(m.native.clone())
            .or(details.and_then(|d| d.native.clone())),
        "cover": m.cover.clone().or(details.and_then(|d| d.cover.clone())),
        "banner": m.banner.clone().or(details.and_then(|d| d.banner.clone())),
        "facts": facts(m, details),
        "genres": genres.into_iter().take(6).collect::<Vec<_>>(),
        "links": [{"label": "AniList ↗", "id": anilist}],
        "description": details.and_then(|d| d.description.clone()),
        "staff": details
            .map(|d| d.staff.iter().map(|(n, r)| json!({"name": n, "role": r})).collect::<Vec<_>>())
            .unwrap_or_default(),
        "library": library,
        "lists": super::series::lists(ui, id),
        "chapters": chapters(ui, id),
        "recommended": super::series::recommended(ui, id),
    })
}

/// The manga library: posters with your lists' statuses, how much is read.
pub(super) fn library(ui: &mut Ui) -> Value {
    let app = ui.app;
    let mut order: Vec<&crate::manga::MangaSeries> = app.manga.library.series.iter().collect();
    order.sort_by(|x, y| y.added.cmp(&x.added).then(x.title().cmp(y.title())));
    let cards: Vec<Value> = order
        .iter()
        .map(|s| {
            let id = s.anilist_id;
            let entry = app.tracking.shown_of(MediaKind::Manga, id);
            let total = s.chapter_count();
            let line = match (entry.map(|e| e.progress), total) {
                (Some(p), Some(t)) if p > 0 => format!("{p} of {t} chapters read"),
                (Some(p), None) if p > 0 => format!("{p} chapters read"),
                (_, Some(t)) => format!("{} · {t} chapters", s.kind_name()),
                (_, None) => s.kind_name().to_owned(),
            };
            json!({
                "id": id,
                "title": s.title(),
                "cover": s.cover.clone().or(s.details.as_ref().and_then(|d| d.cover.clone())),
                "line": line,
                "type": s.kind_name(),
                "adult": s.adult,
                "status": entry.map(|e| json!({
                    "name": e.status.label(MediaKind::Manga),
                    "key": format!("{:?}", e.status).to_lowercase(),
                })),
                "open": ui.act(Action::Manga(MangaAction::OpenSaved(id))),
            })
        })
        .collect();
    let adult_tab = app.adult_on() && !app.settings.adult_lists && order.iter().any(|s| s.adult);
    json!({
        "kind": "manga_library",
        "summary": format!("{} manga", order.len()),
        "series": cards,
        "lists": app.tracking.any(),
        "adult_tab": adult_tab,
        "discover": ui.button("✦  Discover manga", Some(Action::GoDiscover)),
    })
}

/// A manga's chapters on MangaDex: carry on, or any of them.
fn chapters(ui: &mut Ui, id: u64) -> Value {
    let app = ui.app;
    let refresh = ui.button(
        "Look again",
        Some(Action::Reader(ReaderAction::Refresh(id))),
    );
    let list = match app.reader.chapters.get(&id).map(|(l, _)| l) {
        None | Some(Loaded::Loading) => return json!({"text": "Looking on MangaDex…"}),
        Some(Loaded::Failed(e)) => {
            return json!({"text": format!("Couldn't read MangaDex: {e}"), "error": true, "refresh": refresh});
        }
        Some(Loaded::Ready(l)) => l,
    };
    if list.title.is_none() {
        return json!({
            "text": "MangaDex hasn't got it (or hasn't linked it to AniList), so it can't be read \
                     here. AniList's page says where it's published.",
            "refresh": refresh,
        });
    }
    let lang = crate::mangadex::language_name(&list.lang);
    if list.chapters.is_empty() {
        return json!({
            "text": format!("MangaDex has no chapters of it to read (licensed manga often have none there): {lang} or English."),
            "refresh": refresh,
        });
    }
    let mut note = format!("{} on MangaDex, in {lang}", list.chapters.len());
    if list.fallback {
        note += " (none in yours)";
    }
    let carry_on = app.next_to_read(id).map(|next| {
        let mark = app
            .read_mark(id, &next.key())
            .filter(|m| !m.done && m.page > 0);
        let label = match mark {
            Some(m) => format!("▶  Continue {} · page {}", next.label(), m.page + 1),
            None if app
                .manga
                .library
                .find(id)
                .is_some_and(|s| !s.read.is_empty()) =>
            {
                format!("▶  Read {}", next.label())
            }
            None => format!("▶  Start reading · {}", next.label()),
        };
        (label, next.key())
    });
    let rows: Vec<(String, String, Option<String>, bool, bool, String)> = list
        .chapters
        .iter()
        .map(|c| {
            let mark = app.read_mark(id, &c.key());
            let state = match (mark, &c.external) {
                (_, Some(_)) => Some("On its publisher's site ↗".to_owned()),
                (Some(m), _) if m.done => Some("✓ Read".to_owned()),
                (Some(m), _) if m.page > 0 => Some(format!("Page {} of {}", m.page + 1, m.pages)),
                _ => None,
            };
            let mut what = c.label();
            if let Some(t) = &c.title {
                what = format!("{what} · {t}");
            }
            let mut by = Vec::new();
            if let Some(g) = &c.group {
                by.push(g.clone());
            }
            if let Some(d) = &c.published {
                by.push(d.chars().take(10).collect::<String>());
            }
            (
                what,
                by.join(" · "),
                state,
                mark.is_some_and(|m| m.done),
                c.external.is_some(),
                c.key(),
            )
        })
        .collect();
    let list: Vec<Value> = rows
        .into_iter()
        .map(|(what, by, state, read, external, key)| {
            json!({
                "label": what, "by": by, "state": state, "read": read, "external": external,
                "open": ui.act(Action::Reader(ReaderAction::Open { id, key })),
            })
        })
        .collect();
    json!({
        "note": note,
        "continue": carry_on.map(|(label, key)| ui.button(label, Some(Action::Reader(ReaderAction::Open { id, key })))),
        "refresh": refresh,
        "list": list,
    })
}

/// The chapter being read, over everything: its pages (by the "pages"
/// addresses), the page shown, and what turns them.
pub(super) fn reader(ui: &mut Ui) -> Value {
    let app = ui.app;
    let Some(r) = &app.reader.reading else {
        return Value::Null;
    };
    let act = |a: ReaderAction| Action::Reader(a);
    let (count, state) = match &r.count {
        Loaded::Loading => (
            Value::Null,
            json!({"text": "Finding the pages on MangaDex…"}),
        ),
        Loaded::Failed(e) => (
            Value::Null,
            json!({"text": format!("Couldn't get the pages: {e}"), "error": true,
                   "retry": ui.act(act(ReaderAction::Retry))}),
        ),
        Loaded::Ready(n) => (json!(n), Value::Null),
    };
    let next = app.reader.list(r.id).and_then(|l| {
        let i = l.chapters.iter().position(|c| c.key() == r.chapter.key())?;
        l.chapters.get(i + 1).map(|c| c.label())
    });
    let mut label = r.chapter.label();
    if let Some(t) = &r.chapter.title {
        label = format!("{label} · {t}");
    }
    let modes: Vec<Value> = ReadMode::ALL
        .into_iter()
        .map(|m| json!({"label": m.name(), "on": r.mode == m, "id": ui.act(act(ReaderAction::Mode(m)))}))
        .collect();
    json!({
        "title": r.title,
        "chapter": label,
        "token": r.token(),
        "count": count,
        "state": state,
        "at": r.at,
        "end": r.at_end(),
        "mode": match r.mode {
            ReadMode::Single => "single",
            ReadMode::Double => "double",
            ReadMode::Vertical => "vertical",
        },
        "rtl": r.rtl,
        "next": next,
        "on": ui.act(act(ReaderAction::Turn(1))),
        "back": ui.act(act(ReaderAction::Turn(-1))),
        "go": ui.input(|app, n| {
            if let Ok(n) = n.trim().parse::<usize>() {
                app.perform(Action::Reader(ReaderAction::Go(n)));
            }
        }),
        "modes": modes,
        "flip": ui.act(act(ReaderAction::Flip)),
        "next_chapter": ui.act(act(ReaderAction::Next)),
        "prev_chapter": ui.act(act(ReaderAction::Prev)),
        "close": ui.act(act(ReaderAction::Close)),
    })
}
