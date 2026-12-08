//! yt-dlp (its own standalone builds; The Unlicense): what gets an anime's
//! trailer (a YouTube or Dailymotion video) for Ichioshi's own player.
//!
//! It comes with Ichioshi, beside its program (`ichioshi-yt-dlp`: the
//! packages carry it, `scripts/fetch-yt-dlp.sh`). YouTube changes, and
//! yt-dlp with it, so once a day (when a trailer's got) its latest release
//! is looked at: a newer build is got into the app's tools folder, checked
//! against the release's SHA2-256SUMS, and used from then on (and let go of
//! once what came with the app is the latest again). Nobody's asked: it's
//! part of the app. A build of the app without it (`cargo run`) gets one
//! the same way the first time.
//!
//! It runs twice: what the video has (`-J`, its formats), then the formats
//! picked here (`--load-info-json`: the site isn't asked again). Picked: the
//! best H.264 picture up to 1080p and its AAC sound, as two files (joined
//! afterwards, `crate::fmp4`: there's no ffmpeg here), or else one file
//! with both.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};

/// Where its builds are.
pub const RELEASES: &str = "https://github.com/yt-dlp/yt-dlp/releases/latest/download";
/// How often its latest release is looked at.
pub const FRESH: Duration = Duration::from_secs(24 * 3600);
/// How long it may take to say what a video has, and to get it.
const LOOK: Duration = Duration::from_secs(120);
const GET: Duration = Duration::from_secs(15 * 60);

/// Its standalone build for this computer ("yt-dlp_linux"): none where
/// there's none (phones).
pub fn build() -> Option<&'static str> {
    build_for(std::env::consts::OS, std::env::consts::ARCH)
}

fn build_for(os: &str, arch: &str) -> Option<&'static str> {
    Some(match (os, arch) {
        ("linux", "x86_64") => "yt-dlp_linux",
        ("linux", "aarch64") => "yt-dlp_linux_aarch64",
        ("windows", "x86_64") => "yt-dlp.exe",
        ("windows", "aarch64") => "yt-dlp_arm64.exe",
        ("windows", "x86") => "yt-dlp_x86.exe",
        ("macos", _) => "yt-dlp_macos",
        _ => return None,
    })
}

fn program_name() -> &'static str {
    if cfg!(windows) {
        "yt-dlp.exe"
    } else {
        "yt-dlp"
    }
}

/// Its name beside Ichioshi's program (one of its own: a yt-dlp installed
/// apart is never in its way).
pub const BUNDLED: &str = if cfg!(windows) {
    "ichioshi-yt-dlp.exe"
} else {
    "ichioshi-yt-dlp"
};

/// The one that came with Ichioshi, beside its program (none in tests).
pub fn bundled() -> Option<PathBuf> {
    if cfg!(test) {
        return None;
    }
    let exe = std::env::current_exe().ok()?;
    let p = exe.parent()?.join(BUNDLED);
    p.is_file().then_some(p)
}

/// A newer one than came with the app, in `tools`.
pub fn ours(tools: &Path) -> PathBuf {
    tools.join(program_name())
}

/// Touched whenever its latest release has been looked at.
fn checked_file(tools: &Path) -> PathBuf {
    tools.join("yt-dlp.checked")
}

/// The yt-dlp to run: the newer one got, else the one that came with the
/// app.
pub fn find(tools: &Path) -> Option<PathBuf> {
    find_in(tools, bundled())
}

fn find_in(tools: &Path, bundled: Option<PathBuf>) -> Option<PathBuf> {
    let own = ours(tools);
    if own.is_file() { Some(own) } else { bundled }
}

/// Whether its latest release is due a look (a day since the last).
fn due(tools: &Path) -> bool {
    std::fs::metadata(checked_file(tools))
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok())
        .is_none_or(|age| age >= FRESH)
}

