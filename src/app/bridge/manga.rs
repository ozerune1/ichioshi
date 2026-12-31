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
    let gallery = crate::manga::online::nhentai_gallery_of(id);
    let url = gallery.map_or_else(
        || MediaKind::Manga.anilist_url(id),
        crate::manga::online::nhentai_url,
    );
    let anilist = ui.edit(move |app| app.ctx.open_url(&url));
    let library = match app.manga.library.find(id) {
        Some(s) => json!({
            "in": true,
            "folder": s.folder.display().to_string(),
            "remove": ui.button("Remove", Some(Action::Manga(MangaAction::AskRemove(id)))),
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
        "links": [{"label": if gallery.is_some() { "nhentai ↗" } else { "AniList ↗" }, "id": anilist}],
        "description": details.and_then(|d| d.description.clone()),
        "staff": details
            .map(|d| d.staff.iter().map(|(n, r)| json!({"name": n, "role": r})).collect::<Vec<_>>())
            .unwrap_or_default(),
        "library": library,
        "lists": if gallery.is_some() { Value::Null } else { super::series::lists(ui, id) },
        "chapters": chapters(ui, id),
        "volumes": if gallery.is_some() { Value::Null } else { volumes(ui, mp) },
        "recommended": super::series::recommended(ui, id),
    })
}

/// The manga library: posters with your lists' statuses, how much is read.
pub(super) fn library(ui: &mut Ui) -> Value {
    let app = ui.app;
    // Manga, or novels: each its own of the library.
    let kind = app.kind();
    let noun = kind.name().to_lowercase();
    let mut order: Vec<&crate::manga::MangaSeries> = app.shown_books(kind).collect();
    order.sort_by(|x, y| y.added.cmp(&x.added).then(x.title().cmp(y.title())));
    let cards: Vec<Value> = order
        .iter()
        .map(|s| {
            let id = s.anilist_id;
            let entry = app.tracking.shown_of(MediaKind::Manga, id);
            let total = s.chapter_count();
            let line = match (entry.map(|e| e.progress), total) {
                (Some(p), Some(t)) if p > 0 => {
                    format!("{p} of {} read", crate::app::counted(t, "chapter"))
                }
                (Some(p), None) if p > 0 => format!("{} read", crate::app::counted(p, "chapter")),
                (_, Some(t)) => {
                    format!("{} · {}", s.kind_name(), crate::app::counted(t, "chapter"))
                }
                (_, None) => s.kind_name().to_owned(),
            };
            json!({
                "id": id,
                "title": s.title(),
                "cover": s.cover.clone().or(s.details.as_ref().and_then(|d| d.cover.clone())),
                "line": line,
                "type": s.kind_name(),
                "adult": s.is_adult(),
                "status": entry.map(|e| json!({
                    "name": e.status.label(MediaKind::Manga),
                    "key": format!("{:?}", e.status).to_lowercase(),
                })),
                "open": ui.act(Action::Manga(MangaAction::OpenSaved(id))),
            })
        })
        .collect();
    let adult_tab =
        app.adult_on() && !app.settings.adult_lists && order.iter().any(|s| s.is_adult());
    json!({
        "kind": "manga_library",
        "noun": noun,
        "summary": format!("{} {noun}", order.len()),
        "series": cards,
        "lists": app.tracking.any(),
        "trouble": super::series::list_trouble(ui),
        "adult_tab": adult_tab,
        "discover": ui.button(format!("✦  Discover {noun}"), Some(Action::GoDiscover)),
    })
}

