//! Covers and banners: fetched once, kept on disk, decoded by iced.
//!
//! Pages ask for an image by URL while they're drawn; what isn't here yet
//! is fetched after the next update.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use iced::Task;
use iced::widget::image::Handle;

use super::Message;
use super::backdrop::Lit;
use crate::covers::Swaps;

/// An image, and its size in pixels (from its header).
pub(super) type Picture = (Handle, Option<(u32, u32)>);

/// What `bytes` is, ready to draw.
pub(super) fn picture(bytes: Vec<u8>) -> Picture {
    let size = image::ImageReader::new(std::io::Cursor::new(&bytes))
        .with_guessed_format()
        .ok()
        .and_then(|r| r.into_dimensions().ok());
    (Handle::from_bytes(bytes), size)
}

pub(super) struct Images {
    dir: PathBuf,
    ready: HashMap<String, Picture>,
    failed: HashSet<String>,
    loading: HashSet<String>,
    /// Asked for while drawing, not fetched yet.
    wanted: RefCell<HashSet<String>>,
    /// What's drawn in place of AniList's covers (18+ ones, uncensored).
    pub(super) swaps: Swaps,
    /// The last few softened, to be behind things ([`Images::lit`]).
    soft: RefCell<Vec<(String, Option<Lit>)>>,
}

impl Images {
    pub(super) fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            ready: HashMap::new(),
            failed: HashSet::new(),
            loading: HashSet::new(),
            wanted: RefCell::new(HashSet::new()),
            swaps: Swaps::default(),
            soft: RefCell::default(),
        }
    }

    /// The image, if it's here; otherwise it's fetched soon. A cover that's
    /// drawn as another is itself until that one's here, and if it can't be
    /// had.
    pub(super) fn get(&self, url: Option<&str>) -> Option<Handle> {
        let url = url.filter(|u| !u.is_empty())?;
        let shown = self.swaps.of(url);
        if shown != url && !self.failed.contains(shown) {
            return self
                .plain(shown)
                .or_else(|| self.ready.get(url).map(|(h, _)| h.clone()));
        }
        self.plain(url)
    }

    /// The image at `url` itself.
    fn plain(&self, url: &str) -> Option<Handle> {
        if let Some((h, _)) = self.ready.get(url) {
            return Some(h.clone());
        }
        if !self.failed.contains(url) && !self.loading.contains(url) {
            self.wanted.borrow_mut().insert(url.to_owned());
        }
        None
    }

    /// The image softened, for a page to be lit by; until it's here, the
    /// one before it.
    pub(super) fn lit(&self, url: Option<&str>) -> Option<Lit> {
        let mut soft = self.soft.borrow_mut();
        let last = |soft: &Vec<(String, Option<Lit>)>| soft.iter().rev().find_map(|s| s.1.clone());
        let Some(url) = url.filter(|u| !u.is_empty()) else {
            return last(&soft);
        };
        // (By the cover it's drawn as: softened anew once that's known.)
        let shown = self.swaps.of(url);
        let url = if self.failed.contains(shown) {
            url
        } else {
            shown
        };
        if let Some((_, l)) = soft.iter().find(|(u, _)| u == url) {
            return l.clone().or_else(|| last(&soft));
        }
        let Some(Handle::Bytes(_, bytes)) = self.plain(url) else {
            return last(&soft);
        };
        if soft.len() >= 6 {
            soft.remove(0);
        }
        soft.push((url.to_owned(), soften(&bytes)));
        last(&soft)
    }

    /// It couldn't be fetched (or read).
    pub(super) fn failed(&self, url: &str) -> bool {
        self.failed.contains(url)
    }

    /// Fetch what pages asked for.
    pub(super) fn fetch(&mut self, http: &reqwest::Client) -> Task<Message> {
        let wanted: Vec<String> = self.wanted.borrow_mut().drain().collect();
        let tasks = wanted.into_iter().filter_map(|url| {
            if !self.loading.insert(url.clone()) {
                return None;
            }
            let (http, file) = (http.clone(), self.dir.join(file_name(&url)));
            Some(Task::perform(
                {
                    let url = url.clone();
                    async move { load(&http, &url, &file).await }
                },
                move |bytes| Message::Image(url.clone(), bytes.map(picture)),
            ))
        });
        Task::batch(tasks)
    }

    /// What pages asked for, with where each is kept (tests fetch them
    /// themselves: the harness doesn't run tasks).
    #[cfg(test)]
    pub(super) fn take_wanted(&mut self) -> Vec<(String, PathBuf)> {
        let wanted: Vec<String> = self.wanted.borrow_mut().drain().collect();
        wanted
            .into_iter()
            .map(|url| {
                let file = self.dir.join(file_name(&url));
                (url, file)
            })
            .collect()
    }

    /// An image with its size (asked for like `get`): to lay it out at
    /// the right size before it's decoded.
    pub(super) fn get_sized(&self, url: &str) -> Option<Picture> {
        let found = self.ready.get(url).cloned();
        if found.is_none() {
            let _ = self.plain(url);
        }
        found
    }

    pub(super) fn loaded(&mut self, url: String, handle: Option<Picture>) {
        self.loading.remove(&url);
        match handle {
            Some(h) => {
                self.ready.insert(url, h);
            }
            None => {
                self.failed.insert(url);
            }
        }
    }
}

