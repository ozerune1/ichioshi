#!/bin/sh
# The Android SDK's parts the phone app is built with, added to the SDK on
# GitHub's runners ($ANDROID_HOME): platform 37, build-tools 36 and the NDK
# (this one, or the runner's newest if it's gone). NDK_HOME set for the
# steps after.
set -eu
sdk=${ANDROID_HOME:?no ANDROID_HOME}
sm="$sdk/cmdline-tools/latest/bin/sdkmanager"
[ -x "$sm" ] || sm=$(ls "$sdk"/cmdline-tools/*/bin/sdkmanager | sort -V | tail -n1)
yes | "$sm" --licenses >/dev/null 2>&1 || true
"$sm" --install "platforms;android-37.0" "build-tools;36.0.0" >/dev/null
ndk=30.0.16248370
if "$sm" --install "ndk;$ndk" >/dev/null 2>&1 && [ -d "$sdk/ndk/$ndk" ]; then
    home="$sdk/ndk/$ndk"
else
    home=${ANDROID_NDK_LATEST_HOME:?no NDK}
    echo "::warning::NDK $ndk couldn't be installed: using $home"
fi
echo "NDK: $home"
if [ -n "${GITHUB_ENV:-}" ]; then
    echo "NDK_HOME=$home" >> "$GITHUB_ENV"
    echo "ANDROID_NDK_HOME=$home" >> "$GITHUB_ENV"
fi