/// A manga's chapters (MangaDex's, and those saved here): carry on, any
/// of them, or save them to read offline.
fn chapters(ui: &mut Ui, id: u64) -> Value {
    use crate::manga::jobs::Phase;
    let app = ui.app;
    let in_library = app.manga.library.find(id);
    let all = app.shown_chapters(id);
    let mut text = None;
    let mut error = false;
    let mut note = String::new();
    match app.reader.chapters.get(&id).map(|(l, _)| l) {
        _ if crate::manga::online::nhentai_gallery_of(id).is_some()
            || app.book_kind(id) == MediaKind::Novel => {}
        None | Some(Loaded::Loading) => text = Some("Checking MangaDex…".to_owned()),
        Some(Loaded::Failed(e)) => {
            text = Some(format!("Couldn't load MangaDex: {e}"));
            error = true;
        }
        Some(Loaded::Ready(l)) if l.title.is_none() => {
            text = Some(
                "MangaDex doesn't have this, or hasn't linked it to AniList. See its AniList page \
                 for where it's published."
                    .to_owned(),
            )
        }
        Some(Loaded::Ready(l)) if l.chapters.is_empty() => {
            text = Some(
                "MangaDex has no chapters to read for this. Licensed manga often aren't available \
                 there."
                    .to_owned(),
            )
        }
        Some(Loaded::Ready(l)) => {
            note = format!(
                "{} on MangaDex, in {}",
                l.chapters.len(),
                crate::mangadex::language_name(&l.lang)
            );
            if l.fallback {
                note += " (none in your language)";
            }
        }
    }
    // A novel's chapters online (a web novel's).
    match app.web_chapters_note(id) {
        Some((e, true)) => {
            text = Some(e);
            error = true;
        }
        Some((n, false)) => note = n,
        None => {}
    }
    let saved = app.manga.local(id).len();
    if saved > 0 {
        if !note.is_empty() {
            note += " · ";
        }
        note += &format!("{saved} saved");
    }
    let (from_torrents, nowhere) = app.torrent_notes(id);
    if let Some(t) = from_torrents {
        if !note.is_empty() {
            note += " · ";
        }
        note += &t;
    }
    let jobs: std::collections::HashMap<String, crate::manga::jobs::Live> = app
        .manga
        .jobs
        .views()
        .into_iter()
        .filter(|v| v.job.anilist == id)
        .map(|v| (v.job.chapter.id.clone(), v.live))
        .collect();
    let coming = app.coming_wants(id);
    let saveable = |c: &crate::mangadex::Chapter| {
        c.external.is_none()
            && !c.id.starts_with(crate::app::manga_ui::LOCAL)
            && app.manga.local_book(id, &c.key()).is_none()
            && !app.in_saved_volume(id, c)
            && !coming.iter().any(|w| w.covers(c))
            && !jobs
                .get(&c.id)
                .is_some_and(|l| l.active() || l.phase == Phase::Done)
    };
    let torrents = matches!(&app.page, crate::app::Page::Manga(mp)
        if mp.media.id == id && !mp.volumes.results.is_empty());
    let carry_on = app.next_to_read(id).map(|next| {
        let mark = app
            .read_mark(id, &next.key())
            .filter(|m| !m.done && m.page > 0);
        let label = match mark {
            Some(m) => format!("▶  Continue {} · page {}", next.label(), m.page + 1),
            None if in_library.is_some_and(|s| !s.read.is_empty()) => {
                format!("▶  Read {}", next.label())
            }
            None => format!("▶  Start reading · {}", next.label()),
        };
        (label, next.key())
    });
    let any_saveable = all.iter().any(saveable) || torrents;
    struct Row {
        label: String,
        by: String,
        state: Option<String>,
        read: bool,
        external: bool,
        saved: Option<String>,
        save: bool,
        /// Saved here: it can be deleted.
        delete: bool,
        key: String,
        /// A chapter of the volume above it.
        child: bool,
        /// A volume that opens out to its chapters: whether it's open.
        open: Option<bool>,
    }
    use crate::app::reader_ui::ListedKind;
    let listed = app.listed_chapters(id);
    let rows: Vec<Row> = listed
        .iter()
        .map(|item| {
            let c = &item.chapter;
            let child = matches!(item.kind, ListedKind::InVolume);
            let open = match item.kind {
                ListedKind::Volume { open, holds } if holds > 0 => Some(open),
                _ => None,
            };
            let key = c.key();
            let mark = app.read_mark(id, &key);
            let here = app.manga.local_book(id, &key).is_some();
            // Read: as you marked it; else read here (a chapter of a
            // volume: once the volume's read past it), or on your lists.
            let read = app.chapter_read(id, c, &all);
            let state = match mark {
                _ if read => Some("✓ Read".to_owned()),
                Some(m) if m.page > 0 => Some(format!("Page {} of {}", m.page + 1, m.pages)),
                _ if c.external.is_some() && !here && !app.in_saved_volume(id, c) => {
                    Some("Read on the publisher's site ↗".to_owned())
                }
                _ => None,
            };
            let saved = if child {
                None
            } else if here {
                Some("Saved".to_owned())
            } else if app.in_saved_volume(id, c) {
                Some(format!(
                    "In volume {} · saved",
                    c.volume.as_deref().unwrap_or_default()
                ))
            } else if coming.iter().any(|w| w.covers(c)) {
                Some("Downloading as a torrent".to_owned())
            } else {
                jobs.get(&c.id).map(|l| match &l.phase {
                    Phase::Queued => "Waiting to save".to_owned(),
                    Phase::Starting => "Saving…".to_owned(),
                    Phase::Downloading => format!("Saving {:.0}%", l.fraction() * 100.0),
                    Phase::Paused => "Saving paused".to_owned(),
                    Phase::Failed(_) => "Couldn't save".to_owned(),
                    Phase::Done => "Saved".to_owned(),
                })
            };
            let mut label = c.label();
            if c.number.is_none() && c.volume.is_some() {
                label = format!("Volume {}", c.volume.as_deref().unwrap_or_default());
            }
            if let Some(t) = &c.title {
                label = format!("{label} · {t}");
            }
            let mut by = Vec::new();
            if let Some(g) = &c.group {
                by.push(g.clone());
            }
            if let Some(d) = &c.published {
                by.push(d.chars().take(10).collect::<String>());
            }
            Row {
                label,
                by: by.join(" · "),
                state,
                read,
                external: c.external.is_some() && !here && !app.in_saved_volume(id, c),
                saved,
                save: saveable(c),
                delete: here && !child && in_library.is_some(),
                key,
                child,
                open,
            }
        })
        .collect();
    let list: Vec<Value> = rows
        .into_iter()
        .map(|r| {
            json!({
                "label": r.label, "by": r.by, "state": r.state, "read": r.read,
                "external": r.external, "saved": r.saved, "child": r.child, "expanded": r.open,
                "toggle": r.open.map(|_| ui.act(Action::Manga(MangaAction::ToggleVolume { id, key: r.key.clone() }))),
                // A tap marks it read or not.
                "mark": ui.act(Action::Manga(MangaAction::MarkRead { id, key: r.key.clone(), read: !r.read })),
                "save": r.save.then(|| ui.act(Action::Manga(MangaAction::Save { id, key: r.key.clone() }))),
                "delete": r.delete.then(|| ui.act(Action::Manga(MangaAction::AskDelete { id, key: r.key.clone() }))),
                "open": ui.act(Action::Reader(ReaderAction::Open { id, key: r.key })),
            })
        })
        .collect();
    json!({
        "title": app.book_list_title(id),
        "note": (!note.is_empty()).then_some(note),
        "text": text,
        "error": error,
        "continue": carry_on.map(|(label, key)| ui.button(label, Some(Action::Reader(ReaderAction::Open { id, key })))),
        "save_all": any_saveable.then(|| ui.button("↓  Save all", Some(Action::Manga(MangaAction::SaveAll(id))))),
        "save_unread": (any_saveable && app.anything_read(id) && app.book_kind(id) != MediaKind::Novel).then(|| ui.button("↓  Save unread", Some(Action::Manga(MangaAction::SaveUnread(id))))),
        "refresh": ui.button("Check again", Some(Action::Reader(ReaderAction::Refresh(id)))),
        "add_files": in_library.is_some().then(|| ui.button("Add files…", Some(Action::Manga(MangaAction::AddFiles(id))))),
        "folder": in_library.map(|s| app.folder_hint(id, &s.folder)),
        "list": list,
        "missing": nowhere,
    })
}

