//! Streams from the direct-download sites played without being saved: a
//! small HTTP server on this computer (127.0.0.1 only) that the player
//! asks, and that asks the site as its own player does (its Referer, a
//! browser's agent). A stream's master playlist is made one choice: the
//! best video and the original audio, no subtitles (they come apart, as
//! files). Each playlist's addresses become its own, and only those it gave
//! out are fetched: it's no open proxy. A playlist whose keys are DRM's
//! isn't passed on (nothing here plays it), and an address is logged
//! without its query (a stream's token may be in it). A part of a file
//! (a playlist's byte range) gets an address of its own, and is asked of
//! the site as that range. A playlist made here (a site's DASH files made
//! HLS: Bilibili TV's) is served as if its site had it. A cookie a stream's
//! site set for it (Niconico's) goes with what's asked of that site's
//! hosts only, and is never logged.
//!
//! It serves a player's page too (YouTube's embedded player, see
//! `youtube`): from here, an address of this device's, the page's embed
//! is sent a Referer, which YouTube's player needs.

use std::collections::{HashMap, VecDeque};
use std::hash::{BuildHasher, Hasher};
use std::ops::Range;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use url::Url;

use crate::hls::m3u8::{self, Playlist, RenditionKind};

/// Streams kept (the oldest let go).
const KEPT: usize = 6;

/// A stream being played: what to send its site, and what's been given
/// out (by number).
struct Entry {
    referer: Option<String>,
    /// A cookie for the stream, and the domain whose hosts it goes to.
    cookie: Option<(String, String)>,
    /// Each address given out, and the bytes of it meant (none: all).
    urls: Vec<Part>,
    numbers: HashMap<Part, usize>,
}

/// An address, and the bytes of it meant (none: all of it).
type Part = (Url, Option<Range<u64>>);

impl Entry {
    /// The number an address goes by (given it, if it's new).
    fn number(&mut self, url: &Url) -> usize {
        self.part(url, None)
    }

    /// The number a part of an address goes by (given it, if it's new).
    fn part(&mut self, url: &Url, range: Option<Range<u64>>) -> usize {
        let part = (url.clone(), range);
        if let Some(n) = self.numbers.get(&part) {
            return *n;
        }
        self.urls.push(part.clone());
        self.numbers.insert(part, self.urls.len() - 1);
        self.urls.len() - 1
    }
}

/// Playlists made here (by the address they're served as if they were
/// at), the oldest let go.
static MADE: Mutex<VecDeque<(String, String)>> = Mutex::new(VecDeque::new());

/// Says that `address` (one no site has, such as `made://…`) is the
/// playlist `text`: served, and read, as if a site had it there.
pub fn make(address: &str, text: String) {
    let mut m = MADE.lock().unwrap();
    m.retain(|(a, _)| a != address);
    m.push_back((address.to_owned(), text));
    while m.len() > KEPT * 4 {
        m.pop_front();
    }
}

/// The playlist made here for `address`, if it's one.
pub(crate) fn made(address: &str) -> Option<String> {
    (MADE.lock().unwrap().iter())
        .find(|(a, _)| a == address)
        .map(|(_, t)| t.clone())
}

/// A byte range as a playlist writes it ("<length>[@<start>]"), where
/// one with no start follows the last part of the same file.
fn byte_range(spec: &str, after: Option<u64>) -> Option<Range<u64>> {
    let spec = spec.trim().trim_matches('"');
    let (len, start) = match spec.split_once('@') {
        Some((l, s)) => (l.trim().parse::<u64>().ok()?, s.trim().parse::<u64>().ok()?),
        None => (spec.parse::<u64>().ok()?, after.unwrap_or(0)),
    };
    (len > 0).then(|| start..start + len)
}

struct Proxy {
    port: u16,
    http: reqwest::Client,
    streams: Mutex<(HashMap<String, Entry>, VecDeque<String>)>,
    /// Players' pages (by token; the oldest let go).
    pages: Mutex<VecDeque<(String, String)>>,
}

static PROXY: tokio::sync::OnceCell<Arc<Proxy>> = tokio::sync::OnceCell::const_new();

