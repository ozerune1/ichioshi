<p align="center"><img src="assets/icon/png/ichioshi-128.png" width="96" alt=""></p>

<h1 align="center">Ichioshi</h1>

<p align="center"><i>イチオシ — "top pick"</i><br>
Anime, manga, novels and visual novels in one app: it finds the best release,
downloads just what you want, keeps your library, tracks it on AniList,
MyAnimeList and VNDB, and plays or reads it.<br>
For Windows, macOS, Linux and Android.</p>

<p align="center"><a href="../../releases/latest"><b>Download</b></a></p>

## What it does

Switch between **Anime**, **Manga**, **Novels** and **VNs** at the top of the
sidebar (on a phone, tap the page's title). Each has its own Library,
Discover and Search; Downloads, Settings and the watch party are shared.

### Anime

- **Finds the best release.** For each show, Ichioshi uses what
  [SeaDex](https://releases.moe) rates best. For shows SeaDex doesn't cover
  (most of the current season), it ranks Nyaa's releases by the
  [TRaSH Guides](https://trash-guides.info) release-group tiers.
- **Downloads only what you pick:** single episodes or a whole series.
  - **BitTorrent** is built in. It **never seeds**: uploading is switched
    off entirely (the one exception is a watch party, below). On Linux it
    can be tied to your VPN's connection, with port forwarding for PIA and
    ProtonVPN.
  - **Debrid services:** Real-Debrid, AllDebrid, Premiumize, TorBox and
    Debrid-Link.
  - **Usenet:** your own providers, with NZBs from AnimeTosho and TsukiHime.
  - **Direct downloads**, with torrents off or as a fallback: ReAnime's
    original files, then AniZone and ani.pm.
- **Streams what you haven't saved.** An episode that's out but not
  downloaded plays straight from the direct-download sites, or free from
  official services (Pluto TV, Tubi, TVer and Niconico's free anime episodes
  in Japan, Bilibili TV where it's shown, and studios' YouTube channels;
  never anything under DRM), with your progress and lists kept as for saved
  ones.
- **Keeps a library.** Each series gets a folder, with every episode
  listed, including ones you don't have yet. Set audio and subtitle
  languages (for all series or per series), remux copies that keep only
  the tracks you choose, mark episodes watched yourself, and build
  playlists.
- **Plays it.** The player draws subtitles with libass (on the desktop, on
  the GPU, as mpv does), skips openings and endings (from the file's
  chapters, or [AniSkip](https://aniskip.com)), moves on to the next
  episode, remembers where you stopped, changes speed and does picture in
  picture.
- **Discovers.** Trending and seasonal anime, narrowed by type, genre, tag
  and your lists; an airing calendar to play, stream and download from; each
  episode's discussion threads; and what AniList's users recommend.

### Manga

- **Reads chapters online** from MangaDex, with the publishers' own free
  chapters (MANGA Plus, WEBTOON's Originals, VIZ, Kodansha, Omoi, Manta,
  Tappytoon, Manga UP!), Weeb Central, MangaPill and Mangadot filling its
  gaps (official translations first), so no chapter is skipped. If you read
  Japanese, the Japanese publishers' free episodes too (Shonen Jump+, Tonari
  no Young Jump, Comic Days, Sunday Webry and the other GigaViewer sites;
  KadoComi; Manga UP! Japan; Zebrack).
- **Saves volumes and chapters** as .cbz files: each volume from the best
  torrent that has it (the publisher's digital release first), the rest
  from the sites. Your own .cbz and .zip files work too.
- **The reader:** a page at a time, two side by side, or down the page;
  right to left for manga, down the page for manhwa and manhua. Each
  manga remembers how you read it.

### Novels

- **Light novels and web novels:** their e-book volumes from torrents, or
  your own files (EPUB, PDF, MOBI, AZW3, FB2…); web novels chapter by
  chapter from Novel Phoenix and Kakuyomu, and novels old enough to be in
  the public domain from Standard Ebooks and Project Gutenberg, saved as
  small EPUBs to read offline.
- **Reads EPUBs in the app,** in a serif made for reading, at the size you
  choose, with the book's pictures, and opens where you left off.

### Visual novels

- **Discover and Search** from [VNDB](https://vndb.org): by language,
  length, rating, tags, platforms and more, with what's on sale at Steam
  or GOG. A visual novel's page lists where it's sold, with prices.
- **Your VNDB list:** Playing, Finished, Stalled, Dropped and Wishlist, and
  your votes.
- **The games you own,** from every store you sign in to: Steam, GOG, JAST,
  itch.io, MangaGamer, Johren, DLsite and Denpasoft. Ichioshi downloads
  and sets them up itself, puts in their patches and DLC (whichever store
  the game came from), and keeps playtime. A game from anywhere else can
  be added from a file.
- **Plays them.**
  - **Windows:** games start directly. Old Japanese games can get their
    own locale through Locale Remulator, without changing Windows'.
  - **Linux:** Windows games run through Wine or Proton, your own or one
    Ichioshi downloads (Proton-GE, Proton-CachyOS, Kron4ek's Wine), per
    game if you like.
  - **Android (experimental):** Ichioshi's own runtime for Windows games,
    built from GameNative's and Winlator's (Proton for ARM, FEX, DXVK and
    the right graphics driver for your phone), downloaded the first time
    you play. Steam games run through Steam's own Windows client, so their
    DRM, playtime and cloud saves are Steam's.
- **Saves follow you:** GOG games' saves sync with GOG's cloud before a
  game starts and after it closes, including games GOG doesn't sync itself
  (through [Ludusavi](https://github.com/mtkennerly/ludusavi)'s manifest).
  The other stores' games (JAST, itch.io, MangaGamer, Johren, DLsite,
  Denpasoft, a file) sync through your own Google Drive, in its hidden app
  folder, once you sign in to Google under Settings › Other devices. When
  two devices both played, the newer saves win and the other device's are
  kept aside; the first time, Ichioshi asks which to keep.
- **Stores you sign in to on their own page** (MangaGamer, Johren, DLsite,
  Denpasoft, and Steam on a computer) open in Ichioshi's sign-in window, so
  you sign in as you would in a browser. Ichioshi keeps that session, never
  your password.

### Everywhere

- **Tracks it.** AniList and MyAnimeList sign in with one button; status,
  score, progress, and start and finish dates update as you watch and read.
  VNDB signs in with a token of yours. Your notes on a title are written on
  its page and kept on your lists.
- **Watches and reads together.** Start a watch party and give friends its
  4-character code. Everyone waits in the same room: chat, see who's there,
  and see what's up next. Members ask for episodes, the host adds them to
  the queue, and everyone sees who has what, so they can download it
  beforehand (automatically, if they like). An episode starts for everyone
  once they all have it, and their players follow the host's: play, pause,
  seek and speed. Only the host controls playback; a member's pause button
  asks the host. Manga and novels work the same way, everyone's reader
  going where the host is.
  - Members connect over [iroh](https://iroh.computer), through its public
    relays when a direct connection isn't possible. Only the party's own
    small messages (the chat's too) go that way, never video. The chat
    isn't saved: it's gone once the party's over.
  - A member whose only way to download is BitTorrent can get the episode
    from members who already have it. This is the one time Ichioshi seeds:
    only to that member, on a port of its own that nothing announces, and
    only until they have it. From outside your network, it needs your
    router to allow a port mapping (UPnP, NAT-PMP or PCP); otherwise the
    member downloads it as usual.
  - Nothing to set up: no server of your own. The host is found by its
    code through iroh's public lookup, which says only which relay it's
    on, never its IP address.
- **Looks how you like.** 21 dark themes (Settings › Theme, or More › Theme
  on a phone), from plain to frosted glass, a velvet theatre, neon tubes,
  bookshelves or a console's big tiles: other letters, shapes, frames and
  backgrounds, with everything where it was.
- **Works with your server.** Jellyfin: stream your library, or save
  episodes to watch offline. Sonarr and Radarr: manage series and films,
  with split cours mapped right. You can also upload to Google Drive.
- **18+, only if you want it.** Off unless you turn on Show 18+. Adult
  titles are then in search and Discover, with their own sources. They
  stay on this device, off your servers, and off your AniList and
  MyAnimeList lists unless you choose otherwise.
- **Downloads keep going on a phone** while you use other apps, with a
  notification.
- **Updates itself.** When a new release comes out, Ichioshi offers it
  (Settings › Updates, or More › Updates on a phone), checks the download
  against the SHA-256 GitHub gives for it, and installs it:
  - installed from a Linux package, through your package manager (it asks
    for your password);
  - otherwise on the desktop, it restarts as the new version;
  - on Android, the system's installer asks first. The first time,
    Android also asks you to allow Ichioshi to install apps.

## Download

From the [releases page](../../releases/latest):

| System | File | Notes |
|---|---|---|
| **Windows** 10 and 11 | `Ichioshi-windows-x86_64-setup.exe` | Installs just for you (no administrator needed). It isn't signed, so SmartScreen may warn you: choose More info › Run anyway. |
| **macOS** 11 or later, Apple Silicon and Intel | `Ichioshi-macos-universal.dmg` | Drag Ichioshi to Applications. It isn't signed with an Apple Developer ID, so the first time, go to System Settings › Privacy & Security and choose Open Anyway. |
| **Debian 12, Ubuntu 22.04** and later | `Ichioshi-linux-x86_64.deb` | `sudo apt install ./Ichioshi-linux-x86_64.deb` |
| **Fedora** | `Ichioshi-linux-x86_64.rpm` | `sudo dnf install ./Ichioshi-linux-x86_64.rpm` |
| **Arch** | `Ichioshi-linux-x86_64.pkg.tar.zst` | `sudo pacman -U Ichioshi-linux-x86_64.pkg.tar.zst` |
| **Android** 11 or later, 64-bit ARM | `Ichioshi-android-arm64.apk` | Almost every phone from the last several years. Your library goes in an `Ichioshi` folder of its own (Anime, Manga, Novels, Visual novels), kept out of your gallery; Ichioshi asks for All files access to make it, and until you allow it, the library stays in `Download/Ichioshi`. |

The Linux packages install what Ichioshi needs (GStreamer and libass). On
Fedora, HEVC video (most anime releases) needs RPM Fusion's codecs: enable
RPM Fusion, then run `sudo dnf swap ffmpeg-free ffmpeg --allowerasing`.

`Ichioshi-windows-x86_64.zip`, `Ichioshi-linux-x86_64.tar.gz` and
`Ichioshi-macos-universal.tar.gz` are the same apps without an installer.
The Linux one needs glibc 2.35 or later, GStreamer 1.20 or later and
libass; signing in to stores on their own page also needs WebKitGTK 4.1:

```sh
# Debian, Ubuntu
sudo apt install gstreamer1.0-plugins-base gstreamer1.0-plugins-good \
    gstreamer1.0-plugins-bad gstreamer1.0-libav libass9 libwebkit2gtk-4.1-0
# Fedora (with RPM Fusion's codecs for H.264 and HEVC)
sudo dnf install gstreamer1-plugins-base gstreamer1-plugins-good \
    gstreamer1-plugins-bad-free gstreamer1-plugin-libav libass webkit2gtk4.1
# Arch
sudo pacman -S gst-plugins-base gst-plugins-good gst-plugins-bad gst-libav \
    libass webkit2gtk-4.1
```

Extract it and run `./ichioshi`, or `./install.sh` to add it to your app
menu. On the desktop, `ichioshi --update` updates without opening the
window, and `ichioshi --version` says which version you have.

## Building

The desktop app is Rust, with an [iced](https://iced.rs) interface; video
plays through GStreamer, with subtitles drawn by libass. The phone app
(`mobile/`) uses the same core, with a Svelte interface through
[Tauri](https://tauri.app), and plays video with libmpv.

On Ubuntu or Debian, `scripts/dev-setup.sh` installs what's needed. Then:

```sh
cargo run --release                 # the desktop app
cargo test -p ichioshi -p ichioshi-setup
npm --prefix mobile ci && npm --prefix mobile run check   # the phone app's UI
```

Tests that need GStreamer, ffmpeg or the network are `#[ignore]`d:
`cargo test <name> -- --ignored` runs one.

Releases are built and published by GitHub Actions
(`.github/workflows/release.yml`) whenever the version changes on `main`:
`scripts/bump-version.sh X.Y.Z`, then notes in
`.github/release-notes/X.Y.Z.md`. CI (`.github/workflows/ci.yml`) builds
and tests every push, the Android app included. The scripts it runs can
also be run by hand:

| Script | Makes | Needs |
|---|---|---|
| `scripts/linux/build.sh` | the Linux downloads | cargo-zigbuild and Zig |
| `scripts/windows/build.sh` | the Windows downloads, cross-compiled from Linux | cargo-zigbuild, Zig, MSYS2's GStreamer |
| `scripts/macos/build.sh` | the Mac downloads | a Mac, with GStreamer's runtime and development packages (GStreamer.framework) |
| `scripts/android/build.sh` | the APK | the Android SDK and NDK, a JDK, Node |

The release builds carry Ichioshi's own AniList and MyAnimeList API
clients, so signing in is one button; they come from the repository's
secrets (see `scripts/release-keys.sh`). A build without them asks for
your own client: make one on AniList or MyAnimeList, with the redirect URL
Settings shows.

## Thanks

- Release picks: [SeaDex](https://releases.moe). Release-group tiers:
  [TRaSH Guides](https://trash-guides.info).
- Details: [AniList](https://anilist.co), [Kitsu](https://kitsu.app),
  [MangaDex](https://mangadex.org) and [VNDB](https://vndb.org). Episode
  mapping for Sonarr: [Fribb's anime-lists](https://github.com/Fribb/anime-lists).
  Opening and ending times: [AniSkip](https://aniskip.com). Where games
  keep their saves: [Ludusavi](https://github.com/mtkennerly/ludusavi)'s
  manifest, from [PCGamingWiki](https://www.pcgamingwiki.com).
- Built on [librqbit](https://github.com/ikatson/rqbit),
  [GStreamer](https://gstreamer.freedesktop.org),
  [libass](https://github.com/libass/libass), [mpv](https://mpv.io) and
  [iroh](https://iroh.computer).
- The phone's game runtime comes from
  [GameNative](https://github.com/utkarshdalal/GameNative) and
  [Winlator](https://github.com/brunodev85/winlator), with Wine and Proton,
  [FEX](https://fex-emu.com), [DXVK](https://github.com/doitsujin/dxvk) and
  Mesa's Turnip driver. Old Japanese games on Windows:
  [Locale Remulator](https://github.com/InWILL/Locale_Remulator).
- Icons: [Lucide](https://lucide.dev). Font: [Inter](https://rsms.me/inter).

## Licence

GPL-3.0 (see [LICENSE](LICENSE)), as the game runtime it includes is.

Ichioshi isn't affiliated with SeaDex, AniList, MyAnimeList, VNDB, Nyaa,
or any of the sites, stores or services it works with. It doesn't host
anything. What you download, and from where, is up to you and the laws
where you live.
