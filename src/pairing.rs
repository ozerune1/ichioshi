//! Pairing two devices, to bring linked accounts from one to the other
//! (`crate::app::devices_ui`), over iroh as watch parties are.
//!
//! One device shows a code (8 letters and numbers, and a QR code of it);
//! the other types or scans it in. The code is worked out, slowly on
//! purpose, into the showing device's iroh key and a secret: the other
//! device can only reach the device that shows the code (the connection
//! is encrypted to that key, so a relay in between sees nothing), and it
//! proves it has the code with the secret. One side sends and the other
//! gets: each says which it is, and two senders (or two getters) are
//! turned away. A code works once, for ten minutes.
//!
//! Messages are JSON, a line each, on one QUIC stream.

use std::time::{Duration, Instant};

use anyhow::{Context, anyhow, bail};
use iroh::endpoint::{Connection, RecvStream, SendStream};
use iroh::{Endpoint, EndpointAddr};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
use tokio::sync::oneshot;

use crate::party;

/// The protocol, in the connection's handshake.
pub const ALPN: &[u8] = b"ichioshi/pair/1";

/// The longest message read (the accounts, with stores' sessions, can be
/// big).
const MAX_LINE: u64 = 32 << 20;

/// How long a code is: 40 bits, more than enough for ten minutes.
pub const CODE_LEN: usize = 8;

/// Crockford's base 32, as watch party codes: easy to say and type.
const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// What a QR code of a pairing code says before the code (all of it in
/// the QR code's alphanumeric set, so the QR code is small).
pub const QR_PREFIX: &str = "ICHIOSHI-PAIR:";

/// How long a code is shown before it's given up on.
pub const WAIT: Duration = Duration::from_secs(600);

/// Which way the accounts go, from this device's side.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Role {
    /// This device's accounts go to the other device.
    Send,
    /// The other device's accounts come here.
    Get,
}

/// A pairing code, and what it stands for: the showing device's iroh key
/// and the secret the other device proves it has the code with.
#[derive(Clone, Debug, PartialEq)]
pub struct Code {
    /// As `normalize` gives it: 8 characters, no dash.
    pub code: String,
    key: [u8; 32],
    secret: [u8; 32],
}

impl Code {
    /// A new, random code. (Slow: a tenth of a second or so.)
    pub fn random() -> Self {
        use ring::rand::SecureRandom;
        let mut bytes = [0u8; CODE_LEN];
        ring::rand::SystemRandom::new()
            .fill(&mut bytes)
            .expect("the system's random numbers");
        let code: String = bytes
            .iter()
            .map(|b| ALPHABET[(*b & 31) as usize] as char)
            .collect();
        Self::from_code(&code)
    }

    /// What a code (as `normalize` gives it) stands for. (Slow on purpose.)
    pub fn from_code(code: &str) -> Self {
        let mut out = [0u8; 64];
        ring::pbkdf2::derive(
            ring::pbkdf2::PBKDF2_HMAC_SHA256,
            std::num::NonZeroU32::new(100_000).unwrap(),
            b"ichioshi pairing 1",
            code.as_bytes(),
            &mut out,
        );
        Self {
            code: code.to_owned(),
            key: out[..32].try_into().unwrap(),
            secret: out[32..].try_into().unwrap(),
        }
    }

    /// A code as typed or scanned: the QR code's prefix, spaces and dashes
    /// left out, any case, and the look-alikes read as what they look like
    /// (O as 0, I and L as 1).
    pub fn normalize(text: &str) -> Result<String, String> {
        let text = text.trim();
        let text = match text.get(..QR_PREFIX.len()) {
            Some(p) if p.eq_ignore_ascii_case(QR_PREFIX) => &text[QR_PREFIX.len()..],
            _ => text,
        };
        let code: String = text
            .chars()
            .filter(|c| !c.is_whitespace() && *c != '-')
            .map(|c| match c.to_ascii_uppercase() {
                'O' => '0',
                'I' | 'L' => '1',
                c => c,
            })
            .collect();
        if code.chars().count() == CODE_LEN && code.bytes().all(|b| ALPHABET.contains(&b)) {
            Ok(code)
        } else {
            Err(format!(
                "The other device's code is {CODE_LEN} letters and numbers, like ABCD-1234"
            ))
        }
    }

    /// The code to show: "ABCD-EFGH".
    pub fn shown(&self) -> String {
        let (a, b) = self.code.split_at(self.code.len() / 2);
        format!("{a}-{b}")
    }

    /// What the QR code says.
    pub fn qr_text(&self) -> String {
        format!("{QR_PREFIX}{}", self.code)
    }

