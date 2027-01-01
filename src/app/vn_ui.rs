//! Visual novels: Discover and Search (VNDB's), a visual novel's page
//! (VNDB's details; where you have it, on Steam or GOG; its posts on the
//! download sites, Kimochi Gaming and Ryuugames, 18+ on or off), the library
//! of them, your VNDB list (with a token from VNDB), and the game itself: a
//! GOG game downloaded and started by Ichioshi (its own runtime on the
//! phone), a Steam game installed and started through Steam.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use super::discover_ui::{Loaded, More, Paged};
use super::notes_ui::NoteOf;
use super::{App, DeleteTarget, Msg, Origin, Page};
use crate::media::MediaKind;
use crate::vn::free_sites::{self, FreeSite};
use crate::vn::library::Installed;
use crate::vn::shop::Shop;
use crate::vn::vndb::{self, Ask, Label, ListEntry, Release, Sort, Vn};
use crate::vn::{
    VnLibrary, gog, install, itch, jast, locale_remulator, patchmoe, phone_runtime, play, prices,
    runners, shop, steam, steam_layout, steam_shortcuts, windows_locale,
};

/// How long a page of visual novels is kept.
const KEEP: Duration = Duration::from_secs(15 * 60);
/// How often your VNDB list, and what you own, are read again.
const LIST_EVERY: Duration = Duration::from_secs(10 * 60);
const STORES_EVERY: Duration = Duration::from_secs(30 * 60);

/// The languages to look for visual novels in (VNDB's codes).
pub(super) const LANGUAGES: [(&str, Option<&str>); 7] = [
    ("Any language", None),
    ("English", Some("en")),
    ("Japanese", Some("ja")),
    ("Chinese", Some("zh-Hans")),
    ("Korean", Some("ko")),
    ("Spanish", Some("es")),
    ("Russian", Some("ru")),
];

/// A visual novel's details, and its releases.
pub(super) type Details = (Vn, Vec<Release>);

/// Your accounts: VNDB's (your list), Steam's and GOG's (what you own).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Accounts {
    pub(super) vndb: Option<VndbAccount>,
    pub(super) steam: Option<SteamAccount>,
    pub(super) gog: Option<GogAccount>,
    /// Steam signed in on this phone (to download its games here): the
    /// account, and the apps its licences give (its token is the phone's).
    pub(super) steam_phone: Option<PhoneSteam>,
    pub(super) jast: Option<JastAccount>,
    pub(super) itch: Option<ItchAccount>,
    /// The stores signed in to on their own pages: your sessions there.
    pub(super) shops: std::collections::BTreeMap<Shop, crate::web_sign_in::Session>,
}

/// itch.io: your API key, and your name there.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct ItchAccount {
    pub(super) key: String,
    pub(super) name: String,
}

/// Signed in to JAST: its token (not your password), and your email.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct JastAccount {
    pub(super) tokens: jast::Tokens,
    pub(super) email: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct PhoneSteam {
    pub(super) account: String,
    pub(super) apps: Vec<u32>,
}

/// A store a visual novel is sold at (see vn_stores): its name (VNDB's),
/// its page, what's sold there (its languages, VNDB's codes; 18+).
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Store {
    pub(super) name: String,
    pub(super) url: String,
    pub(super) languages: Vec<String>,
    pub(super) adult: bool,
    /// Its place in STORES (the order they're shown in).
    rank: usize,
}

impl Store {
    /// What's sold there, said ("English, Japanese · 18+").
    pub(super) fn said(&self) -> String {
        let mut said: Vec<String> = vec![
            (self.languages.iter())
                .map(|l| language_name(l))
                .collect::<Vec<_>>()
                .join(", "),
        ];
        if self.adult {
            said.push("18+".into());
        }
        said.retain(|s| !s.is_empty());
        said.join(" · ")
    }
}

/// The stores VNDB links releases to that sell games for computers (by
/// VNDB's names for them), in the order shown: the ones Ichioshi signs in
/// to, then the English publishers' own, then Japan's and the rest.
const STORES: &[&str] = &[
    "Steam",
    "GOG",
    "MangaGamer",
    "JAST Store",
    "Denpasoft",
    "Johren",
    "Kagura Games",
    "Fakku",
    "DLsite",
    "Itch.io",
    "Nutaku",
    "J-List",
    "DMM",
    "DL.Getchu",
    "Gyutto",
    "Digiket",
    "Getchu",
    "BOOTH",
    "Melonbooks.com",
    "Melonbooks.co.jp",
    "Toranoana",
    "Animate Games",
    "Freem!",
    "Game Jolt",
];

/// A language's name, by VNDB's code ("ja" → "Japanese", "zh-Hant" →
/// "Chinese (Traditional)"; one not known: its code).
pub(super) fn language_name(code: &str) -> String {
    let name = match code {
        "zh-Hans" => "Chinese (Simplified)",
        "zh-Hant" => "Chinese (Traditional)",
        "pt-br" => "Portuguese (Brazil)",
        "pt-pt" => "Portuguese",
        _ => match code.split('-').next().unwrap_or(code) {
            "en" => "English",
            "ja" => "Japanese",
            "zh" => "Chinese",
            "ko" => "Korean",
            "es" => "Spanish",
            "ru" => "Russian",
            "de" => "German",
            "fr" => "French",
            "it" => "Italian",
            "pt" => "Portuguese",
            "pl" => "Polish",
            "uk" => "Ukrainian",
            "vi" => "Vietnamese",
            "th" => "Thai",
            "id" => "Indonesian",
            "tr" => "Turkish",
            "ar" => "Arabic",
            "cs" => "Czech",
            "hu" => "Hungarian",
            "nl" => "Dutch",
            "sv" => "Swedish",
            "fi" => "Finnish",
            "ro" => "Romanian",
            "el" => "Greek",
            "he" => "Hebrew",
            "ms" => "Malay",
            "tl" => "Tagalog",
            _ => return code.to_owned(),
        },
    };
    name.to_owned()
}

/// A store's product as a visual novel's page shows it (see
/// vn_store_boxes): the store's name, its name and page there, its files.
#[derive(Clone, Debug)]
pub(super) struct StoreBox {
    pub(super) store: &'static str,
    pub(super) name: String,
    pub(super) url: String,
    pub(super) rows: Vec<StoreRow>,
    /// Its files being read, or why they couldn't be.
    pub(super) note: Option<String>,
}

impl StoreBox {
    /// Its section's heading ("From JAST").
    pub(super) fn heading(&self) -> &'static str {
        match self.store {
            "JAST" => "From JAST",
            "itch.io" => "From itch.io",
            "Johren" => "From Johren",
            "MangaGamer" => "From MangaGamer",
            "DLsite" => "From DLsite",
            "Denpasoft" => "From Denpasoft",
            "Shiravune" => "From Shiravune (patch.moe)",
            "Kagura Games" => "From Kagura Games",
            "Sekai Project" => "From Sekai Project",
            "Nutaku" => "From Nutaku",
            "Johren 18+" => "From Johren 18+",
            "Kimochi Gaming" => "From Kimochi Gaming",
            "Ryuugames" => "From Ryuugames",
            _ => "From a store",
        }
    }
}

/// One of its files: what it is, and its button (none: nothing to do; no
/// action: not now).
#[derive(Clone, Debug)]
pub(super) struct StoreRow {
    pub(super) text: String,
    pub(super) button: Option<String>,
    pub(super) action: Option<VnAction>,
}

/// Discover's choices (for visual novels): original languages, development,
/// years (newest first).
pub(super) const ORIGINAL_LANGUAGES: [(&str, Option<&str>); 8] = [
    ("Any original language", None),
    ("Originally Japanese", Some("ja")),
    ("Originally English", Some("en")),
    ("Originally Chinese (Simplified)", Some("zh-Hans")),
    ("Originally Chinese (Traditional)", Some("zh-Hant")),
    ("Originally Korean", Some("ko")),
    ("Originally Russian", Some("ru")),
    ("Originally Spanish", Some("es")),
];
pub(super) const DEVSTATUS: [(&str, Option<u8>); 3] = [
    ("Any development status", None),
    ("Finished", Some(0)),
    ("In development", Some(1)),
];

pub(super) fn vn_years() -> Vec<u16> {
    use chrono::Datelike;
    let now = chrono::Local::now().year() as u16;
    (1980..=now + 1).rev().collect()
}

/// A way Discover's visual novels are narrowed: a length, a platform, a
/// tag or a label of your list's tapped round (wanted, not, off); its
/// original language, years, ratings, development picked; all let go.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Narrow {
    Length(u8),
    Platform(String),
    Tag(String, String),
    Label(u8),
    Olang(Option<String>),
    FromYear(Option<u16>),
    ToYear(Option<u16>),
    Ratings(vndb::Scores),
    Devstatus(Option<u8>),
    /// Only those on sale, or not.
    OnSale,
    Clear,
}

/// What a store's file is (as the page shows it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FileKind {
    Game,
    /// The game's demo (a store's free one).
    Demo,
    Patch,
    Extra,
}

/// A store's file as its rows take it (see store_rows): what it is, it
/// said, its key as a patch put in, what it's for, what gets it.
pub(super) struct StoreFile {
    pub(super) kind: FileKind,
    pub(super) text: String,
    pub(super) key: String,
    pub(super) platforms: Vec<String>,
    pub(super) action: VnAction,
}

/// What a file's for, said (" · Windows, Linux"; none said: nothing).
fn platforms_said(platforms: &[String]) -> String {
    let names: Vec<&str> = (platforms.iter())
        .filter(|p| !p.starts_with('#'))
        .map(|p| match p.as_str() {
            "windows" => "Windows",
            "linux" => "Linux",
            "mac" => "macOS",
            other => other,
        })
        .collect();
    if names.is_empty() {
        String::new()
    } else {
        format!(" · {}", names.join(", "))
    }
}

/// What a store's file (or one you picked) became: the game, set up; a
/// patch, put in (its key); an extra, saved (where).
#[derive(Clone, Debug)]
pub(super) enum Got {
    Game(Box<Installed>),
    Patch(String),
    Extra(PathBuf),
}

/// What a file is for, once it's here: the game (its record so far: where
/// it's from, its version), a patch for the game (its key, the game's
/// folder), or an extra (its name).
pub(super) enum Use {
    Game(Box<Installed>),
    Patch(String, PathBuf),
    Extra(String),
}

/// What setting a file up needs (taken from the app before it's spawned):
/// the visual novel's folder and title, the game's OS, and what runs its
/// installers (on Windows: themselves; elsewhere the game's runner, in
/// its prefix).
pub(super) struct SetUp {
    pub(super) folder: PathBuf,
    pub(super) title: String,
    pub(super) os: String,
    pub(super) runner: Option<runners::Runner>,
    pub(super) runners_dir: PathBuf,
    pub(super) prefix: PathBuf,
    /// Passwords its archives may have (a download site's post's, then the
    /// site's own), tried in turn.
    pub(super) passwords: Vec<String>,
    /// A game's other archives, put in over it once it's set up (a download
    /// site's post's patch).
    pub(super) also: Vec<PathBuf>,
}

/// What a picked file is for: the game, or a patch for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FileUse {
    Game,
    Patch,
}

/// A store's files (`files`: its parts, the first the one to open), set up
/// for `how` (blocking: unpacking, installers).
pub(super) fn set_up_got(s: SetUp, files: &[PathBuf], how: Use) -> anyhow::Result<Got> {
    use anyhow::Context as _;
    let first = files.first().context("no file to set up")?;
    let make = |exe: &Path| -> anyhow::Result<std::process::Command> {
        let Some(r) = &s.runner else {
            anyhow::bail!("choose what runs Windows games (Settings › Player › Windows games)");
        };
        runners::command(r, &runners::Places::here(&s.runners_dir), exe, &s.prefix)
    };
    let starts = if cfg!(windows) {
        install::Starts::Itself
    } else {
        install::Starts::Under(&make)
    };
    match how {
        Use::Game(base) => {
            let base = *base;
            let dir = s.folder.join("Game");
            install::set_up(first, &dir, &starts, &s.passwords)?;
            // (No program, but the game packed again in what it unpacked:
            // an archive in the archive, a disc image. Opened in turn.)
            if install::guess_exe(&dir, &s.title).is_none() {
                install::open_packed(&dir, &starts, &s.passwords)?;
            }
            // (A release of its installer, not of the game installed: run,
            // then the game found where it put it, its patches put in
            // there. On the phone, run by its runtime, when it's first
            // played, the patches kept till then.)
            if let Some(installer) = install::release_installer(&dir, &s.title) {
                tracing::info!(
                    "{}: a release of its installer, {}",
                    s.title,
                    installer.display()
                );
                // (Its game protected by a copy protection that doesn't
                // run under Wine: under Wine, its installer isn't run, and
                // it's said, as it's played, that it can't be.)
                let protection = (install::protection_in(&dir).unwrap_or_default()).to_owned();
                if cfg!(target_os = "android")
                    || (!protection.is_empty() && play::under_wine(&s.os))
                {
                    install::keep_patches(&s.also, &dir)?;
                    let form = install::form_of(&dir.join(&installer))?;
                    let into = format!("D:\\{}", install::INSTALLED);
                    return Ok(Got::Game(Box::new(Installed {
                        os: s.os,
                        bytes: play::size_of(&dir),
                        args: install::silent_args(form, &into).join(" "),
                        exe: installer,
                        working_dir: PathBuf::new(),
                        dir,
                        installer: true,
                        protection,
                        ..base
                    })));
                }
                let since = std::time::SystemTime::now();
                install::run_installer(
                    &dir.join(&installer),
                    &dir.join(install::INSTALLED),
                    &starts,
                )?;
                let drive_c = install::drive_c_of(&s.prefix);
                let (dir, exe) =
                    install::take_installed_or_own(&dir, drive_c.as_deref(), since, &s.title)?;
                let home = dir
                    .join(&exe)
                    .parent()
                    .map(Path::to_owned)
                    .unwrap_or_else(|| dir.clone());
                for more in &s.also {
                    install::patch(more, &home, &starts, &s.passwords)?;
                }
                let working_dir = exe.parent().map(Path::to_owned).unwrap_or_default();
                return Ok(Got::Game(Box::new(Installed {
                    os: s.os,
                    bytes: play::size_of(&dir),
                    exe,
                    working_dir,
                    dir,
                    protection,
                    ..base
                })));
            }
            for more in &s.also {
                install::patch(more, &dir, &starts, &s.passwords)?;
            }
            let exe = install::guess_exe(&dir, &s.title).with_context(|| {
                format!(
                    "couldn't find the game's program in the installed files ({})",
                    install::what_is_in(&dir)
                )
            })?;
            let working_dir = exe.parent().map(Path::to_owned).unwrap_or_default();
            Ok(Got::Game(Box::new(Installed {
                os: s.os,
                bytes: play::size_of(&dir),
                exe,
                working_dir,
                dir,
                ..base
            })))
        }
        Use::Patch(key, game) => {
            install::patch(first, &game, &starts, &s.passwords)?;
            Ok(Got::Patch(key))
        }
        Use::Extra(label) => {
            let dir = (s.folder.join("Extras")).join(crate::engine::sanitize_folder_name(&label));
            match install::form_of(first)? {
                install::Form::Zip | install::Form::SevenZ | install::Form::Rar => {
                    install::unpack(first, &dir, &s.passwords)?
                }
                _ => {
                    std::fs::create_dir_all(&dir)?;
                    let name = first.file_name().context("no name")?;
                    std::fs::rename(first, dir.join(name))
                        .or_else(|_| std::fs::copy(first, dir.join(name)).map(|_| ()))?;
                }
            }
            Ok(Got::Extra(dir))
        }
    }
}

/// A JAST file's key, as patches put in are kept ("jast:79:503").
pub(super) fn jast_key(f: &jast::File) -> String {
    format!("jast:{}:{}", f.game_id, f.link_id)
}

/// What you own, kept between runs (see VnState::save_owned).
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct OwnedKept {
    steam: Vec<u32>,
    gog: Vec<gog::Owned>,
    jast: Vec<jast::Product>,
    jast_vns: HashMap<String, u32>,
    itch: Vec<itch::Game>,
    itch_vns: HashMap<String, u32>,
    shops: HashMap<Shop, Vec<shop::Item>>,
    shop_vns: HashMap<Shop, HashMap<String, u32>>,
    base: Vec<u32>,
    more: Vec<u32>,
    searched: HashMap<String, (HashSet<String>, HashMap<String, u32>)>,
    /// The details of those you own and your list's (not in the library).
    known: Vec<Vn>,
    /// Steam's playtime (each app's minutes, when last played).
    steam_playtime: HashMap<u32, (u32, i64)>,
    /// How `known`'s titles were read (library::TITLES); older: read again.
    titles: u32,
}

/// VNDB's lists of Steam's and GOG's games that are visual novels: each
/// app's and slug's visual novels; the part being read (the store, after
/// which release); when it was last read whole.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Catalogue {
    steam: HashMap<u32, Vec<u32>>,
    gog: HashMap<String, Vec<u32>>,
    /// The other stores' (CATALOGUE_STORES, by VNDB's links' names): each
    /// game's code there, and its visual novels.
    stores: HashMap<String, HashMap<String, Vec<u32>>>,
    /// Those of them read whole since Steam's and GOG's were last.
    stores_read: Vec<String>,
    /// Games on sale at stores whose lists aren't read (DLsite's: too
    /// long), matched to VNDB one by one as they're found (by its links'
    /// names, each code's visual novels; none: not on VNDB), so each is
    /// asked about once (again when the lists are read again).
    matched: HashMap<String, HashMap<String, Vec<u32>>>,
    next: Option<(String, u32)>,
    done_at: i64,
}

/// The other stores whose games VNDB's lists are read for (by its links'
/// names), after Steam's and GOG's, for what's on sale there (once it's
/// looked at): those with a few hundred.
const CATALOGUE_STORES: [&str; 4] = ["denpa", "kagura", "nutaku", "fakku"];

impl Catalogue {
    /// The next of CATALOGUE_STORES to read, from its start (none: all
    /// read).
    fn next_store(&self) -> Option<(String, u32)> {
        (CATALOGUE_STORES.iter())
            .find(|l| !self.stores_read.iter().any(|r| r == *l))
            .map(|l| ((*l).to_owned(), 0))
    }

    /// A store's games and their visual novels, when its list's been read
    /// whole.
    fn store(&self, link: &str) -> Option<HashMap<String, Vec<u32>>> {
        (self.stores_read.iter().any(|r| r == link))
            .then(|| self.stores.get(link).cloned().unwrap_or_default())
    }
}

/// A Steam download for the phone to start: the visual novel's, its app,
/// the folder.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(super) struct SteamStart {
    pub(super) id: u32,
    pub(super) app: u32,
    pub(super) dir: PathBuf,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct VndbAccount {
    pub(super) token: String,
    pub(super) user: String,
    pub(super) name: String,
    pub(super) can_write: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct SteamAccount {
    pub(super) id: u64,
    pub(super) name: String,
    /// A Web API key of yours (for when your profile's games are private).
    pub(super) key: Option<String>,
    /// Your session at Steam's store (signed in on its page, on a
    /// computer): what you own read from it, private games too.
    pub(super) session: Option<crate::web_sign_in::Session>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct GogAccount {
    pub(super) tokens: gog::Tokens,
    pub(super) name: String,
    /// Games' saves not synced with GOG (they are unless turned off).
    pub(super) no_save_sync: bool,
}

/// A change to a visual novel's entry on your VNDB list.
enum ListChange {
    /// Under this label (none: off the list).
    Label(Option<Label>),
    /// Your vote, 10 to 100 (0: none).
    Vote(u8),
    Notes(String),
}

/// Your settings for visual novels' games.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct VnSettings {
    /// What runs Windows games on Linux (Wine's program or Proton's
    /// folder); none: automatic (the system's Wine, else the newest Proton).
    pub(super) runner: Option<PathBuf>,
    /// How the phone's runtime runs Windows games (a game's own picks
    /// over these).
    pub(super) phone: phone_runtime::Options,
    /// Windows' locale for games (a game's own picks over these; not
    /// picked: English on the phone, the system's own on a computer).
    pub(super) locale: windows_locale::Locale,
}

/// A Wine or Proton build being downloaded.
pub(super) struct RunnerDownload {
    pub(super) release: runners::Release,
    pub(super) progress: Arc<gog::Progress>,
}

/// Which visual novels the library shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum VnFilter {
    /// Your library: what you've added (or downloaded) yourself, not
    /// everything you own.
    #[default]
    Library,
    /// Everything: your library, your VNDB list's and your games'.
    All,
    Label(Label),
    /// Those whose game you own on Steam, on GOG, or at JAST.
    Steam,
    Gog,
    Jast,
    Itch,
    Shop(Shop),
}

/// A group of the library's filters (see VnState::library_filters): its
/// name, its filters (each's name).
pub(super) struct FilterGroup {
    pub(super) name: &'static str,
    pub(super) choices: Vec<(String, VnFilter)>,
}

impl FilterGroup {
    /// Whether the filter shown is one of its.
    pub(super) fn on(&self, shown: VnFilter) -> bool {
        self.choices.iter().any(|(_, f)| *f == shown)
    }

    /// The filter its chip chooses: the one shown when it's one of its
    /// (as it was), else its first.
    pub(super) fn chosen(&self, shown: VnFilter) -> VnFilter {
        (self.choices.iter())
            .find(|(_, f)| *f == shown)
            .or(self.choices.first())
            .map_or(shown, |(_, f)| *f)
    }
}

/// A game being downloaded.
pub(super) struct Download {
    pub(super) progress: Arc<gog::Progress>,
    /// What it's doing ("Asking GOG…", "Downloading").
    pub(super) what: String,
    /// The store it's from ("GOG", "Steam", "JAST"; Steam's, on the
    /// phone: its progress a fraction, not bytes).
    pub(super) from: &'static str,
}

impl Download {
    /// How it's going, said ("Downloading from GOG · 1.2 GB of 3.4 GB",
    /// "Downloading from Steam · 42%").
    pub(super) fn said(&self) -> String {
        let total = self.progress.total.load(Ordering::Relaxed);
        let done = self.progress.done.load(Ordering::Relaxed);
        let said = match (self.from, total) {
            (_, 0) => self.what.clone(),
            ("Steam", _) => format!("{} · {:.0}%", self.what, self.progress.fraction() * 100.0),
            (from, _) => format!(
                "Downloading from {from} · {} of {}",
                super::fmt_bytes(done),
                super::fmt_bytes(total)
            ),
        };
        // (Waiting to try again: why, and when.)
        match self.progress.note() {
            Some(note) => format!("{said} · {note}"),
            None => said,
        }
    }
}

/// A game for the phone's runtime to start.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(super) struct Launch {
    pub(super) title: String,
    pub(super) dir: PathBuf,
    pub(super) exe: PathBuf,
    pub(super) args: String,
    pub(super) working_dir: PathBuf,
    /// Where its Wine prefix is.
    pub(super) prefix: PathBuf,
    /// The locale it runs in (see phone_runtime::locale).
    pub(super) locale: String,
    /// What runs it (see phone_runtime; empty: automatic).
    pub(super) proton: String,
    pub(super) driver: String,
    pub(super) dxvk: String,
    pub(super) resolution: String,
    /// Alt+Enter sent when it opens in a window.
    pub(super) fullscreen: bool,
    /// Its Steam app, when it's Steam's (0: not): started through Steam's
    /// own Windows client on the phone.
    pub(super) steam_app: u32,
    /// A Steam game's saves synced with Steam Cloud, not played (Steam
    /// launches it, the runtime closes it at once; see GameActivity).
    pub(super) sync_only: bool,
    /// It's a game's installer (see Installed::installer): its time isn't
    /// played, and when it closes, the game it installed is looked for.
    pub(super) installing: bool,
}

/// The stores asked what's on sale, each apart (by the names shown).
pub(super) const SALE_STORES: [&str; 16] = [
    "Steam",
    "GOG",
    "DLsite",
    "Denpasoft",
    "Kagura Games",
    "Sekai Project",
    "Nutaku",
    "Fakku",
    "Johren",
    "Gyutto",
    "Digiket",
    "Getchu",
    "Game Jolt",
    "MangaGamer",
    "JAST",
    "itch.io",
];

/// How long Discover waits for every store's sales before showing those
/// found.
const SALES_WAIT: Duration = Duration::from_secs(20);

/// Ichioshi's icon (its pictures in Steam's library).
const ICHIOSHI_ICON: &[u8] = include_bytes!("../../assets/icon/png/ichioshi-512.png");

/// A picture fetched.
async fn fetch(http: &reqwest::Client, url: &str) -> anyhow::Result<Vec<u8>> {
    let resp = http.get(url).send().await?.error_for_status()?;
    Ok(resp.bytes().await?.to_vec())
}

/// Ichioshi's program, as Steam is to start it: an AppImage's own file, if
/// it's one.
fn ichioshi_program() -> std::io::Result<PathBuf> {
    match std::env::var_os("APPIMAGE").map(PathBuf::from) {
        Some(p) => Ok(p),
        None => std::env::current_exe(),
    }
}

/// The stores' sales as they answer: which asking this is, what's been
/// found (each visual novel's biggest discount), the stores not yet
/// answered, those that couldn't be asked, and whether SALES_WAIT has
/// passed.
#[derive(Default)]
pub(super) struct SalesComing {
    round: u64,
    found: HashMap<u32, (&'static str, prices::Price)>,
    pub(super) waiting: Vec<&'static str>,
    failed: Vec<String>,
    waited: bool,
}

#[derive(Default)]
pub(super) struct VnState {
    pub(super) ask: Ask,
    /// What's typed in Discover's search box.
    pub(super) typed: String,
    pub(super) cache: HashMap<Ask, (Loaded<Paged<Vn>>, Instant)>,
    pub(super) library: VnLibrary,
    /// Visual novels' details (and their releases).
    pub(super) details: HashMap<u32, (Loaded<Details>, Instant)>,
    path: PathBuf,
    pub(super) accounts: Accounts,
    /// Your VNDB list.
    pub(super) list: HashMap<u32, ListEntry>,
    /// Visual novels on your list, or of games you own, that aren't in the
    /// library: as VNDB has them.
    pub(super) known: HashMap<u32, Vn>,
    known_asked: HashSet<u32>,
    known_retry_at: Option<Instant>,
    list_at: Option<Instant>,
    list_loading: bool,
    pub(super) list_error: Option<String>,
    /// List changes on their way to VNDB.
    pub(super) saving: HashSet<u32>,
    pub(super) steam_owned: HashSet<u32>,
    pub(super) gog_owned: Vec<gog::Owned>,
    /// Your games at JAST, and the visual novel each is of (by its code).
    pub(super) jast_owned: Vec<jast::Product>,
    pub(super) jast_vns: HashMap<String, u32>,
    /// JAST's games' files (by product code).
    pub(super) jast_files: HashMap<String, (Loaded<Vec<jast::File>>, Instant)>,
    pub(super) signing_in_jast: bool,
    pub(super) typed_jast_email: String,
    pub(super) typed_jast_password: String,
    /// Your games on itch.io, the visual novel each is of (by its code,
    /// "maker/game"), and their uploads (by game).
    pub(super) itch_owned: Vec<itch::Game>,
    pub(super) itch_vns: HashMap<String, u32>,
    pub(super) itch_files: HashMap<u64, (Loaded<Vec<itch::Upload>>, Instant)>,
    pub(super) signing_in_itch: bool,
    pub(super) typed_itch_key: String,
    /// Your games at the stores signed in to on their own pages, and the
    /// visual novel each is of (by its code there).
    pub(super) shop_items: HashMap<Shop, Vec<shop::Item>>,
    /// Shiravune's patches on patch.moe, as last read.
    pub(super) patch_moe: Option<(Loaded<Vec<patchmoe::Patch>>, Instant)>,
    /// Visual novels' posts on the download sites (Kimochi Gaming's,
    /// Ryuugames'), as last looked for: by site and visual novel.
    pub(super) free_posts: HashMap<(FreeSite, u32), FreePosts>,
    pub(super) shop_vns: HashMap<Shop, HashMap<String, u32>>,
    pub(super) signing_in_shop: Option<Shop>,
    /// Discover's tag search: what's typed, and what VNDB found for it.
    pub(super) tag_query: String,
    pub(super) tags_found: Option<(String, Loaded<Vec<(String, String)>>)>,
    /// Stores' prices (by their page's address), as they said.
    pub(super) prices: HashMap<String, (Loaded<Option<prices::Price>>, Instant)>,
    /// What's on sale at the stores (SALE_STORES, matched to VNDB): each
    /// visual novel's biggest discount (its store, its price); when it was
    /// asked. Shown once every store has answered, or after SALES_WAIT
    /// with what's come (those answering later added as they do).
    pub(super) sales: Option<(Loaded<HashMap<u32, (&'static str, prices::Price)>>, Instant)>,
    /// The stores' sales as they answer.
    pub(super) sales_coming: SalesComing,
    /// Steam's playtime: each app's minutes, and when last played (Unix
    /// time); when it was last read.
    pub(super) steam_playtime: HashMap<u32, (u32, i64)>,
    steam_playtime_at: Option<Instant>,
    /// Steam's playtimes wanted from the phone's side (its poll takes it).
    steam_playtime_wanted: bool,
    /// The visual novels of games you own: Steam's and GOG's, and the
    /// other stores' (each read apart: those are slower).
    pub(super) owned_vns: HashSet<u32>,
    owned_base: HashSet<u32>,
    owned_more: HashSet<u32>,
    /// Of those, Steam's and GOG's (as matched against VNDB's lists: so
    /// their filters find those not in the library, whose releases aren't
    /// read).
    owned_on_steam: HashSet<u32>,
    owned_on_gog: HashSet<u32>,
    /// VNDB's lists of Steam's and GOG's games that are visual novels
    /// (read part by part, kept, read again after a month): your games
    /// matched against them. Being read; asked again when.
    catalogue: Catalogue,
    catalogue_path: PathBuf,
    catalogue_pending: bool,
    catalogue_retry_at: Option<Instant>,
    /// Titles looked for on VNDB before (by VNDB's name for the store):
    /// the codes, and what each was found to be.
    title_searched: HashMap<String, (HashSet<String>, HashMap<String, u32>)>,
    stores_at: Option<Instant>,
    /// How many store reads are under way.
    stores_loading: usize,
    pub(super) store_error: Option<String>,
    store_errors_base: Vec<String>,
    store_errors_more: Vec<String>,
    /// What you own, kept between runs (shown at once, read again after).
    owned_path: PathBuf,
    pub(super) steam_installed: HashSet<u32>,
    steam_scanned: Option<Instant>,
    /// Signing in to Steam (cancelled by setting it).
    pub(super) signing_in_steam: Option<Arc<AtomicBool>>,
    pub(super) signing_in_vndb: bool,
    pub(super) signing_in_gog: bool,
    pub(super) typed_token: String,
    pub(super) typed_gog: String,
    pub(super) typed_steam_key: String,
    pub(super) downloads: HashMap<u32, Download>,
    pub(super) filter: VnFilter,
    /// What went wrong with a visual novel's game (by visual novel).
    pub(super) errors: HashMap<u32, String>,
    /// A game for the phone's runtime to start (the phone takes it).
    pub(super) launch: Option<Launch>,
    /// Steam downloads for the phone to start, and to cancel; those under
    /// way (by visual novel).
    pub(super) steam_start: Vec<SteamStart>,
    pub(super) steam_cancel: Vec<u32>,
    pub(super) steam_downloads: HashSet<u32>,
    /// Games' saves syncing with GOG (by visual novel).
    pub(super) saves: super::vn_saves::Saves,
    /// Games' saves syncing through Google Drive (by visual novel).
    pub(super) drive_saves: super::vn_drive_saves::DriveSaves,
    /// Games played but not synced through Drive since, looked for (once,
    /// once signed in to Google).
    drive_pending_looked: bool,
    /// The game the phone's runtime is playing (its saves synced when it
    /// closes).
    pub(super) playing: Option<u32>,
    /// When the phone's runtime was asked to run a game's installer (see
    /// Installed::installer): what it installed is looked for since then.
    pub(super) installing_since: Option<std::time::SystemTime>,
    /// Games played but not synced since, looked for (once, at start).
    pending_looked: bool,
    pub(super) settings: VnSettings,
    settings_path: PathBuf,
    /// The Wine and Proton builds here (looked for while Settings shows).
    pub(super) runners: Vec<runners::Runner>,
    runners_at: Option<Instant>,
    /// Wine and Proton builds to download (their GitHub releases).
    pub(super) runner_releases: Option<Loaded<Vec<runners::Release>>>,
    pub(super) runner_pick: Option<runners::Release>,
    pub(super) runner_download: Option<RunnerDownload>,
    pub(super) runner_error: Option<String>,
    /// The POSIX locales this computer has (Wine can use only those).
    pub(super) locales_here: Vec<String>,
    /// Games' DLC on GOG (by the game's product), and all you own there,
    /// DLC included.
    pub(super) dlcs: HashMap<u64, (Loaded<Vec<gog::Dlc>>, Instant)>,
    pub(super) gog_owned_ids: HashSet<u64>,
    /// In tests: the download sites are looked at (their stand-in's), as a
    /// test asks; otherwise a page never asks the real ones.
    #[cfg(test)]
    pub(super) free_sites_in_tests: bool,
    /// On Linux (a Steam Deck, SteamOS, any Linux with Steam; not in
    /// tests, unless a test says): games, and Ichioshi itself, can be added
    /// to Steam's library, once a Steam account's found here
    /// (steam_accounts).
    pub(super) steam_here: bool,
    /// There's a Game Mode here (a Steam Deck, SteamOS): what to do for
    /// Steam to read its list again is said in its words.
    pub(super) game_mode: bool,
    /// Where Steam is (steam::roots; none in tests, unless a test says).
    pub(super) steam_roots: Vec<PathBuf>,
    /// A Steam account was found here (its list of non-Steam games can be
    /// written), as last read.
    pub(super) steam_accounts: bool,
    /// The visual novels added to Steam as non-Steam games (each its app
    /// id there), and whether Ichioshi itself is there, as last read, and
    /// when.
    pub(super) in_steam: HashMap<u32, u32>,
    pub(super) self_in_steam: bool,
    pub(super) in_steam_read: Option<Instant>,
    /// Started from Steam's library to play a game (`--play-vn`).
    pub(super) from_steam: Option<FromSteam>,
}

/// Ichioshi started from Steam's library to play a visual novel's game
/// (its non-Steam game: `--play-vn <id>`): whether the game has closed
/// (Ichioshi closes too, once its saves are synced).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct FromSteam {
    pub(super) id: u32,
    pub(super) closed: bool,
}

/// A game's DLC, as its page shows it.
pub(super) struct DlcRow {
    pub(super) dlc: gog::Dlc,
    pub(super) owned: bool,
    /// Wanted (with the game, or in it).
    pub(super) on: bool,
    /// In the game's folder (none: the game isn't downloaded).
    pub(super) installed: Option<bool>,
}

impl VnState {
    /// Your VNDB list, asked for again now.
    pub(super) fn read_list_again(&mut self) {
        self.list_at = None;
    }

