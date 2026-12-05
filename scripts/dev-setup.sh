#!/bin/sh
# What building and testing Ichioshi needs, on Ubuntu or Debian (GitHub's
# runners, Claude Code's cloud sessions): the system's development files
# (GStreamer, libass, WebKitGTK for the sign-in window, libudev for
# controllers), what tests use
# (GStreamer's plugins, ffmpeg, Vulkan in software for GPU tests), and the
# phone app's npm packages. Safe to run again.
#   scripts/dev-setup.sh            all of it
#   scripts/dev-setup.sh --no-npm   not the phone app's packages
set -eu
cd "$(dirname "$0")/.."
sudo=""
[ "$(id -u)" = 0 ] || sudo="sudo"
packages="build-essential pkg-config cmake clang curl unzip xz-utils zstd libarchive-tools python3
    libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev
    gstreamer1.0-plugins-base gstreamer1.0-plugins-good gstreamer1.0-plugins-bad gstreamer1.0-libav
    libass-dev libwebkit2gtk-4.1-dev libsoup-3.0-dev glib-networking
    libxkbcommon-dev libwayland-dev libdbus-1-dev libudev-dev
    ffmpeg libvulkan1 mesa-vulkan-drivers"
missing=""
for p in $packages; do
    dpkg-query -W -f='${Status}' "$p" 2>/dev/null | grep -q 'install ok installed' || missing="$missing $p"
done
if [ -n "$missing" ]; then
    echo "installing:$missing"
    # (A mirror that stops answering: given up on after 30 s and tried
    # again. A machine's apt that stalls for good (GitHub's, now and then:
    # a minute on one, forever on the next): each try given 4 minutes,
    # three tries, what a stopped one left half-done set right between.)
    net="-o Acquire::http::Timeout=30 -o Acquire::https::Timeout=30 -o Acquire::Retries=3"
    tries() {
        for n in 1 2 3; do
            # shellcheck disable=SC2086
            timeout 240 "$@" && return 0
            echo "apt stalled or failed (try $n of 3): trying again" >&2
            $sudo dpkg --configure -a >/dev/null 2>&1 || true
        done
        return 1
    }
    # shellcheck disable=SC2086
    tries $sudo apt-get $net update -q
    # shellcheck disable=SC2086
    tries $sudo env DEBIAN_FRONTEND=noninteractive apt-get $net install -y -q --no-install-recommends $missing
fi
if [ "${1:-}" != "--no-npm" ] && [ ! -d mobile/node_modules ]; then
    (cd mobile && npm ci --no-audit --no-fund)
fi
echo "ready: cargo test, cargo clippy --all-targets, npm --prefix mobile run check"
