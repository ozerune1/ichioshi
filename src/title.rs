//! Parsing anime release names like
//! `[SubsPlease] Sousou no Frieren S2 (01-10) (1080p) [Batch]` or
//! `Frieren Beyond Journeys End S02E10 1080p CR WEB-DL DUAL AAC2.0 H 264-VARYG`.
//! Heuristic by nature: good enough to group and rank search results.

use std::sync::LazyLock;

use regex::Regex;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Source {
    Bluray,
    Web,
    Unknown,
}

impl Source {
    pub fn label(self) -> &'static str {
        match self {
            Source::Bluray => "BD",
            Source::Web => "WEB",
            Source::Unknown => "",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ParsedTitle {
    pub group: Option<String>,
    /// The show's name as written, normalized (see [`normalize`]), without
    /// season or episode markers.
    pub series: String,
    /// Inclusive season range, if the title names one.
    pub seasons: Option<(u32, u32)>,
    /// Inclusive episode range; a single episode is `(n, n)`.
    pub episodes: Option<(u32, u32)>,
    pub resolution: Option<u32>,
    pub source: Source,
    pub dual_audio: bool,
    pub multi_audio: bool,
    pub dub_only: bool,
    /// Says "batch" or "complete".
    pub batch_word: bool,
}

impl ParsedTitle {
    /// The episode number, if this is a single-episode release.
    pub fn single_episode(&self) -> Option<u32> {
        match self.episodes {
            Some((a, b)) if a == b && !self.batch_word => Some(a),
            _ => None,
        }
    }
}

macro_rules! re {
    ($name:ident, $pat:expr) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($pat).unwrap());
    };
}

re!(GROUP_BRACKET, r"^\s*\[([^\]]+)\]");
re!(LEADING_BRACKETS, r"^\s*(?:\[[^\]]*\]\s*)+");
re!(
    GROUP_SCENE,
    r"-([A-Za-z0-9][A-Za-z0-9_.]*)\s*(?:[(\[][^)\]]*[)\]]\s*)*$"
);
re!(
    SXXEYY,
    r"(?i)\bS(\d{1,2})E(\d{1,4})(?:v\d)?(?:\s*[-~]\s*(?:S\d{1,2})?E?(\d{1,4}))?\b"
);
re!(SEASON_RANGE, r"(?i)\bS(\d{1,2})\s*[-~]\s*S?(\d{1,2})\b");
re!(SEASON_SHORT, r"(?i)\bS(\d{1,2})(?:v\d)?\b");
re!(SEASON_WORD, r"(?i)\bSeason\s*(\d{1,2})\b");
re!(SEASON_ORDINAL, r"(?i)\b(\d{1,2})(?:st|nd|rd|th)\s+Season\b");
re!(EP_RANGE_PAREN, r"[(\[](\d{1,4})\s*[-~]\s*(\d{1,4})[)\]]");
re!(
    EP_RANGE_DASH,
    r"\s-\s(\d{1,4})\s*[-~]\s*(\d{1,4})(?:\s|$|[(\[])"
);
re!(EP_SINGLE_DASH, r"\s-\s(\d{1,4})(?:v\d)?(?:\s|$|[(\[])");
// "Ep.1-4", "Episodes 01~12", "(ep. 1-3 of 3)".
re!(
    EP_RANGE_WORD,
    r"(?i)\b(?:eps?|episodes?)\.?\s*(\d{1,4})\s*[-~]\s*(\d{1,4})\b"
);
// "Show 01-04 [1080p]": a range on its own after the name (at most three
// digits each, so "2016-2018" is a year's, not episodes).
re!(
    EP_RANGE_BARE,
    r"\s(\d{1,3})\s*[-~]\s*(\d{1,3})(?:\s|$|[(\[])"
);
re!(EP_WORD, r"(?i)\b(?:(?:EP|Episode)\s?|E)(\d{1,4})\b");
// A file's "Show 04", "Show 04v2", "04": a number on its own at the end of
// its name (once its tags are cut off). Three digits at most, so a year's
// isn't one.
re!(BARE_NUMBER, r"^(?:(.*?)\s+)?(\d{1,3})(?:v\d)?$");
// Words a number after which isn't an episode's ("Season 2", "Vol 3").
re!(
    NOT_EPISODE_WORD,
    r"(?i)\b(?:season|part|cour|vol|volume|disc|disk|cd|side|movie|film)\.?$"
);
re!(RESOLUTION, r"(?i)(2160|1080|720|576|480)[pi]\b");
re!(UHD, r"(?i)\b(4K|UHD)\b");
re!(
    BLURAY,
    r"(?i)\b(blu-?ray|bd|bdrip|bd-rip|bdremux|bdmv|remux|dvd|dvdrip)\b|(?i)\bbd\d{3,4}p\b"
);
re!(
    WEB,
    r"(?i)\b(web|web-?dl|web-?rip|webrip|cr|amzn|nf|dsnp|hidive|adn|b-global|bilibili|baha|funi|yt)\b"
);
// "Dual-Audio", "[Dual]".
re!(DUAL_AUDIO, r"(?i)dual[ ._-]?audio|[(\[]dual[)\]]");
// The scene's "WEB-DL DUAL AAC": in capitals (a show called "Dual"
// something isn't a release that says so), and not "DUAL-SUBS".
re!(DUAL_WORD, r"\bDUAL\b");
// "Japanese + English", "JA+EN", "English-Japanese" (TRaSH's ways of saying
// dual audio); "Japanese, English subs" isn't one: see [`says_dual_audio`].
re!(
    LANGUAGE_PAIR,
    r"(?i)\b(?:japanese|chinese|korean)[ ._+&/-]{1,3}english\b|\benglish[ ._+&/-]{1,3}(?:japanese|chinese|korean)\b|\b(?:ja|jpn?|zh|ko)\s?[+&]\s?en(?:g)?\b|\ben(?:g)?\s?[+&]\s?(?:ja|jpn?|zh|ko)\b"
);
re!(UNCENSORED, r"(?i)\b(un-?censored|uncen)\b");
re!(CENSORED, r"(?i)(?:^|[^a-z-])censored\b");
// "Multi-Audio", and the scene's "MULTi"/"MULTI" (in capitals: "Multi-Subs",
// "MultiSub" and "MULTI-SUBS" are subtitles, not audio).
re!(MULTI_AUDIO, r"(?i)multi[ ._-]?audio");
re!(MULTI_WORD, r"\bMULT[Ii]\b");
// What comes after a word that's about subtitles, not audio.
re!(SUBS_AFTER, r"(?i)^[ ._-]*(?:soft[ ._-]?)?sub");
re!(DUB, r"(?i)\b(english\s+dub|dubbed|dub)\b");
re!(BATCH, r"(?i)\b(batch|complete)\b");
re!(NON_ALNUM, r"[^\p{L}\p{N}]+");