    pub(super) fn load(state_dir: &Path) -> Self {
        let path = state_dir.join("vn-accounts.json");
        let accounts = std::fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        let settings_path = state_dir.join("vn-settings.json");
        let mut settings: VnSettings = std::fs::read(&settings_path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        // (0.5.28's language: the locale now.)
        if let Some(l) = settings.phone.take_old_language()
            && settings.locale == Default::default()
        {
            settings.locale = l;
        }
        let mut s = VnState {
            library: VnLibrary::load(state_dir.join("vn-library.json")),
            path,
            accounts,
            settings,
            settings_path,
            owned_path: state_dir.join("vn-owned.json"),
            catalogue_path: state_dir.join("vndb-store-games.json"),
            catalogue: std::fs::read(state_dir.join("vndb-store-games.json"))
                .ok()
                .and_then(|b| serde_json::from_slice(&b).ok())
                .unwrap_or_default(),
            ask: Ask {
                language: Some("en".into()),
                ..Default::default()
            },
            steam_here: !cfg!(test) && cfg!(target_os = "linux"),
            game_mode: !cfg!(test) && crate::controller::has_game_mode(),
            steam_roots: if cfg!(test) {
                Vec::new()
            } else {
                steam::roots()
            },
            ..Default::default()
        };
        s.load_owned();
        s
    }

    pub(super) fn save_accounts(&self) {
        match serde_json::to_vec_pretty(&self.accounts) {
            Ok(json) => {
                if let Err(e) = crate::fsutil::write_private(&self.path, &json) {
                    tracing::warn!("couldn't save {}: {e:#}", self.path.display());
                }
            }
            Err(e) => tracing::warn!("couldn't save the accounts: {e}"),
        }
    }

    /// What stores said went wrong, said together.
    fn say_store_errors(&mut self) {
        let all: Vec<String> = (self.store_errors_base.iter())
            .chain(&self.store_errors_more)
            .cloned()
            .collect();
        self.store_error = (!all.is_empty()).then(|| all.join(" · "));
    }

    /// What Discover says while the stores' sales are being found (the
    /// stores not yet answered).
    pub(super) fn sales_finding(&self) -> String {
        match self.sales_coming.waiting.as_slice() {
            [] => "Looking for sales…".into(),
            waiting => format!("Looking for sales (checking {})…", waiting.join(", ")),
        }
    }

    /// Whether VNDB's lists of Steam's and GOG's games have been read whole
    /// (the other stores' may still be being read).
    pub(super) fn catalogue_read(&self) -> bool {
        self.catalogue.done_at > 0
            && !matches!(&self.catalogue.next, Some((l, _)) if l == "gog" || l == "steam")
    }

    /// How far reading VNDB's lists has got: the games read so far.
    pub(super) fn catalogue_count(&self) -> usize {
        self.catalogue.steam.len() + self.catalogue.gog.len()
    }

    fn derive_owned(&mut self) {
        let mut steam: HashSet<u32> = HashSet::new();
        for app in &self.steam_owned {
            if let Some(vns) = self.catalogue.steam.get(app) {
                steam.extend(vns);
            }
        }
        let mut gog: HashSet<u32> = HashSet::new();
        for g in &self.gog_owned {
            if let Some(vns) = self.catalogue.gog.get(&g.slug) {
                gog.extend(vns);
            }
        }
        self.owned_base = steam.union(&gog).copied().collect();
        self.owned_on_steam = steam;
        self.owned_on_gog = gog;
        self.owned_vns = (self.owned_base.union(&self.owned_more)).copied().collect();
    }

    /// VNDB's lists of Steam's and GOG's games, kept.
    fn save_catalogue(&self) {
        match serde_json::to_vec(&self.catalogue) {
            Ok(json) => {
                if let Err(e) = std::fs::write(&self.catalogue_path, json) {
                    tracing::warn!("couldn't save {}: {e}", self.catalogue_path.display());
                }
            }
            Err(e) => tracing::warn!("couldn't save VNDB's lists of games: {e}"),
        }
    }

    /// What you own, kept (shown at once on the next run).
    pub(super) fn save_owned(&self) {
        let demos = self.demo_vns();
        let kept = OwnedKept {
            steam: self.steam_owned.iter().copied().collect(),
            gog: self.gog_owned.clone(),
            jast: self.jast_owned.clone(),
            jast_vns: self.jast_vns.clone(),
            itch: self.itch_owned.clone(),
            itch_vns: self.itch_vns.clone(),
            shops: self.shop_items.clone(),
            shop_vns: self.shop_vns.clone(),
            base: self.owned_base.iter().copied().collect(),
            more: self.owned_more.iter().copied().collect(),
            searched: self.title_searched.clone(),
            known: (self.known.values())
                .filter(|v| {
                    self.owned_vns.contains(&v.id)
                        || demos.contains(&v.id)
                        || self.list.contains_key(&v.id)
                })
                .cloned()
                .collect(),
            steam_playtime: self.steam_playtime.clone(),
            titles: crate::vn::library::TITLES,
        };
        match serde_json::to_vec(&kept) {
            Ok(json) => {
                if let Err(e) = std::fs::write(&self.owned_path, json) {
                    tracing::warn!("couldn't save {}: {e}", self.owned_path.display());
                }
            }
            Err(e) => tracing::warn!("couldn't save what you own: {e}"),
        }
    }

    /// What was kept of what you own (the stores you're still signed in
    /// to's), and the phone's Steam account's games.
    fn load_owned(&mut self) {
        self.add_phone_apps();
        let Some(k) = std::fs::read(&self.owned_path)
            .ok()
            .and_then(|b| serde_json::from_slice::<OwnedKept>(&b).ok())
        else {
            return;
        };
        if self.accounts.steam.is_some() {
            self.steam_owned.extend(k.steam);
        }
        if self.accounts.steam.is_some() || self.accounts.steam_phone.is_some() {
            self.steam_playtime = k.steam_playtime;
        }
        if self.accounts.gog.is_some() {
            self.gog_owned = k.gog;
        }
        if self.accounts.jast.is_some() {
            self.jast_owned = k.jast;
            self.jast_vns = k.jast_vns;
        }
        if self.accounts.itch.is_some() {
            self.itch_owned = k.itch;
            self.itch_vns = k.itch_vns;
        }
        for (s, items) in k.shops {
            if self.accounts.shops.contains_key(&s) {
                self.shop_items.insert(s, items);
            }
        }
        for (s, found) in k.shop_vns {
            if self.accounts.shops.contains_key(&s) {
                self.shop_vns.insert(s, found);
            }
        }
        self.owned_base = k.base.into_iter().collect();
        self.owned_more = k.more.into_iter().collect();
        self.owned_vns = (self.owned_base.union(&self.owned_more)).copied().collect();
        self.title_searched = k.searched;
        // (Titles read an older way: asked of VNDB again.)
        if k.titles >= crate::vn::library::TITLES {
            for v in k.known {
                self.known.insert(v.id, v);
            }
        }
        // (Matched again against VNDB's lists, when they've been read: the
        // stores' filters need them.)
        if !self.catalogue.steam.is_empty() || !self.catalogue.gog.is_empty() {
            let more = self.owned_more.clone();
            self.derive_owned();
            self.owned_more = more;
            self.owned_vns = (self.owned_base.union(&self.owned_more)).copied().collect();
        }
    }

    pub(super) fn save_settings(&self) {
        match serde_json::to_vec_pretty(&self.settings) {
            Ok(json) => {
                if let Err(e) = std::fs::write(&self.settings_path, json) {
                    tracing::warn!("couldn't save {}: {e}", self.settings_path.display());
                }
            }
            Err(e) => tracing::warn!("couldn't save the visual novel settings: {e}"),
        }
    }

    /// What runs a visual novel's Windows game: the one picked for it, if
    /// it's still here, else Settings' one.
    pub(super) fn runner_for(&self, id: u32) -> Option<&runners::Runner> {
        (self.library.find(id).and_then(|e| e.runner.as_ref()))
            .and_then(|p| self.runners.iter().find(|r| &r.path == p))
            .or_else(|| self.runner())
    }

    /// What runs Windows games: the one picked in Settings, if it's still
    /// here, else the automatic one.
    pub(super) fn runner(&self) -> Option<&runners::Runner> {
        (self.settings.runner.as_ref())
            .and_then(|p| self.runners.iter().find(|r| &r.path == p))
            .or_else(|| runners::automatic(&self.runners))
    }

    pub(super) fn save_library(&self) {
        if let Err(e) = self.library.save() {
            tracing::warn!("couldn't save the visual novel library: {e:#}");
        }
    }

    /// A visual novel as known: the library's, its details', your list's.
    pub(super) fn vn(&self, id: u32) -> Option<&Vn> {
        (self.library.find(id).map(|e| &e.vn))
            .or_else(|| match self.details.get(&id) {
                Some((Loaded::Ready((v, _)), _)) => Some(v),
                _ => None,
            })
            .or_else(|| self.known.get(&id))
    }

    /// A visual novel's releases, as known.
    pub(super) fn releases(&self, id: u32) -> &[Release] {
        match self.details.get(&id) {
            Some((Loaded::Ready((_, r)), _)) => r,
            _ => self
                .library
                .find(id)
                .map(|e| e.releases.as_slice())
                .unwrap_or_default(),
        }
    }

    /// Its GOG product you own (none: not owned there).
    pub(super) fn gog_owned_product(&self, id: u32) -> Option<u64> {
        let releases = self.releases(id);
        for r in releases {
            if let Some(o) = self
                .gog_owned
                .iter()
                .find(|o| Some(o.id) == r.gog_id || r.gog.as_deref().is_some_and(|s| s == o.slug))
            {
                return Some(o.id);
            }
        }
        None
    }

    /// Its GOG store page.
    pub(super) fn gog_store(&self, id: u32) -> Option<String> {
        self.releases(id)
            .iter()
            .find_map(|r| r.gog.as_ref())
            .map(|s| format!("https://www.gog.com/en/game/{s}"))
    }

    /// Its Steam apps: the one you own first.
    pub(super) fn steam_apps(&self, id: u32) -> Vec<u32> {
        let mut apps: Vec<u32> = self.releases(id).iter().filter_map(|r| r.steam).collect();
        apps.sort_unstable();
        apps.dedup();
        apps.sort_by_key(|a| !self.steam_owned.contains(a));
        apps
    }

    /// The visual novels you have a store's demo of and don't own: in your
    /// lists (All, the store's), said as demos, but not owned.
    pub(super) fn demo_vns(&self) -> HashSet<u32> {
        let mut out = HashSet::new();
        for (shop, items) in &self.shop_items {
            for i in items.iter().filter(|i| i.is_demo()) {
                if let Some(id) = self.shop_vns.get(shop).and_then(|m| m.get(&i.code))
                    && !self.owned_vns.contains(id)
                {
                    out.insert(*id);
                }
            }
        }
        out
    }

    /// Whether you have only its demo (a store's), not its game.
    pub(super) fn only_demo(&self, id: u32) -> bool {
        !self.owned(id) && self.demo_vns().contains(&id)
    }

    /// Whether you own its game (on Steam or GOG).
    pub(super) fn owned(&self, id: u32) -> bool {
        self.owned_vns.contains(&id)
            || self.gog_owned_product(id).is_some()
            || self
                .steam_apps(id)
                .iter()
                .any(|a| self.steam_owned.contains(a))
    }

    /// Its Steam app the phone's account owns (to download it here).
    pub(super) fn phone_steam_app(&self, id: u32) -> Option<u32> {
        let p = self.accounts.steam_phone.as_ref()?;
        self.steam_apps(id).into_iter().find(|a| p.apps.contains(a))
    }

    /// Whether any store's signed in.
    pub(super) fn stores_signed_in(&self) -> bool {
        self.accounts.steam.is_some()
            || self.accounts.gog.is_some()
            || self.accounts.steam_phone.is_some()
            || self.accounts.jast.is_some()
            || self.accounts.itch.is_some()
            || !self.accounts.shops.is_empty()
    }

    /// Its games you own at the stores signed in to on their own pages:
    /// those of its releases' pages there, and those matched by name.
    pub(super) fn shop_games(&self, id: u32) -> Vec<(Shop, &shop::Item)> {
        let releases = self.releases(id);
        let mut out = Vec::new();
        for (shop, items) in &self.shop_items {
            for i in items {
                let mapped = self.shop_vns.get(shop).and_then(|m| m.get(&i.code)) == Some(&id);
                let linked = releases.iter().any(|r| {
                    let code = match shop {
                        Shop::MangaGamer => &r.mangagamer,
                        Shop::Johren | Shop::Johren18 => &r.johren,
                        Shop::Dlsite => &r.dlsite,
                        Shop::Denpasoft => &r.denpasoft,
                        Shop::KaguraGames => &r.kagura,
                        Shop::Nutaku => &r.nutaku,
                        // (Not linked by VNDB: by name only.)
                        Shop::SekaiProject => &None,
                    };
                    code.as_deref() == Some(i.code.as_str())
                });
                if mapped || linked {
                    out.push((*shop, i));
                }
            }
        }
        out.sort_by_key(|(s, i)| (*s, i.title.clone()));
        out
    }

    /// Its games you own on itch.io: those of its releases' pages there,
    /// and those matched to it by name.
    pub(super) fn itch_games(&self, id: u32) -> Vec<&itch::Game> {
        let releases = self.releases(id);
        (self.itch_owned.iter())
            .filter(|g| {
                let code = g.code();
                code.as_ref().and_then(|c| self.itch_vns.get(c)) == Some(&id)
                    || releases.iter().any(|r| r.itch.is_some() && r.itch == code)
            })
            .collect()
    }

    /// Its games you own at JAST (the game's, its patches'): those of its
    /// releases' JAST products, and those matched to it by name.
    pub(super) fn jast_products(&self, id: u32) -> Vec<&jast::Product> {
        let releases = self.releases(id);
        (self.jast_owned.iter())
            .filter(|p| {
                self.jast_vns.get(&p.code) == Some(&id)
                    || releases.iter().any(|r| r.jast.as_deref() == Some(&p.code))
            })
            .collect()
    }

    /// The Steam apps you own: your profile's (or Web API key's) and the
    /// phone's account's.
    fn add_phone_apps(&mut self) {
        if let Some(p) = &self.accounts.steam_phone {
            self.steam_owned.extend(p.apps.iter().copied());
        }
    }

    /// The library's visual novels: all of them with 18+ on, else those
    /// that aren't 18+ (the rest stay in the library, back with it on).
    pub(super) fn shown_library(
        &self,
        adult_on: bool,
    ) -> impl Iterator<Item = &crate::vn::library::VnEntry> {
        (self.library.items.iter()).filter(move |e| adult_on || !e.is_adult())
    }

    /// Whether a visual novel of yours (the library's, or on your list) is
    /// 18+, as far as it's known.
    pub(super) fn is_adult(&self, id: u32) -> bool {
        match self.library.find(id) {
            Some(e) => e.is_adult(),
            None => self.vn(id).is_some_and(Vn::is_adult),
        }
    }

    /// The visual novels the library page shows, as its filter says:
    /// Library, what you've added yourself; All, every game you own (at any
    /// store, or downloaded here: the library's first); a store's, All's
    /// from that store; a VNDB label's, your list's with that label. 18+
    /// ones only with 18+ on (`adult_on`).
    pub(super) fn shown(&self, adult_on: bool) -> Vec<(u32, &Vn)> {
        let library = self.shown_library(adult_on).map(|e| (e.vn.id, &e.vn));
        if self.filter == VnFilter::Library {
            return library.collect();
        }
        let beyond = |ids: &mut dyn Iterator<Item = &u32>| {
            let mut extra: Vec<(u32, &Vn)> = ids
                .filter(|id| self.library.find(**id).is_none())
                .filter_map(|id| self.known.get(id).map(|v| (*id, v)))
                .filter(|(_, v)| adult_on || !v.is_adult())
                .collect();
            extra.sort_by(|a, b| a.1.title.cmp(&b.1.title));
            extra.dedup_by_key(|e| e.0);
            extra
        };
        if let VnFilter::Label(l) = self.filter {
            let on = |id: &u32| self.list.get(id).and_then(|e| e.label) == Some(l);
            let mut out: Vec<(u32, &Vn)> = library.filter(|(id, _)| on(id)).collect();
            out.extend(beyond(&mut self.list.keys().filter(|id| on(id))));
            return out;
        }
        // (A store's demo: listed, said as one, though not owned.)
        let demos = self.demo_vns();
        let owned = |id: &u32| {
            self.owned_vns.contains(id)
                || demos.contains(id)
                || self
                    .library
                    .find(*id)
                    .is_some_and(|e| e.installed.is_some())
        };
        let mut out: Vec<(u32, &Vn)> = library.filter(|(id, _)| owned(id)).collect();
        out.extend(beyond(&mut self.owned_vns.iter().chain(demos.iter())));
        out.retain(|(id, _)| match self.filter {
            VnFilter::Library | VnFilter::All | VnFilter::Label(_) => true,
            VnFilter::Steam => {
                self.owned_on_steam.contains(id)
                    || self
                        .steam_apps(*id)
                        .iter()
                        .any(|a| self.steam_owned.contains(a))
            }
            VnFilter::Gog => {
                self.owned_on_gog.contains(id) || self.gog_owned_product(*id).is_some()
            }
            VnFilter::Jast => !self.jast_products(*id).is_empty(),
            VnFilter::Itch => !self.itch_games(*id).is_empty(),
            VnFilter::Shop(s) => self.shop_games(*id).iter().any(|(x, _)| *x == s),
        });
        out
    }

    /// The library's filters, in groups, each shown as one chip (a group
    /// of several: its choices beside it): your library; the games you own
    /// (at every store you're signed in to, or one's); your VNDB list's
    /// labels.
    pub(super) fn library_filters(&self, adult_on: bool) -> Vec<FilterGroup> {
        let a = &self.accounts;
        let mut owned = vec![("All stores".to_owned(), VnFilter::All)];
        let stores = [
            (
                a.steam.is_some() || a.steam_phone.is_some(),
                "Steam",
                VnFilter::Steam,
            ),
            (a.gog.is_some(), "GOG", VnFilter::Gog),
            (a.jast.is_some(), "JAST", VnFilter::Jast),
            (a.itch.is_some(), "itch.io", VnFilter::Itch),
        ];
        for (signed_in, name, f) in stores {
            if signed_in {
                owned.push((name.to_owned(), f));
            }
        }
        for shop in Shop::ALL {
            if a.shops.contains_key(&shop) && (!shop.adult() || adult_on) {
                owned.push((shop.name().to_owned(), VnFilter::Shop(shop)));
            }
        }
        let mut out = vec![
            FilterGroup {
                name: "Library",
                choices: vec![("Library".to_owned(), VnFilter::Library)],
            },
            FilterGroup {
                name: "Owned",
                choices: owned,
            },
        ];
        if a.vndb.is_some() {
            out.push(FilterGroup {
                name: "VNDB list",
                choices: (Label::ALL.iter())
                    .map(|l| (l.name().to_owned(), VnFilter::Label(*l)))
                    .collect(),
            });
        }
        out
    }

    /// What the library page says when its filter shows nothing
    /// (`settings`: where Lists is).
    pub(super) fn library_empty(&self, settings: &str) -> String {
        match self.filter {
            VnFilter::Library => {
                "Nothing in your library yet. Add visual novels from Discover, or from All (the \
                 games you own)."
                    .into()
            }
            VnFilter::Label(_) => "No visual novels on your VNDB list with this label.".into(),
            _ if !self.stores_signed_in() => {
                format!("Sign in to your stores ({settings}) to see every game you own here.")
            }
            _ if self.stores_loading > 0 => "Loading your games…".into(),
            VnFilter::All => "None of the games you own are visual novels listed on VNDB.".into(),
            _ => "None of the games you own there are visual novels listed on VNDB.".into(),
        }
    }
}

/// A visual novel's posts on a download site, as last looked for (and when).
pub(super) type FreePosts = (Loaded<Vec<free_sites::Post>>, Instant);

/// A visual novel's page.
pub(super) struct VnPage {
    pub(super) vn: Vn,
    pub(super) origin: Origin,
}

#[derive(Clone, Debug)]
pub(super) enum VnAction {
    Open(Box<Vn>, Origin),
    /// One in the library (or on your list): its page.
    OpenSaved(u32),
    /// The page's visual novel into the library.
    Add,
    Remove(u32),
    AskRemove(u32),
    /// On your VNDB list with this label (none: off it).
    SetLabel(u32, Option<Label>),
    /// Your vote (10 to 100; 0: none).
    Vote(u32, u8),
    /// Discover's search box's words asked.
    Search,
    SetSort(Sort),
    SetLanguage(Option<String>),
    More,
    Retry,
    SetFilter(VnFilter),
    VndbSignIn,
    VndbSignOut,
    SteamSignIn,
    SteamCancel,
    /// Steam on this phone: its sign-in screen; signed out.
    SteamPhoneSignIn,
    SteamPhoneSignOut,
    /// The game from Steam, downloaded on this phone.
    SteamPhoneDownload(u32),
    SteamSignOut,
    SteamSetKey,
    GogOpenSignIn,
    GogSignIn,
    /// JAST: signing in (the email and password typed), out.
    JastSignIn,
    JastSignOut,
    /// A file of a visual novel's JAST game (its product's code, the
    /// file's link): the game downloaded and set up; a patch put in the
    /// game; an extra saved.
    JastGet(u32, String, u64),
    /// itch.io: signing in (the API key pasted), out; an upload of a
    /// visual novel's game there (its game, the upload): the game set up,
    /// a patch put in, an extra saved.
    ItchSignIn,
    ItchSignOut,
    ItchGet(u32, u64, u64),
    /// A store signed in to on its own page (MangaGamer, Johren, DLsite, Denpasoft):
    /// signing in, out; a visual novel's game there (its code) got: the
    /// game set up, or (a patch) put in its game.
    ShopSignIn(Shop),
    ShopSignOut(Shop),
    ShopGet(u32, Shop, String),
    /// A Shiravune patch (patch.moe's: its zip's address) put in its game.
    PatchMoeGet(u32, String),
    /// A visual novel's game from its post on a download site (the post's
    /// address): downloaded from the best file host there, and set up.
    FreeGet(u32, FreeSite, String),
    /// Discover narrowed (or let go).
    Narrow(Narrow),
    /// A file you downloaded yourself (from a store Ichioshi doesn't sign
    /// in to) set up for a visual novel: as its game, or a patch.
    FromFile(u32, FileUse),
    GogSignOut,
    RefreshStores,
    /// The game downloaded from GOG (into its folder).
    Download(u32),
    CancelDownload(u32),
    Play(u32),
    /// The phone's: a Steam game's saves synced with Steam Cloud, without
    /// playing it.
    SteamSync(u32),
    /// Its files deleted (it stays in the library).
    Uninstall(u32),
    OpenFolder(u32),
    /// Steam: install it, or start it.
    SteamInstall(u32),
    SteamPlay(u32),
    /// Its game (downloaded by Ichioshi) added to Steam's library as a
    /// non-Steam game (on Linux: a Steam Deck, SteamOS, a PC with Steam),
    /// or taken out again.
    AddToSteam(u32),
    RemoveFromSteam(u32),
    /// Ichioshi itself added to Steam's library (to start it from Game
    /// Mode).
    AddSelfToSteam,
    /// A game GOG doesn't sync: its saves synced by Ichioshi (or not).
    SyncAnyway(u32, bool),
    /// Games' saves synced with GOG (or not).
    SyncSaves(bool),
    /// A game's saves synced through Google Drive: what's asked from its
    /// page.
    DriveSaves(u32, super::vn_drive_saves::DriveDo),
    /// What runs Windows games (Wine's program or Proton's folder; none:
    /// automatic).
    SetRunner(Option<PathBuf>),
    /// What runs a visual novel's Windows game (none: Settings' choice).
    SetGameRunner(u32, Option<PathBuf>),
    /// Windows' system locale and display language: Settings' (none) or a
    /// visual novel's game's (each none: the default, or Settings').
    SetLocale(Option<u32>, windows_locale::Locale),
    /// A visual novel's game's DLC (its product) wanted or not: downloaded
    /// into it, or taken out, when it's downloaded.
    SetDlc(u32, u64, bool),
    /// The Wine and Proton builds to download, asked of GitHub.
    FindRunners,
    PickRunner(runners::Release),
    /// The picked one downloaded (and then used).
    GetRunner,
    CancelRunner,
    /// One Ichioshi downloaded, deleted.
    DeleteRunner(PathBuf),
}

pub(super) enum VnMsg {
    Found {
        ask: Ask,
        page: u32,
        result: Result<(Vec<Vn>, bool), String>,
    },
    Details {
        id: u32,
        result: Result<(Vn, Vec<Release>), String>,
    },
    /// Visual novels' details (and those VNDB didn't answer); or why
    /// none, and those asked.
    Known(Result<(Vec<Vn>, Vec<u32>), (String, Vec<u32>)>),
    VndbSignedIn(Result<VndbAccount, String>),
    List(Result<Vec<(u32, ListEntry)>, String>),
    Saved {
        id: u32,
        entry: Option<ListEntry>,
        result: Result<(), String>,
    },
    SteamSignedIn(Result<(u64, String, Option<crate::web_sign_in::Session>), String>),
    GogSignedIn(Result<GogAccount, String>),
    JastSignedIn(Result<JastAccount, String>),
    ItchSignedIn(Result<ItchAccount, String>),
    /// Signed in to a store on its own page (its session), or not.
    ShopSignedIn {
        shop: Shop,
        result: Result<crate::web_sign_in::Session, String>,
    },
    /// What you own on Steam and GOG.
    Owned {
        steam: Option<Result<Vec<u32>, String>>,
        gog: Option<Result<Vec<gog::Owned>, String>>,
        /// New GOG tokens (refreshed on the way).
        tokens: Option<gog::Tokens>,
    },
    /// A part of VNDB's list of a store's games (see request_catalogue):
    /// the store, each page's visual novels, the last release read, whether
    /// there are more; or why not.
    CataloguePart {
        link: String,
        result: Result<(Vec<(String, Vec<u32>)>, u32, bool), String>,
    },
    /// What you own at the other stores (read apart: slower).
    OwnedMore {
        /// Your games at JAST, and the visual novel each is of.
        jast: Option<Result<(Vec<jast::Product>, HashMap<String, u32>), String>>,
        jast_tokens: Option<jast::Tokens>,
        /// Your games on itch.io, and the visual novel each is of.
        itch: Option<Result<(Vec<itch::Game>, HashMap<String, u32>), String>>,
        /// Your games at the stores signed in to on their own pages.
        shops: Vec<(
            Shop,
            Result<(Vec<shop::Item>, HashMap<String, u32>), String>,
        )>,
        /// Titles looked for on VNDB this time (by store: their codes).
        searched: Vec<(String, Vec<String>)>,
        vns: Vec<u32>,
    },
    /// An itch.io game's uploads (by game).
    ItchFiles {
        game: u64,
        result: Result<Vec<itch::Upload>, String>,
    },
    /// A store's file got, or a picked one set up (see Got): from where
    /// (said), JAST's renewed token.
    Got {
        id: u32,
        from: &'static str,
        tokens: Option<jast::Tokens>,
        result: Result<Got, String>,
    },
    /// A file picked (on a computer) for a visual novel's game.
    FilePicked {
        id: u32,
        what: FileUse,
        path: Option<PathBuf>,
    },
    /// Stores' prices (by their page's address).
    Prices(HashMap<String, Result<Option<prices::Price>, String>>),
    /// patch.moe's list read.
    PatchMoe(Result<Vec<patchmoe::Patch>, String>),
    /// A visual novel's posts on a download site, looked for.
    FreePosts(FreeSite, u32, Result<Vec<free_sites::Post>, String>),
    /// VNDB's tags found for words (Discover's tag search).
    TagsFound(String, Result<Vec<(String, String)>, String>),
    /// A JAST game's files (by its product code).
    JastFiles {
        code: String,
        tokens: Option<jast::Tokens>,
        result: Result<Vec<jast::File>, String>,
    },
    Downloaded {
        id: u32,
        tokens: Option<gog::Tokens>,
        result: Result<Installed, String>,
    },
    /// A game's saves synced with GOG (or GOG's settings for them asked).
    Saves {
        id: u32,
        job: super::vn_saves::Job,
        tokens: Option<gog::Tokens>,
        state: Box<crate::vn::saves::State>,
        result: Result<Option<crate::vn::saves::Done>, String>,
    },
    /// A game's saves synced through Google Drive (or not).
    DriveSaves {
        id: u32,
        then_play: bool,
        state: Box<crate::vn::drive_saves::State>,
        result: Result<crate::vn::drive_saves::Outcome, String>,
    },
    /// A game (started on a computer) closed, after this many seconds.
    Closed(u32, u64),
    /// What's on sale at a store (see VnState::sales): for the asking
    /// numbered, each visual novel's price there, and the store's games
    /// matched to VNDB on the way (see Catalogue::matched).
    Sales(u64, &'static str, Result<SalesFound, String>),
    /// SALES_WAIT passed since the asking numbered.
    SalesWaited(u64),
    /// Steam's playtime, as its own record here says.
    SteamPlaytime(HashMap<u32, (u32, i64)>),
    /// A game's cover put in Steam's library (for a non-Steam game added).
    SteamCover(Result<(), String>),
    RunnerReleases(Result<Vec<runners::Release>, String>),
    /// A game's DLC on GOG, and all you own there.
    Dlcs {
        product: u64,
        tokens: Option<gog::Tokens>,
        result: Result<(Vec<gog::Dlc>, HashSet<u64>), String>,
    },
    /// A DLC put in or taken out of a downloaded game (its size now).
    DlcChanged {
        id: u32,
        dlc: u64,
        on: bool,
        tokens: Option<gog::Tokens>,
        result: Result<u64, String>,
    },
    /// Locale Remulator got (on Windows, for a game's locale), to start it.
    RemulatorReady {
        id: u32,
        result: Result<(), String>,
    },
    /// A game's installer run on the phone: where it put the game (its
    /// folder, and its program in it), or why it couldn't be found.
    InstalledFound {
        id: u32,
        result: Result<(PathBuf, PathBuf), String>,
    },
    RunnerGot(Result<runners::Runner, String>),
}

/// GOG's tokens, refreshed when they're old.
pub(super) async fn fresh(
    http: &reqwest::Client,
    t: gog::Tokens,
) -> anyhow::Result<(gog::Tokens, bool)> {
    if !t.stale() {
        return Ok((t, false));
    }
    Ok((gog::refresh(http, &t.refresh).await?, true))
}

impl App {
    /// What's asked of VNDB for Discover (18+ ones only with 18+ on).
    pub(super) fn vn_ask(&self) -> Ask {
        // (On sale: those found on sale, by id.)
        let sale_ids = match (&self.vn.sales, self.vn.ask.on_sale) {
            (Some((Loaded::Ready(sales), _)), true) => {
                let mut ids: Vec<u32> = sales.keys().copied().collect();
                ids.sort_unstable();
                ids
            }
            _ => Vec::new(),
        };
        Ask {
            sale_ids,
            adult: self.adult_on(),
            // (Your list's labels are your user's.)
            user: (!self.vn.ask.labels.is_empty())
                .then(|| self.vn.accounts.vndb.as_ref().map(|a| a.user.clone()))
                .flatten(),
            ..self.vn.ask.clone()
        }
    }

