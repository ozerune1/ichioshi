//! Ichioshi's browser (the sign-in window, ichioshi-web: signing in to
//! stores, and the download sites and link shorteners with a check) on a
//! computer whose system has no WebKitGTK, as SteamOS has none: it runs in
//! GNOME's Flatpak runtime instead, which has it, got from Flathub only
//! when you say (Settings › Ichioshi's browser).

use super::{App, Msg};
use crate::web_sign_in::{self, Engine};

#[derive(Default)]
pub(crate) struct BrowserState {
    /// How it runs here, once asked (on Linux, as the app starts).
    pub(crate) engine: Option<Engine>,
    /// GNOME's runtime being got.
    pub(crate) getting: bool,
    /// Why getting it failed, the last time.
    pub(crate) error: Option<String>,
}

impl BrowserState {
    /// Whether Settings says anything about it: only when the system
    /// can't run it by itself.
    pub(crate) fn shown(&self) -> bool {
        self.getting
            || self.error.is_some()
            || matches!(
                self.engine,
                Some(Engine::Flatpak(_) | Engine::Missing { .. })
            )
    }
}

#[derive(Clone, Debug)]
pub(crate) enum BrowserAction {
    /// GNOME's runtime got from Flathub.
    GetRuntime,
}

pub(crate) enum BrowserMsg {
    Checked(Engine),
    Got(Result<Engine, String>),
}

impl App {
    /// How the browser runs here, asked as the app starts (on Linux: the
    /// only system it may not run on by itself).
    pub(super) fn browser_at_start(&mut self) {
        if cfg!(test) || !cfg!(any(target_os = "linux", target_os = "freebsd")) {
            return;
        }
        let Some(program) = web_sign_in::window_program() else {
            return;
        };
        self.spawn(async move {
            let engine = tokio::task::spawn_blocking(move || web_sign_in::engine(&program))
                .await
                .unwrap_or(Engine::System);
            Msg::Browser(BrowserMsg::Checked(engine))
        });
    }

    pub(crate) fn browser_action(&mut self, action: BrowserAction) {
        match action {
            BrowserAction::GetRuntime => {
                if self.browser.getting {
                    return;
                }
                let Some(program) = web_sign_in::window_program() else {
                    self.set_error(
                        "Ichioshi's browser (ichioshi-web) is missing from the app's folder",
                    );
                    return;
                };
                self.browser.getting = true;
                self.browser.error = None;
                self.set_info(format!(
                    "Downloading the GNOME runtime from Flathub for Ichioshi's browser ({}). This \
                     takes a few minutes",
                    web_sign_in::GNOME_RUNTIME_SIZE
                ));
                self.spawn(async move {
                    let got = web_sign_in::get_gnome_runtime(program)
                        .await
                        .map_err(|e| format!("{e:#}"));
                    Msg::Browser(BrowserMsg::Got(got))
                });
            }
        }
    }

    pub(super) fn handle_browser_msg(&mut self, msg: BrowserMsg) {
        match msg {
            BrowserMsg::Checked(engine) => {
                if let Engine::Flatpak(r) = &engine {
                    tracing::info!("Ichioshi's browser runs in Flatpak's {r}");
                }
                self.browser.engine = Some(engine);
            }
            BrowserMsg::Got(Ok(engine)) => {
                self.browser.getting = false;
                self.browser.engine = Some(engine);
                self.set_info(
                    "Ichioshi's browser is ready. It runs in the GNOME runtime from Flathub",
                );
            }
            BrowserMsg::Got(Err(e)) => {
                self.browser.getting = false;
                self.browser.error = Some(e.clone());
                self.set_error(format!("Couldn't download the GNOME runtime: {e}"));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Said in Settings only when the system can't run it by itself; got:
    /// ready, said; failed: why, kept.
    #[test]
    fn the_browser_on_a_system_without_webkit() {
        let dir = tempfile::tempdir().unwrap();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let mut app = App::create(
            rt.handle().clone(),
            dir.path().join("state"),
            crate::app::Waker::new(|| {}, |_| {}),
        );
        assert!(!app.browser.shown());
        app.handle_browser_msg(BrowserMsg::Checked(Engine::System));
        assert!(!app.browser.shown());
        app.handle_browser_msg(BrowserMsg::Checked(Engine::Missing { flatpak: true }));
        assert!(app.browser.shown());
        app.browser.getting = true;
        app.handle_browser_msg(BrowserMsg::Got(Err("no network".into())));
        assert!(!app.browser.getting);
        assert_eq!(app.browser.error.as_deref(), Some("no network"));
        assert!(app.status.as_ref().unwrap().text.contains("no network"));
        app.handle_browser_msg(BrowserMsg::Got(Ok(Engine::Flatpak(
            "org.gnome.Platform/x86_64/51".into(),
        ))));
        assert!(app.browser.shown());
        assert!(app.status.as_ref().unwrap().text.contains("ready"));
    }
}
