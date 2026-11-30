//! Steam's connection managers (CMs), talked to as Steam's own client
//! does (and SteamKit, DepotDownloader and GameNative after it): over a
//! WebSocket, each message an EMsg and a protobuf. Through them: signing
//! in with your account name and password (and Steam Guard: a code, or an
//! approval in Steam's app), which gives a refresh token kept in place of
//! the password; logging on with it; your licenses and what's in them;
//! an app's details (its depots, how it starts); a depot's key; and the
//! codes and servers its files are downloaded with (see steam_depot).

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use futures_util::{SinkExt, StreamExt};
use tokio_tungstenite::tungstenite::Message as Ws;

use super::keyvalues::{self, Kv};
use super::protobuf::{Message, Writer};
use super::steam::host;

/// The protocol Steam's client speaks (SteamKit's).
const PROTOCOL: u64 = 65580;
/// Windows 10, as Steam numbers it (its games' depots are Windows ones).
const OS_TYPE: u64 = 16;
/// The flag on an EMsg that's a protobuf message.
const PROTO: u32 = 0x8000_0000;
/// A job ID of none.
const NO_JOB: u64 = u64::MAX;

/// The messages used here (Steam's EMsg).
pub(crate) mod emsg {
    pub const MULTI: u32 = 1;
    pub const SERVICE_METHOD_RESPONSE: u32 = 147;
    pub const SERVICE_METHOD_CALL: u32 = 151;
    pub const HEARTBEAT: u32 = 703;
    pub const LOG_OFF: u32 = 706;
    pub const LOGON_RESPONSE: u32 = 751;
    pub const LOGGED_OFF: u32 = 757;
    pub const LICENSE_LIST: u32 = 780;
    pub const DEPOT_KEY: u32 = 5438;
    pub const DEPOT_KEY_RESPONSE: u32 = 5439;
    pub const LOGON: u32 = 5514;
    pub const PICS_PRODUCT_INFO: u32 = 8903;
    pub const PICS_PRODUCT_INFO_RESPONSE: u32 = 8904;
    pub const PICS_ACCESS_TOKEN: u32 = 8905;
    pub const PICS_ACCESS_TOKEN_RESPONSE: u32 = 8906;
    pub const SERVICE_METHOD_CALL_NON_AUTHED: u32 = 9804;
    pub const HELLO: u32 = 9805;
}

/// A message's header (CMsgProtoBufHeader's fields used here).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Header {
    pub steamid: u64,
    pub session: i32,
    pub job_source: u64,
    pub job_target: u64,
    pub job_name: String,
    pub eresult: i32,
    pub error: String,
}

impl Default for Header {
    fn default() -> Self {
        Header {
            steamid: 0,
            session: 0,
            job_source: NO_JOB,
            job_target: NO_JOB,
            job_name: String::new(),
            eresult: 2,
            error: String::new(),
        }
    }
}

impl Header {
    fn encode(&self) -> Vec<u8> {
        let mut w = Writer::new()
            .fixed64(1, self.steamid)
            .int32(2, self.session);
        if self.job_source != NO_JOB {
            w = w.fixed64(10, self.job_source);
        }
        if self.job_target != NO_JOB {
            w = w.fixed64(11, self.job_target);
        }
        if !self.job_name.is_empty() {
            w = w.string(12, &self.job_name);
        }
        if self.eresult != 2 {
            w = w.int32(13, self.eresult);
        }
        w.finish()
    }

    fn decode(b: &[u8]) -> Result<Header> {
        let m = Message::parse(b)?;
        Ok(Header {
            steamid: m.u64(1).unwrap_or(0),
            session: m.i32(2).unwrap_or(0),
            job_source: m.u64(10).unwrap_or(NO_JOB),
            job_target: m.u64(11).unwrap_or(NO_JOB),
            job_name: m.string(12).unwrap_or_default(),
            eresult: m.i32(13).unwrap_or(2),
            error: m.string(14).unwrap_or_default(),
        })
    }
}

/// A message to or from a CM.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Packet {
    pub emsg: u32,
    pub header: Header,
    pub body: Vec<u8>,
}

impl Packet {
    pub fn encode(&self) -> Vec<u8> {
        let header = self.header.encode();
        let mut out = Vec::with_capacity(8 + header.len() + self.body.len());
        out.extend_from_slice(&(self.emsg | PROTO).to_le_bytes());
        out.extend_from_slice(&(header.len() as u32).to_le_bytes());
        out.extend_from_slice(&header);
        out.extend_from_slice(&self.body);
        out
    }

    /// A message read (none: one that isn't a protobuf one, which nothing
    /// here needs).
    pub fn decode(b: &[u8]) -> Result<Option<Packet>> {
        if b.len() < 8 {
            bail!("Steam sent a message too short to read");
        }
        let raw = u32::from_le_bytes(b[..4].try_into().unwrap());
        if raw & PROTO == 0 {
            return Ok(None);
        }
        let len = u32::from_le_bytes(b[4..8].try_into().unwrap()) as usize;
        let Some(header) = b.get(8..8 + len) else {
            bail!("Steam sent a message too short to read");
        };
        Ok(Some(Packet {
            emsg: raw & !PROTO,
            header: Header::decode(header)?,
            body: b[8 + len..].to_vec(),
        }))
    }
}

