//! Manga UP! (Square Enix's own, global.manga-up.com), in English: the
//! chapters it lets you read free now, without signing in (those with a
//! price are read with its points, and aren't listed). Its API answers in
//! protobuf; each page's picture comes encrypted (AES-CBC), with its key
//! and IV sent along with the page list, as MANGA Plus's key is, and is
//! decrypted here as its reader does.
//!
//! Its reader sends a "secret" too when you've signed in: your sign-in's,
//! kept in your browser. Nothing free needs it, so it's never sent here.
//!
//! Which field is which follows Mihon's extension (keiyoushi's
//! extensions-source, `all/mangaup`, Apache-2.0) and HaruNeko's.

use aes::cipher::consts::U16;
use aes::cipher::{BlockDecrypt, KeyInit, generic_array::GenericArray};
use anyhow::{Context, Result, bail, ensure};

use super::proto::{all, int, text};
use super::{Series, Site, chapter_number, japanese, with_how};
use crate::mangadex::Chapter;

/// Its site.
pub const WEB: &str = "https://global.manga-up.com";
/// Its API.
pub const API: &str = "https://global-api.manga-up.com";
/// Where its pictures are.
pub const PICTURES: &str = "https://global-img.manga-up.com";

/// What every question to its API carries (as its site's reader sends:
/// no app, no secret), in English.
fn common() -> &'static str {
    "app_ver=0&os_ver=0"
}

/// Where its search is asked.
pub fn search_path(query: &str) -> String {
    let q: String = url::form_urlencoded::byte_serialize(query.as_bytes()).collect();
    format!("/api/manga/search?{}&word={q}&lang=en", common())
}

/// Its search's series (each's ID its path).
pub fn search(body: &[u8]) -> Vec<Series> {
    all(body, 1)
        .filter_map(|t| {
            Some(Series {
                site: Site::MangaUp,
                path: int(t, 1)?.to_string(),
                titles: vec![text(t, 2)?],
                official: true,
            })
        })
        .collect()
}

/// Where a series' details are asked (its chapters among them).
pub fn detail_path(title: &str) -> String {
    format!(
        "/api/manga/detail_v2?{}&title_id={title}&quality=high&ui_lang=en",
        common()
    )
}

/// A series' chapters free to read now (no price), oldest first: a
/// chapter's ID is the series' and its own.
pub fn chapters(title: &str, body: &[u8]) -> Vec<Chapter> {
    let mut list: Vec<(f64, Chapter)> = all(body, 13)
        .filter(|c| int(c, 6).unwrap_or(0) == 0)
        .filter_map(|c| {
            let id = int(c, 1)?;
            let name = text(c, 2)?;
            let n = chapter_number(&name)
                .and_then(|n| n.parse::<f64>().ok())
                .or_else(|| japanese::number(&name))?;
            let published = text(c, 9)
                .and_then(|d| chrono::NaiveDate::parse_from_str(&d, "%b %d, %Y").ok())
                .map(|d| d.format("%Y-%m-%dT00:00:00+09:00").to_string());
            Some((
                n,
                Chapter {
                    id: format!("{}{title}/{id}", Site::MangaUp.prefix()),
                    number: Some(japanese::shown(n)),
                    title: text(c, 3),
                    lang: "en".into(),
                    published,
                    group: Some("Manga UP! · official".into()),
                    ..Default::default()
                },
            ))
        })
        .collect();
    list.sort_by(|a, b| a.0.total_cmp(&b.0));
    list.dedup_by(|a, b| a.0 == b.0);
    list.into_iter().map(|(_, c)| c).collect()
}

/// A chapter's series and its own ID (its ID after the prefix).
pub fn ids(rest: &str) -> Option<(&str, &str)> {
    rest.split_once('/')
}

/// Where a chapter's pages are asked (a POST with nothing in it).
pub fn viewer_path(chapter: &str) -> String {
    format!(
        "/api/manga/viewer_v2?{}&chapter_id={chapter}&quality=high&lang=en",
        common()
    )
}

/// A chapter's pictures (its own block of pages; not the reader's how-to
/// pages), each with its key and IV noted after it; none if it isn't free
/// to read now.
pub fn pages(chapter: &str, body: &[u8], pictures: &str) -> Result<Vec<String>> {
    let id = chapter.parse::<u64>().ok();
    let blocks: Vec<&[u8]> = all(body, 3).collect();
    let block = blocks
        .iter()
        .find(|b| int(b, 1).is_some() && int(b, 1) == id)
        .or(blocks.first());
    let urls: Vec<String> = block
        .into_iter()
        .flat_map(|b| all(b, 3))
        .filter_map(|p| {
            let path = text(p, 1)?;
            if path.contains("tutorial") {
                return None;
            }
            let url = if path.starts_with("http") {
                path
            } else {
                format!("{pictures}/{}", path.trim_start_matches('/'))
            };
            Some(match (text(p, 5), text(p, 6)) {
                (Some(key), Some(iv)) => with_how(&url, &[("aes", key), ("iv", iv)]),
                _ => url,
            })
        })
        .collect();
    if urls.is_empty() {
        bail!("Manga UP! doesn't let this chapter be read free now");
    }
    Ok(urls)
}

fn hex(s: &str) -> Option<Vec<u8>> {
    (s.len().is_multiple_of(2) && !s.is_empty())
        .then(|| {
            (0..s.len() / 2)
                .map(|i| u8::from_str_radix(s.get(i * 2..i * 2 + 2)?, 16).ok())
                .collect()
        })
        .flatten()
}

