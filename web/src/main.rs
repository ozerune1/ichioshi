//! Ichioshi's sign-in window: a store's own sign-in page (its captcha and
//! all, as in a browser), in the system's web view, private (nothing kept
//! after it closes).
//!
//! `ichioshi-web <title> <start> <done> <cookie url>...`: opens `start`;
//! once the page's address has `done` in it (signed in; "!login": once it
//! has left the pages with "login" in their address, "!login@host": for
//! that host's pages; "cookie:x": once
//! one of the cookie urls has a cookie whose name starts with x; never on a
//! bot check's page, "Just a moment…"), prints what the app needs, a line
//! of JSON — {"url": the page's address, "cookies": {cookie url: [[name,
//! value], ...]}, "userAgent": the web view's} — and closes. Closed before
//! that: nothing printed, and it exits with 2.
//!
//! ICHIOSHI_WEB_COOKIES, {url: "a=b; c=d"}: cookies put in before it opens
//! (the session the app has: signing in again, or reading).
//!
//! ICHIOSHI_WEB_READ ("page" or "download"; `done` is then "read"): reads
//! for the app, hidden (shown only if the store's bot check wants you):
//! the page once it's past the check, {"url", "html", "userAgent"}; or
//! where a download link really goes, {"url", "download", "userAgent"}.
//! "save" (ICHIOSHI_WEB_SAVE_TO: a path): the file at `start` downloaded by
//! the web view itself into that path, past the site's check:
//! {"url", "saved": its size}.
//! "pass" (ICHIOSHI_WEB_SCRIPT: a script): a download site's own page for a
//! file (a countdown, Cloudflare's Turnstile check, its button) passed with
//! nobody there: the script run on it every half second (the check done by
//! the web view itself) until it has sent the page's form ("sent"; until
//! then, what it waits on: "checking", "waiting", "none"); or, saying
//! "next" (it pressed what leads on: a link shortener's pages), run on
//! each page that leads to as well. Then where that sends it: off the
//! site, {"url", "download"}; or, its answer a page of the site's (one
//! nothing's pressed on), that page a while after, {"url", "html",
//! "userAgent"}. Before then, only the site's pages and the checks
//! (Cloudflare's, reCAPTCHA's) load (not its ads', in its place or a
//! frame), and no new windows open; after, off the site, only the hosts in
//! ICHIOSHI_WEB_TO (spaces between; none: any). The site: where it starts
//! ("www." or not), and the hosts in ICHIOSHI_WEB_SITE (spaces between:
//! its other names); a subdomain's the same.
//! Not done in ICHIOSHI_WEB_TIMEOUT seconds: {"error": "check"} (still on
//! the store's check) or {"error": what}, with the page's "title" and the
//! start of its "text" (what page it gave up on). ICHIOSHI_WEB_QUIET=1:
//! never shown, not even for the check (a read nobody's waiting on).
//!
//! Reading (on Linux), the page is in GTK's offscreen window, never on
//! screen but shown as far as the page knows (a hidden window's page is
//! told it's hidden: no animation frames, its timers slowed), and moved
//! into the window if that's shown.
//!
//! No page gets a camera, a microphone, your location or anything else it
//! asks permission for: every such request is turned down without asking
//! you, and on Linux the web view has no cameras or microphones to list
//! (Cloudflare's check lists them, and WebKitGTK then asked the system,
//! which asked you, while the check waited).
//!
//! `ichioshi-web <title> <page> play`: a player's page (YouTube's own
//! embedded player, served by the app): what the page says through its
//! IPC (how far it got, an error), printed a line each as it comes, and
//! a link it opens in a new window ({"open": address}: for your browser);
//! closed, it exits with 0.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::window::WindowBuilder;
use wry::{PageLoadEvent, WebViewBuilder};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [title, start, done, cookie_urls @ ..] = args.as_slice() else {
        eprintln!("usage: ichioshi-web <title> <start url> <done> <cookie url>...");
        std::process::exit(64);
    };
    let (title, start, done) = (title.clone(), start.clone(), done.clone());
    if done == "play" {
        play(&title, &start);
    }
    let cookie_urls = cookie_urls.to_vec();
    let read = std::env::var("ICHIOSHI_WEB_READ")
        .ok()
        .filter(|m| m == "page" || m == "download" || m == "save" || m == "pass");
    // ("save": where the file goes.)
    let save_to = std::env::var("ICHIOSHI_WEB_SAVE_TO").unwrap_or_default();
    // ("pass": what passes the page, and where it may send the web view.)
    let script = std::env::var("ICHIOSHI_WEB_SCRIPT").unwrap_or_default();
    let to_hosts: Vec<String> = std::env::var("ICHIOSHI_WEB_TO")
        .unwrap_or_default()
        .split_whitespace()
        .map(str::to_owned)
        .collect();
    let timeout = std::env::var("ICHIOSHI_WEB_TIMEOUT")
        .ok()
        .and_then(|t| t.parse().ok())
        .map_or(Duration::from_secs(60), Duration::from_secs);
    let debug = std::env::var_os("ICHIOSHI_WEB_DEBUG").is_some();
    let quiet = std::env::var("ICHIOSHI_WEB_QUIET").is_ok_and(|q| q == "1");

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
        .with_visible(read.is_none())
        .build(&event_loop)
    {
        Ok(w) => w,
        Err(e) => {
            eprintln!("couldn't open its window: {e}");
            std::process::exit(1);
        }
    };

    // (The session the app has, put in before the page opens.)
    let preload: serde_json::Map<String, Value> = std::env::var("ICHIOSHI_WEB_COOKIES")
        .ok()
        .and_then(|j| serde_json::from_str(&j).ok())
        .unwrap_or_default();
    // (The page's title: a bot check's page is never where it's done.)
    let page_title = Rc::new(RefCell::new(String::new()));
    let seen_title = page_title.clone();
    // (Whether the page has finished loading.)
    let loaded = Rc::new(Cell::new(false));
    let seen_load = loaded.clone();
    // (Reading a download: where the file really is.)
    let (file_tx, file_rx) = mpsc::channel::<String>();
    let start_host = host_of(&start);
    // ("pass": the site's own hosts: where it starts (with "www." or
    // without), and any others it says are the site's (ouo.io's ouo.press);
    // a subdomain's the same.)
    let site: Vec<String> = (start_host.iter())
        .map(|h| h.trim_start_matches("www.").to_owned())
        .chain(
            std::env::var("ICHIOSHI_WEB_SITE")
                .unwrap_or_default()
                .split_whitespace()
                .map(str::to_owned),
        )
        .collect();
    let mut builder = WebViewBuilder::new()
        .with_incognito(true)
        .with_permission_handler(|_| wry::PermissionResponse::Deny)
        .with_document_title_changed_handler(move |t| *seen_title.borrow_mut() = t)
        .with_on_page_load_handler(move |event, _| {
            seen_load.set(matches!(event, PageLoadEvent::Finished));
        });
    // (Passing: the site's own pages and the checks (Cloudflare's,
    // reCAPTCHA's) load, in the page or a frame (the handler is asked for
    // both); off the site, nothing until its form's sent (its ads'), then
    // only the hosts it may send the web view to. A download its answer
    // starts is the file's; its ads' new windows are never opened. Where
    // it's sent is watched below.)
    let form_sent = Arc::new(AtomicBool::new(false));
    if read.as_deref() == Some("pass") {
        let to_file = file_tx.clone();
        let site = site.clone();
        let sent = form_sent.clone();
        let to = to_hosts.clone();
        builder = builder
            .with_navigation_handler(move |url| {
                let host = host_of(&url);
                !url.starts_with("http")
                    || host.as_deref().is_some_and(|h| of_site(h, &site))
                    || a_check(&url)
                    || (sent.load(Ordering::Relaxed) && host.is_some_and(|h| leads_to(&h, &to)))
            })
            .with_new_window_req_handler(|_, _| wry::NewWindowResponse::Deny)
            .with_download_started_handler(move |url, _| {
                let _ = to_file.send(url);
                false
            });
    }
    if read.as_deref() == Some("download") {
        let to_file = file_tx.clone();
        let store = start_host.clone();
        // (Sent on off the store's host: that's the file's address.)
        builder = builder
            .with_navigation_handler(move |url| {
                let off = host_of(&url).is_some_and(|h| Some(&h) != store.as_ref());
                if off && url.starts_with("http") {
                    let _ = to_file.send(url);
                    return false;
                }
                true
            })
            .with_download_started_handler(move |url, _| {
                let _ = file_tx.send(url);
                false
            });
    }
    // (Saving a file: the browser's own download, past the site's check,
    // into the given path; whether it finished.)
    let (saved_tx, saved_rx) = mpsc::channel::<bool>();
    let saving = Rc::new(Cell::new(false));
    if read.as_deref() == Some("save") && !save_to.is_empty() {
        let to = std::path::PathBuf::from(&save_to);
        let started = saving.clone();
        builder = builder
            .with_download_started_handler(move |_, path| {
                *path = to.clone();
                started.set(true);
                true
            })
            .with_download_completed_handler(move |_, _, ok| {
                let _ = saved_tx.send(ok);
            });
    }
    if preload.is_empty() {
        builder = builder.with_url(&start);
    }
    #[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
    let webview = builder.build(&window);
    // (Reading, on Linux: in a window that's never put on screen (GTK's
    // offscreen one), so the page counts as shown, as on the phone: a page
    // in a hidden window is told it's hidden, gets no animation frames and
    // has its timers slowed, and a site's countdown or check (ouo.io's)
    // then never gets to its button. Moved into the window if it's shown.)
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    let offscreen = read.is_some().then(|| {
        use gtk::prelude::*;
        let off = gtk::OffscreenWindow::new();
        off.set_default_size(520, 760);
        let holder = gtk::Box::new(gtk::Orientation::Vertical, 0);
        off.add(&holder);
        off.show_all();
        (off, holder)
    });
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    let webview = {
        use tao::platform::unix::WindowExtUnix;
        use wry::WebViewBuilderExtUnix;
        match (&offscreen, window.default_vbox()) {
            (Some((_, holder)), _) => builder.build_gtk(holder),
            (None, Some(vbox)) => builder.build_gtk(vbox),
            (None, None) => {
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
    no_media_devices(&webview);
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
                    .secure(url.starts_with("https:"))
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

    // ("!x": done once the address, having had x in it, no longer has.)
    let cookie_done = done.strip_prefix("cookie:").map(str::to_owned);
    let (leave, done) = match done.strip_prefix('!') {
        Some(d) => (true, d.to_owned()),
        None => (false, done),
    };
    // ("!x@host": left x's pages for that host's, not another's on the way
    // (Google's sign-in, say).)
    let (done, back_on) = match done.split_once('@') {
        Some((d, host)) if leave => (d.to_owned(), Some(host.to_owned())),
        _ => (done, None),
    };
    let mut seen = false;
    let began = Instant::now();
    let mut shown = read.is_none();
    let mut page_since: Option<Instant> = None;
    // (Done: what's said, once what's asked of the web view is in (its
    // User-Agent, the page), or a few seconds on without it.)
    let (asked_tx, asked_rx) = mpsc::channel::<(&'static str, String)>();
    let mut said: Option<(Value, Instant, usize)> = None;
    // (Passing: what its script said, and whether its form's been sent
    // (marked at once: what it sends the page on to may load then).)
    let (pass_tx, pass_rx) = mpsc::channel::<String>();
    let mut waiting_on = String::from("none");
    // (And, its form not sent, what the page says (the start of its text):
    // said if it's given up on, so the error tells what page it was.)
    let (text_tx, text_rx) = mpsc::channel::<String>();
    let mut page_text = String::new();
    event_loop.run(move |event, _, flow| {
        *flow = ControlFlow::Wait;
        match event {
            Event::UserEvent(()) => {
                if let Some((out, since, waiting)) = &mut said {
                    while let Ok((key, answer)) = asked_rx.try_recv() {
                        let text = serde_json::from_str::<String>(&answer).unwrap_or_default();
                        out[key] = Value::String(text);
                        *waiting = waiting.saturating_sub(1);
                    }
                    if *waiting > 0 && since.elapsed() < Duration::from_secs(10) {
                        return;
                    }
                    println!("{out}");
                    *flow = ControlFlow::Exit;
                    return;
                }
                let Ok(url) = webview.url() else {
                    return;
                };
                if debug {
                    eprintln!("at {url} ({})", page_title.borrow());
                }
                let checking = bot_check(&page_title.borrow());
                let ask = |what: &[(&'static str, &'static str)]| {
                    for (key, js) in what {
                        let tx = asked_tx.clone();
                        let key = *key;
                        let asked = webview.evaluate_script_with_callback(js, move |a| {
                            let _ = tx.send((key, a));
                        });
                        if let Err(e) = asked {
                            eprintln!("couldn't ask the web view: {e}");
                        }
                    }
                };
                if let Some(mode) = &read {
                    // (The store's check wanting you: shown.)
                    if checking && !shown && !quiet && began.elapsed() > Duration::from_secs(8) {
                        window.set_title(&format!("{title}: browser check"));
                        #[cfg(any(target_os = "linux", target_os = "freebsd"))]
                        if offscreen.is_some() {
                            use tao::platform::unix::WindowExtUnix;
                            use wry::WebViewExtUnix;
                            if let Some(vbox) = window.default_vbox()
                                && let Err(e) = webview.reparent(vbox)
                            {
                                eprintln!("couldn't move the page into its window: {e}");
                            }
                        }
                        window.set_visible(true);
                        shown = true;
                    }
                    if began.elapsed() > timeout {
                        let unsent = mode == "pass" && !form_sent.load(Ordering::Relaxed);
                        let error = if checking || (unsent && waiting_on == "checking") {
                            "check"
                        } else if unsent && waiting_on == "none" && loaded.get() {
                            "its page had no download form"
                        } else {
                            "it took too long"
                        };
                        while let Ok(text) = text_rx.try_recv() {
                            page_text = text;
                        }
                        let title = page_title.borrow().clone();
                        println!(
                            "{}",
                            json!({"url": url, "error": error, "title": title, "text": page_text})
                        );
                        *flow = ControlFlow::Exit;
                        return;
                    }
                    if mode == "save" {
                        if let Ok(ok) = saved_rx.try_recv() {
                            let size = std::fs::metadata(&save_to).map_or(0, |m| m.len());
                            if ok && size > 0 {
                                println!("{}", json!({"url": url, "saved": size}));
                            } else {
                                println!("{}", json!({"url": url, "error": "the download failed"}));
                            }
                            *flow = ControlFlow::Exit;
                            return;
                        }
                        // (A page, not a file, a while after and nothing
                        // downloading: said.)
                        if !saving.get() && loaded.get() && !checking && !url.starts_with("about:")
                        {
                            let since = *page_since.get_or_insert_with(Instant::now);
                            if since.elapsed() > Duration::from_secs(15) {
                                let t = page_title.borrow().clone();
                                println!(
                                    "{}",
                                    json!({"url": url, "error": format!("it showed a page instead \
                                                                         of a file ({t})")})
                                );
                                *flow = ControlFlow::Exit;
                            }
                        } else {
                            page_since = None;
                        }
                        return;
                    }
                    if mode == "pass" {
                        if let Ok(file) = file_rx.try_recv() {
                            println!("{}", json!({"url": url, "download": file}));
                            *flow = ControlFlow::Exit;
                            return;
                        }
                        while let Ok(answer) = pass_rx.try_recv() {
                            waiting_on = answer;
                        }
                        let host = host_of(&url);
                        let off = url.starts_with("http")
                            && !host.as_deref().is_some_and(|h| of_site(h, &site));
                        if form_sent.load(Ordering::Relaxed) {
                            // (Sent on off the site, where it may be: the
                            // file's address.)
                            if off && host.is_some_and(|h| leads_to(&h, &to_hosts)) {
                                println!("{}", json!({"url": url, "download": url}));
                                *flow = ControlFlow::Exit;
                                return;
                            }
                            // (Its answer a page of the site's, nothing
                            // pressed on it: read a while after, unless it
                            // sends it on first.)
                            let answered = waiting_on == "sent" || waiting_on == "none";
                            if answered
                                && loaded.get()
                                && !checking
                                && url != start
                                && !url.starts_with("about:")
                            {
                                let since = *page_since.get_or_insert_with(Instant::now);
                                if since.elapsed() > Duration::from_secs(8) {
                                    ask(&[
                                        ("userAgent", "navigator.userAgent"),
                                        ("html", "document.documentElement.outerHTML"),
                                    ]);
                                    said = Some((json!({"url": url}), Instant::now(), 2));
                                }
                            } else {
                                page_since = None;
                            }
                            // (Its form sent: nothing more run. Pressed on to
                            // another page ("next"): run on that one too.)
                            if waiting_on == "sent" {
                                return;
                            }
                        }
                        if loaded.get() && !checking && !url.starts_with("about:") {
                            let tx = pass_tx.clone();
                            let sent = form_sent.clone();
                            let asked = webview.evaluate_script_with_callback(&script, move |a| {
                                let said = serde_json::from_str::<String>(&a).unwrap_or_default();
                                if said == "sent" || said == "next" {
                                    sent.store(true, Ordering::Relaxed);
                                }
                                let _ = tx.send(said);
                            });
                            if let Err(e) = asked {
                                eprintln!("couldn't ask the web view: {e}");
                            }
                            if !form_sent.load(Ordering::Relaxed) {
                                while let Ok(text) = text_rx.try_recv() {
                                    page_text = text;
                                }
                                let tx = text_tx.clone();
                                let asked =
                                    webview.evaluate_script_with_callback(PAGE_TEXT, move |a| {
                                        let text =
                                            serde_json::from_str::<String>(&a).unwrap_or_default();
                                        let _ = tx.send(text);
                                    });
                                if let Err(e) = asked {
                                    eprintln!("couldn't ask the web view: {e}");
                                }
                            }
                        }
                        return;
                    }
                    if mode == "download" {
                        if let Ok(file) = file_rx.try_recv() {
                            ask(&[("userAgent", "navigator.userAgent")]);
                            said = Some((json!({"url": url, "download": file}), Instant::now(), 1));
                            return;
                        }
                        // (A page, not a file, a while after: said.)
                        if loaded.get() && !checking && !url.starts_with("about:") {
                            let since = *page_since.get_or_insert_with(Instant::now);
                            if since.elapsed() > Duration::from_secs(5) {
                                let t = page_title.borrow().clone();
                                println!(
                                    "{}",
                                    json!({"url": url, "error": format!("it showed a page instead \
                                                                         of a file ({t})")})
                                );
                                *flow = ControlFlow::Exit;
                            }
                        } else {
                            page_since = None;
                        }
                        return;
                    }
                    if !loaded.get() || checking || url.starts_with("about:") {
                        return;
                    }
                    ask(&[
                        ("userAgent", "navigator.userAgent"),
                        ("html", "document.documentElement.outerHTML"),
                    ]);
                    said = Some((json!({"url": url}), Instant::now(), 2));
                    return;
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
                    seen && !has
                        && !url.starts_with("about:")
                        && back_on
                            .as_ref()
                            .is_none_or(|h| host_of(&url).as_ref() == Some(h))
                } else {
                    has
                };
                // (Not before its page is in: a session put in first would
                // tell you're signed in before the store's check is passed.)
                if !signed_in || checking || !loaded.get() {
                    return;
                }
                let mut cookies = serde_json::Map::new();
                for u in &cookie_urls {
                    let list: Vec<Value> = (webview.cookies_for_url(u))
                        .unwrap_or_default()
                        .iter()
                        .map(|c| json!([c.name(), c.value()]))
                        .collect();
                    cookies.insert(u.clone(), Value::Array(list));
                }
                ask(&[("userAgent", "navigator.userAgent")]);
                said = Some((json!({"url": url, "cookies": cookies}), Instant::now(), 1));
            }
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => std::process::exit(2),
            _ => {}
        }
    });
}

/// A player's page in a window of its own, until it's closed: what the
/// page says through its IPC printed, a line each. Nothing is kept after
/// (private). The page and the frames in it go only to its own address
/// and https ones (YouTube's player, its ads); a link that opens a new
/// window is said, for your browser, not opened here.
fn play(title: &str, page: &str) -> ! {
    use std::io::Write;
    let event_loop = EventLoopBuilder::<()>::with_user_event().build();
    let window = match WindowBuilder::new()
        .with_title(title)
        .with_inner_size(tao::dpi::LogicalSize::new(1024.0, 600.0))
        .build(&event_loop)
    {
        Ok(w) => w,
        Err(e) => {
            eprintln!("couldn't open its window: {e}");
            std::process::exit(1);
        }
    };
    let origin = page
        .split_once("://")
        .map(|(scheme, rest)| format!("{scheme}://{}/", rest.split('/').next().unwrap_or("")))
        .unwrap_or_default();
    let builder = WebViewBuilder::new()
        .with_incognito(true)
        .with_permission_handler(|_| wry::PermissionResponse::Deny)
        .with_autoplay(true)
        .with_url(page)
        .with_ipc_handler(|req| {
            let line = req.body().replace(['\n', '\r'], " ");
            let mut out = std::io::stdout().lock();
            let _ = writeln!(out, "{line}");
            let _ = out.flush();
        })
        .with_navigation_handler(move |url| {
            url.starts_with(&origin)
                || url.starts_with("https://")
                || url.starts_with("about:")
                || url.starts_with("blob:")
        })
        .with_new_window_req_handler(|url, _| {
            if url.starts_with("https://") || url.starts_with("http://") {
                let mut out = std::io::stdout().lock();
                let _ = writeln!(out, "{}", serde_json::json!({ "open": url }));
                let _ = out.flush();
            }
            wry::NewWindowResponse::Deny
        });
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
    no_media_devices(&webview);
    event_loop.run(move |event, _, flow| {
        *flow = ControlFlow::Wait;
        let _ = &webview;
        if let Event::WindowEvent {
            event: WindowEvent::CloseRequested,
            ..
        } = event
        {
            std::process::exit(0);
        }
    })
}

/// The start of what a page says (its text, spaces run together).
const PAGE_TEXT: &str = "(function () { var b = document.body; \
    return b ? (b.innerText || '').replace(/\\s+/g, ' ').trim().slice(0, 160) : ''; })()";

/// Whether a host is the site's own (`site`: its hosts; a subdomain of
/// one too).
fn of_site(host: &str, site: &[String]) -> bool {
    !site.is_empty() && leads_to(host, site)
}

/// Whether a host is one a page may send the web view to (`to`, a
/// subdomain of one too; none given: any).
fn leads_to(host: &str, to: &[String]) -> bool {
    to.is_empty()
        || (to.iter()).any(|d| {
            host == d
                || host
                    .strip_suffix(d.as_str())
                    .is_some_and(|s| s.ends_with('.'))
        })
}

/// Whether an address is a check's a page runs (in a frame): Cloudflare's
/// Turnstile, or reCAPTCHA's.
fn a_check(url: &str) -> bool {
    let host = host_of(url).unwrap_or_default();
    let path = url.splitn(4, '/').nth(3).unwrap_or_default();
    host == "challenges.cloudflare.com"
        || (matches!(
            host.as_str(),
            "www.google.com" | "google.com" | "www.recaptcha.net" | "recaptcha.net"
        ) && path.starts_with("recaptcha/"))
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

/// No cameras or microphones for the page, nor WebRTC: on Linux, a page
/// listing them (as Cloudflare's check does) had WebKitGTK ask the system
/// for the camera, which asked you, and the page waited on the answer.
/// (Elsewhere, the permission handler's turning them down is enough.)
fn no_media_devices(webview: &wry::WebView) {
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    {
        use webkit2gtk::{SettingsExt, WebViewExt};
        use wry::WebViewExtUnix;
        if let Some(settings) = WebViewExt::settings(&webview.webview()) {
            settings.set_enable_media_stream(false);
            settings.set_enable_webrtc(false);
        }
    }
    #[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
    let _ = webview;
}
