//! Google Drive in the app: setting up the OAuth client, signing in,
//! choosing the upload folder, and uploading the playlist's episodes, each
//! as a file of its own (never zipped first).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use anyhow::{Context, Result, bail};
use chrono::Local;

use super::{App, Msg, fmt_duration, fmt_speed};
use crate::gdrive::{
    self, Account, Drive, Endpoints, Entry, Folder, OAuthClient, Place, SignInExpired, Uploaded,
};
use crate::playlist::{self, Item};

pub(super) struct DriveState {
    pub(super) account: Account,
    file: PathBuf,
    http: reqwest::Client,
    /// Google's servers (a mock one in tests).
    endpoints: Endpoints,
    pub(super) drive: Option<Arc<Drive>>,
    pub(super) signing_in: Option<SignInJob>,
    pub(super) browser: Option<FolderBrowser>,
    /// The latest upload. It belongs to the app, not a page, so it keeps
    /// going while you browse.
    pub(super) upload: Option<UploadRun>,
    /// A client's ID and secret as typed on the phone, until it's used.
    pub(super) typed: OAuthClient,
    /// The client this build carries (`gdrive::built_in`), used unless
    /// you've loaded your own (`account.client`).
    pub(super) built_in: Option<OAuthClient>,
    /// Setting up your own client though the build has one (until it's
    /// loaded, or you go back to the build's).
    pub(super) own_client: bool,
    seq: u64,
}

pub(super) struct SignInJob {
    seq: u64,
    cancel: Arc<AtomicBool>,
    /// The consent page, to open again if the browser didn't.
    pub(super) url: Option<String>,
}

pub(super) struct FolderBrowser {
    /// Where we are: ("Google Drive", Top), ("My Drive", root), ("Anime", ...).
    pub(super) trail: Vec<(String, Place)>,
    pub(super) entries: Option<Result<Vec<Entry>, String>>,
    seq: u64,
    pub(super) link: String,
    pub(super) checking_link: bool,
    pub(super) link_error: Option<String>,
}

/// A playlist going up to Drive: each episode as a file of its own, in a
/// new folder named after the date and time. Nothing is zipped first.
pub(super) struct UploadRun {
    seq: u64,
    cancel: Arc<AtomicBool>,
    /// Across all the episodes.
    pub(super) progress: f32,
    /// The playlist as it was when the upload started.
    pub(super) items: Vec<Item>,
    /// Each episode's name in Drive, `01) <title>.mkv`.
    pub(super) names: Vec<String>,
    /// The folder made for them, e.g. `2026-11-21 16-45-03`.
    pub(super) folder: String,
    /// Which episode is going up (from 0).
    pub(super) current: usize,
    /// The folder, once every episode is up.
    pub(super) result: Option<Result<Uploaded, String>>,
    /// All the episodes' sizes together, for the time estimate.
    size: u64,
    /// The last progress report and when it came.
    last: (f32, Instant),
    /// Bytes per second, once a chunk has gone up.
    speed: Option<f64>,
}

/// Closing the app stops an upload in progress.
impl Drop for UploadRun {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl DriveState {
    pub(super) fn load(state_dir: &Path, user_agent: &str) -> Self {
        let file = state_dir.join("google-drive.json");
        let account = Account::load(&file);
        // Big chunks on slow connections take a while: no overall timeout.
        let http = reqwest::Client::builder()
            .user_agent(user_agent)
            .connect_timeout(std::time::Duration::from_secs(30))
            .read_timeout(std::time::Duration::from_secs(120))
            .build()
            .expect("failed to build the HTTP client");
        let mut state = Self {
            account,
            file,
            http,
            endpoints: Endpoints::default(),
            drive: None,
            signing_in: None,
            browser: None,
            upload: None,
            typed: OAuthClient::default(),
            built_in: gdrive::built_in(),
            own_client: false,
            seq: 0,
        };
        state.connect();
        state
    }

    /// The OAuth client to sign in (and stay signed in) with: yours, else
    /// the one built in.
    pub(super) fn client(&self) -> Option<&OAuthClient> {
        self.account.client.as_ref().or(self.built_in.as_ref())
    }

    /// The setup's to show: no client at all, or you're setting up your
    /// own instead of the build's.
    pub(super) fn needs_setup(&self) -> bool {
        self.account.client.is_none() && (self.built_in.is_none() || self.own_client)
    }

    /// Back to the build's own client: yours forgotten, and its sign-in
    /// (Google's tokens belong to the client that got them).
    pub(super) fn use_built_in(&mut self) {
        self.own_client = false;
        self.typed = OAuthClient::default();
        if self.account.client.take().is_some() {
            self.sign_out_locally();
        }
    }

