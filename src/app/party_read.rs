//! Reading together in a watch party: a manga's or a novel's chapter.
//! The host's place (the chapter; its page, or its section and how far
//! down) goes to everyone; a member's reader opens the same chapter and
//! goes where the host is whenever the host moves (looking around between
//! is theirs), until they close it. A chapter read online (MangaDex, the
//! other sites, Novel Phoenix) needs nothing saved; one only on disk (a
//! volume, a saved chapter) needs each member's own copy.

use std::time::{Duration, Instant};

use super::App;
use super::party_ui::Role;
use crate::mangadex::{Chapter, LOCAL, TORRENT};
use crate::party::{self, Have, ToHost, ToMember};

/// How far down a novel's section the host may move unsaid (0 to 1).
const SPOT_SAID: f32 = 0.005;
/// How far a member's novel may be from the host's before it's moved.
const SPOT_MOVED: f32 = 0.02;
/// A chapter being opened (its text or pages coming) isn't opened again
/// for this long.
const OPENING: Duration = Duration::from_secs(10);

impl App {
    /// The host's place in what's open in the reader (none: nothing).
    fn reading_now(&mut self) -> Option<party::Reading> {
        if let Some(r) = &self.reader.reading {
            return Some(party::Reading {
                series: r.id,
                title: r.title.clone(),
                novel: false,
                chapter: r.chapter.clone(),
                at: r.at,
                spot: 0.0,
            });
        }
        let (id, key, title, at, spot) = {
            let n = self.reader.novel.as_ref()?;
            (n.id, n.key.clone(), n.title.clone(), n.part, n.spot)
        };
        // Its chapter (or volume) as listed: looked up once.
        let cached = match &self.party.role {
            Some(Role::Host(h)) => h
                .reading_chapter
                .as_ref()
                .filter(|(i, k, _)| *i == id && *k == key)
                .map(|(_, _, c)| c.clone()),
            _ => None,
        };
        let chapter = match cached {
            Some(c) => c,
            None => {
                let c = (self.chapters_of(id).into_iter())
                    .find(|c| c.key() == key)
                    .unwrap_or_else(|| Chapter {
                        id: format!("{LOCAL}{key}"),
                        volume: key.strip_prefix('v').map(str::to_owned),
                        number: key.parse::<f64>().is_ok().then(|| key.clone()),
                        ..Default::default()
                    });
                if let Some(Role::Host(h)) = &mut self.party.role {
                    h.reading_chapter = Some((id, key, c.clone()));
                }
                c
            }
        };
        Some(party::Reading {
            series: id,
            title,
            novel: true,
            chapter,
            at,
            spot,
        })
    }

    /// Whether you have what the party's reading: one read online, yes;
    /// one only on disk (a volume, a saved chapter), if it's here.
    fn reading_have(&mut self, r: &party::Reading) -> Have {
        let id = &r.chapter.id;
        let on_disk_only = id.starts_with(LOCAL)
            || id.starts_with(TORRENT)
            || (r.novel && !crate::manga::webnovel::is_chapter(id));
        if !on_disk_only {
            return Have::Ready;
        }
        self.manga.rescan(r.series, false);
        if self.manga.local_book(r.series, &r.chapter.key()).is_some() {
            Have::Ready
        } else {
            Have::Missing
        }
    }

    /// Every tick: the host's place told to the party when it moves; a
    /// member's reader kept with it, and whether they have it told.
    pub(super) fn party_reading(&mut self) {
        match &self.party.role {
            Some(Role::Host(_)) => {
                let now = self.reading_now();
                let Some(Role::Host(h)) = &mut self.party.role else {
                    return;
                };
                let moved = match (&h.reading_sent, &now) {
                    (None, None) => false,
                    (Some(a), Some(b)) => {
                        a.series != b.series
                            || a.chapter.key() != b.chapter.key()
                            || a.at != b.at
                            || (a.spot - b.spot).abs() > SPOT_SAID
                    }
                    _ => true,
                };
                if !moved {
                    return;
                }
                let other_chapter = h.reading_sent.as_ref().map(|r| (r.series, r.chapter.key()))
                    != now.as_ref().map(|r| (r.series, r.chapter.key()));
                if other_chapter {
                    for m in h.members.values_mut() {
                        m.reads = Have::Missing;
                    }
                }
                if let Some(hosting) = h.hosting() {
                    hosting.send_all(ToMember::Reading(now.clone().map(Box::new)));
                }
                h.reading_sent = now;
                if other_chapter {
                    self.send_members();
                }
            }
            Some(Role::Member(m)) => {
                let Some(r) = m.reading.clone() else {
                    return;
                };
                let have = self.reading_have(&r);
                let Some(Role::Member(m)) = &mut self.party.role else {
                    return;
                };
                m.reads = have;
                let said = (r.series, r.chapter.key(), have);
                if m.reads_sent.as_ref() != Some(&said)
                    && let Some(j) = m.joined()
                {
                    j.send(ToHost::Reads {
                        series: said.0,
                        key: said.1.clone(),
                        have,
                    });
                    m.reads_sent = Some(said);
                }
                self.follow_reading();
            }
            None => {}
        }
    }