/// A Multi message's messages (gzipped, when it says how big they are).
fn unpack_multi(body: &[u8]) -> Result<Vec<Vec<u8>>> {
    use std::io::Read;
    let m = Message::parse(body)?;
    let raw = m.bytes(2).unwrap_or_default();
    let data = if m.u32(1).unwrap_or(0) > 0 {
        let mut out = Vec::new();
        flate2::read::GzDecoder::new(raw)
            .read_to_end(&mut out)
            .context("Steam's messages weren't readable")?;
        out
    } else {
        raw.to_vec()
    };
    let mut out = Vec::new();
    let mut at = 0;
    while at + 4 <= data.len() {
        let len = u32::from_le_bytes(data[at..at + 4].try_into().unwrap()) as usize;
        at += 4;
        let Some(msg) = data.get(at..at + len) else {
            bail!("Steam's messages were cut short");
        };
        out.push(msg.to_vec());
        at += len;
    }
    Ok(out)
}

/// What an EResult means, said (those met signing in and downloading).
pub fn eresult_said(e: i32) -> String {
    match e {
        1 => "OK".into(),
        2 => "Steam said it failed".into(),
        3 => "Steam couldn't be reached".into(),
        5 => "the account name or password is wrong".into(),
        6 => "you were signed in elsewhere".into(),
        8 => "Steam didn't take what was asked".into(),
        9 => "Steam didn't find it".into(),
        10 => "Steam's busy: try again soon".into(),
        15 => "Steam didn't allow it".into(),
        18 => "Steam has no such account".into(),
        20 => "Steam's service isn't there just now: try again soon".into(),
        26 => "this sign-in was revoked: sign in to Steam again".into(),
        27 => "this sign-in has expired: sign in to Steam again".into(),
        63 => "Steam wants Steam Guard's code".into(),
        65 => "the code is wrong".into(),
        84 => "Steam's had too many tries: wait a while, then try again".into(),
        85 => "Steam wants the code from Steam's app".into(),
        88 => "the code is wrong".into(),
        e => format!("Steam said no (EResult {e})"),
    }
}

/// A stand-in for Steam's CMs' addresses, for tests (`ws://` ones).
#[cfg_attr(not(test), allow(dead_code))]
fn plain_ws() -> bool {
    #[cfg(test)]
    return super::steam::BASE.lock().unwrap().is_some();
    #[cfg(not(test))]
    false
}

/// Steam's CMs to connect to (WebSocket ones), the least loaded first.
async fn cm_list(http: &reqwest::Client) -> Result<Vec<String>> {
    let v: serde_json::Value = http
        .get(format!(
            "{}/ISteamDirectory/GetCMListForConnect/v1/",
            host("api.steampowered.com")
        ))
        .query(&[("cellid", "0"), ("format", "json")])
        .timeout(Duration::from_secs(20))
        .send()
        .await
        .context("couldn't reach Steam")?
        .error_for_status()
        .context("Steam didn't list its servers")?
        .json()
        .await
        .context("Steam's list of servers wasn't readable")?;
    let mut list: Vec<(f64, String)> = (v["response"]["serverlist"].as_array().into_iter())
        .flatten()
        .filter(|s| s["type"].as_str() == Some("websockets"))
        .filter_map(|s| {
            let load = s["wtd_load"].as_f64().or(s["load"].as_f64()).unwrap_or(0.0);
            Some((load, s["endpoint"].as_str()?.to_owned()))
        })
        .collect();
    list.sort_by(|a, b| a.0.total_cmp(&b.0));
    if list.is_empty() {
        bail!("Steam listed no servers to connect to");
    }
    Ok(list.into_iter().map(|(_, e)| e).collect())
}

type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// A rustls client with the web's usual roots (Steam's CMs' certificates
/// are ordinary ones).
fn tls() -> Result<Arc<rustls::ClientConfig>> {
    let mut roots = rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let config = rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()?
    .with_root_certificates(roots)
    .with_no_client_auth();
    Ok(Arc::new(config))
}

/// A connection to a CM.
pub struct Cm {
    ws: Socket,
    /// Who's logged on (none yet: 0), and the session's number.
    pub steamid: u64,
    session: i32,
    jobs: u64,
    /// Messages read while waiting for others.
    queue: VecDeque<Packet>,
    /// How often Steam wants to hear from us (once logged on).
    heartbeat: Option<Duration>,
    last_sent: Instant,
    /// Your licenses (sent by Steam once you're logged on).
    licenses: Option<Vec<License>>,
}

/// A license: the package it's for, and the token its details are asked
/// with.
#[derive(Clone, Debug, PartialEq)]
pub struct License {
    pub package: u32,
    pub token: u64,
}