/// Lowercase, drop apostrophes, and turn other punctuation into single spaces,
/// so `Frieren: Beyond Journey's End` and `Frieren Beyond Journeys End` compare equal.
pub fn normalize(s: &str) -> String {
    let no_apostrophes: String = s
        .chars()
        .filter(|c| !matches!(c, '\'' | '’' | '`'))
        .collect();
    NON_ALNUM
        .replace_all(&no_apostrophes.to_lowercase(), " ")
        .trim()
        .to_owned()
}

pub fn parse(title: &str) -> ParsedTitle {
    let group = GROUP_BRACKET
        .captures(title)
        .map(|c| c[1].trim().to_owned())
        .or_else(|| GROUP_SCENE.captures(title).map(|c| c[1].to_owned()));

    let mut seasons = None;
    let mut episodes = None;
    if let Some(c) = SXXEYY.captures(title) {
        let s: u32 = c[1].parse().unwrap_or(1);
        let a: u32 = c[2].parse().unwrap_or(0);
        let b = c.get(3).and_then(|m| m.as_str().parse().ok()).unwrap_or(a);
        seasons = Some((s, s));
        episodes = Some((a, b.max(a)));
    }
    if seasons.is_none() {
        seasons = SEASON_RANGE
            .captures(title)
            // ("S2 - 05": a season's episode, not seasons 2 to 5.)
            .filter(|c| !c[0].contains(' ') || c[0].matches(['S', 's']).count() > 1)
            .map(|c| (c[1].parse().unwrap_or(1), c[2].parse().unwrap_or(1)))
            .or_else(|| {
                [&*SEASON_ORDINAL, &*SEASON_WORD, &*SEASON_SHORT]
                    .iter()
                    .find_map(|re| re.captures(title))
                    .map(|c| {
                        let s = c[1].parse().unwrap_or(1);
                        (s, s)
                    })
            });
    }
    if episodes.is_none() {
        episodes = [
            &*EP_RANGE_PAREN,
            &*EP_RANGE_DASH,
            &*EP_RANGE_WORD,
            &*EP_RANGE_BARE,
        ]
        .iter()
        // A pattern whose match isn't a range of episodes (a span of years,
        // "(2016-2018)") lets the next one look.
        .find_map(|re| range_in(re, title).map(|(_, range)| range))
        .or_else(|| {
            [&*EP_SINGLE_DASH, &*EP_WORD]
                .iter()
                .find_map(|re| re.captures(title))
                .and_then(|c| c[1].parse().ok())
                .map(|n| (n, n))
        });
    }

    let resolution = RESOLUTION
        .captures(title)
        .and_then(|c| c[1].parse().ok())
        .or_else(|| UHD.is_match(title).then_some(2160));
    let source = if BLURAY.is_match(title) {
        Source::Bluray
    } else if WEB.is_match(title) {
        Source::Web
    } else {
        Source::Unknown
    };
    let dual_audio = says_dual_audio(title);

    ParsedTitle {
        group,
        series: series_name(title),
        seasons,
        episodes,
        resolution,
        source,
        dual_audio,
        multi_audio: MULTI_AUDIO.is_match(title) || not_about_subs(&MULTI_WORD, title),
        dub_only: !dual_audio && DUB.is_match(title),
        batch_word: BATCH.is_match(title),
    }
}

