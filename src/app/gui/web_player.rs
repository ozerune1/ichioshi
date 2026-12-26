//! An episode from a site that plays it only in its own player (YouTube's
//! channels): that player's page, served here (see `crate::ddl::proxy`),
//! in a window of the system's web view (`ichioshi-web`, the sign-in
//! window's program), while how far it got is kept as the app's own
//! player's is.

use std::io::BufRead;
use std::path::Path;
use std::process::{Child, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::ddl::youtube::{Said, error_text};

/// What the window's said, as it comes (threads read it).
#[derive(Default)]
struct Heard {
    said: Said,
    /// Links from the player to open in your browser (the video's page
    /// on YouTube, an ad's site).
    open: Vec<String>,
    /// Its last complaint (why it couldn't start).
    why: String,
    /// Its output and its complaints that have ended (both: it's closed).
    ended: u8,
}

/// The player's window, open.
pub(super) struct WebPlayer {
    pub series: u64,
    /// None: a trailer (how far it got isn't kept).
    pub episode: Option<u32>,
    child: Child,
    heard: Arc<Mutex<Heard>>,
    /// What was saved last (position, done), and when.
    saved: (f64, bool, Instant),
    /// Its error's been said; its end.
    told: bool,
    told_end: bool,
}

/// What's happened since it was last asked.
#[derive(Debug, Default, PartialEq)]
pub(super) struct News {
    /// How far it got, to keep: position, duration, done.
    pub progress: Option<(f64, f64, bool)>,
    pub error: Option<String>,
    pub open: Vec<String>,
    /// It's just reached the end.
    pub ended: bool,
    pub closed: bool,
}

/// A line from the window: a link for the browser, or the page's word.
fn hear(h: &mut Heard, line: &str) {
    let v: serde_json::Value = serde_json::from_str(line.trim()).unwrap_or_default();
    match v["open"].as_str() {
        Some(url) if url.starts_with("https://") || url.starts_with("http://") => {
            h.open.push(url.to_owned());
        }
        Some(_) => {}
        None => h.said.take(line),
    }
}

impl WebPlayer {
    /// Opens `page` (starting `start` seconds in) in its window
    /// (`program`: ichioshi-web), titled `title`.
    pub fn open(
        program: &Path,
        page: &str,
        title: &str,
        start: f64,
        series: u64,
        episode: Option<u32>,
    ) -> Result<Self, String> {
        let url = format!("{page}?start={}", start.max(0.0).floor() as u64);
        let engine = crate::web_sign_in::engine(program);
        let mut command = crate::web_sign_in::window_command(program, &engine, &[])
            .map_err(|e| format!("{e:#}"))?;
        command
            .arg(title)
            .arg(&url)
            .arg("play")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        // (Its own window only: no console beside it.)
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000);
        }
        let mut child = command
            .spawn()
            .map_err(|e| format!("the window didn't open: {e}"))?;
        let heard = Arc::new(Mutex::new(Heard::default()));
        let err = child.stderr.take();
        let h = heard.clone();
        std::thread::spawn(move || {
            if let Some(err) = err {
                for line in std::io::BufReader::new(err).lines() {
                    let Ok(line) = line else { break };
                    if !line.trim().is_empty() {
                        h.lock().unwrap().why = line.trim().to_owned();
                    }
                }
            }
            h.lock().unwrap().ended += 1;
        });
        let out = child.stdout.take();
        let h = heard.clone();
        std::thread::spawn(move || {
            if let Some(out) = out {
                for line in std::io::BufReader::new(out).lines() {
                    let Ok(line) = line else { break };
                    hear(&mut h.lock().unwrap(), &line);
                }
            }
            h.lock().unwrap().ended += 1;
        });
        Ok(Self {
            series,
            episode,
            child,
            heard,
            saved: (start, false, Instant::now()),
            told: false,
            told_end: false,
        })
    }

    /// How far it got, as it's closed here: position, duration, done (none
    /// if that's kept already).
    pub fn last_progress(&self) -> Option<(f64, f64, bool)> {
        let said = self.heard.lock().unwrap().said.clone();
        let done = said.ended || said.position >= said.duration * 0.9;
        let (pos, was_done, _) = self.saved;
        (said.duration > 0.0 && ((said.position - pos).abs() >= 1.0 || (done && !was_done)))
            .then_some((said.position, said.duration, done || was_done))
    }

    /// What's happened: how far it got (every fifteen seconds while it
    /// plays, as it ends, and as it's closed), its error (once), links to
    /// open, its end (once); whether it's closed (and why, if it couldn't
    /// start).
    pub fn poll(&mut self) -> News {
        let (said, open, closed, why) = {
            let mut h = self.heard.lock().unwrap();
            (
                h.said.clone(),
                std::mem::take(&mut h.open),
                h.ended >= 2,
                h.why.clone(),
            )
        };
        let mut news = News {
            open,
            closed,
            ..Default::default()
        };
        if let Some(code) = said.error
            && !std::mem::replace(&mut self.told, true)
        {
            news.error = Some(error_text(code).to_owned());
        }
        if said.ended && !self.told_end {
            self.told_end = true;
            news.ended = true;
        }
        if said.duration > 0.0 {
            let done = said.ended || said.position >= said.duration * 0.9;
            let (pos, was_done, at) = self.saved;
            let moved = (said.position - pos).abs() >= 1.0;
            if (done && !was_done) || (moved && (closed || at.elapsed() >= Duration::from_secs(15)))
            {
                news.progress = Some((said.position, said.duration, done));
                self.saved = (said.position, done || was_done, Instant::now());
            }
        }
        // (Its output's ended: it's gone, or going.)
        if closed
            && news.error.is_none()
            && let Ok(status) = self.child.wait()
            && !status.success()
        {
            let mut e = if why.is_empty() {
                "The YouTube window closed unexpectedly".to_owned()
            } else {
                format!("The YouTube window couldn't open: {why}")
            };
            if cfg!(target_os = "linux") {
                e.push_str(
                    " (it needs WebKitGTK 4.1; install webkit2gtk-4.1 with your package manager)",
                );
            }
            news.error = Some(e);
        }
        news
    }
}

