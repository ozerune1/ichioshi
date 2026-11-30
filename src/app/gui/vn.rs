//! Visual novels: Discover (VNDB's), a visual novel's page (what it is;
//! your VNDB list; its game, on GOG or Steam), the library of them, and
//! the accounts (VNDB, Steam, GOG) in Settings › Lists.

use iced::widget::{Column, Row, column, container, mouse_area, row, space, stack, text};
use iced::{Alignment, Color, Element, Fill};

use super::library::rule;
use super::series::open_url;
use super::{Gui, Message, act, edit};
use crate::app::discover_ui::Loaded;
use crate::app::vn_ui::{FileUse, LANGUAGES, VnAction, VnFilter, VnPage};
use crate::app::{Action, Origin, fmt_bytes};
use crate::vn::vndb::{Label, Sort, Vn};
use crate::vn::{gog, play, runners, windows_locale};

use super::style::*;

/// A Wine or Proton build to pick: the default (what it is now, said) or
/// one here.
#[derive(Clone, PartialEq)]
enum RunnerChoice {
    Default(String),
    Runner(runners::Runner),
}

impl RunnerChoice {
    fn path(self) -> Option<std::path::PathBuf> {
        match self {
            RunnerChoice::Default(_) => None,
            RunnerChoice::Runner(r) => Some(r.path),
        }
    }
}

impl std::fmt::Display for RunnerChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RunnerChoice::Default(label) => f.write_str(label),
            RunnerChoice::Runner(r) => write!(f, "{r}"),
        }
    }
}

/// The builds to pick from (the default first), and the one picked (the
/// default when none is, or the one picked isn't here any more).
fn runner_choices(
    found: &[runners::Runner],
    default: String,
    picked: Option<&std::path::PathBuf>,
) -> (Vec<RunnerChoice>, Option<RunnerChoice>) {
    let mut options = vec![RunnerChoice::Default(default)];
    options.extend(found.iter().cloned().map(RunnerChoice::Runner));
    let selected = picked
        .and_then(|p| found.iter().find(|r| &r.path == p))
        .cloned()
        .map(RunnerChoice::Runner)
        .unwrap_or_else(|| options[0].clone());
    (options, Some(selected))
}

fn vn(a: VnAction) -> Message {
    act(Action::Vn(a))
}

/// A label's colour (as a list status's).
fn label_color(l: Label) -> Color {
    use crate::tracking::Status;
    status_color(match l {
        Label::Playing => Status::Watching,
        Label::Finished => Status::Completed,
        Label::Stalled => Status::Paused,
        Label::Dropped => Status::Dropped,
        Label::Wishlist => Status::Planning,
    })
}