impl Cm {
    /// Connect to one of Steam's CMs (the first few tried, in turn).
    pub async fn connect(http: &reqwest::Client) -> Result<Cm> {
        let list = cm_list(http).await?;
        let tls = tls()?;
        let mut last = None;
        for endpoint in list.iter().take(4) {
            let url = if plain_ws() {
                format!("ws://{endpoint}/cmsocket/")
            } else {
                format!("wss://{endpoint}/cmsocket/")
            };
            let connecting = tokio_tungstenite::connect_async_tls_with_config(
                url.as_str(),
                None,
                false,
                Some(tokio_tungstenite::Connector::Rustls(tls.clone())),
            );
            match tokio::time::timeout(Duration::from_secs(15), connecting).await {
                Ok(Ok((ws, _))) => {
                    let mut cm = Cm {
                        ws,
                        steamid: 0,
                        session: 0,
                        jobs: 0,
                        queue: VecDeque::new(),
                        heartbeat: None,
                        last_sent: Instant::now(),
                        licenses: None,
                    };
                    cm.send(
                        emsg::HELLO,
                        Header::default(),
                        Writer::new().varint(1, PROTOCOL).finish(),
                    )
                    .await?;
                    return Ok(cm);
                }
                Ok(Err(e)) => last = Some(anyhow::anyhow!("{e}")),
                Err(_) => last = Some(anyhow::anyhow!("it didn't answer")),
            }
        }
        Err(last
            .unwrap_or_else(|| anyhow::anyhow!("no server"))
            .context("couldn't connect to Steam"))
    }

    fn next_job(&mut self) -> u64 {
        self.jobs += 1;
        self.jobs
    }

    async fn send(&mut self, emsg: u32, mut header: Header, body: Vec<u8>) -> Result<()> {
        header.steamid = if header.steamid == 0 {
            self.steamid
        } else {
            header.steamid
        };
        header.session = self.session;
        let p = Packet { emsg, header, body };
        self.ws
            .send(Ws::Binary(p.encode().into()))
            .await
            .context("lost the connection to Steam")?;
        self.last_sent = Instant::now();
        Ok(())
    }

    /// A heartbeat, if one's due.
    async fn beat(&mut self) -> Result<()> {
        if let Some(every) = self.heartbeat
            && self.last_sent.elapsed() >= every
        {
            self.send(emsg::HEARTBEAT, Header::default(), Vec::new())
                .await?;
        }
        Ok(())
    }

    /// The next message from Steam (a Multi's, one by one).
    async fn read(&mut self) -> Result<Packet> {
        loop {
            if let Some(p) = self.queue.pop_front() {
                return Ok(p);
            }
            let every = self.heartbeat.unwrap_or(Duration::from_secs(30));
            let msg = match tokio::time::timeout(every, self.ws.next()).await {
                Err(_) => {
                    self.beat().await?;
                    continue;
                }
                Ok(None) => bail!("Steam closed the connection"),
                Ok(Some(Err(e))) => bail!("lost the connection to Steam: {e}"),
                Ok(Some(Ok(m))) => m,
            };
            // (Kept before anything else's awaited: a wait given up then
            // loses nothing.)
            match msg {
                Ws::Binary(b) => self.take_in(&b)?,
                Ws::Close(_) => bail!("Steam closed the connection"),
                _ => {}
            }
            self.beat().await?;
        }
    }

    fn take_in(&mut self, bytes: &[u8]) -> Result<()> {
        let Some(p) = Packet::decode(bytes)? else {
            return Ok(());
        };
        if p.emsg == emsg::MULTI {
            for inner in unpack_multi(&p.body)? {
                self.take_in(&inner)?;
            }
            return Ok(());
        }
        if p.emsg == emsg::LICENSE_LIST {
            self.licenses = Some(licenses_of(&p.body));
        }
        self.queue.push_back(p);
        Ok(())
    }

