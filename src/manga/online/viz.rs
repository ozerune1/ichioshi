//! VIZ (Shonen Jump and VIZ Manga, on viz.com): the first and latest
//! chapters of its series, free without signing in (its vault is its
//! members'). Found by its search; a chapter's pages each asked for when
//! wanted (their addresses last minutes); each picture's tiles shuffled,
//! the order in its EXIF ("ImageUniqueID"), put back as its reader does.
//!
//! The tiles' layout follows Mihon's extension (keiyoushi's
//! extensions-source, `en/vizshonenjump`, Apache-2.0).

use std::sync::LazyLock;

use anyhow::{Context, Result, bail};
use image::{ImageBuffer, Pixel};
use regex::Regex;

use super::{Series, Site, chapter_number, number_text, unescape};
use crate::mangadex::Chapter;

/// Its site.
pub const WEB: &str = "https://www.viz.com";

/// Its search's series (both its services').
pub fn search(html: &str) -> Vec<Series> {
    static TILE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r#"<a\s+href="(/(?:shonenjump|vizmanga)/chapters/[^"?#]+)"\s+rel="([^"]*)"[^>]*class="[^"]*o_property-link"#,
        )
        .unwrap()
    });
    let mut out: Vec<Series> = Vec::new();
    for c in TILE.captures_iter(html) {
        if out.iter().any(|s| s.path == c[1]) {
            continue;
        }
        out.push(Series {
            site: Site::Viz,
            path: c[1].to_owned(),
            titles: vec![unescape(&c[2])],
            official: true,
        });
    }
    out
}

/// A series' chapters free to read (its vault's, behind its membership,
/// left out).
pub fn chapters(html: &str) -> Vec<Chapter> {
    static ENTRY: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r#"(?s)<a\s+id="ch-\d+"\s+name="([^"]*)"[^>]*?data-target-url="(/[a-z]+/[^"?]+/chapter/\d+)[^"]*"[^>]*>(.*?)</a>"#,
        )
        .unwrap()
    });
    static WHEN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?:January|February|March|April|May|June|July|August|September|October|November|December) \d{1,2}, \d{4}").unwrap()
    });
    let mut out: Vec<Chapter> = Vec::new();
    for c in ENTRY.captures_iter(html) {
        let id = format!("{}{}", Site::Viz.prefix(), &c[2]);
        if out.iter().any(|x| x.id == id) {
            continue;
        }
        // Its number: as it's named, else as it's called ("Ch. 12").
        let number = number_text(&serde_json::Value::String(c[1].to_owned()))
            .or_else(|| chapter_number(&c[3]));
        let Some(number) = number else { continue };
        let published = WHEN
            .find(&c[3])
            .and_then(|w| chrono::NaiveDate::parse_from_str(w.as_str(), "%B %d, %Y").ok())
            .map(|d| format!("{d}T00:00:00Z"));
        out.push(Chapter {
            id,
            number: Some(number),
            lang: "en".into(),
            published,
            group: Some("VIZ · official".into()),
            ..Default::default()
        });
    }
    out
}

/// How many pages a chapter has, its reader's page says ("var pages =
/// 22": the last's, from 0).
pub fn last_page(html: &str) -> Option<u32> {
    static PAGES: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"var\s+pages\s*=\s*(\d+)\s*;").unwrap());
    PAGES.captures(html)?[1].parse().ok()
}

/// A chapter's pages: each where its picture's address is asked when
/// it's wanted (marked so, after its '#').
pub fn pages(base: &str, chapter_path: &str, last: u32) -> Vec<String> {
    let id = chapter_path.rsplit('/').next().unwrap_or_default();
    (0..=last)
        .map(|i| {
            super::with_how(
                &format!("{base}/manga/get_manga_url?device_id=3&manga_id={id}&pages={i}"),
                &[("viz", "1".to_owned())],
            )
        })
        .collect()
}

/// A page's picture's address, as asked (none: VIZ shows it to its
/// members only).
pub fn picture_address(body: &str) -> Result<String> {
    let v: serde_json::Value =
        serde_json::from_str(body).context("VIZ sent an unexpected response")?;
    if v["ok"].as_i64() == Some(0) || v["data"].as_str() == Some("no_auth") {
        bail!("VIZ only shows this chapter to members");
    }
    v["data"]
        .as_object()
        .and_then(|d| d.values().find_map(|u| u.as_str()))
        .map(str::to_owned)
        .context("VIZ named no picture")
}

/// The order of a picture's tiles, in its EXIF's ImageUniqueID
/// ("1d:35:3d:…", each tile's place in hex).
fn key(jpeg: &[u8]) -> Option<Vec<u32>> {
    let id = exif_unique_id(jpeg)?;
    id.split(':')
        .map(|h| u32::from_str_radix(h.trim(), 16).ok())
        .collect()
}

