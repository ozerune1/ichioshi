//! Manga as torrents: what a torrent of a manga has (its volumes, or
//! chapters, as its name says; a digital release or scans; a light novel,
//! which isn't the manga), and which torrents get a manga's missing volumes
//! most completely and at the best quality: torrents first, MangaDex for
//! what none of them have.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use regex::Regex;

use crate::nyaa::NyaaItem;

/// What a torrent has, as its name says.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Coverage {
    /// Its volumes (1 to 14: all of them).
    pub volumes: BTreeSet<u32>,
    /// Its chapters, first to last.
    pub chapters: Option<(f64, f64)>,
    /// Ripped from the digital release (sharper than scans).
    pub digital: bool,
    /// Says it's complete.
    pub complete: bool,
    /// Digital chapters compiled into volumes (not the publisher's own).
    pub compilation: bool,
    /// Its chapters are those its volumes hold ("001-130 as v01-13"), not
    /// others after them ("v01-07,066-120").
    pub held: bool,
    /// A light novel (or an audiobook, or an e-book): not the manga.
    pub novel: bool,
}

impl Coverage {
    /// "Volumes 1–14 · digital".
    pub fn describe(&self) -> String {
        let mut parts = Vec::new();
        match (self.volumes.first(), self.volumes.last()) {
            (Some(a), Some(b)) if a == b => parts.push(format!("Volume {a}")),
            (Some(a), Some(b)) => parts.push(format!("Volumes {a}–{b}")),
            _ => {}
        }
        if let Some((a, b)) = self.chapters {
            parts.push(if a == b {
                format!("Chapter {a}")
            } else {
                format!("Chapters {a}–{b}")
            });
        }
        if self.complete && parts.is_empty() {
            parts.push("Complete".into());
        }
        if self.digital {
            parts.push(
                if self.compilation {
                    "digital chapters"
                } else {
                    "digital"
                }
                .into(),
            );
        }
        if self.novel {
            parts.push("a light novel, not the manga".into());
        }
        parts.join(" · ")
    }
}

/// What a torrent's name says it has.
pub fn coverage(title: &str) -> Coverage {
    static VOLUMES: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?i)\b(?:v|vol\.?|volumes?)\s*0*(\d{1,3})(?:\s*(?:-|–|~|to)\s*(?:v|vol\.?|volumes?)?\s*0*(\d{1,3}))?\b",
        )
        .unwrap()
    });
    static CHAPTERS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?i)\b(?:c|ch\.?|chapters?)\s*0*(\d{1,4}(?:\.\d+)?)(?:\s*(?:-|–|~|to)\s*(?:c|ch\.?)?\s*0*(\d{1,4}(?:\.\d+)?))?\b",
        )
        .unwrap()
    });
    static NOVEL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\b(?:light\s*novels?|novels?|LN|epub|audio\s*books?|audiobooks?)\b")
            .unwrap()
    });
    static DIGITAL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bdigital\b").unwrap());
    static COMPLETE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bcompleted?\b").unwrap());
    // A bare range of chapters ("001-166"), not a volume's ("v01-13").
    static BARE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?:^|[\s\])】,+])0*(\d{1,4}(?:\.\d+)?)\s*(?:-|–|~)\s*0*(\d{1,4}(?:\.\d+)?)(?:$|[\s\[(【])")
            .unwrap()
    });
    // (Years in brackets aren't volumes: "(2021-2024)".)
    static YEARS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\((?:19|20)\d\d(?:\s*-\s*(?:19|20)\d\d)?\)").unwrap());
    let plain = YEARS.replace_all(title, " ");
    let mut volumes = BTreeSet::new();
    for c in VOLUMES.captures_iter(&plain) {
        let Ok(a) = c[1].parse::<u32>() else { continue };
        let b = c
            .get(2)
            .and_then(|m| m.as_str().parse::<u32>().ok())
            .unwrap_or(a);
        if b >= a && b - a < 200 {
            volumes.extend(a..=b);
        }
    }
    let chapters = CHAPTERS
        .captures(&plain)
        .and_then(|c| {
            let a = c[1].parse::<f64>().ok()?;
            let b = c
                .get(2)
                .and_then(|m| m.as_str().parse::<f64>().ok())
                .unwrap_or(a);
            (b >= a).then_some((a, b))
        })
        .or_else(|| {
            let c = BARE.captures(&plain)?;
            let (a, b) = (c[1].parse::<f64>().ok()?, c[2].parse::<f64>().ok()?);
            (b > a && b < 1900.0).then_some((a, b))
        });
    Coverage {
        volumes,
        chapters,
        digital: DIGITAL.is_match(title),
        complete: COMPLETE.is_match(title),
        compilation: title.to_ascii_lowercase().contains("compilation"),
        held: {
            static AS: LazyLock<Regex> =
                LazyLock::new(|| Regex::new(r"(?i)\d\s+as\s+v(?:ol(?:ume)?s?)?\.?\s*\d").unwrap());
            AS.is_match(title)
        },
        novel: NOVEL.is_match(title),
    }
}