    /// The QR code, as an SVG (black on white, with its quiet zone).
    pub fn qr_svg(&self) -> String {
        use qrcode::render::svg;
        match qrcode::QrCode::with_error_correction_level(self.qr_text(), qrcode::EcLevel::M) {
            Ok(qr) => qr
                .render::<svg::Color>()
                .min_dimensions(240, 240)
                .dark_color(svg::Color("#000000"))
                .light_color(svg::Color("#ffffff"))
                .build(),
            Err(e) => {
                tracing::warn!("couldn't make the pairing QR code: {e}");
                String::new()
            }
        }
    }

    fn key(&self) -> iroh::SecretKey {
        iroh::SecretKey::from_bytes(&self.key)
    }

    /// The showing device's iroh ID: what the other device looks up.
    fn id(&self) -> iroh::EndpointId {
        self.key().public()
    }
}

/// What's said, a line each.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
enum Line {
    /// The device that typed the code: its proof, its name, and its side.
    Hello {
        secret: [u8; 32],
        name: String,
        role: Role,
    },
    /// The showing device: its name, and its side.
    Welcome { name: String, role: Role },
    /// Turned away, and why.
    No { why: String },
    /// The accounts, from the sending side.
    Accounts { data: serde_json::Value },
    /// The getting side has them.
    Got,
}

/// How it went: the other device's name, and what came from it (when this
/// device was getting).
#[derive(Debug)]
pub struct Done {
    pub peer: String,
    pub got: Option<serde_json::Value>,
}

