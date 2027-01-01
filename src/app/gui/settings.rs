//! Settings: the library, how downloads happen (BitTorrent, a debrid
//! service, Usenet, the VPN), your lists, Google Drive and the player.

use std::path::PathBuf;
use std::time::Instant;

use iced::widget::{Column, Row, column, container, row, space};
use iced::{Alignment, Element, Fill};

use super::library::rule;
use super::series::{open_url, with_tip};
use super::{Gui, Message, act, edit};
use crate::app::Action;
use crate::app::tracking_ui::TrackingAction;
use crate::debrid::Provider as DebridProvider;
use crate::tracking::Service;
use crate::vpn::{self, Fix, Forwarding, Port, Status};

use super::style::*;

const DEVICES_NOTE: &str = "Copy your linked accounts (lists, debrid, Usenet, servers, stores) to \
                            another device, so you don't have to sign in to each one again.";

/// A titled card of settings.
fn group<'a>(
    title: &'a str,
    note: &'a str,
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    // A phone's group is a page of its own, named in the bar on top.
    if compact() {
        return column![weak(note), content.into()].spacing(16).into();
    }
    card(
        column![
            column![box_title(title), weak(note)].spacing(4),
            rule(),
            content.into(),
        ]
        .spacing(14),
    )
}

impl Gui {
    pub(super) fn settings_page(&self) -> Element<'_, Message> {
        // A phone's: More, or one group.
        if compact() {
            use super::phone::Section;
            let Some(section) = self.settings_section else {
                return self.more_page();
            };
            return page(match section {
                Section::Library => column![self.library_settings(), self.adult_settings()]
                    .spacing(18)
                    .into(),
                Section::Theme => group(
                    "Theme",
                    "Changes how Ichioshi looks. The layout stays the same.",
                    self.theme_settings(),
                ),
                Section::Languages => self.language_settings(),
                Section::Downloading => self.download_settings(),
                Section::Usenet => self.usenet_settings(),
                Section::Vpn => self.vpn_settings(),
                Section::Lists => self.list_settings(),
                Section::Drive => group(
                    "Google Drive",
                    "Upload the playlist's episodes to a folder in your Drive, as separate files.",
                    self.drive_section(false),
                ),
                Section::Player => self.player_settings(),
                Section::Devices => group("Other devices", DEVICES_NOTE, self.devices_section()),
            });
        }
        let mut c = column![
            page_title(
                "Settings",
                "Torrents aren't seeded, except to watch party members until they have the \
                 episode. Each download stops when your files are complete."
                    .into()
            ),
            gap(10.0),
            group(
                "Theme",
                "Changes how Ichioshi looks. The layout stays the same.",
                self.theme_settings(),
            ),
            self.library_settings(),
            self.adult_settings(),
            self.language_settings(),
            self.download_settings(),
            self.usenet_settings(),
        ]
        .spacing(18)
        .max_width(980);
        if !self.app.debrid.config.enabled {
            c = c.push(self.vpn_settings());
        }
        // (Where the system can't run Ichioshi's browser by itself: just
        // before signing in to stores, which needs it.)
        if DESKTOP && self.app.browser.shown() {
            c = c.push(self.browser_settings());
        }
        c = c.push(self.list_settings()).push(group(
            "Other devices",
            DEVICES_NOTE,
            self.devices_section(),
        ));
        if DESKTOP {
            c = c
                .push(group(
                    "Google Drive",
                    "Upload the playlist's episodes to a folder in your Drive, as separate files.",
                    self.drive_section(false),
                ))
                .push(self.player_settings())
                .push(group(
                    "Controller",
                    "A larger layout for Steam Deck and gamepads, with d-pad navigation and \
                     button labels along the bottom.",
                    super::controller::settings(self),
                ))
                .push(self.update_settings());
        }
        page(c)
    }

    fn library_settings(&self) -> Element<'_, Message> {
        use crate::app::servers_ui::ServersAction;
        use crate::servers::LibraryMode;
        let s = &self.app.settings;
        let on_servers = self.app.servers_mode();
        let mode = row![
            chip(
                if DESKTOP {
                    "On this computer"
                } else {
                    "On this phone"
                },
                !on_servers,
                Some(act(Action::Servers(ServersAction::SetMode(
                    LibraryMode::Local
                ))))
            ),
            chip(
                "Jellyfin, Sonarr and Radarr",
                on_servers,
                Some(act(Action::Servers(ServersAction::SetMode(
                    LibraryMode::Servers
                ))))
            ),
        ]
        .spacing(8);
        if on_servers {
            return group(
                "Library",
                if DESKTOP {
                    "You're using the library on your servers. The one on this computer stays as \
                     it is for when you switch back."
                } else {
                    "You're using the library on your servers. The one on this phone stays as it \
                     is for when you switch back."
                },
                column![mode, self.servers_settings(), self.finished_setting()].spacing(14),
            );
        }
        group(
            "Library",
            "Each series has a separate folder here, and downloads go straight into it.",
            column![
                mode,
                row![
                    field("Library folder", &s.library_dir.display().to_string())
                        .on_input(|t| edit(move |g| g.app.settings.library_dir = PathBuf::from(&t)))
                        .width(Fill),
                    desktop_only(secondary("Browse…", Some(act(Action::PickLibraryFolder)))),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
                with_tip(
                    check(
                        "Prefer dual-audio releases",
                        s.prefer_dual_audio,
                        |on| edit(move |g| g.app.settings.prefer_dual_audio = on)
                    ),
                    "When two releases are equally good (both SeaDex \"best\", or the same Nyaa \
                     tier), choose the dual-audio one."
                        .into()
                ),
                self.finished_setting(),
            ]
            .spacing(14),
        )
    }

    /// Deleting what's been watched or read to its end (off unless you
    /// turn it on).
    fn finished_setting(&self) -> Element<'_, Message> {
        with_tip(
            check(
                "Delete episodes, chapters and volumes after you finish them",
                self.app.settings.delete_finished,
                |on| edit(move |g| g.app.settings.delete_finished = on),
            ),
            crate::app::DELETE_FINISHED_NOTE.into(),
        )
    }

    fn adult_settings(&self) -> Element<'_, Message> {
        group(
            "18+",
            crate::app::ADULT_NOTE,
            column![
                check("Show 18+", self.app.settings.adult, |on| edit(move |g| g
                    .app
                    .set_adult(on))),
                with_tip(
                    check(
                        "Put 18+ titles on your AniList and MyAnimeList lists",
                        self.app.settings.adult_lists,
                        |on| edit(move |g| g.app.settings.adult_lists = on)
                    ),
                    "When off, watching or reading them doesn't change your lists.".into()
                ),
            ]
            .spacing(14),
        )
    }

    fn download_settings(&self) -> Element<'_, Message> {
        let d = &self.app.debrid;
        let enabled = d.config.enabled;
        let mut c = column![
            with_tip(
                check("Use torrents", self.app.settings.torrents, |on| edit(
                    move |g| g.app.settings.torrents = on
                )),
                "When on, Ichioshi tries torrents first, then direct downloads. When off, it \
                 only uses direct downloads (original release files first)."
                    .into()
            ),
            row![
                chip(
                    if DESKTOP {
                        "BitTorrent, on this computer"
                    } else {
                        "BitTorrent, on this phone"
                    },
                    !enabled,
                    Some(act(Action::DebridSetEnabled(false)))
                ),
                chip(
                    "A debrid service",
                    enabled,
                    Some(act(Action::DebridSetEnabled(true)))
                ),
            ]
            .spacing(8)
        ]
        .spacing(14);
        if !enabled {
            c = c.push(weak(
                "Uploading is off: torrents aren't seeded, and each one stops as soon as the \
                 files you chose are complete. The one exception is a watch party, where the \
                 episode is shared with members who can only download with BitTorrent, until \
                 they have it.",
            ));
            return group("Downloading", "Where releases are downloaded from.", c);
        }
        let provider = d.config.provider;
        let mut providers = Row::new().spacing(8);
        for p in DebridProvider::ALL {
            providers = providers.push(chip(
                p.name(),
                p == provider,
                Some(edit(move |g| {
                    g.app.debrid.config.provider = p;
                    g.app.debrid.save();
                    g.app.debrid.account = None;
                    g.app.perform(Action::DebridCheck);
                })),
            ));
        }
        let key = d.config.keys.get(&provider).cloned().unwrap_or_default();
        let account: Element<'_, Message> = match &d.account {
            _ if d.checking => weak("Checking…").into(),
            Some((p, Ok(a))) if *p == provider => {
                let until = a
                    .until
                    .as_deref()
                    .map(|u| format!(" until {u}"))
                    .unwrap_or_default();
                if a.premium {
                    text(format!("✓ {} · premium{until}", a.name))
                        .size(13)
                        .color(green())
                        .into()
                } else {
                    text(format!("{} · not premium: downloads may not work", a.name))
                        .size(13)
                        .color(gold())
                        .into()
                }
            }
            Some((p, Err(e))) if *p == provider => error_text(e.clone()).into(),
            _ if d.config.key(provider).is_none() => text("Add your API key to download.")
                .size(13)
                .color(gold())
                .into(),
            _ => space().into(),
        };
        let set_key = move |k: String| {
            edit(move |g| {
                g.app.debrid.config.keys.insert(provider, k.clone());
                g.app.debrid.save();
                g.app.debrid.account = None;
            })
        };
        c = c
            .push(providers)
            .push(line(vec![
                text("API key").size(14).color(muted()).width(80).into(),
                pasteable(
                    field("Paste it here", &key)
                        .id("debrid-key")
                        .secure(true)
                        .on_input(set_key)
                        .on_submit(act(Action::DebridCheck))
                        .width(w(360.0)),
                    set_key,
                ),
                row![
                    secondary(
                        "Check",
                        d.config
                            .key(provider)
                            .is_some()
                            .then(|| act(Action::DebridCheck))
                    ),
                    link(
                        format!("Get your {} API key ↗", provider.name()),
                        Some(open_url(provider.key_page().to_owned()))
                    ),
                ]
                .spacing(10)
                .align_y(Alignment::Center)
                .into(),
            ]))
            .push(account)
            .push(weak(format!(
                "{} downloads each torrent on its servers, then {HERE} downloads just the files \
                 you pick over HTTPS. No BitTorrent traffic comes from here, and seeding is turned \
                 off.",
                provider.name()
            )));
        group("Downloading", "Where releases are downloaded from.", c)
    }

    fn usenet_settings(&self) -> Element<'_, Message> {
        let providers: Vec<_> = self
            .app
            .usenet
            .config
            .providers
            .iter()
            .filter(|p| p.usable())
            .collect();
        let mut list = Column::new().spacing(6);
        if providers.is_empty() {
            list = list.push(weak(
                "Add a Usenet provider to download releases from Usenet when they're available \
                 there.",
            ));
        } else {
            for p in providers {
                list = list.push(
                    row![
                        dot(green()),
                        body(p.label().to_owned()),
                        weak(format!(
                            "{}{}",
                            crate::app::counted(p.connections, "connection"),
                            if p.backup { " · backup" } else { "" }
                        )),
                    ]
                    .spacing(10)
                    .align_y(Alignment::Center),
                );
            }
        }
        group(
            "Usenet",
            "Releases on Usenet (AnimeTosho, TsukiHime) download from there. The rest download as \
             torrents.",
            row![
                list.width(Fill),
                secondary("Providers…", Some(act(Action::UsenetOpenProviders)))
            ]
            .align_y(Alignment::Center),
        )
    }

    fn vpn_settings(&self) -> Element<'_, Message> {
        let v = &self.app.vpn;
        const NOTE: &str = "All torrent connections (peers, DHT, trackers) go through the VPN. \
                            Nothing goes over your normal connection.";
        if !vpn::SUPPORTED {
            return group(
                "VPN",
                NOTE,
                weak("Downloading over a VPN isn't supported on this system yet."),
            );
        }
        let mut c = column![check(
            "Only download torrents over a VPN",
            v.config.enabled,
            |on| edit(move |g| {
                g.app.vpn.config.enabled = on;
                g.app.vpn.save();
            })
        )]
        .spacing(14);
        if !v.config.enabled {
            c = c.push(weak(
                "Torrents use your normal connection, or a system-wide VPN if one is on.",
            ));
            return group("VPN", NOTE, c);
        }
        let mut services = Row::new().spacing(8);
        for s in vpn::Service::ALL {
            services = services.push(chip(
                s.name(),
                s == v.config.service,
                Some(edit(move |g| {
                    g.app.vpn.config.service = s;
                    g.app.vpn.port_text = g
                        .app
                        .vpn
                        .config
                        .manual_port()
                        .map(|p| p.to_string())
                        .unwrap_or_default();
                    g.app.vpn.save();
                })),
            ));
        }
        c = c.push(services);
        let status = v.monitor.status();
        c = c.push(vpn_status(&status));
        if let Some(fix) = status.fix() {
            let label = match fix {
                Fix::PiaConnect => "Connect PIA",
                Fix::PiaForwardPorts => "Turn on port forwarding in PIA (reconnects)",
            };
            c = c.push(secondary(
                label,
                (!v.busy).then(|| act(Action::VpnFix(fix))),
            ));
        }
        let service = v.config.service;
        let mut forwarding = column![
            text("Port forwarding").size(14).font(medium()).color(ink()),
            weak(service.forwarding_help())
        ]
        .spacing(4);
        if service.forwarding() == Forwarding::Manual {
            let mut r = row![
                text("Forwarded port").size(13).color(muted()),
                field("none", &v.port_text)
                    .on_input(move |t| edit(move |g| {
                        let vpn = &mut g.app.vpn;
                        vpn.port_text = t.clone();
                        match t.trim().parse::<u16>().ok().filter(|p| *p > 0) {
                            Some(p) => vpn.config.ports.insert(service, p),
                            None => vpn.config.ports.remove(&service),
                        };
                        vpn.save();
                    }))
                    .width(100),
            ]
            .spacing(10)
            .align_y(Alignment::Center);
            if !v.port_text.trim().is_empty() && v.config.manual_port().is_none() {
                r = r.push(error_text("not a port number"));
            }
            forwarding = forwarding.push(r);
        }
        c = c.push(forwarding);

        // The network interface torrents are bound to.
        let mut list = vpn::interfaces();
        list.retain(|i| !i.loopback && i.up && i.ipv4.is_some());
        list.sort_by_key(|i| (!i.tunnel, i.name.clone()));
        let chosen = v.config.interface.clone();
        let pick = |label: String, value: Option<String>| {
            let on = chosen == value;
            chip(
                label,
                on,
                Some(edit(move |g| {
                    g.app.vpn.config.interface = value.clone();
                    g.app.vpn.save();
                })),
            )
        };
        let mut interfaces = vec![pick("Automatic".into(), None)];
        if let Some(name) = chosen.clone()
            && !list.iter().any(|i| i.name == name)
        {
            interfaces.push(pick(format!("{name} (not connected)"), Some(name)));
        }
        for i in &list {
            let ip = i.ipv4.map(|ip| ip.to_string()).unwrap_or_default();
            let kind = if i.mesh() {
                " · mesh network"
            } else if i.tunnel {
                " · tunnel"
            } else {
                ""
            };
            interfaces.push(pick(
                format!("{} · {ip}{kind}", i.name),
                Some(i.name.clone()),
            ));
        }
        let interfaces = Row::with_children(interfaces)
            .spacing(8)
            .wrap()
            .vertical_spacing(8);
        c = c.push(
            column![
                text("Network interface")
                    .size(14)
                    .font(medium())
                    .color(ink()),
                weak("Torrents only use this connection. Automatic finds your VPN."),
                interfaces,
            ]
            .spacing(6),
        );
        c = c.push(weak("If the VPN drops, torrents stop until it's back."));
        group("VPN", NOTE, c)
    }

    fn list_settings(&self) -> Element<'_, Message> {
        let vn = group(
            "VNDB, Steam & GOG",
            "Visual novels: your VNDB list and the games you own on Steam and GOG. GOG games are \
             downloaded and played in Ichioshi, and Steam games through Steam.",
            self.vn_settings(),
        );
        column![self.anilist_settings(), vn].spacing(18).into()
    }

    fn anilist_settings(&self) -> Element<'_, Message> {
        let t = &self.app.tracking;
        group(
            "AniList & MyAnimeList",
            "Sign in to update your lists from Ichioshi. Changes go to every list you're signed in \
             to.",
            column![
                self.account_box(Service::AniList),
                rule(),
                self.account_box(Service::Mal),
                rule(),
                self.lists_health(),
                with_tip(
                    check(
                        "Update my progress when I finish an episode in the player",
                        t.config.sync_watched,
                        |on| edit(move |g| {
                            g.app.tracking.config.sync_watched = on;
                            g.app.tracking.save();
                        })
                    ),
                    "Titles that were planned, on hold or dropped change to watching. Finishing \
                     the last episode marks the title completed. The days you finish the first and \
                     the last are saved as its start and finish dates, if your list has none."
                        .into()
                ),
            ]
            .spacing(16),
        )
    }

    /// Changes that haven't got to your lists, and what the lists say
    /// differently.
    fn lists_health(&self) -> Element<'_, Message> {
        let a = &self.app;
        let mut c = Column::new().spacing(16);
        let waiting = a.waiting_changes();
        if !waiting.is_empty() {
            let mut w = column![
                text("Changes not saved yet")
                    .size(15)
                    .font(semi())
                    .color(ink()),
                weak("Kept on this device until each site has them."),
            ]
            .spacing(8);
            for j in &waiting {
                let mut buttons = Row::new().spacing(8).align_y(Alignment::Center);
                if j.late {
                    let id = j.id;
                    let press = |action| Some(act(Action::Tracking(action)));
                    buttons = buttons
                        .push(small("Try again", press(TrackingAction::Retry(Some(id)))))
                        .push(link("Discard", press(TrackingAction::Discard(id))));
                }
                let color = if j.late { gold() } else { faint() };
                w = w.push(list_row(
                    j.title.clone(),
                    vec![
                        weak(j.change.clone()).into(),
                        text(j.why.clone()).size(13).color(color).into(),
                    ],
                    buttons.into(),
                ));
            }
            c = c.push(w).push(rule());
        }
        let checks = a.list_checks();
        if !checks.is_empty() {
            let mut d = column![
                text(crate::app::list_changes::checks_title(checks.len()))
                    .size(15)
                    .font(semi())
                    .color(ink()),
                weak(crate::app::list_changes::CHECKS_NOTE),
            ]
            .spacing(8);
            let mut all = Row::new().spacing(8);
            for (label, action) in crate::app::list_changes::copy_all(&checks) {
                all = all.push(secondary(label, Some(act(Action::Tracking(action)))));
            }
            d = d.push(all.wrap().vertical_spacing(8));
            let more = checks.len().saturating_sub(CHECKS_SHOWN);
            for k in checks.into_iter().take(CHECKS_SHOWN) {
                let buttons = (k.fixes.into_iter())
                    .map(|(label, action)| small(label, Some(act(Action::Tracking(action)))));
                d = d.push(list_row(
                    k.title,
                    k.says.into_iter().map(|s| weak(s).into()).collect(),
                    Row::with_children(buttons).spacing(8).into(),
                ));
            }
            if more > 0 {
                d = d.push(weak(format!("And {more} more.")));
            }
            c = c.push(d).push(rule());
        }
        c.into()
    }

    /// Signed in, signing in, or how to.
    fn account_box(&self, service: Service) -> Element<'_, Message> {
        let t = &self.app.tracking;
        let mut c = column![text(service.name()).size(15).font(semi()).color(ink())].spacing(8);
        if let Some(e) = t.errors.get(&service) {
            c = c.push(error_text(e.clone()));
        }
        if t.signed_in(service) {
            let who = match service {
                Service::AniList => t.config.anilist.user.as_ref().map(|u| u.name.clone()),
                Service::Mal => t.config.mal.user.clone(),
            }
            .unwrap_or_default();
            return c
                .push(
                    row![
                        dot(green()),
                        body(format!("Signed in as {who}")),
                        space::horizontal(),
                        secondary(
                            "Sign out",
                            Some(act(Action::Tracking(TrackingAction::SignOut(service))))
                        ),
                    ]
                    .spacing(10)
                    .align_y(Alignment::Center),
                )
                .into();
        }
        if let Some(job) = t.signing_in.as_ref().filter(|j| j.service == service) {
            let mut r = row![
                weak("Finish signing in using your browser…"),
                secondary(
                    "Cancel",
                    Some(act(Action::Tracking(TrackingAction::CancelSignIn)))
                ),
            ]
            .spacing(10)
            .align_y(Alignment::Center);
            if let Some(url) = &job.url {
                r = r.push(link(
                    "Open the sign-in page again ↗",
                    Some(open_url(url.clone())),
                ));
            }
            return c.push(r).into();
        }
        let sign_in = primary(
            format!("Sign in with {}", service.name()),
            t.signing_in
                .is_none()
                .then(|| act(Action::Tracking(TrackingAction::SignIn(service)))),
        );
        // A client's built in: one button (your own, if you'd rather).
        if t.just_sign_in(service) {
            return c
                .push(
                    row![
                        sign_in,
                        link(
                            "Use a custom API client",
                            Some(edit(move |g| {
                                g.app.tracking.own_client.insert(service);
                            }))
                        ),
                    ]
                    .spacing(14)
                    .align_y(Alignment::Center),
                )
                .into();
        }
        let redirect = crate::tracking::redirect_url(service);
        let (site, site_url, kind) = match service {
            Service::AniList => (
                "anilist.co/settings/developer",
                "https://anilist.co/settings/developer",
                "any name",
            ),
            Service::Mal => (
                "myanimelist.net/apiconfig",
                "https://myanimelist.net/apiconfig",
                "App Type \"other\", any name and description",
            ),
        };
        let id = match service {
            Service::AniList => t.config.anilist.client_id.clone(),
            Service::Mal => t.config.mal.client_id.clone(),
        };
        let set_id = move |v: String| {
            edit(move |g| {
                let c = &mut g.app.tracking.config;
                match service {
                    Service::AniList => c.anilist.client_id = v.clone(),
                    Service::Mal => c.mal.client_id = v.clone(),
                }
            })
        };
        let set_secret = move |v: String| {
            edit(move |g| {
                let c = &mut g.app.tracking.config;
                match service {
                    Service::AniList => c.anilist.client_secret = v.clone(),
                    Service::Mal => c.mal.client_secret = v.clone(),
                }
            })
        };
        c = c
            .push(
                row![
                    weak("1. Create an API client at"),
                    link(format!("{site} ↗"), Some(open_url(site_url.to_owned()))),
                    weak(format!("({kind}).")),
                ]
                .spacing(4)
                .align_y(Alignment::Center)
                .wrap()
                .vertical_spacing(4),
            )
            .push(
                row![
                    weak("2. Set its redirect URL"),
                    container(text(redirect.clone()).size(12).font(MONO).color(ink()))
                        .padding([3, 8])
                        .style(|_| pill(surface2())),
                    link("Copy", Some(copy(redirect))),
                ]
                .spacing(8)
                .align_y(Alignment::Center)
                .wrap()
                .vertical_spacing(4),
            )
            .push(line(vec![
                weak("3. Enter the client ID").into(),
                pasteable(
                    field("Client ID", &id).on_input(set_id).width(w(320.0)),
                    set_id,
                ),
            ]));
        // AniList's code grant needs the secret; MyAnimeList shows one for
        // some kinds of client only.
        let (secret, note) = match service {
            Service::AniList => (&t.config.anilist.client_secret, "    and the client secret"),
            Service::Mal => (
                &t.config.mal.client_secret,
                "    and the client secret, if it shows one",
            ),
        };
        let note = if compact() { note.trim_start() } else { note };
        c = c.push(line(vec![
            weak(note).into(),
            pasteable(
                field("Client secret", secret)
                    .id(match service {
                        Service::AniList => "anilist-secret",
                        Service::Mal => "mal-secret",
                    })
                    .secure(true)
                    .on_input(set_secret)
                    .width(w(320.0)),
                set_secret,
            ),
        ]));
        let mut end = row![sign_in].spacing(14).align_y(Alignment::Center);
        if t.built_in.contains_key(&service) {
            end = end.push(link(
                "Use Ichioshi's client instead",
                Some(edit(move |g| g.app.tracking.use_built_in(service))),
            ));
        }
        c.push(end).into()
    }

    /// Google Drive: the one-time setup, signing in, the folder; and
    /// uploading `export`, if there's one.
    /// Google Drive's sign-in and folder; on the playlist page (`playlist`),
    /// also the upload of its episodes.
    pub(super) fn drive_section(&self, playlist: bool) -> Element<'_, Message> {
        use crate::app::drive_ui::{SETUP_STEPS, short_client_id};
        let d = &self.app.drive;
        let upload = d.upload.as_ref();
        let Some(client) = &d.account.client else {
            let mut steps = Column::new().spacing(4);
            for step in SETUP_STEPS {
                steps = steps.push(weak(step));
            }
            return column![
                body(
                    "To upload, Ichioshi needs an OAuth client from your Google Cloud project (a \
                     one-time setup)."
                ),
                row![
                    secondary("Load client file…", Some(act(Action::DriveLoadClient))),
                    link(
                        "Google Cloud Console ↗",
                        Some(open_url(
                            "https://console.cloud.google.com/apis/credentials".into()
                        ))
                    ),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
                steps,
            ]
            .spacing(12)
            .into();
        };
        if let Some(job) = &d.signing_in {
            let mut r = row![
                weak("Finish signing in using your browser…"),
                secondary("Cancel", Some(act(Action::DriveCancelSignIn))),
            ]
            .spacing(10)
            .align_y(Alignment::Center);
            if let Some(url) = &job.url {
                r = r.push(link(
                    "Open the sign-in page again ↗",
                    Some(open_url(url.clone())),
                ));
            }
            return r.into();
        }
        let Some(email) = d.account.email.as_ref().filter(|_| d.drive.is_some()) else {
            return row![
                primary("Sign in with Google", Some(act(Action::DriveSignIn))),
                weak(format!("Client {}", short_client_id(&client.id))),
                link("Change client file…", Some(act(Action::DriveLoadClient))),
            ]
            .spacing(12)
            .align_y(Alignment::Center)
            .into();
        };
        let uploading = upload.is_some_and(|r| r.running());
        let folder: Element<'_, Message> = match &d.account.folder {
            Some(f) => text(f.path.clone())
                .size(14)
                .font(semi())
                .color(ink())
                .into(),
            None => text("no folder chosen").size(14).color(gold()).into(),
        };
        let mut c = column![
            row![
                dot(green()),
                body(format!("Signed in as {email}")),
                link("Sign out", (!uploading).then(|| act(Action::DriveSignOut))),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
            row![
                weak("Upload to"),
                folder,
                small(
                    "Choose folder…",
                    (!uploading).then(|| act(Action::DriveChooseFolder))
                ),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        ]
        .spacing(12);
        match upload {
            Some(run) if run.running() => {
                c = c.push(
                    row![
                        body(format!(
                            "Uploading {} of {} · {}",
                            run.current + 1,
                            run.items.len(),
                            run.current_name()
                        )),
                        container(bar(run.progress, accent(), 6.0)).width(220),
                        weak(format!(
                            "{:.0}% · {}",
                            run.progress * 100.0,
                            run.time_left(Instant::now())
                        )),
                        small("Cancel", Some(act(Action::DriveCancelUpload))),
                    ]
                    .spacing(10)
                    .align_y(Alignment::Center),
                );
            }
            _ => {
                let items = &self.app.playlist.items;
                if playlist && !items.is_empty() {
                    c = c.push(weak(
                        "Each episode is uploaded as a separate file, numbered “1) title” in \
                         playlist order, in a new folder named after the date and time. Nothing is \
                         zipped.",
                    ));
                }
                let mut r = Row::new().spacing(10).align_y(Alignment::Center);
                // This playlist, just as it is, is already up.
                let already =
                    upload.is_some_and(|r| matches!(r.result, Some(Ok(_))) && r.items == *items);
                if playlist && !items.is_empty() && !already {
                    let missing = items.iter().any(|i| !i.path.is_file());
                    r = r.push(primary(
                        format!(
                            "Upload {} episode{} to Drive",
                            items.len(),
                            if items.len() == 1 { "" } else { "s" }
                        ),
                        (d.account.folder.is_some() && !missing)
                            .then(|| act(Action::DriveUploadPlaylist)),
                    ));
                }
                match upload.and_then(|run| run.result.as_ref().map(|res| (run, res))) {
                    Some((run, Ok(folder))) => {
                        let n = run.items.len();
                        r = r.push(
                            text(format!(
                                "Uploaded {n} episode{} to “{}”",
                                if n == 1 { "" } else { "s" },
                                folder.name
                            ))
                            .size(13)
                            .color(green()),
                        );
                        if let Some(l) = &folder.link {
                            r = r.push(link("Open in Drive ↗", Some(open_url(l.clone()))));
                        }
                    }
                    Some((_, Err(e))) if e != "cancelled" => {
                        r = r.push(with_tip(error_text("Upload failed").into(), e.clone()));
                    }
                    _ => {}
                }
                c = c.push(r);
            }
        }
        c.into()
    }

    /// Which audio and subtitles play: in the player (files here and
    /// Jellyfin's streams), as the library's default tracks, and for
    /// remuxes. Series can have their own (on their pages).
    fn language_settings(&self) -> Element<'_, Message> {
        let note = if self.app.servers_mode() {
            "The default audio and subtitles for the player (from Jellyfin or from files here) and \
             for remuxes. You can set different languages on a series' page, and switch tracks \
             while watching."
        } else {
            "The default audio and subtitles for the player, your library files (every track is \
             kept) and remuxes. You can set different languages on a series' page."
        };
        group(
            "Languages",
            note,
            super::series::lang_editor(&self.app.settings.prefs, |p| {
                edit(move |g| {
                    g.app.settings.prefs = p.clone();
                    g.app.recheck_defaults();
                    g.app.pages.last_stats = None;
                    if let Some(player) = &mut g.player {
                        player.use_languages(&p);
                    }
                })
            }),
        )
    }

    fn player_settings(&self) -> Element<'_, Message> {
        let player = self.media_player_settings();
        if cfg!(windows) {
            let games = group(
                "Windows games",
                "The Windows locale for GOG games. It only affects the games, and you can change \
                 it on a game's page.",
                self.windows_locale_settings(),
            );
            return column![player, games].spacing(18).into();
        }
        if !cfg!(target_os = "linux") {
            return player;
        }
        let games = group(
            "Windows games",
            "Windows games from GOG run with Wine or Proton (from Steam, or a community build \
             such as GE or CachyOS). You can change this on a game's page.",
            self.runner_settings(),
        );
        column![player, games].spacing(18).into()
    }

    fn media_player_settings(&self) -> Element<'_, Message> {
        let p = &self.app.settings.player;
        group(
            "Player",
            "Also available in the player's settings.",
            column![
                check("Skip openings automatically", p.skip_openings, |on| edit(
                    move |g| g.app.settings.player.skip_openings = on
                )),
                check("Skip endings automatically", p.skip_endings, |on| edit(
                    move |g| g.app.settings.player.skip_endings = on
                )),
                check(
                    "Play the next episode automatically",
                    p.autoplay,
                    |on| edit(move |g| g.app.settings.player.autoplay = on)
                ),
                check(
                    "Stream from official services first (Pluto TV, Tubi, TVer, Niconico, Bilibili \
                     TV and YouTube, all free)",
                    p.official_first,
                    |on| edit(move |g| g.app.settings.player.official_first = on)
                ),
            ]
            .spacing(12),
        )
    }
}