/// Cookies streams are to be played with (by their master playlist's
/// address): the domain whose hosts each goes to, and the cookie.
type Cookies = std::collections::VecDeque<(String, String, String)>;
static COOKIES: Mutex<Cookies> = Mutex::new(std::collections::VecDeque::new());

/// Says that `master`, and everything it leads to on `domain`'s hosts, is
/// asked with `cookie` ("name=value": one its site set for this stream,
/// as Niconico's does).
pub fn send_cookie(master: &str, domain: &str, cookie: String) {
    let mut c = COOKIES.lock().unwrap();
    c.retain(|(m, _, _)| m != master);
    c.push_back((
        master.to_owned(),
        domain.trim_start_matches('.').to_ascii_lowercase(),
        cookie,
    ));
    while c.len() > KEPT * 2 {
        c.pop_front();
    }
}

/// The cookie `master` is to be asked with (and the domain it's for).
pub(crate) fn cookie_for(master: &str) -> Option<(String, String)> {
    (COOKIES.lock().unwrap().iter())
        .find(|(m, _, _)| m == master)
        .map(|(_, d, c)| (d.clone(), c.clone()))
}

/// Whether `url` is on `domain` or a host under it.
fn on_domain(url: &Url, domain: &str) -> bool {
    url.host_str()
        .map(str::to_ascii_lowercase)
        .is_some_and(|h| h == domain || h.ends_with(&format!(".{domain}")))
}

/// A token no one can guess.
fn token() -> String {
    let mut out = String::new();
    for i in 0..2u64 {
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u64(i);
        h.write_u128(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos(),
        );
        out.push_str(&format!("{:016x}", h.finish()));
    }
    out
}

/// The server, started the first time it's wanted: on a thread of its
/// own (so it outlives whatever asked for it first).
async fn proxy(http: &reqwest::Client) -> Result<Arc<Proxy>> {
    let http = http.clone();
    PROXY
        .get_or_try_init(|| async move {
            let listener = std::net::TcpListener::bind(("127.0.0.1", 0))
                .context("couldn't start the local streaming server")?;
            listener.set_nonblocking(true)?;
            let port = listener.local_addr()?.port();
            let p = Arc::new(Proxy {
                port,
                http,
                streams: Mutex::new(Default::default()),
                pages: Mutex::new(VecDeque::new()),
            });
            let served = p.clone();
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .context("couldn't start the local streaming server")?;
            std::thread::Builder::new()
                .name("stream server".into())
                .spawn(move || {
                    rt.block_on(async move {
                        let listener = match TcpListener::from_std(listener) {
                            Ok(l) => l,
                            Err(e) => {
                                tracing::warn!("stream server: {e}");
                                return;
                            }
                        };
                        loop {
                            let Ok((sock, _)) = listener.accept().await else {
                                continue;
                            };
                            let p = served.clone();
                            tokio::spawn(async move {
                                if let Err(e) = handle(p, sock).await {
                                    tracing::debug!("stream server: {e:#}");
                                }
                            });
                        }
                    })
                })
                .context("couldn't start the local streaming server")?;
            anyhow::Ok(p)
        })
        .await
        .cloned()
}

/// The address the player plays `master` (sent with `referer`) at.
pub async fn serve(http: &reqwest::Client, master: &str, referer: Option<&str>) -> Result<String> {
    let p = proxy(http).await?;
    let url = Url::parse(master).context("the stream's address isn't valid")?;
    let token = token();
    let mut entry = Entry {
        referer: referer.map(str::to_owned),
        cookie: cookie_for(master),
        urls: Vec::new(),
        numbers: HashMap::new(),
    };
    let n = entry.number(&url);
    let mut s = p.streams.lock().unwrap();
    s.0.insert(token.clone(), entry);
    s.1.push_back(token.clone());
    while s.1.len() > KEPT {
        if let Some(old) = s.1.pop_front() {
            s.0.remove(&old);
        }
    }
    Ok(format!("http://127.0.0.1:{}/{token}/{n}.m3u8", p.port))
}