fn same(a: &[u8; 32], b: &[u8; 32]) -> bool {
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

async fn send_line(send: &mut SendStream, msg: &Line) -> anyhow::Result<()> {
    let mut line = serde_json::to_vec(msg)?;
    line.push(b'\n');
    send.write_all(&line).await?;
    Ok(())
}

async fn read_line(recv: &mut BufReader<RecvStream>) -> anyhow::Result<Option<Line>> {
    let mut line = Vec::new();
    let n = recv.take(MAX_LINE).read_until(b'\n', &mut line).await?;
    if n == 0 {
        return Ok(None);
    }
    if line.last() != Some(&b'\n') {
        bail!("a message too long, or cut off");
    }
    Ok(Some(
        serde_json::from_slice(&line).context("a message it couldn't read")?,
    ))
}

/// Why two devices on the same side can't pair, said to the one that
/// typed the code (`role`: both devices').
fn same_side(role: Role) -> String {
    match role {
        Role::Send => {
            "The other device is also set to copy its accounts. Choose “Get accounts” on \
                       one of them"
                .to_owned()
        }
        Role::Get => "The other device is also set to get accounts. Choose “Copy accounts” on the \
                      one that has them"
            .to_owned(),
    }
}

/// The accounts, one way: sent (and its receipt waited for), or got (and
/// its receipt sent).
async fn exchange(
    role: Role,
    conn: &Connection,
    send: &mut SendStream,
    recv: &mut BufReader<RecvStream>,
    payload: Option<serde_json::Value>,
) -> anyhow::Result<Option<serde_json::Value>> {
    match role {
        Role::Send => {
            let data = payload.context("nothing to send")?;
            send_line(send, &Line::Accounts { data }).await?;
            match tokio::time::timeout(Duration::from_secs(60), read_line(recv)).await {
                Ok(Ok(Some(Line::Got))) => {
                    conn.close(0u32.into(), b"done");
                    Ok(None)
                }
                Ok(Ok(Some(Line::No { why }))) => bail!("{why}"),
                Ok(Ok(_)) | Ok(Err(_)) => bail!(
                    "the other device didn't confirm that it \
                                                 received them"
                ),
                Err(_) => bail!("the other device didn't answer"),
            }
        }
        Role::Get => {
            let data = match tokio::time::timeout(Duration::from_secs(120), read_line(recv)).await {
                Ok(Ok(Some(Line::Accounts { data }))) => data,
                Ok(Ok(Some(Line::No { why }))) => bail!("{why}"),
                Ok(Ok(_)) | Ok(Err(_)) => bail!("the other device didn't send its accounts"),
                Err(_) => bail!("the other device took too long to send its accounts"),
            };
            send_line(send, &Line::Got).await?;
            // The sender closes once it has the receipt.
            let _ = tokio::time::timeout(Duration::from_secs(5), conn.closed()).await;
            Ok(Some(data))
        }
    }
}

/// A code being shown, waiting for the other device.
pub struct Showing {
    pub code: Code,
    role: Role,
    endpoint: Endpoint,
}

impl Showing {
    /// A new code, ready to be shown (on a relay, and published, first).
    pub async fn start(role: Role) -> anyhow::Result<Self> {
        let code = tokio::task::spawn_blocking(Code::random).await?;
        let endpoint = party::endpoint_for(ALPN, Some(code.key()), true).await?;
        if party::local() {
            party::local_lookup().add_endpoint_info(endpoint.addr());
        } else {
            let _ = tokio::time::timeout(Duration::from_secs(8), endpoint.online()).await;
        }
        Ok(Self {
            code,
            role,
            endpoint,
        })
    }

    /// Wait for the other device (ten minutes at most, or until `cancel`),
    /// as `name`, sending `payload` when this side sends. Devices that don't
    /// have the code, or chose the same side, are turned away and the wait
    /// goes on.
    pub async fn finish(
        self,
        name: String,
        payload: Option<serde_json::Value>,
        mut cancel: oneshot::Receiver<()>,
    ) -> anyhow::Result<Done> {
        let deadline = tokio::time::sleep(WAIT);
        tokio::pin!(deadline);
        let result = loop {
            tokio::select! {
                _ = &mut deadline => {
                    break Err(anyhow!("No device entered the code within 10 minutes"));
                }
                _ = &mut cancel => break Err(anyhow!("Canceled")),
                incoming = self.endpoint.accept() => {
                    let Some(incoming) = incoming else {
                        break Err(anyhow!("The connection closed"));
                    };
                    let Ok(conn) = incoming.await else { continue };
                    let served = tokio::time::timeout(
                        Duration::from_secs(180),
                        serve(&conn, &self.code, self.role, &name, payload.clone()),
                    )
                    .await;
                    match served {
                        Ok(Ok(done)) => break Ok(done),
                        Ok(Err(e)) => tracing::info!("pairing: {e:#}"),
                        Err(_) => tracing::info!("pairing: the other device took too long"),
                    }
                }
            }
        };
        if party::local() {
            party::local_lookup().remove_endpoint_info(self.endpoint.id());
        }
        self.endpoint.close().await;
        result
    }
}

/// The device that typed the code, at the showing device's end.
async fn serve(
    conn: &Connection,
    code: &Code,
    role: Role,
    name: &str,
    payload: Option<serde_json::Value>,
) -> anyhow::Result<Done> {
    let (mut send, recv) = conn.accept_bi().await?;
    let mut recv = BufReader::new(recv);
    let hello = tokio::time::timeout(Duration::from_secs(15), read_line(&mut recv))
        .await
        .map_err(|_| anyhow!("said nothing"))??;
    let (peer, theirs) = match hello {
        Some(Line::Hello {
            secret,
            name,
            role: theirs,
        }) if same(&secret, &code.secret) => (party::clean_name(&name), theirs),
        _ => {
            conn.close(1u32.into(), b"wrong code");
            bail!("a device without the code");
        }
    };
    if theirs == role {
        send_line(
            &mut send,
            &Line::No {
                why: same_side(role),
            },
        )
        .await?;
        tokio::time::sleep(Duration::from_millis(300)).await;
        conn.close(2u32.into(), b"same side");
        bail!("{peer} chose the same side");
    }
    send_line(
        &mut send,
        &Line::Welcome {
            name: name.to_owned(),
            role,
        },
    )
    .await?;
    let got = exchange(role, conn, &mut send, &mut recv, payload).await?;
    Ok(Done { peer, got })
}

/// Pair with the device showing `code`, as `name`, on side `role`
/// (sending `payload` when that's sending).
pub async fn connect(
    code: &Code,
    role: Role,
    name: &str,
    payload: Option<serde_json::Value>,
) -> anyhow::Result<Done> {
    let endpoint = party::endpoint_for(ALPN, None, false).await?;
    let result = connected(&endpoint, code, role, name, payload).await;
    endpoint.close().await;
    result
}

async fn connected(
    endpoint: &Endpoint,
    code: &Code,
    role: Role,
    name: &str,
    payload: Option<serde_json::Value>,
) -> anyhow::Result<Done> {
    // The showing device has published where it is (one that's just
    // started may not be findable for a moment): try for a while.
    let other = EndpointAddr::new(code.id());
    let patience = Duration::from_secs(if party::local() { 2 } else { 20 });
    let until = Instant::now() + patience;
    let conn = loop {
        match tokio::time::timeout(
            Duration::from_secs(20),
            endpoint.connect(other.clone(), ALPN),
        )
        .await
        {
            Ok(Ok(conn)) => break conn,
            Ok(Err(e)) if Instant::now() >= until => {
                tracing::info!("pairing: {e}");
                bail!(
                    "No device is showing that code. Check that it's correct and still on screen"
                );
            }
            Ok(Err(_)) => tokio::time::sleep(Duration::from_secs(2)).await,
            Err(_) => {
                bail!("Couldn't reach the other device. Check that its code is still on screen")
            }
        }
    };
    let (mut send, recv) = conn.open_bi().await?;
    let mut recv = BufReader::new(recv);
    send_line(
        &mut send,
        &Line::Hello {
            secret: code.secret,
            name: name.to_owned(),
            role,
        },
    )
    .await?;
    let peer = match tokio::time::timeout(Duration::from_secs(30), read_line(&mut recv)).await {
        Ok(Ok(Some(Line::Welcome { name, .. }))) => party::clean_name(&name),
        Ok(Ok(Some(Line::No { why }))) => bail!("{why}"),
        Ok(Ok(_)) | Ok(Err(_)) => bail!("The other device refused the connection"),
        Err(_) => bail!("The other device didn't answer"),
    };
    let got = exchange(role, &conn, &mut send, &mut recv, payload).await?;
    Ok(Done { peer, got })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn codes_read_as_typed_or_scanned() {
        let code = Code::random();
        assert_eq!(code.code.len(), CODE_LEN);
        assert_eq!(code.shown().len(), CODE_LEN + 1);
        assert_eq!(Code::normalize(&code.shown()).unwrap(), code.code);
        assert_eq!(Code::normalize(&code.qr_text()).unwrap(), code.code);
        assert_eq!(
            Code::normalize(" ichioshi-pair:abcd-efgh ").unwrap(),
            "ABCDEFGH"
        );
        assert_eq!(Code::normalize("0ILo 2345").unwrap(), "01102345");
        assert!(Code::normalize("ABCD").is_err());
        assert!(Code::normalize("ABCD-EFGU").is_err());
        assert!(Code::normalize("https://example.com/x").is_err());
    }

    #[test]
    fn the_same_code_stands_for_the_same_device() {
        let a = Code::from_code("ABCDEFGH");
        assert_eq!(a, Code::from_code("ABCDEFGH"));
        assert_ne!(a.id(), Code::from_code("ABCDEFGJ").id());
    }

    #[test]
    fn the_qr_code_is_an_svg() {
        let svg = Code::from_code("ABCDEFGH").qr_svg();
        assert!(svg.contains("<svg"), "{svg}");
    }

    async fn pair(shown: Role, typed: Role) -> (anyhow::Result<Done>, anyhow::Result<Done>, Code) {
        let showing = Showing::start(shown).await.unwrap();
        let code = showing.code.clone();
        let (_keep, cancel) = oneshot::channel();
        let payload = |role: Role, who: &str| (role == Role::Send).then(|| json!({ "from": who }));
        let waiting = tokio::spawn(showing.finish("Desk".into(), payload(shown, "desk"), cancel));
        let typed_in = connect(&code, typed, "Phone", payload(typed, "phone")).await;
        if typed_in.is_err() {
            drop(_keep);
        }
        let shown_done = tokio::time::timeout(Duration::from_secs(5), waiting)
            .await
            .map(|r| r.unwrap())
            .unwrap_or_else(|_| Err(anyhow!("still waiting")));
        (shown_done, typed_in, code)
    }

    #[tokio::test]
    async fn the_device_showing_the_code_sends() {
        let (shown, typed, _) = pair(Role::Send, Role::Get).await;
        let (shown, typed) = (shown.unwrap(), typed.unwrap());
        assert_eq!(shown.peer, "Phone");
        assert!(shown.got.is_none());
        assert_eq!(typed.peer, "Desk");
        assert_eq!(typed.got, Some(json!({"from": "desk"})));
    }

    #[tokio::test]
    async fn the_device_typing_the_code_sends() {
        let (shown, typed, _) = pair(Role::Get, Role::Send).await;
        let (shown, typed) = (shown.unwrap(), typed.unwrap());
        assert_eq!(shown.got, Some(json!({"from": "phone"})));
        assert!(typed.got.is_none());
    }

    #[tokio::test]
    async fn two_senders_are_turned_away() {
        let (shown, typed, _) = pair(Role::Send, Role::Send).await;
        let e = typed.unwrap_err().to_string();
        assert!(e.contains("Get accounts"), "{e}");
        // Still waiting for the right device.
        assert!(shown.is_err());
    }

    #[tokio::test]
    async fn a_wrong_code_is_turned_away() {
        let showing = Showing::start(Role::Send).await.unwrap();
        let forged = Code {
            secret: [7; 32],
            ..showing.code.clone()
        };
        let (keep, cancel) = oneshot::channel();
        let waiting = tokio::spawn(showing.finish("Desk".into(), Some(json!({})), cancel));
        assert!(connect(&forged, Role::Get, "Eve", None).await.is_err());
        let _ = keep.send(());
        assert_eq!(waiting.await.unwrap().unwrap_err().to_string(), "Canceled");
    }

    #[tokio::test]
    async fn a_code_nobody_shows_finds_nobody() {
        let e = connect(&Code::random(), Role::Get, "Phone", None)
            .await
            .unwrap_err();
        assert!(e.to_string().contains("No device is showing"), "{e}");
    }
}
