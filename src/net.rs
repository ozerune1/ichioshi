//! Network trouble: telling a dropped connection from a refusal, and trying
//! again when it's the connection.

/// A server couldn't be reached, or the connection to it dropped (said
/// readably: "couldn't reach Sonarr (…)").
#[derive(Debug)]
pub struct Unreachable(pub String);

impl std::fmt::Display for Unreachable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Unreachable {}

/// Whether what went wrong was the connection (it dropped, timed out or
/// couldn't be made), not the site refusing.
pub fn dropped(e: &anyhow::Error) -> bool {
    e.chain().any(|c| {
        c.is::<Unreachable>()
            || c.downcast_ref::<reqwest::Error>()
                .is_some_and(connection_trouble)
    })
}

/// A request that failed for the connection's sake.
pub fn connection_trouble(e: &reqwest::Error) -> bool {
    e.is_timeout() || e.is_connect() || e.is_body() || e.is_decode() || e.is_request()
}

/// What went wrong, briefly: a server that couldn't be reached says so
/// in a few words (not the whole chain of what failed underneath).
pub fn brief(e: &anyhow::Error) -> String {
    if let Some(u) = e.chain().find_map(|c| c.downcast_ref::<Unreachable>()) {
        return u.0.clone();
    }
    if dropped(e) {
        return format!("couldn't reach it ({})", e.root_cause());
    }
    format!("{e:#}")
}

/// `attempt`, again (twice more, a moment and then a few seconds later)
/// while the connection is what fails: a phone's drops (in the background,
/// say), and long lists' pages are big.
pub async fn retrying<T, F, Fut>(mut attempt: F) -> anyhow::Result<T>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = anyhow::Result<T>>,
{
    let mut wait = std::time::Duration::from_secs(1);
    let mut tries = 1;
    loop {
        match attempt().await {
            Err(e) if tries < 3 && dropped(&e) => {
                tracing::warn!("trying again: {e:#}");
                tokio::time::sleep(wait).await;
                wait *= 3;
                tries += 1;
            }
            done => return done,
        }
    }
}

/// A client for downloading files: a file takes as long as it takes, so
/// there's no limit on a whole request (an app's client has 30 seconds,
/// which cut every download that took longer), only on connecting and on a
/// silence between its bytes (a connection that stalled).
pub fn download_client() -> reqwest::Client {
    static CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    CLIENT
        .get_or_init(|| {
            reqwest::Client::builder()
                .user_agent(concat!("ichioshi/", env!("CARGO_PKG_VERSION")))
                .connect_timeout(std::time::Duration::from_secs(30))
                .read_timeout(std::time::Duration::from_secs(90))
                .build()
                .expect("failed to build the HTTP client")
        })
        .clone()
}

/// A download's failure that may well pass (the server sent less than the
/// whole file, was busy or briefly down, or wouldn't resume it and it's
/// begun again), said as it is.
#[derive(Debug)]
pub struct Passing(pub String);

impl std::fmt::Display for Passing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Passing {}

/// Whether a download that failed so is worth trying again by itself: the
/// connection dropped, stalled or couldn't be made, or the failure was
/// one that passes (see [`Passing`]). Not a refusal (a sign-in wanted,
/// the file not there), nor the disk.
pub fn passing(e: &anyhow::Error) -> bool {
    dropped(e) || e.chain().any(|c| c.is::<Passing>())
}

/// Whether a server's answer (its HTTP status) is one that passes: it was
/// busy (429), timed out (408), or was down or overloaded for a while (5xx;
/// not a host's transfer limit, 509, which lasts hours).
pub fn passing_status(status: u16) -> bool {
    matches!(status, 408 | 425 | 429)
        || (500..600).contains(&status) && !matches!(status, 501 | 505 | 509)
}