    /// A visual novel's patches (VNDB's patch releases: translations, 18+
    /// restorations, fixes), each said in a line, with its links: 18+ ones
    /// only with 18+ on; Discover's language's first, then the newest.
    pub(super) fn vn_patches(&self, id: u32) -> Vec<(String, Vec<(String, String)>)> {
        let mine = self.vn.ask.language.clone().unwrap_or_else(|| "en".into());
        let mut patches: Vec<&Release> = (self.vn.releases(id).iter())
            .filter(|r| r.patch)
            .filter(|r| self.adult_on() || r.minage.is_none_or(|m| m < 18))
            .collect();
        patches.sort_by(|a, b| {
            let mine_first = |r: &Release| {
                !r.languages
                    .iter()
                    .any(|l| l.split('-').next() == Some(&mine))
            };
            mine_first(a)
                .cmp(&mine_first(b))
                .then_with(|| b.released.cmp(&a.released))
        });
        patches
            .into_iter()
            .map(|r| {
                let mut said: Vec<String> = vec![
                    r.languages
                        .iter()
                        .map(|l| language_name(l))
                        .collect::<Vec<_>>()
                        .join(", "),
                ];
                said.push(if r.official {
                    "official".into()
                } else {
                    "fan-made".into()
                });
                if let Some(d) = r.released.as_deref().filter(|d| *d != "TBA") {
                    said.push(d.to_owned());
                } else {
                    said.push("not out yet".into());
                }
                if r.minage.is_some_and(|m| m >= 18) {
                    said.push("18+".into());
                }
                let mut links = r.links.clone();
                links.push(("VNDB".into(), format!("https://vndb.org/r{}", r.id)));
                (format!("{} · {}", said.join(" · "), r.title), links)
            })
            .collect()
    }

    /// How many of a visual novel's patches are left out of vn_patches for
    /// being 18+ (with 18+ off): said, not hidden silently.
    pub(super) fn vn_patches_18(&self, id: u32) -> usize {
        if self.adult_on() {
            return 0;
        }
        (self.vn.releases(id).iter())
            .filter(|r| r.patch && r.minage.is_some_and(|m| m >= 18))
            .count()
    }

    /// The line saying patches are left out for being 18+ (`settings`:
    /// where Show 18+ is), if any are.
    pub(super) fn vn_patches_18_said(&self, id: u32, settings: &str) -> Option<String> {
        match self.vn_patches_18(id) {
            0 => None,
            1 => Some(format!(
                "1 patch is 18+. Turn on Show 18+ ({settings}) to see it."
            )),
            n => Some(format!(
                "{n} patches are 18+. Turn on Show 18+ ({settings}) to see them."
            )),
        }
    }

    /// Where a visual novel is sold, for computers (VNDB's official
    /// releases' store links): each store's page once, with what's sold there
    /// (its languages; 18+); Discover's language's first. 18+ releases' only
    /// with 18+ on; how many pages that leaves out.
    pub(super) fn vn_stores(&self, id: u32) -> (Vec<Store>, usize) {
        let mine = self.vn.ask.language.clone().unwrap_or_else(|| "en".into());
        let mut stores: Vec<Store> = Vec::new();
        let mut left_out: HashSet<String> = HashSet::new();
        let releases = (self.vn.releases(id).iter())
            .filter(|r| r.official && !r.patch)
            .filter(|r| {
                r.platforms.is_empty()
                    || r.platforms
                        .iter()
                        .any(|p| matches!(p.as_str(), "win" | "lin" | "mac"))
            });
        for r in releases {
            let adult = r.minage.is_some_and(|m| m >= 18);
            for (label, url) in &r.links {
                let Some(rank) = STORES.iter().position(|s| s == label) else {
                    continue;
                };
                if adult && !self.adult_on() {
                    left_out.insert(url.clone());
                    continue;
                }
                let store = match stores.iter_mut().find(|s| s.url == *url) {
                    Some(s) => s,
                    None => {
                        stores.push(Store {
                            name: label.clone(),
                            url: url.clone(),
                            rank,
                            ..Default::default()
                        });
                        stores.last_mut().expect("just pushed")
                    }
                };
                for l in &r.languages {
                    if !store.languages.contains(l) {
                        store.languages.push(l.clone());
                    }
                }
                store.adult |= adult;
            }
        }
        left_out.retain(|u| !stores.iter().any(|s| s.url == *u));
        let in_mine = |s: &Store| {
            s.languages
                .iter()
                .any(|l| l.split('-').next() == Some(&mine))
        };
        stores.sort_by(|a, b| in_mine(b).cmp(&in_mine(a)).then(a.rank.cmp(&b.rank)));
        (stores, left_out.len())
    }

    /// The line saying stores are left out for being 18+ (`settings`: where
    /// Show 18+ is), if any are.
    pub(super) fn vn_stores_18_said(&self, id: u32, settings: &str) -> Option<String> {
        match self.vn_stores(id).1 {
            0 => None,
            1 => Some(format!(
                "1 store sells an 18+ version. Turn on Show 18+ ({settings}) to see it."
            )),
            n => Some(format!(
                "{n} stores sell 18+ versions. Turn on Show 18+ ({settings}) to see them."
            )),
        }
    }

    /// Whether visual novels are shown.
    pub(super) fn vns_shown(&self) -> bool {
        self.kind() == MediaKind::VisualNovel
    }

    /// The visual novels folder (beside the manga and novels ones).
    pub(super) fn vn_root(&self) -> PathBuf {
        self.book_root(MediaKind::VisualNovel)
    }

    /// Searching VNDB (from Search): Discover shows what it finds.
    pub(super) fn search_vn(&mut self, words: String) {
        self.vn.typed = words.clone();
        self.vn.ask.words = words;
        self.page = Page::Discover;
    }

    /// What's due for visual novels: Discover's, a page's details, your
    /// list and what you own.
    pub(super) fn vn_tick(&mut self) {
        // Games played but not synced since (Ichioshi closed meanwhile).
        if !self.vn.pending_looked {
            self.vn.pending_looked = true;
            self.sync_pending_saves();
        }
        if !self.vn.drive_pending_looked && self.devices.sync.signed_in() {
            self.vn.drive_pending_looked = true;
            self.sync_pending_drive_saves();
        }
        // The Wine and Proton builds here, while Settings or a game's page
        // shows them (whichever kind of media is picked).
        if matches!(self.page, Page::Settings | Page::Vn(_))
            && !cfg!(any(target_os = "android", target_os = "windows"))
        {
            self.look_for_runners(false);
        }
        // What's in Steam's library, while a game's page or Settings shows
        // it (Steam's list can change meanwhile).
        if self.vn.steam_here
            && matches!(self.page, Page::Settings | Page::Vn(_))
            && (self.vn.in_steam_read).is_none_or(|t| t.elapsed() > Duration::from_secs(30))
        {
            self.read_in_steam();
        }
        if !self.vns_shown() && !matches!(self.page, Page::Vn(_)) {
            return;
        }
        if matches!(self.page, Page::Discover | Page::Results) {
            self.request_vns();
            self.request_vn_tags();
        }
        if let Page::Vn(p) = &self.page {
            let id = p.vn.id;
            self.request_vn_details(id);
            self.request_dlcs(id);
            self.request_jast_files(id);
            self.request_itch_files(id);
            self.request_prices(id);
            self.request_patch_moe();
            self.request_free_posts(id);
        }
        self.request_vn_list();
        self.request_owned();
        self.request_steam_playtime();
        self.request_catalogue();
        self.request_known();
        if !cfg!(target_os = "android")
            && self
                .vn
                .steam_scanned
                .is_none_or(|t| t.elapsed() > Duration::from_secs(30))
        {
            self.vn.steam_scanned = Some(Instant::now());
            self.vn.steam_installed = steam::installed();
        }
    }

    fn request_vns(&mut self) {
        // (On sale: what is, found first.)
        if self.vn.ask.on_sale {
            self.request_sales();
            if !matches!(self.vn.sales, Some((Loaded::Ready(_), _))) {
                return;
            }
        }
        let ask = self.vn_ask();
        let fresh = |(loaded, at): &(Loaded<Paged<Vn>>, Instant)| match loaded {
            Loaded::Loading => true,
            Loaded::Ready(_) => at.elapsed() < KEEP,
            Loaded::Failed(_) => at.elapsed() < Duration::from_secs(60),
        };
        if self.vn.cache.get(&ask).is_some_and(fresh) {
            return;
        }
        self.vn
            .cache
            .insert(ask.clone(), (Loaded::Loading, Instant::now()));
        self.fetch_vns(ask, 1);
    }

    /// What's on sale at the stores (SALE_STORES, each asked apart, as
    /// their own lists of what's on sale say), matched to VNDB (see
    /// store_sales): Steam's and GOG's by its lists of their games (read
    /// first, when they haven't been yet). Again after an hour.
    pub(super) fn request_sales(&mut self) {
        if !self.vn.catalogue_read() {
            self.request_catalogue();
            return;
        }
        let fresh = |(l, at): &(Loaded<_>, Instant)| match l {
            Loaded::Loading => true,
            Loaded::Ready(_) => at.elapsed() < Duration::from_secs(3600),
            Loaded::Failed(_) => at.elapsed() < Duration::from_secs(60),
        };
        if self.vn.sales.as_ref().is_some_and(fresh) {
            return;
        }
        self.vn.sales = Some((Loaded::Loading, Instant::now()));
        let round = self.vn.sales_coming.round + 1;
        self.vn.sales_coming = SalesComing {
            round,
            waiting: SALE_STORES.to_vec(),
            ..SalesComing::default()
        };
        for store in SALE_STORES {
            // (VNDB's list of the store's games, when it's been read; else
            // those matched before.)
            let c = &self.vn.catalogue;
            let catalogue = match store {
                "Steam" => Listed::Steam(c.steam.clone()),
                "GOG" => Listed::Gog(c.gog.clone()),
                _ => match sale_link(store) {
                    Some(l) => match c.store(l) {
                        Some(list) => Listed::Store(list),
                        None => Listed::Matched(c.matched.get(l).cloned().unwrap_or_default()),
                    },
                    None => Listed::Matched(HashMap::new()),
                },
            };
            let http = self.http.clone();
            self.spawn(async move {
                let result =
                    (store_sales(&http, store, catalogue).await).map_err(|e| format!("{e:#}"));
                Msg::Vn(VnMsg::Sales(round, store, result))
            });
        }
        self.spawn(async move {
            tokio::time::sleep(SALES_WAIT).await;
            Msg::Vn(VnMsg::SalesWaited(round))
        });
    }

    /// A store's sales come (or SALES_WAIT passed): kept, and shown once
    /// every store has answered or the wait's over (and something's been
    /// found); shown already, added.
    fn sales_came(&mut self, round: u64, came: Option<StoreSales>) {
        let c = &mut self.vn.sales_coming;
        if round != c.round {
            return;
        }
        match came {
            Some((store, result)) => {
                c.waiting.retain(|s| *s != store);
                match result {
                    Ok(found) => {
                        for (vn, price) in found {
                            let more_off = (c.found.get(&vn))
                                .is_none_or(|(_, p)| price.off.unwrap_or(0) > p.off.unwrap_or(0));
                            if more_off {
                                c.found.insert(vn, (store, price));
                            }
                        }
                    }
                    Err(e) => {
                        tracing::warn!("{store}'s sales: {e}");
                        c.failed.push(format!("{store}: {e}"));
                    }
                }
            }
            None => c.waited = true,
        }
        let Some((shown, at)) = &self.vn.sales else {
            return;
        };
        let at = *at;
        let loading = matches!(shown, Loaded::Loading);
        let all_in = c.waiting.is_empty();
        if loading && !all_in && !(c.waited && !c.found.is_empty()) {
            return;
        }
        let now = if c.found.is_empty() && all_in && c.failed.len() == SALE_STORES.len() {
            Loaded::Failed(format!(
                "couldn't check the stores ({})",
                c.failed.join("; ")
            ))
        } else {
            Loaded::Ready(c.found.clone())
        };
        self.vn.sales = Some((now, at));
    }

    /// A visual novel's sale, when it's on one (its store, its price).
    pub(super) fn vn_sale(&self, id: u32) -> Option<&(&'static str, prices::Price)> {
        match &self.vn.sales {
            Some((Loaded::Ready(sales), _)) => sales.get(&id),
            _ => None,
        }
    }

    /// How long a visual novel's been played: Steam's count for its Steam
    /// apps, and Ichioshi's for its game started here (not Steam's);
    /// seconds, and when last (Unix time). Its releases' Steam apps (and
    /// VNDB's lists', `all`: slower, for its page).
    pub(super) fn playtime(&self, id: u32, all: bool) -> Option<(u64, i64)> {
        let mut secs = 0u64;
        let mut last = 0i64;
        let mut apps: HashSet<u32> = self.vn.steam_apps(id).into_iter().collect();
        if let Some(e) = self.vn.library.find(id) {
            secs += e.played;
            last = e.last_played;
            apps.extend(e.installed.as_ref().and_then(|g| g.steam));
        }
        if all {
            apps.extend(
                (self.vn.catalogue.steam.iter())
                    .filter(|(_, vns)| vns.contains(&id))
                    .map(|(a, _)| *a),
            );
        }
        for a in apps {
            if let Some((minutes, at)) = self.vn.steam_playtime.get(&a) {
                secs += u64::from(*minutes) * 60;
                last = last.max(*at);
            }
        }
        (secs > 0).then_some((secs, last))
    }

    /// A game Ichioshi started (not a Steam one: Steam counts those)
    /// played this long: added to its time.
    pub(super) fn record_played(&mut self, id: u32, secs: u64) {
        let Some(e) = self.vn.library.find_mut(id) else {
            return;
        };
        if secs < 30 || e.installed.as_ref().is_some_and(|g| g.steam.is_some()) {
            // (A Steam game: Steam's count read again.)
            self.vn.steam_playtime_at = None;
            return;
        }
        e.played += secs;
        e.last_played = chrono::Utc::now().timestamp();
        self.vn.save_library();
    }

    /// Steam's playtime read again (now and then): on a computer from
    /// Steam's own record; on the phone asked of Steam (by its side).
    fn request_steam_playtime(&mut self) {
        let every = Duration::from_secs(if cfg!(target_os = "android") {
            3600
        } else {
            600
        });
        if self
            .vn
            .steam_playtime_at
            .is_some_and(|t| t.elapsed() < every)
        {
            return;
        }
        if cfg!(target_os = "android") {
            if self.vn.accounts.steam_phone.is_some() {
                self.vn.steam_playtime_at = Some(Instant::now());
                self.vn.steam_playtime_wanted = true;
            }
            return;
        }
        if self.vn.accounts.steam.is_none() && !steam::present() {
            return;
        }
        self.vn.steam_playtime_at = Some(Instant::now());
        let account = self.vn.accounts.steam.as_ref().map(|a| a.id);
        self.spawn(async move {
            let map = tokio::task::spawn_blocking(move || steam::playtimes(account))
                .await
                .unwrap_or_default();
            Msg::Vn(VnMsg::SteamPlaytime(map))
        });
    }

    /// The phone's Steam playtimes (its side asked Steam): {"games": [{"app",
    /// "minutes", "last"}]}.
    pub(crate) fn steam_phone_playtime(&mut self, said: &serde_json::Value) {
        let map: HashMap<u32, (u32, i64)> = (said["games"].as_array().into_iter().flatten())
            .filter_map(|g| {
                let app = g["app"].as_u64()? as u32;
                let minutes = g["minutes"].as_u64().unwrap_or(0) as u32;
                let last = g["last"].as_i64().unwrap_or(0);
                (minutes > 0 || last > 0).then_some((app, (minutes, last)))
            })
            .collect();
        if !map.is_empty() {
            self.vn.steam_playtime = map;
            self.vn.save_owned();
        }
    }

    /// The next page of Discover's visual novels.
    pub(super) fn vn_more(&mut self) {
        let ask = self.vn_ask();
        let Some((Loaded::Ready(shelf), _)) = self.vn.cache.get_mut(&ask) else {
            return;
        };
        let Some(page) = shelf.wanted() else {
            return;
        };
        shelf.more = More::Loading;
        self.fetch_vns(ask, page);
    }

    fn fetch_vns(&mut self, ask: Ask, page: u32) {
        let http = self.http.clone();
        self.spawn(async move {
            let result = vndb::find(&http, &ask, page)
                .await
                .map_err(|e| format!("{e:#}"));
            Msg::Vn(VnMsg::Found { ask, page, result })
        });
    }

    fn request_vn_details(&mut self, id: u32) {
        let fresh = |(loaded, at): &(Loaded<Details>, Instant)| match loaded {
            Loaded::Loading => true,
            Loaded::Ready(_) => at.elapsed() < Duration::from_secs(3600),
            Loaded::Failed(_) => at.elapsed() < Duration::from_secs(60),
        };
        if self.vn.details.get(&id).is_some_and(fresh) {
            return;
        }
        self.vn
            .details
            .insert(id, (Loaded::Loading, Instant::now()));
        let http = self.http.clone();
        self.spawn(async move {
            let result = vndb::details(&http, id).await.map_err(|e| format!("{e:#}"));
            Msg::Vn(VnMsg::Details { id, result })
        });
    }

    fn request_vn_list(&mut self) {
        let Some(a) = self.vn.accounts.vndb.clone() else {
            return;
        };
        if self.vn.list_loading || self.vn.list_at.is_some_and(|t| t.elapsed() < LIST_EVERY) {
            return;
        }
        self.vn.list_loading = true;
        self.vn.list_at = Some(Instant::now());
        let http = self.http.clone();
        self.spawn(async move {
            let result = vndb::list(&http, &a.token, &a.user)
                .await
                .map_err(|e| format!("{e:#}"));
            Msg::Vn(VnMsg::List(result))
        });
    }

    fn request_owned(&mut self) {
        if !self.vn.stores_signed_in()
            || self.vn.stores_loading > 0
            || self
                .vn
                .stores_at
                .is_some_and(|t| t.elapsed() < STORES_EVERY)
        {
            return;
        }
        self.vn.stores_at = Some(Instant::now());
        let http = self.http.clone();
        // (Signed in to Steam itself on the phone: its licences say what you
        // own; a profile's list needs a Web API key now.)
        let steam = (self.vn.accounts.steam.clone()).filter(|s| {
            s.key.is_some() || s.session.is_some() || self.vn.accounts.steam_phone.is_none()
        });
        let gog = self.vn.accounts.gog.clone();
        // Steam's and GOG's (quick).
        self.vn.stores_loading += 1;
        self.spawn(async move {
            let steam = match steam {
                Some(s) => Some(
                    steam::owned(&http, s.id, s.key.as_deref(), s.session.as_ref())
                        .await
                        .map_err(|e| format!("{e:#}")),
                ),
                None => None,
            };
            let mut tokens = None;
            let gog = match gog {
                Some(g) => Some(
                    async {
                        let (t, refreshed) = fresh(&http, g.tokens).await?;
                        if refreshed {
                            tokens = Some(t.clone());
                        }
                        gog::owned(&http, &t.access).await
                    }
                    .await
                    .map_err(|e| format!("{e:#}")),
                ),
                None => None,
            };
            // (Which visual novels they are: matched apart, see
            // request_matches.)
            Msg::Vn(VnMsg::Owned { steam, gog, tokens })
        });
        // The other stores' (slower: their titles looked for on VNDB, those
        // looked for before not again).
        let jast_account = self.vn.accounts.jast.clone();
        let itch_account = self.vn.accounts.itch.clone();
        let shop_sessions = self.vn.accounts.shops.clone();
        if jast_account.is_none() && itch_account.is_none() && shop_sessions.is_empty() {
            return;
        }
        let before = |link: &str, patches_only: bool| {
            let (codes, found) = self
                .vn
                .title_searched
                .get(link)
                .cloned()
                .unwrap_or_default();
            vndb::Searched {
                codes,
                found,
                patches_only,
            }
        };
        let jast_before = before("jastusa", false);
        let itch_before = before("itch", true);
        let shop_before: HashMap<String, vndb::Searched> = (["mg", "johren", "dlsite"].iter())
            .map(|l| ((*l).to_owned(), before(l, false)))
            .collect();
        let http = self.http.clone();
        self.vn.stores_loading += 1;
        self.spawn(async move {
            let mut vns = Vec::new();
            let mut searched = Vec::new();
            let mut jast_tokens = None;
            let jast = match jast_account {
                Some(a) => Some(
                    async {
                        let (t, renewed) = jast::fresh(&http, a.tokens).await?;
                        if renewed {
                            jast_tokens = Some(t.clone());
                        }
                        let owned = jast::owned(&http, &t.token).await?;
                        let named: Vec<(String, String)> = (owned.iter())
                            .map(|p| (p.code.clone(), p.name.clone()))
                            .collect();
                        let (found, now) = vndb::of_store(&http, "jastusa", &named, &jast_before)
                            .await
                            .unwrap_or_default();
                        searched.push(("jastusa".to_owned(), now));
                        anyhow::Ok((owned, found))
                    }
                    .await
                    .map_err(|e| format!("{e:#}")),
                ),
                None => None,
            };
            if let Some(Ok((_, found))) = &jast {
                vns.extend(found.values().copied());
            }
            let itch = match itch_account {
                Some(a) => Some(
                    async {
                        let owned = itch::owned(&http, &a.key).await?;
                        let named: Vec<(String, String)> = (owned.iter())
                            .filter_map(|g| Some((g.code()?, g.title.clone())))
                            .collect();
                        let (found, now) = vndb::of_store(&http, "itch", &named, &itch_before)
                            .await
                            .unwrap_or_default();
                        searched.push(("itch".to_owned(), now));
                        anyhow::Ok((owned, found))
                    }
                    .await
                    .map_err(|e| format!("{e:#}")),
                ),
                None => None,
            };
            if let Some(Ok((_, found))) = &itch {
                vns.extend(found.values().copied());
            }
            let mut shops = Vec::new();
            for (s, session) in shop_sessions {
                let result = async {
                    let items = match s {
                        Shop::MangaGamer => shop::mangagamer_owned(&http, &session).await?,
                        Shop::Johren | Shop::Johren18 => {
                            shop::johren_owned(&http, &session, s).await?
                        }
                        Shop::Dlsite => shop::dlsite_owned(&http, &session).await?,
                        Shop::Denpasoft | Shop::KaguraGames | Shop::SekaiProject => {
                            shop::woocommerce_owned(&session, s).await?
                        }
                        Shop::Nutaku => shop::nutaku_owned(&http, &session).await?,
                    };
                    // (A demo found by its game's name, without "Demo".)
                    let named: Vec<(String, String)> = (items.iter())
                        .map(|i| (i.code.clone(), i.title_to_match()))
                        .collect();
                    let link = s.vndb_link();
                    let empty = vndb::Searched::default();
                    let before = shop_before.get(link).unwrap_or(&empty);
                    let (found, now) = vndb::of_store(&http, link, &named, before)
                        .await
                        .unwrap_or_default();
                    searched.push((link.to_owned(), now));
                    anyhow::Ok((items, found))
                }
                .await
                .map_err(|e| format!("{e:#}"));
                // (Owned: what you have of a game, not its demo.)
                if let Ok((items, found)) = &result {
                    let demos: Vec<&str> = (items.iter())
                        .filter(|i| i.is_demo())
                        .map(|i| i.code.as_str())
                        .collect();
                    vns.extend(
                        (found.iter())
                            .filter(|(code, _)| !demos.contains(&code.as_str()))
                            .map(|(_, id)| *id),
                    );
                }
                shops.push((s, result));
            }
            vns.sort_unstable();
            vns.dedup();
            Msg::Vn(VnMsg::OwnedMore {
                jast,
                jast_tokens,
                itch,
                shops,
                searched,
                vns,
            })
        });
    }

    /// VNDB's lists of Steam's and GOG's games that are visual novels,
    /// read part by part (GOG's, then Steam's: about 130 parts, a few
    /// minutes with VNDB's limits) when there's a store signed in, kept, and
    /// read again after a month; your games are matched against them as
    /// each part comes.
    fn request_catalogue(&mut self) {
        if self.vn.catalogue_pending
            || self
                .vn
                .catalogue_retry_at
                .is_some_and(|t| Instant::now() < t)
            || !(self.vn.accounts.steam.is_some()
                || self.vn.accounts.steam_phone.is_some()
                || self.vn.accounts.gog.is_some()
                // (What's on sale is matched against it too.)
                || self.vn.ask.on_sale)
        {
            return;
        }
        let c = &mut self.vn.catalogue;
        if c.next.is_none() {
            let month = 30 * 24 * 3600;
            if chrono::Utc::now().timestamp() - c.done_at >= month {
                c.next = Some(("gog".into(), 0));
                c.stores_read.clear();
                c.matched.clear();
            } else if self.vn.ask.on_sale {
                // (The other stores' not read yet, for what's on sale
                // there: theirs.)
                c.next = c.next_store();
                if c.next.is_none() {
                    return;
                }
            } else {
                return;
            }
        }
        let Some((link, after)) = c.next.clone() else {
            return;
        };
        self.vn.catalogue_pending = true;
        let http = self.http.clone();
        self.spawn(async move {
            let result = vndb::linked_page(&http, &link, after)
                .await
                .map_err(|e| format!("{e:#}"));
            Msg::Vn(VnMsg::CataloguePart { link, result })
        });
    }

    /// VNDB's details of visual novels shown that aren't in the library
    /// (your list's, your games').
    fn request_known(&mut self) {
        // (Those VNDB didn't answer: asked again in a while.)
        if self.vn.known_retry_at.is_some_and(|t| Instant::now() < t) {
            return;
        }
        let demos = self.vn.demo_vns();
        let wanted: Vec<u32> = (self.vn.list.keys().chain(self.vn.owned_vns.iter()))
            .chain(demos.iter())
            .filter(|id| self.vn.library.find(**id).is_none())
            // (Kept from before it was asked whether they're 18+: asked.)
            .filter(|id| (self.vn.known.get(id)).is_none_or(|v| v.adults_only.is_none()))
            .filter(|id| !self.vn.known_asked.contains(id))
            .copied()
            .collect();
        // (The library's titles read an older way: its visual novels read
        // again, once. And those not known to be 18+ or not.)
        let mut wanted = wanted;
        let titles_current = self.vn.library.titles_current;
        wanted.extend(
            (self.vn.library.items.iter())
                .filter(|e| !titles_current || e.vn.adults_only.is_none())
                .map(|e| e.vn.id)
                .filter(|id| !self.vn.known_asked.contains(id)),
        );
        if wanted.is_empty() {
            return;
        }
        self.vn.known_asked.extend(&wanted);
        let http = self.http.clone();
        self.spawn(async move {
            let result = vndb::by_ids(&http, &wanted)
                .await
                .map_err(|e| (format!("{e:#}"), wanted));
            Msg::Vn(VnMsg::Known(result))
        });
    }