/// The address a player's page (`html`) is shown at: this device's
/// (`/<token>/player.html`), for a while.
pub async fn serve_page(http: &reqwest::Client, html: String) -> Result<String> {
    let p = proxy(http).await?;
    let token = token();
    let mut pages = p.pages.lock().unwrap();
    pages.push_back((token.clone(), html));
    while pages.len() > KEPT {
        pages.pop_front();
    }
    Ok(format!("http://127.0.0.1:{}/{token}/player.html", p.port))
}

/// What an address is served as: its own name's ending (".ts", ".key"),
/// a playlist's ".m3u8".
fn ending(url: &Url, playlist: bool) -> String {
    if playlist {
        return ".m3u8".to_owned();
    }
    let name = url.path().rsplit('/').next().unwrap_or("");
    match name.rsplit_once('.') {
        Some((_, ext))
            if !ext.is_empty()
                && ext.len() <= 5
                && ext.chars().all(|c| c.is_ascii_alphanumeric()) =>
        {
            format!(".{ext}")
        }
        _ => String::new(),
    }
}

/// An address as logged: without its query (a token may be in it).
fn logged(url: &Url) -> String {
    format!(
        "{}://{}{}",
        url.scheme(),
        url.host_str().unwrap_or(""),
        url.path()
    )
}

/// A playlist made the server's: a master one choice (the best video, the
/// original audio, no subtitles); a media one's addresses its own.
fn rewrite(e: &mut Entry, token: &str, url: &Url, text: &str) -> Result<String> {
    if super::drm(text) {
        anyhow::bail!("it's protected with DRM");
    }
    let local = |e: &mut Entry, u: &Url, playlist: bool| {
        format!("/{token}/{}{}", e.number(u), ending(u, playlist))
    };
    let local_part = |e: &mut Entry, u: &Url, range: Option<Range<u64>>| {
        format!("/{token}/{}{}", e.part(u, range), ending(u, false))
    };
    match m3u8::parse(text, url)? {
        Playlist::Master(m) => {
            let v = m
                .best_variant(None)
                .context("the master playlist has no variants")?;
            let audio = v.audio.as_ref().and_then(|group| {
                let mut found: Vec<&m3u8::Rendition> = (m.renditions.iter())
                    .filter(|r| r.kind == RenditionKind::Audio && &r.group_id == group)
                    .filter(|r| r.url.is_some())
                    .collect();
                let ja = |r: &m3u8::Rendition| {
                    r.language
                        .as_deref()
                        .is_some_and(|l| l.to_ascii_lowercase().starts_with("ja"))
                };
                found.sort_by_key(|r| (!r.default, !ja(r)));
                found.first().copied()
            });
            let mut out = String::from("#EXTM3U\n");
            if let Some(a) = audio {
                let at = local(e, a.url.as_ref().unwrap(), true);
                out.push_str(&format!(
                    "#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",NAME=\"{}\",{}DEFAULT=YES,AUTOSELECT=YES,URI=\"{at}\"\n",
                    a.name.replace('"', ""),
                    a.language
                        .as_deref()
                        .map(|l| format!("LANGUAGE=\"{}\",", l.replace('"', "")))
                        .unwrap_or_default(),
                ));
            }
            let mut inf = format!("#EXT-X-STREAM-INF:BANDWIDTH={}", v.bandwidth.max(1));
            if let Some((w, h)) = v.resolution {
                inf.push_str(&format!(",RESOLUTION={w}x{h}"));
            }
            if let Some(c) = &v.codecs {
                inf.push_str(&format!(",CODECS=\"{}\"", c.replace('"', "")));
            }
            if audio.is_some() {
                inf.push_str(",AUDIO=\"a\"");
            }
            let at = local(e, &v.url, true);
            out.push_str(&format!("{inf}\n{at}\n"));
            Ok(out)
        }
        Playlist::Media(_) => {
            let mut out = String::with_capacity(text.len());
            // A byte range said for the next segment, and where each
            // file's last part ended (a part each, given out whole).
            let mut range: Option<String> = None;
            let mut ends: HashMap<Url, u64> = HashMap::new();
            for line in text.lines() {
                let line = line.trim_end();
                if let Some(spec) = line.strip_prefix("#EXT-X-BYTERANGE:") {
                    range = Some(spec.to_owned());
                    continue;
                }
                if line.starts_with("#EXT-X-MAP:") && line.contains("BYTERANGE=") {
                    // An init section that's part of a file.
                    let quoted = |name: &str| {
                        let at = line.find(&format!("{name}=\""))? + name.len() + 2;
                        let len = line[at..].find('"')?;
                        Some(&line[at..at + len])
                    };
                    let u = url.join(quoted("URI").context("an init section with no URI")?)?;
                    let r = quoted("BYTERANGE")
                        .and_then(|spec| byte_range(spec, Some(0)))
                        .context("an init section has an invalid byte range")?;
                    out.push_str(&format!(
                        "#EXT-X-MAP:URI=\"{}\"\n",
                        local_part(e, &u, Some(r))
                    ));
                    continue;
                }
                if line.starts_with('#') {
                    // A key's, an init section's address.
                    match line.find("URI=\"") {
                        Some(i) => {
                            let start = i + 5;
                            let end = line[start..].find('"').map_or(line.len(), |j| start + j);
                            let u = url.join(&line[start..end])?;
                            let at = local(e, &u, u.path().ends_with(".m3u8"));
                            out.push_str(&format!("{}{at}{}\n", &line[..start], &line[end..]));
                        }
                        None => {
                            out.push_str(line);
                            out.push('\n');
                        }
                    }
                } else if line.trim().is_empty() {
                    out.push('\n');
                } else {
                    let u = url.join(line.trim())?;
                    let at = match range.take() {
                        Some(spec) => {
                            let r = byte_range(&spec, ends.get(&u).copied())
                                .context("a segment has an invalid byte range")?;
                            ends.insert(u.clone(), r.end);
                            local_part(e, &u, Some(r))
                        }
                        None => local(e, &u, u.path().ends_with(".m3u8")),
                    };
                    out.push_str(&at);
                    out.push('\n');
                }
            }
            Ok(out)
        }
    }
}