/// What to take from a torrent.
#[derive(Clone, Debug, PartialEq)]
pub enum Want {
    /// These volumes' files.
    Volumes(BTreeSet<u32>),
    /// These chapters' files (by number).
    Chapters(Vec<f64>),
    /// A novel's: every book in it (EPUB, PDF…).
    Books,
}

impl Want {
    /// Whether a chapter is among what's wanted (by its volume, or its
    /// number).
    pub fn covers(&self, c: &crate::mangadex::Chapter) -> bool {
        match self {
            Want::Volumes(v) => c.volume_number().is_some_and(|n| v.contains(&n)),
            Want::Chapters(list) => c
                .number
                .as_deref()
                .and_then(|n| n.parse::<f64>().ok())
                .is_some_and(|n| list.iter().any(|x| (x - n).abs() < 1e-6)),
            Want::Books => true,
        }
    }
}

/// What a torrent of books holds: a novel's (e-books), a manga's (pages),
/// or an audiobook.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Holds {
    Novel,
    Manga,
    Audio,
}

/// A manga's volume is pictures: far bigger than a novel's e-book (a few
/// MiB, tens with its illustrations).
const BOOK_MOST: u64 = 40 << 20;

/// What a torrent holds, when its name (and size) say: an audiobook; a
/// novel ("Light Novel", "LN", "EPUB", "Web Novel", PDF); the manga
/// ("Manga", or volumes far bigger than e-books are). Else its files say.
pub fn holds_by_title(title: &str, size: u64) -> Option<Holds> {
    static AUDIO: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\baudio\s*books?\b|\baudiobooks?\b|\bmp3\b|\bm4b\b").unwrap()
    });
    static BOOKS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\b(?:light\s*novels?|web\s*novels?|novels?|LN|WN|epub|pdf|azw3|mobi)\b")
            .unwrap()
    });
    static MANGA: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bmanga\b|\bcbz\b").unwrap());
    if AUDIO.is_match(title) {
        return Some(Holds::Audio);
    }
    // (J-Novel Club publishes manga too.)
    static PUBLISHER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)j-novel").unwrap());
    let title = &*PUBLISHER.replace_all(title, " ");
    if BOOKS.is_match(title) {
        return Some(Holds::Novel);
    }
    if MANGA.is_match(title) {
        return Some(Holds::Manga);
    }
    let volumes = coverage(title).volumes.len() as u64;
    (volumes > 0 && size / volumes > BOOK_MOST).then_some(Holds::Manga)
}

/// A book file: an e-book (a novel's volume), not a manga's pages.
pub fn is_book_file(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    [".epub", ".pdf", ".azw3", ".azw", ".mobi", ".kepub", ".fb2"]
        .iter()
        .any(|x| lower.ends_with(x))
}