impl Gui {
    /// A newer Ichioshi: checking, downloading and installing it.
    /// Ichioshi's browser on a system without WebKitGTK (SteamOS): GNOME's
    /// Flatpak runtime, got from Flathub when you say.
    fn browser_settings(&self) -> Element<'_, Message> {
        use crate::app::browser_ui::BrowserAction;
        use crate::web_sign_in::{Engine, GNOME_RUNTIME_SIZE};
        let b = &self.app.browser;
        let mut c = column![].spacing(12);
        c = match &b.engine {
            _ if b.getting => c.push(weak(
                "Downloading the GNOME runtime from Flathub… This takes a few minutes, and you can \
                 keep using Ichioshi.",
            )),
            Some(Engine::Flatpak(r)) => c.push(
                text(format!("✓ Running in the GNOME runtime from Flathub ({r})"))
                    .size(13)
                    .color(green()),
            ),
            Some(Engine::Missing { flatpak: false }) => c.push(body(
                "Install webkit2gtk-4.1 with your package manager, then restart Ichioshi.",
            )),
            _ => c.push(
                row![
                    primary(
                        "Download from Flathub",
                        Some(act(Action::Browser(BrowserAction::GetRuntime)))
                    ),
                    weak(format!(
                        "The GNOME runtime, {GNOME_RUNTIME_SIZE}, downloaded once"
                    )),
                ]
                .spacing(12)
                .align_y(Alignment::Center),
            ),
        };
        if let Some(e) = b.error.as_ref().filter(|_| !b.getting) {
            c = c.push(
                text(format!("Couldn't download it: {e}"))
                    .size(13)
                    .color(red()),
            );
        }
        group(
            "Built-in browser",
            "Used for signing in to stores, and for download sites and links that check your \
             browser (such as Kimochi Gaming and ouo.io). It needs WebKitGTK, which this system \
             doesn't have (SteamOS doesn't include it), so it runs in GNOME's Flatpak runtime \
             instead.",
            c,
        )
    }

    pub(super) fn update_settings(&self) -> Element<'_, Message> {
        use crate::app::update_ui::{Status as U, UpdateAction as A};
        use crate::app::{fmt_bytes, servers_ui::ago};
        let up = |a: A| act(Action::Update(a));
        let u = &self.app.update;
        let checked = u
            .checked
            .map(|t| format!(" · checked {}", ago(t)))
            .unwrap_or_default();
        let mut c = column![body(format!(
            "This is Ichioshi {}.",
            crate::update::Version::current()
        ))]
        .spacing(12);
        let whats_new = |r: &crate::update::Release| {
            column![
                text(r.name.clone()).size(15).font(semi()).color(ink()),
                weak(clip(&r.summary(8), 700)),
                link("What's new ↗", Some(open_url(r.page.clone()))),
            ]
            .spacing(6)
        };
        c = match &u.status {
            U::Idle => c.push(secondary("Check for updates", Some(up(A::Check)))),
            U::Checking => c.push(weak("Checking GitHub…")),
            U::UpToDate => c.push(
                row![
                    text(format!("✓ Up to date{checked}"))
                        .size(13)
                        .color(green()),
                    small("Check again", Some(up(A::Check))),
                ]
                .spacing(12)
                .align_y(Alignment::Center),
            ),
            U::Available(r) => c.push(whats_new(r)).push(match &r.asset {
                Some(a) => row![primary(
                    format!("Download and install ({})", fmt_bytes(a.size)),
                    Some(up(A::Download))
                )],
                None => row![weak(
                    "There's no download for this system. Get it from the release page."
                )],
            }),
            U::Downloading { release, .. } => {
                let p = u.progress().unwrap_or(0.0);
                let size = release.asset.as_ref().map_or(0, |a| a.size);
                c.push(whats_new(release)).push(
                    column![
                        row![
                            weak(format!(
                                "Downloading… {:.0}% of {}",
                                p * 100.0,
                                fmt_bytes(size)
                            )),
                            space::horizontal(),
                            small("Cancel", Some(up(A::Cancel))),
                        ]
                        .align_y(Alignment::Center),
                        bar(p, accent(), 6.0),
                    ]
                    .spacing(8),
                )
            }
            U::Ready { release, .. } => c.push(whats_new(release)).push(
                row![
                    primary("Restart to update", Some(up(A::Install))),
                    weak(if crate::update::this_install().is_package() {
                        "Downloaded and verified. Ichioshi will close, your system will ask for \
                         your password to install the update, and Ichioshi will reopen."
                    } else {
                        "Downloaded and verified. Ichioshi will close and reopen."
                    }),
                ]
                .spacing(12)
                .align_y(Alignment::Center),
            ),
            U::Failed { release, error } => {
                if let Some(r) = release {
                    c = c.push(whats_new(r));
                }
                c.push(error_text(error.clone())).push(secondary(
                    "Try again",
                    Some(up(if release.is_some() {
                        A::Download
                    } else {
                        A::Check
                    })),
                ))
            }
        };
        let on = self.app.settings.check_updates;
        group(
            "Updates",
            "New versions come from Ichioshi's releases on GitHub. Each download is checked \
             against GitHub's SHA-256 checksum before it's installed.",
            c.push(check("Check for updates when Ichioshi starts", on, |on| {
                edit(move |g| g.app.settings.check_updates = on)
            })),
        )
    }
}

