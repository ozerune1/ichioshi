//! Manga on disk: chapters saved as .cbz files (a zip of the pages, with a
//! ComicInfo.xml that Komga, Kavita and Tachiyomi read too), what's in a
//! series' folder (.cbz and .zip files, folders of images), and which
//! chapter or volume each is (from its ComicInfo, else its name).

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use anyhow::{Context, Result};
use regex::Regex;

/// What a saved chapter says about itself (ComicInfo.xml).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ComicInfo {
    pub series: String,
    pub number: Option<String>,
    pub volume: Option<String>,
    pub title: Option<String>,
    pub group: Option<String>,
    pub web: Option<String>,
    /// MangaDex's language code ("en").
    pub lang: Option<String>,
    pub rtl: bool,
}

fn xml_text(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

impl ComicInfo {
    fn to_xml(&self, pages: usize) -> String {
        let mut x = String::from(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<ComicInfo \
             xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\" \
             xmlns:xsd=\"http://www.w3.org/2001/XMLSchema\">\n",
        );
        let mut field = |name: &str, v: Option<&str>| {
            if let Some(v) = v.filter(|v| !v.is_empty()) {
                x += &format!("  <{name}>{}</{name}>\n", xml_text(v));
            }
        };
        field("Series", Some(&self.series));
        field("Number", self.number.as_deref());
        field("Volume", self.volume.as_deref());
        field("Title", self.title.as_deref());
        field("ScanInformation", self.group.as_deref());
        field("Web", self.web.as_deref());
        field("LanguageISO", self.lang.as_deref());
        field("PageCount", Some(&pages.to_string()));
        field(
            "Manga",
            Some(if self.rtl { "YesAndRightToLeft" } else { "Yes" }),
        );
        x + "</ComicInfo>\n"
    }

    /// Read from ComicInfo.xml's text (what it has).
    pub fn parse(xml: &str) -> Option<Self> {
        let doc = roxmltree::Document::parse(xml).ok()?;
        let root = doc.root_element();
        let get = |name: &str| {
            root.children()
                .find(|n| n.has_tag_name(name))
                .and_then(|n| n.text())
                .map(|t| t.trim().to_owned())
                .filter(|t| !t.is_empty())
        };
        Some(Self {
            series: get("Series").unwrap_or_default(),
            number: get("Number"),
            volume: get("Volume"),
            title: get("Title"),
            group: get("ScanInformation"),
            web: get("Web"),
            lang: get("LanguageISO"),
            rtl: get("Manga").as_deref() == Some("YesAndRightToLeft"),
        })
    }
}

/// Write a chapter's pages (in order, with what they are: "jpg") as a
/// .cbz, through a ".part" file renamed when it's whole.
pub fn write_cbz(path: &Path, pages: &[(Vec<u8>, &str)], info: &ComicInfo) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("couldn't make {}", dir.display()))?;
    }
    let part = part_of(path);
    let file = std::fs::File::create(&part)
        .with_context(|| format!("couldn't make {}", part.display()))?;
    let mut zip = zip::ZipWriter::new(file);
    // Pictures don't compress: stored as they are.
    let stored =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let width = pages.len().to_string().len().max(3);
    for (i, (bytes, ext)) in pages.iter().enumerate() {
        zip.start_file(format!("{:0width$}.{ext}", i + 1), stored)?;
        zip.write_all(bytes)?;
    }
    zip.start_file("ComicInfo.xml", stored)?;
    zip.write_all(info.to_xml(pages.len()).as_bytes())?;
    zip.finish().context("couldn't finish the .cbz")?;
    std::fs::rename(&part, path).with_context(|| format!("couldn't name it {}", path.display()))?;
    Ok(())
}

/// The file a .cbz is written to until it's whole.
pub fn part_path(path: &Path) -> PathBuf {
    part_of(path)
}

fn part_of(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(".part");
    path.with_file_name(name)
}