/// The yt-dlp to run, its latest release looked at first if that's due
/// (got first if there's none: a build of the app without it). Without
/// yt-dlp's releases (offline), the one here does.
pub async fn ready(http: &reqwest::Client, tools: &Path) -> Result<PathBuf> {
    // (One at a time: two trailers got at once don't both update it.)
    static ONE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _one = ONE.lock().await;
    let found = find(tools);
    if let Some(exe) = &found
        && !due(tools)
    {
        return Ok(exe.clone());
    }
    match install(http, tools).await {
        Ok(exe) => Ok(exe),
        Err(e) => match found {
            Some(exe) => {
                tracing::warn!("yt-dlp's latest wasn't looked at: {e:#}");
                Ok(exe)
            }
            None => Err(e.context("couldn't get yt-dlp")),
        },
    }
}

/// The latest build for this computer: the one that came with the app if
/// that's it, else ours in `tools` (downloaded unless it's it already,
/// checked against its release's SHA2-256SUMS).
pub async fn install(http: &reqwest::Client, tools: &Path) -> Result<PathBuf> {
    install_with(http, tools, bundled()).await
}

async fn install_with(
    http: &reqwest::Client,
    tools: &Path,
    bundled: Option<PathBuf>,
) -> Result<PathBuf> {
    let Some(build) = build() else {
        bail!("yt-dlp has no build for this computer");
    };
    let base = base();
    let sums = http
        .get(format!("{base}/SHA2-256SUMS"))
        .timeout(Duration::from_secs(60))
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .context("couldn't reach yt-dlp's releases")?
        .text()
        .await?;
    let want = listed_sum(&sums, build)
        .with_context(|| format!("yt-dlp's latest release doesn't list {build}"))?;
    let own = ours(tools);
    tokio::fs::create_dir_all(tools).await?;
    let (have, came) = {
        let own = own.clone();
        tokio::task::spawn_blocking(move || {
            let came = bundled.and_then(|b| Some((crate::update::sha256(&b).ok()?, b)));
            (crate::update::sha256(&own).ok(), came)
        })
        .await?
    };
    let exe = match came {
        // What came with the app is the latest: ours isn't needed.
        Some((sum, b)) if sum == want => {
            let _ = tokio::fs::remove_file(&own).await;
            b
        }
        _ if have.as_deref() == Some(want.as_str()) => own,
        _ => {
            let bytes = http
                .get(format!("{base}/{build}"))
                .timeout(Duration::from_secs(15 * 60))
                .send()
                .await
                .and_then(reqwest::Response::error_for_status)
                .context("couldn't download yt-dlp")?
                .bytes()
                .await
                .context("couldn't download yt-dlp")?;
            if hex(ring::digest::digest(&ring::digest::SHA256, &bytes).as_ref()) != want {
                bail!("yt-dlp's download doesn't match its release's checksum");
            }
            let new = tools.join(format!("{}.new", program_name()));
            tokio::fs::write(&new, &bytes).await?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                tokio::fs::set_permissions(&new, std::fs::Permissions::from_mode(0o755)).await?;
            }
            tokio::fs::rename(&new, &own)
                .await
                .context("couldn't put yt-dlp in place")?;
            own
        }
    };
    tokio::fs::write(checked_file(tools), b"").await?;
    Ok(exe)
}