/// What a torrent holds, as its files say: most of its bytes in e-books,
/// in pages (archives, pictures), or in sound.
pub fn holds_by_files<'a>(files: impl IntoIterator<Item = (&'a str, u64)>) -> Option<Holds> {
    let (mut books, mut pages, mut audio) = (0u64, 0u64, 0u64);
    for (path, len) in files {
        let lower = path.to_ascii_lowercase();
        if is_book_file(&lower) {
            books += len;
        } else if [".cbz", ".cbr", ".cb7", ".zip", ".rar", ".7z"]
            .iter()
            .any(|x| lower.ends_with(x))
            || super::files::is_image(&lower)
        {
            pages += len;
        } else if [".mp3", ".m4b", ".m4a", ".aac", ".flac", ".ogg", ".opus"]
            .iter()
            .any(|x| lower.ends_with(x))
        {
            audio += len;
        }
    }
    let most = books.max(pages).max(audio);
    if most == 0 {
        None
    } else if most == books {
        Some(Holds::Novel)
    } else if most == pages {
        Some(Holds::Manga)
    } else {
        Some(Holds::Audio)
    }
}

/// A name, plainly: lowercase, words only ("【INK ROAD】 v01" is "ink road v01").
fn plainly(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_alphanumeric() {
                c.to_lowercase().next().unwrap_or(c)
            } else {
                ' '
            }
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Whether a torrent is of the manga (one of its names is in its name):
/// searches find others with a word or two the same.
pub fn relevant(title: &str, names: &[String]) -> bool {
    let t = format!(" {} ", plainly(title));
    names
        .iter()
        .map(|n| plainly(n))
        .filter(|n| n.chars().count() >= 3)
        .any(|n| t.contains(&format!(" {n} ")))
}

/// Whether a torrent's name is the work's own, nothing more: what's left
/// once its brackets ("[Publisher] [Ripper]", "(Digital)") and volume
/// numbers are gone is one of its names ("Ink Road", not "Ink Road -
/// Side Stories").
pub fn just_named(title: &str, names: &[String]) -> bool {
    static BRACKETS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\[[^\]]*\]|\([^)]*\)|【[^】]*】").unwrap());
    static VOLUMES: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\b(?:v|vol\.?|volumes?)\s*\d+(?:\s*-\s*(?:v|vol\.?)?\s*\d+)?\b").unwrap()
    });
    let bare = BRACKETS.replace_all(title, " ");
    let bare = plainly(&VOLUMES.replace_all(&bare, " "));
    names
        .iter()
        .map(|n| plainly(n))
        .any(|n| !n.is_empty() && n == bare)
}

/// A torrent to take files from, and which.
#[derive(Clone, Debug, PartialEq)]
pub struct Pick {
    pub item: NyaaItem,
    pub coverage: Coverage,
    pub want: Want,
}

/// How good a torrent is: the publisher's digital volumes, then digital
/// chapters compiled, then scans; then trusted uploaders, then seeders.
fn quality(item: &NyaaItem, c: &Coverage) -> (bool, bool, bool, bool, u32) {
    (
        c.digital && !c.compilation,
        c.digital,
        item.trusted,
        !item.remake,
        item.seeders,
    )
}

/// [`plan`]'s volumes alone.
pub fn plan_volumes(items: &[NyaaItem], volumes: &BTreeSet<u32>) -> (Vec<Pick>, BTreeSet<u32>) {
    let (picks, left, _) = plan(items, volumes, &[]);
    (picks, left)
}

/// [`plan`]'s chapters alone.
pub fn plan_chapters(items: &[NyaaItem], chapters: &[f64]) -> (Vec<Pick>, Vec<f64>) {
    let (picks, _, left) = plan(items, &BTreeSet::new(), chapters);
    (picks, left)
}

