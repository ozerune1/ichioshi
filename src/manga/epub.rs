//! EPUB books (a novel's volumes), to read here: their parts in reading
//! order (the spine), named as their table of contents names them, each
//! part as blocks of text and pictures to draw. Not the book's own HTML:
//! its styles and scripts never run; the app draws it its own way.

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use anyhow::{Context, Result, bail};
use regex::Regex;

/// A book: its title, and its parts in reading order.
#[derive(Clone, Debug, PartialEq)]
pub struct Book {
    pub path: PathBuf,
    pub title: Option<String>,
    pub parts: Vec<Part>,
}

/// A part of a book (one of its files): where it is in the book, and what
/// its table of contents calls it (a cover or an illustration often has
/// no name).
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub entry: String,
    pub title: Option<String>,
}

/// What a part is drawn as.
#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Heading(u8, Vec<Span>),
    Para(Vec<Span>),
    Quote(Vec<Span>),
    /// A picture (its entry in the book).
    Image(String),
    /// A break between scenes.
    Rule,
}

/// Text, as it's set; or a picture in the line (a symbol the book draws
/// as one: "♪", say), by its entry.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Span {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub image: Option<String>,
}

/// A picture no bigger than this (either way) set in a line of text is one
/// of the book's symbols, not an illustration.
const SYMBOL_MOST: u32 = 200;

/// A book's symbol (black on white, or on nothing; or light on dark) as a
/// glyph in `rgb`: its ink opaque, the rest clear. None if it isn't a
/// picture.
pub fn glyph(bytes: &[u8], rgb: [u8; 3]) -> Option<Vec<u8>> {
    let img = image::load_from_memory(bytes).ok()?.to_rgba8();
    let ink = |p: &image::Rgba<u8>| {
        let l = (u32::from(p[0]) * 299 + u32::from(p[1]) * 587 + u32::from(p[2]) * 114) / 1000;
        255 - l.min(255)
    };
    // Mostly dark where it's opaque: light ink on a dark ground.
    let (mut dark, mut seen) = (0u64, 0u64);
    for p in img.pixels().filter(|p| p[3] > 128) {
        seen += 1;
        dark += u64::from(ink(p) > 128);
    }
    let light_on_dark = seen > 0 && dark * 2 > seen;
    let mut out = image::RgbaImage::new(img.width(), img.height());
    for (x, y, p) in img.enumerate_pixels() {
        let strength = if light_on_dark { 255 - ink(p) } else { ink(p) };
        let a = (strength * u32::from(p[3]) / 255) as u8;
        out.put_pixel(x, y, image::Rgba([rgb[0], rgb[1], rgb[2], a]));
    }
    let mut png = Vec::new();
    image::DynamicImage::ImageRgba8(out)
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .ok()?;
    Some(png)
}

/// Whether a part's picture is one of the book's symbols (in a line of
/// text), not an illustration.
pub fn is_symbol(blocks: &[Block], entry: &str) -> bool {
    blocks.iter().any(|b| match b {
        Block::Para(s) | Block::Heading(_, s) | Block::Quote(s) => {
            s.iter().any(|x| x.image.as_deref() == Some(entry))
        }
        _ => false,
    })
}

#[cfg(test)]
impl Block {
    /// Its text, plainly (headings', paragraphs').
    pub fn text(&self) -> String {
        match self {
            Block::Heading(_, s) | Block::Para(s) | Block::Quote(s) => {
                s.iter().map(|x| x.text.as_str()).collect()
            }
            _ => String::new(),
        }
    }
}

impl Book {
    /// What to call part `i`: its own name, else the last named one's
    /// (an illustration in a chapter is part of it), else "Beginning".
    pub fn part_title(&self, i: usize) -> String {
        self.parts[..=i.min(self.parts.len().saturating_sub(1))]
            .iter()
            .rev()
            .find_map(|p| p.title.clone())
            .unwrap_or_else(|| "Beginning".to_owned())
    }

