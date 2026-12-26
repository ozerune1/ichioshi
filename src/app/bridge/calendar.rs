//! The library's calendar (its kind's): a week of what comes out, a day at
//! a time on the phone, each seen, out and not seen yet, or still to come.
//! The library's pages carry the switch to it (see [`with_switch`]).

use chrono::Local;
use serde_json::{Value, json};

use super::ui::Ui;
use crate::app::Action;
use crate::app::calendar_ui::{CalendarView, monday_of};

pub(super) fn page(ui: &mut Ui) -> Value {
    let app = ui.app;
    let v = app.calendar_view();
    let today = Local::now().date_naive();
    let state = v.state.as_ref().map(|(said, retry)| {
        json!({
            "text": said,
            "error": retry,
            "retry": retry.then(|| ui.edit(|app| app.calendar_retry())),
        })
    });
    let days: Vec<Value> = v
        .days
        .iter()
        .map(|d| {
            let items: Vec<Value> = d
                .entries
                .iter()
                .map(|e| {
                    let d = &e.doing;
                    let play =
                        (d.play.as_ref()).map(|(label, a)| ui.button(label, Some(a.clone())));
                    let get = (d.get.as_ref())
                        .map(|g| ui.button_why(&g.label, g.action.clone(), g.why.clone()));
                    // How it's going; pressed, why it went wrong.
                    let state = (d.state.as_ref()).map(|s| json!({"text": s, "why": d.failed}));
                    json!({
                        "time": e.time,
                        "title": e.title,
                        "what": e.what,
                        "detail": e.detail,
                        "cover": e.cover,
                        "mark": e.mark.key(),
                        "badge": e.badge,
                        "status": e.status.map(|(s, name)| {
                            json!({"name": name, "key": format!("{s:?}").to_lowercase()})
                        }),
                        "open": ui.act(e.open.clone()),
                        // Once it's out: played or read, and downloaded.
                        "play": play,
                        "get": get,
                        "state": state,
                    })
                })
                .collect();
            json!({
                "date": d.date.to_string(),
                "weekday": d.date.format("%a").to_string(),
                "day": d.date.format("%-d").to_string(),
                "long": CalendarView::long_day(d.date),
                "today": d.today,
                "items": items,
            })
        })
        .collect();
    let full = v.full.map(|(on, _, said)| {
        json!({"on": on, "label": said, "id": ui.edit(move |app| app.set_calendar_full(!on))})
    });
    json!({
        "kind": "calendar",
        "media": v.kind.key(),
        "week": v.week.to_string(),
        "range": v.range,
        "whose": v.whose,
        "full": full,
        "previous": ui.edit(|app| app.calendar_shift(-1)),
        "next": ui.edit(|app| app.calendar_shift(1)),
        "this_week": (v.week != monday_of(today)).then(|| ui.edit(|app| app.calendar_this_week())),
        "legend": v.legend.iter().map(|(m, said)| json!({"mark": m.key(), "text": said})).collect::<Vec<_>>(),
        "days": days,
        "state": state,
        "notes": v.notes,
        "retry": v.retry.then(|| ui.edit(|app| app.calendar_retry())),
        "empty_day": v.empty_day,
        "to_library": ui.act(Action::GoLibrary),
    })
}

/// A library page, with the switch to its kind's calendar (kinds that
/// have one).
pub(super) fn with_switch(ui: &mut Ui, mut page: Value) -> Value {
    if ui.app.kind().has_calendar()
        && let Some(p) = page.as_object_mut()
    {
        p.insert("to_calendar".into(), json!(ui.act(Action::GoCalendar)));
    }
    page
}
