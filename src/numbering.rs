//! Which of an anime's episodes a release's (or a file's) number is, when
//! AniList has its season in parts.
//!
//! AniList often has a season shown in two halves as two anime ("Night Tide
//! Season 2", twelve episodes, then "Night Tide Season 2 Part 2", twelve
//! more), each counted from 1. Most releases number the season straight
//! through, so the second part's first episode is S02E13, and S02E01 is the
//! first part's. Some start again and say which part it is ("2nd Season
//! Part 2 - 01"). Both are read here, as the anime counts them; the other
//! part's episodes are none of its.

use std::sync::LazyLock;

use anyhow::{Result, bail};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::title;

/// Where an anime is in its season (all of it, unless AniList has the
/// season in parts).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Split {
    /// The season's episodes before its first (its earlier parts').
    pub before: u32,
    /// The season goes on in another part.
    pub more: bool,
}

/// How an anime's episodes are numbered.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Numbering {
    /// It's one episode (a film).
    pub one: bool,
    /// Its season, if its title says.
    pub season: Option<u32>,
    /// Which part of the season it is, as its title says (1: it doesn't).
    pub part: u32,
    /// How many episodes it has, if that's known.
    pub count: Option<u32>,
    /// None: AniList hasn't been asked yet.
    pub split: Option<Split>,
}

/// Where files being numbered are from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum From {
    /// A release found by the show's name: it may be of the other part.
    Search,
    /// The anime's: in its folder, downloaded for it, or SeaDex's pick.
    Its,
}

/// What a season's `n`th episode is, to an anime.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Is {
    /// Its own `n`th.
    Its(u32),
    /// An earlier part's.
    Earlier,
    /// A later part's (or a later season's, a show counted through).
    Later,
}

/// What a name says about its season, apart from the episode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Says {
    part: Option<u32>,
    season: Option<(u32, u32)>,
    /// Numbered "S02E13": the season's numbers, whatever part it says.
    through: bool,
}

/// Which season a name says it's of, to an anime.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Season {
    Unsaid,
    Its,
    /// Another: another one, or its by another count (TheTVDB's third
    /// season may be AniList's "Season 2 Part 2").
    Another,
}

/// Which part of a season a title says it is, at its end ("… Season 2 Part
/// 2", "… 2nd Cour").
pub fn part_of(title: &str) -> Option<u32> {
    static END: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\b(?:(?:part|cour)\s*(\d{1,2})|(\d)(?:st|nd|rd|th)\s+(?:part|cour))\s*$")
            .unwrap()
    });
    let c = END.captures(title.trim())?;
    c.get(1).or(c.get(2))?.as_str().parse().ok()
}

/// Which part of a season a release (or a file, or a folder) says it's of:
/// before its episode's number, as what's after may be the episode's title
/// ("S02E05 The Long Night Part 2").
pub fn part_in(name: &str) -> Option<u32> {
    static PART: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?i)\b(?:(?:part|cour)[ ._]*(\d{1,2})|(\d)(?:st|nd|rd|th)[ ._]+(?:part|cour))\b",
        )
        .unwrap()
    });
    // ("Part 1+2", "Part 1-2": both.)
    static BOTH: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)^(?:\s*[+&]\s*(?:part\s*)?\d|[-~]\d)").unwrap());
    let until = title::episode_marker(name).unwrap_or(name.len());
    let c = PART.captures(&name[..until])?;
    if BOTH.is_match(&name[c.get(0)?.end()..]) {
        return None;
    }
    c.get(1).or(c.get(2))?.as_str().parse().ok()
}