/// Whether a name is a page's picture.
pub fn is_image(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    !lower.starts_with("__macosx/")
        && [".jpg", ".jpeg", ".png", ".webp", ".gif"]
            .iter()
            .any(|e| lower.ends_with(e))
}

/// Names in the order people mean ("2" before "10").
pub fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    static PARTS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\d+|\D+").unwrap());
    let key = |s: &str| -> Vec<(u8, u64, String)> {
        PARTS
            .find_iter(&s.to_lowercase())
            .map(|m| match m.as_str().parse::<u64>() {
                Ok(n) => (0, n, String::new()),
                Err(_) => (1, 0, m.as_str().to_owned()),
            })
            .collect()
    };
    key(a).cmp(&key(b))
}

/// A .cbz's (or .zip's) pages, in order; and its ComicInfo, if it has one.
pub fn read_pages(path: &Path) -> Result<(Vec<String>, Option<ComicInfo>)> {
    use std::io::Read;
    let file =
        std::fs::File::open(path).with_context(|| format!("couldn't open {}", path.display()))?;
    let mut zip = zip::ZipArchive::new(file).context("not a zip (.cbz) the app can read")?;
    let mut pages: Vec<String> = zip
        .file_names()
        .filter_map(|n| n.ok())
        .filter(|n| is_image(n))
        .map(|n| n.into_owned())
        .collect();
    pages.sort_by(|a, b| natural_cmp(a, b));
    let info = zip
        .by_name("ComicInfo.xml")
        .ok()
        .and_then(|mut f| {
            let mut s = String::new();
            f.read_to_string(&mut s).ok()?;
            Some(s)
        })
        .and_then(|s| ComicInfo::parse(&s));
    Ok((pages, info))
}

/// A chapter (or volume) on disk.
#[derive(Clone, Debug, PartialEq)]
pub struct LocalBook {
    /// The .cbz or .zip, or the folder of pictures.
    pub path: PathBuf,
    /// What it's known by: a chapter's number ("12.5"), or a volume's
    /// ("v3").
    pub key: String,
    pub number: Option<String>,
    pub volume: Option<String>,
    /// Its name, to show.
    pub name: String,
    /// The chapters it holds (a volume), first and last, as its pages'
    /// names say.
    pub chapters: Option<(f64, f64)>,
    /// Where each of them starts: its number, and its first page (from 0).
    pub starts: Vec<(f64, usize)>,
}

/// Where each chapter starts in a book whose pages' names say which
/// they're from (in reading order): its number, and its first page; when
/// most of them say.
pub fn chapter_starts(names: &[String]) -> Vec<(f64, usize)> {
    static CHAPTER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?i)(?:^|[\s_/\-\[(])(?:ch(?:apter)?\.?\s*|c)(\d{1,4}(?:\.\d+)?)(?:[\s_\-\])./(]|$)",
        )
        .unwrap()
    });
    let mut hits = 0;
    let mut starts: Vec<(f64, usize)> = Vec::new();
    for (i, n) in names.iter().enumerate() {
        let Some(x) = CHAPTER.captures(n).and_then(|c| c[1].parse::<f64>().ok()) else {
            continue;
        };
        hits += 1;
        if !starts.iter().any(|(c, _)| *c == x) {
            starts.push((x, i));
        }
    }
    if names.is_empty() || hits * 2 < names.len() {
        return Vec::new();
    }
    starts
}

/// The chapters pages' names say they're from ("… - c095 (v10) - p001
/// [Digital].jpg", "Ch. 95/001.jpg"), first and last; when most of them say.
pub fn chapters_in(names: &[String]) -> Option<(f64, f64)> {
    static CHAPTER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?i)(?:^|[\s_/\-\[(])(?:ch(?:apter)?\.?\s*|c)(\d{1,4}(?:\.\d+)?)(?:[\s_\-\])./(]|$)",
        )
        .unwrap()
    });
    let mut hits = 0;
    let mut range: Option<(f64, f64)> = None;
    for n in names {
        if let Some(x) = CHAPTER.captures(n).and_then(|c| c[1].parse::<f64>().ok()) {
            hits += 1;
            range = Some(range.map_or((x, x), |(a, b)| (a.min(x), b.max(x))));
        }
    }
    (!names.is_empty() && hits * 2 >= names.len())
        .then_some(range)
        .flatten()
}

