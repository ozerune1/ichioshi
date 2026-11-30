#!/bin/sh
# Build the phone app (mobile/: the core with a web UI, through Tauri) for
# Android: dist/Ichioshi-android.apk, for ARM phones, signed with this
# computer's key (~/.local/share/ichioshi-android, made on the first run,
# with a password of its own in keystore.properties beside it), so each
# build installs over the last.
# TARGETS="aarch64 x86_64" also builds for emulators.
# Needs: the Android SDK in ~/.local/share/android-sdk, the NDK, a JDK 17+,
# Node and npm.
set -eu
cd "$(dirname "$0")/../.."
. scripts/release-keys.sh
mkdir -p dist
cd mobile
export ANDROID_HOME="${ANDROID_HOME:-$HOME/.local/share/android-sdk}"
export NDK_HOME="${NDK_HOME:-/opt/android-ndk}"
export JAVA_HOME="${JAVA_HOME:-$(dirname "$(dirname "$(readlink -f "$(command -v java)")")")}"
[ -d node_modules ] || npm install --no-audit --no-fund
KEY="$HOME/.local/share/ichioshi-android/ichioshi.keystore"
if [ ! -f "$KEY" ]; then
    mkdir -p "$(dirname "$KEY")"
    PASS=$(head -c 24 /dev/urandom | base64 | tr -d '/+=')
    (umask 077 && printf 'password=%s\n' "$PASS" > "$(dirname "$KEY")/keystore.properties")
    (umask 077 && "$JAVA_HOME/bin/keytool" -genkeypair -keystore "$KEY" -alias ichioshi \
        -keyalg RSA -keysize 2048 -validity 10000 -storepass "$PASS" -keypass "$PASS" \
        -dname "CN=Ichioshi" >/dev/null)
fi
# Goldberg's Steam library (gbe_fork, LGPL-3.0), for Steam games on the
# phone: its Windows build comes as a 7z packed with BCJ2, which the
# phone's 7z reader can't unpack, so its two DLLs are unpacked here (with
# its license) into the app's assets. Needs 7z (p7zip) and curl.
GBE_TAG=release-2026_09_27
GBE_DIR=src-tauri/gen/android/app/src/main/assets/goldberg
if [ ! -f "$GBE_DIR/$GBE_TAG" ]; then
    gbe=$(mktemp -d)
    curl -sSfL -o "$gbe/gbe.7z" "https://github.com/Detanup01/gbe_fork/releases/download/$GBE_TAG/emu-win-release-vs22.7z"
    7z e -y -o"$gbe" "$gbe/gbe.7z" release/regular/x86/steam_api.dll release/regular/x64/steam_api64.dll >/dev/null
    curl -sSfL -o "$gbe/LICENSE" "https://raw.githubusercontent.com/Detanup01/gbe_fork/$GBE_TAG/LICENSE"
    rm -rf "$GBE_DIR"
    mkdir -p "$GBE_DIR"
    cp "$gbe/steam_api.dll" "$gbe/steam_api64.dll" "$gbe/LICENSE" "$GBE_DIR/"
    printf 'Goldberg Steam Emulator (gbe_fork), %s, LGPL-3.0: its source is at https://github.com/Detanup01/gbe_fork\n' "$GBE_TAG" > "$GBE_DIR/$GBE_TAG"
    rm -rf "$gbe"
fi
# Ichioshi's exec shim for the game runtime (programs in the app's data
# started through the system's linker): built for ARM phones.
mkdir -p src-tauri/gen/android/app/src/main/jniLibs/arm64-v8a
"$NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin/aarch64-linux-android30-clang" -shared -fPIC -O2 \
    -Wl,-z,max-page-size=16384 -o src-tauri/gen/android/app/src/main/jniLibs/arm64-v8a/libichioshi_exec.so \
    android-native/exec_shim.c -ldl
# shellcheck disable=SC2086
npx tauri android build --apk --target ${TARGETS:-aarch64}
cp src-tauri/gen/android/app/build/outputs/apk/universal/release/app-universal-release.apk \
    ../dist/Ichioshi-android.apk
ls -la ../dist/Ichioshi-android.apk