    /// Make the Drive client from the saved sign-in, if there is one.
    fn connect(&mut self) {
        self.drive = match (self.client(), &self.account.refresh_token) {
            (Some(client), Some(token)) => Some(Arc::new(Drive::new(
                self.http.clone(),
                self.endpoints.clone(),
                client.clone(),
                token.clone(),
            ))),
            _ => None,
        };
    }

    fn save(&self) {
        if let Err(e) = self.account.save(&self.file) {
            tracing::warn!("could not save {}: {e:#}", self.file.display());
        }
    }

    /// Another device's Drive sign-in (and folder), in place of this
    /// one's: whether it's new here.
    pub(super) fn take_account(&mut self, theirs: &crate::gdrive::Account) -> bool {
        if theirs.client.is_none()
            || theirs.refresh_token.is_none()
            || theirs.refresh_token == self.account.refresh_token
            || self.signing_in.is_some()
            || self.upload.as_ref().is_some_and(UploadRun::running)
        {
            return false;
        }
        self.account = theirs.clone();
        self.browser = None;
        self.connect();
        self.save();
        true
    }

    fn sign_out_locally(&mut self) {
        self.account.refresh_token = None;
        self.account.email = None;
        self.account.folder = None;
        self.drive = None;
        self.browser = None;
        self.save();
    }

    /// How far along a running upload is.
    pub(super) fn upload_progress(&self) -> Option<f32> {
        self.upload
            .as_ref()
            .filter(|u| u.running())
            .map(|u| u.progress)
    }

    /// A running upload's time left (and speed), counting down between
    /// progress reports.
    pub(super) fn upload_time_left(&self) -> Option<String> {
        self.upload
            .as_ref()
            .filter(|u| u.running())
            .map(|u| u.time_left(Instant::now()))
    }
}

impl UploadRun {
    fn new(seq: u64, cancel: Arc<AtomicBool>, items: Vec<Item>, folder: String, size: u64) -> Self {
        Self {
            seq,
            cancel,
            progress: 0.0,
            names: playlist::export_names(&items),
            items,
            folder,
            current: 0,
            result: None,
            size,
            last: (0.0, Instant::now()),
            speed: None,
        }
    }

    /// The episode going up now, e.g. `02) Lamp Street - 02.mkv`.
    pub(super) fn current_name(&self) -> &str {
        self.names.get(self.current).map_or("", String::as_str)
    }

    pub(super) fn running(&self) -> bool {
        self.result.is_none()
    }

    /// Note progress reported at `now`. Drive reports once per chunk, so
    /// each report gives the speed over the last chunk.
    fn advance(&mut self, fraction: f32, now: Instant) {
        let (before, at) = self.last;
        let secs = now.saturating_duration_since(at).as_secs_f64();
        let bytes = f64::from((fraction - before).max(0.0)) * self.size as f64;
        if secs > 0.05 && bytes > 0.0 {
            let rate = bytes / secs;
            // Lean on recent chunks so the estimate follows the connection.
            self.speed = Some(self.speed.map_or(rate, |s| s * 0.5 + rate * 0.5));
        }
        self.progress = fraction;
        self.last = (fraction, now);
    }

    /// Seconds left: what's left at the current speed, minus the time since
    /// the last report.
    fn seconds_left(&self, now: Instant) -> Option<f64> {
        let speed = self.speed.filter(|s| *s > 0.0)?;
        let left = f64::from(1.0 - self.progress).max(0.0) * self.size as f64 / speed;
        Some((left - now.saturating_duration_since(self.last.1).as_secs_f64()).max(1.0))
    }