    /// What's read at once (to its end, then on to the next): from each
    /// part its contents name to the next one (a chapter in several files,
    /// an illustration between them, read through); what comes before the
    /// first, its own. With no contents, each part.
    pub fn sections(&self) -> Vec<std::ops::Range<usize>> {
        let n = self.parts.len();
        if self.parts.iter().all(|p| p.title.is_none()) {
            return (0..n).map(|i| i..i + 1).collect();
        }
        let mut starts: Vec<usize> = (self.parts.iter().enumerate())
            .filter(|(i, p)| *i == 0 || p.title.is_some())
            .map(|(i, _)| i)
            .collect();
        starts.push(n);
        starts.windows(2).map(|w| w[0]..w[1]).collect()
    }

    /// The section part `part` is in.
    pub fn section_of(&self, part: usize) -> std::ops::Range<usize> {
        let sections = self.sections();
        (sections.iter())
            .find(|s| s.contains(&part))
            .or(sections.last())
            .cloned()
            .unwrap_or(0..0)
    }

    /// Its contents: the parts with names, by where they are.
    pub fn contents(&self) -> Vec<(usize, String)> {
        (self.parts.iter().enumerate())
            .filter_map(|(i, p)| p.title.clone().map(|t| (i, t)))
            .collect()
    }
}

fn entry_text(zip: &mut zip::ZipArchive<std::fs::File>, name: &str) -> Result<String> {
    let mut f = zip
        .by_name(name)
        .with_context(|| format!("the book has no {name}"))?;
    let mut s = String::new();
    f.read_to_string(&mut s)
        .with_context(|| format!("{name} isn't text"))?;
    Ok(s)
}

/// A book's file, its bytes (a picture's, say).
pub fn entry_bytes(path: &Path, name: &str) -> Result<Vec<u8>> {
    let mut zip = zip::ZipArchive::new(std::fs::File::open(path)?)
        .with_context(|| format!("{} isn't an EPUB (a zip)", path.display()))?;
    let mut f = zip
        .by_name(name)
        .with_context(|| format!("the book has no {name}"))?;
    let mut out = Vec::new();
    f.read_to_end(&mut out)?;
    Ok(out)
}

/// XML as HTML writes it: its DOCTYPE dropped (its entities aren't XML's),
/// HTML's named characters ("&nbsp;", "&mdash;") as themselves.
fn as_xml(s: &str) -> String {
    static DOCTYPE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?is)<!DOCTYPE[^>]*>").unwrap());
    static NAMED: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"&([A-Za-z][A-Za-z0-9]*);").unwrap());
    let s = DOCTYPE.replace_all(s, "");
    NAMED
        .replace_all(&s, |c: &regex::Captures| {
            let name = &c[1];
            if matches!(name, "amp" | "lt" | "gt" | "quot" | "apos") {
                return c[0].to_owned();
            }
            match named_char(name) {
                Some(ch) => ch.to_string(),
                None => String::new(),
            }
        })
        .into_owned()
}

fn named_char(name: &str) -> Option<char> {
    Some(match name {
        "nbsp" => '\u{a0}',
        "ensp" => '\u{2002}',
        "emsp" => '\u{2003}',
        "thinsp" => '\u{2009}',
        "zwnj" => '\u{200c}',
        "zwj" => '\u{200d}',
        "shy" => '\u{ad}',
        "mdash" => '—',
        "ndash" => '–',
        "hellip" => '…',
        "lsquo" => '‘',
        "rsquo" => '’',
        "sbquo" => '‚',
        "ldquo" => '“',
        "rdquo" => '”',
        "bdquo" => '„',
        "laquo" => '«',
        "raquo" => '»',
        "lsaquo" => '‹',
        "rsaquo" => '›',
        "middot" => '·',
        "bull" => '•',
        "dagger" => '†',
        "Dagger" => '‡',
        "copy" => '©',
        "reg" => '®',
        "trade" => '™',
        "deg" => '°',
        "times" => '×',
        "divide" => '÷',
        "para" => '¶',
        "sect" => '§',
        "prime" => '′',
        "Prime" => '″',
        "eacute" => 'é',
        "egrave" => 'è',
        "ecirc" => 'ê',
        "aacute" => 'á',
        "agrave" => 'à',
        "acirc" => 'â',
        "auml" => 'ä',
        "ouml" => 'ö',
        "uuml" => 'ü',
        "ccedil" => 'ç',
        "ntilde" => 'ñ',
        "iacute" => 'í',
        "oacute" => 'ó',
        "uacute" => 'ú',
        "szlig" => 'ß',
        "hearts" => '♥',
        "star" => '☆',
        "larr" => '←',
        "rarr" => '→',
        _ => return None,
    })
}