    pub(super) fn handle_vn_msg(&mut self, msg: VnMsg) {
        match msg {
            VnMsg::Found { ask, page, result } => {
                if page > 1 {
                    let Some((Loaded::Ready(shelf), _)) = self.vn.cache.get_mut(&ask) else {
                        return;
                    };
                    match result {
                        Ok((items, more)) => shelf.add(page, items, more, |v| v.id as u64),
                        Err(e) if shelf.next == Some(page) => shelf.more = More::Failed(e),
                        Err(_) => {}
                    }
                    return;
                }
                let loaded = match result {
                    Ok((items, more)) => Loaded::Ready(Paged::first(items, more)),
                    Err(e) => Loaded::Failed(e),
                };
                self.vn.cache.insert(ask, (loaded, Instant::now()));
            }
            VnMsg::Details { id, result } => {
                if let (Ok((vn, releases)), Some(e)) = (&result, self.vn.library.find_mut(id)) {
                    e.vn = vn.clone();
                    e.releases = releases.clone();
                    self.vn.save_library();
                }
                if let (Ok((vn, _)), Page::Vn(p)) = (&result, &mut self.page)
                    && p.vn.id == id
                {
                    p.vn = vn.clone();
                }
                let loaded = match result {
                    Ok(d) => Loaded::Ready(d),
                    Err(e) => Loaded::Failed(e),
                };
                self.vn.details.insert(id, (loaded, Instant::now()));
            }
            VnMsg::Known(result) => {
                // (Those not read: asked again in two minutes.)
                let unanswered = match result {
                    Ok((list, unanswered)) => {
                        // (The library's own, read again for their titles
                        // and whether they're 18+: those updated, the rest
                        // kept.)
                        let mut library = false;
                        for v in list {
                            if let Some(e) = self.vn.library.find_mut(v.id) {
                                e.vn.title = v.title.clone();
                                e.vn.romaji = v.romaji.clone();
                                e.vn.adults_only = v.adults_only.or(e.vn.adults_only);
                                library = true;
                                continue;
                            }
                            self.vn.known.insert(v.id, v);
                        }
                        if library || !self.vn.library.titles_current {
                            self.vn.library.titles_current |= unanswered.is_empty();
                            self.vn.save_library();
                        }
                        self.vn.save_owned();
                        unanswered
                    }
                    Err((e, asked)) => {
                        tracing::warn!("couldn't read visual novels from VNDB: {e}");
                        asked
                    }
                };
                if !unanswered.is_empty() {
                    for id in &unanswered {
                        self.vn.known_asked.remove(id);
                    }
                    self.vn.known_retry_at = Some(Instant::now() + Duration::from_secs(120));
                }
            }
            VnMsg::VndbSignedIn(result) => {
                self.vn.signing_in_vndb = false;
                match result {
                    Ok(a) => {
                        self.set_info(format!("Signed in to VNDB as {}", a.name));
                        self.vn.accounts.vndb = Some(a);
                        self.vn.typed_token.clear();
                        self.vn.list_at = None;
                        self.vn.list_error = None;
                        self.vn.save_accounts();
                    }
                    Err(e) => self.set_error(format!("Couldn't sign in to VNDB: {e}")),
                }
            }
            VnMsg::List(result) => {
                self.vn.list_loading = false;
                match result {
                    Ok(list) => {
                        self.vn.list = list.into_iter().collect();
                        self.vn.list_error = None;
                        self.note_lists_read();
                    }
                    Err(e) => self.vn.list_error = Some(e),
                }
            }
            VnMsg::Saved { id, entry, result } => {
                self.vn.saving.remove(&id);
                self.vn_note_saved(id, result.is_ok());
                match result {
                    Ok(()) => match entry {
                        Some(e) => {
                            self.vn.list.insert(id, e);
                        }
                        None => {
                            self.vn.list.remove(&id);
                        }
                    },
                    Err(e) => self.set_error(format!("{e}. Your VNDB list wasn't updated")),
                }
            }
            VnMsg::SteamSignedIn(result) => {
                self.vn.signing_in_steam = None;
                match result {
                    Ok((id, name, session)) => {
                        self.set_info(format!("Signed in to Steam as {name}"));
                        let key = self.vn.accounts.steam.take().and_then(|s| s.key);
                        self.vn.accounts.steam = Some(SteamAccount {
                            id,
                            name,
                            key,
                            session,
                        });
                        self.vn.stores_at = None;
                        self.vn.save_accounts();
                    }
                    Err(e) if e.contains("cancelled") || e == "closed" => {}
                    Err(e) => self.set_error(format!("Couldn't sign in to Steam: {e}")),
                }
            }
            VnMsg::ShopSignedIn { shop, result } => self.shop_signed_in(shop, result),
            VnMsg::TagsFound(words, result) => {
                if self
                    .vn
                    .tags_found
                    .as_ref()
                    .is_some_and(|(w, _)| *w == words)
                {
                    let loaded = match result {
                        Ok(t) => Loaded::Ready(t),
                        Err(e) => Loaded::Failed(e),
                    };
                    self.vn.tags_found = Some((words, loaded));
                }
            }
            VnMsg::PatchMoe(result) => {
                let loaded = match result {
                    Ok(list) => Loaded::Ready(list),
                    Err(e) => {
                        tracing::warn!("patch.moe: {e}");
                        Loaded::Failed(e)
                    }
                };
                self.vn.patch_moe = Some((loaded, Instant::now()));
            }
            VnMsg::FreePosts(site, id, result) => {
                let loaded = match result {
                    Ok(posts) => Loaded::Ready(posts),
                    Err(e) => {
                        tracing::warn!("{}: {e}", site.name());
                        Loaded::Failed(e)
                    }
                };
                self.vn
                    .free_posts
                    .insert((site, id), (loaded, Instant::now()));
            }
            VnMsg::Prices(found) => {
                for (url, result) in found {
                    let loaded = match result {
                        Ok(p) => Loaded::Ready(p),
                        Err(e) => Loaded::Failed(e),
                    };
                    self.vn.prices.insert(url, (loaded, Instant::now()));
                }
            }
            VnMsg::ItchSignedIn(result) => {
                self.vn.signing_in_itch = false;
                match result {
                    Ok(a) => {
                        self.set_info(format!("Signed in to itch.io as {}", a.name));
                        self.vn.accounts.itch = Some(a);
                        self.vn.typed_itch_key.clear();
                        self.vn.stores_at = None;
                        self.vn.save_accounts();
                    }
                    Err(e) => self.set_error(format!("Couldn't sign in to itch.io: {e}")),
                }
            }
            VnMsg::ItchFiles { game, result } => {
                let loaded = match result {
                    Ok(files) => Loaded::Ready(files),
                    Err(e) => Loaded::Failed(e),
                };
                self.vn.itch_files.insert(game, (loaded, Instant::now()));
            }
            VnMsg::JastSignedIn(result) => {
                self.vn.signing_in_jast = false;
                match result {
                    Ok(a) => {
                        self.set_info(format!("Signed in to JAST as {}", a.email));
                        self.vn.accounts.jast = Some(a);
                        self.vn.typed_jast_password.clear();
                        self.vn.stores_at = None;
                        self.vn.save_accounts();
                    }
                    Err(e) => self.set_error(format!("Couldn't sign in to JAST: {e}")),
                }
            }
            VnMsg::FilePicked { id, what, path } => {
                if let Some(path) = path {
                    self.set_up_file(id, what, path, false);
                }
            }
            VnMsg::Got {
                id,
                from,
                tokens,
                result,
            } => {
                self.vn.downloads.remove(&id);
                if let (Some(t), Some(a)) = (tokens, &mut self.vn.accounts.jast) {
                    a.tokens = t;
                    self.vn.save_accounts();
                }
                let title = self.vn.vn(id).map(|v| v.title.clone()).unwrap_or_default();
                match result {
                    Ok(Got::Game(installed)) => {
                        if let Some(e) = self.vn.library.find_mut(id) {
                            e.installed = Some(*installed);
                            e.patches.clear();
                        }
                        self.vn.save_library();
                        self.vn.errors.remove(&id);
                        self.set_info(format!("{title} is ready to play"));
                    }
                    Ok(Got::Patch(key)) => {
                        if let Some(e) = self.vn.library.find_mut(id)
                            && !e.patches.contains(&key)
                        {
                            e.patches.push(key);
                        }
                        if let Some(e) = self.vn.library.find_mut(id)
                            && let Some(g) = e.installed.as_mut()
                        {
                            g.bytes = play::size_of(&g.dir);
                        }
                        self.vn.save_library();
                        self.vn.errors.remove(&id);
                        self.set_info(format!("Added the patch to {title}"));
                    }
                    Ok(Got::Extra(dir)) => {
                        self.set_info(format!("Saved in {}", dir.display()));
                    }
                    Err(e) if e.contains("cancelled") => {}
                    Err(e) => {
                        self.vn.errors.insert(id, e.clone());
                        self.set_error(format!("Couldn't set it up ({from}): {e}"));
                    }
                }
            }
            VnMsg::JastFiles {
                code,
                tokens,
                result,
            } => {
                if let (Some(t), Some(a)) = (tokens, &mut self.vn.accounts.jast) {
                    a.tokens = t;
                    self.vn.save_accounts();
                }
                let loaded = match result {
                    Ok(files) => Loaded::Ready(files),
                    Err(e) => Loaded::Failed(e),
                };
                self.vn.jast_files.insert(code, (loaded, Instant::now()));
            }
            VnMsg::GogSignedIn(result) => {
                self.vn.signing_in_gog = false;
                match result {
                    Ok(a) => {
                        self.set_info(format!("Signed in to GOG as {}", a.name));
                        self.vn.accounts.gog = Some(a);
                        self.vn.typed_gog.clear();
                        self.vn.stores_at = None;
                        self.vn.save_accounts();
                    }
                    Err(e) => self.set_error(format!("Couldn't sign in to GOG: {e}")),
                }
            }
            VnMsg::CataloguePart { link, result } => {
                self.vn.catalogue_pending = false;
                match result {
                    Ok((found, last, more)) => {
                        let c = &mut self.vn.catalogue;
                        for (id, vns) in found {
                            match link.as_str() {
                                "steam" => {
                                    if let Ok(app) = id.parse() {
                                        c.steam.insert(app, vns);
                                    }
                                }
                                "gog" => {
                                    c.gog.insert(id, vns);
                                }
                                other => {
                                    c.stores
                                        .entry(other.to_owned())
                                        .or_default()
                                        .insert(id, vns);
                                }
                            }
                        }
                        c.next = match (more, link.as_str()) {
                            (true, _) => Some((link, last)),
                            (false, "gog") => Some(("steam".into(), 0)),
                            (false, "steam") => {
                                c.done_at = chrono::Utc::now().timestamp();
                                None
                            }
                            (false, other) => {
                                c.stores_read.push(other.to_owned());
                                None
                            }
                        };
                        self.vn.derive_owned();
                        self.vn.save_catalogue();
                        self.vn.save_owned();
                        self.request_catalogue();
                    }
                    Err(e) => {
                        tracing::warn!("VNDB's list of {link}'s games: {e}");
                        self.vn.catalogue_retry_at =
                            Some(Instant::now() + Duration::from_secs(120));
                    }
                }
            }
            VnMsg::Owned { steam, gog, tokens } => {
                self.vn.stores_loading = self.vn.stores_loading.saturating_sub(1);
                let mut errors = Vec::new();
                match steam {
                    Some(Ok(apps)) => self.vn.steam_owned = apps.into_iter().collect(),
                    Some(Err(e)) => errors.push(format!("Steam: {e}")),
                    None => self.vn.steam_owned.clear(),
                }
                self.vn.add_phone_apps();
                match gog {
                    Some(Ok(owned)) => self.vn.gog_owned = owned,
                    Some(Err(e)) => errors.push(format!("GOG: {e}")),
                    None => self.vn.gog_owned.clear(),
                }
                if let (Some(t), Some(g)) = (tokens, &mut self.vn.accounts.gog) {
                    g.tokens = t;
                    self.vn.save_accounts();
                }
                self.vn.derive_owned();
                self.vn.store_errors_base = errors;
                self.vn.say_store_errors();
                self.vn.save_owned();
                self.request_catalogue();
            }
            VnMsg::OwnedMore {
                jast,
                jast_tokens,
                itch,
                shops,
                searched,
                vns,
            } => {
                self.vn.stores_loading = self.vn.stores_loading.saturating_sub(1);
                let mut errors = Vec::new();
                match jast {
                    Some(Ok((owned, found))) => {
                        self.vn.jast_owned = owned;
                        self.vn.jast_vns = found;
                    }
                    Some(Err(e)) => errors.push(format!("JAST: {e}")),
                    None => {
                        self.vn.jast_owned.clear();
                        self.vn.jast_vns.clear();
                    }
                }
                if let (Some(t), Some(a)) = (jast_tokens, &mut self.vn.accounts.jast) {
                    a.tokens = t;
                    self.vn.save_accounts();
                }
                match itch {
                    Some(Ok((owned, found))) => {
                        self.vn.itch_owned = owned;
                        self.vn.itch_vns = found;
                    }
                    Some(Err(e)) => errors.push(format!("itch.io: {e}")),
                    None => {
                        self.vn.itch_owned.clear();
                        self.vn.itch_vns.clear();
                    }
                }
                self.vn.shop_items.clear();
                self.vn.shop_vns.clear();
                for (s, result) in shops {
                    match result {
                        Ok((items, found)) => {
                            self.vn.shop_items.insert(s, items);
                            self.vn.shop_vns.insert(s, found);
                        }
                        Err(e) => errors.push(format!("{}: {e}", s.name())),
                    }
                }
                // (Titles looked for: kept, with what each was found to be.)
                for (link, codes) in searched {
                    let found: HashMap<String, u32> = match link.as_str() {
                        "jastusa" => self.vn.jast_vns.clone(),
                        "itch" => self.vn.itch_vns.clone(),
                        _ => (self.vn.shop_vns.values())
                            .flat_map(|m| m.iter().map(|(k, v)| (k.clone(), *v)))
                            .collect(),
                    };
                    let entry = self.vn.title_searched.entry(link).or_default();
                    for c in codes {
                        if let Some(id) = found.get(&c) {
                            entry.1.insert(c.clone(), *id);
                        }
                        entry.0.insert(c);
                    }
                }
                self.vn.owned_more = vns.into_iter().collect();
                self.vn.owned_vns = (self.vn.owned_base.union(&self.vn.owned_more))
                    .copied()
                    .collect();
                self.vn.store_errors_more = errors;
                self.vn.say_store_errors();
                self.vn.save_owned();
            }
            VnMsg::Saves {
                id,
                job,
                tokens,
                state,
                result,
            } => {
                if let (Some(t), Some(g)) = (tokens, &mut self.vn.accounts.gog) {
                    g.tokens = t;
                    self.vn.save_accounts();
                }
                self.saves_done(id, job, *state, result);
            }
            VnMsg::DriveSaves {
                id,
                then_play,
                state,
                result,
            } => self.drive_saves_done(id, then_play, *state, result),
            VnMsg::Closed(id, secs) => {
                self.record_played(id, secs);
                self.game_closed(id);
                if let Some(f) = &mut self.vn.from_steam
                    && f.id == id
                {
                    f.closed = true;
                }
            }
            VnMsg::SteamCover(result) => {
                if let Err(e) = result {
                    tracing::warn!("its cover in Steam's library: {e}");
                }
            }
            VnMsg::Sales(round, store, result) => {
                // (Its games matched to VNDB: kept, whichever asking.)
                if let Ok((_, matched)) = &result
                    && !matched.is_empty()
                    && let Some(link) = sale_link(store)
                {
                    let known = self
                        .vn
                        .catalogue
                        .matched
                        .entry(link.to_owned())
                        .or_default();
                    known.extend(matched.iter().map(|(c, vns)| (c.clone(), vns.clone())));
                    self.vn.save_catalogue();
                }
                self.sales_came(round, Some((store, result.map(|(found, _)| found))));
            }
            VnMsg::SalesWaited(round) => self.sales_came(round, None),
            VnMsg::SteamPlaytime(map) => {
                if !map.is_empty() {
                    self.vn.steam_playtime = map;
                    self.vn.save_owned();
                }
            }
            VnMsg::Dlcs {
                product,
                tokens,
                result,
            } => {
                if let (Some(t), Some(g)) = (tokens, &mut self.vn.accounts.gog) {
                    g.tokens = t;
                    self.vn.save_accounts();
                }
                let loaded = match result {
                    Ok((dlcs, owned)) => {
                        self.vn.gog_owned_ids = owned;
                        Loaded::Ready(dlcs)
                    }
                    Err(e) => Loaded::Failed(e),
                };
                self.vn.dlcs.insert(product, (loaded, Instant::now()));
            }
            VnMsg::DlcChanged {
                id,
                dlc,
                on,
                tokens,
                result,
            } => {
                self.vn.downloads.remove(&id);
                if let (Some(t), Some(g)) = (tokens, &mut self.vn.accounts.gog) {
                    g.tokens = t;
                    self.vn.save_accounts();
                }
                match result {
                    Ok(bytes) => {
                        if let Some(g) = self
                            .vn
                            .library
                            .find_mut(id)
                            .and_then(|e| e.installed.as_mut())
                        {
                            g.dlc.retain(|d| *d != dlc);
                            if on {
                                g.dlc.push(dlc);
                            }
                            g.bytes = bytes;
                        }
                        self.vn.save_library();
                        self.set_info(if on {
                            "Added the DLC to the game"
                        } else {
                            "Removed the DLC from the game"
                        });
                    }
                    Err(e) if e.contains("cancelled") => {}
                    Err(e) => {
                        self.vn.errors.insert(id, e.clone());
                        self.set_error(format!("Couldn't change the DLC: {e}"));
                    }
                }
            }
            VnMsg::InstalledFound { id, result } => self.installed_found(id, result),
            VnMsg::RemulatorReady { id, result } => match result {
                Ok(()) => self.start_game(id),
                Err(e) => {
                    self.vn.errors.insert(id, e.clone());
                    self.set_error(format!("Couldn't download Locale Remulator: {e}"));
                }
            },
            VnMsg::RunnerReleases(result) => {
                self.vn.runner_releases = Some(match result {
                    Ok(list) => {
                        if self.vn.runner_pick.is_none() {
                            self.vn.runner_pick = list.first().cloned();
                        }
                        Loaded::Ready(list)
                    }
                    Err(e) => Loaded::Failed(e),
                });
            }
            VnMsg::RunnerGot(result) => {
                self.vn.runner_download = None;
                match result {
                    Ok(r) => {
                        self.set_info(format!(
                            "{} downloaded. Windows games will run with it",
                            r.name
                        ));
                        self.vn.settings.runner = Some(r.path);
                        self.vn.save_settings();
                        self.vn.runner_error = None;
                    }
                    Err(e) if e == "cancelled" => {}
                    Err(e) => self.vn.runner_error = Some(e),
                }
                self.look_for_runners(true);
            }
            VnMsg::Downloaded { id, tokens, result } => {
                self.vn.downloads.remove(&id);
                if let (Some(t), Some(g)) = (tokens, &mut self.vn.accounts.gog) {
                    g.tokens = t;
                    self.vn.save_accounts();
                }
                match result {
                    Ok(installed) => {
                        let title = self.vn.vn(id).map(|v| v.title.clone()).unwrap_or_default();
                        if let Some(e) = self.vn.library.find_mut(id) {
                            e.installed = Some(installed);
                        }
                        self.vn.save_library();
                        self.vn.errors.remove(&id);
                        self.set_info(format!("{title} is ready to play"));
                    }
                    Err(e) if e.contains("cancelled") => {}
                    Err(e) => {
                        self.vn.errors.insert(id, e.clone());
                        self.set_error(format!("Couldn't download it: {e}"));
                    }
                }
            }
        }
    }

    pub(super) fn vn_action(&mut self, a: VnAction) {
        match a {
            VnAction::Open(vn, origin) => {
                self.cancel_listing();
                let id = vn.id;
                let vn = self.vn.library.find(vn.id).map_or(*vn, |e| e.vn.clone());
                self.page = Page::Vn(VnPage { vn, origin });
                self.check_saves(id);
            }
            VnAction::OpenSaved(id) => {
                if let Some(vn) = self.vn.vn(id).cloned() {
                    self.cancel_listing();
                    self.page = Page::Vn(VnPage {
                        vn,
                        origin: Origin::Library,
                    });
                    self.check_saves(id);
                }
            }
            VnAction::Add => {
                let Page::Vn(p) = &self.page else { return };
                let vn = p.vn.clone();
                let releases = self.vn.releases(vn.id).to_vec();
                let root = self.vn_root();
                self.vn.library.add(&vn, releases, &root);
                self.vn.save_library();
            }
            VnAction::AskRemove(id) => {
                let Some(e) = self.vn.library.find(id) else {
                    return;
                };
                let has = std::fs::read_dir(&e.folder).is_ok_and(|mut d| d.next().is_some());
                if has || self.vn.downloads.contains_key(&id) {
                    self.confirm_delete = Some((DeleteTarget::Vn(id), e.vn.title.clone()));
                } else {
                    self.vn_action(VnAction::Remove(id));
                }
            }
            VnAction::Remove(id) => {
                self.confirm_delete = None;
                if let Some(d) = self.vn.downloads.remove(&id) {
                    d.progress.cancel.store(true, Ordering::Relaxed);
                }
                if let Some(e) = self.vn.library.remove(id) {
                    if self.deletable(&e.folder)
                        && e.folder.starts_with(self.vn_root())
                        && let Err(err) = std::fs::remove_dir_all(&e.folder)
                        && e.folder.exists()
                    {
                        self.set_error(format!("Couldn't delete {}: {err}", e.folder.display()));
                    }
                    self.vn.save_library();
                }
            }
            VnAction::SetLabel(id, label) => {
                self.vn_list_change(id, ListChange::Label(label));
            }
            VnAction::Vote(id, vote) => self.vn_list_change(id, ListChange::Vote(vote)),
            VnAction::Search => self.vn.ask.words = self.vn.typed.trim().to_owned(),
            VnAction::SetSort(s) => self.vn.ask.sort = s,
            VnAction::Narrow(n) => {
                let a = &mut self.vn.ask;
                match n {
                    Narrow::Length(l) => vndb::cycle(&mut a.lengths, &l),
                    Narrow::Platform(p) => vndb::cycle(&mut a.platforms, &p),
                    Narrow::Label(l) => vndb::cycle(&mut a.labels, &l),
                    Narrow::Tag(id, name) => match a.tags.iter().position(|(t, _, _)| *t == id) {
                        None => a.tags.push((id, name, vndb::Choice::Include)),
                        Some(i) if a.tags[i].2 == vndb::Choice::Include => {
                            a.tags[i].2 = vndb::Choice::Exclude
                        }
                        Some(i) => {
                            a.tags.remove(i);
                        }
                    },
                    Narrow::Olang(l) => a.olang = l,
                    Narrow::FromYear(y) => a.from_year = y,
                    Narrow::ToYear(y) => a.to_year = y,
                    Narrow::Ratings(r) => a.ratings = r,
                    Narrow::Devstatus(d) => a.devstatus = d,
                    Narrow::OnSale => a.on_sale = !a.on_sale,
                    Narrow::Clear => a.clear_narrowing(),
                }
            }
            VnAction::SetLanguage(l) => self.vn.ask.language = l,
            VnAction::More => self.vn_more(),
            VnAction::Retry => {
                let ask = self.vn_ask();
                self.vn.cache.remove(&ask);
            }
            VnAction::SetFilter(f) => self.vn.filter = f,
            VnAction::VndbSignIn => {
                let token = self.vn.typed_token.trim().to_owned();
                if token.is_empty() || self.vn.signing_in_vndb {
                    return;
                }
                self.vn.signing_in_vndb = true;
                let http = self.http.clone();
                self.spawn(async move {
                    let result = vndb::account(&http, &token)
                        .await
                        .map(|a| VndbAccount {
                            token,
                            user: a.user,
                            name: a.name,
                            can_write: a.can_write,
                        })
                        .map_err(|e| format!("{e:#}"));
                    Msg::Vn(VnMsg::VndbSignedIn(result))
                });
            }
            VnAction::VndbSignOut => {
                self.vn.accounts.vndb = None;
                self.vn.list.clear();
                self.vn.list_at = None;
                self.vn.save_accounts();
            }
            VnAction::SteamSignIn => {
                if self.vn.signing_in_steam.is_some() {
                    return;
                }
                let cancel = Arc::new(AtomicBool::new(false));
                self.vn.signing_in_steam = Some(cancel.clone());
                let (http, ctx) = (self.http.clone(), self.ctx.clone());
                // (On a computer with the sign-in window: Steam's store's own
                // page, its session kept, what you own read from it, private
                // games too. Without it: Steam's identity sign-in in the
                // browser, your profile's public games.)
                let window = crate::web_sign_in::window_program().is_some();
                self.spawn(async move {
                    use anyhow::Context as _;
                    let result = async {
                        let (id, session) = if window {
                            let session =
                                crate::web_sign_in::on_a_computer(&steam::store_page()).await?;
                            let id = steam::id_of_session(&session)
                                .context("Steam's page didn't sign you in")?;
                            (id, Some(session))
                        } else {
                            let id = steam::sign_in(&http, steam::PORT, &cancel, |url| {
                                ctx.open_url(&url)
                            })
                            .await?;
                            (id, None)
                        };
                        let name = steam::profile_name(&http, id)
                            .await
                            .unwrap_or_else(|_| "Steam".into());
                        anyhow::Ok((id, name, session))
                    }
                    .await
                    .map_err(|e| format!("{e:#}"));
                    Msg::Vn(VnMsg::SteamSignedIn(result))
                });
            }
            VnAction::SteamCancel => {
                if let Some(c) = self.vn.signing_in_steam.take() {
                    c.store(true, Ordering::Relaxed);
                }
            }
            VnAction::SteamSignOut => {
                self.vn.accounts.steam = None;
                self.vn.steam_owned.clear();
                self.vn.stores_at = None;
                self.vn.save_accounts();
            }
            VnAction::SteamSetKey => {
                let key = self.vn.typed_steam_key.trim().to_owned();
                if let Some(s) = &mut self.vn.accounts.steam {
                    s.key = (!key.is_empty()).then_some(key);
                    self.vn.typed_steam_key.clear();
                    self.vn.stores_at = None;
                    self.vn.save_accounts();
                }
            }
            VnAction::GogOpenSignIn => self.ctx.open_url(&gog::sign_in_url()),
            VnAction::GogSignIn => {
                let Some(code) = gog::code_of(&self.vn.typed_gog) else {
                    self.set_error(
                        "Paste the address of the page GOG's sign-in ended on (it contains \
                         \"code=\")",
                    );
                    return;
                };
                if self.vn.signing_in_gog {
                    return;
                }
                self.vn.signing_in_gog = true;
                let http = self.http.clone();
                self.spawn(async move {
                    let result = async {
                        let tokens = gog::sign_in(&http, &code).await?;
                        let name = gog::user_name(&http, &tokens.access)
                            .await
                            .unwrap_or_else(|_| "GOG".into());
                        anyhow::Ok(GogAccount {
                            tokens,
                            name,
                            no_save_sync: false,
                        })
                    }
                    .await
                    .map_err(|e| format!("{e:#}"));
                    Msg::Vn(VnMsg::GogSignedIn(result))
                });
            }
            VnAction::JastSignIn => {
                let email = self.vn.typed_jast_email.trim().to_owned();
                let password = self.vn.typed_jast_password.clone();
                if email.is_empty() || password.is_empty() {
                    self.set_error("Enter your JAST email and password");
                    return;
                }
                if self.vn.signing_in_jast {
                    return;
                }
                self.vn.signing_in_jast = true;
                let http = self.http.clone();
                self.spawn(async move {
                    let result = jast::sign_in(&http, &email, &password)
                        .await
                        .map(|tokens| JastAccount { tokens, email })
                        .map_err(|e| format!("{e:#}"));
                    Msg::Vn(VnMsg::JastSignedIn(result))
                });
            }
            VnAction::JastGet(id, code, link) => self.jast_get(id, &code, link),
            // (The phone's own picker picks it: see the bridge.)
            VnAction::FromFile(id, what) => {
                let title = match what {
                    FileUse::Game => "The game's file (an archive or its installer)",
                    FileUse::Patch => "The patch's file (an archive or its installer)",
                };
                self.spawn(async move {
                    let path = crate::pick::file(
                        title,
                        ("Games and patches", &["zip", "7z", "rar", "exe"]),
                    )
                    .await;
                    Msg::Vn(VnMsg::FilePicked { id, what, path })
                });
            }
            VnAction::ItchSignIn => {
                let key = self.vn.typed_itch_key.trim().to_owned();
                if key.is_empty() || self.vn.signing_in_itch {
                    return;
                }
                self.vn.signing_in_itch = true;
                let http = self.http.clone();
                self.spawn(async move {
                    let result = itch::profile(&http, &key)
                        .await
                        .map(|name| ItchAccount { key, name })
                        .map_err(|e| format!("{e:#}"));
                    Msg::Vn(VnMsg::ItchSignedIn(result))
                });
            }
            VnAction::ItchSignOut => {
                self.vn.accounts.itch = None;
                self.vn.itch_owned.clear();
                self.vn.itch_vns.clear();
                self.vn.itch_files.clear();
                self.vn.stores_at = None;
                self.vn.save_accounts();
            }
            VnAction::ItchGet(id, game, upload) => self.itch_get(id, game, upload),
            // (On the phone, its own sign-in page: see the bridge.)
            VnAction::ShopSignIn(shop) => {
                if self.vn.signing_in_shop.is_some() {
                    return;
                }
                self.vn.signing_in_shop = Some(shop);
                // (Signed in already: again, with that session; a store
                // that tells by its cookies is then only its check again.)
                let page = shop.page().with_session(self.vn.accounts.shops.get(&shop));
                self.spawn(async move {
                    let result = crate::web_sign_in::on_a_computer(&page)
                        .await
                        .map_err(|e| format!("{e:#}"));
                    Msg::Vn(VnMsg::ShopSignedIn { shop, result })
                });
            }
            VnAction::ShopSignOut(shop) => {
                self.vn.accounts.shops.remove(&shop);
                self.vn.shop_items.remove(&shop);
                self.vn.shop_vns.remove(&shop);
                self.vn.stores_at = None;
                self.vn.save_accounts();
            }
            VnAction::ShopGet(id, shop, code) => self.shop_get(id, shop, &code),
            VnAction::PatchMoeGet(id, url) => self.patch_moe_get(id, &url),
            VnAction::FreeGet(id, site, url) => self.free_get(id, site, &url),
            VnAction::JastSignOut => {
                self.vn.accounts.jast = None;
                self.vn.jast_owned.clear();
                self.vn.jast_vns.clear();
                self.vn.jast_files.clear();
                self.vn.stores_at = None;
                self.vn.save_accounts();
            }
            VnAction::GogSignOut => {
                self.vn.accounts.gog = None;
                self.vn.gog_owned.clear();
                self.vn.stores_at = None;
                self.vn.save_accounts();
            }
            VnAction::RefreshStores => {
                self.vn.stores_at = None;
                self.vn.list_at = None;
            }
            VnAction::Download(id) => self.download_game(id),
            VnAction::CancelDownload(id) => {
                if let Some(d) = self.vn.downloads.get(&id) {
                    d.progress.cancel.store(true, Ordering::Relaxed);
                }
                if self.vn.steam_downloads.contains(&id) {
                    self.vn.steam_cancel.push(id);
                }
            }
            // (The phone's sign-in screen is opened by the phone's side.)
            VnAction::SteamPhoneSignIn => {}
            VnAction::SteamPhoneSignOut => {
                // (What you own on Steam: read again, without the phone's.)
                if let Some(p) = self.vn.accounts.steam_phone.take() {
                    self.vn.steam_owned.retain(|a| !p.apps.contains(a));
                }
                self.vn.stores_at = None;
                self.vn.save_accounts();
            }
            VnAction::SteamPhoneDownload(id) => self.steam_phone_download(id),
            VnAction::Play(id) => self.play_with_saves(id),
            VnAction::SteamSync(id) => {
                // (The phone's runtime asked to start it, to sync only.)
                if cfg!(target_os = "android") {
                    self.start_game(id);
                }
                match self.vn.launch.as_mut() {
                    Some(l) if l.steam_app > 0 => l.sync_only = true,
                    _ => {
                        self.vn.launch = None;
                        self.vn.playing = None;
                    }
                }
            }
            VnAction::SyncAnyway(id, on) => self.sync_anyway(id, on),
            VnAction::SyncSaves(on) => self.sync_saves_setting(on),
            VnAction::DriveSaves(id, what) => self.drive_saves_action(id, what),
            VnAction::SetRunner(path) => {
                self.vn.settings.runner = path;
                self.vn.save_settings();
            }
            VnAction::SetLocale(None, l) => {
                self.vn.settings.locale = l;
                self.vn.save_settings();
            }
            VnAction::SetLocale(Some(id), l) => {
                if let Some(e) = self.vn.library.find_mut(id) {
                    e.locale = l;
                    self.vn.save_library();
                }
            }
            VnAction::SetDlc(id, dlc, on) => self.set_dlc(id, dlc, on),
            VnAction::SetGameRunner(id, path) => {
                if let Some(e) = self.vn.library.find_mut(id) {
                    e.runner = path;
                    self.vn.save_library();
                }
            }
            VnAction::FindRunners => {
                self.vn.runner_releases = Some(Loaded::Loading);
                let http = self.http.clone();
                self.spawn(async move {
                    let result = runners::releases(&http).await.map_err(|e| format!("{e:#}"));
                    Msg::Vn(VnMsg::RunnerReleases(result))
                });
            }
            VnAction::PickRunner(r) => self.vn.runner_pick = Some(r),
            VnAction::GetRunner => {
                let Some(release) = self.vn.runner_pick.clone() else {
                    return;
                };
                if self.vn.runner_download.is_some() {
                    return;
                }
                let progress = Arc::new(gog::Progress::default());
                self.vn.runner_download = Some(RunnerDownload {
                    release: release.clone(),
                    progress: progress.clone(),
                });
                self.vn.runner_error = None;
                // (Not the app's client: its 30 seconds would cut the download.)
                let http = crate::net::download_client();
                let own = self.runners_dir();
                self.spawn(async move {
                    let result = runners::install(&http, &release, &own, progress)
                        .await
                        .map_err(|e| format!("{e:#}"));
                    Msg::Vn(VnMsg::RunnerGot(result))
                });
            }
            VnAction::CancelRunner => {
                if let Some(d) = &self.vn.runner_download {
                    d.progress.cancel.store(true, Ordering::Relaxed);
                }
            }
            VnAction::DeleteRunner(path) => {
                let Some(r) = self.vn.runners.iter().find(|r| r.path == path).cloned() else {
                    return;
                };
                match runners::remove(&r, &self.runners_dir()) {
                    Ok(()) => {
                        if self.vn.settings.runner.as_ref() == Some(&path) {
                            self.vn.settings.runner = None;
                            self.vn.save_settings();
                        }
                        // (Games it ran: Settings' choice runs them.)
                        let mut changed = false;
                        for e in &mut self.vn.library.items {
                            if e.runner.as_ref() == Some(&path) {
                                e.runner = None;
                                changed = true;
                            }
                        }
                        if changed {
                            self.vn.save_library();
                        }
                        self.set_info(format!("{} deleted", r.name));
                    }
                    Err(e) => self.set_error(format!("Couldn't delete it: {e:#}")),
                }
                self.look_for_runners(true);
            }
            VnAction::Uninstall(id) => {
                let Some(dir) = (self.vn.library.find(id))
                    .and_then(|e| e.installed.as_ref())
                    .map(|i| i.dir.clone())
                else {
                    return;
                };
                if dir.starts_with(self.vn_root()) && self.deletable(&dir) {
                    let _ = std::fs::remove_dir_all(&dir);
                }
                if let Some(e) = self.vn.library.find_mut(id) {
                    e.installed = None;
                }
                self.vn.save_library();
                // (Its non-Steam game could only fail now: taken out too.)
                if self.vn.in_steam.contains_key(&id) {
                    self.remove_from_steam(id, false);
                }
            }
            VnAction::OpenFolder(id) => {
                if let Some(e) = self.vn.library.find(id) {
                    let dir = e
                        .installed
                        .as_ref()
                        .map_or(e.folder.clone(), |i| i.dir.clone());
                    let _ = std::fs::create_dir_all(&dir);
                    if let Err(e) = super::open_folder(&dir) {
                        self.set_error(format!("Couldn't open the folder: {e}"));
                    }
                }
            }
            VnAction::AddToSteam(id) => self.add_to_steam(id),
            VnAction::RemoveFromSteam(id) => self.remove_from_steam(id, true),
            VnAction::AddSelfToSteam => self.add_self_to_steam(),
            VnAction::SteamInstall(id) | VnAction::SteamPlay(id) => {
                let Some(app) = self.vn.steam_apps(id).first().copied() else {
                    return;
                };
                let install = matches!(a, VnAction::SteamInstall(_));
                let url = if cfg!(target_os = "android") || !steam::present() {
                    steam::store_url(app)
                } else if install {
                    steam::install_uri(app)
                } else {
                    steam::run_uri(app)
                };
                self.ctx.open_url(&url);
                self.vn.steam_scanned = None;
            }
        }
    }

    /// Your notes on a visual novel, to VNDB (empty: taken off).
    pub(super) fn save_vn_note(&mut self, id: u32, text: String) {
        self.vn_list_change(id, ListChange::Notes(text));
        // (It couldn't be: said, and the note's still there to copy.)
        if !self.vn.saving.contains(&id) {
            self.vn_note_saved(id, false);
        }
    }

    /// What came of a note on its way to VNDB: done with, or still being
    /// written.
    fn vn_note_saved(&mut self, id: u32, done: bool) {
        let Some(n) = (self.note.as_mut()).filter(|n| n.saving && n.of == NoteOf::Vn(id)) else {
            return;
        };
        n.saving = false;
        if done {
            self.note = None;
        }
    }