/// A file's checksum in SHA2-256SUMS ("<hex>  <name>" lines).
fn listed_sum(sums: &str, name: &str) -> Option<String> {
    sums.lines().find_map(|l| {
        let mut parts = l.split_whitespace();
        let sum = parts.next()?;
        let file = parts.next()?.trim_start_matches('*');
        (file == name && sum.len() == 64 && sum.chars().all(|c| c.is_ascii_hexdigit()))
            .then(|| sum.to_ascii_lowercase())
    })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// What's got of a video, by its formats (as `-J` gives them): its
/// picture and its sound apart (picture first), or both in one.
pub fn pick(info: &Value) -> Option<Vec<String>> {
    let formats = info["formats"].as_array()?;
    let s = |f: &Value, k: &str| f[k].as_str().unwrap_or("").to_owned();
    let num = |f: &Value, k: &str| f[k].as_f64().unwrap_or(0.0);
    let usable = |f: &&Value| {
        let id = s(f, "format_id");
        !id.is_empty()
            && id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    };
    let plain = |f: &Value| matches!(s(f, "protocol").as_str(), "https" | "http");
    let height = |f: &Value| num(f, "height");
    let by = |a: (f64, f64, f64), b: (f64, f64, f64)| {
        a.partial_cmp(&b).unwrap_or(std::cmp::Ordering::Equal)
    };
    // The picture alone: H.264 in MP4, up to 1080p, the tallest.
    let video = formats
        .iter()
        .filter(usable)
        .filter(|f| {
            plain(f)
                && s(f, "ext") == "mp4"
                && s(f, "vcodec").starts_with("avc1")
                && s(f, "acodec") == "none"
                && (1.0..=1080.0).contains(&height(f))
        })
        .max_by(|a, b| {
            by(
                (height(a), num(a, "tbr"), 0.0),
                (height(b), num(b, "tbr"), 0.0),
            )
        });
    // Its sound: AAC in MP4, the original language's (not a dub, and not
    // made quieter), the best.
    let audio = formats
        .iter()
        .filter(usable)
        .filter(|f| {
            plain(f)
                && s(f, "ext") == "m4a"
                && s(f, "vcodec") == "none"
                && !matches!(s(f, "acodec").as_str(), "" | "none")
        })
        .max_by(|a, b| {
            let key = |f: &Value| {
                (
                    f["language_preference"].as_f64().unwrap_or(-1.0),
                    if s(f, "format_id").contains("drc") {
                        0.0
                    } else {
                        1.0
                    },
                    num(f, "abr").max(num(f, "tbr")),
                )
            };
            by(key(a), key(b))
        });
    if let (Some(v), Some(a)) = (video, audio) {
        return Some(vec![s(v, "format_id"), s(a, "format_id")]);
    }
    // Both in one: the tallest MP4 up to 1080p.
    formats
        .iter()
        .filter(usable)
        .filter(|f| {
            s(f, "ext") == "mp4"
                && s(f, "vcodec") != "none"
                && s(f, "acodec") != "none"
                && height(f) <= 1080.0
        })
        .max_by(|a, b| {
            by(
                (height(a), num(a, "tbr"), 0.0),
                (height(b), num(b, "tbr"), 0.0),
            )
        })
        .map(|f| vec![s(f, "format_id")])
}

/// What a progress line says (as `--progress-template` writes it): the
/// format, and how much of it is here.
fn progress_line(line: &str) -> Option<(String, f64)> {
    let mut parts = line.strip_prefix("ichioshi-progress ")?.split_whitespace();
    let id = parts.next()?.to_owned();
    let done: f64 = parts.next()?.parse().ok()?;
    let total: f64 = parts.next()?.parse().ok()?;
    (total > 0.0).then(|| (id, (done / total).clamp(0.0, 1.0)))
}

fn command(exe: &Path) -> tokio::process::Command {
    let mut c = tokio::process::Command::new(exe);
    c.arg("--ignore-config")
        .env("PYTHONUTF8", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(windows)]
    c.creation_flags(0x0800_0000);
    c
}

/// What it said went wrong: its last "ERROR:" line, or else its last line.
fn complaint(stderr: &str, status: std::process::ExitStatus) -> String {
    let lines: Vec<&str> = stderr
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    lines
        .iter()
        .rev()
        .find_map(|l| l.strip_prefix("ERROR:"))
        .or(lines.last().copied())
        .map(|l| l.trim().to_owned())
        .unwrap_or_else(|| format!("yt-dlp stopped ({status})"))
}

/// Everything it writes to stderr, read while it runs (kept short).
fn read_stderr(child: &mut tokio::process::Child) -> tokio::task::JoinHandle<String> {
    let mut err = child.stderr.take();
    tokio::spawn(async move {
        let mut bytes = Vec::new();
        if let Some(e) = &mut err {
            let _ = e.read_to_end(&mut bytes).await;
        }
        let text = String::from_utf8_lossy(&bytes).into_owned();
        let keep = text.len().saturating_sub(16 * 1024);
        text[text.ceil_char_boundary(keep)..].to_owned()
    })
}

/// The video at `url` got into `dir` by yt-dlp (`exe`): its files, picture
/// first. `progress` hears how much is here (0 to 1).
pub async fn download(
    exe: &Path,
    url: &str,
    dir: &Path,
    progress: impl Fn(f32) + Send + Sync,
) -> Result<Vec<PathBuf>> {
    tokio::fs::create_dir_all(dir).await?;
    // What it has.
    let mut child = command(exe)
        .args(["--no-playlist", "--dump-single-json", "--"])
        .arg(url)
        .spawn()
        .context("couldn't start yt-dlp")?;
    let stderr = read_stderr(&mut child);
    let mut json = Vec::new();
    let looked = tokio::time::timeout(LOOK, async {
        if let Some(out) = &mut child.stdout {
            out.read_to_end(&mut json).await?;
        }
        child.wait().await
    })
    .await
    .context("yt-dlp took too long to find the video")??;
    let said = stderr.await.unwrap_or_default();
    if !looked.success() {
        bail!("{}", complaint(&said, looked));
    }
    let info: Value = serde_json::from_slice(&json).context("yt-dlp's answer")?;
    let Some(ids) = pick(&info) else {
        bail!("it has no video that can play here");
    };
    // How big each is (to say how far along it all is).
    let sizes: Vec<f64> = ids
        .iter()
        .map(|id| {
            info["formats"]
                .as_array()
                .and_then(|fs| fs.iter().find(|f| f["format_id"].as_str() == Some(id)))
                .and_then(|f| f["filesize"].as_f64().or(f["filesize_approx"].as_f64()))
                .filter(|s| *s > 0.0)
                .unwrap_or(1.0)
        })
        .collect();
    let all: f64 = sizes.iter().sum();
    let info_file = dir.join("info.json");
    tokio::fs::write(&info_file, &json).await?;
    // Got.
    let mut child = command(exe)
        .args([
            "--no-playlist",
            "--newline",
            "--no-mtime",
            "--load-info-json",
        ])
        .arg(&info_file)
        .arg("-f")
        .arg(ids.join(","))
        .arg("-P")
        .arg(dir)
        .args([
            "-o",
            "%(format_id)s.%(ext)s",
            "--progress-template",
            "download:ichioshi-progress %(info.format_id)s %(progress.downloaded_bytes)s \
             %(progress.total_bytes,progress.total_bytes_estimate)s",
        ])
        .spawn()
        .context("couldn't start yt-dlp")?;
    let stderr = read_stderr(&mut child);
    let got = tokio::time::timeout(GET, async {
        if let Some(out) = child.stdout.take() {
            let mut lines = BufReader::new(out).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if let Some((id, fraction)) = progress_line(&line)
                    && let Some(i) = ids.iter().position(|x| *x == id)
                {
                    let before: f64 = sizes[..i].iter().sum();
                    progress(((before + sizes[i] * fraction) / all) as f32);
                }
            }
        }
        child.wait().await
    })
    .await
    .context("yt-dlp took too long to get the video")??;
    let said = stderr.await.unwrap_or_default();
    if !got.success() {
        bail!("{}", complaint(&said, got));
    }
    let _ = tokio::fs::remove_file(&info_file).await;
    // Its files ("137.mp4", "140.m4a"), in the order asked for.
    let mut files = Vec::new();
    let mut entries = tokio::fs::read_dir(dir).await?;
    let mut found = Vec::new();
    while let Some(e) = entries.next_entry().await? {
        found.push(e.path());
    }
    for id in &ids {
        let file = found.iter().find(|p| {
            p.file_stem().is_some_and(|s| s == id.as_str())
                && p.extension()
                    .is_some_and(|x| !matches!(x.to_str(), Some("part" | "ytdl" | "json" | "temp")))
        });
        match file {
            Some(f) => files.push(f.clone()),
            None => bail!("yt-dlp didn't leave the video's file"),
        }
    }
    Ok(files)
}