    /// Waits for the message `wanted` picks (the rest kept for later), for
    /// up to `time`.
    async fn wait(&mut self, time: Duration, wanted: impl Fn(&Packet) -> bool) -> Result<Packet> {
        let deadline = Instant::now() + time;
        let mut skipped = VecDeque::new();
        let found = loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break Err(anyhow::anyhow!("Steam didn't answer in time"));
            }
            let p = match tokio::time::timeout(left, self.read()).await {
                Err(_) => break Err(anyhow::anyhow!("Steam didn't answer in time")),
                Ok(Err(e)) => break Err(e),
                Ok(Ok(p)) => p,
            };
            if p.emsg == emsg::LOGGED_OFF {
                let e = Message::parse(&p.body)
                    .ok()
                    .and_then(|m| m.i32(1))
                    .unwrap_or(2);
                break Err(anyhow::anyhow!("Steam signed you out: {}", eresult_said(e)));
            }
            if wanted(&p) {
                break Ok(p);
            }
            if skipped.len() < 256 {
                skipped.push_back(p);
            }
        };
        // (What came while waiting: read again before what's new.)
        while let Some(p) = skipped.pop_back() {
            self.queue.push_front(p);
        }
        found
    }

    /// A job's answer (its message).
    async fn job(&mut self, emsg: u32, body: Vec<u8>, answer: u32) -> Result<Packet> {
        let job = self.next_job();
        let header = Header {
            job_source: job,
            ..Default::default()
        };
        self.send(emsg, header, body).await?;
        self.wait(Duration::from_secs(60), |p| {
            p.emsg == answer && p.header.job_target == job
        })
        .await
    }

    /// A service method called ("Authentication.PollAuthSessionStatus#1"):
    /// its answer.
    pub async fn call(&mut self, method: &str, body: Vec<u8>) -> Result<Vec<u8>> {
        let job = self.next_job();
        let header = Header {
            job_source: job,
            job_name: method.to_owned(),
            ..Default::default()
        };
        let kind = if self.session != 0 {
            emsg::SERVICE_METHOD_CALL
        } else {
            emsg::SERVICE_METHOD_CALL_NON_AUTHED
        };
        self.send(kind, header, body).await?;
        let p = self
            .wait(Duration::from_secs(60), |p| {
                p.emsg == emsg::SERVICE_METHOD_RESPONSE && p.header.job_target == job
            })
            .await?;
        if p.header.eresult != 1 {
            return Err(Refused {
                eresult: p.header.eresult,
                said: p.header.error,
            }
            .into());
        }
        Ok(p.body)
    }

    /// Log on with a refresh token (from signing in).
    pub async fn log_on(&mut self, steamid: u64, refresh: &str, account: &str) -> Result<()> {
        let mut body = logon_body(account).bool(8, true).string(108, refresh);
        if !account.is_empty() {
            body = body.string(50, account);
        }
        let body = body.finish();
        self.log_on_with(steamid, body).await
    }

    /// Log on as no one (enough for Steam's free tools, and its details).
    #[cfg(test)]
    pub async fn log_on_anonymously(&mut self) -> Result<()> {
        // (Public universe, anonymous user.)
        self.log_on_with(0x01A0_0000_0000_0000, logon_body("").finish())
            .await
    }

    async fn log_on_with(&mut self, steamid: u64, body: Vec<u8>) -> Result<()> {
        let header = Header {
            steamid,
            ..Default::default()
        };
        self.send(emsg::LOGON, header, body).await?;
        let p = self
            .wait(Duration::from_secs(30), |p| p.emsg == emsg::LOGON_RESPONSE)
            .await?;
        let m = Message::parse(&p.body)?;
        let e = m.i32(1).unwrap_or(2);
        if e != 1 {
            return Err(Refused {
                eresult: e,
                said: String::new(),
            }
            .into());
        }
        self.session = p.header.session;
        self.steamid = if p.header.steamid != 0 {
            p.header.steamid
        } else {
            steamid
        };
        let every = m.i32(3).filter(|s| *s > 0).unwrap_or(9);
        self.heartbeat = Some(Duration::from_secs(every as u64));
        Ok(())
    }

    /// Log off (best effort: the connection's dropped after).
    pub async fn log_off(mut self) {
        if self.session != 0 {
            let _ = self
                .send(emsg::LOG_OFF, Header::default(), Vec::new())
                .await;
        }
        let _ = self.ws.close(None).await;
    }

    /// Your licenses (Steam sends them once you're logged on).
    pub async fn licenses(&mut self) -> Result<Vec<License>> {
        if self.licenses.is_none() {
            self.wait(Duration::from_secs(20), |p| p.emsg == emsg::LICENSE_LIST)
                .await
                .context("Steam didn't list your licenses")?;
        }
        Ok(self.licenses.clone().unwrap_or_default())
    }

    /// Apps' access tokens (for their details).
    pub async fn app_tokens(&mut self, apps: &[u32]) -> Result<HashMap<u32, u64>> {
        let mut w = Writer::new();
        for a in apps {
            w = w.varint(2, *a as u64);
        }
        let p = self
            .job(
                emsg::PICS_ACCESS_TOKEN,
                w.finish(),
                emsg::PICS_ACCESS_TOKEN_RESPONSE,
            )
            .await?;
        let m = Message::parse(&p.body)?;
        Ok(m.messages(3)
            .iter()
            .filter_map(|t| Some((t.u32(1)?, t.u64(2).unwrap_or(0))))
            .collect())
    }

    /// Apps' and packages' details (each with its access token).
    pub async fn product_info(
        &mut self,
        apps: &[(u32, u64)],
        packages: &[(u32, u64)],
    ) -> Result<ProductInfo> {
        let mut w = Writer::new();
        for (id, token) in packages {
            let mut p = Writer::new().varint(1, *id as u64);
            if *token != 0 {
                p = p.varint(2, *token);
            }
            w = w.message(1, p);
        }
        for (id, token) in apps {
            let mut a = Writer::new().varint(1, *id as u64);
            if *token != 0 {
                a = a.varint(2, *token);
            }
            w = w.message(2, a);
        }
        let w = w.bool(3, false);
        let job = self.next_job();
        let header = Header {
            job_source: job,
            ..Default::default()
        };
        self.send(emsg::PICS_PRODUCT_INFO, header, w.finish())
            .await?;
        let mut out = ProductInfo::default();
        loop {
            let p = self
                .wait(Duration::from_secs(60), |p| {
                    p.emsg == emsg::PICS_PRODUCT_INFO_RESPONSE && p.header.job_target == job
                })
                .await?;
            let m = Message::parse(&p.body)?;
            for a in m.messages(1) {
                let Some(id) = a.u32(1) else { continue };
                let buffer = a.bytes(5).unwrap_or_default();
                if buffer.is_empty() {
                    continue;
                }
                let text = String::from_utf8_lossy(buffer);
                if let Ok(kv) = keyvalues::parse_text(text.trim_end_matches('\0')) {
                    out.apps
                        .insert(id, kv.get("appinfo").cloned().unwrap_or(kv));
                }
            }
            for pk in m.messages(3) {
                let Some(id) = pk.u32(1) else { continue };
                let buffer = pk.bytes(5).unwrap_or_default();
                // (Its ID first, then its details.)
                let Some(rest) = buffer.get(4..).filter(|r| !r.is_empty()) else {
                    continue;
                };
                if let Ok(kv) = keyvalues::parse_binary(rest) {
                    let kv = kv
                        .get(&id.to_string())
                        .cloned()
                        .or_else(|| kv.children.first().map(|(_, v)| v.clone()))
                        .unwrap_or_default();
                    out.packages.insert(id, kv);
                }
            }
            if !m.bool(6).unwrap_or(false) {
                break;
            }
        }
        Ok(out)
    }

    /// A depot's key (its files and names are encrypted with it).
    pub async fn depot_key(&mut self, depot: u32, app: u32) -> Result<Vec<u8>> {
        let body = Writer::new()
            .varint(1, depot as u64)
            .varint(2, app as u64)
            .finish();
        let p = self
            .job(emsg::DEPOT_KEY, body, emsg::DEPOT_KEY_RESPONSE)
            .await?;
        let m = Message::parse(&p.body)?;
        let e = m.i32(1).unwrap_or(2);
        if e != 1 {
            bail!("Steam didn't give depot {depot}'s key: {}", eresult_said(e));
        }
        let key = m.bytes(3).unwrap_or_default().to_vec();
        if key.len() != 32 {
            bail!("Steam gave depot {depot} a key that isn't one");
        }
        Ok(key)
    }

    /// The code a depot's manifest is downloaded with (it changes every
    /// few minutes).
    pub async fn manifest_code(
        &mut self,
        app: u32,
        depot: u32,
        manifest: u64,
        branch: &str,
    ) -> Result<u64> {
        let body = Writer::new()
            .varint(1, app as u64)
            .varint(2, depot as u64)
            .varint(3, manifest)
            .string(4, branch)
            .finish();
        let b = self
            .call("ContentServerDirectory.GetManifestRequestCode#1", body)
            .await?;
        Ok(Message::parse(&b)?.u64(1).unwrap_or(0))
    }

    /// Steam's content servers for here (the least loaded first): their
    /// addresses ("https://cache1-fra1.steamcontent.com").
    pub async fn content_servers(&mut self, app: u32) -> Result<Vec<String>> {
        let body = Writer::new().varint(1, 0).varint(2, 20).finish();
        let b = self
            .call("ContentServerDirectory.GetServersForSteamPipe#1", body)
            .await?;
        let m = Message::parse(&b)?;
        let mut servers: Vec<(f32, String)> = m
            .messages(1)
            .iter()
            .filter(|s| {
                matches!(
                    s.string(1).as_deref(),
                    Some("SteamCache") | Some("CDN") | None
                )
            })
            .filter(|s| !s.bool(7).unwrap_or(false))
            .filter(|s| {
                let only = s.u64s(13);
                only.is_empty() || only.contains(&(app as u64))
            })
            .filter_map(|s| {
                let host = s
                    .string(9)
                    .filter(|h| !h.is_empty())
                    .or_else(|| s.string(8))?;
                let https = s.string(12).as_deref() != Some("none");
                let load = s.float(5).unwrap_or(0.0);
                Some((
                    load,
                    if host.contains("://") {
                        host
                    } else if https {
                        format!("https://{host}")
                    } else {
                        format!("http://{host}")
                    },
                ))
            })
            .collect();
        servers.sort_by(|a, b| a.0.total_cmp(&b.0));
        servers.dedup_by(|a, b| a.1 == b.1);
        if servers.is_empty() {
            bail!("Steam listed no content servers");
        }
        Ok(servers.into_iter().map(|(_, h)| h).collect())
    }
}