/// A page's picture decrypted with its key and IV (in hex), as its reader
/// does: AES (its size by the key's) in CBC mode, its padding taken off.
pub fn decrypt(data: &[u8], key: &str, iv: &str) -> Result<Vec<u8>> {
    let key = hex(key).context("the page's key isn't readable")?;
    let iv: [u8; 16] = hex(iv)
        .and_then(|v| v.try_into().ok())
        .context("the page's IV isn't readable")?;
    ensure!(
        !data.is_empty() && data.len().is_multiple_of(16),
        "the page isn't what its key opens"
    );
    let mut out = match key.len() {
        16 => cbc::<aes::Aes128>(&key, &iv, data),
        24 => cbc::<aes::Aes192>(&key, &iv, data),
        32 => cbc::<aes::Aes256>(&key, &iv, data),
        n => bail!("the page's key is {n} bytes, not AES's"),
    }?;
    let pad = out.last().copied().map_or(0, usize::from);
    ensure!(
        (1..=16).contains(&pad)
            && out[out.len() - pad..]
                .iter()
                .all(|&b| usize::from(b) == pad),
        "the page didn't open with its key"
    );
    out.truncate(out.len() - pad);
    Ok(out)
}

/// CBC decryption of whole blocks, padding left on.
fn cbc<C: BlockDecrypt<BlockSize = U16> + KeyInit>(
    key: &[u8],
    iv: &[u8; 16],
    data: &[u8],
) -> Result<Vec<u8>> {
    let cipher = C::new_from_slice(key)
        .ok()
        .context("the page's key doesn't fit")?;
    let (whole, _) = data.as_chunks::<16>();
    let mut blocks: Vec<_> = whole.iter().map(|b| GenericArray::from(*b)).collect();
    cipher.decrypt_blocks(&mut blocks);
    let previous = std::iter::once(iv).chain(whole);
    let mut out = Vec::with_capacity(data.len());
    for (block, prev) in blocks.iter().zip(previous) {
        out.extend(block.iter().zip(prev).map(|(b, p)| b ^ p));
    }
    Ok(out)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::manga::online::mangaplus::tests::Msg;
    use aes::cipher::BlockEncrypt;

    /// `plain` encrypted as its pictures are: AES-256-CBC, PKCS#7.
    pub fn encrypt(key: &[u8; 32], iv: &[u8; 16], plain: &[u8]) -> Vec<u8> {
        let cipher = aes::Aes256::new(&GenericArray::from(*key));
        let pad = 16 - plain.len() % 16;
        let mut data = plain.to_vec();
        data.extend(std::iter::repeat_n(pad as u8, pad));
        let mut prev = *iv;
        for chunk in data.as_chunks_mut::<16>().0 {
            for (b, p) in chunk.iter_mut().zip(prev) {
                *b ^= p;
            }
            cipher.encrypt_block(GenericArray::from_mut_slice(chunk));
            prev = *chunk;
        }
        data
    }

    /// Its search's answer: (ID, name).
    pub fn search_answer(found: &[(u64, &str)]) -> Vec<u8> {
        let mut m = Msg::default();
        for (id, name) in found {
            m = m.msg(1, Msg::default().int(1, *id).text(2, name));
        }
        m.0
    }

    /// A series' details: its chapters (ID, name, price).
    pub fn detail(chapters: &[(u64, &str, u64)]) -> Vec<u8> {
        let mut m = Msg::default().text(3, "Ink Road");
        for (id, name, price) in chapters {
            let mut c = Msg::default()
                .int(1, *id)
                .text(2, name)
                .text(9, "Mar 05, 2026");
            if *price > 0 {
                c = c.int(6, *price);
            }
            m = m.msg(13, c);
        }
        m.0
    }

    /// A chapter's pages: (path, key, IV), in its block.
    pub fn viewer(chapter: u64, pages: &[(&str, &str, &str)]) -> Vec<u8> {
        let mut block = Msg::default().int(1, chapter);
        for (path, key, iv) in pages {
            block = block.msg(3, Msg::default().text(1, path).text(5, key).text(6, iv));
        }
        Msg::default().msg(3, block).0
    }

    #[test]
    fn reads_its_protobuf_and_opens_its_pages() {
        let found = search(&search_answer(&[(7, "Ink Road")]));
        assert_eq!(found[0].path, "7");
        assert_eq!(found[0].titles, ["Ink Road"]);

        let list = chapters(
            "7",
            &detail(&[
                (71, "Chapter 1", 0),
                (72, "Chapter 2", 0),
                (73, "Chapter 3", 90),
            ]),
        );
        let ids: Vec<&str> = list.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(
            ids,
            ["mup:7/71", "mup:7/72"],
            "the one with a price left out"
        );
        assert_eq!(list[0].number.as_deref(), Some("1"));
        assert_eq!(
            list[0].published.as_deref(),
            Some("2026-03-05T00:00:00+09:00")
        );

        let urls = pages(
            "71",
            &viewer(
                71,
                &[("/tutorial/1.jpg", "00", "00"), ("/p/1.jpg", "aa", "bb")],
            ),
            PICTURES,
        )
        .unwrap();
        assert_eq!(urls, [format!("{PICTURES}/p/1.jpg#aes=aa&iv=bb")]);
        assert!(pages("71", &[], PICTURES).is_err());

        let (key, iv) = ([7u8; 32], [9u8; 16]);
        let secret = encrypt(&key, &iv, b"a page's picture");
        let hexed = |b: &[u8]| b.iter().map(|x| format!("{x:02x}")).collect::<String>();
        assert_eq!(
            decrypt(&secret, &hexed(&key), &hexed(&iv)).unwrap(),
            b"a page's picture"
        );
        assert!(decrypt(&secret, &hexed(&[8u8; 32]), &hexed(&iv)).is_err());
    }
}
