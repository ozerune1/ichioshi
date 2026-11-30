//! A stand-in for Steam, for tests: a CM (over a WebSocket) that signs you
//! in (with Steam Guard's code), logs you on, and answers for your
//! licenses, an app's details, its depots' keys and manifests' codes and
//! its content servers; and the content servers themselves (with the web
//! API's list of CMs), as a mock web server.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use futures_util::{SinkExt, StreamExt};
use tokio_tungstenite::tungstenite::Message as Ws;

use super::protobuf::{Message, Writer};
use super::steam_cm::{Header, Packet, emsg};
use super::steam_depot::{self, Chunk};
use crate::mock_http::{Resp, mock};

pub const ACCOUNT: &str = "reader";
pub const PASSWORD: &str = "hunter2";
pub const CODE: &str = "ABCDE";
pub const STEAMID: u64 = 76561198000000417;
pub const APP: u32 = 500140;
pub const KEY: [u8; 32] = [5; 32];

/// A refresh token, as Steam's are (a JWT, its "sub" whose it is).
pub fn refresh_token() -> String {
    use base64::Engine;
    let b = |s: &str| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(s);
    format!(
        "{}.{}.sig",
        b(r#"{"alg":"EdDSA"}"#),
        b(&format!(r#"{{"sub":"{STEAMID}","aud":["client","web"]}}"#))
    )
}

/// The game's files: its program (two chunks), its readme (another depot).
pub fn files() -> Vec<(&'static str, Vec<u8>)> {
    vec![
        ("Lamp/Lamp.exe", b"MZ a game of a long night ".repeat(300)),
        ("readme.txt", b"Read me first.".to_vec()),
    ]
}

/// What the fake Steam saw.
#[derive(Default)]
pub struct Seen {
    pub logons: AtomicUsize,
    pub approved: AtomicBool,
    pub calls: Mutex<Vec<String>>,
}

pub struct Fake {
    /// The web base (steam::BASE): the CM list's and content servers'.
    pub base: String,
    pub seen: Arc<Seen>,
}

fn reply(to: &Packet, emsg: u32, eresult: i32, body: Vec<u8>) -> Packet {
    Packet {
        emsg,
        header: Header {
            job_target: to.header.job_source,
            eresult,
            steamid: STEAMID,
            session: 99,
            ..Default::default()
        },
        body,
    }
}

/// Package 1207 (yours): the app and its depots, in binary KeyValues.
fn package() -> Vec<u8> {
    let mut b = 1207u32.to_le_bytes().to_vec();
    b.push(0);
    b.extend(b"1207\0");
    b.push(0);
    b.extend(b"appids\0");
    b.push(2);
    b.extend(b"0\0");
    b.extend((APP as i32).to_le_bytes());
    b.push(8);
    b.push(0);
    b.extend(b"depotids\0");
    for (i, d) in [500141i32, 500145, 500143].iter().enumerate() {
        b.push(2);
        b.extend(format!("{i}\0").as_bytes());
        b.extend(d.to_le_bytes());
    }
    b.extend([8, 8, 8]);
    b
}

/// A Multi message (gzipped), as Steam sends a few at once.
fn multi(inner: &[Packet]) -> Packet {
    use std::io::Write;
    let mut raw = Vec::new();
    for p in inner {
        let e = p.encode();
        raw.extend((e.len() as u32).to_le_bytes());
        raw.extend(e);
    }
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    gz.write_all(&raw).unwrap();
    Packet {
        emsg: emsg::MULTI,
        header: Header::default(),
        body: Writer::new()
            .varint(1, raw.len() as u64)
            .bytes(2, &gz.finish().unwrap())
            .finish(),
    }
}

/// One CM connection's answers.
fn answer(p: &Packet, seen: &Seen, cdn: &str) -> Vec<Packet> {
    let m = Message::parse(&p.body).unwrap();
    match p.emsg {
        emsg::SERVICE_METHOD_CALL | emsg::SERVICE_METHOD_CALL_NON_AUTHED => {
            let name = p.header.job_name.as_str();
            seen.calls.lock().unwrap().push(name.to_owned());
            let ok = |body: Writer| vec![reply(p, emsg::SERVICE_METHOD_RESPONSE, 1, body.finish())];
            let no = |e: i32| vec![reply(p, emsg::SERVICE_METHOD_RESPONSE, e, Vec::new())];
            // (Signing in: before logging on; the rest after.)
            let authed = p.emsg == emsg::SERVICE_METHOD_CALL;
            match name {
                "Authentication.GetPasswordRSAPublicKey#1" if !authed => {
                    assert_eq!(m.string(1).as_deref(), Some(ACCOUNT));
                    ok(Writer::new()
                        .string(1, super::steam_cm::tests::TEST_N)
                        .string(2, "010001")
                        .varint(3, 1234))
                }
                "Authentication.BeginAuthSessionViaCredentials#1" if !authed => {
                    use base64::Engine;
                    let enc = base64::engine::general_purpose::STANDARD
                        .decode(m.string(3).unwrap())
                        .unwrap();
                    let password = super::steam_cm::tests::rsa_decrypt(&enc);
                    if m.string(2).as_deref() != Some(ACCOUNT) || password != PASSWORD.as_bytes() {
                        return no(5);
                    }
                    assert_eq!(m.u64(4), Some(1234), "the key's timestamp");
                    assert_eq!(m.u32(6), Some(1), "Steam's client's kind of sign-in");
                    ok(Writer::new()
                        .varint(1, 42)
                        .bytes(2, b"request")
                        .float(3, 0.1)
                        .message(4, Writer::new().varint(1, 3))
                        .message(4, Writer::new().varint(1, 4))
                        .varint(5, STEAMID))
                }
                "Authentication.UpdateAuthSessionWithSteamGuardCode#1" if !authed => {
                    assert_eq!(
                        (m.u64(1), m.u64(2), m.u32(4)),
                        (Some(42), Some(STEAMID), Some(3))
                    );
                    if m.string(3).as_deref() != Some(CODE) {
                        return no(88);
                    }
                    seen.approved.store(true, Ordering::Relaxed);
                    ok(Writer::new())
                }
                "Authentication.PollAuthSessionStatus#1" if !authed => {
                    assert_eq!(m.bytes(2), Some(&b"request"[..]));
                    if seen.approved.load(Ordering::Relaxed) {
                        ok(Writer::new()
                            .string(3, &refresh_token())
                            .string(4, "access")
                            .string(6, ACCOUNT))
                    } else {
                        ok(Writer::new())
                    }
                }
                "ContentServerDirectory.GetManifestRequestCode#1" if authed => {
                    assert_eq!(m.u32(1), Some(APP));
                    assert_eq!(m.string(4).as_deref(), Some("public"));
                    ok(Writer::new().varint(1, 555))
                }
                "ContentServerDirectory.GetServersForSteamPipe#1" if authed => ok(Writer::new()
                    .message(
                        1,
                        Writer::new()
                            .string(1, "SteamCache")
                            .string(8, "nowhere.invalid")
                            .float(5, 9.0)
                            .varint(13, 1),
                    )
                    .message(
                        1,
                        Writer::new()
                            .string(1, "SteamCache")
                            .string(8, cdn)
                            .float(5, 1.0),
                    )),
                other => panic!("unexpected call {other} (logged on: {authed})"),
            }
        }
        emsg::LOGON => {
            seen.logons.fetch_add(1, Ordering::Relaxed);
            assert_eq!(p.header.steamid, STEAMID);
            if m.string(108) != Some(refresh_token()) {
                return vec![reply(
                    p,
                    emsg::LOGON_RESPONSE,
                    1,
                    Writer::new().int32(1, 5).finish(),
                )];
            }
            let licenses = Writer::new().message(2, Writer::new().varint(1, 1207).varint(17, 888));
            vec![
                reply(
                    p,
                    emsg::LOGON_RESPONSE,
                    1,
                    Writer::new().int32(1, 1).int32(3, 9).finish(),
                ),
                multi(&[reply(p, emsg::LICENSE_LIST, 1, licenses.finish())]),
            ]
        }
        emsg::PICS_ACCESS_TOKEN => {
            assert_eq!(m.u64s(2), [APP as u64]);
            vec![reply(
                p,
                emsg::PICS_ACCESS_TOKEN_RESPONSE,
                1,
                Writer::new()
                    .message(3, Writer::new().varint(1, APP as u64).varint(2, 4444))
                    .finish(),
            )]
        }
        emsg::PICS_PRODUCT_INFO => {
            let mut w = Writer::new();
            for pk in m.messages(1) {
                assert_eq!((pk.u32(1), pk.u64(2)), (Some(1207), Some(888)));
                w = w.message(3, Writer::new().varint(1, 1207).bytes(5, &package()));
            }
            for a in m.messages(2) {
                assert_eq!((a.u32(1), a.u64(2)), (Some(APP), Some(4444)));
                let mut text = steam_depot::tests::APP.as_bytes().to_vec();
                text.push(0);
                w = w.message(1, Writer::new().varint(1, APP as u64).bytes(5, &text));
            }
            vec![reply(p, emsg::PICS_PRODUCT_INFO_RESPONSE, 1, w.finish())]
        }
        emsg::DEPOT_KEY => {
            assert_eq!(m.u32(2), Some(APP));
            vec![reply(
                p,
                emsg::DEPOT_KEY_RESPONSE,
                1,
                Writer::new()
                    .int32(1, 1)
                    .varint(2, m.u64(1).unwrap())
                    .bytes(3, &KEY)
                    .finish(),
            )]
        }
        emsg::HELLO | emsg::HEARTBEAT | emsg::LOG_OFF => Vec::new(),
        other => panic!("unexpected message {other}"),
    }
}

/// The content servers' files: each depot's manifest, each chunk.
fn content() -> HashMap<String, Vec<u8>> {
    let mut out = HashMap::new();
    type Files = Vec<(&'static str, u32, Vec<Chunk>, u64)>;
    let mut by_depot: HashMap<(u32, u64), Files> = HashMap::new();
    for (i, (name, data)) in files().into_iter().enumerate() {
        let depot = if i == 0 { (500141, 77) } else { (500145, 81) };
        let mut chunks = Vec::new();
        for (j, part) in data.chunks(4000).enumerate() {
            let id = vec![(i * 16 + j) as u8; 20];
            let c = Chunk {
                id,
                checksum: steam_depot::adler(part),
                offset: (j * 4000) as u64,
                size: part.len() as u32,
            };
            out.insert(
                format!("/cdn/depot/{}/chunk/{}", depot.0, c.hex()),
                steam_depot::tests::encrypt(&KEY, &steam_depot::tests::vz(part)),
            );
            chunks.push(c);
        }
        // (Windows' path, as Windows depots have it.)
        let name: &'static str = Box::leak(name.replace('/', "\\").into_boxed_str());
        by_depot
            .entry(depot)
            .or_default()
            .push((name, 0, chunks, data.len() as u64));
    }
    for ((depot, gid), files) in by_depot {
        out.insert(
            format!("/cdn/depot/{depot}/manifest/{gid}/5/555"),
            steam_depot::tests::manifest(depot, gid, &KEY, &files),
        );
    }
    out
}

/// The fake Steam started (in the runtime this is called in).
pub async fn start() -> Fake {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let cm = listener.local_addr().unwrap();
    let files = content();
    let base = mock(move |req| {
        let path = req.target.split('?').next().unwrap();
        if path == "/api.steampowered.com/ISteamDirectory/GetCMListForConnect/v1/" {
            return Resp::html(
                200,
                &serde_json::json!({"response": {"serverlist": [
                    {"endpoint": "netfilter.invalid:27017", "type": "netfilter", "load": 0},
                    {"endpoint": cm.to_string(), "type": "websockets", "load": 3}]}})
                .to_string(),
            );
        }
        match files.get(path) {
            Some(b) => Resp::binary(200, b.clone()),
            None => Resp::html(404, ""),
        }
    })
    .await;
    let seen = Arc::new(Seen::default());
    let (s2, cdn) = (seen.clone(), format!("{base}/cdn"));
    tokio::spawn(async move {
        loop {
            let Ok((tcp, _)) = listener.accept().await else {
                return;
            };
            let (seen, cdn) = (s2.clone(), cdn.clone());
            tokio::spawn(async move {
                let Ok(mut ws) = tokio_tungstenite::accept_async(tcp).await else {
                    return;
                };
                while let Some(Ok(msg)) = ws.next().await {
                    let Ws::Binary(b) = msg else { continue };
                    let Some(p) = Packet::decode(&b).unwrap() else {
                        continue;
                    };
                    for out in answer(&p, &seen, &cdn) {
                        if ws.send(Ws::Binary(out.encode().into())).await.is_err() {
                            return;
                        }
                    }
                }
            });
        }
    });
    Fake { base, seen }
}

/// Signed in (Steam Guard's code wrong, then right), logged on with what
/// Steam gave back, your games read from your licenses, and a game
/// downloaded: its depots for here, their files decrypted and
/// decompressed, and how it starts.
#[test]
fn signs_in_and_downloads_a_steam_game() {
    use super::steam_cm::{self, SignIn};
    let _net = crate::mock_http::mocked();
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            *super::steam::BASE.lock().unwrap() = None;
        }
    }
    let rt = tokio::runtime::Runtime::new().unwrap();
    let fake = rt.block_on(start());
    *super::steam::BASE.lock().unwrap() = Some(fake.base.clone());
    let _reset = Reset;
    let http = reqwest::Client::new();

    // The wrong password: said.
    let e = rt
        .block_on(steam_cm::sign_in(&http, ACCOUNT, "nope", Arc::default()))
        .unwrap_err();
    assert!(e.to_string().contains("password is wrong"), "{e}");

    let progress = Arc::new(SignIn::default());
    let typing = progress.clone();
    let login = rt.block_on(async {
        let typist = tokio::spawn(async move {
            // Steam Guard asks: a wrong code, then the right one.
            loop {
                let guard = typing.state.lock().unwrap().guard.clone();
                if let Some(g) = guard {
                    assert!(g.app_code && g.app_approval && g.email_code.is_none());
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
            typing.state.lock().unwrap().code = Some("WRONG".into());
            while !typing.state.lock().unwrap().wrong_code {
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
            typing.state.lock().unwrap().code = Some(CODE.into());
        });
        let login = steam_cm::sign_in(&http, ACCOUNT, PASSWORD, progress.clone())
            .await
            .unwrap();
        typist.await.unwrap();
        login
    });
    assert_eq!(login.account, ACCOUNT);
    assert_eq!(login.steamid, STEAMID);
    assert_eq!(login.refresh, refresh_token());

    // Your games, from your licenses.
    assert_eq!(
        rt.block_on(steam_cm::owned_apps(&http, &login)).unwrap(),
        [APP]
    );

    // The game, for Windows.
    let dir = tempfile::tempdir().unwrap();
    let p = Arc::new(super::gog::Progress::default());
    let got = rt
        .block_on(steam_depot::download(
            &http,
            &login,
            APP,
            dir.path(),
            &["windows"],
            p.clone(),
        ))
        .unwrap();
    assert_eq!(got.dir, dir.path().join("Lamp Street"));
    assert_eq!(got.os, "windows");
    assert_eq!(got.exe, std::path::PathBuf::from("Lamp/Lamp.exe"));
    assert_eq!((got.args.as_str(), got.build.as_str()), ("-w", "1234"));
    for (name, data) in files() {
        assert_eq!(std::fs::read(got.dir.join(name)).unwrap(), data, "{name}");
    }
    assert_eq!(
        std::fs::read_to_string(got.dir.join("Lamp/steam_appid.txt")).unwrap(),
        APP.to_string()
    );
    assert_eq!(p.fraction(), 1.0);
    // Again: what's there whole is kept (nothing's downloaded).
    let p2 = Arc::new(super::gog::Progress::default());
    rt.block_on(steam_depot::download(
        &http,
        &login,
        APP,
        dir.path(),
        &["windows"],
        p2.clone(),
    ))
    .unwrap();
    assert_eq!(p2.fraction(), 1.0);
    let calls = fake.seen.calls.lock().unwrap().clone();
    assert!(
        calls
            .iter()
            .any(|c| c.starts_with("ContentServerDirectory.GetManifestRequestCode"))
    );

    // A sign-in Steam doesn't take any more: sign in again, it says.
    let stale = steam_cm::Login {
        refresh: "old".into(),
        ..login
    };
    let e = rt
        .block_on(steam_cm::owned_apps(&http, &stale))
        .unwrap_err();
    assert!(e.to_string().contains("sign in to Steam again"), "{e}");
}