/// What a CMsgClientLogon has in it whoever logs on.
fn logon_body(account: &str) -> Writer {
    Writer::new()
        .varint(1, PROTOCOL)
        .varint(3, 0)
        .varint(5, 1771)
        .string(6, "english")
        .varint(7, OS_TYPE)
        .bytes(30, &machine_id(account))
}

/// A machine ID as Steam's client sends one (a few hashes, in binary
/// KeyValues): made from the account's name, so it's the same each time.
fn machine_id(account: &str) -> Vec<u8> {
    let hex = |what: &str| {
        let d = ring::digest::digest(
            &ring::digest::SHA1_FOR_LEGACY_USE_ONLY,
            format!("Ichioshi {what} {account}").as_bytes(),
        );
        d.as_ref()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    };
    let mut out = vec![0u8];
    out.extend(b"MessageObject\0");
    for key in ["BB3", "FF2", "3B3"] {
        out.push(1);
        out.extend(key.as_bytes());
        out.push(0);
        out.extend(hex(key).as_bytes());
        out.push(0);
    }
    out.extend([8, 8]);
    out
}

fn licenses_of(body: &[u8]) -> Vec<License> {
    Message::parse(body)
        .map(|m| {
            m.messages(2)
                .iter()
                .filter_map(|l| {
                    Some(License {
                        package: l.u32(1)?,
                        token: l.u64(17).unwrap_or(0),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Steam said no (to a call, or logging on).
#[derive(Debug)]
pub struct Refused {
    pub eresult: i32,
    pub said: String,
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&eresult_said(self.eresult))?;
        if !self.said.is_empty() {
            write!(f, " ({})", self.said)?;
        }
        Ok(())
    }
}

impl std::error::Error for Refused {}

/// The EResult Steam refused with, if it was that.
pub fn refused(e: &anyhow::Error) -> Option<i32> {
    e.downcast_ref::<Refused>().map(|r| r.eresult)
}

/// Apps' and packages' details.
#[derive(Clone, Debug, Default)]
pub struct ProductInfo {
    pub apps: HashMap<u32, Kv>,
    pub packages: HashMap<u32, Kv>,
}

/// Your licenses' packages' details: the apps and depots they give you.
pub async fn owned(cm: &mut Cm) -> Result<(HashSet<u32>, HashSet<u32>)> {
    let licenses = cm.licenses().await?;
    let mut apps = HashSet::new();
    let mut depots = HashSet::new();
    let packages: Vec<(u32, u64)> = licenses.iter().map(|l| (l.package, l.token)).collect();
    for chunk in packages.chunks(400) {
        let info = cm.product_info(&[], chunk).await?;
        for p in info.packages.values() {
            for a in p.get("appids").into_iter().flat_map(|a| a.values()) {
                apps.extend(a.parse::<u32>().ok());
            }
            for d in p.get("depotids").into_iter().flat_map(|d| d.values()) {
                depots.extend(d.parse::<u32>().ok());
            }
        }
    }
    Ok((apps, depots))
}

/// The games (apps) you own, as your licenses say (your profile's games
/// can be private; this can't).
pub async fn owned_apps(http: &reqwest::Client, login: &Login) -> Result<Vec<u32>> {
    let mut cm = Cm::connect(http).await?;
    cm.log_on(login.steamid, &login.refresh, &login.account)
        .await
        .map_err(signed_in_again)?;
    let (apps, _) = owned(&mut cm).await?;
    cm.log_off().await;
    let mut apps: Vec<u32> = apps.into_iter().collect();
    apps.sort_unstable();
    Ok(apps)
}

/// A logon refused for its token: said as signing in again.
pub fn signed_in_again(e: anyhow::Error) -> anyhow::Error {
    match refused(&e) {
        Some(5 | 15 | 26 | 27) => anyhow::anyhow!(
            "Steam didn't take the sign-in Ichioshi kept ({}): sign in to Steam again (Settings › Lists)",
            e
        ),
        _ => e,
    }
}

// ── Signing in ──────────────────────────────────────────────────────────

/// Signed in: whose account, and the refresh token logging on uses.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Login {
    pub account: String,
    pub steamid: u64,
    pub refresh: String,
}

/// What Steam Guard asks for, signing in.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Guard {
    /// A code from Steam's app.
    pub app_code: bool,
    /// An approval in Steam's app.
    pub app_approval: bool,
    /// A code emailed (to an address at this domain).
    pub email_code: Option<String>,
    /// A link in an email followed.
    pub email_approval: bool,
}

/// A sign-in under way, as the page shows it and acts on it.
#[derive(Debug, Default)]
pub struct SignIn {
    pub cancel: AtomicBool,
    pub state: Mutex<SignInState>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SignInState {
    /// What Steam Guard asks for (none: nothing yet).
    pub guard: Option<Guard>,
    /// A code typed, to be sent.
    pub code: Option<String>,
    /// The code sent was wrong.
    pub wrong_code: bool,
    /// A code's being checked.
    pub checking: bool,
}

/// RSA (PKCS #1 v1.5) encryption with Steam's key for your password.
fn rsa_encrypt(modulus_hex: &str, exponent_hex: &str, message: &[u8]) -> Result<Vec<u8>> {
    use num_bigint::BigUint;
    use ring::rand::SecureRandom;
    let n = BigUint::parse_bytes(modulus_hex.trim().as_bytes(), 16)
        .context("Steam's key wasn't readable")?;
    let e = BigUint::parse_bytes(exponent_hex.trim().as_bytes(), 16)
        .context("Steam's key wasn't readable")?;
    let k = n.bits().div_ceil(8) as usize;
    if message.len() + 11 > k {
        bail!("the password is too long");
    }
    let mut em = vec![0u8; k];
    em[1] = 2;
    let pad = k - 3 - message.len();
    let rng = ring::rand::SystemRandom::new();
    let mut filled = 0;
    while filled < pad {
        let mut b = [0u8; 64];
        rng.fill(&mut b)
            .map_err(|_| anyhow::anyhow!("no randomness"))?;
        for x in b.into_iter().filter(|x| *x != 0) {
            if filled < pad {
                em[2 + filled] = x;
                filled += 1;
            }
        }
    }
    em[k - message.len()..].copy_from_slice(message);
    let c = BigUint::from_bytes_be(&em).modpow(&e, &n).to_bytes_be();
    let mut out = vec![0u8; k - c.len()];
    out.extend(c);
    Ok(out)
}

/// Sign in to Steam with your account name and password, as its client
/// does: Steam Guard's code (typed into `progress`) or an approval in
/// Steam's app waited for. The refresh token it gives back.
pub async fn sign_in(
    http: &reqwest::Client,
    account: &str,
    password: &str,
    progress: Arc<SignIn>,
) -> Result<Login> {
    use base64::Engine;
    let mut cm = Cm::connect(http).await?;
    let key = cm
        .call(
            "Authentication.GetPasswordRSAPublicKey#1",
            Writer::new().string(1, account).finish(),
        )
        .await?;
    let key = Message::parse(&key)?;
    let encrypted = rsa_encrypt(
        &key.string(1).unwrap_or_default(),
        &key.string(2).unwrap_or_default(),
        password.as_bytes(),
    )?;
    let device = Writer::new()
        .string(1, "Ichioshi")
        .varint(2, 1)
        .int32(3, OS_TYPE as i32)
        .varint(4, 1);
    let begin = Writer::new()
        .string(1, "Ichioshi")
        .string(2, account)
        .string(
            3,
            &base64::engine::general_purpose::STANDARD.encode(encrypted),
        )
        .varint(4, key.u64(3).unwrap_or(0))
        .bool(5, true)
        // (Steam's client's kind of sign-in: one its CMs log on with.)
        .varint(6, 1)
        .varint(7, 1)
        .string(8, "Client")
        .message(9, device)
        .finish();
    let begun = cm
        .call("Authentication.BeginAuthSessionViaCredentials#1", begin)
        .await?;
    let begun = Message::parse(&begun)?;
    let mut client = begun.u64(1).context("Steam didn't start signing in")?;
    let request = begun.bytes(2).unwrap_or_default().to_vec();
    let steamid = begun.u64(5).unwrap_or(0);
    let every = begun
        .float(3)
        .filter(|i| *i > 0.0 && *i < 60.0)
        .unwrap_or(5.0);
    let mut guard = Guard::default();
    let mut none_needed = false;
    for c in begun.messages(4) {
        match c.u32(1).unwrap_or(0) {
            1 => none_needed = true,
            2 => guard.email_code = Some(c.string(2).unwrap_or_default()),
            3 => guard.app_code = true,
            4 => guard.app_approval = true,
            5 => guard.email_approval = true,
            _ => {}
        }
    }
    if !none_needed {
        progress.state.lock().unwrap().guard = Some(guard.clone());
    }
    let deadline = Instant::now() + Duration::from_secs(5 * 60);
    let mut next_poll = Instant::now();
    loop {
        if progress.cancel.load(Ordering::Relaxed) {
            cm.log_off().await;
            bail!("signing in to Steam was cancelled");
        }
        if Instant::now() > deadline {
            bail!("Steam's sign-in timed out: sign in again");
        }
        let typed = {
            let mut s = progress.state.lock().unwrap();
            let c = s.code.take();
            if c.is_some() {
                s.checking = true;
            }
            c
        };
        if let Some(code) = typed {
            let kind = if guard.email_code.is_some() && !guard.app_code {
                2
            } else {
                3
            };
            let body = Writer::new()
                .varint(1, client)
                .fixed64(2, steamid)
                .string(3, code.trim())
                .varint(4, kind)
                .finish();
            let r = cm
                .call("Authentication.UpdateAuthSessionWithSteamGuardCode#1", body)
                .await;
            let mut s = progress.state.lock().unwrap();
            s.checking = false;
            match r {
                Ok(_) => {
                    s.wrong_code = false;
                    next_poll = Instant::now();
                }
                Err(e) if matches!(refused(&e), Some(65 | 88)) => s.wrong_code = true,
                Err(e) => return Err(e),
            }
        }
        if Instant::now() >= next_poll {
            let body = Writer::new().varint(1, client).bytes(2, &request).finish();
            let polled = match cm
                .call("Authentication.PollAuthSessionStatus#1", body)
                .await
            {
                Ok(p) => p,
                Err(e) if matches!(refused(&e), Some(9 | 27)) => {
                    bail!("Steam's sign-in timed out: sign in again")
                }
                Err(e) => return Err(e),
            };
            let polled = Message::parse(&polled)?;
            if let Some(c) = polled.u64(1).filter(|c| *c != 0) {
                client = c;
            }
            if let Some(refresh) = polled.string(3).filter(|r| !r.is_empty()) {
                cm.log_off().await;
                return Ok(Login {
                    account: polled
                        .string(6)
                        .filter(|a| !a.is_empty())
                        .unwrap_or_else(|| account.to_owned()),
                    steamid: steamid_of_token(&refresh).unwrap_or(steamid),
                    refresh,
                });
            }
            next_poll = Instant::now() + Duration::from_secs_f32(every);
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

/// The Steam ID a refresh token is for (its JWT's "sub").
pub fn steamid_of_token(token: &str) -> Option<u64> {
    use base64::Engine;
    let payload = token.split('.').nth(1)?;
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(payload.trim_end_matches('='))
        .ok()?;
    let v: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    v["sub"].as_str()?.parse().ok()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A test RSA key (1024 bits): its modulus and private exponent.
    const N: &str = "B8457E6619BD982B6017B83101A93575A5CD36CFF0D3B99A9AAD9EB52355FF55369C7372759CB62998AFFF0D2D968E87088306902BD4DA20FA45C6D5E64EBC2234DEEDEA7CF2425167EB3E6E9581BF0A35BAA0C5486EE7A47C6D1CDDCF7542933670E2C58EF3C9826C8391241AA7C7947DC1A67D4F4E38ED24FA03CF3E4DDE89";
    const D: &str = "1761DA142298084318C269C0EE310673934262FE27D4F5EC444C5BA32884B50D9F0C6329D6FAB7B2B7893D97F27CF440F6378A11A93E2D1F9A225884B3E0B1C67E24D8B0E59BA8C65BEF026FB11C43B46130397E0B5A4C440A3FA213B03611A6D8385265732527A8301F002B8E4F944AE661392B794B722FA628D58B64D07801";

    /// Decrypting what was encrypted for Steam (with the key's other half):
    /// the password, padded as PKCS #1 v1.5 says.
    pub(crate) fn rsa_decrypt(c: &[u8]) -> Vec<u8> {
        use num_bigint::BigUint;
        let n = BigUint::parse_bytes(N.as_bytes(), 16).unwrap();
        let d = BigUint::parse_bytes(D.as_bytes(), 16).unwrap();
        let m = BigUint::from_bytes_be(c).modpow(&d, &n).to_bytes_be();
        // (Its leading 0 is gone: 02, the padding, 0, the message.)
        assert_eq!(m[0], 2);
        let zero = m.iter().position(|b| *b == 0).unwrap();
        assert!(zero >= 9, "at least 8 bytes of padding");
        m[zero + 1..].to_vec()
    }

    pub(crate) const TEST_N: &str = N;

    #[test]
    fn encrypts_the_password_for_steam() {
        let c = rsa_encrypt(N, "010001", b"hunter2").unwrap();
        assert_eq!(c.len(), 128);
        assert_eq!(rsa_decrypt(&c), b"hunter2");
        assert_ne!(
            c,
            rsa_encrypt(N, "010001", b"hunter2").unwrap(),
            "padded at random"
        );
    }

    #[test]
    fn writes_and_reads_cm_messages() {
        let p = Packet {
            emsg: emsg::LOGON,
            header: Header {
                steamid: 76561198000000417,
                session: 7,
                job_source: 3,
                ..Default::default()
            },
            body: vec![8, 1],
        };
        let b = p.encode();
        assert_eq!(&b[..4], (5514u32 | PROTO).to_le_bytes());
        assert_eq!(Packet::decode(&b).unwrap().unwrap(), p);
        // Not a protobuf message: passed over.
        assert_eq!(Packet::decode(&[0x2a, 3, 0, 0, 0, 0, 0, 0]).unwrap(), None);
        // A Multi's messages, gzipped.
        use std::io::Write;
        let mut inner = Vec::new();
        for m in [b"one".as_slice(), b"three"] {
            inner.extend((m.len() as u32).to_le_bytes());
            inner.extend(m);
        }
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        gz.write_all(&inner).unwrap();
        let body = Writer::new()
            .varint(1, inner.len() as u64)
            .bytes(2, &gz.finish().unwrap())
            .finish();
        assert_eq!(
            unpack_multi(&body).unwrap(),
            [b"one".to_vec(), b"three".to_vec()]
        );
        let token = format!(
            "eyJhbGciOiJFZERTQSJ9.{}.sig",
            base64::Engine::encode(
                &base64::engine::general_purpose::URL_SAFE_NO_PAD,
                br#"{"iss":"steam","sub":"76561198000000417","aud":["client","web"]}"#
            )
        );
        assert_eq!(steamid_of_token(&token), Some(76561198000000417));
    }
}