/// A JPEG's EXIF ImageUniqueID (tag 0xA420).
fn exif_unique_id(jpeg: &[u8]) -> Option<String> {
    // Its segments, up to the picture itself: the one "Exif".
    let mut at = 2;
    let tiff = loop {
        if jpeg.get(at)? != &0xff {
            return None;
        }
        let marker = *jpeg.get(at + 1)?;
        if marker == 0xda {
            return None;
        }
        let len = usize::from(u16::from_be_bytes([*jpeg.get(at + 2)?, *jpeg.get(at + 3)?]));
        let data = jpeg.get(at + 4..at + 2 + len)?;
        if marker == 0xe1 && data.starts_with(b"Exif\0\0") {
            break &data[6..];
        }
        at += 2 + len;
    };
    let big = match tiff.get(..2)? {
        b"MM" => true,
        b"II" => false,
        _ => return None,
    };
    let u16_at = |i: usize| -> Option<u16> {
        let b = [*tiff.get(i)?, *tiff.get(i + 1)?];
        Some(if big {
            u16::from_be_bytes(b)
        } else {
            u16::from_le_bytes(b)
        })
    };
    let u32_at = |i: usize| -> Option<usize> {
        let b: [u8; 4] = tiff.get(i..i + 4)?.try_into().ok()?;
        Some(if big {
            u32::from_be_bytes(b)
        } else {
            u32::from_le_bytes(b)
        } as usize)
    };
    // An IFD's entry for a tag: (its type, count, where its value is).
    let entry = |ifd: usize, tag: u16| -> Option<(u16, usize, usize)> {
        let n = usize::from(u16_at(ifd)?);
        (0..n).find_map(|i| {
            let e = ifd + 2 + i * 12;
            (u16_at(e)? == tag).then(|| Some((u16_at(e + 2)?, u32_at(e + 4)?, e + 8)))?
        })
    };
    let ifd0 = u32_at(4)?;
    // In the Exif IFD (or, from some, IFD0).
    let found = entry(ifd0, 0x8769)
        .and_then(|(_, _, v)| entry(u32_at(v)?, 0xa420))
        .or_else(|| entry(ifd0, 0xa420))?;
    let (kind, count, value) = found;
    if kind != 2 {
        return None;
    }
    let start = if count > 4 { u32_at(value)? } else { value };
    let raw = tiff.get(start..start + count)?;
    let text = String::from_utf8_lossy(raw);
    Some(text.trim_end_matches('\0').trim().to_owned())
}

/// Tiles across and down (the outer ones in place), and the gap between
/// them in the shuffled picture.
const ACROSS: u32 = 10;
const DOWN: u32 = 15;
const GAP: u32 = 10;

/// A page's picture put back together: its tiles where its key says,
/// as a JPEG.
pub fn unscramble(jpeg: &[u8]) -> Result<Vec<u8>> {
    let order = key(jpeg).context("VIZ's page has no key to its tiles")?;
    let img = image::load_from_memory(jpeg).context("VIZ's page isn't a picture")?;
    let mut bytes = Vec::new();
    let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 92);
    match img {
        image::DynamicImage::ImageLuma8(g) => rearrange(&g, &order)?.write_with_encoder(encoder),
        other => rearrange(&other.to_rgb8(), &order)?.write_with_encoder(encoder),
    }
    .context("couldn't put the page's picture together")?;
    Ok(bytes)
}