/// Where the VPN is at.
fn vpn_status<'a>(status: &Status) -> Element<'a, Message> {
    match status {
        Status::Off => space().into(),
        Status::Checking => weak("Looking for the VPN…").into(),
        Status::Down { reason, .. } => text(format!("Not connected: {reason}"))
            .size(13)
            .color(gold())
            .into(),
        Status::Up {
            interface,
            ip,
            port,
            ..
        } => {
            let (color, line) = match port {
                Port::Open(p) => (green(), format!("✓ Port {p} forwarded")),
                Port::Requesting => (muted(), "Getting a forwarded port…".to_owned()),
                Port::Unavailable(why) | Port::None(why) => {
                    (faint(), format!("No forwarded port: {why}"))
                }
            };
            column![
                text(format!("✓ Connected: {interface} ({ip})"))
                    .size(13)
                    .color(green()),
                text(line).size(13).color(color),
            ]
            .spacing(4)
            .into()
        }
    }
}

/// Put `s` on the clipboard.
fn copy(s: String) -> Message {
    edit(move |g| g.copy = Some(s.clone()))
}

/// How many titles that differ are listed one by one.
const CHECKS_SHOWN: usize = 25;

/// A title, what's said of it, and its buttons (a phone's: underneath).
fn list_row<'a>(
    title: String,
    says: Vec<Element<'a, Message>>,
    buttons: Element<'a, Message>,
) -> Element<'a, Message> {
    let said = column![
        text(title).size(14).font(semi()).color(ink()),
        Column::with_children(says).spacing(2),
    ]
    .spacing(2);
    if compact() {
        column![said, buttons].spacing(8).into()
    } else {
        row![said.width(Fill), buttons]
            .spacing(14)
            .align_y(Alignment::Center)
            .into()
    }
}