impl Numbering {
    /// An anime's, by its titles.
    pub fn new<'a>(
        titles: impl IntoIterator<Item = &'a str>,
        one: bool,
        count: Option<u32>,
        split: Option<Split>,
    ) -> Self {
        let (mut season, mut part) = (None, None);
        for t in titles {
            season = season.or(title::split_season(t).1);
            part = part.or(part_of(t));
        }
        Self {
            one,
            season,
            part: if one { 1 } else { part.unwrap_or(1) },
            count: count.filter(|n| *n > 0),
            split,
        }
    }

    /// It's a later part of its season, and how many episodes came before
    /// it isn't known yet: which of a release's are its can't be told.
    pub fn unknown(&self) -> bool {
        self.part > 1 && self.split.is_none()
    }

    /// Its season's in parts, as far as is known.
    pub fn in_parts(&self) -> bool {
        !self.one && self.split.is_some_and(|s| s != Split::default())
    }

    fn before(&self) -> u32 {
        self.split.unwrap_or_default().before
    }

    /// The season's `n`th episode, counted through its parts.
    fn through(&self, n: u32) -> Is {
        match n.checked_sub(self.before()) {
            // (Before the first: an episode 0.)
            Some(0) if self.before() == 0 => Is::Its(0),
            None | Some(0) => Is::Earlier,
            Some(own) if self.count.is_some_and(|count| own > count) => Is::Later,
            Some(own) => Is::Its(own),
        }
    }

    /// The `n`th episode of a release (or a file's) that says it's this
    /// part's: counted from 1 again, or through the season.
    fn of_its_part(&self, says: Says, n: u32) -> Option<u32> {
        let again =
            n <= self.before() || (!says.through && self.count.is_some_and(|count| n <= count));
        match self.through(n) {
            _ if again => Some(n),
            Is::Its(own) => Some(own),
            _ => None,
        }
    }

    /// Whether `n` is past the season's last: counted from the show's
    /// start ("- 40" in its second season).
    fn past(&self, n: u32) -> bool {
        self.season.is_some_and(|s| s > 1)
            && self.count.is_some_and(|count| n > self.before() + count)
    }

    fn season_said(&self, says: Says) -> Season {
        match says.season {
            None => Season::Unsaid,
            Some((a, b)) if (a..=b).contains(&self.season.unwrap_or(1)) => Season::Its,
            Some(_) => Season::Another,
        }
    }

    /// Which of its episodes the `n`th is, in a release found by the
    /// show's name; none: it's another part's.
    fn read(&self, says: Says, n: u32) -> Option<u32> {
        if let Some(part) = says.part {
            return (part == self.part).then(|| self.of_its_part(says, n))?;
        }
        match self.season_said(says) {
            Season::Unsaid if self.past(n) => Some(n),
            // (Counted from its start: its own.)
            Season::Another
                if self.season.is_some() && self.count.is_none_or(|count| n <= count) =>
            {
                Some(n)
            }
            _ => match self.through(n) {
                Is::Its(own) => Some(own),
                _ => None,
            },
        }
    }

    /// Which of its episodes a release found by the show's name has, by
    /// the number the release gives it (`n`); none if it's another part's.
    pub fn found(&self, release: &str, n: u32) -> Option<u32> {
        if !self.in_parts() {
            return Some(n);
        }
        self.read(says(release), n)
    }

    /// The same for a release of several (`first` to `last`): which it has
    /// of the anime's.
    pub fn found_range(&self, release: &str, (first, last): (u32, u32)) -> Option<(u32, u32)> {
        if !self.in_parts() {
            return Some((first, last));
        }
        let says = says(release);
        // (Counted from 1 again to its last: so are the others.)
        if says.part.is_some() && self.read(says, last) == Some(last) {
            return Some((first, last));
        }
        let its: Vec<u32> = (first..=last.min(first.saturating_add(2000)))
            .filter_map(|n| self.read(says, n))
            .collect();
        Some((*its.iter().min()?, *its.iter().max()?))
    }

    /// Whether a release that doesn't say its episodes ("Night Tide S02
    /// [BD]") has the anime's: only its files say, for a later part
    /// (`None`).
    pub fn has(&self, release: &str) -> Option<bool> {
        if !self.in_parts() {
            return Some(true);
        }
        match says(release).part {
            Some(part) => Some(part == self.part),
            // (The first part's in it either way.)
            None => (self.before() == 0).then_some(true),
        }
    }

    /// Which of its episodes each file is (`files`: paths, in their
    /// torrent's folder, and sizes), in their order: see
    /// [`title::episodes_of_files`].
    pub fn episodes_of_files(&self, files: &[(&str, u64)], from: From) -> Vec<Option<u32>> {
        let numbers = title::episodes_of_files(files, self.one);
        if !self.in_parts() {
            return numbers;
        }
        let read: Vec<Option<(Says, Season, u32)>> = files
            .iter()
            .zip(numbers)
            .map(|((path, _), n)| {
                let says = says_path(path);
                Some((says, self.season_said(says), n?))
            })
            .collect();
        // Those that don't say their part, of these seasons.
        let of = |seasons: &[Season]| -> Vec<u32> {
            (read.iter().flatten())
                .filter(|(says, season, _)| says.part.is_none() && seasons.contains(season))
                .map(|r| r.2)
                .collect()
        };
        let its_season = !of(&[Season::Its]).is_empty();
        // Another season's numbers go past this part's: they're counted
        // through ("S04E13", for the second part of a show with a name of
        // its own that TheTVDB has as a fourth season).
        let another_through =
            (of(&[Season::Another]).iter()).any(|n| *n > self.count.unwrap_or(self.before()));
        // Those that don't say their season: are they counted through? (In
        // a show's first, that's how all are.)
        let alike: &[Season] = match self.season {
            None | Some(1) => &[Season::Unsaid, Season::Its],
            _ => &[Season::Unsaid],
        };
        let unsaid_through = (of(alike).iter())
            .any(|n| !self.past(*n) && matches!(self.through(*n), Is::Its(n) if n > 0));
        let through = |n: u32| match self.through(n) {
            Is::Its(own) => Some(own),
            _ => None,
        };
        read.into_iter()
            .map(|r| {
                let (says, season, n) = r?;
                if says.part.is_some() {
                    return self.read(says, n);
                }
                match season {
                    Season::Its => through(n),
                    Season::Unsaid if self.past(n) => Some(n),
                    Season::Unsaid if from == From::Its && !unsaid_through => Some(n),
                    Season::Unsaid => through(n),
                    // (A torrent of several seasons: not of this one.)
                    Season::Another if its_season => None,
                    Season::Another if another_through => through(n),
                    Season::Another if from == From::Its || self.season.is_some() => Some(n),
                    Season::Another => None,
                }
            })
            .collect()
    }
}