/// yt-dlp's builds' address, at the stand-in in tests.
fn base() -> String {
    #[cfg(test)]
    if let Some(b) = BASE.lock().unwrap().clone() {
        return b;
    }
    RELEASES.to_owned()
}

#[cfg(test)]
pub(crate) static BASE: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn its_build_for_each_computer() {
        assert_eq!(build_for("linux", "x86_64"), Some("yt-dlp_linux"));
        assert_eq!(build_for("linux", "aarch64"), Some("yt-dlp_linux_aarch64"));
        assert_eq!(build_for("windows", "x86_64"), Some("yt-dlp.exe"));
        assert_eq!(build_for("windows", "aarch64"), Some("yt-dlp_arm64.exe"));
        assert_eq!(build_for("macos", "aarch64"), Some("yt-dlp_macos"));
        assert_eq!(build_for("android", "aarch64"), None);
        assert_eq!(build_for("linux", "riscv64"), None);
    }

    #[test]
    fn checksums_read() {
        let a = "a".repeat(64);
        let b = "B".repeat(64);
        let sums = format!("{a}  yt-dlp\n{b}  yt-dlp_linux\nnot a line\n");
        assert_eq!(listed_sum(&sums, "yt-dlp_linux"), Some("b".repeat(64)));
        assert_eq!(listed_sum(&sums, "yt-dlp"), Some(a));
        assert_eq!(listed_sum(&sums, "yt-dlp_macos"), None);
        assert_eq!(listed_sum("xyz  yt-dlp", "yt-dlp"), None);
    }

    #[test]
    fn found_ours_first_else_the_apps() {
        let dir = tempfile::tempdir().unwrap();
        let tools = dir.path().join("tools");
        let came = dir.path().join(BUNDLED);
        assert_eq!(find_in(&tools, None), None);
        assert_eq!(find_in(&tools, Some(came.clone())), Some(came.clone()));
        std::fs::create_dir_all(&tools).unwrap();
        std::fs::write(ours(&tools), "").unwrap();
        assert_eq!(find_in(&tools, Some(came)), Some(ours(&tools)));
        // Never looked at: due; looked at just now: not.
        assert!(due(&tools));
        std::fs::write(checked_file(&tools), "").unwrap();
        assert!(!due(&tools));
    }

    fn format(id: &str, ext: &str, vcodec: &str, acodec: &str, height: Option<u32>) -> Value {
        json!({
            "format_id": id, "ext": ext, "vcodec": vcodec, "acodec": acodec,
            "height": height, "protocol": "https", "tbr": height.unwrap_or(128),
        })
    }

    #[test]
    fn picks_h264_up_to_1080p_and_the_original_sound() {
        let mut formats = vec![
            format("sb0", "mhtml", "none", "none", Some(90)),
            format("18", "mp4", "avc1.42001E", "mp4a.40.2", Some(360)),
            format("136", "mp4", "avc1.4d401f", "none", Some(720)),
            format("137", "mp4", "avc1.640028", "none", Some(1080)),
            format("264", "mp4", "avc1.640032", "none", Some(1440)),
            format("248", "webm", "vp9", "none", Some(1080)),
            format("399", "mp4", "av01.0.08M.08", "none", Some(1080)),
            format("251", "webm", "none", "opus", None),
            format("140-drc", "m4a", "none", "mp4a.40.2", None),
            format("140", "m4a", "none", "mp4a.40.2", None),
        ];
        let mut dub = format("140-1", "m4a", "none", "mp4a.40.2", None);
        dub["language_preference"] = json!(-1);
        dub["abr"] = json!(256);
        formats.push(dub);
        formats[9]["language_preference"] = json!(10);
        formats[8]["language_preference"] = json!(10);
        assert_eq!(
            pick(&json!({ "formats": formats })),
            Some(vec!["137".to_owned(), "140".to_owned()])
        );
        // Picture and sound apart only where both are: else one with both.
        let one = json!({ "formats": [
            format("18", "mp4", "avc1.42001E", "mp4a.40.2", Some(360)),
            format("248", "webm", "vp9", "none", Some(1080)),
            format("140", "m4a", "none", "mp4a.40.2", None),
        ]});
        assert_eq!(pick(&one), Some(vec!["18".to_owned()]));
        // (Dailymotion's: HLS, both in one.)
        let mut hls = vec![
            format("hls-380", "mp4", "avc1", "mp4a", Some(380)),
            format("hls-720", "mp4", "avc1", "mp4a", Some(720)),
            format("hls-1080", "mp4", "avc1", "mp4a", Some(1080)),
            format("hls-2160", "mp4", "avc1", "mp4a", Some(2160)),
        ];
        for f in &mut hls {
            f["protocol"] = json!("m3u8_native");
        }
        assert_eq!(
            pick(&json!({ "formats": hls })),
            Some(vec!["hls-1080".to_owned()])
        );
        assert_eq!(pick(&json!({ "formats": [] })), None);
        // Nothing that isn't a plain format ID is passed on.
        let odd = json!({ "formats": [format("18 --exec x", "mp4", "avc1", "mp4a", Some(360))] });
        assert_eq!(pick(&odd), None);
    }

    #[test]
    fn progress_lines_read() {
        assert_eq!(
            progress_line("ichioshi-progress 137 512 1024"),
            Some(("137".into(), 0.5))
        );
        assert_eq!(
            progress_line("ichioshi-progress 140 2048.0 1024.0"),
            Some(("140".into(), 1.0))
        );
        assert_eq!(progress_line("ichioshi-progress 140 512 NA"), None);
        assert_eq!(progress_line("[download] Destination: 137.mp4"), None);
    }

    /// A stand-in for yt-dlp: says what the video has (`-J`), then leaves
    /// the formats asked for (`-f a,b`) in the folder (`-P`), saying how
    /// far it got; a video called "gone" isn't there.
    #[cfg(unix)]
    pub(crate) fn stand_in(dir: &Path, files: &Path) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let exe = dir.join("yt-dlp");
        std::fs::write(
            &exe,
            r#"#!/bin/sh
FILES='FILES_HERE'
for a in "$@"; do last="$a"; done
case " $* " in
  *" --dump-single-json "*)
    case "$last" in *gone*) echo "ERROR: [youtube] gone: Video unavailable" >&2; exit 1;; esac
    echo '{"id":"x","formats":[
      {"format_id":"137","ext":"mp4","vcodec":"avc1.640028","acodec":"none","height":1080,"protocol":"https","filesize":300},
      {"format_id":"140","ext":"m4a","vcodec":"none","acodec":"mp4a.40.2","protocol":"https","filesize":100}]}'
    exit 0;;