    fn vn_list_change(&mut self, id: u32, change: ListChange) {
        let Some(a) = self.vn.accounts.vndb.clone() else {
            self.set_error("Sign in to VNDB first (Settings › Lists)");
            return;
        };
        if !a.can_write {
            self.set_error("Your VNDB token can't change your list. Create one with list access");
            return;
        }
        if self.vn.saving.contains(&id) {
            return;
        }
        self.vn.saving.insert(id);
        let now = self.vn.list.get(&id).cloned();
        let http = self.http.clone();
        self.spawn(async move {
            let saved = async {
                let mut e = now.unwrap_or_default();
                let mut to = vndb::Set::default();
                match change {
                    ListChange::Label(None) => {
                        crate::net::retrying(|| vndb::remove(&http, &a.token, id)).await?;
                        return anyhow::Ok(None);
                    }
                    ListChange::Label(Some(l)) => {
                        // Its dates are filled in as it has them on VNDB now,
                        // not as they were when the list was read.
                        if matches!(l, Label::Playing | Label::Finished) {
                            e = crate::net::retrying(|| vndb::entry(&http, &a.token, &a.user, id))
                                .await?
                                .unwrap_or_default();
                            (to.started, to.finished) = e.days_for(l, &crate::tracking::today());
                            e.started = to.started.clone().or(e.started);
                            e.finished = to.finished.clone().or(e.finished);
                        }
                        e.label = Some(l);
                        to.label = e.label;
                    }
                    ListChange::Vote(v) => {
                        e.vote = (v > 0).then_some(v.clamp(10, 100));
                        to.vote = Some(v);
                        // (On the list at all: a label, wishlist if none.)
                        e.label = e.label.or(Some(Label::Wishlist));
                        to.label = e.label;
                    }
                    ListChange::Notes(n) => {
                        to.notes = Some(n.clone());
                        e.notes = Some(n).filter(|n| !n.is_empty());
                    }
                }
                crate::net::retrying(|| vndb::set(&http, &a.token, id, &to)).await?;
                Ok(Some(e))
            };
            let (entry, result) = match saved.await {
                Ok(entry) => (entry, Ok(())),
                Err(e) => (None, Err(e)),
            };
            Msg::Vn(VnMsg::Saved {
                id,
                entry,
                result: result.map_err(|e| match crate::net::dropped(&e) {
                    true => "Couldn't reach VNDB".to_owned(),
                    false => format!("{e:#}"),
                }),
            })
        });
    }

    /// The game of a visual novel, from GOG, into its folder (it's added to
    /// the library if it isn't there).
    fn download_game(&mut self, id: u32) {
        if self.vn.downloads.contains_key(&id) {
            return;
        }
        let Some(account) = self.vn.accounts.gog.clone() else {
            self.set_error("Sign in to GOG first (Settings › Lists)");
            return;
        };
        let Some(product) = self.vn.gog_owned_product(id) else {
            self.set_error("You don't own this on GOG");
            return;
        };
        if self.vn.library.find(id).is_none() {
            let Some(vn) = self.vn.vn(id).cloned() else {
                return;
            };
            let releases = self.vn.releases(id).to_vec();
            let root = self.vn_root();
            self.vn.library.add(&vn, releases, &root);
            self.vn.save_library();
        }
        let folder = self
            .vn
            .library
            .find(id)
            .map(|e| e.folder.clone())
            .unwrap_or_default();
        let dlc_off = (self.vn.library.find(id))
            .map(|e| e.dlc_off.clone())
            .unwrap_or_default();
        let progress = Arc::new(gog::Progress::default());
        self.vn.downloads.insert(
            id,
            Download {
                progress: progress.clone(),
                what: "Contacting GOG…".into(),
                from: "GOG",
            },
        );
        self.vn.errors.remove(&id);
        let http = self.http.clone();
        self.spawn(async move {
            let mut tokens = None;
            let result = async {
                let (t, refreshed) = fresh(&http, account.tokens).await?;
                if refreshed {
                    tokens = Some(t.clone());
                }
                get_game(&http, &t.access, product, &folder, &dlc_off, progress).await
            }
            .await
            .map_err(|e| format!("{e:#}"));
            Msg::Vn(VnMsg::Downloaded { id, tokens, result })
        });
    }

    /// Its JAST games' file lists (for its page), as needed.
    fn request_jast_files(&mut self, id: u32) {
        let Some(account) = self.vn.accounts.jast.clone() else {
            return;
        };
        let wanted: Vec<(String, u64)> = (self.vn.jast_products(id).into_iter())
            .filter_map(|p| Some((p.code.clone(), p.translation()?)))
            .collect();
        for (code, translation) in wanted {
            let fresh_enough = |(l, at): &(Loaded<Vec<jast::File>>, Instant)| match l {
                Loaded::Loading => true,
                Loaded::Ready(_) => at.elapsed() < Duration::from_secs(600),
                Loaded::Failed(_) => at.elapsed() < Duration::from_secs(60),
            };
            if self.vn.jast_files.get(&code).is_some_and(fresh_enough) {
                continue;
            }
            self.vn
                .jast_files
                .insert(code.clone(), (Loaded::Loading, Instant::now()));
            let http = self.http.clone();
            let tokens = account.tokens.clone();
            self.spawn(async move {
                let mut renewed = None;
                let result = async {
                    let (t, r) = jast::fresh(&http, tokens).await?;
                    if r {
                        renewed = Some(t.clone());
                    }
                    jast::files(&http, &t.token, translation).await
                }
                .await
                .map_err(|e| format!("{e:#}"));
                Msg::Vn(VnMsg::JastFiles {
                    code,
                    tokens: renewed,
                    result,
                })
            });
        }
    }

    /// Where a visual novel's patches go: its game's folder (downloaded
    /// here; on a computer, its Steam game's, installed by Steam), and the
    /// Wine prefix its installers run in.
    pub(super) fn patch_target(&self, id: u32) -> Option<(PathBuf, String)> {
        if let Some(g) = self.vn.library.find(id).and_then(|e| e.installed.as_ref()) {
            return Some((g.dir.clone(), g.prefix_name()));
        }
        if cfg!(target_os = "android") {
            return None;
        }
        (self.vn.steam_apps(id).into_iter())
            .filter(|a| self.vn.steam_installed.contains(a))
            .find_map(|a| Some((steam::install_dir(a)?, format!("steam-{a}"))))
    }

    /// A file of a visual novel's JAST game got (see VnAction::JastGet).
    fn jast_get(&mut self, id: u32, code: &str, link: u64) {
        if self.vn.downloads.contains_key(&id) {
            return;
        }
        let Some(account) = self.vn.accounts.jast.clone() else {
            self.set_error("Sign in to JAST first (Settings › Lists)");
            return;
        };
        let Some((Loaded::Ready(files), _)) = self.vn.jast_files.get(code) else {
            return;
        };
        let Some(file) = files.iter().find(|f| f.link_id == link).cloned() else {
            return;
        };
        // (A game in parts: all its parts, for the same computers.)
        let parts: Vec<jast::File> = match file.kind {
            jast::Kind::Game => (files.iter())
                .filter(|f| f.kind == jast::Kind::Game && f.platforms == file.platforms)
                .cloned()
                .collect(),
            _ => vec![file.clone()],
        };
        let patch_to = match file.kind {
            jast::Kind::Patch => match self.patch_target(id) {
                Some(t) => Some(t),
                None => {
                    self.set_error("Download the game first. The patch goes in its folder");
                    return;
                }
            },
            _ => None,
        };
        let os = if file.for_os(play::os_here()) {
            play::os_here().to_owned()
        } else {
            "windows".to_owned()
        };
        let prefix_name = match &patch_to {
            Some((_, p)) => p.clone(),
            None => format!("jast-{code}"),
        };
        let Some(set_up) = self.set_up_for(id, os, &prefix_name) else {
            return;
        };
        let how = match (file.kind, patch_to) {
            (jast::Kind::Game, _) => Use::Game(Box::new(Installed {
                jast: Some(code.to_owned()),
                version: file.version.clone(),
                ..Default::default()
            })),
            (jast::Kind::Patch, Some((game, _))) => Use::Patch(jast_key(&file), game),
            (jast::Kind::Patch, None) => return,
            (jast::Kind::Extra, _) => Use::Extra(file.label.clone()),
        };
        let progress = self.vn_download_started(id, "JAST", "Contacting JAST…");
        let http = self.http.clone();
        self.spawn(async move {
            let mut renewed = None;
            let result = async {
                let (t, r) = jast::fresh(&http, account.tokens).await?;
                if r {
                    renewed = Some(t.clone());
                }
                let store = set_up.folder.join(".downloads");
                let mut paths = Vec::new();
                for part in &parts {
                    let url = jast::link(&http, &t.token, part).await?;
                    paths.push(fetch_to(http.get(&url), &store, progress.clone()).await?);
                }
                let got =
                    tokio::task::spawn_blocking(move || set_up_got(set_up, &paths, how)).await??;
                let _ = std::fs::remove_dir_all(&store);
                anyhow::Ok(got)
            }
            .await
            .map_err(|e| format!("{e:#}"));
            Msg::Vn(VnMsg::Got {
                id,
                from: "JAST",
                tokens: renewed,
                result,
            })
        });
    }

    /// VNDB's tags for Discover's tag search, as it's typed (two letters
    /// or more; each search once).
    fn request_vn_tags(&mut self) {
        let words = self.vn.tag_query.trim().to_owned();
        if words.chars().count() < 2
            || self
                .vn
                .tags_found
                .as_ref()
                .is_some_and(|(w, _)| *w == words)
        {
            return;
        }
        self.vn.tags_found = Some((words.clone(), Loaded::Loading));
        let http = self.http.clone();
        let adult = self.adult_on();
        self.spawn(async move {
            let found = vndb::find_tags(&http, &words, adult)
                .await
                .map_err(|e| format!("{e:#}"));
            Msg::Vn(VnMsg::TagsFound(words, found))
        });
    }

    /// The prices of where it's sold (for its page), as needed: asked once
    /// in six hours (a failure again after a minute).
    fn request_prices(&mut self, id: u32) {
        let (stores, _) = self.vn_stores(id);
        let fresh_enough = |(l, at): &(Loaded<Option<prices::Price>>, Instant)| match l {
            Loaded::Loading => true,
            Loaded::Ready(_) => at.elapsed() < Duration::from_secs(6 * 3600),
            Loaded::Failed(_) => at.elapsed() < Duration::from_secs(60),
        };
        let pages: Vec<prices::Page> = (stores.iter())
            .filter(|s| prices::priced(&s.name, &s.url))
            .filter(|s| !self.vn.prices.get(&s.url).is_some_and(fresh_enough))
            .map(|s| prices::Page {
                store: s.name.clone(),
                url: s.url.clone(),
            })
            .collect();
        if pages.is_empty() {
            return;
        }
        // (GOG's prices are by its product's number: its releases'.)
        let gog_ids: HashMap<String, u64> = (self.vn.releases(id).iter())
            .filter_map(|r| {
                let url = r.links.iter().find(|(l, _)| l == "GOG")?.1.clone();
                Some((url, r.gog_id?))
            })
            .collect();
        for p in &pages {
            self.vn
                .prices
                .insert(p.url.clone(), (Loaded::Loading, Instant::now()));
        }
        // (Your sessions at stores you're signed in to on their pages, by
        // host: their pages' prices asked with them.)
        let mut sessions: HashMap<String, String> = HashMap::new();
        for session in self.vn.accounts.shops.values() {
            for (url, cookie) in &session.cookies {
                if let Some(host) = url::Url::parse(url)
                    .ok()
                    .and_then(|u| u.host_str().map(str::to_lowercase))
                    && !cookie.is_empty()
                {
                    sessions.insert(host, cookie.clone());
                }
            }
        }
        // (Each store asked apart, all at once: each price shown as it
        // comes, the quick ones first; Steam's together.)
        let steam: Vec<prices::Page> = (pages.iter())
            .filter(|p| p.store == "Steam")
            .cloned()
            .collect();
        if !steam.is_empty() {
            let http = self.http.clone();
            self.spawn(async move {
                Msg::Vn(VnMsg::Prices(
                    prices::steam_page_prices(&http, &steam).await,
                ))
            });
        }
        let gog_ids = std::sync::Arc::new(gog_ids);
        let sessions = std::sync::Arc::new(sessions);
        for p in pages.into_iter().filter(|p| p.store != "Steam") {
            let (http, gog_ids, sessions) = (self.http.clone(), gog_ids.clone(), sessions.clone());
            self.spawn(async move {
                let got = prices::price_of(&http, &p, &gog_ids, &sessions).await;
                Msg::Vn(VnMsg::Prices(HashMap::from([(p.url, got)])))
            });
        }
    }

    /// A store's price, as known (none: not asked, none said, or failed).
    pub(super) fn store_price(&self, url: &str) -> Option<&prices::Price> {
        match self.vn.prices.get(url) {
            Some((Loaded::Ready(Some(p)), _)) => Some(p),
            _ => None,
        }
    }

    /// Its itch.io games' uploads (for its page), as needed.
    fn request_itch_files(&mut self, id: u32) {
        let Some(account) = self.vn.accounts.itch.clone() else {
            return;
        };
        let wanted: Vec<itch::Game> = self.vn.itch_games(id).into_iter().cloned().collect();
        for game in wanted {
            let fresh_enough = |(l, at): &(Loaded<Vec<itch::Upload>>, Instant)| match l {
                Loaded::Loading => true,
                Loaded::Ready(_) => at.elapsed() < Duration::from_secs(600),
                Loaded::Failed(_) => at.elapsed() < Duration::from_secs(60),
            };
            if self.vn.itch_files.get(&game.id).is_some_and(fresh_enough) {
                continue;
            }
            self.vn
                .itch_files
                .insert(game.id, (Loaded::Loading, Instant::now()));
            let http = self.http.clone();
            let key = account.key.clone();
            self.spawn(async move {
                let result = itch::uploads(&http, &key, &game)
                    .await
                    .map_err(|e| format!("{e:#}"));
                Msg::Vn(VnMsg::ItchFiles {
                    game: game.id,
                    result,
                })
            });
        }
    }

    /// An upload of a visual novel's game on itch.io got (see
    /// VnAction::ItchGet).
    fn itch_get(&mut self, id: u32, game: u64, upload: u64) {
        if self.vn.downloads.contains_key(&id) {
            return;
        }
        let Some(account) = self.vn.accounts.itch.clone() else {
            self.set_error("Sign in to itch.io first (Settings › Lists)");
            return;
        };
        let Some(g) = self.vn.itch_owned.iter().find(|g| g.id == game).cloned() else {
            return;
        };
        let Some((Loaded::Ready(uploads), _)) = self.vn.itch_files.get(&game) else {
            return;
        };
        let Some(u) = uploads.iter().find(|u| u.id == upload).cloned() else {
            return;
        };
        let patch_to = if u.kind == itch::Kind::Patch {
            match self.patch_target(id) {
                Some(t) => Some(t),
                None => {
                    self.set_error("Download the game first. The patch goes in its folder");
                    return;
                }
            }
        } else {
            None
        };
        let os = if u.for_os(play::os_here()) {
            play::os_here().to_owned()
        } else {
            "windows".to_owned()
        };
        let prefix_name = match &patch_to {
            Some((_, p)) => p.clone(),
            None => format!("itch-{game}"),
        };
        let Some(set_up) = self.set_up_for(id, os, &prefix_name) else {
            return;
        };
        let how = match (u.kind, patch_to) {
            (itch::Kind::Game, _) => Use::Game(Box::new(Installed {
                store: Some(format!("itch:{game}")),
                ..Default::default()
            })),
            (itch::Kind::Patch, Some((dir, _))) => Use::Patch(format!("itch:{game}:{upload}"), dir),
            (itch::Kind::Patch, None) => return,
            (itch::Kind::Extra, _) => Use::Extra(u.name.clone()),
        };
        let progress = self.vn_download_started(id, "itch.io", "Contacting itch.io…");
        let http = self.http.clone();
        self.spawn(async move {
            let result = async {
                let store = set_up.folder.join(".downloads");
                let path = fetch_to(
                    itch::download(&http, &account.key, &g, &u),
                    &store,
                    progress,
                )
                .await?;
                let paths = vec![path];
                let got =
                    tokio::task::spawn_blocking(move || set_up_got(set_up, &paths, how)).await??;
                let _ = std::fs::remove_dir_all(&store);
                anyhow::Ok(got)
            }
            .await
            .map_err(|e| format!("{e:#}"));
            Msg::Vn(VnMsg::Got {
                id,
                from: "itch.io",
                tokens: None,
                result,
            })
        });
    }

    /// Signed in to a store on its own page: its session kept (none came
    /// back: said).
    pub(crate) fn shop_signed_in(
        &mut self,
        shop: Shop,
        result: Result<crate::web_sign_in::Session, String>,
    ) {
        self.vn.signing_in_shop = None;
        match result {
            Ok(s) if s.is_empty() => self.set_error(format!(
                "{} didn't keep you signed in. Sign in again",
                shop.name()
            )),
            Ok(s) => {
                self.set_info(format!("Signed in to {}", shop.name()));
                self.vn.accounts.shops.insert(shop, s);
                self.vn.stores_at = None;
                self.vn.save_accounts();
            }
            Err(e) if e == "closed" => {}
            Err(e) => self.set_error(format!("Couldn't sign in to {}: {e}", shop.name())),
        }
    }

    /// A visual novel's game at a store signed in to on its own page got
    /// (see VnAction::ShopGet): its files (a game's parts, or a patch's)
    /// downloaded with your session there, and set up.
    fn shop_get(&mut self, id: u32, s: Shop, code: &str) {
        if self.vn.downloads.contains_key(&id) {
            return;
        }
        let Some(session) = self.vn.accounts.shops.get(&s).cloned() else {
            self.set_error(format!("Sign in to {} first (Settings › Lists)", s.name()));
            return;
        };
        let Some(item) = (self.vn.shop_items.get(&s))
            .and_then(|items| items.iter().find(|i| i.code == code))
            .cloned()
        else {
            return;
        };
        let key = format!("{}:{}", s.key(), item.code);
        let patch_to = if item.is_patch() {
            match self.patch_target(id) {
                Some(t) => Some(t),
                None => {
                    self.set_error("Download the game first. The patch goes in its folder");
                    return;
                }
            }
        } else {
            None
        };
        let prefix_name = match &patch_to {
            Some((_, p)) => p.clone(),
            None => key.replace(':', "-"),
        };
        let Some(set_up) = self.set_up_for(id, "windows".into(), &prefix_name) else {
            return;
        };
        let how = match patch_to {
            Some((dir, _)) => Use::Patch(key, dir),
            None => Use::Game(Box::new(Installed {
                store: Some(key),
                demo: item.is_demo(),
                ..Default::default()
            })),
        };
        let progress = self.vn_download_started(id, s.name(), &format!("Contacting {}…", s.name()));
        let http = self.http.clone();
        self.spawn(async move {
            let result = async {
                let (files, serial) = match s {
                    Shop::MangaGamer | Shop::Denpasoft | Shop::KaguraGames | Shop::SekaiProject => {
                        (item.files.clone(), None)
                    }
                    Shop::Nutaku => (shop::nutaku_files(&http, &session, &item).await?, None),
                    Shop::Johren | Shop::Johren18 => {
                        (shop::johren_files(&http, &session, s, &item).await?, None)
                    }
                    Shop::Dlsite => shop::dlsite_files(&http, &session, &item).await?,
                };
                if files.is_empty() {
                    anyhow::bail!("{} doesn't list a download for this", s.name());
                }
                let store = set_up.folder.join(".downloads");
                let mut paths = Vec::new();
                for f in &files {
                    let req = shop::download_request(&http, &session, s, &f.url).await?;
                    let at = (req.try_clone())
                        .and_then(|r| r.build().ok())
                        .map(|r| r.url().to_string())
                        .unwrap_or_else(|| f.url.clone());
                    match fetch_to(req, &store, progress.clone()).await {
                        Ok(p) => paths.push(p),
                        // (Refused, most likely by the site's browser
                        // check (Cloudflare's, which turns away all but a
                        // browser): the browser downloads it.)
                        Err(e) if format!("{e:#}").contains("403") => {
                            tracing::info!("{}: {e:#}; downloading it in the browser", s.name());
                            let name = (at.split(['?', '#']).next().unwrap_or(&at))
                                .rsplit('/')
                                .find(|n| !n.is_empty())
                                .unwrap_or("download")
                                .to_owned();
                            let to = store.join(crate::engine::sanitize_folder_name(&name));
                            crate::web_sign_in::save_in_browser(&at, &to, session.cookies.clone())
                                .await
                                .map_err(|b| {
                                    anyhow::anyhow!("{e:#}; {b:#}. {}", shop::bot_check_said(s))
                                })?;
                            paths.push(to);
                        }
                        Err(e) => return Err(e),
                    }
                }
                // (A game's serial number, kept beside it.)
                if let Some(serial) = serial {
                    let _ = std::fs::create_dir_all(&set_up.folder);
                    let _ = std::fs::write(
                        set_up.folder.join("Serial number.txt"),
                        format!("{}: {serial}\n", s.name()),
                    );
                }
                let got =
                    tokio::task::spawn_blocking(move || set_up_got(set_up, &paths, how)).await??;
                let _ = std::fs::remove_dir_all(&store);
                anyhow::Ok(got)
            }
            .await
            .map_err(|e| format!("{e:#}"));
            Msg::Vn(VnMsg::Got {
                id,
                from: s.name(),
                tokens: None,
                result,
            })
        });
    }

    /// What setting a file up for a visual novel needs (it put in the
    /// library first, if it isn't): its game's OS, its Wine prefix's name.
    pub(super) fn set_up_for(&mut self, id: u32, os: String, prefix_name: &str) -> Option<SetUp> {
        if self.vn.library.find(id).is_none() {
            let vn = self.vn.vn(id).cloned()?;
            let releases = self.vn.releases(id).to_vec();
            let root = self.vn_root();
            self.vn.library.add(&vn, releases, &root);
            self.vn.save_library();
        }
        self.look_for_runners(true);
        let entry = self.vn.library.find(id)?;
        Some(SetUp {
            folder: entry.folder.clone(),
            title: entry.vn.title.clone(),
            os,
            runner: self.vn.runner_for(id).cloned(),
            runners_dir: self.runners_dir(),
            prefix: self.state_dir.join("wine-prefixes").join(prefix_name),
            passwords: Vec::new(),
            also: Vec::new(),
        })
    }

    /// A download for a visual novel under way (its progress, shown on its
    /// page): from a store ("JAST"), what it's doing first.
    pub(super) fn vn_download_started(
        &mut self,
        id: u32,
        from: &'static str,
        what: &str,
    ) -> Arc<gog::Progress> {
        let progress = Arc::new(gog::Progress::default());
        self.vn.downloads.insert(
            id,
            Download {
                progress: progress.clone(),
                what: what.into(),
                from,
            },
        );
        self.vn.errors.remove(&id);
        progress
    }

    /// A file you picked set up for a visual novel: as its game, or a
    /// patch put in its game (`remove`: the picked file is a copy, taken
    /// away after; the phone's).
    pub(super) fn set_up_file(&mut self, id: u32, what: FileUse, path: PathBuf, remove: bool) {
        if self.vn.downloads.contains_key(&id) {
            return;
        }
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        match what {
            FileUse::Game => {
                let base = Installed {
                    store: Some("file".into()),
                    ..Default::default()
                };
                let Some(set_up) = self.set_up_for(id, "windows".into(), "file") else {
                    return;
                };
                // (Its prefix: named after its folder.)
                let prefix = Installed {
                    dir: set_up.folder.join("Game"),
                    ..base.clone()
                }
                .prefix_name();
                let set_up = SetUp {
                    prefix: self.state_dir.join("wine-prefixes").join(prefix),
                    ..set_up
                };
                self.spawn_file_set_up(id, set_up, path, Use::Game(Box::new(base)), remove);
            }
            FileUse::Patch => {
                let Some((game, prefix)) = self.patch_target(id) else {
                    self.set_error("Download the game first. The patch goes in its folder");
                    return;
                };
                let Some(set_up) = self.set_up_for(id, "windows".into(), &prefix) else {
                    return;
                };
                let how = Use::Patch(format!("file:{name}"), game);
                self.spawn_file_set_up(id, set_up, path, how, remove);
            }
        }
    }

    /// The phone's picker copied a file into a visual novel's folder's
    /// .import (`added`: how many; what couldn't be, or wasn't an archive
    /// or installer): set up from there, then taken away.
    pub(crate) fn vn_picked(
        &mut self,
        id: u32,
        what: FileUse,
        added: usize,
        failed: Vec<String>,
        other: Vec<String>,
    ) {
        if let Some(f) = failed.first() {
            self.set_error(format!("Couldn't copy it: {f}"));
            return;
        }
        if added == 0 {
            if let Some(o) = other.first() {
                self.set_error(format!("{o} isn't a zip, 7z, RAR or installer"));
            }
            return;
        }
        let Some(folder) = self.vn.library.find(id).map(|e| e.folder.join(".import")) else {
            return;
        };
        let newest = std::fs::read_dir(&folder)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().is_file())
            .max_by_key(|e| e.metadata().and_then(|m| m.modified()).ok())
            .map(|e| e.path());
        if let Some(path) = newest {
            self.set_up_file(id, what, path, true);
        }
    }

    fn spawn_file_set_up(&mut self, id: u32, set_up: SetUp, path: PathBuf, how: Use, remove: bool) {
        let _ = self.vn_download_started(id, "a file", "Setting up…");
        self.spawn(async move {
            let files = vec![path.clone()];
            let result = tokio::task::spawn_blocking(move || set_up_got(set_up, &files, how))
                .await
                .map_err(anyhow::Error::from)
                .and_then(|r| r)
                .map_err(|e| format!("{e:#}"));
            if remove {
                let _ = std::fs::remove_file(&path);
            }
            Msg::Vn(VnMsg::Got {
                id,
                from: "a file",
                tokens: None,
                result,
            })
        });
    }

    /// Signed in to Steam on the phone: its account and games.
    pub(crate) fn steam_phone_signed_in(&mut self, account: String, apps: Vec<u32>) {
        self.set_info(format!("Signed in to Steam on this phone as {account}"));
        self.vn.accounts.steam_phone = Some(PhoneSteam { account, apps });
        self.vn.add_phone_apps();
        self.vn.stores_at = None;
        self.vn.save_accounts();
    }

    /// A visual novel's game from Steam, downloaded on the phone (the phone
    /// does it; it's asked for by `steam_start`).
    fn steam_phone_download(&mut self, id: u32) {
        if self.vn.downloads.contains_key(&id) {
            return;
        }
        let Some(app) = self.vn.phone_steam_app(id) else {
            self.set_error("The Steam account on this phone doesn't own this");
            return;
        };
        if self.vn.library.find(id).is_none() {
            let Some(vn) = self.vn.vn(id).cloned() else {
                return;
            };
            let releases = self.vn.releases(id).to_vec();
            let root = self.vn_root();
            self.vn.library.add(&vn, releases, &root);
            self.vn.save_library();
        }
        let folder = self
            .vn
            .library
            .find(id)
            .map(|e| e.folder.clone())
            .unwrap_or_default();
        self.vn.downloads.insert(
            id,
            Download {
                progress: Arc::new(gog::Progress::default()),
                what: "Contacting Steam…".into(),
                from: "Steam",
            },
        );
        self.vn.errors.remove(&id);
        self.vn.steam_downloads.insert(id);
        self.vn.steam_start.push(SteamStart {
            id,
            app,
            dir: folder.join("Steam"),
        });
    }

    /// For the phone's poll: whether Steam downloads are under way, and
    /// those to start and cancel (taken).
    pub(crate) fn steam_phone_poll(&mut self) -> serde_json::Value {
        serde_json::json!({
            "active": !self.vn.steam_downloads.is_empty(),
            "start": std::mem::take(&mut self.vn.steam_start),
            "cancel": std::mem::take(&mut self.vn.steam_cancel),
            "playtime": std::mem::take(&mut self.vn.steam_playtime_wanted),
        })
    }

    /// How the phone's Steam downloads are going (what it said): their
    /// progress, and those finished (the game, how it starts; or why not).
    pub(crate) fn steam_phone_state(&mut self, state: &serde_json::Value) {
        for job in state["jobs"].as_array().into_iter().flatten() {
            let Some(id) = job["id"].as_u64().map(|i| i as u32) else {
                continue;
            };
            if !self.vn.steam_downloads.contains(&id) {
                continue;
            }
            if job["done"] != true {
                if let Some(d) = self.vn.downloads.get_mut(&id) {
                    let f = job["fraction"].as_f64().unwrap_or(0.0).clamp(0.0, 1.0);
                    d.progress.total.store(1000, Ordering::Relaxed);
                    d.progress
                        .done
                        .store((f * 1000.0) as u64, Ordering::Relaxed);
                    d.what = job["status"]
                        .as_str()
                        .unwrap_or("Downloading from Steam")
                        .to_owned();
                }
                continue;
            }
            self.vn.downloads.remove(&id);
            self.vn.steam_downloads.remove(&id);
            match job["error"].as_str() {
                Some("cancelled") => {}
                Some(e) => {
                    self.vn.errors.insert(id, e.to_owned());
                    self.set_error(format!("Couldn't download it from Steam: {e}"));
                }
                None => {
                    let dir = PathBuf::from(job["dir"].as_str().unwrap_or_default());
                    let app = self.vn.phone_steam_app(id);
                    let installed = Installed {
                        gog: 0,
                        steam: app,
                        version: String::new(),
                        os: "windows".into(),
                        bytes: play::size_of(&dir),
                        exe: PathBuf::from(job["exe"].as_str().unwrap_or_default()),
                        args: job["args"].as_str().unwrap_or_default().to_owned(),
                        working_dir: PathBuf::from(job["working_dir"].as_str().unwrap_or_default()),
                        dir,
                        sync_anyway: false,
                        dlc: Vec::new(),
                        jast: None,
                        store: None,
                        demo: false,
                        installer: false,
                        protection: String::new(),
                    };
                    let title = self.vn.vn(id).map(|v| v.title.clone()).unwrap_or_default();
                    if let Some(e) = self.vn.library.find_mut(id) {
                        e.installed = Some(installed);
                    }
                    self.vn.save_library();
                    self.set_info(format!("{title} is ready to play"));
                }
            }
        }
    }

    /// A game set up to start the wrong way, as an earlier Ichioshi set it
    /// up: started the right way, and kept so.
    pub(super) fn start_rightly(&mut self, id: u32) {
        // (A Ren'Py game set up with one of its launcher's copies under
        // lib, which can't find the game's script: its launcher, kept.)
        let mut fixed = false;
        if let Some(g) = self
            .vn
            .library
            .find_mut(id)
            .and_then(|e| e.installed.as_mut())
            && g.steam.is_none()
            && let Some(launcher) = install::renpy_launcher(&g.dir)
            && launcher != g.exe
            && (g.exe.components()).any(|c| c.as_os_str().eq_ignore_ascii_case("lib"))
        {
            g.working_dir = launcher.parent().map(Path::to_owned).unwrap_or_default();
            g.exe = launcher;
            fixed = true;
        }
        // (A game set up with its own program, where its release starts it
        // through a launcher of its own, without which it closes: the
        // launcher, kept.)
        if let Some(g) = self
            .vn
            .library
            .find_mut(id)
            .and_then(|e| e.installed.as_mut())
            && g.steam.is_none()
            && let Some(l) = install::release_launcher(&g.dir)
            && l.starts == g.exe
        {
            tracing::info!(
                "{}: started through its release's launcher, {}",
                g.exe.display(),
                l.program.display()
            );
            g.working_dir = l.program.parent().map(Path::to_owned).unwrap_or_default();
            g.exe = l.program;
            fixed = true;
        }
        // (A release of its installer set up with its crack's program, as
        // an earlier Ichioshi set it up, which closes at once away from the
        // game's data: its installer, run first, as it's set up now.)
        let title = (self.vn.library.find(id))
            .map(|e| e.vn.title.clone())
            .unwrap_or_default();
        if let Some(g) = self
            .vn
            .library
            .find_mut(id)
            .and_then(|e| e.installed.as_mut())
            && g.steam.is_none()
            && !g.installer
            && install::in_crack_folder(&g.exe)
            && let Some(installer) = install::release_installer(&g.dir, &title)
            && let Ok(form) = install::form_of(&g.dir.join(&installer))
        {
            tracing::info!(
                "{}: a crack's program, its release's installer instead, {}",
                g.exe.display(),
                installer.display()
            );
            g.args = install::silent_args(form, &format!("D:\\{}", install::INSTALLED)).join(" ");
            g.exe = installer;
            g.working_dir = PathBuf::new();
            g.installer = true;
            g.protection = (install::protection_in(&g.dir).unwrap_or_default()).to_owned();
            fixed = true;
        }
        // (A release of its installer set up before its copy protection was
        // looked for: looked for.)
        if let Some(g) = self
            .vn
            .library
            .find_mut(id)
            .and_then(|e| e.installed.as_mut())
            && g.installer
            && g.protection.is_empty()
            && let Some(p) = install::protection_in(&g.dir)
        {
            g.protection = p.to_owned();
            fixed = true;
        }
        if fixed && let Err(e) = self.vn.library.save() {
            tracing::warn!("couldn't save the library: {e:#}");
        }
    }