/// The first range of episodes `re` finds, and where it starts.
fn range_in(re: &Regex, title: &str) -> Option<(usize, (u32, u32))> {
    re.captures_iter(title)
        .filter(|c| !is_one_episode(title, c))
        .map(|c| {
            let n = |i: usize| c[i].parse::<u32>().unwrap_or(0);
            (c.get(0).map_or(0, |m| m.start()), (n(1), n(2)))
        })
        .find(|&(_, (a, b))| a < b && !(1900..=2100).contains(&a))
}

/// "Season 2 Part 2 - 11", "Show 2 - 05": the season's (or the show's)
/// number, then one episode's; not a range.
fn is_one_episode(title: &str, c: &regex::Captures) -> bool {
    let (first, last) = (c.get(1).unwrap(), c.get(2).unwrap());
    let spaced = title[first.end()..last.start()].contains(' ');
    let padded = |n: &str| n.starts_with('0');
    spaced
        && (NOT_EPISODE_WORD.is_match(title[..first.start()].trim_end())
            || (padded(last.as_str()) && !padded(first.as_str())))
}

/// Whether a name numbers its episode "S02E13".
pub fn says_season_and_episode(name: &str) -> bool {
    SXXEYY.is_match(name)
}

/// Where a name's episode number (or range) starts, as [`parse`] reads it.
pub fn episode_marker(name: &str) -> Option<usize> {
    if let Some(m) = SXXEYY.find(name) {
        return Some(m.start());
    }
    [
        &*EP_RANGE_PAREN,
        &*EP_RANGE_DASH,
        &*EP_RANGE_WORD,
        &*EP_RANGE_BARE,
    ]
    .iter()
    .find_map(|re| range_in(re, name).map(|(at, _)| at))
    .or_else(|| {
        [&*EP_SINGLE_DASH, &*EP_WORD]
            .iter()
            .find_map(|re| re.find(name))
            .map(|m| m.start())
    })
}

/// Whether a release's name says it has two languages' audio (Japanese and
/// an English dub, say). Only its name: its files may say otherwise.
fn says_dual_audio(title: &str) -> bool {
    DUAL_AUDIO.is_match(title)
        || not_about_subs(&DUAL_WORD, title)
        || not_about_subs(&LANGUAGE_PAIR, title)
}

/// Whether `re` matches somewhere not followed by "subs" ("MULTI-SUBS",
/// "Japanese-English subtitles").
fn not_about_subs(re: &Regex, title: &str) -> bool {
    re.find_iter(title)
        .any(|m| !SUBS_AFTER.is_match(&title[m.end()..]))
}

/// Whether a release says it's censored (`Some(true)`) or uncensored;
/// `None` when it doesn't say.
pub fn censored(title: &str) -> Option<bool> {
    if UNCENSORED.is_match(title) {
        Some(false)
    } else if CENSORED.is_match(title) {
        Some(true)
    } else {
        None
    }
}

/// The show name: the text after any leading `[...]` tags, up to the first
/// season/episode marker, bracket, or ` | `.
fn series_name(title: &str) -> String {
    let rest = LEADING_BRACKETS.replace(title, "");
    let mut end = rest.len();
    for re in [
        &*SXXEYY,
        &*SEASON_RANGE,
        &*SEASON_ORDINAL,
        &*SEASON_WORD,
        &*SEASON_SHORT,
        &*EP_RANGE_DASH,
        &*EP_SINGLE_DASH,
        &*RESOLUTION,
    ] {
        if let Some(m) = re.find(&rest) {
            end = end.min(m.start());
        }
    }
    for pat in ["[", "(", " | "] {
        if let Some(i) = rest.find(pat) {
            end = end.min(i);
        }
    }
    normalize(&rest[..end])
}

