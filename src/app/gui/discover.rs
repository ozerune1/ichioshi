//! Discover: AniList's anime, in any order, by season, year and score,
//! narrowed by type, genre, tag and your lists.

use chrono::Datelike;
use iced::widget::{Column, Row, column, container, row, space, stack};
use iced::{Alignment, Color, Element};

use super::{Gui, Message, act, edit, nav};
use crate::app::discover_ui::{LIST_CHOICES, Loaded, list_choice_name, score_name};
use crate::app::{Action, Origin};
use crate::browse::{self, COUNTRIES, Filter, GENRES, Media, Scores, Season, Sort};
use crate::tracking::{Service, Status};

use super::style::*;
use super::tiles::{self, Poster};

/// A choice in a dropdown: a value (or none) and what it's called.
#[derive(Debug, Clone, PartialEq)]
struct Pick {
    value: Option<String>,
    label: String,
}

impl std::fmt::Display for Pick {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.label)
    }
}

/// The earliest year Discover offers.
const FIRST_YEAR: i32 = 1960;

/// When an episode airs, here: "Fri 23:30".
pub(super) fn when(at: i64, format: &str) -> String {
    chrono::DateTime::from_timestamp(at, 0)
        .map(|t| t.with_timezone(&chrono::Local).format(format).to_string())
        .unwrap_or_default()
}

/// The least and the most a score (`what`: a visual novel's is a "rating")
/// may be: "Min score: 70%", "Max score: any". Picking one does `pick` with
/// the two as they then are.
pub(super) fn score_menus<'a>(
    now: Scores,
    what: &str,
    pick: impl Fn(Scores) -> Message + Copy + 'a,
) -> [Element<'a, Message>; 2] {
    let menu = |name: &str, picks: Vec<u8>, with: fn(Scores, Option<u8>) -> Scores| {
        let choices: Vec<Scores> = std::iter::once(None)
            .chain(picks.iter().copied().map(Some))
            .map(|s| with(now, s))
            .collect();
        let labels = std::iter::once(None)
            .chain(picks.into_iter().map(Some))
            .map(|s| format!("{name} {what}: {}", score_name(s).to_lowercase()))
            .collect();
        let at = choices.iter().position(|s| *s == now).unwrap_or(0);
        super::vn::opts(labels, at, move |i| pick(choices[i]))
    };
    [
        menu("Min", now.mins(), |s, min| Scores { min, ..s }),
        menu("Max", now.maxes(), |s, max| Scores { max, ..s }),
    ]
}

impl Gui {
    /// Your list's status for an anime (AniList's, else MyAnimeList's).
    pub(super) fn list_status(&self, m: &Media) -> Option<Status> {
        let t = &self.app.tracking;
        t.lists
            .get(&Service::AniList)
            .and_then(|l| l.get(&m.id))
            .or_else(|| m.id_mal.and_then(|k| t.lists.get(&Service::Mal)?.get(&k)))
            .map(|e| e.status)
    }