impl Gui {
    /// Discover (and Search): VNDB's visual novels, by popularity, rating
    /// or release, in a language, or by your words.
    pub(super) fn vn_discover(&self) -> Element<'_, Message> {
        let s = &self.app.vn;
        let small = compact();
        let mut sorts = Row::new().spacing(6);
        for sort in Sort::ALL {
            sorts = sorts.push(chip(
                sort.name(),
                s.ask.sort == sort && s.ask.words.is_empty(),
                Some(vn(VnAction::SetSort(sort))),
            ));
        }
        let mut languages = Row::new().spacing(6);
        for (name, code) in LANGUAGES {
            languages = languages.push(chip(
                name,
                s.ask.language.as_deref() == code,
                Some(vn(VnAction::SetLanguage(code.map(str::to_owned)))),
            ));
        }
        let search = row![
            field("Search VNDB: a title, in any script", &s.typed)
                .on_input(|q| edit(move |g| g.app.vn.typed = q.clone()))
                .on_submit(vn(VnAction::Search))
                .padding([10, 14]),
            secondary("Search", Some(vn(VnAction::Search))),
        ]
        .spacing(10)
        .align_y(Alignment::Center);
        let ask = self.app.vn_ask();
        let body: Element<'_, Message> = match s.cache.get(&ask).map(|(l, _)| l) {
            None | Some(Loaded::Loading) => weak("Asking VNDB…").into(),
            Some(Loaded::Failed(e)) => column![
                error_text(format!("Couldn't read VNDB: {e}")),
                secondary("Try again", Some(vn(VnAction::Retry))),
            ]
            .spacing(10)
            .into(),
            Some(Loaded::Ready(shelf)) if shelf.items.is_empty() => {
                weak("Nothing on VNDB for that.").into()
            }
            Some(Loaded::Ready(shelf)) => {
                let grid = Row::with_children(shelf.items.iter().map(|v| {
                    self.vn_card(v, vn(VnAction::Open(Box::new(v.clone()), Origin::Discover)))
                }))
                .spacing(if small { POSTER_GAP } else { 24.0 })
                .wrap()
                .vertical_spacing(if small { 18 } else { 28 });
                let end = list_end(&shelf.more, shelf.next, vn(VnAction::More));
                column![grid].push(end).into()
            }
        };
        let words = (!s.ask.words.is_empty()).then(|| {
            row![
                weak(format!("Found for “{}”", s.ask.words)),
                link(
                    "Clear",
                    Some(edit(|g| {
                        g.app.vn.ask.words.clear();
                        g.app.vn.typed.clear();
                    }))
                ),
            ]
            .spacing(10)
        });
        let controls = column![
            sorts.wrap().vertical_spacing(6),
            languages.wrap().vertical_spacing(6),
            search,
        ]
        .push(words)
        .spacing(10);
        if small {
            return page(column![controls, gap(16.0), body]);
        }
        page(column![
            page_title(
                "Discover",
                "Visual novels on VNDB: open one to see where its game is (Steam, GOG), \
                 keep it, or play it."
                    .into()
            ),
            gap(18.0),
            controls,
            gap(24.0),
            body,
        ])
    }

    /// A visual novel's poster: your list's label, whether it's yours.
    pub(super) fn vn_card<'a>(&'a self, v: &'a Vn, on_press: Message) -> Element<'a, Message> {
        let s = &self.app.vn;
        let (w, h) = poster_size((176.0, 250.0));
        let small = compact();
        let note = if small { 11 } else { 12 };
        let mut badges = Column::new()
            .spacing(6)
            .padding(if small { 6 } else { 10 })
            .width(w)
            .height(h);
        if let Some(l) = s.list.get(&v.id).and_then(|e| e.label) {
            let color = label_color(l);
            badges = badges.push(
                container(text(l.name()).size(11).font(SEMI).color(Color::WHITE))
                    .padding([3, 9])
                    .style(move |_| pill(color.scale_alpha(0.92))),
            );
        }
        let installed = s.library.find(v.id).is_some_and(|e| e.installed.is_some());
        let tag = if installed {
            Some(("Installed", GREEN))
        } else if s.owned(v.id) {
            Some(("Owned", ACCENT))
        } else if s.library.find(v.id).is_some() {
            Some(("In library", GREEN))
        } else {
            None
        };
        if let Some((t, color)) = tag {
            badges = badges.push(
                container(text(t).size(11).font(SEMI).color(Color::WHITE))
                    .padding([3, 9])
                    .style(move |_| pill(color.scale_alpha(0.92))),
            );
        }
        if let Some(r) = v.rating {
            badges = badges.push(space::vertical()).push(
                container(text(format!("★ {:.0}%", r)).size(11).font(SEMI).color(GOLD))
                    .padding([3, 8])
                    .style(|_| pill(Color { a: 0.85, ..BG })),
            );
        }
        // An 18+ cover only with 18+ on.
        let cover = if v.cover_safe() || self.app.adult_on() {
            self.images.get(v.cover.as_deref())
        } else {
            None
        };
        let poster = stack![picture(cover, w, h, 12.0), badges];
        let mut facts = Vec::new();
        if let Some(y) = v.year() {
            facts.push(y.to_owned());
        }
        if let Some(l) = v.length_label() {
            facts.push(l);
        }
        if let Some(d) = v.developers.first() {
            facts.push(d.clone());
        }
        let mut c = column![
            poster,
            space().height(if small { 6 } else { 10 }),
            text(clip(&v.title, if small { 28 } else { 34 }))
                .size(if small { 13 } else { 14 })
                .font(SEMI)
                .color(TEXT)
                .height(if small { 34 } else { 38 }),
            text(facts.join(" · ")).size(note).color(MUTED),
        ]
        .width(w)
        .spacing(2);
        if let Some(d) = s.downloads.get(&v.id) {
            c = c.push(bar(d.progress.fraction(), ACCENT, 4.0));
        } else if !v.tags.is_empty() {
            c = c.push(
                text(
                    v.tags
                        .iter()
                        .take(3)
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(" · "),
                )
                .size(note)
                .color(FAINT),
            );
        }
        mouse_area(c)
            .on_press(on_press)
            .interaction(iced::mouse::Interaction::Pointer)
            .into()
    }

    pub(super) fn vn_page<'a>(&'a self, p: &'a VnPage) -> Element<'a, Message> {
        let s = &self.app.vn;
        let v = &p.vn;
        let id = v.id;
        let small = compact();
        let side = if small { 14 } else { 36 };
        let back = secondary(format!("←  {}", p.origin.name()), Some(act(Action::Back)));
        let cover = if v.cover_safe() || self.app.adult_on() {
            self.images.get(v.cover.as_deref())
        } else {
            None
        };
        let mut titles = column![
            text(v.title.clone())
                .size(if small { 24 } else { 32 })
                .font(BOLD)
                .color(TEXT)
        ]
        .spacing(4)
        .width(Fill);
        if let Some(alt) = v.alttitle.clone().filter(|a| *a != v.title) {
            titles = titles.push(text(alt).size(14).color(MUTED));
        }
        let mut facts = Vec::new();
        if let Some(r) = &v.released {
            facts.push(r.clone());
        }
        if let Some(l) = v.length_label() {
            facts.push(l);
        }
        if let Some(r) = v.rating {
            facts.push(format!("★ {r:.0}% ({} votes)", v.votes));
        }
        if !v.developers.is_empty() {
            facts.push(v.developers.join(", "));
        }
        titles = titles.push(text(facts.join(" · ")).size(13).font(MEDIUM).color(MUTED));
        let mut tags = Row::new().spacing(6);
        for t in v.tags.iter().take(8) {
            tags = tags.push(
                container(text(t.clone()).size(12).font(MEDIUM).color(TEXT))
                    .padding([4, 10])
                    .style(|_| pill(Color::WHITE.scale_alpha(0.1))),
            );
        }
        tags = tags.push(link("VNDB ↗", Some(open_url(v.url()))));
        titles = titles.push(tags.wrap().vertical_spacing(6));
        let hero = row![
            picture(
                cover,
                if small { 100.0 } else { 170.0 },
                if small { 142.0 } else { 242.0 },
                12.0
            ),
            titles
        ]
        .spacing(if small { 14 } else { 26 })
        .align_y(Alignment::End);

        // Into the library (or out).
        let mut buttons = Row::new().spacing(10).align_y(Alignment::Center);
        match s.library.find(id) {
            Some(_) => {
                buttons = buttons
                    .push(badge("In your library", GREEN))
                    .push(secondary("Remove", Some(vn(VnAction::AskRemove(id)))));
            }
            None => buttons = buttons.push(primary("+  Add to library", Some(vn(VnAction::Add)))),
        }
        let mut rest = Column::new().spacing(24);
        rest = rest.push(buttons.wrap().vertical_spacing(8));
        rest = rest.push(self.vn_list_box(id));
        rest = rest.push(self.vn_game_box(id));
        // Its games at the stores Ichioshi downloads from: their files (the
        // game, patches, extras).
        for b in self.app.vn_store_boxes(id) {
            let mut c = column![
                row![
                    section(b.heading(), None),
                    link(format!("{} ↗", b.name), Some(open_url(b.url.clone()))),
                ]
                .spacing(12)
                .align_y(Alignment::Center)
            ]
            .spacing(10);
            if let Some(note) = b.note {
                c = c.push(weak(note));
            }
            for r in b.rows {
                let mut line = Row::new().spacing(10).align_y(Alignment::Center);
                line = line.push(text(r.text).size(13).color(TEXT));
                if let Some(label) = r.button {
                    line = line.push(secondary(label, r.action.map(vn)));
                }
                c = c.push(line.wrap().vertical_spacing(6));
            }
            rest = rest.push(c);
        }
        // Where it's sold (VNDB's store links).
        let (stores, _) = self.app.vn_stores(id);
        let stores_18 = self.app.vn_stores_18_said(id, "Settings › Library");
        if !stores.is_empty() || stores_18.is_some() {
            let mut c = column![section("Where to buy", None)].spacing(10);
            if !stores.is_empty() {
                c = c.push(weak(
                    "From VNDB: the stores its releases for computers are sold at.",
                ));
            }
            for store in stores {
                c = c.push(
                    row![
                        link(
                            format!("{} ↗", store.name),
                            Some(open_url(store.url.clone()))
                        ),
                        text(store.said()).size(13).color(MUTED),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                );
            }
            if let Some(said) = stores_18 {
                c = c.push(weak(said));
            }
            rest = rest.push(c);
        }
        let patches = self.app.vn_patches(id);
        let adult_said = self.app.vn_patches_18_said(id, "Settings › Library");
        if patches.is_empty()
            && let Some(said) = &adult_said
        {
            rest = rest.push(column![section("Patches", None), weak(said.clone())].spacing(10));
        }
        if !patches.is_empty() {
            let mut c = column![
                section("Patches", None),
                weak(
                    "From VNDB. Each is made and hosted by its makers, and applied its own way: \
                     get one from its page, then put it in the game's folder as it says.",
                ),
            ]
            .spacing(10);
            for (said, links) in patches {
                let mut r = Row::new().spacing(4).align_y(Alignment::Center);
                for (label, url) in links {
                    r = r.push(link(format!("{label} ↗"), Some(open_url(url))));
                }
                c = c.push(column![text(said).size(13).color(TEXT), r.wrap()].spacing(2));
            }
            if let Some(said) = adult_said {
                c = c.push(weak(said));
            }
            rest = rest.push(c);
        }
        if let Some(desc) = s
            .vn(id)
            .and_then(|v| v.description.clone())
            .or(v.description.clone())
        {
            rest = rest
                .push(container(text(desc).size(14).line_height(1.55).color(MUTED)).max_width(920));
        }
        if let Some((Loaded::Failed(e), _)) = s.details.get(&id) {
            rest = rest.push(error_text(format!("Couldn't read VNDB: {e}")));
        }
        iced::widget::scrollable(
            column![back, gap(10.0), hero, gap(20.0), rest, gap(20.0)].padding([18, side]),
        )
        .height(Fill)
        .style(scroll_style)
        .into()
    }

    /// Your VNDB list: its label, your vote.
    fn vn_list_box(&self, id: u32) -> Element<'_, Message> {
        let s = &self.app.vn;
        let Some(a) = &s.accounts.vndb else {
            return weak("Sign in to VNDB (Settings › Lists) to keep it on your list.").into();
        };
        let entry = s.list.get(&id);
        let mut labels = Row::new().spacing(6);
        for l in Label::ALL {
            labels = labels.push(chip(
                l.name(),
                entry.and_then(|e| e.label) == Some(l),
                (a.can_write && !s.saving.contains(&id))
                    .then(|| vn(VnAction::SetLabel(id, Some(l)))),
            ));
        }
        if entry.is_some() {
            labels = labels.push(link(
                "Take off my list",
                (a.can_write && !s.saving.contains(&id)).then(|| vn(VnAction::SetLabel(id, None))),
            ));
        }
        let vote = entry.and_then(|e| e.vote);
        let mut votes = Row::new().spacing(4).align_y(Alignment::Center);
        votes = votes.push(text("Your vote").size(13).color(MUTED));
        for n in 1..=10u8 {
            votes = votes.push(chip(
                n.to_string(),
                vote.is_some_and(|v| (v + 5) / 10 == n),
                (a.can_write && !s.saving.contains(&id)).then(|| vn(VnAction::Vote(id, n * 10))),
            ));
        }
        if vote.is_some() {
            votes = votes.push(link("Clear", Some(vn(VnAction::Vote(id, 0)))));
        }
        let mut c = column![
            section("On your VNDB list", None),
            labels.wrap().vertical_spacing(6),
            votes.wrap().vertical_spacing(6)
        ]
        .spacing(10);
        if !a.can_write {
            c = c.push(weak(
                "Your token can only read your list: make one with list access to change it.",
            ));
        }
        c.into()
    }

    /// Its game: on GOG (downloaded, played here), on Steam (through
    /// Steam), or where to buy it.
    fn vn_game_box(&self, id: u32) -> Element<'_, Message> {
        let s = &self.app.vn;
        let mut c = column![section("Play", None)].spacing(10);
        let entry = s.library.find(id);
        if let Some(d) = s.downloads.get(&id) {
            let what = d.said();
            c = c.push(
                column![
                    text(what).size(13).color(MUTED),
                    row![
                        container(bar(d.progress.fraction(), ACCENT, 8.0)).width(w(360.0)),
                        secondary("Cancel", Some(vn(VnAction::CancelDownload(id)))),
                    ]
                    .spacing(10)
                    .align_y(Alignment::Center),
                ]
                .spacing(6),
            );
        } else if let Some(game) = entry.and_then(|e| e.installed.as_ref()) {
            let windows_here = game.os == "windows" && play::os_here() != "windows";
            let how = if !windows_here {
                ""
            } else if cfg!(target_os = "android") {
                " · Windows game, run by Ichioshi's runtime"
            } else if cfg!(target_os = "linux") {
                " · Windows game"
            } else {
                " · Windows game, run with Wine"
            };
            c = c
                .push(
                    row![
                        primary("▶  Play", Some(vn(VnAction::Play(id)))),
                        secondary("Open folder", Some(vn(VnAction::OpenFolder(id)))),
                        link("Delete its files", Some(vn(VnAction::Uninstall(id)))),
                    ]
                    .spacing(10)
                    .align_y(Alignment::Center),
                )
                .push(weak(format!(
                    "From {}{}{} · {}{how}",
                    game.source_name(),
                    if game.version.is_empty() {
                        ""
                    } else {
                        ", version "
                    },
                    game.version,
                    fmt_bytes(game.bytes)
                )));
            // What runs it (on Linux): its own pick, or Settings'.
            if windows_here && cfg!(target_os = "linux") {
                let picked = entry.and_then(|e| e.runner.as_ref());
                let now = s.runner().map_or("none here".into(), |r| r.to_string());
                let (options, selected) =
                    runner_choices(&s.runners, format!("Settings' choice ({now})"), picked);
                c = c.push(line(vec![
                    weak("Runs with").into(),
                    dropdown(options, selected, move |c| {
                        vn(VnAction::SetGameRunner(id, c.path()))
                    }),
                ]));
                if let Some(p) = picked
                    && !s.runners.iter().any(|r| &r.path == p)
                {
                    c = c.push(weak(format!(
                        "The one picked for it ({}) isn't here any more: Settings' choice runs it.",
                        p.display()
                    )));
                }
                for r in self.locale_rows(Some(id)) {
                    c = c.push(r);
                }
            }
            // On Windows: its locale (through Locale Remulator, if picked).
            if game.os == "windows" && cfg!(windows) {
                for r in self.locale_rows(Some(id)) {
                    c = c.push(r);
                }
            }
            // Its saves, synced with GOG (or how to have them synced).
            if let Some((said, button)) = self.app.saves_line(id) {
                let mut line = row![weak(said)].spacing(12).align_y(Alignment::Center);
                if let Some((label, action)) = button {
                    line = line.push(secondary(label, Some(vn(action))));
                }
                c = c.push(line);
            }
        } else if s.gog_owned_product(id).is_some() {
            c = c.push(
                row![
                    primary("↓  Download from GOG", Some(vn(VnAction::Download(id)))),
                    weak("You own it on GOG."),
                ]
                .spacing(12)
                .align_y(Alignment::Center),
            );
        }
        let apps = s.steam_apps(id);
        if let Some(app) = apps.first().copied() {
            let owned = s.steam_owned.contains(&app);
            let installed = s.steam_installed.contains(&app);
            let mut r = Row::new().spacing(10).align_y(Alignment::Center);
            if installed {
                r = r.push(primary(
                    "▶  Play on Steam",
                    Some(vn(VnAction::SteamPlay(id))),
                ));
            } else if owned {
                r = r.push(secondary(
                    "Install with Steam",
                    Some(vn(VnAction::SteamInstall(id))),
                ));
            } else {
                r = r.push(link(
                    "On Steam ↗",
                    Some(open_url(crate::vn::steam::store_url(app))),
                ));
            }
            if owned {
                r = r.push(weak("You own it on Steam."));
            }
            c = c.push(r);
        }
        if s.gog_owned_product(id).is_none()
            && let Some(store) = s.gog_store(id)
        {
            c = c.push(link("On GOG ↗", Some(open_url(store))));
        }
        if apps.is_empty() && s.gog_store(id).is_none() {
            c = c.push(weak(match s.details.get(&id) {
                Some((Loaded::Loading, _)) | None => "Looking for its releases…",
                _ => "VNDB knows of no release on Steam or GOG.",
            }));
        } else if !s.stores_signed_in() {
            c = c.push(weak(
                "Sign in to Steam or GOG (Settings › Lists) to see what you own.",
            ));
        }
        // Its DLC on GOG: yours, wanted or not (put in or taken out of the
        // game once it's downloaded); the rest, on GOG.
        let dlcs = self.app.vn_dlcs(id);
        if !dlcs.is_empty() {
            let busy = s.downloads.contains_key(&id);
            c = c.push(text("DLC").size(14).font(SEMI).color(TEXT));
            for d in dlcs {
                let title = d.dlc.title.clone();
                if !d.owned {
                    c = c.push(
                        row![
                            weak(format!("{title} · not yours")),
                            link("On GOG ↗", Some(open_url(d.dlc.store_url()))),
                        ]
                        .spacing(8)
                        .align_y(Alignment::Center),
                    );
                    continue;
                }
                let (on, label) = match d.installed {
                    Some(inside) => (inside, format!("{title} (in the game)")),
                    None => (d.on, format!("{title} (downloaded with the game)")),
                };
                if busy {
                    c = c.push(weak(label));
                } else {
                    let dlc = d.dlc.id;
                    c = c.push(check(label, on, move |on| {
                        vn(VnAction::SetDlc(id, dlc, on))
                    }));
                }
            }
        }
        // Files you downloaded yourself (from a store Ichioshi doesn't sign
        // in to): the game set up from one, a patch put in from one.
        let busy = s.downloads.contains_key(&id);
        let mut own = Row::new().spacing(14).align_y(Alignment::Center);
        if entry.and_then(|e| e.installed.as_ref()).is_none() {
            own = own.push(link(
                "Add the game from a file…",
                (!busy).then(|| vn(VnAction::FromFile(id, FileUse::Game))),
            ));
        }
        if self.app.patch_target(id).is_some() {
            own = own.push(link(
                "Put a patch in from a file…",
                (!busy).then(|| vn(VnAction::FromFile(id, FileUse::Patch))),
            ));
        }
        c = c.push(own.wrap().vertical_spacing(6));
        let from_files: Vec<&str> = (entry.iter())
            .flat_map(|e| e.patches.iter())
            .filter_map(|k| k.strip_prefix("file:"))
            .collect();
        if !from_files.is_empty() {
            c = c.push(weak(format!(
                "Patches put in from files: {}",
                from_files.join(", ")
            )));
        }
        if let Some(e) = s.errors.get(&id) {
            c = c.push(error_text(e.clone()));
        }
        c.into()
    }

    /// The library: yours, your VNDB list's and your games' visual novels.
    pub(super) fn vn_library_page(&self) -> Element<'_, Message> {
        let s = &self.app.vn;
        let mut tabs = Row::new().spacing(6);
        tabs = tabs.push(chip(
            "Library",
            s.filter == VnFilter::Library,
            Some(vn(VnAction::SetFilter(VnFilter::Library))),
        ));
        tabs = tabs.push(chip(
            "All",
            s.filter == VnFilter::All,
            Some(vn(VnAction::SetFilter(VnFilter::All))),
        ));
        if s.accounts.vndb.is_some() {
            for l in Label::ALL {
                tabs = tabs.push(chip(
                    l.name(),
                    s.filter == VnFilter::Label(l),
                    Some(vn(VnAction::SetFilter(VnFilter::Label(l)))),
                ));
            }
        }
        if s.accounts.steam.is_some() || s.accounts.steam_phone.is_some() {
            tabs = tabs.push(chip(
                "Owned on Steam",
                s.filter == VnFilter::Steam,
                Some(vn(VnAction::SetFilter(VnFilter::Steam))),
            ));
        }
        if s.accounts.gog.is_some() {
            tabs = tabs.push(chip(
                "Owned on GOG",
                s.filter == VnFilter::Gog,
                Some(vn(VnAction::SetFilter(VnFilter::Gog))),
            ));
        }
        if s.accounts.jast.is_some() {
            tabs = tabs.push(chip(
                "Owned on JAST",
                s.filter == VnFilter::Jast,
                Some(vn(VnAction::SetFilter(VnFilter::Jast))),
            ));
        }
        if s.accounts.itch.is_some() {
            tabs = tabs.push(chip(
                "Owned on itch.io",
                s.filter == VnFilter::Itch,
                Some(vn(VnAction::SetFilter(VnFilter::Itch))),
            ));
        }
        for shop in s.accounts.shops.keys().copied() {
            if shop.adult() && !self.app.adult_on() {
                continue;
            }
            tabs = tabs.push(chip(
                format!("Owned on {}", shop.name()),
                s.filter == VnFilter::Shop(shop),
                Some(vn(VnAction::SetFilter(VnFilter::Shop(shop)))),
            ));
        }
        let shown = s.shown();
        let small = compact();
        let body: Element<'_, Message> = if shown.is_empty() {
            weak(match s.filter {
                VnFilter::Library => {
                    "Nothing in your library yet: add visual novels from Discover, or from All \
                     (your VNDB list's, and the games you own)."
                }
                VnFilter::All if s.accounts.vndb.is_none() && !s.stores_signed_in() => {
                    "Nothing here yet: add visual novels from Discover, or sign in to VNDB, Steam or \
                     GOG in Settings › Lists to see yours."
                }
                VnFilter::All => "Nothing here yet.",
                _ => "None of these.",
            })
            .into()
        } else {
            Row::with_children(
                shown
                    .into_iter()
                    .map(|(id, v)| self.vn_card(v, vn(VnAction::OpenSaved(id)))),
            )
            .spacing(if small { POSTER_GAP } else { 24.0 })
            .wrap()
            .vertical_spacing(if small { 18 } else { 28 })
            .into()
        };
        let mut notes = Column::new().spacing(6);
        if let Some(e) = &s.list_error {
            notes = notes.push(error_text(format!("Couldn't read your VNDB list: {e}")));
        }
        if let Some(e) = &s.store_error {
            notes = notes.push(error_text(e.clone()));
        }
        let c = column![tabs.wrap().vertical_spacing(6), notes, gap(8.0), body].spacing(10);
        if small {
            return page(c);
        }
        page(column![
            page_title(
                "Library",
                format!(
                    "{} visual novels kept · in {}",
                    s.library.items.len(),
                    self.app.vn_root().display()
                )
            ),
            gap(18.0),
            c
        ])
    }

    /// Settings › Player › Windows games (on Linux): what runs them, Wine
    /// or Proton, and versions of them to download.
    pub(super) fn runner_settings(&self) -> Element<'_, Message> {
        let s = &self.app.vn;
        let now = runners::automatic(&s.runners).map_or("none here".into(), |r| r.to_string());
        let (options, selected) = runner_choices(
            &s.runners,
            format!("Automatic ({now})"),
            s.settings.runner.as_ref(),
        );
        let mut c = column![line(vec![
            weak("Run them with").into(),
            dropdown(options, selected, |c| vn(VnAction::SetRunner(c.path()))),
        ])]
        .spacing(10);
        for r in self.locale_rows(None) {
            c = c.push(r);
        }
        if let Some(p) = &s.settings.runner
            && !s.runners.iter().any(|r| &r.path == p)
        {
            c = c.push(weak(format!(
                "The one picked ({}) isn't here any more: the automatic one runs them.",
                p.display()
            )));
        }
        if s.runners.is_empty() {
            c = c.push(weak(
                "None found: install Wine with your system's package manager, or download a \
                 version below.",
            ));
        }
        if let Some(r) = s.runner() {
            if r.kind == runners::Kind::Proton {
                c = c.push(weak(if runners::umu_here() {
                    "Proton runs in Steam's runtime (umu-launcher's here)."
                } else {
                    "Proton runs by itself. With umu-launcher installed (umu-run), it runs in \
                     Steam's runtime, as Heroic and Lutris run it."
                }));
            }
            if r.source == runners::Source::Ichioshi {
                c = c.push(link(
                    "Delete this version",
                    Some(vn(VnAction::DeleteRunner(r.path.clone()))),
                ));
            }
        }
        c = c
            .push(rule())
            .push(text("Download a version").size(15).font(SEMI).color(TEXT))
            .push(weak(
                "Proton-GE, Proton-CachyOS, and Wine (Kron4ek's builds: plain, Staging and \
                 Staging-TkG), from their releases on GitHub.",
            ));
        let downloading = s.runner_download.is_some();
        match &s.runner_releases {
            None => c = c.push(secondary("Find versions", Some(vn(VnAction::FindRunners)))),
            Some(Loaded::Loading) => c = c.push(weak("Looking on GitHub…")),
            Some(Loaded::Failed(e)) => {
                c = c
                    .push(error_text(e.clone()))
                    .push(secondary("Try again", Some(vn(VnAction::FindRunners))));
            }
            Some(Loaded::Ready(list)) => {
                c = c.push(line(vec![
                    dropdown(list.clone(), s.runner_pick.clone(), |r| {
                        vn(VnAction::PickRunner(r))
                    }),
                    secondary(
                        if downloading {
                            "Downloading…"
                        } else {
                            "Download"
                        },
                        (!downloading && s.runner_pick.is_some()).then(|| vn(VnAction::GetRunner)),
                    ),
                ]));
            }
        }
        if let Some(d) = &s.runner_download {
            use std::sync::atomic::Ordering::Relaxed;
            let (done, total) = (
                d.progress.done.load(Relaxed),
                d.progress.total.load(Relaxed),
            );
            c = c.push(
                row![
                    weak(format!(
                        "Downloading {}… {} of {}",
                        d.release.name,
                        fmt_bytes(done),
                        fmt_bytes(total)
                    )),
                    small("Cancel", Some(vn(VnAction::CancelRunner))),
                ]
                .spacing(12)
                .align_y(Alignment::Center),
            );
        }
        if let Some(e) = &s.runner_error {
            c = c.push(error_text(e.clone()));
        }
        c.into()
    }

    /// Windows' system locale and display language for games: Settings'
    /// (`game` none; each not picked: the system's own) or a game's (each
    /// not picked: Settings'); and a word if one picked isn't on this
    /// computer (Wine can't use it then).
    fn locale_rows(&self, game: Option<u32>) -> Vec<Element<'_, Message>> {
        use windows_locale::{LOCALES, Locale};
        #[derive(Clone, PartialEq)]
        struct Choice {
            id: Option<String>,
            label: String,
        }
        impl std::fmt::Display for Choice {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(&self.label)
            }
        }
        let s = &self.app.vn;
        let settings = s.settings.locale.clone();
        let entry = game.and_then(|id| s.library.find(id));
        let own = entry.map_or_else(|| settings.clone(), |e| e.locale.clone());
        let name = |id: &str| crate::vn::phone_runtime::name_of(LOCALES, id);
        type Field = fn(&mut Locale) -> &mut Option<String>;
        let parts: [(&str, Field, Option<String>, Option<String>); 2] = [
            (
                "System locale (text encoding, region)",
                |l| &mut l.system,
                own.system.clone(),
                settings.system.clone(),
            ),
            (
                "Display language (Windows' own)",
                |l| &mut l.display,
                own.display.clone(),
                settings.display.clone(),
            ),
        ];
        let mut rows: Vec<Element<'_, Message>> = Vec::new();
        for (label, field, now, settings_now) in parts {
            let own_name = if cfg!(windows) {
                "Windows' own"
            } else {
                "your system's own"
            };
            let first = match (game, settings_now) {
                (None, _) => format!("Automatic ({own_name})"),
                (Some(_), Some(s)) => format!("Settings' choice ({})", name(&s)),
                (Some(_), None) => format!("Settings' choice ({own_name})"),
            };
            let mut options = vec![Choice {
                id: None,
                label: first,
            }];
            options.extend(LOCALES.iter().map(|(id, n)| Choice {
                id: Some((*id).to_owned()),
                label: (*n).to_owned(),
            }));
            let selected = options.iter().find(|o| o.id == now).cloned();
            let base = own.clone();
            rows.push(line(vec![
                weak(label).into(),
                dropdown(options, selected, move |c| {
                    let mut l = base.clone();
                    *field(&mut l) = c.id;
                    vn(VnAction::SetLocale(game, l))
                }),
            ]));
        }
        if game.is_none() {
            rows.push(
                weak(if cfg!(windows) {
                    "Picked, a game runs through Locale Remulator (downloaded the first time), with \
                     its own code page and locale: Windows stays as it is. A game often starts in \
                     the display language (else the system locale's); a Japanese game's text, such \
                     as an old Kirikiri 2 one's, may need Japanese's."
                } else {
                    "A game often starts in the system locale's language; a Japanese game's text \
                     may need Japanese's."
                })
                .into(),
            );
        }
        // (One picked this computer hasn't: Wine uses English then.)
        let olang = entry.and_then(|e| e.vn.olang.as_deref());
        let picked = if game.is_some() {
            own.over(&settings)
        } else {
            settings
        };
        let missing: Vec<String> = [picked.system, picked.display]
            .into_iter()
            .flatten()
            .map(|p| windows_locale::posix(&p, olang))
            .filter(|p| !windows_locale::has(&s.locales_here, p))
            .map(str::to_owned)
            .collect();
        if let Some(p) = missing.first() {
            rows.push(
                weak(format!(
                    "{p} isn't set up on this computer, so Wine can't use it: add it in your \
                     system's locale settings (on Arch, in /etc/locale.gen, then locale-gen)."
                ))
                .into(),
            );
        }
        rows
    }

    /// Settings › Player › Windows games (on Windows): Windows' locale for
    /// games.
    pub(super) fn windows_locale_settings(&self) -> Element<'_, Message> {
        let mut c = column![].spacing(10);
        for r in self.locale_rows(None) {
            c = c.push(r);
        }
        c.into()
    }

    /// Settings › Lists: VNDB (your list), Steam and GOG (what you own).
    pub(super) fn vn_settings(&self) -> Element<'_, Message> {
        let s = &self.app.vn;
        let a = &s.accounts;
        let mut vndb = column![text("VNDB").size(15).font(SEMI).color(TEXT)].spacing(8);
        match &a.vndb {
            Some(acc) => {
                vndb = vndb.push(
                    row![
                        weak(format!(
                            "Signed in as {}{}",
                            acc.name,
                            if acc.can_write { "" } else { " (reading only)" }
                        )),
                        secondary("Sign out", Some(vn(VnAction::VndbSignOut))),
                    ]
                    .spacing(12)
                    .align_y(Alignment::Center),
                );
            }
            None => {
                let set = |t: String| edit(move |g| g.app.vn.typed_token = t.clone());
                vndb = vndb
                    .push(weak(
                        "Make a token on VNDB (your profile › Applications) with list access, then \
                         paste it here.",
                    ))
                    .push(line(vec![
                        pasteable(
                            field("Your VNDB token", &s.typed_token)
                                .secure(true)
                                .on_input(set)
                                .on_submit(vn(VnAction::VndbSignIn))
                                .width(w(360.0)),
                            set,
                        ),
                        row![
                            secondary(
                                if s.signing_in_vndb {
                                    "Checking…"
                                } else {
                                    "Sign in"
                                },
                                (!s.signing_in_vndb && !s.typed_token.trim().is_empty())
                                    .then(|| vn(VnAction::VndbSignIn))
                            ),
                            link(
                                "Make a token ↗",
                                Some(open_url("https://vndb.org/u/tokens".to_owned()))
                            ),
                        ]
                        .spacing(10)
                        .align_y(Alignment::Center)
                        .into(),
                    ]));
            }
        }
        let mut steam = column![text("Steam").size(15).font(SEMI).color(TEXT)].spacing(8);
        match &a.steam {
            Some(acc) => {
                let set = |k: String| edit(move |g| g.app.vn.typed_steam_key = k.clone());
                steam = steam
                    .push(
                        row![
                            weak(format!(
                                "Signed in as {} · {} games",
                                acc.name,
                                s.steam_owned.len()
                            )),
                            secondary("Sign out", Some(vn(VnAction::SteamSignOut))),
                        ]
                        .spacing(12)
                        .align_y(Alignment::Center),
                    )
                    .push(weak(if acc.key.is_some() {
                        "Your games are read with your Web API key."
                    } else {
                        "Your games are read from your profile (its game details must be public), \
                         or add a Web API key of yours:"
                    }))
                    .push(line(vec![
                        pasteable(
                            field("Steam Web API key (optional)", &s.typed_steam_key)
                                .secure(true)
                                .on_input(set)
                                .on_submit(vn(VnAction::SteamSetKey))
                                .width(w(360.0)),
                            set,
                        ),
                        row![
                            secondary("Save", Some(vn(VnAction::SteamSetKey))),
                            link(
                                "Get a key ↗",
                                Some(open_url("https://steamcommunity.com/dev/apikey".to_owned()))
                            ),
                        ]
                        .spacing(10)
                        .align_y(Alignment::Center)
                        .into(),
                    ]));
            }
            None if s.signing_in_steam.is_some() => {
                steam = steam.push(
                    row![
                        weak("Sign in on Steam's page in your browser…"),
                        secondary("Cancel", Some(vn(VnAction::SteamCancel))),
                    ]
                    .spacing(12)
                    .align_y(Alignment::Center),
                );
            }
            None => {
                steam = steam.push(
                    row![
                        secondary("Sign in with Steam", Some(vn(VnAction::SteamSignIn))),
                        weak("On Steam's own page: Ichioshi only learns who you are."),
                    ]
                    .spacing(12)
                    .align_y(Alignment::Center),
                );
            }
        }
        let mut gog_box = column![text("GOG").size(15).font(SEMI).color(TEXT)].spacing(8);
        match &a.gog {
            Some(acc) => {
                gog_box = gog_box
                    .push(
                        row![
                            weak(format!(
                                "Signed in as {} · {} games",
                                acc.name,
                                s.gog_owned.len()
                            )),
                            secondary("Sign out", Some(vn(VnAction::GogSignOut))),
                        ]
                        .spacing(12)
                        .align_y(Alignment::Center),
                    )
                    .push(check(
                        "Sync games' saves with GOG (before a game starts and after it closes)",
                        !acc.no_save_sync,
                        |on| vn(VnAction::SyncSaves(on)),
                    ))
                    .push(weak(
                        "A game GOG doesn't sync can be synced by Ichioshi: on its page.",
                    ));
            }
            None => {
                let set = |t: String| edit(move |g| g.app.vn.typed_gog = t.clone());
                gog_box = gog_box
                    .push(
                        row![
                            secondary("Open GOG's sign-in", Some(vn(VnAction::GogOpenSignIn))),
                            weak("Sign in there; it ends on a blank page: copy its address here."),
                        ]
                        .spacing(12)
                        .align_y(Alignment::Center),
                    )
                    .push(line(vec![
                        pasteable(
                            field(
                                "The address it ended on (…on_login_success…code=…)",
                                &s.typed_gog,
                            )
                            .on_input(set)
                            .on_submit(vn(VnAction::GogSignIn))
                            .width(w(420.0)),
                            set,
                        ),
                        secondary(
                            if s.signing_in_gog {
                                "Signing in…"
                            } else {
                                "Sign in"
                            },
                            (!s.signing_in_gog && gog::code_of(&s.typed_gog).is_some())
                                .then(|| vn(VnAction::GogSignIn)),
                        ),
                    ]));
            }
        }
        // JAST: its games downloaded and set up here; their patches put in
        // games from any store.
        let mut jast_box = column![text("JAST").size(15).font(SEMI).color(TEXT)].spacing(8);
        match &a.jast {
            Some(acc) => {
                jast_box = jast_box.push(
                    row![
                        weak(format!(
                            "Signed in as {} · {} games",
                            acc.email,
                            s.jast_owned.len()
                        )),
                        secondary("Sign out", Some(vn(VnAction::JastSignOut))),
                    ]
                    .spacing(12)
                    .align_y(Alignment::Center),
                );
            }
            None => {
                let set_email = |t: String| edit(move |g| g.app.vn.typed_jast_email = t.clone());
                let set_password =
                    |t: String| edit(move |g| g.app.vn.typed_jast_password = t.clone());
                let ready = !s.signing_in_jast
                    && !s.typed_jast_email.trim().is_empty()
                    && !s.typed_jast_password.is_empty();
                jast_box = jast_box
                    .push(weak(
                        "Your JAST store account (jaststore.com): its games are downloaded and set up \
                         here, and their patches put in your games from any store. Ichioshi keeps \
                         JAST's sign-in token, not your password.",
                    ))
                    .push(line(vec![
                        field("Email", &s.typed_jast_email)
                            .on_input(set_email)
                            .width(w(240.0))
                            .into(),
                        field("Password", &s.typed_jast_password)
                            .secure(true)
                            .on_input(set_password)
                            .on_submit(vn(VnAction::JastSignIn))
                            .width(w(200.0))
                            .into(),
                        secondary(
                            if s.signing_in_jast {
                                "Signing in…"
                            } else {
                                "Sign in"
                            },
                            ready.then(|| vn(VnAction::JastSignIn)),
                        ),
                    ]));
            }
        }
        // itch.io: an API key of yours (its official API).
        let mut itch_box = column![text("itch.io").size(15).font(SEMI).color(TEXT)].spacing(8);
        match &a.itch {
            Some(acc) => {
                itch_box = itch_box.push(
                    row![
                        weak(format!(
                            "Signed in as {} · {} games",
                            acc.name,
                            s.itch_owned.len()
                        )),
                        secondary("Sign out", Some(vn(VnAction::ItchSignOut))),
                    ]
                    .spacing(12)
                    .align_y(Alignment::Center),
                );
            }
            None => {
                let set = |t: String| edit(move |g| g.app.vn.typed_itch_key = t.clone());
                let ready = !s.signing_in_itch && !s.typed_itch_key.trim().is_empty();
                itch_box = itch_box
                    .push(
                        row![
                            weak(
                                "An API key of yours (itch.io's own way in for apps): make one for \
                                 Ichioshi on its API keys page, and paste it here.",
                            ),
                            link(
                                "API keys ↗",
                                Some(open_url(crate::vn::itch::KEYS_PAGE.to_owned()))
                            ),
                        ]
                        .spacing(10)
                        .align_y(Alignment::Center),
                    )
                    .push(line(vec![
                        pasteable(
                            field("API key", &s.typed_itch_key)
                                .secure(true)
                                .on_input(set)
                                .on_submit(vn(VnAction::ItchSignIn))
                                .width(w(360.0)),
                            set,
                        ),
                        secondary(
                            if s.signing_in_itch {
                                "Signing in…"
                            } else {
                                "Sign in"
                            },
                            ready.then(|| vn(VnAction::ItchSignIn)),
                        ),
                    ]));
            }
        }
        let mut c = column![
            vndb,
            rule(),
            steam,
            rule(),
            gog_box,
            rule(),
            jast_box,
            rule(),
            itch_box
        ]
        .spacing(16);
        // The stores signed in to on their own pages (MangaGamer, Johren,
        // DLsite): in Ichioshi's sign-in window.
        for shop in crate::vn::shop::Shop::ALL {
            if shop.adult() && !self.app.adult_on() {
                continue;
            }
            let mut b = column![text(shop.name()).size(15).font(SEMI).color(TEXT)].spacing(8);
            if a.shops.contains_key(&shop) {
                let n = s.shop_items.get(&shop).map_or(0, Vec::len);
                b = b.push(
                    row![
                        weak(format!("Signed in · {n} games")),
                        secondary("Sign out", Some(vn(VnAction::ShopSignOut(shop)))),
                    ]
                    .spacing(12)
                    .align_y(Alignment::Center),
                );
            } else {
                let waiting = s.signing_in_shop == Some(shop);
                b = b.push(weak(format!(
                    "{} Sign in on its own page, in Ichioshi's sign-in window: Ichioshi keeps that \
                     session, not your password.",
                    shop.about()
                )));
                b = b.push(secondary(
                    if waiting {
                        "Signing in, in its window…".to_owned()
                    } else {
                        format!("Sign in on {}'s page", shop.name())
                    },
                    (s.signing_in_shop.is_none()).then(|| vn(VnAction::ShopSignIn(shop))),
                ));
            }
            c = c.push(rule()).push(b);
        }
        if s.stores_signed_in() || a.vndb.is_some() {
            c = c.push(link(
                "Read my lists and games again",
                Some(vn(VnAction::RefreshStores)),
            ));
        }
        if let Some(e) = &s.store_error {
            c = c.push(error_text(e.clone()));
        }
        c.into()
    }
}