/// How a download that fails for a passing reason (see [`passing`]) is
/// tried again: after 5 seconds, then twice as long each time, up to five
/// minutes; given up after 10 failures in a row that got none of it
/// further (about half an hour without a byte). A try that got further
/// starts the count over: a long download over a connection that keeps
/// dropping goes on for as long as it gets somewhere.
#[derive(Clone, Debug)]
pub struct Retries {
    failed: u32,
    first: std::time::Duration,
    most: std::time::Duration,
}

impl Default for Retries {
    fn default() -> Self {
        Self::new()
    }
}

impl Retries {
    /// Failures in a row (none getting further) it's given up after.
    pub const LIMIT: u32 = 10;

    pub const fn new() -> Self {
        Self {
            failed: 0,
            first: std::time::Duration::from_secs(5),
            most: std::time::Duration::from_secs(300),
        }
    }

    /// With other waits (tests' short ones).
    pub const fn with(first: std::time::Duration, most: std::time::Duration) -> Self {
        Self {
            failed: 0,
            first,
            most,
        }
    }

    /// The policy, its waits short in tests (a few milliseconds).
    pub fn downloads() -> Self {
        if cfg!(test) {
            Self::with(
                std::time::Duration::from_millis(10),
                std::time::Duration::from_millis(40),
            )
        } else {
            Self::new()
        }
    }

    /// A try failed for a passing reason, having got the download further
    /// or not: how long to wait before the next (none: give up).
    pub fn after(&mut self, got_further: bool) -> Option<std::time::Duration> {
        if got_further {
            self.failed = 0;
        }
        self.failed += 1;
        if self.failed > Self::LIMIT {
            return None;
        }
        Some((self.first * 2u32.pow((self.failed - 1).min(16))).min(self.most))
    }
}

/// "in 5 s", "in 2 min": a wait, said.
pub fn said_wait(wait: std::time::Duration) -> String {
    let secs = wait.as_secs().max(1);
    if secs < 90 {
        format!("in {secs} s")
    } else {
        format!("in {} min", secs.div_ceil(60))
    }
}

/// Done once `cancel` is set (never, else).
pub async fn cancelled(cancel: &std::sync::atomic::AtomicBool) {
    while !cancel.load(std::sync::atomic::Ordering::Relaxed) {
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    }
}

/// Sleep `wait`, or until `cancel` is set.
pub async fn wait_unless(wait: std::time::Duration, cancel: &std::sync::atomic::AtomicBool) {
    use std::sync::atomic::Ordering;
    let until = tokio::time::Instant::now() + wait;
    while tokio::time::Instant::now() < until && !cancel.load(Ordering::Relaxed) {
        let left = until - tokio::time::Instant::now();
        tokio::time::sleep(left.min(std::time::Duration::from_millis(200))).await;
    }
}

/// Spaces a service's requests at least `gap` apart, whoever makes them
/// (a site's rate limit, kept to); and holds them all back when the site
/// says to wait.
pub struct Throttle {
    gap: std::time::Duration,
    next: std::sync::Mutex<Option<tokio::time::Instant>>,
}

impl Throttle {
    pub const fn new(gap: std::time::Duration) -> Self {
        Self {
            gap,
            next: std::sync::Mutex::new(None),
        }
    }

    /// Wait for this request's turn.
    pub async fn wait(&self) {
        let at = {
            let mut next = self.next.lock().unwrap_or_else(|e| e.into_inner());
            let now = tokio::time::Instant::now();
            let at = next.map_or(now, |t| t.max(now));
            *next = Some(at + self.gap);
            at
        };
        tokio::time::sleep_until(at).await;
    }

