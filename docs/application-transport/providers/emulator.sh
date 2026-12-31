#!/bin/bash
# Use a fresh AVD and a private adb server, never a connected phone.
set -eu
cd "$(dirname "$0")"
export ANDROID_HOME="${ANDROID_HOME:?set Android SDK path}"
export PATH="$ANDROID_HOME/platform-tools:$ANDROID_HOME/emulator:$ANDROID_HOME/cmdline-tools/latest/bin:$PATH"
work=$(mktemp -d "$PWD/target/avd.XXXXXX")
export ANDROID_USER_HOME="$work" ANDROID_AVD_HOME="$work/avd" ANDROID_ADB_SERVER_PORT=5068
mkdir "$ANDROID_AVD_HOME"
trap 'if [[ -n "${pid:-}" ]]; then kill "$pid" 2>/dev/null || true; wait "$pid" || true; adb -P 5068 kill-server; fi; rm -rf "$work"' EXIT
echo no | avdmanager create avd -n provider -k 'system-images;android-35;default;x86_64'
adb -P 5068 start-server
emulator -avd provider -port 5680 -no-window -no-audio -no-snapshot -gpu swiftshader_indirect -no-boot-anim -cores 2 >target/emulator.log 2>&1 &
pid=$!
device=(adb -P 5068 -s emulator-5680)
timeout 90 "${device[@]}" wait-for-device
kill -0 "$pid"
[[ $("${device[@]}" emu avd name | head -1 | tr -d '\r') == provider ]]
if [[ ${1:-} == counter ]]; then source android/probe.sh; exit; fi
for mode in aws rust aws,rust tests; do
    "${device[@]}" push "target/x86_64-linux-android/$mode-probe" /data/local/tmp/probe
    "${device[@]}" shell 'chmod 700 /data/local/tmp/probe && /data/local/tmp/probe'
    echo "$mode passed"
done