impl Drop for WebPlayer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hears_the_window() {
        let mut h = Heard::default();
        hear(&mut h, r#"{"ready":true}"#);
        hear(&mut h, r#"{"position":30.5,"duration":1440,"state":1}"#);
        hear(
            &mut h,
            r#"{"open":"https://www.youtube.com/watch?v=aaaaaaaaa01"}"#,
        );
        hear(&mut h, r#"{"open":"file:///etc/passwd"}"#);
        hear(&mut h, r#"{"error":150}"#);
        assert_eq!((h.said.position, h.said.duration), (30.5, 1440.0));
        assert_eq!(h.said.error, Some(150));
        assert_eq!(h.open, ["https://www.youtube.com/watch?v=aaaaaaaaa01"]);
    }

    /// What a window says until it's closed (each poll's news).
    fn followed(w: &mut WebPlayer) -> Vec<News> {
        let mut all = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let news = w.poll();
            let closed = news.closed;
            all.push(news);
            if closed {
                return all;
            }
            assert!(Instant::now() < deadline, "it never closed");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// The window stood in for by a script (sh runs it: it's the "title"):
    /// its page's address with where it starts, what the page says heard,
    /// how far it got kept (at its end, done), its error said once, its
    /// end once; a window that couldn't start says why.
    #[cfg(unix)]
    #[test]
    fn follows_the_window_to_its_end() {
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("window.sh");
        std::fs::write(
            &script,
            concat!(
                "[ \"$2\" = play ] || exit 3\n",
                "echo '{\"ready\":true}'\n",
                "echo '{\"position\":95.5,\"duration\":1440,\"state\":1}'\n",
                "echo \"{\\\"open\\\":\\\"$1\\\"}\"\n",
                "echo '{\"error\":150}'\n",
                "echo '{\"position\":1440,\"duration\":1440,\"state\":0}'\n",
            ),
        )
        .unwrap();
        let page = "http://127.0.0.1:9/t/player.html";
        let sh = Path::new("/bin/sh");
        let title = script.to_str().unwrap();
        let mut w = WebPlayer::open(sh, page, title, 95.9, 9, Some(3)).unwrap();
        let all = followed(&mut w);
        let progress: Vec<(f64, f64, bool)> = all.iter().filter_map(|n| n.progress).collect();
        assert_eq!(progress.last(), Some(&(1440.0, 1440.0, true)), "{all:?}");
        let errors: Vec<String> = all.iter().filter_map(|n| n.error.clone()).collect();
        assert_eq!(errors, [error_text(150)]);
        let opened: Vec<String> = all.iter().flat_map(|n| n.open.clone()).collect();
        assert_eq!(opened, [format!("{page}?start=95")]);
        assert_eq!(all.iter().filter(|n| n.ended).count(), 1);

        let broken = dir.path().join("broken.sh");
        std::fs::write(&broken, "echo 'no display to show it on' >&2\nexit 1\n").unwrap();
        let title = broken.to_str().unwrap();
        let mut w = WebPlayer::open(sh, page, title, 0.0, 9, Some(3)).unwrap();
        let all = followed(&mut w);
        let errors: Vec<String> = all.iter().filter_map(|n| n.error.clone()).collect();
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert!(
            errors[0].starts_with("The YouTube window couldn't open: no display to show it on"),
            "{errors:?}"
        );
        assert!(all.iter().all(|n| n.progress.is_none()));
    }
}