    /// The site said to wait `d`: nobody goes before then.
    pub fn hold(&self, d: std::time::Duration) {
        let mut next = self.next.lock().unwrap_or_else(|e| e.into_inner());
        let until = tokio::time::Instant::now() + d;
        *next = Some(next.map_or(until, |t| t.max(until)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    #[test]
    fn says_it_briefly() {
        let e = anyhow::Error::new(Unreachable("couldn't reach Sonarr".into()))
            .context("Sonarr (Show)");
        assert_eq!(brief(&e), "couldn't reach Sonarr");
        let e = anyhow::anyhow!("AniList answered 500").context("AniList");
        assert_eq!(brief(&e), "AniList: AniList answered 500");
    }

    /// Dropped connections are tried again; refusals aren't.
    #[tokio::test(start_paused = true)]
    async fn tries_again_only_when_the_connection_drops() {
        let tries = AtomicU32::new(0);
        let got = retrying(|| async {
            if tries.fetch_add(1, Ordering::Relaxed) < 2 {
                Err(Unreachable("couldn't reach Sonarr".into()).into())
            } else {
                Ok(7)
            }
        })
        .await;
        assert_eq!(got.unwrap(), 7);
        assert_eq!(tries.load(Ordering::Relaxed), 3);

        let tries = AtomicU32::new(0);
        let got: anyhow::Result<()> = retrying(|| async {
            tries.fetch_add(1, Ordering::Relaxed);
            anyhow::bail!("Sonarr refused the API key (HTTP 401)")
        })
        .await;
        assert!(got.is_err());
        assert_eq!(tries.load(Ordering::Relaxed), 1);

        // Three tries at most.
        let tries = AtomicU32::new(0);
        let got: anyhow::Result<()> = retrying(|| async {
            tries.fetch_add(1, Ordering::Relaxed);
            Err(anyhow::Error::new(Unreachable("down".into())).context("Sonarr (Show)"))
        })
        .await;
        assert!(dropped(&got.unwrap_err()));
        assert_eq!(tries.load(Ordering::Relaxed), 3);
    }

    /// A download's tries: waits that double up to five minutes; given up
    /// after 10 failures in a row, unless a try got it further.
    #[test]
    fn download_retries() {
        use std::time::Duration;
        let mut r = Retries::new();
        let waits: Vec<u64> = (0..Retries::LIMIT)
            .map(|_| r.after(false).unwrap().as_secs())
            .collect();
        assert_eq!(waits, [5, 10, 20, 40, 80, 160, 300, 300, 300, 300]);
        assert_eq!(r.after(false), None);
        // A try that got further: the count starts over.
        let mut r = Retries::new();
        for _ in 0..30 {
            r.after(false);
            assert_eq!(r.after(true), Some(Duration::from_secs(5)));
        }
        assert_eq!(said_wait(Duration::from_secs(20)), "in 20 s");
        assert_eq!(said_wait(Duration::from_secs(300)), "in 5 min");
    }

    /// What's worth trying again by itself: a connection's trouble, or a
    /// failure that passes; not a refusal.
    #[test]
    fn passing_failures() {
        let e = anyhow::Error::new(Unreachable("couldn't reach Jellyfin".into()));
        assert!(passing(&e));
        let e = anyhow::Error::new(Passing("the download stopped at 5 of 9 bytes".into()))
            .context("downloading Episode 01.mkv");
        assert!(passing(&e));
        assert!(!passing(&anyhow::anyhow!(
            "the download server returned HTTP 404 Not Found"
        )));
        assert!(!passing(&anyhow::anyhow!(
            "couldn't write /x/Episode 01.mkv.part"
        )));
        assert!(passing_status(503) && passing_status(429) && passing_status(408));
        assert!(!passing_status(404) && !passing_status(401) && !passing_status(501));
        assert!(!passing_status(509), "a transfer limit lasts hours");
    }

    /// Requests go a gap apart, however many ask at once; a hold puts
    /// them all back.
    #[tokio::test(start_paused = true)]
    async fn throttle_spaces_requests() {
        use std::time::Duration;
        static T: Throttle = Throttle::new(Duration::from_millis(250));
        let start = tokio::time::Instant::now();
        let mut at = Vec::new();
        for _ in 0..4 {
            T.wait().await;
            at.push(start.elapsed().as_millis());
        }
        assert_eq!(at, [0, 250, 500, 750]);
        T.hold(Duration::from_secs(5));
        T.wait().await;
        assert!(
            start.elapsed() >= Duration::from_millis(5750),
            "{:?}",
            start.elapsed()
        );
    }
}