/// A picture out of focus: a little, and a lot (with its colors stronger,
/// as they are through frosted glass). Small, as there's nothing sharp in
/// them.
fn soften(bytes: &[u8]) -> Option<Lit> {
    let whole = image::load_from_memory(bytes).ok()?.into_rgb8();
    let ratio = whole.width() as f32 / whole.height() as f32;
    let small = |longest: u32, blur: f32, vivid: f32| {
        let part = longest as f32 / whole.width().max(whole.height()) as f32;
        let side = |n: u32| ((n as f32 * part) as u32).max(2);
        let img = image::imageops::thumbnail(&whole, side(whole.width()), side(whole.height()));
        let img = image::imageops::blur(&img, blur);
        let (w, h) = img.dimensions();
        let rgba = img
            .pixels()
            .flat_map(|p| {
                let [r, g, b] = p.0.map(f32::from);
                let gray = 0.3 * r + 0.59 * g + 0.11 * b;
                let push = |c: f32| (gray + (c - gray) * vivid).clamp(0.0, 255.0) as u8;
                [push(r), push(g), push(b), 255]
            })
            .collect::<Vec<u8>>();
        Handle::from_rgba(w, h, rgba)
    };
    Some(Lit {
        soft: small(420, 2.2, 1.15),
        frost: small(120, 5.0, 1.5),
        ratio,
    })
}

/// From the disk copy, else the web (and kept).
pub(super) async fn load(http: &reqwest::Client, url: &str, file: &Path) -> Option<Vec<u8>> {
    if let Ok(bytes) = tokio::fs::read(file).await {
        return Some(bytes);
    }
    let bytes = async {
        let resp = http.get(url).send().await?.error_for_status()?;
        resp.bytes().await
    }
    .await
    .map_err(|e| tracing::debug!("couldn't fetch {url}: {e}"))
    .ok()?;
    if let Some(dir) = file.parent() {
        let _ = tokio::fs::create_dir_all(dir).await;
    }
    let _ = tokio::fs::write(file, &bytes).await;
    Some(bytes.to_vec())
}

/// A stable name for a URL's copy (FNV-1a).
fn file_name(url: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in url.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{h:016x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A cover drawn as another: itself until that one's here, and if it
    /// can't be had; nothing but the other asked for otherwise.
    #[test]
    fn draws_covers_as_others() {
        use crate::covers::Key;
        let own = "https://s4.anilist.co/file/anilistcdn/media/anime/cover/large/bx101-a.jpg";
        let full = "https://covers.example/lamp.png";
        let other = "https://covers.example/tide.png";
        let id = |h: Option<Handle>| h.map(|h| h.id());
        let (a, b) = (
            picture(b"censored".to_vec()),
            picture(b"uncensored".to_vec()),
        );
        let mut images = Images::new(PathBuf::new());
        let wanted = |images: &Images| {
            let mut w: Vec<String> = images.wanted.borrow_mut().drain().collect();
            w.sort();
            w
        };
        assert!(images.get(Some(own)).is_none());
        assert_eq!(wanted(&images), [own]);
        images.loaded(own.into(), Some(a.clone()));

        let key = Key {
            book: false,
            id: 101,
        };
        images.swaps = Swaps::new(HashMap::from([(key, full.to_owned())]));
        assert_eq!(id(images.get(Some(own))), Some(a.0.id()), "until it's here");
        assert!(images.get(Some(other)).is_none());
        assert_eq!(wanted(&images), [full, other]);
        images.loaded(full.into(), Some(b.clone()));
        assert_eq!(id(images.get(Some(own))), Some(b.0.id()));

        // Turned off: as it was.
        let on = std::mem::take(&mut images.swaps);
        assert_eq!(id(images.get(Some(own))), Some(a.0.id()));

        // The other can't be had.
        let mut images = Images::new(PathBuf::new());
        images.swaps = on;
        assert!(images.get(Some(own)).is_none());
        assert_eq!(wanted(&images), [full]);
        images.loaded(full.into(), None);
        assert!(images.get(Some(own)).is_none());
        assert_eq!(wanted(&images), [own]);
    }

    #[test]
    fn names_are_stable() {
        assert_eq!(
            super::file_name("https://a/b.jpg"),
            super::file_name("https://a/b.jpg")
        );
        assert_ne!(
            super::file_name("https://a/b.jpg"),
            super::file_name("https://a/c.jpg")
        );
        assert_eq!(super::file_name("").len(), 16);
    }
}
