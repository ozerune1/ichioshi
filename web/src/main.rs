//! Ichioshi's sign-in window: a store's own sign-in page (its captcha and
//! all, as in a browser), in the system's web view, private (nothing kept
//! after it closes).
//!
//! `ichioshi-web <title> <start> <done> <cookie url>...`: opens `start`;
//! once the page's address has `done` in it (signed in; "!login": once it
//! has left the pages with "login" in their address; "cookie:x": once
//! one of the cookie urls has a cookie whose name starts with x), prints what the
//! app needs, a line of JSON — {"url": the page's address, "cookies":
//! {cookie url: [[name, value], ...]}} — and closes. Closed before that:
//! nothing printed, and it exits with 2.

use std::time::Duration;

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
    let builder = WebViewBuilder::new().with_url(&start).with_incognito(true);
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

    // ("cookie:x": done once a cookie named x… is there.)
    let cookie_done = done.strip_prefix("cookie:").map(str::to_owned);
    // ("!x": done once the address, having had x in it, no longer has.)
    let (leave, done) = match done.strip_prefix('!') {
        Some(d) => (true, d.to_owned()),
        None => (false, done),
    };
    let mut seen = false;
    event_loop.run(move |event, _, flow| {
        *flow = ControlFlow::Wait;
        match event {
            Event::UserEvent(()) => {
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
                if !signed_in {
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
                println!("{}", serde_json::json!({"url": url, "cookies": cookies}));
                *flow = ControlFlow::Exit;
            }
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => std::process::exit(2),
            _ => {}
        }
    });
}
