#!/bin/sh
# Zig (the C compiler and linker of the Linux and Windows builds, and of the
# phone's Steam sign-in helper), where the build scripts look for it:
# $ICHIOSHI_WINDOWS_TOOLS/zig-x86_64-linux-0.15.2 (by default
# ~/.local/share/ichioshi-windows). Checked against its SHA-256.
set -eu
version=0.15.2
sha256=02aa270f183da276e5b5920b1dac44a63f1a49e55050ebde3aecc9eb82f93239
tools=${ICHIOSHI_WINDOWS_TOOLS:-$HOME/.local/share/ichioshi-windows}
dir="$tools/zig-x86_64-linux-$version"
if [ ! -x "$dir/zig" ]; then
    mkdir -p "$tools"
    tmp=$(mktemp -d)
    curl -fsSL --retry 5 -o "$tmp/zig.tar.xz" "https://ziglang.org/download/$version/zig-x86_64-linux-$version.tar.xz"
    echo "$sha256  $tmp/zig.tar.xz" | sha256sum -c - >/dev/null
    tar -C "$tools" -xJf "$tmp/zig.tar.xz"
    rm -r "$tmp"
fi
"$dir/zig" version
[ -z "${GITHUB_PATH:-}" ] || echo "$dir" >> "$GITHUB_PATH"