/// "012" is 12, "12.50" 12.5.
fn tidy_number(n: &str) -> String {
    match n.parse::<f64>() {
        Ok(v) if v.fract() == 0.0 => format!("{}", v as u64),
        Ok(v) => format!("{v}"),
        Err(_) => n.to_owned(),
    }
}

/// A chapter's and a volume's numbers in a file's name ("Ch. 12.5", "v03",
/// else a number at its end).
pub fn numbers_in(name: &str) -> (Option<String>, Option<String>) {
    static CHAPTER: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)(?:\bch(?:apter|\.)?|\bc|#)\s*(\d+(?:\.\d+)?)").unwrap());
    static VOLUME: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)\b(?:vol(?:ume|\.)?|v)\s*(\d+(?:\.\d+)?)").unwrap());
    static LAST: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(\d+(?:\.\d+)?)[^\d]*$").unwrap());
    let stem = name
        .rsplit_once('.')
        .filter(|(_, ext)| ext.len() <= 4)
        .map_or(name, |(s, _)| s);
    // (What's in brackets is the group's or the release's.)
    static BRACKETS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\[[^\]]*\]|\([^)]*\)").unwrap());
    let plain = BRACKETS.replace_all(stem, " ");
    let chapter = CHAPTER.captures(&plain).map(|c| tidy_number(&c[1]));
    let volume = VOLUME.captures(&plain).map(|c| tidy_number(&c[1]));
    if chapter.is_none() && volume.is_none() {
        return (LAST.captures(&plain).map(|c| tidy_number(&c[1])), None);
    }
    (chapter, volume)
}

/// What's in a series' folder: its .cbz and .zip files and folders of
/// pictures, each as the chapter (or volume) it is; and those in folders in
/// it (a torrent of volumes comes in one); in order.
pub fn scan(folder: &Path) -> Vec<LocalBook> {
    let mut out = scan_every(folder);
    // The same chapter twice (saved, and in a torrent): the first.
    let mut seen = std::collections::HashSet::new();
    out.retain(|b| seen.insert(b.key.clone()));
    out
}

/// What's in a series' folder, as `scan` finds it, but the same chapter
/// twice too (saved, and in a torrent): what deleting it takes.
pub fn scan_every(folder: &Path) -> Vec<LocalBook> {
    let mut out = scan_in(folder, true);
    out.sort_by(|a, b| natural_cmp(&a.name, &b.name));
    out
}