/// An AniList search query for a release or folder name: the show's name,
/// plus the season when it's past the first.
pub fn anilist_query(name: &str) -> String {
    let p = parse(name);
    match p.seasons {
        _ if p.series.is_empty() => name.to_owned(),
        Some((s, _)) if s > 1 => format!("{} season {s}", p.series),
        _ => p.series,
    }
}

/// Split an AniList title like `Sousou no Frieren 2nd Season` into the
/// base name and season number.
pub fn split_season(title: &str) -> (String, Option<u32>) {
    static TRAILING: LazyLock<Vec<Regex>> = LazyLock::new(|| {
        [
            r"(?i)\s*\b(\d{1,2})(?:st|nd|rd|th)\s+Season\s*$",
            r"(?i)\s*\bSeason\s*(\d{1,2})\s*$",
            r"(?i)\s*\bS(\d{1,2})\s*$",
            r"\s+(II|III|IV|V|VI)\s*$",
        ]
        .iter()
        .map(|p| Regex::new(p).unwrap())
        .collect()
    });
    static PART: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?i)[\s:,-]*\b(?:Part\s*\d{1,2}|Cour\s*\d{1,2}|\d(?:st|nd|rd|th)\s+(?:Part|Cour))\s*$",
        )
        .unwrap()
    });

    let without_part = PART.replace(title.trim(), "").into_owned();
    for re in TRAILING.iter() {
        if let Some(c) = re.captures(&without_part) {
            let n = match &c[1] {
                "II" => 2,
                "III" => 3,
                "IV" => 4,
                "V" => 5,
                "VI" => 6,
                digits => digits.parse().unwrap_or(1),
            };
            let base = without_part[..c.get(0).unwrap().start()]
                .trim_end_matches([' ', ':', '-'])
                .to_owned();
            return (base, Some(n));
        }
    }
    (without_part, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_ranges_written_plainly() {
        let eps = |t: &str| parse(t).episodes;
        assert_eq!(
            eps("[Group] Sample Show (見本) 01-04 [1080p] [WEBRip] [Multi-Subs]"),
            Some((1, 4))
        );
        assert_eq!(
            eps("見本 / Sample Show [Ep.1-4] [JAP,RUS,ENG] [720p] (2016-2018, DVDRip)"),
            Some((1, 4))
        );
        assert_eq!(
            eps("[HD] 見本 / Sample Show (ep. 1-3 of 3) [eng subs]"),
            Some((1, 3))
        );
        assert_eq!(eps("Show Episodes 01~12 [1080p]"), Some((1, 12)));
        // Not ranges: a year's span, a resolution, one episode.
        assert_eq!(eps("Show (2016-2018) [DVDRip]"), None);
        assert_eq!(eps("Show 1920x1080 [x264]"), None);
        assert_eq!(eps("[Group] Show S2 - 03 [1080p]"), Some((3, 3)));
        // A season's (or a part's) number, then one episode's.
        assert_eq!(
            eps("[Group] Show 2nd Season Part 2 - 11 [1080p]"),
            Some((11, 11))
        );
        assert_eq!(eps("[Group] Show 2 - 05 [1080p]"), Some((5, 5)));
        assert_eq!(eps("[Group] Show Part 2 - 01 ~ 12 [1080p]"), Some((1, 12)));
        assert_eq!(eps("[Group] Show 1 - 12 [1080p]"), Some((1, 12)));
    }

    /// "S2 - 05" is a season's episode, not seasons 2 to 5.
    #[test]
    fn a_dash_after_a_season_is_its_episodes() {
        let seasons = |t: &str| parse(t).seasons;
        assert_eq!(seasons("[Group] Show S2 - 01 (1080p)"), Some((2, 2)));
        assert_eq!(seasons("[Group] Show S2 - 05 (1080p)"), Some((2, 2)));
        assert_eq!(seasons("[Group] Show S01-S03 [BD]"), Some((1, 3)));
        assert_eq!(seasons("[Group] Show S01 - S03 [BD]"), Some((1, 3)));
        assert_eq!(seasons("[Group] Show S1-3 [BD]"), Some((1, 3)));
    }

    #[test]
    fn subsplease_batch() {
        let p = parse("[SubsPlease] Sousou no Frieren S2 (01-10) (1080p) [Batch]");
        assert_eq!(p.group.as_deref(), Some("SubsPlease"));
        assert_eq!(p.series, "sousou no frieren");
        assert_eq!(p.seasons, Some((2, 2)));
        assert_eq!(p.episodes, Some((1, 10)));
        assert_eq!(p.resolution, Some(1080));
        assert!(p.batch_word);
        assert_eq!(p.single_episode(), None);
    }

    #[test]
    fn subsplease_episode() {
        let p = parse("[SubsPlease] Ore dake Level Up na Ken - 07 (1080p) [ABCD1234].mkv");
        assert_eq!(p.series, "ore dake level up na ken");
        assert_eq!(p.single_episode(), Some(7));
        assert_eq!(p.seasons, None);
        assert_eq!(p.source, Source::Unknown);
    }

    #[test]
    fn scene_style_episode() {
        let p = parse(
            "Frieren Beyond Journeys End S02E10 A Beautiful Sight 1080p CR WEB-DL DUAL AAC2.0 H 264-VARYG (Sousou no Frieren, Dual-Audio, Multi-Subs)",
        );
        assert_eq!(p.group.as_deref(), Some("VARYG"));
        assert_eq!(p.series, "frieren beyond journeys end");
        assert_eq!(p.seasons, Some((2, 2)));
        assert_eq!(p.single_episode(), Some(10));
        assert_eq!(p.source, Source::Web);
        assert!(p.dual_audio);
    }

    #[test]
    fn season_words_and_bd() {
        let p = parse(
            "[Erai-raws] Sousou no Frieren 2nd Season [1080p CR WEBRip HEVC AAC][MultiSub] (unofficial batch)",
        );
        assert_eq!(p.seasons, Some((2, 2)));
        assert_eq!(p.series, "sousou no frieren");
        assert!(p.batch_word);

        let p = parse(
            "[DB] Sousou no Frieren 2nd Season | Frieren: Beyond Journey's End Season 2 [Dual Audio 10bit BD1080p][HEVC-x265]",
        );
        assert_eq!(p.source, Source::Bluray);
        assert_eq!(p.resolution, Some(1080));
        assert!(p.dual_audio);

        let p = parse(
            "[AUTISM] Sousou no Frieren - S01v2 (BD Remux 1080p AVC FLAC/TrueHD/AAC 2.0/5.1) [Dual-Audio]",
        );
        assert_eq!(p.seasons, Some((1, 1)));
        assert_eq!(p.episodes, None);
        assert_eq!(p.series, "sousou no frieren");

        let p = parse(
            "[Judas] Sousou no Frieren (Frieren Beyond Journey`s End) (Season 02) [1080p][HEVC x265 10bit][Dual-Audio][Multi-Subs] (Batch)",
        );
        assert_eq!(p.seasons, Some((2, 2)));
    }

    #[test]
    fn dash_episode_with_bracket_after() {
        let p = parse(
            "[Piyoko] Sousou no Frieren - Marumaru no Mahou (Mini Anime) - 24 [WEB 1080p YT VP9 AAC 2.0]",
        );
        assert_eq!(p.single_episode(), Some(24));
        assert_eq!(p.source, Source::Web);
    }

    /// What a name says about its audio: subtitles in many languages, or a
    /// show with "Dual" in its name, aren't two languages' audio.
    #[test]
    fn dual_and_multi_audio() {
        let says = |t: &str| {
            let p = parse(t);
            (p.dual_audio, p.multi_audio)
        };
        // Japanese only, subtitled in many languages.
        for t in [
            "Lamp Street S01E06 1080p CR WEB-DL AAC2.0 H 264-VARYG (Lamp Street, Multi-Subs)",
            "[Group] Lamp Street - 06 [1080p][HEVC x265 10bit][Multi-Subs]",
            "[Group] Lamp Street - 06 [1080p CR WEBRip HEVC AAC][MultiSub]",
            "Lamp.Street.S01E06.1080p.WEB.H264.MULTI-SUBS-Group",
            "[Group] Lamp Street - 06 [Japanese, English subs]",
            "[Group] Lamp Street - 06 [Japanese-English Subtitles]",
            "[Group] Dual Blade Academy - 06 (1080p)",
            "[Group] Night Tide - 06 [DUAL-SUBS]",
        ] {
            assert_eq!(says(t), (false, false), "{t}");
        }
        // Two languages' audio.
        for t in [
            "Lamp Street S01E06 1080p CR WEB-DL DUAL AAC2.0 H 264-VARYG (Lamp Street, Dual-Audio, Multi-Subs)",
            "[Group] Lamp Street - 06 [Dual Audio 10bit BD1080p]",
            "[Group] Lamp Street - 06 (1080p) [Dual]",
            "[Group] Lamp Street - 06 [Japanese + English]",
            "[Group] Lamp Street - 06 [JA+EN]",
            "[Group] Lamp Street - 06 [English & Japanese Audio]",
        ] {
            assert!(says(t).0, "{t}");
        }
        assert_eq!(
            says("Lamp.Street.S01E06.MULTi.1080p.WEB.H264-Group"),
            (false, true)
        );
        assert_eq!(
            says("[Group] Lamp Street - 06 [Multi-Audio][Multi-Subs]"),
            (false, true)
        );
    }

    #[test]
    fn dub_only() {
        let p = parse(
            "[Yameii] Frieren: Beyond Journey's End - S02E10 [English Dub] [CR WEB-DL 1080p H264 AAC] [60B4DD4F]",
        );
        assert!(p.dub_only);
        assert_eq!(p.single_episode(), Some(10));
    }

    #[test]
    fn splits_anilist_seasons() {
        assert_eq!(
            split_season("Sousou no Frieren 2nd Season"),
            ("Sousou no Frieren".into(), Some(2))
        );
        assert_eq!(
            split_season("Frieren: Beyond Journey’s End Season 2"),
            ("Frieren: Beyond Journey’s End".into(), Some(2))
        );
        assert_eq!(split_season("Overlord II"), ("Overlord".into(), Some(2)));
        assert_eq!(
            split_season("Dr. Stone: Science Future Part 2"),
            ("Dr. Stone: Science Future".into(), None)
        );
        assert_eq!(
            split_season("Night Tide 2nd Season 2nd Cour"),
            ("Night Tide".into(), Some(2))
        );
        assert_eq!(
            split_season("Sousou no Frieren"),
            ("Sousou no Frieren".into(), None)
        );
    }

    #[test]
    fn bare_episode_markers() {
        assert_eq!(parse("Show E07 [1080p]").single_episode(), Some(7));
        assert_eq!(parse("E01").single_episode(), Some(1));
        assert_eq!(
            parse("Show - 03 [1080p E-AC-3 EAC3]").single_episode(),
            Some(3)
        );
        assert_eq!(parse("Show S01 [1080p WEB E-AC-3]").episodes, None);
    }

    #[test]
    fn builds_anilist_queries() {
        assert_eq!(
            anilist_query("The Ramparts of Ice Season 2 [VARYG]"),
            "the ramparts of ice season 2"
        );
        assert_eq!(
            anilist_query(
                "Mobile.Suit.Gundam.The.Witch.from.Mercury.S01.1080p.BluRay.Remux-DemiHuman"
            ),
            "mobile suit gundam the witch from mercury"
        );
        assert_eq!(anilist_query("[PMR] Frieren (BD 1080p)"), "frieren");
    }

    #[test]
    fn normalizes() {
        assert_eq!(
            normalize("Frieren: Beyond Journey’s End"),
            "frieren beyond journeys end"
        );
        assert_eq!(
            normalize("  Re:Zero -Starting Life-  "),
            "re zero starting life"
        );
    }
}

