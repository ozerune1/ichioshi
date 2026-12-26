//! The library on your servers, in the GUI: setting up Jellyfin, Sonarr
//! and Radarr; the library page's line about them; and a series' place on
//! them.

use iced::widget::{Column, column, row, space};
use iced::{Alignment, Element, Fill};

use super::series::{open_url, with_tip};
use super::{Gui, Message, act, edit};
use crate::app::Action;
use crate::app::discover_ui::Loaded;
use crate::app::servers_ui::ServersAction;
use crate::library::{ArrRef, Remote};
use crate::servers::arr::{Kind, Profile, RootFolder};

use super::style::*;

fn servers(a: ServersAction) -> Message {
    act(Action::Servers(a))
}

pub(super) use crate::app::servers_ui::ago;

impl Gui {
    /// Settings: Jellyfin, Sonarr and Radarr.
    pub(super) fn servers_settings(&self) -> Element<'_, Message> {
        let s = &self.app.servers;
        let offline = column![
            text("Offline copies").size(15).font(semi()).color(ink()),
            weak(format!(
                "Episodes saved from Jellyfin go to {}",
                self.app.library_dir().join("Offline").display()
            )),
        ]
        .spacing(2)
        .width(Fill);
        // A phone's: a few words, and each server in a box of its own.
        let mut c = if compact() {
            column![
                weak(
                    "Sonarr and Radarr manage and download your anime. Jellyfin streams it and \
                     remembers what you've watched."
                ),
                card(
                    column![self.jellyfin_settings(), super::library::rule(), offline].spacing(12)
                ),
                card(self.arr_settings(Kind::Sonarr)),
                card(self.arr_settings(Kind::Radarr)),
            ]
            .spacing(14)
        } else {
            column![
                weak(
                    "Sonarr (series) and Radarr (films) manage your anime and download it with \
                     their download client. Choosing a release here sends it to them. Jellyfin \
                     streams your anime and remembers what you've watched. Titles are matched to \
                     AniList with the community anime-lists mapping, so each season (or part of a \
                     split-cour season) is a separate anime with separate episode numbers."
                ),
                self.jellyfin_settings(),
                row![
                    offline,
                    desktop_only(secondary("Change…", Some(act(Action::PickLibraryFolder)))),
                ]
                .align_y(Alignment::Center),
                self.arr_settings(Kind::Sonarr),
                self.arr_settings(Kind::Radarr),
            ]
            .spacing(18)
        };
        let mut status = row![].spacing(10).align_y(Alignment::Center);
        status = status.push(
            if s.refreshing {
                weak("Loading from your servers…")
            } else if let Some(t) = s.refreshed {
                weak(format!("Updated {}", ago(t)))
            } else if s.config.any() {
                weak("Not loaded yet")
            } else {
                weak("Set up Sonarr or Radarr to see your library")
            }
            .width(Fill),
        );
        status = status.push(small(
            "Refresh",
            (s.config.any() && !s.refreshing).then(|| servers(ServersAction::Refresh)),
        ));
        c = c.push(status);
        for p in &s.problems {
            c = c.push(error_text(p.clone()));
        }
        c.into()
    }

    fn jellyfin_settings(&self) -> Element<'_, Message> {
        let s = &self.app.servers;
        let j = &s.config.jellyfin;
        let head = column![
            text("Jellyfin").size(15).font(semi()).color(ink()),
            weak("Plays your library and remembers where you left off."),
        ]
        .spacing(2);
        if j.signed_in() {
            return column![
                head,
                row![
                    dot(green()),
                    text(format!(
                        "Signed in as {} on {}",
                        j.username,
                        j.server_name.as_deref().unwrap_or("Jellyfin")
                    ))
                    .size(13)
                    .color(ink()),
                    desktop_layout(weak(crate::servers::base(&j.url))),
                    space::horizontal(),
                    small("Sign out", Some(servers(ServersAction::SignOut))),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
            ]
            .spacing(10)
            .into();
        }
        let set_url = |v: String| edit(move |g| g.app.servers.config.jellyfin.url = v.clone());
        let set_user =
            |v: String| edit(move |g| g.app.servers.config.jellyfin.username = v.clone());
        let set_password = |v: String| edit(move |g| g.app.servers.password = v.clone());
        let mut c = column![
            head,
            line(vec![
                pasteable(
                    field("Address, like http://nas:8096", &j.url)
                        .id("jellyfin-url")
                        .on_input(set_url)
                        .width(Fill),
                    set_url,
                ),
                pasteable(
                    field("Username", &j.username)
                        .id("jellyfin-user")
                        .on_input(set_user)
                        .width(w(200.0)),
                    set_user,
                ),
                pasteable(
                    field("Password", &s.password)
                        .id("jellyfin-password")
                        .secure(true)
                        .on_input(set_password)
                        .on_submit(servers(ServersAction::SignIn))
                        .width(w(200.0)),
                    set_password,
                ),
                primary(
                    if s.signing_in {
                        "Signing in…"
                    } else {
                        "Sign in"
                    },
                    (!s.signing_in).then(|| servers(ServersAction::SignIn)),
                ),
            ]),
            weak("Your password isn't saved. Jellyfin gives Ichioshi an access token instead."),
        ]
        .spacing(10);
        if let Some(e) = &s.jellyfin_error {
            c = c.push(error_text(e.clone()));
        }
        c.into()
    }

    fn arr_settings(&self, kind: Kind) -> Element<'_, Message> {
        let s = &self.app.servers;
        let account = match kind {
            Kind::Sonarr => &s.config.sonarr,
            Kind::Radarr => &s.config.radarr,
        };
        let (what, port) = match kind {
            Kind::Sonarr => ("Series: where they're kept, and downloading them.", 8989),
            Kind::Radarr => ("Films: where they're kept, and downloading them.", 7878),
        };
        let id = |f: &str| format!("{}-{f}", kind.name().to_lowercase());
        let set_url = move |v: String| edit(move |g| account_mut(g, kind).url = v.clone());
        let set_key = move |v: String| edit(move |g| account_mut(g, kind).api_key = v.clone());
        let about = s.about.get(&kind);
        let mut c = column![
            column![
                text(kind.name()).size(15).font(semi()).color(ink()),
                weak(what)
            ]
            .spacing(2),
            line(vec![
                pasteable(
                    field(&format!("Address, like http://nas:{port}"), &account.url)
                        .id(id("url"))
                        .on_input(set_url)
                        .width(Fill),
                    set_url,
                ),
                pasteable(
                    field("API key (in its Settings → General)", &account.api_key)
                        .id(id("key"))
                        .secure(true)
                        .on_input(set_key)
                        .on_submit(servers(ServersAction::Check(kind)))
                        .width(w(300.0)),
                    set_key,
                ),
                secondary(
                    if matches!(about, Some(Loaded::Loading)) {
                        "Checking…"
                    } else {
                        "Check"
                    },
                    (!matches!(about, Some(Loaded::Loading)))
                        .then(|| servers(ServersAction::Check(kind))),
                ),
            ]),
        ]
        .spacing(10);
        match about {
            Some(Loaded::Failed(e)) => c = c.push(error_text(e.clone())),
            Some(Loaded::Ready(about)) => {
                let profile = about
                    .profiles
                    .iter()
                    .find(|p| Some(p.id) == account.quality_profile)
                    .cloned();
                let folder = about
                    .folders
                    .iter()
                    .find(|f| Some(&f.path) == account.root_folder.as_ref())
                    .cloned();
                let version = row![
                    dot(green()),
                    text(format!("{} {}", kind.name(), about.version))
                        .size(13)
                        .color(ink()),
                ]
                .spacing(10)
                .align_y(Alignment::Center);
                let profile = dropdown(about.profiles.clone(), profile, move |p: Profile| {
                    edit(move |g| set_profile(g, kind, p.id))
                });
                let folder = dropdown(about.folders.clone(), folder, move |f: RootFolder| {
                    edit(move |g| set_folder(g, kind, f.path.clone()))
                });
                c = c.push(if compact() {
                    Element::from(
                        column![
                            version,
                            weak("Quality profile for new anime"),
                            profile,
                            weak("in folder"),
                            folder,
                        ]
                        .spacing(6),
                    )
                } else {
                    row![
                        version,
                        space::horizontal(),
                        weak("Quality profile for new anime"),
                        profile,
                        weak("in folder"),
                        folder,
                    ]
                    .spacing(10)
                    .align_y(Alignment::Center)
                    .into()
                });
            }
            _ if account.is_set() => {
                let chosen = account.quality_profile.is_some() && account.root_folder.is_some();
                c = c.push(weak(if chosen {
                    "Check the connection to change the settings for new anime."
                } else {
                    "Check the connection to choose the settings for new anime."
                }));
            }
            _ => {}
        }
        c.into()
    }

    /// The library page's line about the servers.
    pub(super) fn servers_line(&self) -> Element<'_, Message> {
        let s = &self.app.servers;
        let c = &s.config;
        let mut names = Vec::new();
        if c.sonarr.is_set() {
            names.push("Sonarr");
        }
        if c.radarr.is_set() {
            names.push("Radarr");
        }
        if c.jellyfin.signed_in() {
            names.push("Jellyfin");
        }
        let when = if s.refreshing {
            "updating…".to_owned()
        } else {
            s.refreshed.map(ago).unwrap_or_default()
        };
        let mut line = row![
            weak("On"),
            text(if names.is_empty() {
                "no servers yet".to_owned()
            } else {
                names.join(" · ")
            })
            .size(13)
            .font(semi())
            .color(ink()),
            weak(when),
            link(
                "Refresh",
                (c.any() && !s.refreshing).then(|| servers(ServersAction::Refresh))
            ),
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        if !s.problems.is_empty() {
            line = line.push(with_tip(
                text("⚠").size(14).color(gold()).into(),
                s.problems.join("\n"),
            ));
        }
        line.into()
    }

    /// The library page when the servers have nothing (yet).
    pub(super) fn servers_empty(&self) -> Element<'_, Message> {
        let s = &self.app.servers;
        let (title, note) = if !s.config.any() {
            (
                "Your servers aren't set up yet",
                "Add Sonarr and Radarr (and Jellyfin, to watch) in Settings.",
            )
        } else if s.refreshing || s.refreshed.is_none() {
            ("Loading from your servers…", "")
        } else {
            (
                "No anime on your servers yet",
                "Anime you add go to Sonarr or Radarr. Only titles on AniList are shown here.",
            )
        };
        let mut c = column![text(title).size(22).font(bold()).color(ink()), weak(note)]
            .spacing(8)
            .align_x(Alignment::Center);
        for p in &s.problems {
            c = c.push(error_text(p.clone()));
        }
        if !s.config.any() {
            c = c.push(gap(8.0)).push(primary(
                "Settings",
                Some(edit(|g| g.app.page = crate::app::Page::Settings)),
            ));
        }
        c.into()
    }

    /// A series' place on the servers (its page's last box).
    pub(super) fn remote_box<'a>(&'a self, id: u64, r: &'a Remote) -> Element<'a, Message> {
        let s = &self.app.servers;
        let (kind, what) = match r.arr {
            ArrRef::Sonarr { season, offset, .. } => (
                Kind::Sonarr,
                if offset > 0 {
                    format!("Season {season}, starting at episode {}", offset + 1)
                } else {
                    format!("Season {season}")
                },
            ),
            ArrRef::Radarr { .. } => (Kind::Radarr, "Film".to_owned()),
        };
        let account = match kind {
            Kind::Sonarr => &s.config.sonarr,
            Kind::Radarr => &s.config.radarr,
        };
        let arr = crate::servers::arr::Arr::new(kind, account, &reqwest::Client::new());
        let mut links = row![link(
            format!("Open in {} ↗", kind.name()),
            (!r.slug.is_empty()).then(|| open_url(arr.page(&r.slug)))
        )]
        .spacing(14);
        if let (Some(item), Some(j)) = (&r.jellyfin, self.app.jellyfin()) {
            links = links.push(link("Open in Jellyfin ↗", Some(open_url(j.page(item)))));
        }
        let have = r.episodes.values().filter(|e| e.file.is_some()).count();
        let mut c: Column<'_, Message> = column![
            row![
                text(format!("On {}", kind.name()))
                    .size(15)
                    .font(semi())
                    .color(green()),
                weak(format!(
                    "{what} · {} · {have} of {} available",
                    if r.monitored {
                        "monitored"
                    } else {
                        "not monitored"
                    },
                    r.episodes.len()
                )),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
            text(&r.path).size(12).color(faint()),
            links,
        ]
        .spacing(8);
        if r.jellyfin.is_none() && self.app.servers.config.jellyfin.signed_in() {
            c = c.push(weak(
                "Not in Jellyfin yet. It'll appear after Jellyfin's next library scan.",
            ));
        }
        let missing = r.episodes.values().filter(|e| e.file.is_none()).count();
        if missing > 0 && kind == Kind::Sonarr || have == 0 && kind == Kind::Radarr {
            c = c.push(small(
                match kind {
                    Kind::Sonarr => format!("Search with Sonarr for {missing} missing"),
                    Kind::Radarr => "Search with Radarr".into(),
                },
                (!s.busy.contains(&id)).then(|| {
                    servers(ServersAction::Search {
                        id,
                        episodes: Vec::new(),
                    })
                }),
            ));
        }
        if let Some(series) = self.app.library.find(id) {
            c = c
                .push(super::library::rule())
                .push(self.series_languages(series));
        }
        card(c)
    }
}

/// Sonarr's or Radarr's account, being changed (what was read of it goes).
fn account_mut(g: &mut Gui, kind: Kind) -> &mut crate::servers::ArrAccount {
    g.app.servers.about.remove(&kind);
    match kind {
        Kind::Sonarr => &mut g.app.servers.config.sonarr,
        Kind::Radarr => &mut g.app.servers.config.radarr,
    }
}

fn set_profile(g: &mut Gui, kind: Kind, id: u64) {
    match kind {
        Kind::Sonarr => g.app.servers.config.sonarr.quality_profile = Some(id),
        Kind::Radarr => g.app.servers.config.radarr.quality_profile = Some(id),
    }
}

fn set_folder(g: &mut Gui, kind: Kind, path: String) {
    match kind {
        Kind::Sonarr => g.app.servers.config.sonarr.root_folder = Some(path),
        Kind::Radarr => g.app.servers.config.radarr.root_folder = Some(path),
    }
}