async fn respond(
    sock: &mut TcpStream,
    status: &str,
    kind: &str,
    body: &[u8],
    head: bool,
) -> Result<()> {
    let header = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nAccess-Control-Allow-Origin: *\r\nConnection: close\r\n\r\n",
        body.len()
    );
    sock.write_all(header.as_bytes()).await?;
    if !head {
        sock.write_all(body).await?;
    }
    sock.flush().await?;
    Ok(())
}

async fn handle(p: Arc<Proxy>, mut sock: TcpStream) -> Result<()> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
        let n = tokio::time::timeout(Duration::from_secs(30), sock.read(&mut chunk)).await??;
        if n == 0 || buf.len() > 32 * 1024 {
            return Ok(());
        }
        buf.extend_from_slice(&chunk[..n]);
    }
    let head = String::from_utf8_lossy(&buf);
    let mut first = head.lines().next().unwrap_or("").split_whitespace();
    let (method, target) = (first.next().unwrap_or(""), first.next().unwrap_or(""));
    let only_head = method == "HEAD";
    if method != "GET" && !only_head {
        return respond(
            &mut sock,
            "405 Method Not Allowed",
            "text/plain",
            b"",
            false,
        )
        .await;
    }
    // "/<token>/<n>.<ending>"
    let path = target.split('?').next().unwrap_or("");
    let mut parts = path.trim_start_matches('/').splitn(2, '/');
    let (token, file) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    // A player's page.
    if file == "player.html" {
        let page = (p.pages.lock().unwrap().iter())
            .find(|(t, _)| t == token)
            .map(|(_, html)| html.clone());
        return match page {
            Some(html) => {
                respond(
                    &mut sock,
                    "200 OK",
                    "text/html; charset=utf-8",
                    html.as_bytes(),
                    only_head,
                )
                .await
            }
            None => respond(&mut sock, "404 Not Found", "text/plain", b"", only_head).await,
        };
    }
    let n = file.split('.').next().and_then(|n| n.parse::<usize>().ok());
    let found = n.and_then(|n| {
        let s = p.streams.lock().unwrap();
        let e = s.0.get(token)?;
        let (url, range) = e.urls.get(n)?.clone();
        let cookie = (e.cookie.as_ref())
            .filter(|(domain, _)| on_domain(&url, domain))
            .map(|(_, c)| c.clone());
        Some((url, range, e.referer.clone(), cookie))
    });
    let Some((url, range, referer, cookie)) = found else {
        return respond(&mut sock, "404 Not Found", "text/plain", b"", only_head).await;
    };
    // A playlist made here.
    if let Some(text) = made(url.as_str()) {
        let made = {
            let mut s = p.streams.lock().unwrap();
            s.0.get_mut(token).map(|e| rewrite(e, token, &url, &text))
        };
        return match made {
            Some(Ok(t)) => {
                respond(
                    &mut sock,
                    "200 OK",
                    "application/vnd.apple.mpegurl",
                    t.as_bytes(),
                    only_head,
                )
                .await
            }
            Some(Err(e)) => {
                tracing::info!("stream: {}: {e:#}", logged(&url));
                respond(&mut sock, "502 Bad Gateway", "text/plain", b"", only_head).await
            }
            None => respond(&mut sock, "404 Not Found", "text/plain", b"", only_head).await,
        };
    }
    let mut req = p
        .http
        .get(url.clone())
        .header(reqwest::header::USER_AGENT, super::AGENT)
        .timeout(Duration::from_secs(60));
    if let Some(r) = &referer {
        req = req.header(reqwest::header::REFERER, r);
    }
    if let Some(r) = &range {
        req = req.header(
            reqwest::header::RANGE,
            format!("bytes={}-{}", r.start, r.end - 1),
        );
    }
    if let Some(c) = &cookie {
        req = req.header(reqwest::header::COOKIE, c);
    }
    let resp = match req.send().await {
        Ok(r) if r.status().is_success() => r,
        Ok(r) => {
            tracing::info!("stream: {} answered {}", logged(&url), r.status());
            return respond(&mut sock, "502 Bad Gateway", "text/plain", b"", only_head).await;
        }
        Err(e) => {
            tracing::info!("stream: {} {:#}", logged(&url), e.without_url());
            return respond(&mut sock, "502 Bad Gateway", "text/plain", b"", only_head).await;
        }
    };
    let kind = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("application/octet-stream")
        .to_owned();
    let whole = resp.status() != reqwest::StatusCode::PARTIAL_CONTENT;
    let mut body = resp
        .bytes()
        .await
        .map_err(reqwest::Error::without_url)
        .context("part of the stream didn't load")?;
    if let Some(r) = &range {
        // A site that sent all of it: the part meant.
        if whole {
            let (start, end) = (r.start as usize, (r.end as usize).min(body.len()));
            if start >= end {
                return respond(&mut sock, "502 Bad Gateway", "text/plain", b"", only_head).await;
            }
            body = body.slice(start..end);
        }
        return respond(&mut sock, "200 OK", &kind, &body, only_head).await;
    }
    let playlist = kind.to_ascii_lowercase().contains("mpegurl") || body.starts_with(b"#EXTM3U");
    if playlist {
        let text = String::from_utf8_lossy(&body).into_owned();
        let made = {
            let mut s = p.streams.lock().unwrap();
            s.0.get_mut(token).map(|e| rewrite(e, token, &url, &text))
        };
        let Some(made) = made else {
            return respond(&mut sock, "404 Not Found", "text/plain", b"", only_head).await;
        };
        return match made {
            Ok(t) => {
                respond(
                    &mut sock,
                    "200 OK",
                    "application/vnd.apple.mpegurl",
                    t.as_bytes(),
                    only_head,
                )
                .await
            }
            Err(e) => {
                tracing::info!("stream: {}: {e:#}", logged(&url));
                respond(&mut sock, "502 Bad Gateway", "text/plain", b"", only_head).await
            }
        };
    }
    respond(&mut sock, "200 OK", &kind, &body, only_head).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock_http::{Resp, mock};

    /// A site's stream through the server: its master playlist one choice
    /// (the best video, the original audio, no subtitles), its media
    /// playlists' segments and key its own, asked of the site with its
    /// Referer; nothing it didn't give out.
    #[test]
    fn serves_a_sites_stream_as_one_choice() {
        let _net = crate::mock_http::mocked();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let site = rt.block_on(mock(|req| {
            assert_eq!(
                req.headers.get("referer").map(String::as_str),
                Some("https://site.example/"),
                "{}",
                req.target
            );
            match req.target.as_str() {
                "/v/master.m3u8" => Resp::html(
                    200,
                    "#EXTM3U\n\
                     #EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"aud\",NAME=\"English\",LANGUAGE=\"en\",DEFAULT=NO,URI=\"en/a.m3u8\"\n\
                     #EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"aud\",NAME=\"Japanese\",LANGUAGE=\"ja\",DEFAULT=YES,URI=\"ja/a.m3u8\"\n\
                     #EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID=\"s\",NAME=\"English\",LANGUAGE=\"en\",URI=\"subs.m3u8\"\n\
                     #EXT-X-STREAM-INF:BANDWIDTH=900000,RESOLUTION=640x360,AUDIO=\"aud\",SUBTITLES=\"s\"\n\
                     low/v.m3u8\n\
                     #EXT-X-STREAM-INF:BANDWIDTH=3000000,RESOLUTION=1920x1080,CODECS=\"avc1.640028,mp4a.40.2\",AUDIO=\"aud\",SUBTITLES=\"s\"\n\
                     high/v.m3u8\n",
                ),
                "/v/high/v.m3u8" => Resp::html(
                    200,
                    "#EXTM3U\n#EXT-X-TARGETDURATION:4\n\
                     #EXT-X-KEY:METHOD=AES-128,URI=\"../keys/k.key\",IV=0x01\n\
                     #EXTINF:4.0,\nseg0.ts\n#EXTINF:4.0,\n//cdn.site.example/x/seg1.jpg\n#EXT-X-ENDLIST\n",
                ),
                "/v/high/seg0.ts" => Resp::binary(200, b"segment zero".to_vec()),
                "/v/keys/k.key" => Resp::binary(200, vec![7; 16]),
                other => panic!("unexpected {other}"),
            }
        }));
        let http = reqwest::Client::new();
        let get = |url: &str| {
            rt.block_on(async {
                let r = reqwest::get(url).await.unwrap();
                (r.status().as_u16(), r.bytes().await.unwrap().to_vec())
            })
        };
        let master = rt
            .block_on(serve(
                &http,
                &format!("{site}/v/master.m3u8"),
                Some("https://site.example/"),
            ))
            .unwrap();
        assert!(master.starts_with("http://127.0.0.1:"));
        let (status, body) = get(&master);
        assert_eq!(status, 200);
        let text = String::from_utf8(body).unwrap();
        let base = master.rsplit_once('/').unwrap().0.to_owned();
        let token = base.rsplit('/').next().unwrap().to_owned();
        assert_eq!(
            text,
            format!(
                "#EXTM3U\n\
                 #EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",NAME=\"Japanese\",LANGUAGE=\"ja\",DEFAULT=YES,AUTOSELECT=YES,URI=\"/{token}/1.m3u8\"\n\
                 #EXT-X-STREAM-INF:BANDWIDTH=3000000,RESOLUTION=1920x1080,CODECS=\"avc1.640028,mp4a.40.2\",AUDIO=\"a\"\n\
                 /{token}/2.m3u8\n"
            )
        );
        let (_, media) = get(&format!("{base}/2.m3u8"));
        let media = String::from_utf8(media).unwrap();
        assert!(
            media.contains(&format!("URI=\"/{token}/3.key\",IV=0x01")),
            "{media}"
        );
        assert!(media.contains(&format!("\n/{token}/4.ts\n")), "{media}");
        assert!(media.contains(&format!("\n/{token}/5.jpg\n")), "{media}");
        assert_eq!(
            get(&format!("{base}/4.ts")),
            (200, b"segment zero".to_vec())
        );
        assert_eq!(get(&format!("{base}/3.key")), (200, vec![7; 16]));
        // Nothing it didn't give out.
        assert_eq!(get(&format!("{base}/9.ts")).0, 404);
        let port = master
            .trim_start_matches("http://127.0.0.1:")
            .split('/')
            .next()
            .unwrap();
        assert_eq!(get(&format!("http://127.0.0.1:{port}/0123/0.m3u8")).0, 404);
    }

    /// A stream its site set a cookie for: the cookie goes with what's
    /// asked of that site's hosts (its playlists, its key, its segments),
    /// not with what's asked of another host.
    #[test]
    fn sends_a_streams_cookie_to_its_site_only() {
        let _net = crate::mock_http::mocked();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let site = rt.block_on(mock(|req| {
            let cookie = req.headers.get("cookie").map(String::as_str);
            let host = req.headers.get("host").map(String::as_str).unwrap_or("");
            if host.starts_with("localhost") {
                assert_eq!(cookie, None, "{}", req.target);
            } else {
                assert_eq!(cookie, Some("bid=tok"), "{}", req.target);
            }
            match req.target.as_str() {
                "/m/master.m3u8" => Resp::html(
                    200,
                    "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=900000,RESOLUTION=1280x720\nv.m3u8\n",
                ),
                "/m/v.m3u8" => {
                    let port = host.rsplit(':').next().unwrap();
                    Resp::html(
                        200,
                        &format!(
                            "#EXTM3U\n#EXT-X-KEY:METHOD=AES-128,URI=\"k.key\"\n#EXTINF:4,\ns0.ts\n#EXTINF:4,\nhttp://localhost:{port}/other/s1.ts\n#EXT-X-ENDLIST\n"
                        ),
                    )
                }
                "/m/k.key" => Resp::binary(200, vec![1; 16]),
                "/m/s0.ts" | "/other/s1.ts" => Resp::binary(200, b"part".to_vec()),
                other => panic!("unexpected {other}"),
            }
        }));
        let http = reqwest::Client::new();
        let master = format!("{site}/m/master.m3u8");
        send_cookie(&master, "127.0.0.1", "bid=tok".to_owned());
        assert_eq!(
            cookie_for(&master),
            Some(("127.0.0.1".to_owned(), "bid=tok".to_owned()))
        );
        let local = rt.block_on(serve(&http, &master, None)).unwrap();
        let base = local.rsplit_once('/').unwrap().0.to_owned();
        let get = |url: String| {
            rt.block_on(async {
                let r = reqwest::get(url).await.unwrap();
                (r.status().as_u16(), r.bytes().await.unwrap().to_vec())
            })
        };
        assert_eq!(get(local.clone()).0, 200);
        let (status, media) = get(format!("{base}/1.m3u8"));
        assert_eq!(status, 200);
        let media = String::from_utf8(media).unwrap();
        assert!(media.contains("2.key"), "{media}");
        assert_eq!(get(format!("{base}/2.key")), (200, vec![1; 16]));
        assert_eq!(get(format!("{base}/3.ts")), (200, b"part".to_vec()));
        assert_eq!(get(format!("{base}/4.ts")), (200, b"part".to_vec()));
    }

    /// A player's page: served as HTML at its own address (where it starts
    /// in its query), and no other token's.
    #[test]
    fn serves_a_players_page() {
        let _net = crate::mock_http::mocked();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let http = reqwest::Client::new();
        let url = rt
            .block_on(serve_page(
                &http,
                "<!doctype html><title>Lamp Street</title>".to_owned(),
            ))
            .unwrap();
        assert!(url.starts_with("http://127.0.0.1:"), "{url}");
        assert!(url.ends_with("/player.html"), "{url}");
        let get = |url: String| {
            rt.block_on(async {
                let r = reqwest::get(url).await.unwrap();
                let kind = r
                    .headers()
                    .get("content-type")
                    .map(|v| v.to_str().unwrap().to_owned());
                (r.status().as_u16(), kind, r.text().await.unwrap())
            })
        };
        let (status, kind, body) = get(format!("{url}?start=95"));
        assert_eq!(status, 200);
        assert_eq!(kind.as_deref(), Some("text/html; charset=utf-8"));
        assert_eq!(body, "<!doctype html><title>Lamp Street</title>");
        let other = url.replace(
            url.trim_end_matches("/player.html")
                .rsplit('/')
                .next()
                .unwrap(),
            "0123",
        );
        assert_eq!(get(other).0, 404);
    }

    /// As the phone's player takes it (mpv): a stream with its audio
    /// apart, through the server, and a subtitle file beside it: one video,
    /// one audio, the subtitles in their language.
    #[test]
    #[ignore = "needs mpv and ffmpeg"]
    fn mpv_plays_it() {
        let have = |tool: &str| {
            std::process::Command::new(tool)
                .arg("-version")
                .output()
                .is_ok()
                || std::process::Command::new(tool)
                    .arg("--version")
                    .output()
                    .is_ok()
        };
        if !have("mpv") || !have("ffmpeg") {
            eprintln!("skipping: no mpv or ffmpeg");
            return;
        }
        let _net = crate::mock_http::mocked();
        let dir = tempfile::tempdir().unwrap();
        for (d, input, codec) in [
            (
                "v",
                "testsrc2=s=320x240:r=24:d=6",
                [
                    "-c:v",
                    "libx264",
                    "-preset",
                    "ultrafast",
                    "-pix_fmt",
                    "yuv420p",
                    "-g",
                    "48",
                ]
                .as_slice(),
            ),
            (
                "a",
                "sine=f=440:d=6",
                ["-c:a", "aac", "-b:a", "96k"].as_slice(),
            ),
        ] {
            std::fs::create_dir_all(dir.path().join(d)).unwrap();
            assert!(
                std::process::Command::new("ffmpeg")
                    .args(["-v", "error", "-y", "-f", "lavfi", "-i", input])
                    .args(codec)
                    .args(["-f", "hls", "-hls_time", "2", "-hls_playlist_type", "vod"])
                    .arg("-hls_segment_filename")
                    .arg(dir.path().join(d).join("seg%03d.ts"))
                    .arg(dir.path().join(d).join("index.m3u8"))
                    .status()
                    .unwrap()
                    .success()
            );
        }
        std::fs::write(
            dir.path().join("master.m3u8"),
            "#EXTM3U\n#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"aud\",NAME=\"Japanese\",LANGUAGE=\"ja\",DEFAULT=YES,URI=\"a/index.m3u8\"\n\
             #EXT-X-STREAM-INF:BANDWIDTH=500000,RESOLUTION=320x240,AUDIO=\"aud\"\nv/index.m3u8\n",
        )
        .unwrap();
        let subs = dir.path().join("episode.eng.ass");
        std::fs::write(
            &subs,
            "[Script Info]\nScriptType: v4.00+\n\n[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\nDialogue: 0,0:00:00.00,0:00:05.00,Default,,0,0,0,,Hello\n",
        )
        .unwrap();
        let files = dir.path().to_owned();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let site = rt.block_on(mock(move |req| {
            match std::fs::read(files.join(req.target.trim_start_matches('/'))) {
                Ok(b) => Resp::binary(200, b),
                Err(_) => Resp::html(404, ""),
            }
        }));
        let url = rt
            .block_on(serve(
                &reqwest::Client::new(),
                &format!("{site}/master.m3u8"),
                None,
            ))
            .unwrap();
        let out = std::process::Command::new("mpv")
            .args([
                "--no-config",
                "--vo=null",
                "--ao=null",
                "--length=2",
                "--msg-level=all=info",
            ])
            .arg(format!("--sub-files={}", subs.display()))
            .args(["--slang=eng,en", "--alang=jpn,ja"])
            .arg(&url)
            .output()
            .unwrap();
        let log = String::from_utf8_lossy(&out.stdout).into_owned()
            + &String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{log}");
        // (Chosen tracks: "●"; "(+)" before mpv 0.41.)
        let chosen = |what: &str| {
            log.lines()
                .filter(|l| (l.contains('●') || l.contains("(+)")) && l.contains(what))
                .count()
        };
        assert_eq!(chosen("Video"), 1, "{log}");
        assert_eq!(chosen("Audio"), 1, "{log}");
        assert_eq!(chosen("Subs"), 1, "{log}");
    }
}