fn says(name: &str) -> Says {
    let parsed = title::parse(name);
    Says {
        part: part_in(name),
        season: parsed.seasons,
        through: title::says_season_and_episode(name),
    }
}

/// What a file's path says: its own name first, then its folders', the
/// nearest first.
fn says_path(path: &str) -> Says {
    let mut parts = path.rsplit(['/', '\\']);
    let file = parts.next().unwrap_or(path);
    let mut all = says(file.rsplit_once('.').map_or(file, |(stem, _)| stem));
    for folder in parts {
        if all.part.is_some() && all.season.is_some() {
            break;
        }
        let f = says(folder);
        all.part = all.part.or(f.part);
        all.season = all.season.or(f.season);
    }
    all
}

/// The formats a season's parts are in (not films, specials or OVAs).
fn is_series(format: Option<&str>) -> bool {
    matches!(format, Some("TV" | "TV_SHORT" | "ONA") | None)
}

/// A season's name and number, by each of an anime's titles ("Night Tide
/// Season 2 Part 2": "night tide", 2).
fn seasons(m: &Value) -> Vec<(String, Option<u32>)> {
    ["romaji", "english"]
        .iter()
        .filter_map(|k| m["title"][k].as_str())
        .map(|t| {
            let (base, season) = title::split_season(t);
            (title::normalize(&base), season)
        })
        .collect()
}

fn part(m: &Value) -> u32 {
    ["romaji", "english"]
        .iter()
        .filter_map(|k| m["title"][k].as_str())
        .find_map(part_of)
        .unwrap_or(1)
}

fn same_season(a: &Value, b: &Value) -> bool {
    let b = seasons(b);
    seasons(a).iter().any(|s| b.contains(s))
}