/// The episode a video file holds, from its name ("Show - 07 [1080p].mkv",
/// "Show.S01E07.1080p.mkv"); `None` for openings, endings, OVAs, specials
/// and the like.
pub fn episode_of_file(name: &str) -> Option<u32> {
    if is_extra(name) {
        return None;
    }
    let stem = name.rsplit_once('.').map_or(name, |(s, _)| s);
    parse(stem).single_episode()
}

/// Which episode each file is (`files`: names and sizes), in their order.
/// Videos named "[Group] Show 04 [BD].mkv" are numbered too (see
/// [`number_bare_files`]). For an anime of one episode (a film), its
/// largest video that has no episode number (and isn't an extra) is
/// episode 1, unless a file says it is.
pub fn episodes_of_files(files: &[(&str, u64)], one_episode: bool) -> Vec<Option<u32>> {
    let mut out: Vec<Option<u32>> = files
        .iter()
        .map(|(n, _)| episode_of_file(file_name(n)))
        .collect();
    // (A film's "Show 2 [BD]" is its sequel's number, not an episode's.)
    if !one_episode {
        number_bare_files(files, &mut out);
    }
    if one_episode && !out.contains(&Some(1)) {
        let main = files
            .iter()
            .enumerate()
            .filter(|(i, (name, _))| {
                out[*i].is_none()
                    && crate::remux::is_video(std::path::Path::new(name))
                    && !is_extra(name)
            })
            .max_by_key(|(_, (_, size))| *size)
            .map(|(i, _)| i);
        if let Some(i) = main {
            out[i] = Some(1);
        }
    }
    out
}