/// Its volumes as torrents (Nyaa's literature; Sukebei's for 18+ ones).
fn volumes(ui: &mut Ui, mp: &MangaPage) -> Value {
    let v = &mp.volumes;
    let site = if mp.media.adult { "Sukebei" } else { "Nyaa" };
    let text = match &v.error {
        Some(e) => Some(format!("Couldn't search {site}: {e}")),
        None if v.loading => Some(format!("Searching {site}…")),
        None if v.searched && v.results.is_empty() => {
            Some(format!("No results on {site} for “{}”.", v.query))
        }
        None => None,
    };
    let (shown, said) = ui.app.volume_rows(mp);
    let text = text.or(said);
    let rows: Vec<(usize, String, String)> = shown
        .into_iter()
        .map(|r| (r.index, r.item.title.clone(), r.facts))
        .collect();
    let list: Vec<Value> = rows
        .into_iter()
        .map(|(i, title, facts)| {
            json!({
                "title": title,
                "facts": facts,
                "choose": ui.act(Action::Manga(MangaAction::ChooseVolume(i))),
            })
        })
        .collect();
    json!({
        "note": format!("torrents on {site} · not seeded"),
        "query": ui.field(&v.query, |app, q| {
            if let crate::app::Page::Manga(mp) = &mut app.page {
                mp.volumes.query = q;
            }
        }),
        "search": ui.button(
            if v.loading { "Searching…" } else { "Search" },
            (!v.loading).then_some(Action::Manga(MangaAction::SearchVolumes)),
        ),
        "text": text,
        "error": v.error.is_some(),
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
            json!({"text": r.note.as_deref().unwrap_or("Loading pages from MangaDex…")}),
        ),
        Loaded::Failed(e) => (
            Value::Null,
            json!({"text": format!("Couldn't load the pages: {e}"), "error": true,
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
        "saved": r.saved,
        "count": count,
        "state": state,
        "at": r.at,
        "moves": r.moves,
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

/// A novel's volume being read, over everything: its part's blocks (text
/// set in spans, pictures by their "pages" address), where you were in it
/// (`place` changes when it should be put there: another part, another
/// size), its contents, and what moves on.
pub(super) fn novel(ui: &mut Ui) -> Value {
    use crate::app::novel_reader_ui::NovelAction;
    use crate::manga::epub::{Block, Span};
    let app = ui.app;
    let Some(r) = &app.reader.novel else {
        return Value::Null;
    };
    // (A symbol in the line: its picture's number.)
    let spans = |s: &[Span]| -> Vec<Value> {
        s.iter()
            .map(|x| match &x.image {
                Some(e) => json!({"t": "", "img": r.picture(e)}),
                None => json!({"t": x.text, "b": x.bold, "i": x.italic}),
            })
            .collect()
    };
    let blocks: Vec<Value> = r
        .blocks
        .iter()
        .map(|b| match b {
            Block::Para(s) => json!({"k": "p", "s": spans(s)}),
            Block::Heading(n, s) => json!({"k": "h", "l": n, "s": spans(s)}),
            Block::Quote(s) => json!({"k": "q", "s": spans(s)}),
            Block::Rule => json!({"k": "hr"}),
            Block::Image(e) => json!({"k": "img", "n": r.picture(e)}),
        })
        .collect();
    let size = app.novel_font();
    let (title, part, at, of, token, spot) = (
        r.title.clone(),
        r.part_title(),
        r.place().0,
        r.place().1,
        r.token.clone(),
        r.spot,
    );
    // (Another part, another size, or the watch party's move: put there.)
    let place = format!("{token}@{size}@{}", r.moves);
    let shown = r.contents;
    let here = (r.book.contents().iter().rev())
        .find(|(i, _)| *i <= r.part)
        .map(|(i, _)| *i);
    let contents: Vec<(usize, String)> = r.book.contents();
    let next_label = r.next_label();
    let error = r.error.clone();
    let novel = |a: NovelAction| Some(Action::Reader(ReaderAction::Novel(a)));
    let contents: Vec<Value> = contents
        .into_iter()
        .map(|(i, name)| {
            json!({"name": name, "here": Some(i) == here,
                "id": ui.act(Action::Reader(ReaderAction::Novel(NovelAction::Part(i))))})
        })
        .collect();
    json!({
        "title": title,
        "part": part,
        "at": at,
        "of": of,
        "token": token,
        "blocks": blocks,
        "error": error,
        "size": size,
        "spot": spot,
        "place": place,
        "report": ui.input(|app, v| {
            if let Ok(y) = v.parse::<f32>() {
                app.perform(Action::Reader(ReaderAction::Novel(NovelAction::Spot(y))));
            }
        }),
        "contents_open": shown,
        "contents": contents,
        "toggle_contents": ui.button(if shown { "Back to reading" } else { "Contents" }, novel(NovelAction::Contents)),
        "smaller": ui.button("A−", novel(NovelAction::Font(-1))),
        "bigger": ui.button("A+", novel(NovelAction::Font(1))),
        "prev": ui.button("‹ Previous", r.has_prev().then_some(Action::Reader(ReaderAction::Novel(NovelAction::Prev)))),
        "next": ui.button(next_label, novel(NovelAction::Next)),
        "close": ui.act(Action::Reader(ReaderAction::Close)),
    })
}