    /// The game started (its saves already synced, if they're to be).
    pub(super) fn start_game(&mut self, id: u32) {
        self.start_rightly(id);
        let Some(e) = self.vn.library.find(id) else {
            return;
        };
        let Some(game) = e.installed.clone() else {
            return;
        };
        // (Its copy protection doesn't work in Wine, as it would run here.)
        if let Some(why) = game.unplayable_here() {
            self.vn.errors.insert(id, why.clone());
            self.set_error(format!("Couldn't start it: {why}"));
            return;
        }
        let prefixes = self.state_dir.join("wine-prefixes");
        if cfg!(target_os = "android") {
            let o = e.phone.over(&self.vn.settings.phone);
            self.vn.launch = Some(Launch {
                title: e.vn.title.clone(),
                dir: game.dir.clone(),
                exe: game.exe.clone(),
                args: game.args.clone(),
                working_dir: game.working_dir.clone(),
                prefix: prefixes.join(game.prefix_name()),
                locale: windows_locale::phone(
                    &e.locale.over(&self.vn.settings.locale),
                    e.vn.olang.as_deref(),
                ),
                proton: o.proton.unwrap_or_default(),
                driver: o.driver.unwrap_or_default(),
                dxvk: o.dxvk.unwrap_or_default(),
                resolution: o.resolution.unwrap_or_default(),
                fullscreen: o.fullscreen.unwrap_or(true),
                steam_app: game.steam.unwrap_or(0),
                sync_only: false,
                installing: game.installer,
            });
            self.vn.playing = Some(id);
            self.vn.installing_since = game.installer.then(std::time::SystemTime::now);
            return;
        }
        // (Its release's installer not yet run, as the phone leaves it: a
        // computer runs it as it sets the game up.)
        if game.installer {
            let err = "the installer hasn't been run. Download the game again, and it'll run \
                       during setup";
            self.vn.errors.insert(id, err.into());
            self.set_error(format!("Couldn't start it: {err}"));
            return;
        }
        // NVIDIA's driver updated and not yet running: no game can draw
        // with the graphics card (Vulkan and OpenGL find none, so Proton's
        // and Wine's Direct3D can't start), and it would close at once,
        // with nothing said.
        if let Some(stale) = crate::gpu::nvidia_stale() {
            let err = format!("{}, then play", stale.advice());
            self.vn.errors.insert(id, err.clone());
            self.set_error(format!("Couldn't start it: {err}"));
            return;
        }
        let title = e.vn.title.clone();
        let locale = e.locale.over(&self.vn.settings.locale);
        let olang = e.vn.olang.clone();
        // On Windows, a locale picked: Locale Remulator, got first.
        let remulator = self.state_dir.join("locale-remulator");
        if cfg!(windows)
            && game.os == "windows"
            && (locale.system.is_some() || locale.display.is_some())
            && !locale_remulator::installed(&remulator)
        {
            self.set_info("Downloading Locale Remulator (for the locale you chose)…");
            let http = self.http.clone();
            self.spawn(async move {
                let result = locale_remulator::install(&http, &remulator)
                    .await
                    .map_err(|e| format!("{e:#}"));
                Msg::Vn(VnMsg::RemulatorReady { id, result })
            });
            return;
        }
        // (What's here now: what runs it, Wine or Proton, the one picked.)
        self.look_for_runners(true);
        let places = runners::Places::here(&self.runners_dir());
        let runner = self.vn.runner_for(id).cloned();
        let ways = play::Ways {
            prefixes: &prefixes,
            runner: runner.as_ref(),
            places: &places,
            locale: &locale,
            olang: olang.as_deref(),
            remulator: &remulator,
        };
        let started = play::command(&game, &ways).and_then(|mut s| {
            use anyhow::Context as _;
            let child = s.command.spawn().context("couldn't start it")?;
            Ok((child, s.then_wait_for))
        });
        match started {
            Ok((mut child, then_wait_for)) => {
                self.set_info(format!("Starting {title}"));
                // When it closes: its saves synced. (Started by Locale
                // Remulator, which exits once it's started: the game's own
                // program, waited for.)
                let started = Instant::now();
                self.spawn(async move {
                    let _ = tokio::task::spawn_blocking(move || {
                        let _ = child.wait();
                        if let Some(name) = then_wait_for {
                            let s = std::time::Duration::from_secs;
                            locale_remulator::wait_for(
                                &name,
                                s(30),
                                s(2),
                                locale_remulator::running,
                            );
                        }
                    })
                    .await;
                    Msg::Vn(VnMsg::Closed(id, started.elapsed().as_secs()))
                });
            }
            Err(err) => {
                self.vn.errors.insert(id, format!("{err:#}"));
                self.set_error(format!("Couldn't start it: {err:#}"));
            }
        }
    }

    /// Which visual novels are in Steam's library as non-Steam games Ichioshi
    /// added, and whether Ichioshi itself is, read from Steam's lists.
    pub(super) fn read_in_steam(&mut self) {
        self.vn.in_steam_read = Some(Instant::now());
        let files = steam_shortcuts::files_under(&self.vn.steam_roots);
        self.vn.steam_accounts = !files.is_empty();
        self.vn.in_steam = files.iter().flat_map(|f| steam_shortcuts::vns(f)).collect();
        self.vn.self_in_steam = ichioshi_program()
            .is_ok_and(|exe| files.iter().any(|f| steam_shortcuts::has_program(f, &exe)));
    }

    /// What to do for Steam to show a change to its list of games.
    fn steam_restart_said(&self) -> &'static str {
        if self.vn.game_mode {
            "switch to Desktop Mode and back to Game Mode, or restart"
        } else {
            "restart Steam"
        }
    }

    /// `shortcut` put in Steam's list of games, each Steam account's here
    /// (see steam_shortcuts::files_under): each list and the app id there.
    fn put_in_steam(
        &mut self,
        shortcut: &steam_shortcuts::Shortcut,
    ) -> Option<Vec<(PathBuf, u32)>> {
        let files = steam_shortcuts::files_under(&self.vn.steam_roots);
        if files.is_empty() {
            self.set_error(
                "Couldn't add it to Steam: no Steam account was found on this device. Start Steam \
                 and sign in once first",
            );
            return None;
        }
        let mut added = Vec::new();
        for f in &files {
            match steam_shortcuts::add(f, shortcut) {
                Ok(app) => added.push((f.clone(), app)),
                Err(err) => {
                    self.set_error(format!("Couldn't add it to Steam: {err:#}"));
                    return None;
                }
            }
        }
        self.read_in_steam();
        Some(added)
    }

    /// A visual novel's game added to Steam's library as a non-Steam game
    /// (on Linux: a Steam Deck, SteamOS, a PC with Steam): Steam starts
    /// Ichioshi with `--play-vn <id>`, which plays it as Play does (its
    /// saves, its runner, its playtime) and closes after. Its pictures
    /// there (the library's cover, the wide one, its page's banner, its
    /// icon) are made from its cover and a screenshot, each one that may
    /// show with 18+ off, unless 18+ is on. Steam shows it once it
    /// restarts.
    fn add_to_steam(&mut self, id: u32) {
        let Some(e) = self.vn.library.find(id) else {
            return;
        };
        if e.installed.is_none() {
            return;
        }
        let vn = e.vn.clone();
        let exe = match ichioshi_program() {
            Ok(p) => p,
            Err(err) => {
                self.set_error(format!(
                    "Couldn't add it to Steam: Ichioshi's program wasn't found ({err})"
                ));
                return;
            }
        };
        let shortcut = steam_shortcuts::Shortcut {
            name: vn.title.clone(),
            start_dir: exe.parent().map(Path::to_owned).unwrap_or_default(),
            exe,
            launch_options: steam_shortcuts::play_options(id),
        };
        let Some(added) = self.put_in_steam(&shortcut) else {
            return;
        };
        // (Its controller layout: Ichioshi's for visual novels, unless one
        // was picked for it in Steam.)
        for (f, _) in &added {
            if let Err(e) = steam_layout::set(f, &shortcut.name) {
                tracing::warn!("{}'s controller layout in Steam: {e:#}", vn.title);
            }
        }
        self.set_info(format!(
            "Added {} to your Steam library. To see it, {}",
            vn.title,
            self.steam_restart_said()
        ));
        let adult = self.adult_on();
        let cover = vn.cover.clone().filter(|_| vn.cover_safe() || adult);
        let http = self.http.clone();
        self.spawn(async move {
            let result = async {
                let cover = match &cover {
                    Some(url) => Some(fetch(&http, url).await?),
                    None => None,
                };
                // (A screenshot, if VNDB has one that may be shown: a wide
                // one first, as Steam's wide pictures are. Not in tests:
                // VNDB's stand-in there has none.)
                let shots = if cfg!(test) {
                    Vec::new()
                } else {
                    vndb::screenshots(&http, id).await.unwrap_or_default()
                };
                let shown: Vec<_> = shots.iter().filter(|s| s.safe() || adult).collect();
                let shot = (shown.iter())
                    .find(|s| s.width > s.height)
                    .or(shown.first());
                let shot = match shot {
                    Some(s) => fetch(&http, &s.url).await.ok(),
                    None => None,
                };
                if cover.is_none() && shot.is_none() {
                    return anyhow::Ok(());
                }
                let pictures = tokio::task::spawn_blocking(move || {
                    steam_shortcuts::vn_pictures(cover.as_deref(), shot.as_deref())
                })
                .await??;
                for (f, app) in &added {
                    steam_shortcuts::put_pictures(f, *app, &pictures)?;
                }
                anyhow::Ok(())
            }
            .await
            .map_err(|e| format!("{e:#}"));
            Msg::Vn(VnMsg::SteamCover(result))
        });
    }

    /// A visual novel's game taken out of Steam's library (the non-Steam
    /// game Ichioshi added, and its pictures). `said`: Steam's restart said
    /// (not when its game's files were deleted: that's said already).
    fn remove_from_steam(&mut self, id: u32, said: bool) {
        let options = steam_shortcuts::play_options(id);
        for f in steam_shortcuts::files_under(&self.vn.steam_roots) {
            if let Err(err) = steam_shortcuts::remove(&f, &options) {
                self.set_error(format!("Couldn't remove it from Steam: {err:#}"));
                return;
            }
        }
        self.read_in_steam();
        if said {
            let title = (self.vn.library.find(id)).map_or("It".to_owned(), |e| e.vn.title.clone());
            self.set_info(format!(
                "Removed {title} from your Steam library. To update the library, {}",
                self.steam_restart_said()
            ));
        }
    }

    /// Ichioshi itself added to Steam's library as a non-Steam game, with
    /// its pictures, to be started from Game Mode (the controller UI up from
    /// the start).
    fn add_self_to_steam(&mut self) {
        let exe = match ichioshi_program() {
            Ok(p) => p,
            Err(err) => {
                self.set_error(format!(
                    "Couldn't add Ichioshi to Steam: its program wasn't found ({err})"
                ));
                return;
            }
        };
        let shortcut = steam_shortcuts::Shortcut {
            name: "Ichioshi".into(),
            start_dir: exe.parent().map(Path::to_owned).unwrap_or_default(),
            exe,
            launch_options: String::new(),
        };
        let Some(added) = self.put_in_steam(&shortcut) else {
            return;
        };
        self.set_info(format!(
            "Added Ichioshi to your Steam library. To see it, {}",
            self.steam_restart_said()
        ));
        let pictures = steam_shortcuts::logo_pictures(ICHIOSHI_ICON);
        let result = pictures.and_then(|p| {
            for (f, app) in &added {
                steam_shortcuts::put_pictures(f, *app, &p)?;
            }
            Ok(())
        });
        if let Err(e) = result {
            tracing::warn!("Ichioshi's pictures in Steam's library: {e:#}");
        }
    }

    /// Started from Steam's library (`--play-vn <id>`, a non-Steam game
    /// Ichioshi added): the visual novel's page, and its game played as
    /// Play does; Ichioshi closes once it's closed (see done_from_steam).
    /// Its game not here any more (or it's not in the library): its page
    /// says so, and Ichioshi stays open.
    pub(super) fn play_from_steam(&mut self, id: u32) {
        self.set_kind(MediaKind::VisualNovel);
        let Some(e) = self.vn.library.find(id) else {
            self.page = Page::Home;
            self.set_error("That visual novel is no longer in your library");
            return;
        };
        self.page = Page::Vn(VnPage {
            vn: e.vn.clone(),
            origin: Origin::Library,
        });
        if e.installed.is_none() {
            let title = e.vn.title.clone();
            self.set_error(format!(
                "{title}'s game is no longer downloaded. Download it again"
            ));
            return;
        }
        self.vn.from_steam = Some(FromSteam { id, closed: false });
        self.play_with_saves(id);
    }

    /// Started from Steam: its game has closed and its saves are synced,
    /// so Ichioshi closes (and Steam's library comes back).
    pub(super) fn done_from_steam(&self) -> bool {
        self.vn
            .from_steam
            .is_some_and(|f| f.closed && !self.vn.saves.get(&f.id).is_some_and(|s| s.busy))
    }

    /// The GOG product of a visual novel's game: the one downloaded, or
    /// the one you own.
    pub(super) fn vn_gog_product(&self, id: u32) -> Option<u64> {
        (self.vn.library.find(id).and_then(|e| e.installed.as_ref()))
            .map(|g| g.gog)
            .filter(|p| *p != 0)
            .or_else(|| self.vn.gog_owned_product(id))
    }

    /// A game's DLC on GOG, and what you own there, asked for (again ten
    /// minutes on; a minute on, if it failed).
    fn request_dlcs(&mut self, id: u32) {
        let Some(product) = self.vn_gog_product(id) else {
            return;
        };
        let Some(account) = self.vn.accounts.gog.clone() else {
            return;
        };
        let fresh_enough = |(l, at): &(Loaded<Vec<gog::Dlc>>, Instant)| match l {
            Loaded::Loading => true,
            Loaded::Ready(_) => at.elapsed() < Duration::from_secs(600),
            Loaded::Failed(_) => at.elapsed() < Duration::from_secs(60),
        };
        if self.vn.dlcs.get(&product).is_some_and(fresh_enough) {
            return;
        }
        self.vn
            .dlcs
            .insert(product, (Loaded::Loading, Instant::now()));
        let http = self.http.clone();
        self.spawn(async move {
            let mut tokens = None;
            let result = async {
                let (t, refreshed) = fresh(&http, account.tokens).await?;
                if refreshed {
                    tokens = Some(t.clone());
                }
                let dlcs = gog::dlcs(&http, product).await?;
                let owned = gog::owned_ids(&http, &t.access).await?;
                anyhow::Ok((dlcs, owned))
            }
            .await
            .map_err(|e| format!("{e:#}"));
            Msg::Vn(VnMsg::Dlcs {
                product,
                tokens,
                result,
            })
        });
    }

    /// A visual novel's games at the stores Ichioshi downloads from (JAST,
    /// itch.io…), as its page shows them: each product's files (its game's
    /// builds for here, its patches, its extras), each with what can be
    /// done with it.
    pub(super) fn vn_store_boxes(&self, id: u32) -> Vec<StoreBox> {
        let mut out = self.vn_jast(id);
        out.extend(self.vn_itch(id));
        out.extend(self.vn_shops(id));
        out.extend(self.vn_patch_moe(id));
        out.extend(self.vn_free_sites(id));
        out
    }

    /// A visual novel's posts on the download sites (Kimochi Gaming's,
    /// Ryuugames'): each its own box, its game downloaded from it in one
    /// go; a site that couldn't be asked, said. With 18+ off as well: a
    /// visual novel's page doesn't say whether it's 18+ (its releases do,
    /// each its own way), and these sites have both.
    fn vn_free_sites(&self, id: u32) -> Vec<StoreBox> {
        let mut out = Vec::new();
        for site in FreeSite::ALL {
            match self.vn.free_posts.get(&(site, id)) {
                None | Some((Loaded::Loading, _)) => {}
                Some((Loaded::Failed(e), _)) => out.push(StoreBox {
                    store: site.name(),
                    name: site.name().into(),
                    url: site.site().into(),
                    rows: Vec::new(),
                    note: Some(format!("Couldn't check there: {e}")),
                }),
                Some((Loaded::Ready(posts), _)) => {
                    for post in posts {
                        let key = format!("{}:{}", site.key(), post.slug());
                        let file = StoreFile {
                            kind: FileKind::Game,
                            text: if post.date.is_empty() {
                                post.title.clone()
                            } else {
                                format!("{} · {}", post.title, post.date)
                            },
                            key: key.clone(),
                            // (Each post its own: none taken as another's part.)
                            platforms: vec![format!("#{key}")],
                            action: VnAction::FreeGet(id, site, post.url.clone()),
                        };
                        let rows = self.store_rows(
                            id,
                            site.name(),
                            |g| g.store.as_deref() == Some(&key),
                            vec![file],
                        );
                        out.push(StoreBox {
                            store: site.name(),
                            name: post.title.clone(),
                            url: post.url.clone(),
                            rows,
                            note: None,
                        });
                    }
                }
            }
        }
        out
    }

    /// A visual novel's posts on the download sites (for its page, 18+ on
    /// or off), once its titles are all known (its details read): looked
    /// for once in twelve hours (a failure again after ten minutes).
    fn request_free_posts(&mut self, id: u32) {
        #[cfg(test)]
        if !self.vn.free_sites_in_tests {
            return;
        }
        let known = self.vn.library.find(id).is_some()
            || matches!(
                self.vn.details.get(&id),
                Some((Loaded::Ready(_) | Loaded::Failed(_), _))
            );
        if !known {
            return;
        }
        let vn = match (self.vn.vn(id), &self.page) {
            (Some(v), _) => v.clone(),
            (None, Page::Vn(p)) if p.vn.id == id => p.vn.clone(),
            _ => return,
        };
        let mut queries: Vec<String> = Vec::new();
        for t in std::iter::once(&vn.title)
            .chain(&vn.romaji)
            .chain(&vn.alttitle)
        {
            if !t.trim().is_empty() && !queries.iter().any(|q| q.eq_ignore_ascii_case(t)) {
                queries.push(t.clone());
            }
        }
        let mut titles = queries.clone();
        titles.extend(self.vn.releases(id).iter().map(|r| r.title.clone()));
        for site in FreeSite::ALL {
            let fresh = match self.vn.free_posts.get(&(site, id)) {
                Some((Loaded::Loading, _)) => true,
                Some((Loaded::Ready(_), at)) => at.elapsed() < Duration::from_secs(12 * 3600),
                Some((Loaded::Failed(_), at)) => at.elapsed() < Duration::from_secs(600),
                None => false,
            };
            if fresh {
                continue;
            }
            self.vn
                .free_posts
                .insert((site, id), (Loaded::Loading, Instant::now()));
            let http = self.http.clone();
            let (queries, titles) = (queries.clone(), titles.clone());
            self.spawn(async move {
                let result = free_sites::find(&http, site, id, &queries, &titles)
                    .await
                    .map_err(|e| format!("{e:#}"));
                Msg::Vn(VnMsg::FreePosts(site, id, result))
            });
        }
    }

    /// Your debrid service, when you have one (its key): it fetches from the
    /// file hosts Ichioshi doesn't download from by itself.
    fn debrid_client(&self) -> Option<crate::debrid::Client> {
        let config = &self.debrid.config;
        let key = config.key(config.provider)?;
        Some(crate::debrid::Client::new(
            self.http.clone(),
            config.provider,
            key,
        ))
    }

    /// A visual novel's game from its post on a download site: the post's
    /// links downloaded (the best host's; failing, the next's), its parts
    /// joined, its archive opened (with the post's password, or the
    /// site's), set up as any store's game is; its other archives (a patch)
    /// put in over it.
    fn free_get(&mut self, id: u32, site: FreeSite, url: &str) {
        if self.vn.downloads.contains_key(&id) {
            return;
        }
        let Some((Loaded::Ready(posts), _)) = self.vn.free_posts.get(&(site, id)) else {
            return;
        };
        let Some(post) = posts.iter().find(|p| p.url == url).cloned() else {
            return;
        };
        let key = format!("{}:{}", site.key(), post.slug());
        let Some(set_up) = self.set_up_for(id, "windows".into(), &key.replace(':', "-")) else {
            return;
        };
        let how = Use::Game(Box::new(Installed {
            store: Some(key),
            ..Default::default()
        }));
        let progress = self.vn_download_started(
            id,
            site.name(),
            &format!("Loading the page on {}…", site.name()),
        );
        let http = self.http.clone();
        let debrid = self.debrid_client();
        // (Downloaded beside its game, taken away after, done or not.)
        let store = set_up.folder.join(".downloads");
        self.spawn(async move {
            let result = async {
                let got = free_sites::download(
                    &http,
                    site,
                    &post.url,
                    debrid.as_ref(),
                    &store,
                    &progress,
                )
                .await?;
                tracing::info!("{}: {} from {}", site.name(), post.title, got.host.name());
                let got = tokio::task::spawn_blocking(move || {
                    // (A game's parts named as RAR names them, when its
                    // host's names didn't say so.)
                    let files = crate::vn::install::name_rar_parts(got.files, &got.passwords);
                    let mut files = free_sites::arrange(files)?.into_iter();
                    let first =
                        (files.next()).ok_or_else(|| anyhow::anyhow!("nothing was downloaded"))?;
                    let set_up = SetUp {
                        passwords: got.passwords,
                        also: files.collect(),
                        ..set_up
                    };
                    set_up_got(set_up, &[first], how)
                })
                .await??;
                anyhow::Ok(got)
            }
            .await
            .map_err(|e| format!("{e:#}"));
            let _ = tokio::fs::remove_dir_all(&store).await;
            Msg::Vn(VnMsg::Got {
                id,
                from: site.name(),
                tokens: None,
                result,
            })
        });
    }

    /// Shiravune's patches for its game (patch.moe's, by its titles), with
    /// 18+ on: each put in its game.
    fn vn_patch_moe(&self, id: u32) -> Vec<StoreBox> {
        if !self.adult_on() {
            return Vec::new();
        }
        let Some((Loaded::Ready(list), _)) = &self.vn.patch_moe else {
            return Vec::new();
        };
        let Some(vn) = self.vn.vn(id) else {
            return Vec::new();
        };
        let releases = self.vn.releases(id);
        let mut titles: Vec<&str> = vec![vn.title.as_str()];
        titles.extend(vn.romaji.as_deref());
        titles.extend(vn.alttitle.as_deref());
        titles.extend(releases.iter().map(|r| r.title.as_str()));
        let files: Vec<StoreFile> = (list.iter())
            .filter(|p| patchmoe::for_titles(p, &titles))
            .map(|p| StoreFile {
                kind: FileKind::Patch,
                text: if p.released.is_empty() {
                    p.title.clone()
                } else {
                    format!("{} · {}", p.title, p.released)
                },
                key: format!("patchmoe:{}", p.file_name()),
                platforms: Vec::new(),
                action: VnAction::PatchMoeGet(id, p.url.clone()),
            })
            .collect();
        if files.is_empty() {
            return Vec::new();
        }
        let rows = self.store_rows(id, "patch.moe", |_| false, files);
        vec![StoreBox {
            store: "Shiravune",
            name: "Shiravune's patches".into(),
            url: "https://www.patch.moe/".into(),
            rows,
            note: None,
        }]
    }

    /// patch.moe's list (for a visual novel's page, with 18+ on), as needed:
    /// read once in twelve hours (a failure again after ten minutes).
    fn request_patch_moe(&mut self) {
        if !self.adult_on() {
            return;
        }
        let fresh = match &self.vn.patch_moe {
            Some((Loaded::Loading, _)) => true,
            Some((Loaded::Ready(_), at)) => at.elapsed() < Duration::from_secs(12 * 3600),
            Some((Loaded::Failed(_), at)) => at.elapsed() < Duration::from_secs(600),
            None => false,
        };
        if fresh {
            return;
        }
        self.vn.patch_moe = Some((Loaded::Loading, Instant::now()));
        self.spawn(async {
            Msg::Vn(VnMsg::PatchMoe(
                patchmoe::patches().await.map_err(|e| format!("{e:#}")),
            ))
        });
    }

    /// A Shiravune patch put in its game: downloaded by the browser
    /// (patch.moe's files are behind Cloudflare's check), then put in as
    /// any store's patch is.
    fn patch_moe_get(&mut self, id: u32, url: &str) {
        if self.vn.downloads.contains_key(&id) {
            return;
        }
        let Some((Loaded::Ready(list), _)) = &self.vn.patch_moe else {
            return;
        };
        let Some(patch) = list.iter().find(|p| p.url == url).cloned() else {
            return;
        };
        let Some((dir, prefix_name)) = self.patch_target(id) else {
            self.set_error("Download the game first. The patch goes in its folder");
            return;
        };
        let Some(set_up) = self.set_up_for(id, "windows".into(), &prefix_name) else {
            return;
        };
        let how = Use::Patch(format!("patchmoe:{}", patch.file_name()), dir);
        let _progress = self.vn_download_started(id, "patch.moe", "Downloading in the browser…");
        self.spawn(async move {
            let result = async {
                let store = set_up.folder.join(".downloads");
                let to = store.join(patch.file_name());
                crate::web_sign_in::save_in_browser(&patch.url, &to, Default::default()).await?;
                let got =
                    tokio::task::spawn_blocking(move || set_up_got(set_up, &[to], how)).await??;
                let _ = std::fs::remove_dir_all(&store);
                anyhow::Ok(got)
            }
            .await
            .map_err(|e| format!("{e:#}"));
            Msg::Vn(VnMsg::Got {
                id,
                from: "patch.moe",
                tokens: None,
                result,
            })
        });
    }

    fn vn_shops(&self, id: u32) -> Vec<StoreBox> {
        let mut out = Vec::new();
        for (s, item) in self.vn.shop_games(id) {
            if s.adult() && !self.adult_on() {
                continue;
            }
            let parts = match item.files.len() {
                0 => String::new(),
                1 => " · 1 file".into(),
                n => format!(" · {n} files"),
            };
            let file = StoreFile {
                kind: if item.is_patch() {
                    FileKind::Patch
                } else if item.is_demo() {
                    FileKind::Demo
                } else {
                    FileKind::Game
                },
                text: format!("{}{parts}", item.title),
                key: format!("{}:{}", s.key(), item.code),
                platforms: Vec::new(),
                action: VnAction::ShopGet(id, s, item.code.clone()),
            };
            let mine = format!("{}:{}", s.key(), item.code);
            let rows = self.store_rows(
                id,
                s.name(),
                |g| g.store.as_deref() == Some(&mine),
                vec![file],
            );
            out.push(StoreBox {
                store: s.name(),
                name: item.title.clone(),
                url: item.page.clone(),
                rows,
                note: None,
            });
        }
        out
    }

    fn vn_jast(&self, id: u32) -> Vec<StoreBox> {
        let mut out = Vec::new();
        for p in self.vn.jast_products(id) {
            let mut b = StoreBox {
                store: "JAST",
                name: p.name.clone(),
                url: p.store_url(),
                rows: Vec::new(),
                note: None,
            };
            match self.vn.jast_files.get(&p.code) {
                None | Some((Loaded::Loading, _)) => b.note = Some("Loading files…".into()),
                Some((Loaded::Failed(e), _)) => {
                    b.note = Some(format!("Couldn't load the files: {e}"))
                }
                Some((Loaded::Ready(files), _)) => {
                    let files = (files.iter())
                        .map(|f| StoreFile {
                            kind: match f.kind {
                                jast::Kind::Game => FileKind::Game,
                                jast::Kind::Patch => FileKind::Patch,
                                jast::Kind::Extra => FileKind::Extra,
                            },
                            text: format!(
                                "{}{}{}",
                                f.label,
                                platforms_said(&f.platforms),
                                if f.version.is_empty() {
                                    String::new()
                                } else {
                                    format!(" · {}", f.version)
                                }
                            ),
                            key: jast_key(f),
                            platforms: f.platforms.clone(),
                            action: VnAction::JastGet(id, p.code.clone(), f.link_id),
                        })
                        .collect();
                    b.rows =
                        self.store_rows(id, "JAST", |g| g.jast.as_deref() == Some(&p.code), files);
                    if b.rows.is_empty() {
                        b.note = Some("JAST has no files for this computer.".into());
                    }
                }
            }
            out.push(b);
        }
        out
    }

    fn vn_itch(&self, id: u32) -> Vec<StoreBox> {
        let mut out = Vec::new();
        for g in self.vn.itch_games(id) {
            let mut b = StoreBox {
                store: "itch.io",
                name: g.title.clone(),
                url: g.url.clone(),
                rows: Vec::new(),
                note: None,
            };
            match self.vn.itch_files.get(&g.id) {
                None | Some((Loaded::Loading, _)) => b.note = Some("Loading files…".into()),
                Some((Loaded::Failed(e), _)) => {
                    b.note = Some(format!("Couldn't load the files: {e}"))
                }
                Some((Loaded::Ready(uploads), _)) => {
                    // (Its demos only when it has nothing else.)
                    let full = uploads.iter().any(|u| !u.demo);
                    let files = (uploads.iter())
                        .filter(|u| !(full && u.demo))
                        .map(|u| StoreFile {
                            kind: match u.kind {
                                itch::Kind::Game => FileKind::Game,
                                itch::Kind::Patch => FileKind::Patch,
                                itch::Kind::Extra => FileKind::Extra,
                            },
                            text: format!(
                                "{}{}{}{}",
                                u.name,
                                platforms_said(&u.platforms),
                                if u.size > 0 {
                                    format!(" · {}", super::fmt_bytes(u.size))
                                } else {
                                    String::new()
                                },
                                if u.demo { " · demo" } else { "" }
                            ),
                            key: format!("itch:{}:{}", g.id, u.id),
                            // (Each upload is its own build: none taken as parts.)
                            platforms: {
                                let mut p = u.platforms.clone();
                                p.push(format!("#{}", u.id));
                                p
                            },
                            action: VnAction::ItchGet(id, g.id, u.id),
                        })
                        .collect();
                    let mine = format!("itch:{}", g.id);
                    b.rows = self.store_rows(
                        id,
                        "itch.io",
                        |i| i.store.as_deref() == Some(&mine),
                        files,
                    );
                    if b.rows.is_empty() {
                        b.note = Some("There are no files for this computer.".into());
                    }
                }
            }
            out.push(b);
        }
        out
    }

    /// A store's files as rows: those that run here (Windows' too, under
    /// Wine or the phone's runtime), a game's parts as one, each with its
    /// button (`ours`: whether the game downloaded is this product's).
    fn store_rows(
        &self,
        id: u32,
        store: &str,
        ours: impl Fn(&Installed) -> bool,
        files: Vec<StoreFile>,
    ) -> Vec<StoreRow> {
        let entry = self.vn.library.find(id);
        let installed = entry.and_then(|e| e.installed.as_ref());
        let put_in = entry.map(|e| e.patches.as_slice()).unwrap_or_default();
        let busy = self.vn.downloads.contains_key(&id);
        let target = self.patch_target(id).is_some();
        let here = play::os_here();
        let runs = |p: &[String]| {
            let named: Vec<&String> = p.iter().filter(|x| !x.starts_with('#')).collect();
            named.is_empty()
                || named.iter().any(|x| *x == here)
                || (here != "mac" && named.iter().any(|x| *x == "windows"))
        };
        let mut rows = Vec::new();
        let mut games_seen: Vec<Vec<String>> = Vec::new();
        for f in files.into_iter().filter(|f| runs(&f.platforms)) {
            let get = |label: String| (Some(label), (!busy).then(|| f.action.clone()));
            let theirs = installed.is_some_and(|g| !ours(g));
            let demo_in = installed.is_some_and(|g| g.demo);
            let ((button, action), said) = match f.kind {
                FileKind::Game => {
                    // (A game in parts: one row.)
                    if games_seen.contains(&f.platforms) {
                        continue;
                    }
                    games_seen.push(f.platforms.clone());
                    if theirs && demo_in {
                        // (Its demo is downloaded: the game goes where it is.)
                        (
                            (None, None),
                            "game · the demo is downloaded; delete its files first",
                        )
                    } else if theirs {
                        // (Another store's game is downloaded: not over it.)
                        ((None, None), "game · another store's version is downloaded")
                    } else if installed.is_some() {
                        (get("Download again".into()), "game")
                    } else {
                        (get(format!("↓  Download from {store}")), "game")
                    }
                }
                FileKind::Demo => {
                    if theirs {
                        ((None, None), "demo · a game is downloaded")
                    } else if installed.is_some() {
                        (get("Download again".into()), "demo")
                    } else {
                        (get(format!("↓  Download the demo from {store}")), "demo")
                    }
                }
                FileKind::Patch if put_in.contains(&f.key) => {
                    (get("Add again".into()), "patch · added to the game")
                }
                FileKind::Patch if target => (get("Add to the game".into()), "patch"),
                FileKind::Patch => ((None, None), "patch · download the game first"),
                FileKind::Extra => (get("Save".into()), "extra"),
            };
            rows.push(StoreRow {
                text: format!("{} ({said})", f.text),
                button,
                action,
            });
        }
        rows
    }

    /// A visual novel's game's DLC, as its page shows it (none known yet:
    /// empty).
    pub(super) fn vn_dlcs(&self, id: u32) -> Vec<DlcRow> {
        let Some(product) = self.vn_gog_product(id) else {
            return Vec::new();
        };
        let Some((Loaded::Ready(dlcs), _)) = self.vn.dlcs.get(&product) else {
            return Vec::new();
        };
        let entry = self.vn.library.find(id);
        let off = entry.map(|e| e.dlc_off.as_slice()).unwrap_or_default();
        let installed = entry.and_then(|e| e.installed.as_ref());
        dlcs.iter()
            .map(|d| {
                let owned = self.vn.gog_owned_ids.contains(&d.id);
                DlcRow {
                    dlc: d.clone(),
                    owned,
                    on: owned && !off.contains(&d.id),
                    installed: installed.map(|g| g.dlc.contains(&d.id)),
                }
            })
            .collect()
    }