/// Number the videos nothing else numbered whose names end in a number on
/// its own, "[Group] Show 04 [BD][1080p].mkv" (some BD batches' way). Read
/// only from files, among their batch's or folder's, never from a release's
/// title, where "Show 2 [1080p]" is as likely its second season. A file
/// whose name is another's with words added ("Show FLAG 1", "Show Picture
/// Drama 2" beside "Show 03" or "Show - 01") is an extra, not an episode.
fn number_bare_files(files: &[(&str, u64)], out: &mut [Option<u32>]) {
    let found: Vec<(usize, String, u32)> = files
        .iter()
        .enumerate()
        .filter(|(i, _)| out[*i].is_none())
        .filter_map(|(i, (path, _))| {
            let (name, n) = bare_number(file_name(path))?;
            Some((i, name, n))
        })
        .collect();
    // The shows' names: the bare-numbered files', and those numbered the
    // usual way.
    let names: Vec<String> = found
        .iter()
        .map(|(_, name, _)| name.clone())
        .chain(files.iter().zip(out.iter()).filter_map(|((path, _), ep)| {
            ep.map(|_| {
                let name = file_name(path);
                parse(name.rsplit_once('.').map_or(name, |(s, _)| s)).series
            })
        }))
        .filter(|name| !name.is_empty())
        .collect();
    for (i, name, n) in found {
        let extra = names.iter().any(|show| {
            name.strip_prefix(show.as_str())
                .is_some_and(|rest| rest.starts_with(' '))
        });
        if !extra {
            out[i] = Some(n);
        }
    }
}

