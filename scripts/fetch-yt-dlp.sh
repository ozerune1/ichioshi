#!/bin/sh
# yt-dlp's own standalone build (The Unlicense), shipped inside Ichioshi
# beside its program as ichioshi-yt-dlp (a name of its own: a yt-dlp the
# user installed is never in its way). It gets anime trailers for the
# app's player; the app keeps it up to date itself.
#   scripts/fetch-yt-dlp.sh <build> <out file>
# <build>: yt-dlp_linux, yt-dlp.exe, yt-dlp_macos (a release asset's name).
# Checked against the release's SHA2-256SUMS.
set -eu
build=${1:?usage: scripts/fetch-yt-dlp.sh <build> <out file>}
out=${2:?usage: scripts/fetch-yt-dlp.sh <build> <out file>}
base=${YT_DLP_RELEASE:-https://github.com/yt-dlp/yt-dlp/releases/latest/download}
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
get() {
    curl -fsSL --retry 4 --retry-delay 5 --retry-all-errors -o "$2" "$base/$1"
}
get SHA2-256SUMS "$tmp/sums"
get "$build" "$tmp/$build"
want=$(awk -v f="$build" '$2 == f || $2 == "*" f { print tolower($1) }' "$tmp/sums")
[ -n "$want" ] || { echo "yt-dlp's release doesn't list $build" >&2; exit 1; }
if command -v sha256sum >/dev/null; then
    got=$(sha256sum "$tmp/$build" | cut -d' ' -f1)
else
    got=$(shasum -a 256 "$tmp/$build" | cut -d' ' -f1)
fi
[ "$got" = "$want" ] || { echo "$build doesn't match yt-dlp's checksum" >&2; exit 1; }
mkdir -p "$(dirname "$out")"
cp "$tmp/$build" "$out"
chmod 755 "$out"
echo "yt-dlp: $build -> $out"