    pub(super) fn time_left(&self, now: Instant) -> String {
        match (self.seconds_left(now), self.speed) {
            (Some(left), Some(speed)) => format!(
                "about {} left · {}",
                fmt_duration(left),
                fmt_speed(speed / 1_048_576.0)
            ),
            _ => "estimating time left…".to_owned(),
        }
    }
}

impl App {
    pub(super) fn handle_drive_msg(&mut self, msg: Msg) {
        match msg {
            Msg::DriveClientFile(Ok(client)) => {
                self.drive.account.client = Some(client);
                self.drive.own_client = false;
                self.drive.sign_out_locally(); // a new client needs a new sign-in
                self.set_info("Google OAuth client loaded. Now sign in.");
            }
            Msg::DriveClientFile(Err(e)) if e == "no file chosen" => {}
            Msg::DriveClientFile(Err(e)) => self.set_error(format!("Couldn't use that file: {e}")),
            Msg::DriveSignInUrl { seq, url } => {
                let Some(job) = &mut self.drive.signing_in else {
                    return;
                };
                if job.seq != seq {
                    return;
                }
                job.url = Some(url.clone());
                self.ctx.open_url(&url);
            }
            Msg::DriveSignedIn { seq, result } => {
                // A sign-in that was cancelled (and maybe restarted) is over.
                if self
                    .drive
                    .signing_in
                    .as_ref()
                    .is_none_or(|job| job.seq != seq)
                {
                    return;
                }
                self.drive.signing_in = None;
                match result {
                    Ok((refresh_token, email)) => {
                        self.drive.account.refresh_token = Some(refresh_token);
                        self.drive.account.email = Some(email.clone());
                        self.drive.connect();
                        self.drive.save();
                        self.set_info(format!("Signed in to Google Drive as {email}"));
                        if self.drive.account.folder.is_none() {
                            self.open_folder_browser();
                        }
                    }
                    Err(e) if e == "cancelled" => {}
                    Err(e) => self.set_error(format!("Google sign-in failed: {e}")),
                }
            }
            Msg::DriveFolders {
                seq,
                result,
                expired,
            } => {
                if expired {
                    self.drive_sign_in_expired();
                    return;
                }
                if let Some(b) = &mut self.drive.browser
                    && b.seq == seq
                {
                    b.entries = Some(result);
                }
            }
            Msg::DriveLinkChecked { result, expired } => {
                if expired {
                    self.drive_sign_in_expired();
                    return;
                }
                let Some(b) = &mut self.drive.browser else {
                    return;
                };
                b.checking_link = false;
                match result {
                    Ok(folder) => self.use_drive_folder(folder),
                    Err(e) => b.link_error = Some(e),
                }
            }
            Msg::DriveUploadProgress {
                seq,
                fraction,
                current,
            } => {
                if let Some(run) = &mut self.drive.upload
                    && run.seq == seq
                {
                    run.current = current;
                    run.advance(fraction, Instant::now());
                }
            }
            Msg::DriveUploadDone {
                seq,
                result,
                expired,
            } => {
                let (count, finished, folder) = match &mut self.drive.upload {
                    Some(run) if run.seq == seq => {
                        run.result = Some(result.clone());
                        (run.items.len(), run.current, run.folder.clone())
                    }
                    _ => return,
                };
                match result {
                    Ok(folder) => self.set_info(format!(
                        "Uploaded {} to Google Drive, in “{}”",
                        episodes(count),
                        folder.name
                    )),
                    Err(e) if e == "cancelled" => self.set_info(if finished == 0 {
                        "Upload cancelled".to_owned()
                    } else {
                        format!(
                            "Upload cancelled; {finished} of {count} episodes are in “{folder}” \
                             in Google Drive"
                        )
                    }),
                    Err(_) if expired => self.drive_sign_in_expired(),
                    Err(e) => self.set_error(format!("Upload failed: {e}")),
                }
            }
            _ => {}
        }
    }

    fn drive_sign_in_expired(&mut self) {
        self.drive.sign_out_locally();
        self.set_error("Google no longer accepts the saved sign-in; sign in to Google Drive again");
    }

    pub(super) fn drive_load_client(&mut self) {
        self.spawn(async move {
            let picked = crate::pick::file("Google OAuth client file", ("JSON", &["json"])).await;
            let Some(file) = picked else {
                return Msg::DriveClientFile(Err("no file chosen".into()));
            };
            let result = match tokio::fs::read_to_string(&file).await {
                Ok(text) => OAuthClient::from_json(&text).map_err(|e| format!("{e:#}")),
                Err(e) => Err(e.to_string()),
            };
            Msg::DriveClientFile(result)
        });
    }

    pub(super) fn drive_sign_in(&mut self) {
        let Some(client) = self.drive.client().cloned() else {
            return;
        };
        if self.drive.signing_in.is_some() {
            return;
        }
        self.drive.seq += 1;
        let seq = self.drive.seq;
        let cancel = Arc::new(AtomicBool::new(false));
        self.drive.signing_in = Some(SignInJob {
            seq,
            cancel: cancel.clone(),
            url: None,
        });
        let (tx, ctx, http, endpoints) = (
            self.tx.clone(),
            self.ctx.clone(),
            self.drive.http.clone(),
            self.drive.endpoints.clone(),
        );
        self.rt.spawn(async move {
            let (url_tx, url_ctx) = (tx.clone(), ctx.clone());
            let result = gdrive::sign_in(&http, &endpoints, &client, &cancel, move |url| {
                let _ = url_tx.send(Msg::DriveSignInUrl { seq, url });
                url_ctx.request_repaint();
            })
            .await;
            let result = result
                .map(|s| (s.refresh_token, s.email))
                .map_err(|e| format!("{e:#}"));
            let _ = tx.send(Msg::DriveSignedIn { seq, result });
            ctx.request_repaint();
        });
    }