/// The same season's number, or none said, by one of their titles.
fn same_number(a: &Value, b: &Value) -> bool {
    let b = seasons(b);
    (seasons(a).iter()).any(|(_, n)| b.iter().any(|(_, m)| n == m))
}

/// The anime an anime's related to in one way ("PREQUEL"), as series.
fn related<'a>(m: &'a Value, how: &'a str) -> impl Iterator<Item = &'a Value> {
    m["relations"]["edges"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(move |e| e["relationType"] == how)
        .map(|e| &e["node"])
        .filter(|n| n["type"] == "ANIME" && is_series(n["format"].as_str()))
}

/// What's asked of AniList about an anime (its `Media`) for [`split_of`].
pub const FIELDS: &str = "title { romaji english } format \
     relations { edges { relationType node { id type format episodes title { romaji english } } } }";

/// Where an anime is in its season, from AniList's answer about it (asked
/// with [`FIELDS`]; the parts before the one before it are asked for).
pub async fn split_of(client: &reqwest::Client, m: &Value) -> Result<Split> {
    if !is_series(m["format"].as_str()) {
        return Ok(Split::default());
    }
    let this = part(m);
    let more = related(m, "SEQUEL").any(|n| part(n) == this + 1 && same_season(m, n));
    let mut before = 0;
    let mut at = m.clone();
    // (As many as its own number says, at most.)
    for _ in 1..this {
        let earlier: Vec<&Value> = related(&at, "PREQUEL").collect();
        let same = earlier.iter().find(|n| same_season(&at, n));
        // (The one before may be named otherwise: the only one, then, if
        // it isn't said to be of another season.)
        let one = same.or(match earlier.as_slice() {
            [one] if same_number(&at, one) => Some(one),
            _ => None,
        });
        // AniList doesn't say what's before it (or how long that is): it's
        // taken to be a season to itself.
        let Some((one, episodes)) = one.and_then(|o| Some((o, o["episodes"].as_u64()?))) else {
            before = 0;
            break;
        };
        before += episodes as u32;
        if part(one) <= 1 {
            break;
        }
        let id = one["id"].as_u64().unwrap_or(0);
        at = ask(client, id).await?;
    }
    Ok(Split { before, more })
}

/// Where an anime (by its AniList ID) is in its season.
pub async fn split(client: &reqwest::Client, id: u64) -> Result<Split> {
    let m = ask(client, id).await?;
    split_of(client, &m).await
}

async fn ask(client: &reqwest::Client, id: u64) -> Result<Value> {
    let q = format!("query ($id: Int) {{ Media(id: $id) {{ {FIELDS} }} }}");
    let mut data = crate::browse::query(client, &q, json!({ "id": id })).await?;
    let m = data["Media"].take();
    if !m.is_object() {
        bail!("AniList has no entry with ID {id}");
    }
    Ok(m)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIRST: &str = "Night Tide Season 2";
    const SECOND: &str = "Night Tide Season 2 Part 2";

    /// A part of twelve, of a season of two.
    fn part_of_two(title: &str, before: u32) -> Numbering {
        let more = before == 0;
        Numbering::new([title], false, Some(12), Some(Split { before, more }))
    }

    fn files(n: &Numbering, from: From, names: &[&str]) -> Vec<Option<u32>> {
        let files: Vec<(&str, u64)> = names.iter().map(|n| (*n, 1)).collect();
        n.episodes_of_files(&files, from)
    }

    #[test]
    fn reads_which_part_a_name_says() {
        assert_eq!(part_of(SECOND), Some(2));
        assert_eq!(part_of("Night Tide 2nd Season 2nd Cour"), Some(2));
        assert_eq!(part_of("Night Tide: Cour 3"), Some(3));
        assert_eq!(part_of(FIRST), None);
        assert_eq!(part_of("Night Tide Part 2: The Shore"), None);
        for (name, part) in [
            (
                "[Lamps] Night Tide 2nd Season Part 2 - 11 [1080p][AAC]",
                Some(2),
            ),
            (
                "[Lamps] Night Tide 2nd Season Part 2 - 01 ~ 12 [1080p]",
                Some(2),
            ),
            ("Night.Tide.S02.Part.2.1080p.BluRay-LAMPS", Some(2)),
            ("[Lamps] Night Tide S2 Cour 2 (01-12) [BD]", Some(2)),
            // The episode's title, and both parts.
            ("Night Tide S02E05 The Long Night Part 2 1080p", None),
            ("[Lamps] Night Tide S2 - 05 - The Shore Part 1", None),
            ("[Lamps] Night Tide S2 Part 1+2 (01-24) [BD]", None),
            ("[Lamps] Night Tide S2 Part 1-2 [BD]", None),
            ("[Lamps] Night Tide S2 - 14 (1080p)", None),
        ] {
            assert_eq!(part_in(name), part, "{name}");
        }
    }

    /// The second part's episodes are the season's 13 to 24, or its own 1
    /// to 12 where the release says which part it is.
    #[test]
    fn a_later_parts_episodes_come_after_the_firsts() {
        let n = part_of_two(SECOND, 12);
        for (name, number, episode) in [
            ("[Lamps] Night Tide S02E24 1080p WEB-DL", 24, Some(12)),
            ("[Lamps] Night Tide S2 - 13 (1080p)", 13, Some(1)),
            ("Night Tide S02E12 1080p WEB-DL-LAMPS", 12, None),
            ("[Lamps] Night Tide S2 - 01 (1080p)", 1, None),
            (
                "[Lamps] Night Tide 2nd Season Part 2 - 11 [1080p]",
                11,
                Some(11),
            ),
            ("[Lamps] Night Tide Season 2 Part 1 - 11 [1080p]", 11, None),
            // Said, and numbered through all the same.
            (
                "[Lamps] Night Tide 2nd Season Part 2 - 23 [1080p]",
                23,
                Some(11),
            ),
            (
                "Night Tide S02E14 1080p | Night Tide 2nd Season Part 2",
                14,
                Some(2),
            ),
        ] {
            assert_eq!(n.found(name, number), episode, "{name}");
        }
        for (name, range, its) in [
            ("[Lamps] Night Tide S02E01-E12 [BATCH]", (1, 12), None),
            ("[Lamps] Night Tide S2 (01-24) [BD]", (1, 24), Some((1, 12))),
            (
                "[Lamps] Night Tide S02E13-E24 1080p",
                (13, 24),
                Some((1, 12)),
            ),
            (
                "[Lamps] Night Tide S2 Part 2 (01-12) [BD]",
                (1, 12),
                Some((1, 12)),
            ),
            ("[Lamps] Night Tide S2 Part 1 (01-12) [BD]", (1, 12), None),
            (
                "[Lamps] Night Tide S2 Part 1+2 (01-24) [BD]",
                (1, 24),
                Some((1, 12)),
            ),
        ] {
            assert_eq!(n.found_range(name, range), its, "{name}");
        }
        assert_eq!(n.has("Night Tide S02 1080p BluRay-LAMPS"), None);
        assert_eq!(n.has("[Lamps] Night Tide S2 Part 2 [BD]"), Some(true));
        assert_eq!(n.has("[Lamps] Night Tide S2 Part 1 [BD]"), Some(false));
    }

    /// A first season's second part, of a show whose later seasons'
    /// releases count on from its start.
    #[test]
    fn a_later_seasons_episodes_arent_a_parts() {
        let n = part_of_two("Night Tide Part 2", 12);
        for (name, number, episode) in [
            ("[Lamps] Night Tide - 12 (1080p)", 12, None),
            ("[Lamps] Night Tide - 13 (1080p)", 13, Some(1)),
            ("[Lamps] Night Tide - 24 (1080p)", 24, Some(12)),
            ("[Lamps] Night Tide - 29 (1080p)", 29, None),
        ] {
            assert_eq!(n.found(name, number), episode, "{name}");
        }
        let later = "[Lamps] Night Tide (25-37) (1080p) [Batch]";
        assert_eq!(n.found_range(later, (25, 37)), None);
        let all = "[Lamps] Night Tide (01-37) [BD]";
        assert_eq!(n.found_range(all, (1, 37)), Some((1, 12)));
        let kept = ["Night Tide - 13.mkv", "Night Tide - 29.mkv"];
        assert_eq!(files(&n, From::Its, &kept), [Some(1), None]);
    }

    /// The first part hasn't the second's, whose numbers go on from its.
    #[test]
    fn the_first_part_ends_where_the_second_starts() {
        let n = part_of_two(FIRST, 0);
        assert_eq!(n.found("[Lamps] Night Tide S02E12 1080p", 12), Some(12));
        assert_eq!(n.found("[Lamps] Night Tide S02E13 1080p", 13), None);
        let second = "[Lamps] Night Tide 2nd Season Part 2 - 01 [1080p]";
        assert_eq!(n.found(second, 1), None);
        let all = "[Lamps] Night Tide S2 (01-24) [BD]";
        assert_eq!(n.found_range(all, (1, 24)), Some((1, 12)));
        assert_eq!(n.has("Night Tide S02 1080p BluRay-LAMPS"), Some(true));
        assert_eq!(n.has("[Lamps] Night Tide S2 Part 2 [BD]"), Some(false));
        let names = ["Night Tide - S02E12.mkv", "Night Tide - S02E13.mkv"];
        assert_eq!(files(&n, From::Its, &names), [Some(12), None]);
    }

    #[test]
    fn reads_the_files_of_a_later_part() {
        let n = part_of_two(SECOND, 12);
        // Its folder: the season's numbers, the first part's (downloaded
        // for it by mistake), and its own (as sites' episodes are named).
        let kept = [
            "Night Tide S02E24 1080p.mkv",
            "Night Tide S02E05 1080p.mkv",
            "Night Tide Season 2 Part 2 - 03.mp4",
            "[Lamps] Night Tide 2nd Season Part 2 - 04 [1080p].mkv",
        ];
        assert_eq!(
            files(&n, From::Its, &kept),
            [Some(12), None, Some(3), Some(4)]
        );
        // A release that doesn't say its season: its own numbers, if none
        // is past the first part's.
        let own = ["[Lamps] Tide - 01.mkv", "[Lamps] Tide - 12.mkv"];
        assert_eq!(files(&n, From::Its, &own), [Some(1), Some(12)]);
        assert_eq!(files(&n, From::Search, &own), [None, None]);
        let through = ["[Lamps] Tide - 01.mkv", "[Lamps] Tide - 24.mkv"];
        assert_eq!(files(&n, From::Its, &through), [None, Some(12)]);
        // Its folder in the torrent says which part it is, or which season.
        let folder = [
            "Night Tide S2 Part 1/Night Tide - 01.mkv",
            "Night Tide S2 Part 2/Night Tide - 01.mkv",
        ];
        assert_eq!(files(&n, From::Search, &folder), [None, Some(1)]);
        let seasons = [
            "Season 1/Night Tide S01E13.mkv",
            "Season 1/Night Tide S01E05.mkv",
            "Season 2/Night Tide S02E05.mkv",
            "Season 2/Night Tide S02E13.mkv",
        ];
        assert_eq!(files(&n, From::Its, &seasons), [None, None, None, Some(1)]);
        // Called a third season: its own numbers.
        let third = ["Night Tide S03E01.mkv", "Night Tide S03E12.mkv"];
        assert_eq!(files(&n, From::Its, &third), [Some(1), Some(12)]);
    }

    /// A show with a name of its own that releases have as a fourth season.
    #[test]
    fn reads_a_part_released_as_a_later_season() {
        let n = part_of_two("Night Tide: Far Shore Part 2", 12);
        let through = ["Night Tide S04E05.mkv", "Night Tide S04E13.mkv"];
        assert_eq!(files(&n, From::Its, &through), [None, Some(1)]);
        assert_eq!(files(&n, From::Search, &through), [None, Some(1)]);
        let again = ["Night Tide S04E01.mkv", "Night Tide S04E12.mkv"];
        assert_eq!(files(&n, From::Its, &again), [Some(1), Some(12)]);
    }

    /// Nothing's read otherwise when the season isn't in parts, or when
    /// that isn't known.
    #[test]
    fn a_whole_season_is_as_its_files_say() {
        let names = ["Night Tide S02E05.mkv", "Night Tide S02E24.mkv"];
        for split in [None, Some(Split::default())] {
            let n = Numbering::new([FIRST], false, Some(24), split);
            assert_eq!(files(&n, From::Its, &names), [Some(5), Some(24)]);
            assert_eq!(n.found(names[0], 5), Some(5));
            assert_eq!(n.has("Night Tide S02"), Some(true));
            assert!(!n.unknown());
        }
        assert!(Numbering::new([SECOND], false, Some(12), None).unknown());
        // A film that's a "Part 2" is one episode.
        assert!(!Numbering::new(["Lamp Street Part 2"], true, Some(1), None).unknown());
    }

    fn node(id: u64, title: &str, episodes: impl Into<Value>) -> Value {
        json!({"id": id, "type": "ANIME", "format": "TV", "episodes": episodes.into(),
            "title": {"romaji": title, "english": null}})
    }

    fn with(mut m: Value, relations: &[(&str, Value)]) -> Value {
        let edges: Vec<Value> = (relations.iter())
            .map(|(how, n)| json!({"relationType": how, "node": n}))
            .collect();
        m["relations"] = json!({"edges": edges});
        m
    }

    /// AniList's relations say what came before a part, and whether more
    /// comes after; the parts before the last are asked for in turn.
    #[tokio::test]
    #[allow(
        clippy::await_holding_lock,
        reason = "the lock orders whole tests, each on its own runtime"
    )]
    async fn learns_a_seasons_parts_from_anilist() {
        let one = node(1, "Night Tide", 24);
        let two = node(2, FIRST, 12);
        let two_b = node(3, SECOND, 13);
        let two_c = node(4, "Night Tide Season 2 Part 3", 11);
        let film = json!({"id": 9, "type": "ANIME", "format": "MOVIE", "episodes": 1,
            "title": {"romaji": "Night Tide the Movie"}});
        let all = [
            with(one.clone(), &[("SEQUEL", two.clone())]),
            with(two.clone(), &[("PREQUEL", one), ("SEQUEL", two_b.clone())]),
            with(
                two_b.clone(),
                &[
                    ("PREQUEL", film),
                    ("PREQUEL", two),
                    ("SEQUEL", two_c.clone()),
                ],
            ),
            with(two_c, &[("PREQUEL", two_b)]),
            // What's before it: AniList doesn't say how long it is.
            with(
                node(5, "Lamp Street Part 2", 12),
                &[("PREQUEL", node(6, "Lamp Street", Value::Null))],
            ),
            // (Another season, by its number: not a part of this one.)
            with(
                node(7, "Paper Moon Season 3 Part 2", 12),
                &[("PREQUEL", node(8, "Paper Moon Season 2", 12))],
            ),
        ];
        let base = crate::mock_http::mock(move |req| {
            let body: Value = serde_json::from_slice(&req.body).unwrap();
            let id = &body["variables"]["id"];
            let m = all.iter().find(|m| m["id"] == *id).cloned();
            crate::mock_http::reply(200, json!({"data": {"Media": m}}))
        })
        .await;
        let _net = crate::mock_http::mocked();
        *crate::seadex::ANILIST_BASE.lock().unwrap() = Some(base);
        let client = reqwest::Client::new();
        let mut found = Vec::new();
        for id in [1, 2, 3, 4, 5, 7] {
            found.push(split(&client, id).await);
        }
        *crate::seadex::ANILIST_BASE.lock().unwrap() = None;
        let found: Vec<(u32, bool)> = (found.into_iter())
            .map(|s| s.unwrap())
            .map(|s| (s.before, s.more))
            .collect();
        assert_eq!(
            found,
            [
                (0, false),
                (0, true),
                (12, true),
                (25, false),
                (0, false),
                (0, false)
            ]
        );
    }
}