    /// A member: your reader taken to the host's place (the chapter opened,
    /// then its page, or its section and how far down), unless you've
    /// closed it or don't have it.
    pub(super) fn follow_reading(&mut self) {
        let Some(Role::Member(m)) = &self.party.role else {
            return;
        };
        let Some(r) = m.reading.clone() else {
            return;
        };
        let (following, shown, applied, have) = (
            m.read_following,
            m.read_shown,
            m.read_applied.clone(),
            m.reads,
        );
        let key = r.chapter.key();
        let manga_open = (self.reader.reading.as_ref())
            .is_some_and(|x| x.id == r.series && x.chapter.key() == key);
        let novel_open =
            (self.reader.novel.as_ref()).is_some_and(|x| x.id == r.series && x.key == key);
        let open = if r.novel { novel_open } else { manga_open };
        // You closed what the party opened: it stays closed until you
        // follow again.
        if shown && self.reader.reading.is_none() && self.reader.novel.is_none() {
            if let Some(Role::Member(m)) = &mut self.party.role {
                m.read_following = false;
                m.read_shown = false;
            }
            return;
        }
        if !following || have != Have::Ready {
            return;
        }
        if !open {
            // (A chapter on its way isn't asked for again.)
            if let Some(Role::Member(m)) = &mut self.party.role {
                if m.read_opening
                    .as_ref()
                    .is_some_and(|(k, at)| *k == key && at.elapsed() < OPENING)
                {
                    return;
                }
                m.read_opening = Some((key.clone(), Instant::now()));
            }
            self.open_chapter_itself(r.series, r.chapter.clone());
            return;
        }
        if let Some(Role::Member(m)) = &mut self.party.role {
            m.read_shown = true;
        }
        if applied.as_ref() == Some(&r) {
            return;
        }
        if r.novel {
            let Some(n) = &mut self.reader.novel else {
                return;
            };
            let last = n.book.parts.len().saturating_sub(1);
            if n.section.start != r.at.min(last) {
                self.show_part(r.at.min(last), r.spot);
            } else if (n.spot - r.spot).abs() > SPOT_MOVED {
                n.spot = r.spot;
                n.snap = Some(r.spot);
            }
            if let Some(n) = &mut self.reader.novel {
                n.moves += 1;
            }
        } else if let Some(x) = &mut self.reader.reading {
            let n = x.pages().unwrap_or(usize::MAX);
            x.at = r.at.min(n.saturating_sub(1));
            x.moves += 1;
        }
        if let Some(Role::Member(m)) = &mut self.party.role {
            m.read_applied = Some(r);
        }
    }

    /// What's read and where, as the party page says it.
    pub(crate) fn party_reading_label(&self) -> Option<String> {
        let r = match &self.party.role {
            Some(Role::Host(h)) => h.reading_sent.as_ref(),
            Some(Role::Member(m)) => m.reading.as_ref(),
            None => None,
        }?;
        let what = match (&r.chapter.number, r.chapter.volume_number()) {
            (Some(n), _) => format!("Chapter {n}"),
            (None, Some(v)) => format!("Volume {v}"),
            (None, None) => r.chapter.label(),
        };
        let place = if r.novel {
            String::new()
        } else {
            format!(" · page {}", r.at + 1)
        };
        Some(format!("{} · {what}{place}", r.title))
    }

    /// Those reading along who haven't got what's read (a volume, a saved
    /// chapter).
    pub(crate) fn party_reading_without(&self) -> Vec<String> {
        match &self.party.role {
            Some(Role::Host(h)) if h.reading_sent.is_some() => h
                .members
                .values()
                .filter(|m| m.reads != Have::Ready)
                .map(|m| m.name.clone())
                .collect(),
            Some(Role::Member(m)) if m.reading.is_some() => m
                .members
                .iter()
                .filter(|p| p.id != m.you && p.reads != Have::Ready)
                .map(|p| p.name.clone())
                .chain((m.reads != Have::Ready).then(|| "you".to_owned()))
                .collect(),
            _ => Vec::new(),
        }
    }
}