/// The torrents to get `volumes` (missing volumes) and `chapters` (missing
/// chapters) from: each volume (then each chapter) from the best torrent
/// that has it, whichever that is (of those as good, the one with most of
/// what's missing: fewer downloads). Light novels and torrents nobody
/// seeds aren't taken. What's left is for MangaDex.
pub fn plan(
    items: &[NyaaItem],
    volumes: &BTreeSet<u32>,
    chapters: &[f64],
) -> (Vec<Pick>, BTreeSet<u32>, Vec<f64>) {
    let candidates: Vec<(&NyaaItem, Coverage)> = items
        .iter()
        .filter(|i| i.seeders > 0)
        .map(|i| (i, coverage(&i.title)))
        .filter(|(_, c)| !c.novel)
        .collect();
    let has = |c: &Coverage, n: f64| c.chapters.is_some_and(|(a, b)| n >= a && n <= b);
    // How much of what's wanted each has (counted once).
    let reach: Vec<(usize, usize)> = candidates
        .iter()
        .map(|(_, c)| {
            (
                c.volumes.intersection(volumes).count(),
                chapters.iter().filter(|x| has(c, **x)).count(),
            )
        })
        .collect();
    let mut picks: Vec<Pick> = Vec::new();
    let mut left_v = BTreeSet::new();
    for &v in volumes {
        let best = (candidates.iter().zip(&reach))
            .filter(|((_, c), _)| c.volumes.contains(&v))
            .max_by_key(|((i, c), r)| (quality(i, c), r.0))
            .map(|(x, _)| x);
        let Some((item, c)) = best else {
            left_v.insert(v);
            continue;
        };
        let at = picks.iter().position(|p| {
            p.item.id == item.id && p.item.site == item.site && matches!(p.want, Want::Volumes(_))
        });
        match at {
            Some(i) => {
                if let Want::Volumes(set) = &mut picks[i].want {
                    set.insert(v);
                }
            }
            None => picks.push(Pick {
                item: (*item).clone(),
                coverage: c.clone(),
                want: Want::Volumes(BTreeSet::from([v])),
            }),
        }
    }
    let mut left_c = Vec::new();
    for &n in chapters {
        let best = (candidates.iter().zip(&reach))
            .filter(|((_, c), _)| has(c, n))
            .max_by_key(|((i, c), r)| (quality(i, c), r.1))
            .map(|(x, _)| x);
        let Some((item, c)) = best else {
            left_c.push(n);
            continue;
        };
        let at = picks.iter().position(|p| {
            p.item.id == item.id && p.item.site == item.site && matches!(p.want, Want::Chapters(_))
        });
        match at {
            Some(i) => {
                if let Want::Chapters(list) = &mut picks[i].want {
                    list.push(n);
                }
            }
            None => picks.push(Pick {
                item: (*item).clone(),
                coverage: c.clone(),
                want: Want::Chapters(vec![n]),
            }),
        }
    }
    (picks, left_v, left_c)
}

