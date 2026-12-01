//! Ichioshi's sign-in window: a store's own sign-in page (its captcha and
//! all, as in a browser), in the system's web view, private (nothing kept
//! after it closes).
//!
//! `ichioshi-web <title> <start> <done> <cookie url>...`: opens `start`;
//! once the page's address has `done` in it (signed in; "!login": once it
//! has left the pages with "login" in their address; "cookie:x": once
//! one of the cookie urls has a cookie whose name starts with x; never on a
//! bot check's page, "Just a moment…"), prints what the app needs, a line
//! of JSON — {"url": the page's address, "cookies": {cookie url: [[name,
//! value], ...]}, "userAgent": the web view's} — and closes. Closed before
//! that: nothing printed, and it exits with 2.
//!
//! ICHIOSHI_WEB_COOKIES, {url: "a=b; c=d"}: cookies put in before it opens
//! (the session the app has: signing in again).

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::window::WindowBuilder;
use wry::WebViewBuilder;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [title, start, done, cookie_urls @ ..] = args.as_slice() else {
        eprintln!("usage: ichioshi-web <title> <start url> <done> <cookie url>...");
        std::process::exit(64);
    };
    let (title, start, done) = (title.clone(), start.clone(), done.clone());
    let cookie_urls = cookie_urls.to_vec();

    // (Nudged every half second by a thread of its own, to look at the
    // page: tao's own timed wake-ups stop coming on Linux.)
    let event_loop = EventLoopBuilder::<()>::with_user_event().build();
    let proxy = event_loop.create_proxy();
    std::thread::spawn(move || {
        while proxy.send_event(()).is_ok() {
            std::thread::sleep(Duration::from_millis(500));
        }
    });
    let window = match WindowBuilder::new()
        .with_title(&title)
        .with_inner_size(tao::dpi::LogicalSize::new(520.0, 760.0))
        .build(&event_loop)
    {
        Ok(w) => w,
        Err(e) => {
            eprintln!("couldn't open its window: {e}");
            std::process::exit(1);
        }
    };
    // (The session the app has, put in before the page opens.)
    let preload: serde_json::Map<String, serde_json::Value> = std::env::var("ICHIOSHI_WEB_COOKIES")
        .ok()
        .and_then(|j| serde_json::from_str(&j).ok())
        .unwrap_or_default();
    // (The page's title: a bot check's page is never where it's done.)
    let page_title = Rc::new(RefCell::new(String::new()));
    let seen_title = page_title.clone();
    let mut builder = WebViewBuilder::new()
        .with_incognito(true)
        .with_document_title_changed_handler(move |t| *seen_title.borrow_mut() = t);
    if preload.is_empty() {
        builder = builder.with_url(&start);
    }
    #[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
    let webview = builder.build(&window);
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    let webview = {
        use tao::platform::unix::WindowExtUnix;
        use wry::WebViewBuilderExtUnix;
        match window.default_vbox() {
            Some(vbox) => builder.build_gtk(vbox),
            None => {
                eprintln!("couldn't open its window");
                std::process::exit(1);
            }
        }
    };
    let webview = match webview {
        Ok(w) => w,
        Err(e) => {
            eprintln!("the system's web view couldn't start: {e}");
            std::process::exit(1);
        }
    };
    if !preload.is_empty() {
        for (url, header) in &preload {
            let Some(host) = host_of(url) else {
                continue;
            };
            for pair in header.as_str().unwrap_or_default().split(';') {
                let Some((name, value)) = pair.trim().split_once('=') else {
                    continue;
                };
                let c = wry::cookie::Cookie::build((name.to_owned(), value.to_owned()))
                    .domain(host.clone())
                    .path("/")
                    .secure(true)
                    .build();
                if let Err(e) = webview.set_cookie(&c) {
                    eprintln!("couldn't put a cookie in: {e}");
                }
            }
        }
        if let Err(e) = webview.load_url(&start) {
            eprintln!("couldn't open the page: {e}");
            std::process::exit(1);
        }
    }

    // ("cookie:x": done once a cookie named x… is there.)
    let cookie_done = done.strip_prefix("cookie:").map(str::to_owned);
    // ("!x": done once the address, having had x in it, no longer has.)
    let (leave, done) = match done.strip_prefix('!') {
        Some(d) => (true, d.to_owned()),
        None => (false, done),
    };
    let mut seen = false;
    // (Signed in: what's said, once the web view's User-Agent is in, or a
    // few seconds on without it.)
    let (ua_tx, ua_rx) = std::sync::mpsc::channel::<String>();
    let mut said: Option<(serde_json::Value, Instant)> = None;
    event_loop.run(move |event, _, flow| {
        *flow = ControlFlow::Wait;
        match event {
            Event::UserEvent(()) => {
                if let Some((out, since)) = &mut said {
                    let ua = ua_rx.try_recv().ok();
                    if ua.is_none() && since.elapsed() < Duration::from_secs(3) {
                        return;
                    }
                    let ua = ua
                        .and_then(|j| serde_json::from_str::<String>(&j).ok())
                        .unwrap_or_default();
                    out["userAgent"] = serde_json::Value::String(ua);
                    println!("{out}");
                    *flow = ControlFlow::Exit;
                    return;
                }
                let Ok(url) = webview.url() else {
                    return;
                };
                if std::env::var_os("ICHIOSHI_WEB_DEBUG").is_some() {
                    eprintln!("at {url}");
                }
                let has = url.contains(done.as_str());
                seen |= has;
                let signed_in = if let Some(prefix) = &cookie_done {
                    !url.starts_with("about:")
                        && cookie_urls.iter().any(|u| {
                            (webview.cookies_for_url(u).unwrap_or_default())
                                .iter()
                                .any(|c| c.name().starts_with(prefix.as_str()))
                        })
                } else if leave {
                    seen && !has && !url.starts_with("about:")
                } else {
                    has
                };
                if !signed_in || bot_check(&page_title.borrow()) {
                    return;
                }
                let mut cookies = serde_json::Map::new();
                for u in &cookie_urls {
                    let list: Vec<serde_json::Value> = (webview.cookies_for_url(u))
                        .unwrap_or_default()
                        .iter()
                        .map(|c| serde_json::json!([c.name(), c.value()]))
                        .collect();
                    cookies.insert(u.clone(), serde_json::Value::Array(list));
                }
                let tx = ua_tx.clone();
                let asked =
                    webview.evaluate_script_with_callback("navigator.userAgent", move |ua| {
                        let _ = tx.send(ua);
                    });
                if let Err(e) = asked {
                    eprintln!("couldn't ask the web view its User-Agent: {e}");
                }
                said = Some((
                    serde_json::json!({"url": url, "cookies": cookies}),
                    Instant::now(),
                ));
            }
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => std::process::exit(2),
            _ => {}
        }
    });
}

/// An address's host.
fn host_of(url: &str) -> Option<String> {
    let rest = url.split_once("://")?.1;
    let host = rest.split(['/', '?', '#']).next()?;
    let host = host.rsplit_once('@').map_or(host, |(_, h)| h);
    let host = host.split(':').next()?;
    (!host.is_empty()).then(|| host.to_owned())
}

/// Whether a page's title is a bot check's (Cloudflare's "Just a moment…").
fn bot_check(title: &str) -> bool {
    let t = title.to_lowercase();
    [
        "just a moment",
        "attention required",
        "one moment, please",
        "checking your browser",
    ]
    .iter()
    .any(|w| t.contains(w))
}