fn parse(xml: &str) -> Result<roxmltree::Document<'_>> {
    roxmltree::Document::parse_with_options(
        xml,
        roxmltree::ParsingOptions {
            allow_dtd: true,
            ..Default::default()
        },
    )
    .context("the book's XML is damaged")
}

/// "Text/../Images/a b.jpg" from "OEBPS/Text/ch1.xhtml": "OEBPS/Images/a b.jpg".
fn resolve(base_file: &str, href: &str) -> String {
    let href = href.split('#').next().unwrap_or("");
    let href = percent_decoded(href);
    let mut parts: Vec<&str> = base_file.split('/').collect();
    parts.pop();
    for p in href.split('/') {
        match p {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            p => parts.push(p),
        }
    }
    parts.join("/")
}

fn percent_decoded(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && let Some(v) = s
                .get(i + 1..i + 3)
                .and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(v);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Open a book: where its package says its parts are, in reading order,
/// named by its table of contents (EPUB 3's nav, else EPUB 2's NCX).
pub fn open(path: &Path) -> Result<Book> {
    let mut zip = zip::ZipArchive::new(
        std::fs::File::open(path).with_context(|| format!("couldn't open {}", path.display()))?,
    )
    .with_context(|| format!("{} isn't an EPUB (a zip)", path.display()))?;
    let container = entry_text(&mut zip, "META-INF/container.xml")?;
    let opf_path = {
        let doc = parse(&container)?;
        doc.descendants()
            .find(|n| n.has_tag_name("rootfile"))
            .and_then(|n| n.attribute("full-path"))
            .context("the book doesn't say where its contents are")?
            .to_owned()
    };
    let opf = as_xml(&entry_text(&mut zip, &opf_path)?);
    let doc = parse(&opf)?;
    let title = doc
        .descendants()
        .find(|n| {
            n.tag_name().name() == "title"
                && n.parent()
                    .is_some_and(|p| p.tag_name().name() == "metadata")
        })
        .and_then(|n| n.text())
        .map(|t| t.trim().to_owned())
        .filter(|t| !t.is_empty());
    // Its files, by ID: where (from the package), what, and how marked.
    let mut manifest: HashMap<&str, (String, &str, &str)> = HashMap::new();
    for n in doc.descendants().filter(|n| n.tag_name().name() == "item") {
        if let (Some(id), Some(href)) = (n.attribute("id"), n.attribute("href")) {
            manifest.insert(
                id,
                (
                    resolve(&opf_path, href),
                    n.attribute("media-type").unwrap_or(""),
                    n.attribute("properties").unwrap_or(""),
                ),
            );
        }
    }
    let spine = doc.descendants().find(|n| n.tag_name().name() == "spine");
    let mut parts: Vec<Part> = spine
        .iter()
        .flat_map(|s| s.children())
        .filter(|n| n.tag_name().name() == "itemref" && n.attribute("linear") != Some("no"))
        .filter_map(|n| manifest.get(n.attribute("idref")?))
        .map(|(entry, _, _)| Part {
            entry: entry.clone(),
            title: None,
        })
        .collect();
    if parts.is_empty() {
        bail!("the book lists nothing to read");
    }
    // Names, from its table of contents (each file's first).
    let mut names: HashMap<String, String> = HashMap::new();
    let nav = manifest
        .values()
        .find(|(_, _, props)| props.split_whitespace().any(|p| p == "nav"))
        .map(|(e, _, _)| e.clone());
    let ncx = spine
        .and_then(|s| s.attribute("toc"))
        .and_then(|id| manifest.get(id))
        .or_else(|| {
            manifest
                .values()
                .find(|(_, t, _)| *t == "application/x-dtbncx+xml")
        })
        .map(|(e, _, _)| e.clone());
    if let Some(nav) = nav
        && let Ok(text) = entry_text(&mut zip, &nav)
    {
        let text = as_xml(&text);
        if let Ok(doc) = parse(&text) {
            let toc = doc
                .descendants()
                .find(|n| {
                    n.tag_name().name() == "nav"
                        && n.attributes()
                            .any(|a| a.name() == "type" && a.value().contains("toc"))
                })
                .or_else(|| doc.descendants().find(|n| n.tag_name().name() == "nav"));
            for a in toc
                .iter()
                .flat_map(|t| t.descendants())
                .filter(|n| n.tag_name().name() == "a")
            {
                let (Some(href), name) = (a.attribute("href"), plain_text(a)) else {
                    continue;
                };
                if !name.is_empty() {
                    names.entry(resolve(&nav, href)).or_insert(name);
                }
            }
        }
    }
    if names.is_empty()
        && let Some(ncx) = ncx
        && let Ok(text) = entry_text(&mut zip, &ncx)
    {
        let text = as_xml(&text);
        if let Ok(doc) = parse(&text) {
            for p in doc
                .descendants()
                .filter(|n| n.tag_name().name() == "navPoint")
            {
                let label = p
                    .children()
                    .find(|n| n.tag_name().name() == "navLabel")
                    .map(plain_text)
                    .unwrap_or_default();
                let src = p
                    .children()
                    .find(|n| n.tag_name().name() == "content")
                    .and_then(|n| n.attribute("src"));
                if let Some(src) = src
                    && !label.is_empty()
                {
                    names.entry(resolve(&ncx, src)).or_insert(label);
                }
            }
        }
    }
    for p in &mut parts {
        p.title = names.get(&p.entry).cloned();
    }
    Ok(Book {
        path: path.to_owned(),
        title,
        parts,
    })
}

/// A node's text, words only.
fn plain_text(n: roxmltree::Node) -> String {
    let mut s = String::new();
    for t in n.descendants().filter(|d| d.is_text()) {
        s.push_str(t.text().unwrap_or(""));
        s.push(' ');
    }
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A part of a book as blocks: its headings, paragraphs (with their bold
/// and italics), quotes, pictures and breaks.
pub fn blocks(book: &Path, entry: &str) -> Result<Vec<Block>> {
    let mut zip = zip::ZipArchive::new(std::fs::File::open(book)?)
        .with_context(|| format!("{} isn't an EPUB (a zip)", book.display()))?;
    let text = as_xml(&entry_text(&mut zip, entry)?);
    let doc = match parse(&text) {
        Ok(d) => d,
        // Not XML after all: its text, by paragraph.
        Err(_) => return Ok(rough_blocks(&text)),
    };
    let Some(body) = doc.descendants().find(|n| n.tag_name().name() == "body") else {
        return Ok(Vec::new());
    };
    // A picture's size (to tell a symbol from an illustration).
    let zip = std::cell::RefCell::new(zip);
    let sizes = |name: &str| -> Option<(u32, u32)> {
        let mut z = zip.borrow_mut();
        let mut f = z.by_name(name).ok()?;
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut f, &mut bytes).ok()?;
        image::ImageReader::new(std::io::Cursor::new(bytes))
            .with_guessed_format()
            .ok()?
            .into_dimensions()
            .ok()
    };
    let mut w = Walker {
        entry,
        out: Vec::new(),
        line: Vec::new(),
        kind: Kind::Para,
        sizes: &sizes,
        small: Default::default(),
    };
    w.walk(body, false, false);
    w.flush();
    Ok(w.out)
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Para,
    Heading(u8),
    Quote,
}

struct Walker<'a> {
    entry: &'a str,
    out: Vec<Block>,
    /// The paragraph being set.
    line: Vec<Span>,
    kind: Kind,
    /// A picture's size, in pixels.
    sizes: &'a dyn Fn(&str) -> Option<(u32, u32)>,
    /// The pictures small enough to be symbols in a line.
    small: std::collections::HashSet<String>,
}

impl Walker<'_> {
    fn push_text(&mut self, text: &str, bold: bool, italic: bool) {
        // Whitespace as HTML sets it: runs are one space (none after a
        // line break).
        let mut t = String::with_capacity(text.len());
        let after_break = self.line.last().is_some_and(|l| l.text.ends_with('\n'));
        let mut space = false;
        let mut first = true;
        for c in text.chars() {
            if c.is_whitespace() && c != '\u{a0}' {
                space = true;
            } else {
                if space && !(first && after_break) {
                    t.push(' ');
                }
                first = false;
                space = false;
                t.push(c);
            }
        }
        if space {
            t.push(' ');
        }
        if t.is_empty() {
            return;
        }
        match self.line.last_mut() {
            Some(last) if last.bold == bold && last.italic == italic && last.image.is_none() => {
                last.text.push_str(&t)
            }
            _ => self.line.push(Span {
                text: t,
                bold,
                italic,
                image: None,
            }),
        }
    }

    /// A line break, kept (not a space).
    fn push_break(&mut self, bold: bool, italic: bool) {
        if let Some(last) = self.line.last_mut() {
            let kept = last.text.trim_end().len();
            last.text.truncate(kept);
        }
        match self.line.last_mut() {
            Some(last) if last.bold == bold && last.italic == italic && last.image.is_none() => {
                last.text.push('\n')
            }
            _ => self.line.push(Span {
                text: "\n".into(),
                bold,
                italic,
                image: None,
            }),
        }
    }

    /// The paragraph set: its pictures in its line when they're symbols
    /// among its text; else (illustrations, or a picture alone) blocks of
    /// their own, the text either side its own paragraphs.
    fn flush(&mut self) {
        let line = std::mem::take(&mut self.line);
        let has_text = line
            .iter()
            .any(|s| s.image.is_none() && !s.text.trim().is_empty());
        let mut run: Vec<Span> = Vec::new();
        for s in line {
            match &s.image {
                Some(e) if !has_text || !self.small.contains(e) => {
                    self.set(std::mem::take(&mut run));
                    self.out.push(Block::Image(e.clone()));
                }
                _ => run.push(s),
            }
        }
        self.set(run);
    }

    /// A run of a paragraph as its block, trimmed at its ends.
    fn set(&mut self, mut line: Vec<Span>) {
        if let Some(first) = line.first_mut().filter(|s| s.image.is_none()) {
            first.text = first.text.trim_start().to_owned();
        }
        if let Some(last) = line.last_mut().filter(|s| s.image.is_none()) {
            last.text = last.text.trim_end().to_owned();
        }
        line.retain(|s| s.image.is_some() || !s.text.is_empty());
        if line.is_empty() {
            return;
        }
        self.out.push(match self.kind {
            Kind::Para => Block::Para(line),
            Kind::Heading(n) => Block::Heading(n, line),
            Kind::Quote => Block::Quote(line),
        });
    }

    fn walk(&mut self, node: roxmltree::Node, bold: bool, italic: bool) {
        for n in node.children() {
            if n.is_text() {
                self.push_text(n.text().unwrap_or(""), bold, italic);
                continue;
            }
            if !n.is_element() {
                continue;
            }
            let tag = n.tag_name().name().to_ascii_lowercase();
            match tag.as_str() {
                "script" | "style" | "head" | "rt" | "rp" | "title" => {}
                "br" => self.push_break(bold, italic),
                "hr" => {
                    self.flush();
                    self.out.push(Block::Rule);
                }
                "img" | "image" => {
                    let src = n.attribute("src").or_else(|| {
                        n.attributes()
                            .find(|a| a.name() == "href")
                            .map(|a| a.value())
                    });
                    if let Some(src) = src {
                        // Into the line: a symbol stays there, an
                        // illustration is its own block (see `flush`).
                        let entry = resolve(self.entry, src);
                        let class = n.attribute("class").unwrap_or("").to_ascii_lowercase();
                        let small = class.contains("gaiji")
                            || (self.sizes)(&entry)
                                .is_some_and(|(w, h)| w <= SYMBOL_MOST && h <= SYMBOL_MOST);
                        if small {
                            self.small.insert(entry.clone());
                        }
                        self.line.push(Span {
                            image: Some(entry),
                            ..Default::default()
                        });
                    }
                }
                "b" | "strong" => self.walk(n, true, italic),
                "i" | "em" | "cite" | "var" => self.walk(n, bold, true),
                "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                    self.flush();
                    let was = self.kind;
                    self.kind = Kind::Heading(tag[1..].parse().unwrap_or(2));
                    self.walk(n, bold, italic);
                    self.flush();
                    self.kind = was;
                }
                "blockquote" => {
                    self.flush();
                    let was = self.kind;
                    self.kind = Kind::Quote;
                    self.walk(n, bold, italic);
                    self.flush();
                    self.kind = was;
                }
                "p" | "div" | "section" | "article" | "li" | "dd" | "dt" | "tr" | "figure"
                | "figcaption" | "pre" | "aside" | "header" | "footer" | "svg" | "table" | "ul"
                | "ol" | "dl" | "main" | "nav" => {
                    self.flush();
                    self.walk(n, bold, italic);
                    self.flush();
                }
                _ => self.walk(n, bold, italic),
            }
        }
    }
}