esac
fmt=""; out=""
while [ $# -gt 0 ]; do
  case "$1" in -f) fmt="$2"; shift;; -P) out="$2"; shift;; esac
  shift
done
for id in $(echo "$fmt" | tr ',' ' '); do
  ext=mp4; [ "$id" = 140 ] && ext=m4a
  echo "ichioshi-progress $id 50 100"
  cp "$FILES/$id.$ext" "$out/$id.$ext"
  echo "ichioshi-progress $id 100 100"
done
"#
            .replace("FILES_HERE", &files.display().to_string()),
        )
        .unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        exe
    }

    #[cfg(unix)]
    #[test]
    fn downloads_through_it_and_says_how_far() {
        let dir = tempfile::tempdir().unwrap();
        let files = dir.path().join("files");
        std::fs::create_dir_all(&files).unwrap();
        std::fs::write(files.join("137.mp4"), "picture").unwrap();
        std::fs::write(files.join("140.m4a"), "sound").unwrap();
        let exe = stand_in(dir.path(), &files);
        let rt = tokio::runtime::Runtime::new().unwrap();
        let out = dir.path().join("out");
        let heard = std::sync::Mutex::new(Vec::new());
        let got = rt
            .block_on(download(
                &exe,
                "https://www.youtube.com/watch?v=x",
                &out,
                |f| heard.lock().unwrap().push(f),
            ))
            .unwrap();
        assert_eq!(got, [out.join("137.mp4"), out.join("140.m4a")]);
        assert_eq!(std::fs::read_to_string(&got[0]).unwrap(), "picture");
        assert!(!out.join("info.json").exists());
        // The picture's three quarters of it all.
        assert_eq!(*heard.lock().unwrap(), [0.375, 0.75, 0.875, 1.0]);
        let gone = rt.block_on(download(
            &exe,
            "https://www.youtube.com/watch?v=gone",
            &out,
            |_| {},
        ));
        assert_eq!(
            gone.unwrap_err().to_string(),
            "[youtube] gone: Video unavailable"
        );
    }

    #[test]
    fn installed_from_its_release_checked() {
        let Some(build) = build() else { return };
        let _net = crate::mock_http::mocked();
        let program = b"#!/bin/sh\necho 2026.12.01\n".to_vec();
        let sum = hex(ring::digest::digest(&ring::digest::SHA256, &program).as_ref());
        let served = std::sync::Arc::new(std::sync::Mutex::new((program.clone(), 0)));
        let rt = tokio::runtime::Runtime::new().unwrap();
        let s = served.clone();
        let base = rt.block_on(crate::mock_http::mock(move |r| {
            let mut s = s.lock().unwrap();
            if r.target.ends_with("/SHA2-256SUMS") {
                let other = "0".repeat(64);
                return crate::mock_http::Resp::binary(
                    200,
                    format!("{other}  yt-dlp.tar.gz\n{sum}  {build}\n").into_bytes(),
                );
            }
            assert!(r.target.ends_with(&format!("/{build}")), "{}", r.target);
            s.1 += 1;
            crate::mock_http::Resp::binary(200, s.0.clone())
        }));
        *BASE.lock().unwrap() = Some(format!("{base}/latest"));
        let dir = tempfile::tempdir().unwrap();
        let tools = dir.path().join("tools");
        let http = reqwest::Client::new();
        let first = rt.block_on(install(&http, &tools));
        // The latest already: not downloaded again.
        let again = rt.block_on(install(&http, &tools));
        // A download that isn't what the release lists: refused.
        served.lock().unwrap().0 = b"something else".to_vec();
        std::fs::write(ours(&tools), "old").unwrap();
        let bad = rt.block_on(install(&http, &tools));
        *BASE.lock().unwrap() = None;
        assert_eq!(first.unwrap(), ours(&tools));
        again.unwrap();
        assert_eq!(served.lock().unwrap().1, 2);
        assert!(bad.unwrap_err().to_string().contains("checksum"));
        assert_eq!(std::fs::read_to_string(ours(&tools)).unwrap(), "old");
        assert!(!due(&tools));
        // What came with the app is the latest: it's used, and ours goes.
        served.lock().unwrap().0 = program.clone();
        let came = dir.path().join(BUNDLED);
        std::fs::write(&came, &program).unwrap();
        *BASE.lock().unwrap() = Some(format!("{base}/latest"));
        let theirs = rt.block_on(install_with(&http, &tools, Some(came.clone())));
        let let_go = !ours(&tools).exists();
        // (Not the latest: ours, got.)
        std::fs::write(&came, "older").unwrap();
        let newer = rt.block_on(install_with(&http, &tools, Some(came.clone())));
        *BASE.lock().unwrap() = None;
        assert_eq!(theirs.unwrap(), came);
        assert!(let_go, "ours let go of");
        assert_eq!(newer.unwrap(), ours(&tools));
        assert_eq!(std::fs::read(ours(&tools)).unwrap(), program);
        assert_eq!(served.lock().unwrap().1, 3);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(ours(&tools))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o111, 0o111);
        }
    }
}