    /// A DLC wanted or not: kept as wanted, and, the game downloaded, put
    /// into it or taken out.
    fn set_dlc(&mut self, id: u32, dlc: u64, on: bool) {
        if self.vn.library.find(id).is_none() {
            let Some(vn) = self.vn.vn(id).cloned() else {
                return;
            };
            let releases = self.vn.releases(id).to_vec();
            let root = self.vn_root();
            self.vn.library.add(&vn, releases, &root);
        }
        let Some(e) = self.vn.library.find_mut(id) else {
            return;
        };
        e.dlc_off.retain(|d| *d != dlc);
        if !on {
            e.dlc_off.push(dlc);
        }
        let installed = e.installed.clone();
        self.vn.save_library();
        let Some(game) = installed else {
            return;
        };
        if game.dlc.contains(&dlc) == on || self.vn.downloads.contains_key(&id) {
            return;
        }
        let Some(account) = self.vn.accounts.gog.clone() else {
            self.set_error("Sign in to GOG first (Settings › Lists)");
            return;
        };
        let progress = Arc::new(gog::Progress::default());
        self.vn.downloads.insert(
            id,
            Download {
                progress: progress.clone(),
                what: if on {
                    "Adding the DLC…".into()
                } else {
                    "Removing the DLC…".into()
                },
                from: "GOG",
            },
        );
        self.vn.errors.remove(&id);
        let http = self.http.clone();
        self.spawn(async move {
            let mut tokens = None;
            let result = async {
                let (t, refreshed) = fresh(&http, account.tokens).await?;
                if refreshed {
                    tokens = Some(t.clone());
                }
                change_dlc(&http, &t.access, &game, dlc, on, progress).await
            }
            .await
            .map_err(|e| format!("{e:#}"));
            Msg::Vn(VnMsg::DlcChanged {
                id,
                dlc,
                on,
                tokens,
                result,
            })
        });
    }

    /// Where Ichioshi's downloaded Wine and Proton builds are.
    pub(super) fn runners_dir(&self) -> PathBuf {
        self.state_dir.join("runners")
    }

    /// The Wine and Proton builds here, looked for (again, when `now`, or
    /// half a minute on).
    pub(super) fn look_for_runners(&mut self, now: bool) {
        if !now
            && self
                .vn
                .runners_at
                .is_some_and(|t| t.elapsed() < Duration::from_secs(30))
        {
            return;
        }
        self.vn.runners_at = Some(Instant::now());
        self.vn.runners = runners::find(&runners::Places::here(&self.runners_dir()));
        self.vn.locales_here = windows_locale::installed();
    }

    /// The phone's runtime closed (its game, played `played` seconds):
    /// its time counted, its saves synced. A game's installer's
    /// (`drive_c`: where its Windows' drive C: is): the game it installed
    /// looked for.
    pub(crate) fn vn_game_closed(&mut self, played: u64, drive_c: &str) {
        let Some(id) = self.vn.playing.take() else {
            return;
        };
        if let Some(since) = self.vn.installing_since.take() {
            self.installer_closed(id, since, drive_c);
            return;
        }
        self.record_played(id, played);
        self.game_closed(id);
    }

    /// A game's installer, run on the phone, closed: the game looked for
    /// where it put it (see install::take_installed: moved into the
    /// game's folder from its Windows' drive C:), its kept patches put in.
    fn installer_closed(&mut self, id: u32, since: std::time::SystemTime, drive_c: &str) {
        let Some(e) = self.vn.library.find(id) else {
            return;
        };
        let Some(game) = e.installed.clone().filter(|g| g.installer) else {
            return;
        };
        let title = e.vn.title.clone();
        let drive_c = (!drive_c.is_empty()).then(|| PathBuf::from(drive_c));
        self.set_info(format!("Looking for {title}'s installed game…"));
        self.spawn(async move {
            let result =
                tokio::task::spawn_blocking(move || -> anyhow::Result<(PathBuf, PathBuf)> {
                    let (dir, exe) = install::take_installed_or_own(
                        &game.dir,
                        drive_c.as_deref(),
                        since,
                        &title,
                    )?;
                    // (Its patches, kept till now: put in where it is. One
                    // that's an installer can't be run here.)
                    let home = dir
                        .join(&exe)
                        .parent()
                        .map(Path::to_owned)
                        .unwrap_or_else(|| dir.clone());
                    let no_runner = |_: &Path| -> anyhow::Result<std::process::Command> {
                        anyhow::bail!("no runner here")
                    };
                    for p in install::kept_patches(&game.dir) {
                        if let Err(e) =
                            install::patch(&p, &home, &install::Starts::Under(&no_runner), &[])
                        {
                            tracing::warn!("{}: its patch couldn't be put in: {e:#}", p.display());
                        }
                    }
                    let _ = std::fs::remove_dir_all(game.dir.join(install::PATCHES_KEPT));
                    Ok((dir, exe))
                })
                .await
                .map_err(|e| e.to_string())
                .and_then(|r| r.map_err(|e| format!("{e:#}")));
            Msg::Vn(VnMsg::InstalledFound { id, result })
        });
    }

    /// Where a game's installer, run on the phone, put the game: it's
    /// started from there now.
    fn installed_found(&mut self, id: u32, result: Result<(PathBuf, PathBuf), String>) {
        let title = self.vn.vn(id).map(|v| v.title.clone()).unwrap_or_default();
        match result {
            Ok((dir, exe)) => {
                if let Some(g) = (self.vn.library.find_mut(id)).and_then(|e| e.installed.as_mut()) {
                    g.working_dir = exe.parent().map(Path::to_owned).unwrap_or_default();
                    g.exe = exe;
                    g.args = String::new();
                    g.bytes = play::size_of(&dir);
                    g.dir = dir;
                    g.installer = false;
                }
                self.vn.save_library();
                self.vn.errors.remove(&id);
                self.set_info(format!("{title} is installed. Press Play to start it"));
            }
            Err(e) => {
                let err = format!("Couldn't find the installed game: {e}");
                self.vn.errors.insert(id, err.clone());
                self.set_error(err);
            }
        }
    }
}

/// Time played, said: "Played 12 h 5 min · last Nov 30" (the year too
/// when it's not this one's).
pub(super) fn playtime_said(secs: u64, last: i64) -> String {
    let m = secs / 60;
    let time = match m {
        0 => "under a minute".to_owned(),
        1..60 => format!("{m} min"),
        _ if m.is_multiple_of(60) => format!("{} h", m / 60),
        _ => format!("{} h {} min", m / 60, m % 60),
    };
    let when = (last > 0)
        .then(|| chrono::DateTime::from_timestamp(last, 0))
        .flatten()
        .map(|d| {
            use chrono::Datelike as _;
            let d = d.with_timezone(&chrono::Local);
            if d.year() == chrono::Local::now().year() {
                d.format("%b %-d").to_string()
            } else {
                d.format("%b %-d, %Y").to_string()
            }
        });
    match when {
        Some(w) => format!("Played {time} · last {w}"),
        None => format!("Played {time}"),
    }
}

/// Hours played, short, for a poster ("12 h"; "40 min" under an hour).
pub(super) fn playtime_short(secs: u64) -> String {
    match secs / 60 {
        m @ 0..60 => format!("{} min", m.max(1)),
        m => format!("{} h", (m + 30) / 60),
    }
}

/// VNDB's list of a store's games (see Catalogue), for its sales: Steam's
/// apps', GOG's slugs', another store's codes' (each one's visual novels);
/// or, its list not read, its games matched so far.
enum Listed {
    Steam(HashMap<u32, Vec<u32>>),
    Gog(HashMap<String, Vec<u32>>),
    Store(HashMap<String, Vec<u32>>),
    Matched(HashMap<String, Vec<u32>>),
}

/// A store's sales, matched to VNDB (each visual novel's price there), and
/// its games matched to VNDB on the way (see Catalogue::matched).
type SalesFound = (Vec<(u32, prices::Price)>, HashMap<String, Vec<u32>>);

/// A store's sales as they came (each visual novel's price there), or why
/// not.
type StoreSales = (&'static str, Result<Vec<(u32, prices::Price)>, String>);

/// A store of SALE_STORES's link on VNDB ("denpa"; "title:…": one it
/// doesn't link, its games found by name).
fn sale_link(store: &str) -> Option<&'static str> {
    Some(match store {
        "DLsite" => Shop::Dlsite.vndb_link(),
        "Denpasoft" => Shop::Denpasoft.vndb_link(),
        "Kagura Games" => Shop::KaguraGames.vndb_link(),
        "Sekai Project" => Shop::SekaiProject.vndb_link(),
        "Nutaku" => Shop::Nutaku.vndb_link(),
        "Fakku" => "fakku",
        "Johren" => Shop::Johren18.vndb_link(),
        "Gyutto" => "gyutto",
        "Digiket" => "digiket",
        "Getchu" => "getchu",
        "Game Jolt" => "gamejolt",
        "MangaGamer" => Shop::MangaGamer.vndb_link(),
        "JAST" => "jastusa",
        "itch.io" => "itch",
        _ => return None,
    })
}

/// What's on sale at a store (one of SALE_STORES), matched to VNDB (see
/// VnState::sales): through VNDB's list of its games, when it's been read
/// (Steam's, GOG's and CATALOGUE_STORES'); else by VNDB's links to them,
/// those not matched before (asking which of a store's games it links
/// costs VNDB a lot of its time, which it rations: so many at a time);
/// Sekai Project's, which it doesn't link, by name.
async fn store_sales(
    http: &reqwest::Client,
    store: &'static str,
    listed: Listed,
) -> anyhow::Result<SalesFound> {
    let mut out = Vec::new();
    let mut matched = HashMap::new();
    let some = |vns: Option<&Vec<u32>>| vns.cloned().unwrap_or_default();
    match (store, listed) {
        ("Steam", Listed::Steam(by_app)) => {
            for (app, price) in prices::steam_sales(http).await? {
                let vns = app.parse::<u32>().ok().and_then(|a| by_app.get(&a));
                out.extend(some(vns).into_iter().map(|vn| (vn, price.clone())));
            }
        }
        ("GOG", Listed::Gog(by_slug)) => {
            for (slug, price) in prices::gog_sales(http).await? {
                out.extend(
                    some(by_slug.get(&slug))
                        .into_iter()
                        .map(|vn| (vn, price.clone())),
                );
            }
        }
        (_, listed) => {
            let Some(link) = sale_link(store) else {
                return Ok((out, matched));
            };
            let woocommerce = |shop: Shop| shop.woocommerce().unwrap_or_default();
            let sales = match store {
                "DLsite" => prices::dlsite_sales(http).await?,
                "Denpasoft" => {
                    prices::woocommerce_sales(http, woocommerce(Shop::Denpasoft)).await?
                }
                "Kagura Games" => {
                    prices::woocommerce_sales(http, woocommerce(Shop::KaguraGames)).await?
                }
                "Sekai Project" => {
                    prices::woocommerce_sales(http, woocommerce(Shop::SekaiProject)).await?
                }
                "Nutaku" => prices::nutaku_sales(http).await?,
                "Fakku" => prices::fakku_sales(http).await?,
                "Johren" => prices::johren_sales(http).await?,
                "Gyutto" => prices::gyutto_sales(http).await?,
                "Digiket" => prices::digiket_sales(http).await?,
                "Getchu" => prices::getchu_sales(http).await?,
                "Game Jolt" => prices::gamejolt_sales(http).await?,
                "MangaGamer" => prices::mangagamer_sales(http).await?,
                "JAST" => prices::jast_sales(http).await?,
                "itch.io" => prices::itch_sales(http).await?,
                _ => return Ok((out, matched)),
            };
            // (Those first on its list: its most popular, or its biggest
            // discounts; two questions' worth.)
            const ASKED: usize = 200;
            let found: HashMap<String, Vec<u32>> = match listed {
                Listed::Store(list) => list,
                Listed::Matched(mut known) => {
                    let new: Vec<&prices::OnSale> = (sales.iter())
                        .filter(|s| !known.contains_key(&s.code))
                        .collect();
                    let got = if link.starts_with("title:") {
                        // (A question each: fewer.)
                        let products: Vec<(String, String)> = (new.iter().take(40))
                            .map(|s| (s.code.clone(), s.name.clone()))
                            .collect();
                        let got =
                            vndb::of_store(http, link, &products, &Default::default()).await?;
                        (
                            products.into_iter().map(|(c, _)| c).collect::<Vec<_>>(),
                            got.0,
                        )
                    } else {
                        let codes: Vec<String> =
                            new.iter().take(ASKED).map(|s| s.code.clone()).collect();
                        let got = vndb::linked(http, link, &codes).await?;
                        (codes, got)
                    };
                    let (asked, got) = got;
                    for code in asked {
                        let vns: Vec<u32> = got.get(&code).into_iter().copied().collect();
                        matched.insert(code.clone(), vns.clone());
                        known.insert(code, vns);
                    }
                    known
                }
                _ => HashMap::new(),
            };
            for s in sales {
                out.extend(
                    some(found.get(&s.code))
                        .into_iter()
                        .map(|vn| (vn, s.price.clone())),
                );
            }
        }
    }
    Ok((out, matched))
}

/// A GOG game downloaded into `folder`: Galaxy's build of it for here (or
/// a Windows one, to run through Wine or the phone's runtime); else, on a
/// computer, its installer.
async fn get_game(
    http: &reqwest::Client,
    access: &str,
    product: u64,
    folder: &Path,
    dlc_off: &[u64],
    progress: Arc<gog::Progress>,
) -> anyhow::Result<Installed> {
    use anyhow::Context;
    // Its DLC: the ones you own and want (none known: just the game).
    let owned = gog::owned_ids(http, access).await.unwrap_or_default();
    let wanted: Vec<u64> = (gog::dlcs(http, product).await.unwrap_or_default().iter())
        .map(|d| d.id)
        .filter(|d| owned.contains(d) && !dlc_off.contains(d))
        .collect();
    for os in play::builds_wanted() {
        let builds = gog::builds(http, Some(access), product, os)
            .await
            .unwrap_or_default();
        let Some(build) = builds.first() else {
            continue;
        };
        let mut contents = gog::contents(http, build, "en").await?;
        let base = contents.base_product;
        contents.only(|p| p == product || p == base || wanted.contains(&p));
        let dlc: Vec<u64> = (contents.products().into_iter())
            .filter(|p| wanted.contains(p))
            .collect();
        let name = crate::engine::sanitize_folder_name(&contents.install_dir);
        let dir = folder.join(if name.is_empty() { "Game".into() } else { name });
        std::fs::create_dir_all(&dir)?;
        gog::download(http, access, &contents, &dir, progress).await?;
        let base = if contents.base_product != 0 {
            contents.base_product
        } else {
            product
        };
        let (exe, args, working_dir) = gog::play_task(&dir, base)
            .or_else(|| linux_start(&dir))
            .context("the game doesn't say how to start (no goggame-….info)")?;
        return Ok(Installed {
            gog: product,
            steam: None,
            version: build.version.clone(),
            os: os.to_string(),
            bytes: play::size_of(&dir),
            dir,
            exe,
            args,
            working_dir,
            sync_anyway: false,
            dlc,
            jast: None,
            store: None,
            demo: false,
            installer: false,
            protection: String::new(),
        });
    }
    if cfg!(target_os = "android") {
        anyhow::bail!(
            "GOG only has installers for this game, which can't be set up on the phone yet"
        );
    }
    install_from_installer(http, access, product, folder, progress).await
}

/// A DLC put into a downloaded game (its files downloaded into it), or
/// taken out (its files deleted, the game's own ones it had replaced
/// downloaded again): the game's size after.
async fn change_dlc(
    http: &reqwest::Client,
    access: &str,
    game: &Installed,
    dlc: u64,
    on: bool,
    progress: Arc<gog::Progress>,
) -> anyhow::Result<u64> {
    use anyhow::Context;
    let builds = gog::builds(http, Some(access), game.gog, &game.os).await?;
    let build = builds
        .first()
        .context("GOG has no build to take the DLC from")?;
    let mut contents = gog::contents(http, build, "en").await?;
    if on {
        contents.only(|p| p == dlc);
        if contents.files.is_empty() {
            anyhow::bail!("GOG's build doesn't include the DLC's files");
        }
        gog::download(http, access, &contents, &game.dir, progress).await?;
    } else {
        let mut kept: Vec<u64> = vec![game.gog, contents.base_product];
        kept.extend(game.dlc.iter().filter(|d| **d != dlc));
        let back = contents.take_out(dlc, &kept, &game.dir)?;
        if !back.files.is_empty() {
            gog::download(http, access, &back, &game.dir, progress).await?;
        }
    }
    Ok(play::size_of(&game.dir))
}

/// A Linux game's own start script.
fn linux_start(dir: &Path) -> Option<(PathBuf, String, PathBuf)> {
    dir.join("start.sh")
        .is_file()
        .then(|| (PathBuf::from("start.sh"), String::new(), PathBuf::new()))
}

/// The older way: GOG's installer downloaded and set up (on Windows, run
/// quietly; a Linux one, unpacked).
async fn install_from_installer(
    http: &reqwest::Client,
    access: &str,
    product: u64,
    folder: &Path,
    progress: Arc<gog::Progress>,
) -> anyhow::Result<Installed> {
    use anyhow::{Context, bail};
    let installers = gog::installers(http, access, product).await?;
    let here = play::os_here();
    let os_of = |i: &gog::Installer| {
        if i.os == "mac" {
            "osx".to_owned()
        } else {
            i.os.clone()
        }
    };
    let pick = (["en"].iter())
        .find_map(|l| {
            installers
                .iter()
                .find(|i| os_of(i) == here && i.language == *l)
        })
        .or_else(|| installers.iter().find(|i| os_of(i) == here))
        .context("GOG has no installer for this computer")?;
    if !matches!(here, "windows" | "linux") {
        bail!("GOG's installers can't be run on this computer yet");
    }
    let total: u64 = pick.files.iter().map(|f| f.0).sum();
    progress.total.store(total, Ordering::Relaxed);
    let store = folder.join(".installer");
    std::fs::create_dir_all(&store)?;
    let mut paths = Vec::new();
    for (_, link) in &pick.files {
        let url = gog::downlink(http, access, link).await?;
        // (Not the app's client: its 30 seconds would cut the download.)
        let ask = || {
            let http = crate::net::download_client();
            Some(http.get(&url).timeout(Duration::from_secs(6 * 3600)))
        };
        let resp = crate::vn::filehosts::answer(&ask, &progress)
            .await?
            .error_for_status()?;
        let name = resp
            .url()
            .path_segments()
            .and_then(|mut s| s.next_back().map(str::to_owned))
            .map(|n| urlencoding_decode(&n))
            .unwrap_or_else(|| "setup".into());
        let path = store.join(crate::engine::sanitize_folder_name(&name));
        crate::vn::filehosts::save(resp, &ask, &path, None, &progress).await?;
        paths.push(path);
    }
    let first = paths
        .first()
        .context("GOG's installer had no files")?
        .clone();
    let dir = folder.join("Game");
    std::fs::create_dir_all(&dir)?;
    let dir2 = dir.clone();
    tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
        if cfg!(target_os = "windows") {
            let status = std::process::Command::new(&first)
                .args([
                    "/VERYSILENT",
                    "/SUPPRESSMSGBOXES",
                    "/NORESTART",
                    "/SP-",
                    "/NOICONS",
                ])
                .arg(format!("/DIR={}", dir2.display()))
                .status()?;
            if !status.success() {
                bail!("the installer stopped ({status})");
            }
        } else {
            // A Linux installer: a script with a zip after it.
            let file = std::fs::File::open(&first)?;
            let mut zip = zip::ZipArchive::new(file).context("couldn't read the installer")?;
            for i in 0..zip.len() {
                let mut entry = zip.by_index(i)?;
                let Some(name) = entry.enclosed_name() else {
                    continue;
                };
                let Ok(rest) = name.strip_prefix("data/noarch") else {
                    continue;
                };
                if rest.as_os_str().is_empty() {
                    continue;
                }
                let to = dir2.join(rest);
                if entry.is_dir() {
                    std::fs::create_dir_all(&to)?;
                    continue;
                }
                if let Some(p) = to.parent() {
                    std::fs::create_dir_all(p)?;
                }
                let mut out = std::fs::File::create(&to)?;
                std::io::copy(&mut entry, &mut out)?;
                #[cfg(unix)]
                if let Some(mode) = entry.unix_mode() {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = std::fs::set_permissions(&to, std::fs::Permissions::from_mode(mode));
                }
            }
        }
        Ok(())
    })
    .await??;
    let _ = std::fs::remove_dir_all(&store);
    let (exe, args, working_dir) = gog::play_task(&dir, product)
        .or_else(|| linux_start(&dir))
        .context("the game doesn't say how to start")?;
    Ok(Installed {
        gog: product,
        steam: None,
        version: pick.version.clone(),
        os: here.to_owned(),
        bytes: play::size_of(&dir),
        dir,
        exe,
        args,
        working_dir,
        sync_anyway: false,
        // (An installer's game: without its DLC, their installers apart.)
        dlc: Vec::new(),
        jast: None,
        store: None,
        demo: false,
        installer: false,
        protection: String::new(),
    })
}

/// "setup%20x.exe" read as "setup x.exe".
/// A file downloaded into `dir` (its name: the answer's, else the link's;
/// `request`: asking for it), its size added
/// to `progress`'s total; stopped when it's cancelled. A store that can't
/// be reached, or drops the connection, is asked again (see
/// [`crate::vn::filehosts::save`]).
async fn fetch_to(
    request: reqwest::RequestBuilder,
    dir: &Path,
    progress: Arc<gog::Progress>,
) -> anyhow::Result<PathBuf> {
    use anyhow::bail;
    std::fs::create_dir_all(dir)?;
    // (Asked again, the same, when the connection fails it.)
    let ask = || (request.try_clone()).map(|r| r.timeout(Duration::from_secs(6 * 3600)));
    let resp = crate::vn::filehosts::answer(&ask, &progress)
        .await?
        .error_for_status()?;
    // (A page in place of the file: a store's sign-in, or its check.)
    if (resp.headers().get(reqwest::header::CONTENT_TYPE))
        .and_then(|v| v.to_str().ok())
        .is_some_and(|t| t.starts_with("text/html"))
    {
        bail!("the store sent a web page instead of the file (are you still signed in?)");
    }
    if let Some(len) = resp.content_length() {
        progress.total.fetch_add(len, Ordering::Relaxed);
    }
    let name = (resp.headers().get(reqwest::header::CONTENT_DISPOSITION))
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split("filename=").nth(1))
        .map(|n| {
            n.trim_matches(|c| c == '"' || c == ';' || c == ' ')
                .to_owned()
        })
        .or_else(|| {
            resp.url()
                .path_segments()
                .and_then(|mut s| s.next_back().map(urlencoding_decode))
        })
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| "download".into());
    let path = dir.join(crate::engine::sanitize_folder_name(&name));
    crate::vn::filehosts::save(resp, &ask, &path, None, &progress).await?;
    Ok(path)
}