fn scan_in(folder: &Path, deeper: bool) -> Vec<LocalBook> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for e in entries.flatten() {
        let path = e.path();
        let name = e.file_name().to_string_lossy().into_owned();
        let lower = name.to_ascii_lowercase();
        let chapters;
        let starts;
        let (number, volume) = if path.is_dir() {
            let mut pictures: Vec<String> = std::fs::read_dir(&path)
                .map(|d| {
                    d.flatten()
                        .map(|f| f.file_name().to_string_lossy().into_owned())
                        .filter(|n| is_image(n))
                        .collect()
                })
                .unwrap_or_default();
            pictures.sort_by(|a, b| natural_cmp(a, b));
            if pictures.is_empty() {
                if deeper {
                    out.extend(scan_in(&path, false));
                }
                continue;
            }
            chapters = chapters_in(&pictures);
            starts = chapter_starts(&pictures);
            numbers_in(&name)
        } else if crate::manga::volumes::is_book_file(&name) {
            // A novel's volume (an e-book); a chapter of a web novel saved,
            // when its name says so ("Ch. 12").
            static SAYS_CHAPTER: LazyLock<Regex> =
                LazyLock::new(|| Regex::new(r"(?i)\bch(?:apter|\.)\s*\d").unwrap());
            chapters = None;
            starts = Vec::new();
            match numbers_in(&name) {
                (Some(c), None) if SAYS_CHAPTER.is_match(&name) => (Some(c), None),
                (n, None) => (None, n),
                (_, v) => (None, v),
            }
        } else if lower.ends_with(".cbz") || lower.ends_with(".zip") {
            match read_pages(&path) {
                Ok((pages, _)) if pages.is_empty() => continue,
                Ok((pages, Some(info))) if info.number.is_some() || info.volume.is_some() => {
                    chapters = chapters_in(&pages);
                    starts = chapter_starts(&pages);
                    (
                        info.number.as_deref().map(tidy_number),
                        info.volume.as_deref().map(tidy_number),
                    )
                }
                Ok((pages, _)) => {
                    chapters = chapters_in(&pages);
                    starts = chapter_starts(&pages);
                    numbers_in(&name)
                }
                Err(e) => {
                    tracing::warn!("{}: {e:#}", path.display());
                    continue;
                }
            }
        } else {
            continue;
        };
        let key = match (&number, &volume) {
            (Some(n), _) => n.clone(),
            (None, Some(v)) => format!("v{v}"),
            (None, None) => name.clone(),
        };
        out.push(LocalBook {
            path,
            key,
            number,
            volume,
            name,
            chapters,
            starts,
        });
    }
    out
}

/// A book's pages, to read: a .cbz's entries, or a folder's pictures.
pub fn pages_of(book: &Path) -> Result<Vec<super::pages::PageSrc>> {
    use super::pages::PageSrc;
    if book.is_dir() {
        let mut files: Vec<PathBuf> = std::fs::read_dir(book)?
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .is_some_and(|n| is_image(&n.to_string_lossy()))
            })
            .collect();
        files.sort_by(|a, b| natural_cmp(&a.to_string_lossy(), &b.to_string_lossy()));
        return Ok(files.into_iter().map(PageSrc::File).collect());
    }
    let (entries, _) = read_pages(book)?;
    Ok(entries
        .into_iter()
        .map(|entry| PageSrc::Zip {
            path: book.to_owned(),
            entry,
        })
        .collect())
}