/// A video named "[Group] Show 04 [BD][1080p].mkv": its name ("show",
/// normalized) and the number on its own at the end of it, before its tags.
fn bare_number(file: &str) -> Option<(String, u32)> {
    if is_extra(file) || !crate::remux::is_video(std::path::Path::new(file)) {
        return None;
    }
    let stem = file
        .rsplit_once('.')
        .map_or(file, |(s, _)| s)
        .replace('_', " ");
    let rest = LEADING_BRACKETS.replace(&stem, "");
    let head = rest.split(['[', '(']).next().unwrap_or_default().trim();
    let c = BARE_NUMBER.captures(head)?;
    let name = c.get(1).map_or("", |m| m.as_str());
    let n: u32 = c[2].parse().ok()?;
    (n > 0 && !NOT_EPISODE_WORD.is_match(name)).then(|| (normalize(name), n))
}

/// A path's last part (a torrent's paths use `/`, Windows' folders `\`).
fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// An opening, ending, preview or the like (not the work itself).
fn is_extra(name: &str) -> bool {
    static EXTRA: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\b(NC ?(?:OP|ED)|OVA|OAD|SP ?\d|Specials?|Menu|PV|CM|Preview|Trailer|Creditless|Opening|Ending)\b").unwrap()
    });
    let name = name.rsplit('/').next().unwrap_or(name);
    let stem = name.rsplit_once('.').map_or(name, |(s, _)| s);
    EXTRA.is_match(stem)
}

#[cfg(test)]
mod episode_tests {
    use super::{episode_of_file, episodes_of_files, parse};

    /// A BD batch whose files say "Show 04", no dash or "E" before the
    /// number: its episodes are numbered, its extras aren't (a trailer, a
    /// creditless ending, the character songs, "FLAG 0", a picture drama).
    #[test]
    fn numbers_a_batchs_files_without_a_dash() {
        let names = [
            "[CMS] Lamp Street (BD)/[CMS] Lamp Street 04 [BD][1080p-FLAC][826719D4].mkv",
            "[CMS] Lamp Street (BD)/[CMS] Lamp Street 01 [BD][1080p-FLAC][C9D8CAE4].mkv",
            "[CMS] Lamp Street (BD)/[CMS] Lamp Street 12 [BD][1080p-FLAC][54872ADB].mkv",
            "[CMS] Lamp Street (BD)/[CMS] Lamp Street 07v2 [BD][1080p-FLAC].mkv",
            "[CMS] Lamp Street (BD)/[CMS] Lamp Street Trailer 01 [BD][1080p-FLAC][C005A636].mkv",
            "[CMS] Lamp Street (BD)/[CMS] Lamp Street NCOP [BD][1080p-FLAC][E579034F].mkv",
            "[CMS] Lamp Street (BD)/[CMS] Lamp Street NCED 08 [BD][1080p-FLAC][2D4A7913].mkv",
            "[CMS] Lamp Street (BD)/[CMS] Lamp Street FLAG 0 [BD][1080p-FLAC][B5026783].mkv",
            "[CMS] Lamp Street (BD)/[CMS] Lamp Street FLAG 1 [BD][1080p-FLAC].mkv",
            "[CMS] Lamp Street (BD)/[CMS] Lamp Street Picture Drama 2 [BD][1080p-FLAC].mkv",
            "[CMS] Lamp Street (BD)/[CMS] Night Tide - Happy Song (Side 2) [BD][1080p-FLAC].mkv",
            "[CMS] Lamp Street (BD)/[CMS] Night Tide - ALL 4 YOU (Side 1) [BD][1080p-FLAC].mkv",
            "[CMS] Lamp Street (BD)/[CMS] Lamp Street 05 [BD][1080p-FLAC].ass",
        ];
        let files: Vec<(&str, u64)> = names.iter().map(|n| (*n, 1 << 30)).collect();
        assert_eq!(
            episodes_of_files(&files, false),
            [
                Some(4),
                Some(1),
                Some(12),
                Some(7),
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None
            ]
        );
        // One episode of it downloaded, alone in its folder; and beside an
        // episode from another release (an extra's still not one).
        let one = "[CMS] Lamp Street 04 [BD][1080p-FLAC][826719D4].mkv";
        assert_eq!(episodes_of_files(&[(one, 1)], false), [Some(4)]);
        assert_eq!(
            episodes_of_files(
                &[
                    ("Lamp Street - 01.mkv", 1),
                    (one, 1),
                    ("Lamp Street Picture Drama 2.mkv", 1)
                ],
                false
            ),
            [Some(1), Some(4), None]
        );
        for (name, ep) in [
            ("[Grp]_Lamp_Street_09_[BD].mkv", Some(9)),
            ("03.mkv", Some(3)),
            ("Lamp Street 11.mkv", Some(11)),
            ("Lamp Street Season 2 [BD].mkv", None),
            ("Lamp Street Vol 3 [BD].mkv", None),
            ("Lamp Street 2019 [BD].mkv", None),
            ("Lamp Street 00 [BD].mkv", None),
        ] {
            assert_eq!(episodes_of_files(&[(name, 1)], false), [ep], "{name}");
        }
        // A film's sequel number isn't an episode: the film is episode 1.
        let film = "[Grp] Night Tide 2 [BD 1080p].mkv";
        assert_eq!(episodes_of_files(&[(film, 1 << 30)], true), [Some(1)]);
        // A release's title is read as before: "Show 2" may be a season.
        assert_eq!(parse("[Grp] Night Tide 2 [1080p]").episodes, None);
        assert_eq!(episode_of_file(one), None, "only among files");
    }