/// Text that isn't XML: its tags dropped, a paragraph a block.
fn rough_blocks(html: &str) -> Vec<Block> {
    static BREAKS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)</p>|<br\s*/?>|</h\d>|</div>").unwrap());
    static TAGS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<[^>]*>").unwrap());
    static HEAD: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?is)<head.*?</head>|<script.*?</script>|<style.*?</style>").unwrap()
    });
    let html = HEAD.replace_all(html, "");
    BREAKS
        .split(&html)
        .map(|p| TAGS.replace_all(p, " "))
        .map(|p| p.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|p| !p.is_empty())
        .map(|p| {
            Block::Para(vec![Span {
                text: p,
                ..Default::default()
            }])
        })
        .collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::Write;

    /// A small EPUB 3: a cover picture, two chapters (named by its nav),
    /// an illustration between them, HTML's entities and a picture.
    pub(crate) fn make_book(path: &Path) {
        let mut z = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
        let o = zip::write::SimpleFileOptions::default();
        let mut put = |name: &str, body: &[u8]| {
            z.start_file(name, o).unwrap();
            z.write_all(body).unwrap();
        };
        put("mimetype", b"application/epub+zip");
        put(
            "META-INF/container.xml",
            br#"<?xml version="1.0"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#,
        );
        put(
            "OEBPS/content.opf",
            br#"<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>Lamp Street Tales, Volume 1</dc:title></metadata><manifest>
            <item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>
            <item id="cover" href="Text/cover.xhtml" media-type="application/xhtml+xml"/>
            <item id="c1" href="Text/ch%201.xhtml" media-type="application/xhtml+xml"/>
            <item id="ill" href="Text/insert.xhtml" media-type="application/xhtml+xml"/>
            <item id="c2" href="Text/ch2.xhtml" media-type="application/xhtml+xml"/>
            <item id="img" href="Images/lamp.png" media-type="image/png"/>
            </manifest><spine><itemref idref="cover"/><itemref idref="c1"/><itemref idref="ill"/><itemref idref="c2"/><itemref idref="nav" linear="no"/></spine></package>"#,
        );
        put(
            "OEBPS/nav.xhtml",
            br#"<?xml version="1.0"?><html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops"><body><nav epub:type="toc"><ol>
            <li><a href="Text/ch%201.xhtml">Chapter 1: The <i>Lamp</i></a></li><li><a href="Text/ch2.xhtml#start">Chapter 2</a></li></ol></nav></body></html>"#,
        );
        put(
            "OEBPS/Text/cover.xhtml",
            br#"<html xmlns="http://www.w3.org/1999/xhtml"><body><img src="../Images/lamp.png" alt=""/></body></html>"#,
        );
        put(
            "OEBPS/Text/ch 1.xhtml",
            r#"<?xml version="1.0" encoding="utf-8"?><!DOCTYPE html PUBLIC "-//W3C//DTD XHTML 1.1//EN" "http://www.w3.org/TR/xhtml11/DTD/xhtml11.dtd"><html xmlns="http://www.w3.org/1999/xhtml"><head><title>x</title><style>p{color:red}</style></head><body>
            <h1>Chapter 1</h1>
            <p>The lamp&nbsp;was <i>lit</i>,   and <b>warm</b>&mdash;then <ruby>灯<rt>hi</rt></ruby> went out.</p>
            <script>alert(1)</script>
            <hr/>
            <blockquote><p>A quote.</p></blockquote>
            <p class="x"><span>Line one<br/>line two</span></p></body></html>"#
                .as_bytes(),
        );
        put(
            "OEBPS/Text/insert.xhtml",
            br#"<html xmlns="http://www.w3.org/1999/xhtml" xmlns:xlink="http://www.w3.org/1999/xlink"><body><svg xmlns="http://www.w3.org/2000/svg"><image xlink:href="../Images/lamp.png"/></svg></body></html>"#,
        );
        put(
            "OEBPS/Text/ch2.xhtml",
            br#"<html xmlns="http://www.w3.org/1999/xhtml"><body><h2 id="start">Chapter 2</h2><p>The end.</p></body></html>"#,
        );
        put("OEBPS/Images/lamp.png", b"png bytes");
        z.finish().unwrap();
    }

    /// A PNG `w`×`h`: black ink (where `ink` says) on white.
    pub(crate) fn png(w: u32, h: u32, ink: impl Fn(u32, u32) -> bool) -> Vec<u8> {
        let img = image::RgbaImage::from_fn(w, h, |x, y| {
            if ink(x, y) {
                image::Rgba([0, 0, 0, 255])
            } else {
                image::Rgba([255, 255, 255, 255])
            }
        });
        let mut out = Vec::new();
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
            .unwrap();
        out
    }

    /// A book whose symbols are pictures ("♪" in a line), with an
    /// illustration, and an illustration amid text.
    pub(crate) fn make_symbol_book(path: &Path) {
        let mut z = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
        let o = zip::write::SimpleFileOptions::default();
        let mut put = |name: &str, body: &[u8]| {
            z.start_file(name, o).unwrap();
            z.write_all(body).unwrap();
        };
        put("mimetype", b"application/epub+zip");
        put(
            "META-INF/container.xml",
            br#"<?xml version="1.0"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#,
        );
        put(
            "OEBPS/content.opf",
            br#"<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>Night Tide, Volume 1</dc:title></metadata><manifest>
            <item id="c" href="Text/c.xhtml" media-type="application/xhtml+xml"/>
            </manifest><spine><itemref idref="c"/></spine></package>"#,
        );
        put(
            "OEBPS/Text/c.xhtml",
            br#"<html xmlns="http://www.w3.org/1999/xhtml"><body>
            <p>&#8220;What rotten luck.<img src="../Images/note.png" alt=""/>&#8221;</p>
            <p><img src="../Images/plate.png" alt=""/></p>
            <p>A map: <img src="../Images/plate.png"/> of the town.</p>
            <p><img class="gaiji" src="../Images/gone.png"/> A symbol that isn't there.</p>
            </body></html>"#,
        );
        // A note: a stem and a head.
        put(
            "OEBPS/Images/note.png",
            &png(24, 24, |x, y| {
                ((14..=16).contains(&x) && y <= 18)
                    || ((8..=16).contains(&x) && (16..=21).contains(&y))
            }),
        );
        put("OEBPS/Images/plate.png", &png(600, 900, |_, _| false));
        z.finish().unwrap();
    }

    /// A book of your own (`EPUB_CHECK`): its sections, and in each its
    /// symbols and illustrations (counts only).
    #[test]
    #[ignore = "a book of your own"]
    fn reads_your_book() {
        let Ok(path) = std::env::var("EPUB_CHECK") else {
            return;
        };
        let path = Path::new(&path);
        let book = open(path).unwrap();
        for s in book.sections() {
            let mut blocks = Vec::new();
            for p in &book.parts[s.clone()] {
                blocks.extend(super::blocks(path, &p.entry).unwrap());
            }
            let symbols: usize = blocks
                .iter()
                .map(|b| match b {
                    Block::Para(x) | Block::Heading(_, x) | Block::Quote(x) => {
                        x.iter().filter(|s| s.image.is_some()).count()
                    }
                    _ => 0,
                })
                .sum();
            let pictures = blocks
                .iter()
                .filter(|b| matches!(b, Block::Image(_)))
                .count();
            println!(
                "{:?} {:?}: {} blocks, {symbols} symbols, {pictures} illustrations",
                s,
                book.part_title(s.start),
                blocks.len()
            );
        }
    }

    #[test]
    fn keeps_a_books_symbols_in_their_lines() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.epub");
        make_symbol_book(&path);
        let b = blocks(&path, "OEBPS/Text/c.xhtml").unwrap();
        let text = |t: &str| Span {
            text: t.into(),
            ..Default::default()
        };
        let symbol = |e: &str| Span {
            image: Some(e.into()),
            ..Default::default()
        };
        assert_eq!(
            b,
            [
                Block::Para(vec![
                    text("“What rotten luck."),
                    symbol("OEBPS/Images/note.png"),
                    text("”"),
                ]),
                Block::Image("OEBPS/Images/plate.png".into()),
                Block::Para(vec![text("A map:")]),
                Block::Image("OEBPS/Images/plate.png".into()),
                Block::Para(vec![text("of the town.")]),
                Block::Para(vec![
                    symbol("OEBPS/Images/gone.png"),
                    text(" A symbol that isn't there."),
                ]),
            ]
        );
        assert!(is_symbol(&b, "OEBPS/Images/note.png"));
        assert!(!is_symbol(&b, "OEBPS/Images/plate.png"));
    }

    /// A symbol redrawn in the text's colour: its ink opaque, the rest
    /// clear; light ink on dark the same.
    #[test]
    fn redraws_a_symbol_as_a_glyph() {
        let alpha = |png_bytes: &[u8]| -> Vec<u8> {
            let img = image::load_from_memory(png_bytes).unwrap().to_rgba8();
            img.pixels().map(|p| p[3]).collect()
        };
        let ink = [1, 2, 3];
        let dark_on_light = glyph(&png(3, 1, |x, _| x == 0), ink).unwrap();
        assert_eq!(alpha(&dark_on_light), [255, 0, 0]);
        let px = image::load_from_memory(&dark_on_light).unwrap().to_rgba8();
        assert_eq!(&px.get_pixel(0, 0).0[..3], &ink);
        let light_on_dark = glyph(&png(3, 1, |x, _| x != 0), ink).unwrap();
        assert_eq!(alpha(&light_on_dark), [255, 0, 0]);
        assert!(glyph(b"not a picture", ink).is_none());
    }

    #[test]
    fn reads_a_book() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.epub");
        make_book(&path);
        let book = open(&path).unwrap();
        assert_eq!(book.title.as_deref(), Some("Lamp Street Tales, Volume 1"));
        let entries: Vec<&str> = book.parts.iter().map(|p| p.entry.as_str()).collect();
        assert_eq!(
            entries,
            [
                "OEBPS/Text/cover.xhtml",
                "OEBPS/Text/ch 1.xhtml",
                "OEBPS/Text/insert.xhtml",
                "OEBPS/Text/ch2.xhtml"
            ],
            "its reading order, the nav (not linear) left out"
        );
        assert_eq!(
            book.contents(),
            [
                (1, "Chapter 1: The Lamp".to_owned()),
                (3, "Chapter 2".to_owned())
            ]
        );
        assert_eq!(book.part_title(0), "Beginning");
        assert_eq!(
            book.part_title(2),
            "Chapter 1: The Lamp",
            "an illustration in it"
        );

        let b = blocks(&path, "OEBPS/Text/ch 1.xhtml").unwrap();
        assert_eq!(b[0].text(), "Chapter 1");
        assert!(matches!(b[0], Block::Heading(1, _)));
        let Block::Para(spans) = &b[1] else {
            panic!("{:?}", b[1])
        };
        assert_eq!(
            b[1].text(),
            "The lamp\u{a0}was lit, and warm—then 灯 went out."
        );
        assert!(spans.iter().any(|s| s.italic && s.text == "lit"));
        assert!(spans.iter().any(|s| s.bold && s.text == "warm"));
        assert_eq!(b[2], Block::Rule, "no script");
        assert!(matches!(&b[3], Block::Quote(_)) && b[3].text() == "A quote.");
        assert_eq!(b[4].text(), "Line one line two".replace(" line", "\nline"));
        assert_eq!(
            blocks(&path, "OEBPS/Text/cover.xhtml").unwrap(),
            [Block::Image("OEBPS/Images/lamp.png".into())]
        );
        assert_eq!(
            blocks(&path, "OEBPS/Text/insert.xhtml").unwrap(),
            [Block::Image("OEBPS/Images/lamp.png".into())],
            "an SVG's picture"
        );
        assert_eq!(
            entry_bytes(&path, "OEBPS/Images/lamp.png").unwrap(),
            b"png bytes"
        );
    }
}