    pub(super) fn drive_cancel_sign_in(&mut self) {
        if let Some(job) = self.drive.signing_in.take() {
            job.cancel.store(true, Ordering::Relaxed);
        }
    }

    pub(super) fn drive_sign_out(&mut self) {
        if let Some(drive) = self.drive.drive.clone() {
            self.rt.spawn(async move { drive.revoke().await });
        }
        self.drive.sign_out_locally();
        self.set_info("Signed out of Google Drive");
    }

    pub(super) fn open_folder_browser(&mut self) {
        self.drive.browser = Some(FolderBrowser {
            trail: vec![("Google Drive".into(), Place::Top)],
            entries: None,
            seq: 0,
            link: String::new(),
            checking_link: false,
            link_error: None,
        });
        self.load_folders();
    }

    /// List the folders where the browser is.
    fn load_folders(&mut self) {
        let Some(drive) = self.drive.drive.clone() else {
            return;
        };
        self.drive.seq += 1;
        let seq = self.drive.seq;
        let Some(b) = &mut self.drive.browser else {
            return;
        };
        b.seq = seq;
        b.entries = None;
        let place = b.trail.last().map(|(_, p)| p.clone()).unwrap_or(Place::Top);
        self.spawn(async move {
            let result = drive.folders(&place).await;
            let expired = result
                .as_ref()
                .is_err_and(|e| e.downcast_ref::<SignInExpired>().is_some());
            Msg::DriveFolders {
                seq,
                result: result.map_err(|e| format!("{e:#}")),
                expired,
            }
        });
    }

    pub(super) fn browse_into(&mut self, entry: Entry) {
        if let Some(b) = &mut self.drive.browser {
            b.trail.push((entry.name, entry.place));
        }
        self.load_folders();
    }

    pub(super) fn browse_back(&mut self, depth: usize) {
        if let Some(b) = &mut self.drive.browser {
            b.trail.truncate(depth + 1);
        }
        self.load_folders();
    }

    pub(super) fn use_current_drive_folder(&mut self) {
        let Some(b) = &self.drive.browser else { return };
        let Some((_, Place::Folder(id))) = b.trail.last() else {
            return;
        };
        let path = b
            .trail
            .iter()
            .skip(1)
            .map(|(name, _)| name.as_str())
            .collect::<Vec<_>>()
            .join(" / ");
        let folder = Folder {
            id: id.clone(),
            path,
        };
        self.use_drive_folder(folder);
    }

    fn use_drive_folder(&mut self, folder: Folder) {
        self.set_info(format!("Uploads will go to {}", folder.path));
        self.drive.account.folder = Some(folder);
        self.drive.browser = None;
        self.drive.save();
    }

    pub(super) fn use_drive_link(&mut self) {
        let Some(drive) = self.drive.drive.clone() else {
            return;
        };
        let Some(b) = &mut self.drive.browser else {
            return;
        };
        let link = b.link.trim().to_owned();
        if link.is_empty() {
            return;
        }
        b.checking_link = true;
        b.link_error = None;
        self.spawn(async move {
            let result = drive.folder_from_link(&link).await;
            let expired = result
                .as_ref()
                .is_err_and(|e| e.downcast_ref::<SignInExpired>().is_some());
            Msg::DriveLinkChecked {
                result: result.map_err(|e| format!("{e:#}")),
                expired,
            }
        });
    }