    /// A film's file has no episode number: it's episode 1 (of a film, not
    /// of a series); its extras aren't.
    #[test]
    fn a_films_file_is_its_episode() {
        let film = "Sword.Art.Online.Progressive.Scherzo.of.Deep.Night.2022.1080p.BluRay.Opus5.1.x265-Legion.mkv";
        assert_eq!(episode_of_file(film), None);
        assert_eq!(episodes_of_files(&[(film, 24 << 30)], true), [Some(1)]);
        assert_eq!(episodes_of_files(&[(film, 24 << 30)], false), [None]);
        let files = [
            ("Extras/Film NCED.mkv", 900),
            ("Film.2020.1080p.mkv", 9000),
            ("Film.2020.1080p.en.ass", 90_000),
            ("Extras/Making of.mkv", 3000),
        ];
        assert_eq!(episodes_of_files(&files, true), [None, Some(1), None, None]);
        let numbered = [("Film - 01.mkv", 10), ("Other.mkv", 99)];
        assert_eq!(episodes_of_files(&numbered, true), [Some(1), None]);
    }

    #[test]
    fn reads_episode_numbers_from_file_names() {
        for (name, ep) in [
            ("Show - 01.mkv", Some(1)),
            (
                "The.Way.of.the.Househusband.S01E01.Episode.1.1080p.NF.WEB-DL.DDP5.1.H.264-ZigZag.mkv",
                Some(1),
            ),
            (
                "[Erai-raws] Ojisan wa Kawaii Mono ga Osuki - 08 [480p CR WEB-DL AVC AAC][MultiSub][EC4CCA8C].mkv",
                Some(8),
            ),
            (
                "The.Laid-Off.Cheat-Granting.Mage.Enjoys.a.Second.Lease.on.Life.2026.S01E06.1080p.CR.WEB-DL.DUAL.DDP2.0.H.264-AnoZu.mkv",
                Some(6),
            ),
            ("Frieren: Beyond Journey’s End - 03.mkv", Some(3)),
            (
                "[SubsPlease] Ojisan wa Kawaii Mono ga Osuki. - 08 (1080p) [1C1B1F5D].mkv",
                Some(8),
            ),
            ("Show - 03v2.mkv", Some(3)),
            (
                "[DragsterPS] The Way of the Househusband S01E01 [1080p] [Multi-Audio] [Multi-Sub] [B11F2F18].mkv",
                Some(1),
            ),
            ("NCOP.mkv", None),
            ("[Group] Show - NCED 2 [1080p].mkv", None),
            ("[Group] Show - OVA 01 [1080p].mkv", None),
        ] {
            assert_eq!(episode_of_file(name), ep, "{name}");
        }
    }
}