/// The tiles moved: the border as it is, each inner one (`order[i]`) to
/// its place.
fn rearrange<P: Pixel<Subpixel = u8>>(
    img: &ImageBuffer<P, Vec<u8>>,
    order: &[u32],
) -> Result<ImageBuffer<P, Vec<u8>>> {
    let (w, h) = img.dimensions();
    let inner = ACROSS - 2;
    if w <= (ACROSS - 1) * GAP + ACROSS || h <= (DOWN - 1) * GAP + DOWN {
        bail!("VIZ's page is too small to be shuffled");
    }
    if order.len() as u32 > inner * (DOWN - 2) || order.iter().any(|d| *d >= inner * (DOWN - 2)) {
        bail!("VIZ's page's key doesn't fit it");
    }
    let width = w - (ACROSS - 1) * GAP;
    let height = h - (DOWN - 1) * GAP;
    let (bw, bh) = (width / ACROSS, height / DOWN);
    let (sw, sh) = (bw + GAP, bh + GAP);
    let mut out = ImageBuffer::<P, Vec<u8>>::new(width, height);
    let mut draw = |sx: u32, sy: u32, cw: u32, ch: u32, dx: u32, dy: u32| {
        let cw = cw.min(w.saturating_sub(sx)).min(width.saturating_sub(dx));
        let ch = ch.min(h.saturating_sub(sy)).min(height.saturating_sub(dy));
        let tile = image::imageops::crop_imm(img, sx, sy, cw, ch);
        image::imageops::replace(&mut out, &*tile, i64::from(dx), i64::from(dy));
    };
    // The top row, the left column, the bottom row, the right column.
    draw(0, 0, width, bh, 0, 0);
    draw(0, sh, bw, height - 2 * bh, 0, bh);
    let last_row = (DOWN - 1) * sh;
    draw(0, last_row, width, h - last_row, 0, (DOWN - 1) * bh);
    let last_col = (ACROSS - 1) * sw;
    let right = bw + (width - ACROSS * bw);
    draw(last_col, sh, right, height - 2 * bh, (ACROSS - 1) * bw, bh);
    for (from, to) in order.iter().enumerate() {
        let from = from as u32;
        draw(
            (from % inner + 1) * sw,
            (from / inner + 1) * sh,
            bw,
            bh,
            (to % inner + 1) * bw,
            (to / inner + 1) * bh,
        );
    }
    Ok(out)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// An EXIF segment holding an ImageUniqueID, big-endian, in its Exif
    /// IFD (as VIZ's are).
    pub fn exif(unique_id: &str) -> Vec<u8> {
        let mut tiff = b"MM\0\x2a".to_vec();
        tiff.extend(8u32.to_be_bytes());
        // IFD0: one entry, the Exif IFD's place.
        tiff.extend(1u16.to_be_bytes());
        tiff.extend(0x8769u16.to_be_bytes());
        tiff.extend(4u16.to_be_bytes());
        tiff.extend(1u32.to_be_bytes());
        tiff.extend(26u32.to_be_bytes());
        tiff.extend(0u32.to_be_bytes());
        // Exif IFD (at 26): ImageUniqueID, its text after.
        let text = format!("{unique_id}\0");
        tiff.extend(1u16.to_be_bytes());
        tiff.extend(0xa420u16.to_be_bytes());
        tiff.extend(2u16.to_be_bytes());
        tiff.extend((text.len() as u32).to_be_bytes());
        tiff.extend(44u32.to_be_bytes());
        tiff.extend(0u32.to_be_bytes());
        tiff.extend(text.as_bytes());
        let mut seg = vec![0xff, 0xe1];
        seg.extend(((tiff.len() + 8) as u16).to_be_bytes());
        seg.extend(b"Exif\0\0");
        seg.extend(tiff);
        seg
    }

    /// A JPEG with that EXIF.
    pub fn with_exif(jpeg: &[u8], unique_id: &str) -> Vec<u8> {
        let mut out = jpeg[..2].to_vec();
        out.extend(exif(unique_id));
        out.extend(&jpeg[2..]);
        out
    }

    /// A picture each of whose tiles is its own grey (its place), shuffled
    /// as VIZ does (by `order`), with the gaps between.
    pub fn shuffled(order: &[u32]) -> (image::GrayImage, image::GrayImage) {
        let (bw, bh) = (16, 16);
        let width = bw * ACROSS;
        let height = bh * DOWN;
        let shade = |x: u32, y: u32| ((y / bh) * ACROSS + x / bw) as u8;
        let plain = image::GrayImage::from_fn(width, height, |x, y| image::Luma([shade(x, y)]));
        let mut out = image::GrayImage::from_pixel(
            width + (ACROSS - 1) * GAP,
            height + (DOWN - 1) * GAP,
            image::Luma([255]),
        );
        let (sw, sh) = (bw + GAP, bh + GAP);
        // The border's laid out as `rearrange` reads it.
        let mut put = |sx: u32, sy: u32, w: u32, h: u32, dx: u32, dy: u32| {
            for y in 0..h {
                for x in 0..w {
                    out.put_pixel(dx + x, dy + y, *plain.get_pixel(sx + x, sy + y));
                }
            }
        };
        put(0, 0, width, bh, 0, 0);
        put(0, bh, bw, height - 2 * bh, 0, sh);
        put(0, (DOWN - 1) * bh, width, bh, 0, (DOWN - 1) * sh);
        put(
            (ACROSS - 1) * bw,
            bh,
            bw,
            height - 2 * bh,
            (ACROSS - 1) * sw,
            sh,
        );
        let inner = ACROSS - 2;
        for (from, to) in order.iter().enumerate() {
            let from = from as u32;
            put(
                (to % inner + 1) * bw,
                (to / inner + 1) * bh,
                bw,
                bh,
                (from % inner + 1) * sw,
                (from / inner + 1) * sh,
            );
        }
        (out, plain)
    }

    #[test]
    fn puts_its_tiles_back() {
        // A made-up order: each tile's place, backwards.
        let n = (ACROSS - 2) * (DOWN - 2);
        let order: Vec<u32> = (0..n).rev().collect();
        let (scrambled, plain) = shuffled(&order);
        let out = rearrange(&scrambled, &order).unwrap();
        assert_eq!(out.dimensions(), plain.dimensions());
        assert!(out == plain, "every tile back in its place");

        // As it comes: a JPEG, its key in its EXIF.
        let mut bytes = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 100)
            .encode_image(&scrambled)
            .unwrap();
        let id: Vec<String> = order.iter().map(|o| format!("{o:x}")).collect();
        let page = with_exif(&bytes, &id.join(":"));
        assert_eq!(key(&page).as_deref(), Some(order.as_slice()));
        let back = image::load_from_memory(&unscramble(&page).unwrap())
            .unwrap()
            .to_luma8();
        // (A JPEG's near enough: each tile's grey within a little.)
        let off = back
            .enumerate_pixels()
            .filter(|(x, y, p)| p[0].abs_diff(plain.get_pixel(*x, *y)[0]) > 12)
            .count();
        assert!(off < 200, "{off} pixels off");
        // No key: said, not shown scrambled.
        assert!(unscramble(&bytes).is_err());
    }

    #[test]
    fn reads_viz() {
        let html = r#"<div class="p-cs-tile g-3"><a href="/shonenjump/chapters/lamp-street" rel="Lamp Street"
             class="disp-bl color-white o_property-link"><div>Lamp Street</div></a></div>
           <div class="p-cs-tile g-3"><a href="/vizmanga/chapters/night-tide" rel="Night Tide: Ebb &amp; Flow"
             class="disp-bl color-white o_property-link"><div>Night Tide</div></a></div>
           <a href="/blog/posts/lamp-street-news" class="o_property-link">news</a>"#;
        let found = search(html);
        let got: Vec<(&str, &str)> = found
            .iter()
            .map(|s| (s.path.as_str(), s.titles[0].as_str()))
            .collect();
        assert_eq!(
            got,
            [
                ("/shonenjump/chapters/lamp-street", "Lamp Street"),
                ("/vizmanga/chapters/night-tide", "Night Tide: Ebb & Flow")
            ]
        );

        let entry = |n: &str, target: &str, date: &str| {
            format!(
                r#"<div class="o_sortable"><a id="ch-{n}00" name="{n}" href="{target}" data-target-url="{target}"
                   class="o_chapter-container disp-bl flex"><div><table><tr><td align="right">{date}</td></tr></table></div>
                   <div><table><tr class="o_chapter"><td><div>Ch. {n}</div></td><td><div>FREE</div></td></tr></table></div>
                   </a></div>"#
            )
        };
        let html = [
            entry("40", "/shonenjump/lamp-street-chapter-40/chapter/5240?action=read", "November 29, 2026"),
            entry(
                "39",
                "javascript:tryReadChapter(5239,'/shonenjump/lamp-street-chapter-39/chapter/5239?action=read');",
                "November 22, 2026",
            ),
            entry("1", "/shonenjump/lamp-street-chapter-1/chapter/5201?action=read", "May 1, 2024"),
            // (Listed again in its archive.)
            entry("1", "/shonenjump/lamp-street-chapter-1/chapter/5201?action=read", ""),
        ]
        .concat();
        let list = chapters(&html);
        let got: Vec<(&str, Option<&str>, Option<&str>)> = list
            .iter()
            .map(|c| (c.id.as_str(), c.number.as_deref(), c.published.as_deref()))
            .collect();
        assert_eq!(
            got,
            [
                (
                    "viz:/shonenjump/lamp-street-chapter-40/chapter/5240",
                    Some("40"),
                    Some("2026-11-29T00:00:00Z")
                ),
                (
                    "viz:/shonenjump/lamp-street-chapter-1/chapter/5201",
                    Some("1"),
                    Some("2024-05-01T00:00:00Z")
                ),
            ],
            "the vault's (its members') left out"
        );
        assert_eq!(
            last_page("<script>var pages        = 22;</script>"),
            Some(22)
        );
        let urls = pages(WEB, "/shonenjump/lamp-street-chapter-1/chapter/5201", 2);
        assert_eq!(
            urls,
            [
                "https://www.viz.com/manga/get_manga_url?device_id=3&manga_id=5201&pages=0#viz=1",
                "https://www.viz.com/manga/get_manga_url?device_id=3&manga_id=5201&pages=1#viz=1",
                "https://www.viz.com/manga/get_manga_url?device_id=3&manga_id=5201&pages=2#viz=1",
            ]
        );
        assert_eq!(
            picture_address(r#"{"data":{"5":"https://cdn.example/5.jpg?Expires=1"},"ok":1}"#)
                .unwrap(),
            "https://cdn.example/5.jpg?Expires=1"
        );
        assert!(picture_address(r#"{"ok":0,"error":"invalid","data":"no_auth"}"#).is_err());
    }
}
