# Ichioshi: working on it

Ichioshi is an app for anime, manga, novels and visual novels: it finds and
downloads them, keeps a library, tracks them on AniList, MyAnimeList and
VNDB, plays and reads them, and holds watch parties. Desktop (Linux, Windows,
macOS) and Android. Licence GPL-3.0.

## Layout

- `src/`: the core (`App`, `Action`, `Msg`, `perform`; `src/app/*_ui.rs`),
  free of any GUI, plus its parts (`src/vn/`, `src/ddl/`, `mkv.rs`,
  `subs.rs` (libass), `gst_video.rs`, …).
- `src/app/gui/`: the desktop GUI, iced 0.14 (`--features gui`, on by
  default). The player: GStreamer through iced_video_player, subtitles drawn
  by libass into a GPU texture (`subs_overlay.rs`).
- Themes: `src/look.rs` lists them (names, colours) for both apps. Drawn on
  the desktop by `src/app/gui/{look,paint,backdrop,skin,tiles}.rs`, on the
  phone by `mobile/src/themes.css`; the video player by
  `src/app/gui/player_skin.rs` and, on Android, `PlayerTheme.kt` and
  `PlayerShapes.kt`. "Studio", the default, must look exactly
  as it would without them. After changing one, remake the phone picker's
  pictures: `scripts/theme-pictures.mjs`.
- `src/app/bridge/`: the core as JSON views and commands, for the phone app.
- `mobile/`: the phone app, Tauri 2 + Svelte (`mobile/src`); its Android
  project `mobile/src-tauri/gen/android` (Kotlin: the libmpv player, the
  Windows-game runtime derived from GameNative/Winlator, Steam on the phone).
- `installer/`: the Windows installer. `web/`: the sign-in window
  (a store's own sign-in page, WebKitGTK/WebView2).
- `scripts/`: builds per system (`linux/`, `windows/`, `android/`, `macos/`),
  `bump-version.sh`, `dev-setup.sh`, `ci/`.

Commit messages are detailed and say why: `git log` is the project's memory.

## Building and testing

`scripts/dev-setup.sh` installs what's needed on Ubuntu/Debian (it's what CI
runs; in cloud sessions the SessionStart hook runs it). Then:

- `cargo fmt --all`, `cargo clippy --all-targets` (no new warnings),
  `cargo test -p ichioshi -p ichioshi-setup`
- `npm --prefix mobile run check` (svelte-check) after `npm --prefix mobile ci`
- Tests that need GStreamer, ffmpeg or the network are `#[ignore]`d:
  `cargo test <name> -- --ignored`. GPU tests:
  `ICED_TEST_BACKEND=wgpu WGPU_BACKEND=vulkan cargo test <name>`.
- Android, Windows and macOS builds need toolchains a cloud session doesn't
  have: CI (`.github/workflows/ci.yml`) builds the Android app and runs its
  Kotlin unit tests on every push. Read CI's results with the REST API
  (`gh api repos/ozerune1/ichioshi/actions/runs?branch=<branch>`; `gh pr`
  and other GraphQL commands are refused in cloud sessions).

## Releasing

Everything is built and published by GitHub Actions
(`.github/workflows/release.yml`); no one's computer is needed.

1. `scripts/bump-version.sh X.Y.Z` (5 files; Android's versionCode follows).
2. Write `.github/release-notes/X.Y.Z.md` (for users: what's new, what's
   fixed, in plain words; see the earlier releases on GitHub).
3. Commit and get it onto `main` (push, or a pull request merged). The
   release workflow builds Linux (tar.gz, deb, rpm, Arch), Windows (zip,
   setup.exe), Android (APK, signed with the app's key from secrets), checks
   them, creates tag `vX.Y.Z` and the release; the Mac build is added when
   it's done (GitHub's Macs are scarce: re-run failed jobs if cancelled).

The in-app updater picks release assets by exact name and tags by `vX.Y.Z`:
don't rename either. Release only committed, tested work.

## Rules (from the project's owner)

- Commit each finished change, with a message that says what and why.
- Publish without asking once a change is ready and tested, but don't
  outpace the owner's testing: while they're testing a release, fold further
  non-urgent fixes into the one that answers their next report.
- No real show, film, manga or game names in code, tests or commit messages:
  use made-up titles ("Lamp Street", "Night Tide").
- Secrets: never print, log or commit API keys, tokens or the signing key;
  check their presence only as true/false. Built-in API clients come from the
  repository's secrets. Passwords are never stored (sessions and tokens only).
- The phone runtime may use GameNative's GPL code, never its closed-source
  parts (e.g. its native Steam bridge).
- Test builds with debug hooks (marked `TEMP-PHONE-TEST`) are never committed
  or released.
- Downloading or running Wine/Proton builds on someone's computer needs their
  explicit OK.