fn urlencoding_decode(s: &str) -> String {
    url::form_urlencoded::parse(format!("x={s}").as_bytes())
        .next()
        .map(|(_, v)| v.into_owned())
        .unwrap_or_else(|| s.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vn::runners::{Kind, Runner, Source};

    /// A game's own pick runs it; else Settings' one; else the automatic one
    /// (the system's Wine); a pick no longer here is passed over.
    #[test]
    fn a_games_runner_then_settings_then_automatic() {
        let dir = tempfile::tempdir().unwrap();
        let r = |kind, name: &str, source| Runner {
            kind,
            name: name.into(),
            path: format!("/r/{name}").into(),
            source,
        };
        let mut s = VnState {
            runners: vec![
                r(Kind::Proton, "GE", Source::Ichioshi),
                r(Kind::Proton, "Cachy", Source::System),
                r(Kind::Wine, "Wine 11.0", Source::System),
            ],
            ..Default::default()
        };
        let vn = Vn {
            id: 17,
            title: "Lamp Street".into(),
            ..Default::default()
        };
        s.library.add(&vn, vec![], dir.path());
        assert_eq!(s.runner_for(17).unwrap().name, "Wine 11.0");
        s.settings.runner = Some("/r/Cachy".into());
        assert_eq!(s.runner_for(17).unwrap().name, "Cachy");
        s.library.find_mut(17).unwrap().runner = Some("/r/GE".into());
        assert_eq!(s.runner_for(17).unwrap().name, "GE");
        assert_eq!(s.runner_for(99).unwrap().name, "Cachy");
        s.runners.remove(0);
        assert_eq!(s.runner_for(17).unwrap().name, "Cachy");
        s.runners.remove(0);
        assert_eq!(s.runner_for(17).unwrap().name, "Wine 11.0");
    }
}

#[cfg(test)]
mod store_filters {
    use super::*;

    /// A release of its installer, set up on the phone (its installer kept
    /// for Play to run, its patch kept for after): the runtime closed, the
    /// game it installed on its drive C: is taken into the game's folder,
    /// the patch put in, and Play starts the game now; its installer's
    /// time isn't played. On a computer, one left so: said, not run.
    #[cfg(unix)]
    #[test]
    fn a_games_installer_run_on_the_phone() {
        let dir = tempfile::tempdir().unwrap();
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let mut app = App::create(
            rt.handle().clone(),
            dir.path().join("state"),
            crate::app::Waker::new(|| {}, |_| {}),
        );
        let root = dir.path().join("vns");
        let vn = Vn {
            id: 17,
            title: "Lamp Street".into(),
            ..Default::default()
        };
        app.vn.known.insert(17, vn.clone());
        let game = app
            .vn
            .library
            .add(&vn, Vec::new(), &root)
            .folder
            .join("Game");
        let put = |p: &Path, bytes: &[u8]| {
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, bytes).unwrap();
        };
        put(&game.join("LAMPsetup.exe"), b"MZ an installer");
        put(&game.join("Crack/lamp.exe"), b"MZ cracked");
        let patch = dir.path().join("Voices.zip");
        {
            let mut z = zip::ZipWriter::new(std::fs::File::create(&patch).unwrap());
            z.start_file("voice.pak", zip::write::SimpleFileOptions::default())
                .unwrap();
            std::io::Write::write_all(&mut z, b"voices").unwrap();
            z.finish().unwrap();
        }
        install::keep_patches(std::slice::from_ref(&patch), &game).unwrap();
        // (As an earlier Ichioshi set it up: its crack's program.)
        app.vn.library.find_mut(17).unwrap().installed = Some(Installed {
            store: Some("ryuugames:lamp-street".into()),
            os: "windows".into(),
            dir: game.clone(),
            exe: "Crack/lamp.exe".into(),
            working_dir: "Crack".into(),
            ..Default::default()
        });
        // Its installer instead, run first.
        app.start_rightly(17);
        let g = app.vn.library.find(17).unwrap().installed.clone().unwrap();
        assert_eq!(
            (g.exe.as_path(), g.working_dir.as_path(), g.installer),
            (Path::new("LAMPsetup.exe"), Path::new(""), true)
        );
        // On a computer: not run as the game.
        app.start_game(17);
        assert!(
            (app.vn.errors.get(&17)).is_some_and(|e| e.contains("installer hasn't been run")),
            "{:?}",
            app.vn.errors.get(&17)
        );
        // The phone's runtime ran it (Play, as start_game on the phone
        // leaves it): it installed the game on its drive C:.
        app.vn.playing = Some(17);
        app.vn.installing_since = Some(std::time::SystemTime::now());
        std::thread::sleep(Duration::from_millis(50));
        let drive_c = dir
            .path()
            .join("imagefs/home/xuser-ichioshi-lamp/.wine/drive_c");
        let installed = drive_c.join("Program Files (x86)/Lamp Soft/Lamp Street");
        put(&installed.join("lamp.exe"), b"MZ the game");
        put(&installed.join("lamp.pak"), b"data");
        app.vn_game_closed(600, &drive_c.display().to_string());
        assert_eq!(app.vn.playing, None);
        let start = Instant::now();
        while app
            .vn
            .library
            .find(17)
            .unwrap()
            .installed
            .as_ref()
            .unwrap()
            .installer
        {
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "{:?}",
                app.vn.errors.get(&17)
            );
            std::thread::sleep(Duration::from_millis(20));
            app.duties();
        }
        let e = app.vn.library.find(17).unwrap();
        let g = e.installed.as_ref().unwrap();
        assert_eq!(
            (g.dir.as_path(), g.exe.as_path(), g.working_dir.as_path()),
            (
                game.as_path(),
                Path::new("Installed/Lamp Street/lamp.exe"),
                Path::new("Installed/Lamp Street")
            )
        );
        assert_eq!(std::fs::read(game.join(&g.exe)).unwrap(), b"MZ the game");
        assert_eq!(
            std::fs::read(game.join("Installed/Lamp Street/voice.pak")).unwrap(),
            b"voices"
        );
        assert!(!game.join(install::PATCHES_KEPT).exists());
        assert_eq!(e.played, 0, "an installer's time isn't played");
        assert!(!app.vn.errors.contains_key(&17));
    }

    /// A release of its installer whose game is protected by SoftDenchi,
    /// which doesn't work in Wine: set up by an earlier Ichioshi with its
    /// crack's program, it's its installer now, its protection seen; under
    /// Wine, Play says it can't be played, and nothing's started (its
    /// installer isn't run, nor is its crack).
    #[cfg(not(windows))]
    #[test]
    fn a_release_protected_so_it_cant_be_played_under_wine() {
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
        let vn = Vn {
            id: 17,
            title: "Lamp Street".into(),
            ..Default::default()
        };
        app.vn.known.insert(17, vn.clone());
        let game = (app.vn.library.add(&vn, Vec::new(), &dir.path().join("vns")))
            .folder
            .join("Game");
        let put = |p: &Path, bytes: &[u8]| {
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, bytes).unwrap();
        };
        put(&game.join("LAMPsetup.exe"), b"MZ an installer");
        put(&game.join("Crack/lamp.exe"), b"MZ cracked");
        put(&game.join("product/sdrt5030_x64.exe"), b"MZ its runtime");
        app.vn.library.find_mut(17).unwrap().installed = Some(Installed {
            store: Some("ryuugames:lamp-street".into()),
            os: "windows".into(),
            dir: game.clone(),
            exe: "Crack/lamp.exe".into(),
            working_dir: "Crack".into(),
            ..Default::default()
        });
        app.start_game(17);
        let g = app.vn.library.find(17).unwrap().installed.clone().unwrap();
        assert_eq!(
            (g.exe.as_path(), g.installer, g.protection.as_str()),
            (Path::new("LAMPsetup.exe"), true, "SoftDenchi")
        );
        let said = app.vn.errors.get(&17).cloned().unwrap_or_default();
        assert!(
            said.starts_with("this game uses SoftDenchi") && said.contains("doesn't work in Wine"),
            "{said}"
        );
        assert!(app.vn.launch.is_none() && app.vn.playing.is_none());
        // (Kept so: the library, as saved, says it.)
        let saved = std::fs::read_to_string(app.state_dir.join("vn-library.json")).unwrap();
        assert!(saved.contains("SoftDenchi"), "{saved}");
    }

    /// On a Steam Deck: a downloaded game added to Steam's library (Steam
    /// to start it through Ichioshi), said on its page; started from Steam,
    /// its page and its game played, Ichioshi done once it's closed; one
    /// not downloaded any more, said, and Ichioshi stays.
    #[test]
    fn a_game_added_to_steam_and_started_there() {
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
        let steam = dir.path().join("Steam");
        std::fs::create_dir_all(steam.join("userdata/1002/config")).unwrap();
        app.vn.steam_here = true;
        app.vn.steam_roots = vec![steam.clone()];
        let root = dir.path().join("vns");
        for (id, title) in [(17, "Lamp Street"), (18, "Night Tide")] {
            let vn = Vn {
                id,
                title: title.into(),
                ..Default::default()
            };
            app.vn.known.insert(id, vn.clone());
            let e = app.vn.library.add(&vn, Vec::new(), &root);
            if id == 17 {
                // (Its program isn't there: started, it says so.)
                e.installed = Some(Installed {
                    store: Some("file".into()),
                    dir: root.join("game"),
                    exe: "Lamp.exe".into(),
                    ..Default::default()
                });
            }
        }
        app.vn_action(VnAction::AddToSteam(17));
        let file = steam.join("userdata/1002/config/shortcuts.vdf");
        let added = steam_shortcuts::vns(&file);
        assert_eq!(added.len(), 1, "{:?}", app.status.as_ref().map(|s| &s.text));
        assert_eq!(added[0].0, 17);
        assert_eq!(app.vn.in_steam.get(&17), Some(&added[0].1));
        // (Its controller layout: Ichioshi's for visual novels.)
        let layout = || steam_layout::picked(&file, "Lamp Street");
        assert_eq!(layout().as_deref(), Some(steam_layout::TEMPLATE));
        // (Not downloaded: nothing to add.)
        app.vn_action(VnAction::AddToSteam(18));
        assert_eq!(steam_shortcuts::vns(&file).len(), 1);
        // Started from Steam: its page, its game played (it can't start:
        // said), not done until it's closed.
        app.play_from_steam(17);
        assert!(matches!(&app.page, Page::Vn(p) if p.vn.id == 17));
        assert_eq!(app.kind(), MediaKind::VisualNovel);
        assert!(app.vn.errors.contains_key(&17));
        assert!(!app.done_from_steam());
        app.handle_vn_msg(VnMsg::Closed(18, 5));
        assert!(!app.done_from_steam());
        app.handle_vn_msg(VnMsg::Closed(17, 5));
        assert!(app.done_from_steam());
        // One not downloaded any more: said; Ichioshi stays.
        app.vn.from_steam = None;
        app.play_from_steam(18);
        assert!(matches!(&app.page, Page::Vn(p) if p.vn.id == 18));
        assert!(app.vn.from_steam.is_none());
        assert!(!app.done_from_steam());
        // Taken out of Steam again (its pictures too), then added back.
        let app_id = added[0].1;
        let grid = steam.join("userdata/1002/config/grid");
        std::fs::create_dir_all(&grid).unwrap();
        std::fs::write(grid.join(format!("{app_id}p.jpg")), b"\xff\xd8").unwrap();
        app.vn_action(VnAction::RemoveFromSteam(17));
        assert!(steam_shortcuts::vns(&file).is_empty());
        assert_eq!(layout(), None);
        assert!(!app.vn.in_steam.contains_key(&17));
        assert!(!grid.join(format!("{app_id}p.jpg")).exists());
        app.vn_action(VnAction::AddToSteam(17));
        assert_eq!(steam_shortcuts::vns(&file).len(), 1);
        // Its game's files deleted: out of Steam too.
        app.vn_action(VnAction::Uninstall(17));
        assert!(steam_shortcuts::vns(&file).is_empty());
        assert!(!app.vn.in_steam.contains_key(&17));
        // Ichioshi itself: in Steam's library, with its pictures.
        assert!(!app.vn.self_in_steam);
        app.vn_action(VnAction::AddSelfToSteam);
        assert!(app.vn.self_in_steam);
        let exe = ichioshi_program().unwrap();
        assert!(steam_shortcuts::has_program(&file, &exe));
        let me = steam_shortcuts::Shortcut {
            name: "Ichioshi".into(),
            start_dir: exe.parent().unwrap().to_owned(),
            exe: exe.clone(),
            launch_options: String::new(),
        }
        .app_id();
        for name in [
            format!("{me}p.jpg"),
            format!("{me}.jpg"),
            format!("{me}_hero.jpg"),
            format!("{me}_icon.png"),
        ] {
            assert!(grid.join(&name).exists(), "{name}");
        }
    }

    /// NVIDIA's driver updated and not yet running: a game isn't started
    /// (it couldn't draw, and would close at once, unsaid); restarting the
    /// computer is said. Once it's running, the game starts.
    #[cfg(unix)]
    #[test]
    fn no_game_started_on_a_driver_not_yet_running() {
        use crate::gpu::{Stale, TEST_STALE};
        let dir = tempfile::tempdir().unwrap();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let _rt = rt.enter();
        let mut app = App::create(
            rt.handle().clone(),
            dir.path().join("state"),
            crate::app::Waker::new(|| {}, |_| {}),
        );
        let root = dir.path().join("vns");
        let game = root.join("game");
        std::fs::create_dir_all(&game).unwrap();
        std::fs::write(game.join("start.sh"), "touch started\n").unwrap();
        let vn = Vn {
            id: 17,
            title: "Lamp Street".into(),
            ..Default::default()
        };
        app.vn.known.insert(17, vn.clone());
        app.vn.library.add(&vn, Vec::new(), &root).installed = Some(Installed {
            store: Some("file".into()),
            os: play::os_here().into(),
            dir: game.clone(),
            exe: "start.sh".into(),
            ..Default::default()
        });
        // (Within `ms`: a game started runs at once.)
        let started = |ms: u64| {
            let deadline = Instant::now() + std::time::Duration::from_millis(ms);
            while Instant::now() < deadline {
                if game.join("started").exists() {
                    return true;
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            false
        };

        TEST_STALE.with(|s| {
            *s.borrow_mut() = Some(Stale {
                running: "620.73.04".into(),
                installed: "620.85.02".into(),
            })
        });
        app.start_game(17);
        let said = app
            .status
            .as_ref()
            .map(|s| s.text.clone())
            .unwrap_or_default();
        assert!(
            said.contains("620.85.02") && said.contains("restart the computer"),
            "{said}"
        );
        assert!(app.vn.errors.contains_key(&17));
        assert!(!started(500), "not started");

        TEST_STALE.with(|s| *s.borrow_mut() = None);
        app.vn.errors.clear();
        app.start_game(17);
        assert!(started(5000), "{:?}", app.status.as_ref().map(|s| &s.text));
        assert!(!app.vn.errors.contains_key(&17));
    }

    /// Shiravune's patch for a visual novel (patch.moe's, matched by its
    /// titles): on its page with 18+ on, put in its game once it's
    /// downloaded; with 18+ off, not shown.
    #[test]
    fn shiravunes_patches_on_a_page() {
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
        app.settings.adult = true;
        let vn = Vn {
            id: 18,
            title: "Lamp Street".into(),
            romaji: Some("Ranpu Doori".into()),
            ..Default::default()
        };
        app.vn.known.insert(18, vn.clone());
        let patch = |title: &str, file: &str| patchmoe::Patch {
            title: title.into(),
            url: format!("https://download.patch.moe/{file}"),
            released: "2026/12/10".into(),
        };
        app.vn.patch_moe = Some((
            Loaded::Ready(vec![
                patch("Lamp Street", "Lamp_Street_patch.zip"),
                patch("Night Tide", "Night_Tide_patch.zip"),
            ]),
            Instant::now(),
        ));
        let rows = |app: &App| -> Vec<(String, Option<String>)> {
            (app.vn_store_boxes(18).into_iter())
                .filter(|b| b.store == "Shiravune")
                .flat_map(|b| b.rows)
                .map(|r| (r.text, r.button))
                .collect()
        };
        assert_eq!(
            rows(&app),
            [(
                "Lamp Street · 2026/12/10 (patch · download the game first)".to_owned(),
                None
            )]
        );
        let root = dir.path().join("vns");
        let e = app.vn.library.add(&vn, Vec::new(), &root);
        e.installed = Some(Installed {
            store: Some("file".into()),
            dir: root.join("game"),
            ..Default::default()
        });
        assert_eq!(
            rows(&app),
            [(
                "Lamp Street · 2026/12/10 (patch)".to_owned(),
                Some("Add to the game".to_owned())
            )]
        );
        assert_eq!(
            StoreBox {
                store: "Shiravune",
                name: String::new(),
                url: String::new(),
                rows: Vec::new(),
                note: None
            }
            .heading(),
            "From Shiravune (patch.moe)"
        );
        app.settings.adult = false;
        assert!(rows(&app).is_empty());
    }

    /// A game set up with its own program, whose release starts it through
    /// a launcher of its own (a loader SmartSteamEmu.ini sets up, naming
    /// the game's program): started through the launcher, and kept so.
    /// One set up with another program: left as it is.
    #[test]
    fn a_game_started_through_its_releases_launcher() {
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
        let game = dir.path().join("vns/Lamp Street/Game");
        std::fs::create_dir_all(&game).unwrap();
        // (A 32-bit Windows program: its PE header.)
        let pe = |size: usize| {
            let mut b = vec![0u8; size];
            b[..2].copy_from_slice(b"MZ");
            b[0x3c..0x40].copy_from_slice(&0x40u32.to_le_bytes());
            b[0x40..0x46].copy_from_slice(b"PE\0\0\x4c\x01");
            b
        };
        std::fs::write(game.join("Lamp.exe"), pe(200_000)).unwrap();
        std::fs::write(game.join("LAUNCHER.exe"), pe(20_000)).unwrap();
        std::fs::write(
            game.join("SmartSteamEmu.ini"),
            "[Launcher]\nTarget = Lamp.exe\n",
        )
        .unwrap();
        let vn = Vn {
            id: 18,
            title: "Lamp Street".into(),
            ..Default::default()
        };
        let e = app.vn.library.add(&vn, Vec::new(), &dir.path().join("vns"));
        e.installed = Some(Installed {
            store: Some("kimochi".into()),
            os: "windows".into(),
            dir: game.clone(),
            exe: "Lamp.exe".into(),
            ..Default::default()
        });
        let exe = |app: &App| {
            app.vn
                .library
                .find(18)
                .unwrap()
                .installed
                .clone()
                .unwrap()
                .exe
        };
        app.start_rightly(18);
        assert_eq!(exe(&app), PathBuf::from("LAUNCHER.exe"));
        // (Again: as it is.)
        app.start_rightly(18);
        assert_eq!(exe(&app), PathBuf::from("LAUNCHER.exe"));

        // (Another program, not the one the launcher starts: left.)
        std::fs::write(game.join("Other.exe"), pe(20_000)).unwrap();
        app.vn
            .library
            .find_mut(18)
            .unwrap()
            .installed
            .as_mut()
            .unwrap()
            .exe = "Other.exe".into();
        app.start_rightly(18);
        assert_eq!(exe(&app), PathBuf::from("Other.exe"));
    }

    /// A store's demo (Denpasoft's free one) isn't the game: listed (All,
    /// the store's) and said as a demo, not owned; on its visual novel's
    /// page, a demo to download as one; and downloaded, said as a demo,
    /// the game from another store asking for its files to go first.
    #[test]
    fn a_demo_isnt_the_game() {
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
        app.settings.adult = true;
        let vn = |id: u32, title: &str| Vn {
            id,
            title: title.into(),
            ..Default::default()
        };
        app.vn.known.insert(18, vn(18, "Lamp Street"));
        app.vn.known.insert(19, vn(19, "Night Tide"));
        let item = |code: &str, title: &str| shop::Item {
            code: code.into(),
            title: title.into(),
            page: format!("https://denpasoft.com/product/{code}/"),
            files: vec![shop::File {
                name: title.into(),
                url: format!("https://denpasoft.com/?download_file=1&key={code}"),
            }],
        };
        app.vn.shop_items.insert(
            Shop::Denpasoft,
            vec![
                item("lamp-street-demo", "Lamp Street Demo"),
                item("night-tide", "Night Tide"),
            ],
        );
        app.vn.shop_vns.insert(
            Shop::Denpasoft,
            [("lamp-street-demo".into(), 18), ("night-tide".into(), 19)].into(),
        );
        app.vn.owned_more = [19].into();
        app.vn.derive_owned();
        let ids = |s: &VnState| s.shown(true).iter().map(|(id, _)| *id).collect::<Vec<_>>();
        app.vn.filter = VnFilter::Shop(Shop::Denpasoft);
        assert_eq!(ids(&app.vn), [18, 19], "the demo's listed too");
        app.vn.filter = VnFilter::All;
        assert_eq!(ids(&app.vn), [18, 19]);
        assert!(
            !app.vn.owned(18) && app.vn.only_demo(18),
            "a demo, not owned"
        );
        assert!(app.vn.owned(19) && !app.vn.only_demo(19));

        let rows = |app: &App, id: u32| -> Vec<(String, Option<String>)> {
            (app.vn_store_boxes(id).into_iter())
                .flat_map(|b| b.rows)
                .map(|r| (r.text, r.button))
                .collect()
        };
        assert_eq!(
            rows(&app, 18),
            [(
                "Lamp Street Demo · 1 file (demo)".to_owned(),
                Some("↓  Download the demo from Denpasoft".to_owned())
            )]
        );
        assert_eq!(
            rows(&app, 19)[0].1.as_deref(),
            Some("↓  Download from Denpasoft")
        );

        // Downloaded: a demo; the game (sold there too, say) waits for it
        // to go.
        let root = dir.path().join("vns");
        let e = app
            .vn
            .library
            .add(&vn(18, "Lamp Street"), Vec::new(), &root);
        e.installed = Some(Installed {
            store: Some("denpasoft:lamp-street-demo".into()),
            demo: true,
            dir: root.join("game"),
            ..Default::default()
        });
        assert_eq!(
            e.installed.as_ref().unwrap().source_said(),
            "Denpasoft (a demo)"
        );
        app.vn
            .shop_items
            .get_mut(&Shop::Denpasoft)
            .unwrap()
            .push(item("lamp-street", "Lamp Street"));
        app.vn
            .shop_vns
            .get_mut(&Shop::Denpasoft)
            .unwrap()
            .insert("lamp-street".into(), 18);
        let now = rows(&app, 18);
        assert!(
            now.contains(&(
                "Lamp Street · 1 file (game · the demo is downloaded; delete its files first)"
                    .to_owned(),
                None
            )),
            "{now:?}"
        );
        assert!(
            now.contains(&(
                "Lamp Street Demo · 1 file (demo)".to_owned(),
                Some("Download again".to_owned())
            )),
            "{now:?}"
        );
    }

    /// The library's and your games' visual novels kept from before it was
    /// asked whether they're 18+: marked once VNDB says, nothing else of
    /// the library's changed, and an 18+ store's games no longer the filter
    /// with 18+ off.
    #[test]
    fn learns_which_are_for_adults() {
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
        let vn = |id: u32, title: &str, adults_only| Vn {
            id,
            title: title.into(),
            adults_only,
            ..Default::default()
        };
        let root = dir.path().join("vns");
        (app.vn.library).add(&vn(18, "Lamp Street", None), Vec::new(), &root);
        app.vn.library.items[0].played = 90;
        app.vn.known.insert(19, vn(19, "Night Tide", None));
        app.vn.owned_more = [19].into();
        app.vn.derive_owned();
        app.vn.filter = VnFilter::All;
        app.vn.library.items[0].installed = Some(Installed::default());
        let shown = |app: &App| -> Vec<u32> {
            let list = app.vn.shown(app.adult_on());
            list.into_iter().map(|(id, _)| id).collect()
        };
        assert!(!app.adult_on());
        assert_eq!(shown(&app), [18, 19], "not known yet");
        app.request_known();
        assert!(app.vn.known_asked.contains(&18) && app.vn.known_asked.contains(&19));
        let said = vec![
            vn(18, "Lamp Street", Some(true)),
            vn(19, "Night Tide", Some(true)),
        ];
        app.handle_vn_msg(VnMsg::Known(Ok((said, Vec::new()))));
        assert!(shown(&app).is_empty(), "18+ ones, both");
        assert_eq!(app.vn.library.items[0].played, 90);
        // Kept so.
        let kept = VnLibrary::load(dir.path().join("state").join("vn-library.json"));
        assert_eq!(kept.items[0].vn.adults_only, Some(true));
        app.set_adult(true);
        assert_eq!(shown(&app), [18, 19]);
        let adult = Shop::ALL.into_iter().find(|s| s.adult()).unwrap();
        app.vn.filter = VnFilter::Shop(adult);
        app.set_adult(false);
        assert_eq!(app.vn.filter, VnFilter::All);
    }

    /// A store's filter narrows All: those you own there found by VNDB's
    /// lists, not only the library's (whose releases are read).
    #[test]
    fn a_stores_filter_narrows_all() {
        let mut s = VnState::default();
        let vn = |id: u32, title: &str| Vn {
            id,
            title: title.into(),
            ..Default::default()
        };
        s.known.insert(18, vn(18, "Night Tide"));
        s.known.insert(19, vn(19, "Plum Lantern"));
        s.gog_owned = vec![gog::Owned {
            id: 5,
            title: "Night Tide".into(),
            slug: "night_tide".into(),
        }];
        s.steam_owned = [700].into();
        s.catalogue.gog.insert("night_tide".into(), vec![18]);
        s.catalogue.steam.insert(700, vec![19]);
        s.derive_owned();
        let ids = |s: &VnState| s.shown(true).iter().map(|(id, _)| *id).collect::<Vec<_>>();
        s.filter = VnFilter::All;
        assert_eq!(ids(&s), [18, 19]);
        s.filter = VnFilter::Gog;
        assert_eq!(ids(&s), [18]);
        s.filter = VnFilter::Steam;
        assert_eq!(ids(&s), [19]);
        s.filter = VnFilter::Library;
        assert!(ids(&s).is_empty());
    }

    /// Playtime: Steam's count for a visual novel's Steam apps (its
    /// releases', VNDB's lists' for its page) and Ichioshi's for its game
    /// started here; a Steam game's time left to Steam; said short and long.
    #[test]
    fn playtime_counted_and_said() {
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
        let root = dir.path().join("vns");
        let vn = |id: u32| Vn {
            id,
            title: "Lamp Street".into(),
            ..Default::default()
        };
        let e = app.vn.library.add(&vn(18), Vec::new(), &root);
        e.installed = Some(Installed {
            gog: 5,
            dir: root.join("game"),
            ..Default::default()
        });
        assert_eq!(app.playtime(18, true), None);
        app.record_played(18, 10);
        assert_eq!(
            app.playtime(18, true),
            None,
            "under half a minute: not counted"
        );
        app.record_played(18, 3600 + 300);
        let (secs, last) = app.playtime(18, true).unwrap();
        assert_eq!(secs, 3900);
        assert!(last > 0);
        // (Its Steam app's minutes, from VNDB's lists: on its page.)
        app.vn.catalogue.steam.insert(700, vec![18]);
        app.vn.steam_playtime.insert(700, (60, 1_700_000_000));
        assert_eq!(app.playtime(18, true).map(|p| p.0), Some(3900 + 3600));
        assert_eq!(app.playtime(18, false).map(|p| p.0), Some(3900));
        // (A Steam game downloaded on the phone: Steam counts it.)
        let e = app.vn.library.add(&vn(19), Vec::new(), &root);
        e.installed = Some(Installed {
            steam: Some(701),
            dir: root.join("steam"),
            ..Default::default()
        });
        app.record_played(19, 7200);
        assert_eq!(app.playtime(19, false), None);
        app.vn.steam_playtime.insert(701, (125, 0));
        assert_eq!(app.playtime(19, false), Some((125 * 60, 0)));
        assert_eq!(playtime_said(125 * 60, 0), "Played 2 h 5 min");
        assert_eq!(playtime_said(120 * 60, 0), "Played 2 h");
        assert_eq!(playtime_said(20, 0), "Played under a minute");
        assert!(playtime_said(45 * 60, 1_700_000_000).starts_with("Played 45 min · last Nov 1"));
        assert_eq!(playtime_short(150 * 60), "3 h");
        assert_eq!(playtime_short(40 * 60), "40 min");
    }

    /// The stores' sales as they come: shown once every store has
    /// answered, or after the wait with what's been found; each visual
    /// novel's biggest discount kept; an earlier asking's answer ignored.
    #[test]
    fn sales_stream_in() {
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
        let start = |app: &mut App| {
            app.vn.sales = Some((Loaded::Loading, Instant::now()));
            let round = app.vn.sales_coming.round + 1;
            app.vn.sales_coming = SalesComing {
                round,
                waiting: SALE_STORES.to_vec(),
                ..SalesComing::default()
            };
            round
        };
        let off = |n: f64| prices::Price::of(100 - n as i64, Some(100), Some(n));
        let shown = |app: &App| match &app.vn.sales {
            Some((Loaded::Ready(m), _)) => {
                let mut v: Vec<(u32, &str, Option<u8>)> =
                    m.iter().map(|(id, (s, p))| (*id, *s, p.off)).collect();
                v.sort();
                Some(v)
            }
            _ => None,
        };
        let round = start(&mut app);
        app.sales_came(
            round,
            Some(("Steam", Ok(vec![(1, off(10.0)), (2, off(50.0))]))),
        );
        app.sales_came(round, Some(("GOG", Ok(vec![(1, off(30.0))]))));
        assert_eq!(shown(&app), None, "still asking the others");
        assert!(app.vn.sales_finding().contains("DLsite"));
        app.sales_came(round, None);
        assert_eq!(
            shown(&app),
            Some(vec![(1, "GOG", Some(30)), (2, "Steam", Some(50))]),
            "after the wait, what's come"
        );
        // (Its games matched to VNDB on the way: kept, so not asked again.)
        let matched: HashMap<String, Vec<u32>> = [
            ("RJ01".to_owned(), vec![3]),
            ("RJ02".to_owned(), Vec::new()),
        ]
        .into();
        app.handle_vn_msg(VnMsg::Sales(
            round,
            "DLsite",
            Ok((vec![(3, off(20.0))], matched.clone())),
        ));
        assert_eq!(app.vn.catalogue.matched.get("dlsite"), Some(&matched));
        app.sales_came(round - 1, Some(("Nutaku", Ok(vec![(4, off(90.0))]))));
        assert_eq!(shown(&app).unwrap().len(), 3, "added; an old asking's not");
        // (Every store answered before the wait: shown then.)
        let round = start(&mut app);
        for store in SALE_STORES {
            assert_eq!(shown(&app), None);
            app.sales_came(round, Some((store, Ok(Vec::new()))));
        }
        assert_eq!(shown(&app), Some(Vec::new()));
        // (None could be asked: said.)
        let round = start(&mut app);
        for store in SALE_STORES {
            app.sales_came(round, Some((store, Err("offline".into()))));
        }
        assert!(matches!(app.vn.sales, Some((Loaded::Failed(_), _))));
    }

    /// VNDB's lists of games: GOG's, Steam's, then the other stores'
    /// (Discover's sales there matched to them), Steam's and GOG's read
    /// being enough for what you own and for their sales.
    #[test]
    fn catalogue_reads_the_other_stores() {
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
        let part = |app: &mut App, link: &str, found: Vec<(&str, u32)>, more: bool| {
            let found = found
                .into_iter()
                .map(|(c, vn)| (c.to_owned(), vec![vn]))
                .collect();
            app.vn.catalogue_pending = false;
            app.handle_vn_msg(VnMsg::CataloguePart {
                link: link.to_owned(),
                result: Ok((found, 9, more)),
            });
        };
        app.vn.ask.on_sale = true;
        app.vn.catalogue.next = Some(("gog".into(), 0));
        part(&mut app, "gog", vec![("lamp_street", 1)], false);
        assert!(!app.vn.catalogue_read());
        part(&mut app, "steam", vec![("700", 2)], false);
        assert!(app.vn.catalogue_read(), "Steam's and GOG's read");
        assert_eq!(app.vn.catalogue.next, Some(("denpa".into(), 0)));
        assert_eq!(app.vn.catalogue.store("denpa"), None, "not read whole yet");
        part(&mut app, "denpa", vec![("lamp-street", 3)], true);
        part(&mut app, "denpa", vec![("night-tide", 4)], false);
        assert_eq!(app.vn.catalogue.store("denpa").map(|m| m.len()), Some(2));
        for link in &CATALOGUE_STORES[1..] {
            assert_eq!(
                app.vn.catalogue.next.as_ref().map(|n| n.0.as_str()),
                Some(*link)
            );
            part(&mut app, link, Vec::new(), false);
        }
        assert_eq!(app.vn.catalogue.next, None);
        assert_eq!(app.vn.catalogue.store("fakku"), Some(HashMap::new()));
        // (One kept from before the other stores were read: theirs read,
        // once what's on sale is looked at.)
        app.vn.catalogue.stores_read.clear();
        app.vn.ask.on_sale = false;
        app.vn.catalogue_pending = false;
        app.request_catalogue();
        assert_eq!(app.vn.catalogue.next, None);
        app.vn.ask.on_sale = true;
        app.request_catalogue();
        assert_eq!(app.vn.catalogue.next, Some(("denpa".into(), 0)));
        assert!(app.vn.catalogue_read());
    }

    /// The stores' sales matched to VNDB, for real (the stores a browser
    /// needn't read).
    #[tokio::test]
    #[ignore = "asks the stores and VNDB"]
    async fn store_sales_matched() {
        let http = reqwest::Client::builder()
            .user_agent("Mozilla/5.0 (X11; Linux x86_64) Chrome/141.0 Safari/537.36")
            .build()
            .unwrap();
        for store in [
            "DLsite",
            "Nutaku",
            "Fakku",
            "Sekai Project",
            "Johren",
            "Gyutto",
            "Digiket",
            "Getchu",
            "Game Jolt",
            "MangaGamer",
            "JAST",
            "itch.io",
        ] {
            let got = store_sales(&http, store, Listed::Matched(HashMap::new())).await;
            eprintln!(
                "{store}: {:?}",
                got.as_ref().map(|(f, m)| (f.len(), m.len()))
            );
            assert!(got.is_ok(), "{store}: {got:?}");
        }
    }

    /// On sale: Discover's ask carries the ids found on sale (sorted), only
    /// while it's narrowed to them; a sale's discount found for its card.
    #[test]
    fn on_sale_in_discover() {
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
        let sales: HashMap<u32, (&'static str, prices::Price)> = [
            (2002, ("GOG", prices::Price::of(49, Some(999), Some(95.0)))),
            (
                17,
                ("Steam", prices::Price::of(1619, Some(1799), Some(10.0))),
            ),
        ]
        .into();
        app.vn.sales = Some((Loaded::Ready(sales), Instant::now()));
        assert!(app.vn_ask().sale_ids.is_empty());
        app.vn_action(VnAction::Narrow(Narrow::OnSale));
        assert_eq!(app.vn_ask().sale_ids, [17, 2002]);
        assert_eq!(
            app.vn_sale(2002).map(|(s, p)| (*s, p.off)),
            Some(("GOG", Some(95)))
        );
        app.vn_action(VnAction::Narrow(Narrow::OnSale));
        assert!(!app.vn_ask().on_sale);
    }

    /// A visual novel's post on a download site, on its page with 18+ on
    /// (against stand-in sites): found by its title, in its own box, its
    /// one button downloading it (the game's archive opened with the
    /// post's password, the post's patch put in over it) and setting it
    /// up, kept as the site's; a site that couldn't be asked, said in its
    /// box; with 18+ off, neither.
    #[test]
    fn a_download_sites_post_on_a_page() {
        use crate::mock_http::{Resp, mock, reply};
        use crate::vn::filehosts;
        use serde_json::json;
        let _net = crate::mock_http::mocked();
        let dir = tempfile::tempdir().unwrap();
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap();
        // The game: an archive with a password (bigger than its patch).
        let src = dir.path().join("src");
        std::fs::create_dir_all(src.join("Lamp Street")).unwrap();
        let mut exe = b"MZ".to_vec();
        let mut x: u32 = 18;
        for _ in 0..16384 {
            x = x.wrapping_mul(1664525).wrapping_add(1013904223);
            exe.push((x >> 24) as u8);
        }
        std::fs::write(src.join("Lamp Street/LampStreet.exe"), &exe).unwrap();
        let at = dir.path().join("LampStreet.7z");
        sevenz_rust2::compress_to_path_encrypted(&src, &at, "lamp.example".into()).unwrap();
        let game = std::fs::read(&at).unwrap();
        // Its patch: a zip.
        let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        z.start_file("english.txt", zip::write::SimpleFileOptions::default())
            .unwrap();
        std::io::Write::write_all(&mut z, b"in English").unwrap();
        let patch = z.finish().unwrap().into_inner();
        let page = r#"<html><body><article><div class="entry-content">
            <p>Lamp Street, in English.</p><p>Password: lamp.example</p>
            <p>Patch: <a href="https://pixeldrain.com/u/patch1">Pixeldrain</a></p>
            <p>Game: <a href="https://pixeldrain.com/u/game1">Pixeldrain</a></p>
            </div></article><div class="comments"><a href="https://pixeldrain.com/u/other">theirs</a></div>
            </body></html>"#;
        let base = rt.block_on(mock(move |req| {
            let path = req.target.split('?').next().unwrap_or("").to_owned();
            match path.as_str() {
                // (Its search page: its REST API is closed.)
                "/kimochi.info/" => Resp::html(
                    200,
                    r#"<main><article class="group flex flex-col"><a href="https://kimochi.info/lamp-street/"
                        aria-label="Lamp Street [English]" class="flex flex-col h-full"><h3>Lamp Street [English]</h3>
                        <span class="text-[9px]">Nov 2, 2026</span></a></article></main>"#,
                ),
                "/kimochi.info/lamp-street/" => Resp::html(200, page),
                "/www.ryuugames.com/wp-json/wp/v2/posts" | "/www.ryuugames.com/" => {
                    Resp::html(500, "<html><body>down</body></html>")
                }
                "/pixeldrain.com/api/file/game1/info" => {
                    reply(200, json!({"name": "LampStreet.7z", "size": game.len()}))
                }
                "/pixeldrain.com/api/file/patch1/info" => {
                    reply(200, json!({"name": "LampStreet-English.zip", "size": patch.len()}))
                }
                "/pixeldrain.com/api/file/game1" => Resp::binary(200, game.clone()),
                "/pixeldrain.com/api/file/patch1" => Resp::binary(200, patch.clone()),
                other => panic!("asked {other}"),
            }
        }));
        *free_sites::BASE.lock().unwrap() = Some(base.clone());
        *filehosts::BASE.lock().unwrap() = Some(base);
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                *free_sites::BASE.lock().unwrap() = None;
                *filehosts::BASE.lock().unwrap() = None;
            }
        }
        let _reset = Reset;
        let mut app = App::create(
            rt.handle().clone(),
            dir.path().join("state"),
            crate::app::Waker::new(|| {}, |_| {}),
        );
        // (18+ off: the download sites are looked at all the same.)
        app.settings.adult = false;
        app.vn.free_sites_in_tests = true;
        app.settings.manga_dir = dir.path().join("media").join("Manga");
        let vn = Vn {
            id: 18,
            title: "Lamp Street".into(),
            ..Default::default()
        };
        app.vn.known.insert(18, vn.clone());
        app.vn.details.insert(
            18,
            (Loaded::Ready((vn.clone(), Vec::new())), Instant::now()),
        );
        // (Shiravune's patches: none, not asked.)
        app.vn.patch_moe = Some((Loaded::Ready(Vec::new()), Instant::now()));
        app.page = Page::Vn(VnPage {
            vn,
            origin: Origin::Discover,
        });
        let until = |app: &mut App, done: &dyn Fn(&App) -> bool| {
            let start = Instant::now();
            while !done(app) {
                assert!(start.elapsed() < Duration::from_secs(30), "waited too long");
                app.duties();
                std::thread::sleep(Duration::from_millis(20));
            }
        };
        let asked = |app: &App| {
            FreeSite::ALL.iter().all(|s| {
                matches!(
                    app.vn.free_posts.get(&(*s, 18)),
                    Some((Loaded::Ready(_) | Loaded::Failed(_), _))
                )
            })
        };
        until(&mut app, &asked);
        let boxes = |app: &App| -> Vec<StoreBox> {
            (app.vn_store_boxes(18).into_iter())
                .filter(|b| FreeSite::ALL.iter().any(|s| s.name() == b.store))
                .collect()
        };
        let shown = boxes(&app);
        assert_eq!(
            shown.len(),
            2,
            "{:?}",
            shown.iter().map(|b| b.store).collect::<Vec<_>>()
        );
        let kimochi = &shown[0];
        assert_eq!(kimochi.heading(), "From Kimochi Gaming");
        assert_eq!(kimochi.url, "https://kimochi.info/lamp-street/");
        assert_eq!(kimochi.rows.len(), 1);
        assert_eq!(
            kimochi.rows[0].text,
            "Lamp Street [English] · 2026-11-02 (game)"
        );
        assert_eq!(
            kimochi.rows[0].button.as_deref(),
            Some("↓  Download from Kimochi Gaming")
        );
        let ryuugames = &shown[1];
        assert_eq!(ryuugames.heading(), "From Ryuugames");
        assert!(ryuugames.rows.is_empty());
        assert!(
            (ryuugames.note.as_deref()).is_some_and(|n| n.starts_with("Couldn't check there")),
            "{:?}",
            ryuugames.note
        );
        // One click: downloaded, opened, patched, set up.
        let action = kimochi.rows[0].action.clone().unwrap();
        app.vn_action(action);
        assert!(app.vn.downloads.contains_key(&18));
        until(&mut app, &|app: &App| !app.vn.downloads.contains_key(&18));
        assert_eq!(app.vn.errors.get(&18), None);
        let entry = app.vn.library.find(18).unwrap();
        let got = entry.installed.as_ref().expect("set up");
        assert_eq!(got.store.as_deref(), Some("kimochi:lamp-street"));
        assert_eq!(got.source_name(), "Kimochi Gaming");
        assert_eq!(got.exe.file_name().unwrap(), "LampStreet.exe");
        assert_eq!(std::fs::read(got.dir.join(&got.exe)).unwrap(), exe);
        assert_eq!(
            std::fs::read(got.dir.join("english.txt")).unwrap(),
            b"in English"
        );
        assert!(!entry.folder.join(".downloads").exists());
        // Kept as the site's: its row says so.
        let shown = boxes(&app);
        assert_ne!(
            shown[0].rows[0].button.as_deref(),
            Some("↓  Download from Kimochi Gaming")
        );
        // (18+ on: the same.)
        app.settings.adult = true;
        assert_eq!(boxes(&app).len(), 2);
    }
}
