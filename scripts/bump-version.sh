#!/bin/sh
# Set the app's version everywhere it's written:
#   scripts/bump-version.sh 0.5.62
# Cargo.toml and Cargo.lock (ichioshi, ichioshi-mobile), the phone app's
# mobile/src-tauri/Cargo.toml, tauri.conf.json (its versionName, and
# versionCode: 0.5.62 -> 5062) and mobile/package.json. The installer and
# the sign-in window (installer/, web/) keep their own.
#
# Merged into main, a new version is released by .github/workflows/release.yml.
set -eu
cd "$(dirname "$0")/.."
new=${1:?usage: scripts/bump-version.sh X.Y.Z}
echo "$new" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+$' || {
    echo "not a version (X.Y.Z): $new" >&2
    exit 1
}
old=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n1)
if [ "$old" = "$new" ]; then
    echo "already $new"
    exit 0
fi
# (The first version line of each: the package's own. -i edits each file
# apart.)
sed -i "0,/^version = \"$old\"\$/s//version = \"$new\"/" Cargo.toml mobile/src-tauri/Cargo.toml
sed -i "0,/\"version\": \"$old\"/s//\"version\": \"$new\"/" mobile/src-tauri/tauri.conf.json mobile/package.json
# Cargo.lock: the packages named ichioshi* at the old version.
awk -v old="$old" -v new="$new" '
    /^name = "ichioshi/ { pkg = 1; print; next }
    pkg && $0 == "version = \"" old "\"" { print "version = \"" new "\""; pkg = 0; next }
    { pkg = 0; print }
' Cargo.lock > Cargo.lock.new && mv Cargo.lock.new Cargo.lock
for f in Cargo.toml mobile/src-tauri/Cargo.toml mobile/src-tauri/tauri.conf.json mobile/package.json; do
    grep -q "$new" "$f" || {
        echo "$f wasn't changed: look at it" >&2
        exit 1
    }
done
[ "$(grep -c "^version = \"$new\"" Cargo.lock)" -ge 2 ] || {
    echo "Cargo.lock wasn't changed: look at it" >&2
    exit 1
}
echo "$old -> $new"