    /// Upload the playlist's episodes to the chosen folder in the background:
    /// a new folder named after the date and time, holding each episode as a
    /// file of its own, `01) <title>.mkv`, in playlist order.
    pub(super) fn upload_playlist(&mut self) {
        let (Some(drive), Some(parent)) =
            (self.drive.drive.clone(), self.drive.account.folder.clone())
        else {
            return;
        };
        if self.drive.upload.as_ref().is_some_and(UploadRun::running) {
            self.set_error("An upload is already running; wait for it or cancel it first");
            return;
        }
        let items = self.playlist.items.clone();
        if items.is_empty() {
            return;
        }
        let sizes: Vec<Option<u64>> = items
            .iter()
            .map(|i| std::fs::metadata(&i.path).ok().map(|m| m.len()))
            .collect();
        let missing: Vec<&str> = items
            .iter()
            .zip(&sizes)
            .filter(|(_, s)| s.is_none())
            .map(|(i, _)| i.title.as_str())
            .collect();
        if !missing.is_empty() {
            self.set_error(format!(
                "Couldn't upload: {} missing: {}",
                if missing.len() == 1 {
                    "a file is"
                } else {
                    "files are"
                },
                missing.join(", ")
            ));
            return;
        }
        let sizes: Vec<u64> = sizes.into_iter().flatten().collect();
        self.drive.seq += 1;
        let seq = self.drive.seq;
        let cancel = Arc::new(AtomicBool::new(false));
        let folder = playlist::export_name(&Local::now());
        let run = UploadRun::new(
            seq,
            cancel.clone(),
            items,
            folder.clone(),
            sizes.iter().sum(),
        );
        let files: Vec<EpisodeFile> = run
            .items
            .iter()
            .zip(&run.names)
            .zip(sizes)
            .map(|((item, name), size)| EpisodeFile {
                path: item.path.clone(),
                name: name.clone(),
                size,
            })
            .collect();
        self.drive.upload = Some(run);
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        self.rt.spawn(async move {
            let send = |msg| {
                let _ = tx.send(msg);
                ctx.request_repaint();
            };
            let mut shown = (usize::MAX, -1.0f32);
            let result = upload_episodes(
                &drive,
                &parent.id,
                &folder,
                &files,
                &cancel,
                |current, fraction| {
                    // Each new episode, and every half percent.
                    if current != shown.0 || fraction - shown.1 >= 0.005 || fraction >= 1.0 {
                        shown = (current, fraction);
                        send(Msg::DriveUploadProgress {
                            seq,
                            fraction,
                            current,
                        });
                    }
                },
            )
            .await;
            let expired = result
                .as_ref()
                .is_err_and(|e| e.downcast_ref::<SignInExpired>().is_some());
            send(Msg::DriveUploadDone {
                seq,
                result: result.map_err(|e| format!("{e:#}")),
                expired,
            });
        });
    }

    pub(super) fn cancel_upload(&mut self) {
        if let Some(run) = &self.drive.upload {
            run.cancel.store(true, Ordering::Relaxed);
        }
    }
}

/// An episode on its way to Drive.
pub(super) struct EpisodeFile {
    pub(super) path: PathBuf,
    /// Its name in Drive, `01) <title>.mkv`.
    pub(super) name: String,
    pub(super) size: u64,
}

/// Make the folder `folder` inside `parent_id`, then upload each episode
/// into it as a file of its own, in order.
/// `progress` gets the episode going up (from 0) and how far along the whole
/// upload is, 0.0–1.0. Episodes already up stay there if a later one fails
/// or the upload is cancelled. Returns the folder.
pub(super) async fn upload_episodes(
    drive: &Drive,
    parent_id: &str,
    folder: &str,
    files: &[EpisodeFile],
    cancel: &AtomicBool,
    mut progress: impl FnMut(usize, f32),
) -> Result<Uploaded> {
    let total = files.iter().map(|f| f.size).sum::<u64>().max(1) as f64;
    progress(0, 0.0);
    let made = drive
        .create_folder(parent_id, folder)
        .await
        .with_context(|| format!("making the folder “{folder}”"))?;
    let mut done = 0u64;
    for (i, EpisodeFile { path, name, size }) in files.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            bail!("cancelled");
        }
        progress(i, (done as f64 / total) as f32);
        let sent = drive
            .upload(path, name, &made.id, cancel, |f| {
                let up = done as f64 + f64::from(f) * *size as f64;
                progress(i, (up / total).min(1.0) as f32);
            })
            .await;
        if let Err(e) = sent {
            if cancel.load(Ordering::Relaxed) {
                bail!("cancelled");
            }
            return Err(e.context(format!("episode {} of {} (“{name}”)", i + 1, files.len())));
        }
        done += size;
    }
    Ok(made)
}

/// "1 episode", "12 episodes".
fn episodes(n: usize) -> String {
    format!("{n} episode{}", if n == 1 { "" } else { "s" })
}

/// The one-time Google Cloud setup, shown until a client file is loaded.
pub(super) const SETUP_STEPS: [&str; 7] = [
    "1. In Google Cloud Console, create a project (any name).",
    "2. APIs & Services → Library: search for “Google Drive API” and click Enable.",
    "3. Google Auth Platform → Branding: enter an app name (anything) and your email.",
    "4. Google Auth Platform → Audience: choose External, then click “Publish app”. \
     Without publishing, Google signs you out every 7 days.",
    "5. Google Auth Platform → Clients → Create client: choose “Desktop app”, create it, and download its JSON file.",
    "6. Click “Load client file…” above, choose that JSON file, then sign in.",
    "7. Google will say it hasn't verified the app. That's expected for an app you set up yourself: \
     click Advanced, then “Go to (your app name) (unsafe)”, and allow access to Drive.",
];

/// "1234…apps.googleusercontent.com" → "1234…".
pub(super) fn short_client_id(id: &str) -> String {
    let head: String = id.chars().take(12).collect();
    format!("{head}…")
}