/// Whether a torrent's file is one `want` asks for (its volume, or its
/// chapter, as its name says).
pub fn wanted(path: &str, want: &Want) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    if matches!(want, Want::Books) {
        return is_book_file(name);
    }
    let lower = name.to_ascii_lowercase();
    if !(lower.ends_with(".cbz") || lower.ends_with(".zip") || super::files::is_image(name)) {
        return false;
    }
    // Pictures loose in a folder: the folder's name says which.
    let named = if super::files::is_image(name) {
        path.rsplit('/').nth(1).unwrap_or(name)
    } else {
        name
    };
    let (chapter, volume) = super::files::numbers_in(named);
    match want {
        Want::Volumes(set) => volume
            .and_then(|v| v.parse::<f64>().ok())
            .is_some_and(|v| set.contains(&(v.floor() as u32))),
        Want::Chapters(list) => chapter
            .and_then(|c| c.parse::<f64>().ok())
            .is_some_and(|c| list.iter().any(|x| (x - c).abs() < 1e-6)),
        Want::Books => unreachable!("taken above"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a torrent holds: a novel's e-books, the manga's pages, or an
    /// audiobook, as its name and size say, else its files.
    #[test]
    fn tells_novels_from_manga() {
        const MIB: u64 = 1 << 20;
        let title = |t: &str, size: u64| holds_by_title(t, size);
        assert_eq!(
            title(
                "Ink Road v01-23 (2015-2026) (Digital) (Scans-Empire)",
                7300 * MIB
            ),
            Some(Holds::Manga),
            "about 300 MiB a volume: pages"
        );
        assert_eq!(
            title("Ink Road (Web Novel) Vol 01-24 EPUB [Complete]", 19 * MIB),
            Some(Holds::Novel)
        );
        assert_eq!(
            title("Ink Road Light Novels 1-25 PDF", 70 * MIB),
            Some(Holds::Novel)
        );
        assert_eq!(
            title("Ink Road [Audiobook] [Publisher]", 11_000 * MIB),
            Some(Holds::Audio)
        );
        assert_eq!(
            title("Ink Road v11 (2020) (Digital) (Manga)", 118 * MIB),
            Some(Holds::Manga)
        );
        assert_eq!(
            title("Ink Road v02 (J-Novel Club) (Digital)", 200 * MIB),
            Some(Holds::Manga),
            "a publisher of both: its size says"
        );
        // Names that don't say: their files do.
        assert_eq!(
            title(
                "Ink Road - A Side Tale v01-03 [Publisher] [Ripper]",
                34 * MIB
            ),
            None
        );
        assert_eq!(title("Ink Road [Publisher] [Ripper]", 391 * MIB), None);
        let files = |f: &[(&'static str, u64)]| holds_by_files(f.iter().copied());
        assert_eq!(
            files(&[
                ("Ink Road/Ink Road Vol. 1.epub", 12 * MIB),
                ("Ink Road/cover.jpg", MIB)
            ]),
            Some(Holds::Novel)
        );
        assert_eq!(
            files(&[("Ink Road v01.cbz", 300 * MIB)]),
            Some(Holds::Manga)
        );
        assert_eq!(
            files(&[("01.mp3", 90 * MIB), ("cover.jpg", MIB)]),
            Some(Holds::Audio)
        );
        assert_eq!(files(&[("readme.txt", 1)]), None);
        // A novel's files, taken whole.
        assert!(wanted("Ink Road/Ink Road Vol. 3.epub", &Want::Books));
        // The work's own name, not a side story's.
        let names = ["Ink Road: The Long Way".to_owned()];
        assert!(just_named(
            "Ink Road - The Long Way [Publisher] [Ripper]",
            &names
        ));
        assert!(just_named(
            "Ink Road: The Long Way v01-12 (Digital)",
            &names
        ));
        assert!(!just_named(
            "Ink Road - The Long Way - Recollections [Publisher]",
            &names
        ));
        assert!(!wanted("Ink Road/cover.jpg", &Want::Books));
    }
    use crate::nyaa::Site;

    fn item(id: u64, title: &str, seeders: u32, trusted: bool) -> NyaaItem {
        NyaaItem {
            site: Site::Nyaa,
            id,
            title: title.into(),
            seeders,
            size: 1,
            info_hash: format!("{id:040}"),
            trusted,
            remake: false,
        }
    }

    #[test]
    fn reads_what_torrents_have() {
        let c = coverage("[Big Press] Ink Road v01-14 (2021-2024) (Digital) (Ripper)");
        assert_eq!(c.volumes, (1..=14).collect());
        assert!(c.digital && !c.novel && c.chapters.is_none());
        assert_eq!(c.describe(), "Volumes 1–14 · digital");
        assert_eq!(
            coverage("Ink Road Vol. 3 [Scans]").volumes,
            BTreeSet::from([3])
        );
        assert_eq!(
            coverage("Ink Road v01-v05 + v07").volumes,
            BTreeSet::from([1, 2, 3, 4, 5, 7])
        );
        let c = coverage("Ink Road c001-166 (Complete) [Group]");
        assert_eq!((c.chapters, c.complete), (Some((1.0, 166.0)), true));
        // A bare range is chapters; "as v01-13" volumes too.
        let c = coverage("【INK ROAD】 001-166 (2022-2024) (Digital) (Ripper) [Completed]");
        assert_eq!(
            (c.chapters, c.complete, c.digital),
            (Some((1.0, 166.0)), true, true)
        );
        // Volumes and the chapters after them, after a comma.
        let c = coverage("Ink Road v01-07,066-120 (2024-2026) (Digital) (Ripper)");
        assert_eq!((c.volumes.len(), c.chapters), (7, Some((66.0, 120.0))));
        assert!(!c.held, "chapters after its volumes, not in them");
        let c = coverage("Ink Road v01,002-003 (Digital)");
        assert_eq!(
            (c.volumes.iter().copied().collect::<Vec<_>>(), c.chapters),
            (vec![1], Some((2.0, 3.0)))
        );
        let c = coverage("【INK ROAD】 001-130 as v01-13 (Digital-Compilation) (Ripper)");
        assert_eq!((c.chapters, c.volumes.len()), (Some((1.0, 130.0)), 13));
        assert!(c.held);
        assert!(coverage("Ink Road (Light Novel) v01-03 (Digital)").novel);
        assert!(coverage("Ink Road v01-03 (epub)").novel);
        assert!(
            coverage("Ink Road (2023)").volumes.is_empty(),
            "a year isn't a volume"
        );
    }

    #[test]
    fn plans_the_most_complete_and_best() {
        let items = [
            item(1, "Ink Road v01-10 [Scans]", 40, false),
            item(2, "Ink Road v01-14 (Digital) (Ripper)", 12, true),
            item(3, "Ink Road v15 (Digital)", 3, false),
            item(4, "Ink Road (Light Novel) v01-16", 90, true),
            item(5, "Ink Road v16 (Digital)", 0, false),
            item(6, "Ink Road c150-166 [Group]", 5, false),
        ];
        let need: BTreeSet<u32> = (1..=16).collect();
        let (picks, left_v, left_c) = plan(&items, &need, &[160.0, 161.0, 170.0]);
        let ids: Vec<u64> = picks.iter().map(|p| p.item.id).collect();
        // The most volumes first (digital), then what's still missing; not
        // the novel, nor one nobody seeds; then the chapters a torrent has.
        assert_eq!(ids, [2, 3, 6]);
        assert_eq!(picks[0].want, Want::Volumes((1..=14).collect()));
        assert_eq!(left_v, BTreeSet::from([16]));
        assert_eq!(left_c, [170.0], "for MangaDex");
        assert_eq!(picks[2].want, Want::Chapters(vec![160.0, 161.0]));

        // The publisher's digital volumes over chapters compiled (from two
        // torrents rather than one).
        let (picks, left, _) = plan(
            &[
                item(
                    1,
                    "Ink Road 001-130 as v01-13 (Digital-Compilation)",
                    30,
                    false,
                ),
                item(2, "Ink Road v01-12 (Digital)", 20, false),
                item(3, "Ink Road v13 (Digital)", 4, false),
            ],
            &(1..=13).collect(),
            &[],
        );
        let ids: Vec<u64> = picks.iter().map(|p| p.item.id).collect();
        assert_eq!((ids, left.len()), (vec![2, 3], 0));

        // As much from scans or a digital release: the digital one.
        let (picks, _, _) = plan(
            &[
                item(1, "Ink Road v01-02 [Scans]", 50, true),
                item(2, "Ink Road v01-02 (Digital)", 2, false),
            ],
            &BTreeSet::from([1, 2]),
            &[],
        );
        assert_eq!(picks[0].item.id, 2);
    }

    #[test]
    fn only_the_mangas_own_torrents() {
        let names = vec!["Ink Road".to_owned(), "Sumi no Michi".to_owned()];
        assert!(relevant("[Ink Road] v01-12 (Digital)", &names));
        assert!(relevant("【SUMI NO MICHI】 001-166 (Digital)", &names));
        assert!(!relevant("Inkwell Roadside v01-02 (Digital)", &names));
        assert!(!relevant("Ink Roads Apart v01", &names), "whole words");
    }

    #[test]
    fn picks_the_files_wanted() {
        let v = Want::Volumes(BTreeSet::from([2, 3]));
        assert!(wanted(
            "Ink Road (Digital)/Ink Road v02 (2021) (Digital).cbz",
            &v
        ));
        assert!(!wanted(
            "Ink Road (Digital)/Ink Road v04 (2021) (Digital).cbz",
            &v
        ));
        assert!(!wanted("Ink Road (Digital)/release.nfo", &v));
        assert!(
            wanted("Ink Road v03/001.jpg", &v),
            "pictures by their folder"
        );
        let c = Want::Chapters(vec![160.0, 160.5]);
        assert!(wanted("Ink Road - Ch. 160.5.cbz", &c));
        assert!(!wanted("Ink Road - Ch. 161.cbz", &c));
    }

    /// The real Nyaa: what its torrents for `NYAA_QUERY` have, and what
    /// saving every volume would take (names and counts only).
    #[test]
    #[ignore = "network"]
    fn live_titles() {
        let Ok(query) = std::env::var("NYAA_QUERY") else {
            return;
        };
        let rt = tokio::runtime::Runtime::new().unwrap();
        let client = reqwest::Client::builder()
            .user_agent(concat!("ichioshi/", env!("CARGO_PKG_VERSION")))
            .build()
            .unwrap();
        let items = rt
            .block_on(crate::nyaa::search_in(&client, Site::Nyaa, "3_1", &query))
            .unwrap();
        for i in &items {
            println!(
                "{:>4} seeders · {} · {}",
                i.seeders,
                coverage(&i.title).describe(),
                i.title
            );
        }
        // Its own (as the app keeps them): volumes 1 to VOLUMES, then the
        // chapters FROM to TO.
        let own: Vec<NyaaItem> = items
            .iter()
            .filter(|i| relevant(&i.title, std::slice::from_ref(&query)))
            .cloned()
            .collect();
        let env = |k: &str, d: u32| {
            std::env::var(k)
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(d)
        };
        let need: BTreeSet<u32> = (1..=env("VOLUMES", 16)).collect();
        let chapters: Vec<f64> = (env("FROM", 131)..=env("TO", 166)).map(f64::from).collect();
        let (picks, left, left_c) = plan(&own, &need, &chapters);
        for p in &picks {
            let what = match &p.want {
                Want::Volumes(v) => format!("volumes {v:?}"),
                Want::Chapters(c) => format!("{} chapters", c.len()),
                Want::Books => "its books".to_owned(),
            };
            println!("PICK {what} from {}", p.item.title);
        }
        println!("left: volumes {left:?}, {} chapters", left_c.len());
        // What each pick's files are, and which are taken (metadata only).
        for p in &picks {
            let bytes = rt
                .block_on(crate::nyaa::fetch_torrent(&client, p.item.torrent()))
                .unwrap();
            let listing = crate::engine::listing_from_bytes(bytes).unwrap();
            let taken: Vec<&str> = (listing.files.iter())
                .filter(|f| wanted(&f.path, &p.want))
                .map(|f| f.path.as_str())
                .collect();
            let wants = match &p.want {
                Want::Volumes(v) => v.len(),
                Want::Chapters(c) => c.len(),
                Want::Books => taken.len(),
            };
            println!(
                "FILES {} of {} taken for {wants} wanted; e.g. {:?}",
                taken.len(),
                listing.files.len(),
                taken.iter().take(2).collect::<Vec<_>>()
            );
        }
    }
}