    /// For 18+ manga: AniList's, or nhentai's (Discover and Search).
    pub(super) fn source_switch(&self) -> Option<Element<'_, Message>> {
        let a = &self.app;
        if a.kind() != crate::media::MediaKind::Manga || !a.adult_on() {
            return None;
        }
        let on = a.discover.nh.on;
        Some(
            row![
                chip("AniList", !on, Some(edit(|g| g.app.set_nhentai(false)))),
                chip("nhentai", on, Some(edit(|g| g.app.set_nhentai(true)))),
            ]
            .spacing(8)
            .into(),
        )
    }

    /// nhentai's galleries: by how popular or new, in a language, by your
    /// words (its search's).
    fn nhentai_discover(&self) -> Element<'_, Message> {
        use crate::app::nhentai_ui::NH_LANGUAGES;
        use crate::manga::online::NhSort;
        let nh = &self.app.discover.nh;
        let small = compact();
        let sorts: Vec<Pick> = NhSort::ALL
            .iter()
            .map(|s| Pick {
                value: Some(format!("{s:?}")),
                label: s.name().to_owned(),
            })
            .collect();
        let sort_now = sorts
            .iter()
            .find(|p| p.value.as_deref() == Some(&format!("{:?}", nh.ask.sort)))
            .cloned();
        let languages: Vec<Pick> = NH_LANGUAGES
            .iter()
            .map(|(name, tag)| Pick {
                value: tag.map(str::to_owned),
                label: (*name).to_owned(),
            })
            .collect();
        let language_now = languages
            .iter()
            .find(|p| p.value == nh.ask.language)
            .cloned();
        let controls = row![
            dropdown(sorts, sort_now, |p: Pick| {
                edit(move |g| {
                    if let Some(s) = NhSort::ALL
                        .into_iter()
                        .find(|s| p.value.as_deref() == Some(&format!("{s:?}")))
                    {
                        g.app.discover.nh.ask.sort = s;
                    }
                })
            }),
            dropdown(languages, language_now, |p: Pick| {
                edit(move |g| g.app.discover.nh.ask.language = p.value.clone())
            }),
        ]
        .spacing(10);
        let search = row![
            field("Search nhentai: words, tags, artist:name, -word", &nh.typed)
                .on_input(|q| edit(move |g| g.app.discover.nh.typed = q.clone()))
                .on_submit(edit(|g| {
                    g.app.discover.nh.ask.words = g.app.discover.nh.typed.trim().to_owned()
                }))
                .padding([10, 14]),
            secondary(
                "Search",
                Some(edit(|g| {
                    g.app.discover.nh.ask.words = g.app.discover.nh.typed.trim().to_owned()
                }))
            ),
        ]
        .spacing(10)
        .align_y(Alignment::Center);
        let body: Element<'_, Message> = match nh.cache.get(&nh.ask).map(|(l, _)| l) {
            None | Some(Loaded::Loading) => weak("Searching nhentai…").into(),
            Some(Loaded::Failed(e)) => column![
                error_text(format!("Couldn't load nhentai: {e}")),
                secondary(
                    "Try again",
                    Some(edit(|g| {
                        let ask = g.app.discover.nh.ask.clone();
                        g.app.discover.nh.cache.remove(&ask);
                    }))
                ),
            ]
            .spacing(10)
            .into(),
            Some(Loaded::Ready(shelf)) if shelf.items.is_empty() => {
                weak("No results on nhentai.").into()
            }
            Some(Loaded::Ready(shelf)) => {
                let grid = Row::with_children(
                    shelf
                        .items
                        .iter()
                        .map(|m| self.media_card(m, Origin::Discover)),
                )
                .spacing(if small { POSTER_GAP } else { 24.0 })
                .wrap()
                .vertical_spacing(if small { 18 } else { 28 });
                let end = list_end(&shelf.more, shelf.next, act(Action::MoreDiscover));
                column![grid].push(end).into()
            }
        };
        let switch = self.source_switch().unwrap_or_else(|| space().into());
        if small {
            return page(column![
                switch,
                gap(12.0),
                controls.wrap().vertical_spacing(8),
                gap(10.0),
                search,
                gap(16.0),
                body,
            ]);
        }
        page(column![
            page_title(
                "Discover",
                "nhentai galleries. Open one to read it, save it or add it to your library (never \
                 to your lists)."
                    .into()
            ),
            gap(14.0),
            switch,
            gap(14.0),
            controls.wrap().vertical_spacing(8),
            gap(10.0),
            search,
            gap(24.0),
            body,
        ])
    }

    pub(super) fn discover_page(&self) -> Element<'_, Message> {
        if self.app.vns_shown() {
            return self.vn_discover();
        }
        if self.app.nhentai_shown() {
            return self.nhentai_discover();
        }
        let d = &self.app.discover;
        let f = &d.filter;
        let today = chrono::Local::now().date_naive();
        let small = compact();

        // Sort, season, year, format.
        let sorts: Vec<Pick> = Sort::ALL
            .iter()
            .map(|s| Pick {
                value: Some(format!("{s:?}")),
                label: s.name().to_owned(),
            })
            .collect();
        let sort_now = sorts
            .iter()
            .find(|p| p.value.as_deref() == Some(&format!("{:?}", f.sort)))
            .cloned();
        let mut seasons = vec![Pick {
            value: None,
            label: "Any season".into(),
        }];
        seasons.extend(Season::ALL.iter().map(|s| Pick {
            value: Some(s.anilist().to_owned()),
            label: s.name().to_owned(),
        }));
        let season_now = seasons
            .iter()
            .find(|p| p.value.as_deref() == f.season.map(Season::anilist))
            .cloned();
        let mut years = vec![Pick {
            value: None,
            label: "Any year".into(),
        }];
        years.extend((FIRST_YEAR..=today.year() + 1).rev().map(|y| Pick {
            value: Some(y.to_string()),
            label: y.to_string(),
        }));
        let year_now = years
            .iter()
            .find(|p| p.value == f.year.map(|y| y.to_string()))
            .cloned();
        let mut controls = Row::new()
            .spacing(10)
            .push(dropdown(sorts, sort_now, |p: Pick| {
                edit(move |g| {
                    if let Some(sort) = Sort::ALL
                        .into_iter()
                        .find(|s| p.value.as_deref() == Some(&format!("{s:?}")))
                    {
                        g.app.discover.set_sort(sort);
                    }
                })
            }));
        // Anime air by season; manga are from somewhere (manhwa, manhua).
        if f.kind.airs() {
            controls = controls.push(dropdown(seasons, season_now, |p: Pick| {
                edit(move |g| {
                    g.app.discover.filter.season = p.value.as_deref().map(Season::from_anilist)
                })
            }));
        } else {
            let mut countries = vec![Pick {
                value: None,
                label: "Anywhere".into(),
            }];
            countries.extend(COUNTRIES.iter().map(|(name, code)| Pick {
                value: Some((*code).to_owned()),
                label: (*name).to_owned(),
            }));
            let country_now = countries.iter().find(|p| p.value == f.country).cloned();
            controls = controls.push(dropdown(countries, country_now, |p: Pick| {
                edit(move |g| g.app.discover.filter.country = p.value.clone())
            }));
        }
        controls = controls.push(dropdown(years, year_now, |p: Pick| {
            edit(move |g| {
                g.app.discover.filter.year = p.value.as_deref().and_then(|y| y.parse().ok())
            })
        }));
        for menu in score_menus(f.scores, "score", |s| {
            edit(move |g| g.app.discover.filter.scores = s)
        }) {
            controls = controls.push(menu);
        }
        if f.sort == Sort::Random {
            controls = controls.push(secondary(
                "Shuffle again",
                Some(edit(|g| g.app.discover.reshuffle())),
            ));
        }

        // Genres (all of them), tags (chosen, then found by typing), your
        // lists' statuses: each tapped to want it, again to not, again off.
        let adult = self.app.adult_on();
        let mut types = Row::new().spacing(8);
        for &(name, format) in browse::formats(f.kind) {
            types = types.push(tri_chip(
                name,
                f.formats.get(format).copied(),
                edit(move |g| g.app.discover.cycle_format(format)),
            ));
        }
        let mut genres = Row::new().spacing(8);
        for g in GENRES
            .iter()
            .copied()
            .chain(adult.then_some(browse::ADULT_GENRE))
        {
            genres = genres.push(tri_chip(
                g,
                f.tags.get(g).copied(),
                edit(move |gui| gui.app.discover.cycle_tag(g)),
            ));
        }
        let mut tags = Row::new().spacing(8).align_y(iced::Alignment::Center);
        for (name, choice) in f.tags.iter().filter(|(n, _)| !Filter::is_genre(n)) {
            let n = name.clone();
            tags = tags.push(tri_chip(
                name,
                Some(*choice),
                edit(move |g| g.app.discover.cycle_tag(&n)),
            ));
        }
        tags = tags.push(
            field("Find a tag (e.g. Time Skip)…", &d.tag_query)
                .id("discover-tags")
                .on_input(|q| edit(move |g| g.app.discover.tag_query = q.clone()))
                .width(if small { 200 } else { 260 }),
        );
        let mut found = Row::new().spacing(8);
        let matches = d.tag_matches(adult);
        for t in &matches {
            let n = t.name.clone();
            found = found.push(tri_chip(
                &t.name,
                None,
                edit(move |g| {
                    g.app.discover.cycle_tag(&n);
                    g.app.discover.tag_query.clear();
                }),
            ));
        }
        let tag_note: Option<Element<'_, Message>> = match &d.tags {
            Some((Loaded::Failed(e), _)) => {
                Some(error_text(format!("Couldn't load AniList's tags: {e}")).into())
            }
            _ if !d.tag_query.trim().is_empty() && matches.is_empty() => {
                Some(weak("No tags with that name.").into())
            }
            _ => None,
        };
        let mut lists = Row::new().spacing(8);
        for status in LIST_CHOICES {
            lists = lists.push(tri_chip(
                list_choice_name(status, f.kind),
                d.list_choice(status),
                edit(move |g| g.app.discover.cycle_list(status)),
            ));
        }
        let lists_note = (!self.app.tracking.any()).then(|| {
            weak("Sign in to AniList or MyAnimeList in Settings to filter by your lists.")
        });

        let mut choices = column![
            label("Types"),
            types.wrap().vertical_spacing(8),
            gap(6.0),
            label("Genres"),
            genres.wrap().vertical_spacing(8),
            gap(6.0),
            label("Tags"),
            tags.wrap().vertical_spacing(8),
        ]
        .spacing(8);
        if !matches.is_empty() {
            choices = choices.push(found.wrap().vertical_spacing(8));
        }
        if let Some(note) = tag_note {
            choices = choices.push(note);
        }
        choices = choices
            .push(gap(6.0))
            .push(label("Your lists"))
            .push(lists.wrap().vertical_spacing(8));
        if let Some(note) = lists_note {
            choices = choices.push(note);
        }
        choices = choices.push(weak(
            "Click to include, click again to exclude, and once more to clear.",
        ));
        if d.narrowed() {
            choices = choices.push(secondary(
                "Clear choices",
                Some(edit(|g| g.app.discover.clear_choices())),
            ));
        }

        let body: Element<'_, Message> = match d.cache.get(f).map(|(l, _)| l) {
            None | Some(Loaded::Loading) => weak("Loading from AniList…").into(),
            Some(Loaded::Failed(e)) => column![
                error_text(format!("Couldn't load results from AniList: {e}")),
                secondary(
                    "Try again",
                    Some(edit(|g| {
                        let filter = g.app.discover.filter.clone();
                        g.app.discover.cache.remove(&filter);
                    }))
                ),
            ]
            .spacing(10)
            .into(),
            Some(Loaded::Ready(shelf)) if shelf.items.is_empty() => {
                weak("No results on AniList.").into()
            }
            Some(Loaded::Ready(shelf)) => {
                let grid = Row::with_children(
                    shelf
                        .items
                        .iter()
                        .map(|m| self.media_card(m, Origin::Discover)),
                )
                .spacing(if small { POSTER_GAP } else { 24.0 })
                .wrap()
                .vertical_spacing(if small { 18 } else { 28 });
                let end = list_end(&shelf.more, shelf.next, act(Action::MoreDiscover));
                column![grid].push(end).into()
            }
        };
        // A phone's: its choices one under another.
        if small {
            let switch = self.source_switch().unwrap_or_else(|| space().into());
            return page(column![
                switch,
                controls.wrap().vertical_spacing(8),
                gap(12.0),
                choices,
                gap(16.0),
                body,
            ]);
        }
        page(column![
            page_title(
                "Discover",
                match f.kind {
                    crate::media::MediaKind::Anime => {
                        "Anime on AniList. Open one to see its releases, add it or download it."
                    }
                    crate::media::MediaKind::Manga => {
                        "Manga, manhwa and manhua on AniList. Open one to see its page."
                    }
                    crate::media::MediaKind::Novel => {
                        "Light novels and web novels on AniList. Open one to see its page."
                    }
                    // (Visual novels' Discover is VNDB's.)
                    crate::media::MediaKind::VisualNovel => "",
                }
                .into()
            ),
            gap(18.0),
            self.source_switch().unwrap_or_else(|| space().into()),
            gap(if self.source_switch().is_some() {
                14.0
            } else {
                0.0
            }),
            controls.wrap().vertical_spacing(8),
            gap(16.0),
            choices,
            gap(24.0),
            body,
        ])
    }

    /// A poster: AniList's score, format, genres, what's airing; whether
    /// it's on your lists or in the library.
    pub(super) fn media_card<'a>(&'a self, m: &'a Media, origin: Origin) -> Element<'a, Message> {
        self.poster_card(m, act(Action::OpenMedia(Box::new(m.clone()), origin)))
    }

    /// The same as [`Gui::poster_card`], for a theme to draw.
    fn media_poster<'a>(&'a self, m: &'a Media, on_press: Message) -> Poster<'a> {
        let small = compact();
        let mut tags = Vec::new();
        if let Some(status) = self.list_status(m) {
            tags.push((status.name().to_owned(), status_color(status)));
        }
        if self.app.library.find(m.id).is_some() {
            tags.push(("In library".to_owned(), green()));
        }
        let mut facts = Vec::new();
        if let Some(format) = &m.format {
            facts.push(match m.kind {
                crate::media::MediaKind::Anime => format.replace('_', " "),
                _ => {
                    crate::manga::library::kind_name(Some(format), m.country.as_deref()).to_owned()
                }
            });
        }
        if let Some(n) = m.episodes.or(m.chapters) {
            facts.push(format!("{n} {}", m.kind.unit_short()));
        }
        if let (Some(season), Some(year)) = (&m.season, m.year) {
            facts.push(browse::season_name((season.as_str(), year)));
        }
        let more = match m.next_airing {
            Some((ep, at)) if small => (format!("Ep {ep} · {}", when(at, "%a %-d %b")), accent()),
            Some((ep, at)) => (
                format!("Ep {ep} airs {}", when(at, "%a %-d %b, %H:%M")),
                accent(),
            ),
            None => (
                m.genres
                    .iter()
                    .take(2)
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(", "),
                faint(),
            ),
        };
        Poster {
            art: self.images.get(m.cover.as_deref()),
            title: m.title(),
            native: None,
            tags,
            marks: m
                .score
                .map(|s| (format!("★ {s}%"), gold()))
                .into_iter()
                .collect(),
            progress: 0.0,
            lines: vec![(facts.join(" · "), muted()), more],
            under: None,
            open: on_press,
        }
    }

    /// [`Gui::media_card`], doing `on_press` when clicked.
    pub(super) fn poster_card<'a>(
        &'a self,
        m: &'a Media,
        on_press: Message,
    ) -> Element<'a, Message> {
        if !studio() {
            return tiles::poster(self.media_poster(m, on_press), 0, false);
        }
        let (w, h) = poster_size((176.0, 250.0));
        let small = compact();
        let note = if small { 11 } else { 12 };
        let mut badges = Column::new()
            .spacing(6)
            .padding(if small { 6 } else { 10 })
            .width(w)
            .height(h);
        if let Some(status) = self.list_status(m) {
            let color = status_color(status);
            badges = badges.push(
                container(
                    text(status.name())
                        .size(11)
                        .font(semi())
                        .color(Color::WHITE),
                )
                .padding([3, 9])
                .style(move |_| pill(color.scale_alpha(0.92))),
            );
        }
        if self.app.library.find(m.id).is_some() {
            badges = badges.push(
                container(text("In library").size(11).font(semi()).color(Color::WHITE))
                    .padding([3, 9])
                    .style(|_| pill(green().scale_alpha(0.92))),
            );
        }
        if let Some(score) = m.score {
            badges = badges.push(space::vertical()).push(
                container(
                    text(format!("★ {score}%"))
                        .size(11)
                        .font(semi())
                        .color(gold()),
                )
                .padding([3, 8])
                .style(|_| pill(Color { a: 0.85, ..bg() })),
            );
        }
        let poster = stack![
            picture(self.images.get(m.cover.as_deref()), w, h, 12.0),
            badges
        ];
        let mut facts = Vec::new();
        if let Some(format) = &m.format {
            // (Manga's "ONE_SHOT" reads "One-shot"; anime's stay as AniList has them.)
            facts.push(match m.kind {
                crate::media::MediaKind::Anime => format.replace('_', " "),
                _ => {
                    crate::manga::library::kind_name(Some(format), m.country.as_deref()).to_owned()
                }
            });
        }
        if let Some(n) = m.episodes.or(m.chapters) {
            facts.push(format!("{n} {}", m.kind.unit_short()));
        }
        if let (Some(season), Some(year)) = (&m.season, m.year) {
            facts.push(browse::season_name((season.as_str(), year)));
        }
        let mut c = column![
            poster,
            space().height(if small { 6 } else { 10 }),
            text(clip(m.title(), if small { 28 } else { 34 }))
                .size(if small { 13 } else { 14 })
                .font(semi())
                .color(ink())
                .height(if small { 34 } else { 38 }),
            text(facts.join(" · ")).size(note).color(muted()),
        ]
        .width(w)
        .spacing(2);
        if let Some((ep, at)) = m.next_airing {
            c = c.push(
                text(if small {
                    format!("Ep {ep} · {}", when(at, "%a %-d %b"))
                } else {
                    format!("Episode {ep} airs {}", when(at, "%a %-d %b, %H:%M"))
                })
                .size(note)
                .color(accent()),
            );
        } else if !m.genres.is_empty() {
            c = c.push(
                text(
                    m.genres
                        .iter()
                        .take(3)
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(" · "),
                )
                .size(note)
                .color(faint()),
            );
        }
        nav::tap(c, on_press).radius(12.0).into()
    }
}