/// A chapter's file name: "<Series> - Ch. 012.5 [Group].cbz", portable.
pub fn chapter_file(series: &str, number: Option<&str>, group: Option<&str>) -> String {
    let number = match number {
        Some(n) => {
            let (whole, part) = n.split_once('.').unwrap_or((n, ""));
            let whole = whole
                .parse::<u32>()
                .map_or(whole.to_owned(), |w| format!("{w:03}"));
            if part.is_empty() {
                format!("Ch. {whole}")
            } else {
                format!("Ch. {whole}.{part}")
            }
        }
        None => "Oneshot".to_owned(),
    };
    let mut name = format!("{series} - {number}");
    if let Some(g) = group {
        name += &format!(" [{g}]");
    }
    crate::engine::sanitize_folder_name(&format!("{name}.cbz"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PNG: &[u8] = &[0x89, b'P', b'N', b'G', 13, 10, 26, 10];

    #[test]
    fn writes_and_reads_cbz_with_comicinfo() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Ink Road").join("Ink Road - Ch. 012.5.cbz");
        let info = ComicInfo {
            series: "Ink Road & Co".into(),
            number: Some("12.5".into()),
            group: Some("Ink <Scans>".into()),
            rtl: true,
            ..Default::default()
        };
        let pages: Vec<(Vec<u8>, &str)> = (0..11).map(|_| (PNG.to_vec(), "png")).collect();
        write_cbz(&path, &pages, &info).unwrap();
        assert!(!part_of(&path).exists(), "renamed when whole");
        let (names, read) = read_pages(&path).unwrap();
        assert_eq!(names.len(), 11);
        assert_eq!(
            (names[0].as_str(), names[10].as_str()),
            ("001.png", "011.png")
        );
        assert_eq!(read.unwrap(), info, "escaped and read back");
    }

    #[test]
    fn reads_numbers_from_names() {
        assert_eq!(
            numbers_in("Ink Road - Ch. 012.5 [Scans].cbz"),
            (Some("12.5".into()), None)
        );
        assert_eq!(
            numbers_in("Ink Road v03 (2021) (Digital) (Group).cbz"),
            (None, Some("3".into()))
        );
        assert_eq!(
            numbers_in("Ink Road Vol.2 Chapter 9.cbz"),
            (Some("9".into()), Some("2".into()))
        );
        assert_eq!(numbers_in("Ink Road 041.zip"), (Some("41".into()), None));
        assert_eq!(numbers_in("c004 [Group].cbz"), (Some("4".into()), None));
        assert!(natural_cmp("p2.png", "p10.png").is_lt());
    }

    #[test]
    fn scans_a_folder() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        let page = [(PNG.to_vec(), "png")];
        write_cbz(&d.join("x - Ch. 002.cbz"), &page, &ComicInfo::default()).unwrap();
        // Its ComicInfo says better than its name.
        write_cbz(
            &d.join("random.cbz"),
            &page,
            &ComicInfo {
                number: Some("010".into()),
                ..Default::default()
            },
        )
        .unwrap();
        write_cbz(&d.join("Series v01.cbz"), &page, &ComicInfo::default()).unwrap();
        std::fs::create_dir(d.join("Chapter 3")).unwrap();
        std::fs::write(d.join("Chapter 3").join("01.jpg"), b"\xff\xd8\xff").unwrap();
        std::fs::create_dir(d.join("notes")).unwrap();
        std::fs::write(d.join("notes").join("readme.txt"), "hi").unwrap();
        std::fs::write(d.join("broken.cbz"), "not a zip").unwrap();
        // A torrent's folder of volumes.
        std::fs::create_dir(d.join("Series (Digital)")).unwrap();
        write_cbz(
            &d.join("Series (Digital)").join("Series v05.cbz"),
            &page,
            &ComicInfo::default(),
        )
        .unwrap();
        let books = scan(d);
        let keys: Vec<&str> = books.iter().map(|b| b.key.as_str()).collect();
        assert_eq!(keys, ["3", "10", "v1", "v5", "2"], "by name");
        assert_eq!(
            pages_of(&books[0].path).unwrap().len(),
            1,
            "a folder's pictures"
        );
        assert_eq!(
            chapter_file("Ink: Road", Some("12.5"), Some("Scans")),
            crate::engine::sanitize_folder_name("Ink: Road - Ch. 012.5 [Scans].cbz")
        );
        assert_eq!(chapter_file("Ink", None, None), "Ink - Oneshot.cbz");
    }

    #[test]
    fn chapters_a_volume_holds() {
        let pages = |names: &[&str]| names.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>();
        assert_eq!(
            chapters_in(&pages(&[
                "Ink Road - c095 (v10) - p000 [Cover] [Digital].jpg",
                "Ink Road - c095 (v10) - p001 [Digital].jpg",
                "Ink Road - c104 (v10) - p180 [Digital].jpg",
            ])),
            Some((95.0, 104.0))
        );
        assert_eq!(
            chapters_in(&pages(&[
                "Ch. 7/001.jpg",
                "Ch. 7.5/001.png",
                "Chapter 8/02.jpg"
            ])),
            Some((7.0, 8.0))
        );
        // Pages that don't say.
        assert_eq!(
            chapters_in(&pages(&["001.jpg", "002.jpg", "cover.jpg"])),
            None
        );
        // Where each starts.
        assert_eq!(
            chapter_starts(&pages(&[
                "Ink Road - c095 (v10) - p000 [Cover].jpg",
                "Ink Road - c095 (v10) - p001.jpg",
                "Ink Road - c096 (v10) - p020.jpg",
                "Ink Road - c096 (v10) - p021.jpg",
                "Ink Road - c097 (v10) - p040.jpg",
            ])),
            [(95.0, 0), (96.0, 2), (97.0, 4)]
        );
    }
}
