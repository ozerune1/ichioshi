#!/bin/sh
# Build the Windows app and package it: dist/Ichioshi-windows-x86_64.zip
# (the app's folder, which the in-app updater uses) and the installer,
# dist/Ichioshi-windows-x86_64-setup.exe (installer/: the same folder,
# compressed, with an uninstaller).
# Needs (once): rustup target add x86_64-pc-windows-gnu; cargo install
# cargo-zigbuild; Zig in ~/.local/share/ichioshi-windows; zstd; and GStreamer:
#   scripts/windows/fetch-gstreamer.py ~/.local/share/ichioshi-windows/msys2
set -eu
cd "$(dirname "$0")/../.."
. scripts/release-keys.sh
. scripts/windows/env.sh
cargo zigbuild --release --target x86_64-pc-windows-gnu
# The sign-in window (a store's own sign-in page, in WebView2), and
# WebView2's loader beside it.
cargo zigbuild --release --target x86_64-pc-windows-gnu -p ichioshi-web
loader=$(find target/x86_64-pc-windows-gnu/release/build -path '*webview2-com-sys*/out/x64/WebView2Loader.dll' | head -n1)
[ -n "$loader" ] || { echo "no WebView2Loader.dll was built" >&2; exit 1; }
# yt-dlp, for trailers.
sh scripts/fetch-yt-dlp.sh yt-dlp.exe target/x86_64-pc-windows-gnu/release/ichioshi-yt-dlp.exe
python3 scripts/windows/package.py target/x86_64-pc-windows-gnu/release/ichioshi.exe \
    "$TOOLS/msys2/ucrt64" dist target/x86_64-pc-windows-gnu/release/ichioshi-web.exe "$loader" \
    target/x86_64-pc-windows-gnu/release/ichioshi-yt-dlp.exe

# The installer: setup.exe carries the app's folder with the uninstaller
# put in it (a tar, compressed with zstd).
out=target/x86_64-pc-windows-gnu/release
cargo zigbuild --release --target x86_64-pc-windows-gnu -p ichioshi-setup --bin uninstall
tar --sort=name --owner=0 --group=0 --numeric-owner -cf - -C dist/Ichioshi . \
    -C "$PWD/$out" --transform 's|^uninstall.exe$|./Uninstall Ichioshi.exe|' uninstall.exe |
    zstd -19 --long=27 -T0 -q -f -o "$out/ichioshi-payload.tar.zst"
ICHIOSHI_SETUP_PAYLOAD="$PWD/$out/ichioshi-payload.tar.zst" \
    cargo zigbuild --release --target x86_64-pc-windows-gnu -p ichioshi-setup --bin setup
cp "$out/setup.exe" dist/Ichioshi-windows-x86_64-setup.exe
ls -la dist/Ichioshi-windows-x86_64.zip dist/Ichioshi-windows-x86_64-setup.exe