#[cfg(test)]
pub(super) fn browser_for_test(
    state: &mut DriveState,
    trail: &[(&str, Place)],
    entries: Vec<Entry>,
) {
    state.browser = Some(FolderBrowser {
        trail: trail
            .iter()
            .map(|(n, p)| ((*n).to_owned(), p.clone()))
            .collect(),
        entries: Some(Ok(entries)),
        seq: 0,
        link: String::new(),
        checking_link: false,
        link_error: None,
    });
}

#[cfg(test)]
impl DriveState {
    pub(super) fn use_endpoints_for_test(&mut self, endpoints: Endpoints) {
        self.endpoints = endpoints;
        self.connect();
    }

    pub(super) fn upload_result_for_test(&self) -> Option<&Result<Uploaded, String>> {
        self.upload.as_ref().and_then(|u| u.result.as_ref())
    }

    /// Upload in `chunk`-byte pieces (Drive reports progress per chunk).
    pub(super) fn use_chunk_for_test(&mut self, chunk: usize) {
        self.connect();
        let drive = self.drive.take().map(|d| {
            Arc::try_unwrap(d)
                .ok()
                .expect("just made")
                .with_chunk(chunk)
        });
        self.drive = drive.map(Arc::new);
    }
}

#[cfg(test)]
pub(super) fn signed_in_for_test(state: &mut DriveState, email: &str, folder: Option<Folder>) {
    state.account.client = Some(OAuthClient {
        id: "test.apps.googleusercontent.com".into(),
        secret: "s".into(),
    });
    state.account.refresh_token = Some("rt".into());
    state.account.email = Some(email.into());
    state.account.folder = folder;
    state.connect();
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    /// The build's own client: signed in with, and again on the next start
    /// (it isn't saved: the build has it), unless you load your own; going
    /// back to it forgets yours, and the sign-in yours got.
    #[test]
    fn the_builds_client_unless_you_load_your_own() {
        let dir = tempfile::tempdir().unwrap();
        let ours = OAuthClient {
            id: "42-built.apps.googleusercontent.com".into(),
            secret: "b".into(),
        };
        let mut d = DriveState::load(dir.path(), "test");
        d.built_in = Some(ours.clone());
        assert!(!d.needs_setup(), "nothing to set up");
        assert_eq!(d.client(), Some(&ours));

        d.account.refresh_token = Some("rt".into());
        d.account.email = Some("me@example.com".into());
        d.save();
        let mut d = DriveState::load(dir.path(), "test");
        assert_eq!(d.account.client, None, "the build's client isn't saved");
        d.built_in = Some(ours.clone());
        d.connect();
        assert!(d.drive.is_some(), "still signed in");

        // Your own: the setup until it's loaded, then it's used.
        d.own_client = true;
        assert!(d.needs_setup());
        let mine = OAuthClient {
            id: "7-mine.apps.googleusercontent.com".into(),
            secret: "m".into(),
        };
        d.account.client = Some(mine.clone());
        assert!(!d.needs_setup());
        assert_eq!(d.client(), Some(&mine));

        d.use_built_in();
        assert_eq!(d.client(), Some(&ours));
        assert!(!d.own_client && !d.needs_setup());
        assert_eq!(d.account.refresh_token, None, "yours signed in, not ours");
        assert!(d.drive.is_none());

        // A build without one: the setup.
        d.built_in = None;
        assert!(d.needs_setup());
        assert_eq!(d.client(), None);
    }

    /// A mock Drive that keeps the folders made and each file uploaded
    /// (metadata, content type, bytes). With `fail_on`, starting that
    /// file's upload (from 0) fails as when the Drive is full.
    #[derive(Default)]
    struct MockDrive {
        folders: Vec<serde_json::Value>,
        files: Vec<(serde_json::Value, String, Vec<u8>)>,
        fail_on: Option<usize>,
        /// Uploads dropped part way (cancelled), by file.
        dropped: Vec<usize>,
    }

    async fn mock_drive(fail_on: Option<usize>) -> (Drive, Arc<std::sync::Mutex<MockDrive>>) {
        use crate::gdrive::tests::endpoints;
        use crate::mock_http::{Resp, mock, reply};
        use serde_json::json;
        use std::sync::Mutex;

        let state = Arc::new(Mutex::new(MockDrive {
            fail_on,
            ..MockDrive::default()
        }));
        let at = Arc::new(Mutex::new(String::new()));
        let base = mock({
            let (state, at) = (state.clone(), at.clone());
            move |req| {
                let mut s = state.lock().unwrap();
                let path = req.target.split('?').next().unwrap();
                match (req.method.as_str(), path) {
                    ("POST", "/token") => {
                        reply(200, json!({"access_token": "at", "expires_in": 3600}))
                    }
                    ("POST", "/drive/v3/files") => {
                        let meta: serde_json::Value = serde_json::from_slice(&req.body).unwrap();
                        let name = meta["name"].clone();
                        s.folders.push(meta);
                        reply(
                            200,
                            json!({"id": "dated", "name": name,
                                "webViewLink": "https://drive.google.com/drive/folders/dated"}),
                        )
                    }
                    ("POST", "/upload/drive/v3/files") => {
                        let n = s.files.len();
                        if s.fail_on == Some(n) {
                            return reply(
                                403,
                                json!({"error": {"message": "The user's Drive storage quota has been exceeded."}}),
                            );
                        }
                        let meta: serde_json::Value = serde_json::from_slice(&req.body).unwrap();
                        let kind = req.headers["x-upload-content-type"].clone();
                        s.files.push((meta, kind, Vec::new()));
                        let session = format!("{}/session/{n}", at.lock().unwrap());
                        Resp {
                            status: 200,
                            headers: vec![("Location".into(), session)],
                            body: Vec::new(),
                        }
                    }
                    ("PUT", p) if p.starts_with("/session/") => {
                        let n: usize = p["/session/".len()..].parse().unwrap();
                        let range = &req.headers["content-range"];
                        let total: usize = range.rsplit('/').next().unwrap().parse().unwrap();
                        s.files[n].2.extend_from_slice(&req.body);
                        let stored = s.files[n].2.len();
                        if stored < total {
                            return Resp {
                                status: 308,
                                headers: vec![("Range".into(), format!("bytes=0-{}", stored - 1))],
                                body: Vec::new(),
                            };
                        }
                        let name = s.files[n].0["name"].clone();
                        reply(200, json!({"id": format!("file{n}"), "name": name}))
                    }
                    ("DELETE", p) if p.starts_with("/session/") => {
                        s.dropped.push(p["/session/".len()..].parse().unwrap());
                        Resp {
                            status: 499,
                            headers: Vec::new(),
                            body: Vec::new(),
                        }
                    }
                    other => panic!("unexpected {other:?}"),
                }
            }
        })
        .await;
        *at.lock().unwrap() = base.clone();
        let client = OAuthClient {
            id: "id.apps.googleusercontent.com".into(),
            secret: "secret".into(),
        };
        let drive = Drive::new(
            reqwest::Client::new(),
            endpoints(&base),
            client,
            "rt".into(),
        )
        .with_chunk(128 << 10);
        (drive, state)
    }

    /// Three episodes of different sizes, as the playlist's upload sends
    /// them, and each one's bytes.
    fn episodes_on_disk(dir: &Path) -> (Vec<EpisodeFile>, Vec<Vec<u8>>) {
        std::fs::create_dir_all(dir).unwrap();
        let mut items = Vec::new();
        let mut contents = Vec::new();
        for n in 1..=3u32 {
            let path = dir.join(format!("Lamp Street - 0{n}.mkv"));
            let content: Vec<u8> = (0..300_000 + n * 1000)
                .map(|i| (i % 251 + n) as u8)
                .collect();
            std::fs::write(&path, &content).unwrap();
            items.push(Item {
                path,
                title: format!("Lamp Street - 0{n}"),
            });
            contents.push(content);
        }
        let files = items
            .iter()
            .zip(playlist::export_names(&items))
            .zip(&contents)
            .map(|((item, name), c)| EpisodeFile {
                path: item.path.clone(),
                name,
                size: c.len() as u64,
            })
            .collect();
        (files, contents)
    }

    /// The playlist goes up as its episodes: a new folder named after the
    /// date and time, holding each episode as a file of its own, named in
    /// playlist order, with exactly its bytes. Nothing is zipped.
    #[tokio::test]
    async fn uploads_each_episode_as_its_own_file() {
        use serde_json::json;
        let dir = std::env::temp_dir().join(format!("ichioshi-drive-each-{}", std::process::id()));
        let (files, contents) = episodes_on_disk(&dir);
        let (drive, server) = mock_drive(None).await;

        let mut seen: Vec<(usize, f32)> = Vec::new();
        let folder = upload_episodes(
            &drive,
            "anime",
            "2026-12-04 09-30-00",
            &files,
            &AtomicBool::new(false),
            |i, f| seen.push((i, f)),
        )
        .await
        .unwrap();
        assert_eq!(
            (folder.id.as_str(), folder.link.as_deref()),
            (
                "dated",
                Some("https://drive.google.com/drive/folders/dated")
            )
        );

        let s = server.lock().unwrap();
        assert_eq!(
            s.folders,
            vec![json!({"name": "2026-12-04 09-30-00",
                "mimeType": "application/vnd.google-apps.folder", "parents": ["anime"]})]
        );
        assert_eq!(s.files.len(), 3, "one file in Drive per episode");
        for (n, (meta, kind, stored)) in s.files.iter().enumerate() {
            assert_eq!(
                meta,
                &json!({"name": format!("{}) Lamp Street - 0{}.mkv", n + 1, n + 1),
                    "parents": ["dated"]})
            );
            assert_eq!(kind, "video/x-matroska", "an episode, not an archive");
            assert!(*stored == contents[n], "episode {n} must arrive as itself");
        }
        assert!(
            std::fs::read_dir(&dir)
                .unwrap()
                .flatten()
                .all(|e| !e.file_name().to_string_lossy().contains(".zip")),
            "nothing is zipped on the way"
        );

        // Progress runs from 0 to 1 through each episode in order, never back.
        assert_eq!(seen.first(), Some(&(0, 0.0)));
        assert_eq!(seen.last().map(|p| p.1), Some(1.0));
        assert!(
            seen.windows(2)
                .all(|w| w[0].0 <= w[1].0 && w[0].1 <= w[1].1)
        );
        assert_eq!(seen.iter().map(|p| p.0).max(), Some(2));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// When an episode can't go up, the error says which, and the ones
    /// before it stay in Drive.
    #[tokio::test]
    async fn a_failed_episode_is_named_and_earlier_ones_stay() {
        let dir = std::env::temp_dir().join(format!("ichioshi-drive-fail-{}", std::process::id()));
        let (files, contents) = episodes_on_disk(&dir);
        let (drive, server) = mock_drive(Some(1)).await;

        let err = upload_episodes(
            &drive,
            "anime",
            "2026-12-04 09-30-00",
            &files,
            &AtomicBool::new(false),
            |_, _| {},
        )
        .await
        .unwrap_err();
        assert_eq!(
            format!("{err:#}"),
            "episode 2 of 3 (“2) Lamp Street - 02.mkv”): Google Drive: The user's Drive \
             storage quota has been exceeded."
        );
        let s = server.lock().unwrap();
        assert_eq!(s.files.len(), 1);
        assert!(s.files[0].2 == contents[0], "the first episode stays up");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A cancelled upload says so, without blaming an episode, and Drive is
    /// told to drop the episode that was part way up.
    #[tokio::test]
    async fn cancelling_stops_before_the_next_episode() {
        let dir =
            std::env::temp_dir().join(format!("ichioshi-drive-cancel-{}", std::process::id()));
        let (files, _) = episodes_on_disk(&dir);
        let (drive, server) = mock_drive(None).await;

        let cancel = AtomicBool::new(false);
        let err = upload_episodes(&drive, "anime", "x", &files, &cancel, |i, _| {
            // Cancel once the second episode starts.
            if i == 1 {
                cancel.store(true, Ordering::Relaxed);
            }
        })
        .await
        .unwrap_err();
        assert_eq!(format!("{err:#}"), "cancelled");
        let s = server.lock().unwrap();
        assert_eq!(s.files.len(), 2, "the third episode never starts");
        assert_eq!(s.dropped, [1], "the second is dropped part way");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn estimates_time_left_from_each_chunk() {
        let start = Instant::now();
        let mut run = UploadRun::new(1, Arc::default(), Vec::new(), "x".into(), 100 << 20);
        run.last.1 = start;
        assert_eq!(run.time_left(start), "estimating time left…");

        // 10 MiB in 5 s: 2 MiB/s, 90 MiB to go.
        run.advance(0.1, start + Duration::from_secs(5));
        assert_eq!(
            run.seconds_left(start + Duration::from_secs(5))
                .map(f64::round),
            Some(45.0)
        );
        assert_eq!(
            run.time_left(start + Duration::from_secs(5)),
            "about 45 s left · 2.0 MiB/s"
        );
        // It counts down until the next report…
        assert_eq!(
            run.seconds_left(start + Duration::from_secs(15))
                .map(f64::round),
            Some(35.0)
        );
        // …and never claims to be done before Drive says so.
        assert_eq!(
            run.seconds_left(start + Duration::from_secs(500)),
            Some(1.0)
        );

        // A slower chunk (10 MiB in 10 s) pulls the speed down: 1.5 MiB/s.
        run.advance(0.2, start + Duration::from_secs(15));
        assert_eq!(
            run.speed.map(|s| (s / 1_048_576.0 * 100.0).round() / 100.0),
            Some(1.5)
        );
        // 80 MiB at 1.5 MiB/s.
        assert_eq!(
            run.time_left(start + Duration::from_secs(15)),
            "about 53 s left · 1.5 MiB/s"
        );
    }
}
