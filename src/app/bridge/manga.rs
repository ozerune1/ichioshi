//! Manga: a manga's page, and the manga library.

use serde_json::{Value, json};

use super::ui::Ui;
use crate::app::Action;
use crate::app::manga_ui::{MangaAction, MangaPage, facts};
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
        "chapters_note": "Reading here, and saving chapters to read offline, come next. Until \
                          then, AniList's page has where to read it.",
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
