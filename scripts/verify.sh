#!/usr/bin/env bash
# Build the app, run it in a simulator/emulator, and capture screenshots + metrics.
#
#   scripts/verify.sh ios|android [--no-build]
#
# Output: verify/<short-sha>/<platform>/  (PNG per tab x appearance, metrics.json, build.log)
# Env:
#   IOS_DEVICE     simulator name            (default: "iPhone 18 Pro")
#   ANDROID_AVD    AVD started if no device  (default: hackstem-api35)
#   ANDROID_REMOTE SSH host running redroid on 127.0.0.1:5555 (e.g. "oracle")
#   ANDROID_SERIAL adb serial when using ANDROID_REMOTE (default: 127.0.0.1:5555)
#   SETTLE_SECONDS wait after each launch/navigation (default: 3)
set -euo pipefail

PLATFORM="${1:-}"
NO_BUILD="${2:-}"
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
APP_DIR="$ROOT/crates/app"
BUNDLE_ID="org.hackstem.fieldsafety"
SCHEME="fieldsafety://open"
TABS="decision windows assistant alerts"
SETTLE="${SETTLE_SECONDS:-3}"

SHA="$(git -C "$ROOT" rev-parse --short HEAD)"
if [ -n "$(git -C "$ROOT" status --porcelain -- crates)" ]; then SHA="$SHA-dirty"; fi
OUT="$ROOT/verify/$SHA/$PLATFORM"
BUILD_DIR="$ROOT/.nsh/verify-$PLATFORM"

die() { echo "verify: $*" >&2; exit 1; }
now_ms() { python3 -c 'import time; print(int(time.time()*1000))'; }

[ "$PLATFORM" = ios ] || [ "$PLATFORM" = android ] || die "usage: scripts/verify.sh ios|android [--no-build]"
command -v nsh >/dev/null || die "nsh not on PATH (curl -fsSL https://nsh.dev/install.sh | NSH_VERSION=v0.6.1 sh)"
rm -rf "$OUT" && mkdir -p "$OUT" "$BUILD_DIR"
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-4}"

build() { # build <nsh package args...>; records build_seconds
  if [ "$NO_BUILD" = "--no-build" ]; then BUILD_SECONDS=0; return; fi
  local start; start=$(date +%s)
  if ! nsh package "$APP_DIR" -o "$BUILD_DIR" "$@" >"$OUT/build.log" 2>&1; then
    tail -40 "$OUT/build.log" >&2; die "build failed (full log: $OUT/build.log)"
  fi
  BUILD_SECONDS=$(( $(date +%s) - start ))
}

write_metrics() { # write_metrics <device> <os> <artifact_bytes> <cold_start_ms> <memory_mb>
  cat >"$OUT/metrics.json" <<EOF
{
  "platform": "$PLATFORM",
  "commit": "$SHA",
  "device": "$1",
  "os": "$2",
  "build_seconds": $BUILD_SECONDS,
  "artifact_bytes": $3,
  "launch_ms": $4,
  "memory_footprint_mb": $5,
  "screenshots": "$(cd "$OUT" && ls ./*.png | tr '\n' ' ')"
}
EOF
  echo "verify: done -> $OUT"; cat "$OUT/metrics.json"
}

verify_ios() {
  local name="${IOS_DEVICE:-iPhone 18 Pro}" udid
  udid=$(xcrun simctl list devices available | grep -m1 -F "    $name (" | sed -E 's/.*\(([0-9A-F-]{36})\).*/\1/' || true)
  [ -n "$udid" ] || die "no simulator named '$name' (xcrun simctl list devices available)"
  xcrun simctl boot "$udid" 2>/dev/null || true
  xcrun simctl bootstatus "$udid" -b >/dev/null

  build --target ios-simulator
  local app="$BUILD_DIR/FieldSafety.app"
  [ -d "$app" ] || die "missing $app"
  xcrun simctl install "$udid" "$app"
  local bytes; bytes=$(( $(du -sk "$app" | cut -f1) * 1024 ))

  local cold=0 mem=0 appearance shot start pid
  for appearance in light dark; do
    xcrun simctl ui "$udid" appearance "$appearance"
    for shot in decision windows windows-7d assistant alerts settings site-sheet task-sheet offline; do
      local link="$SCHEME?tab=$shot&settings=0&sheet=none&range=24h&offline=0"
      case "$shot" in
        windows-7d) link="$SCHEME?tab=windows&settings=0&sheet=none&range=7d&offline=0" ;;
        settings) link="$SCHEME?tab=decision&settings=1&sheet=none&range=24h&offline=0" ;;
        site-sheet) link="$SCHEME?tab=decision&settings=0&sheet=site&range=24h&offline=0" ;;
        task-sheet) link="$SCHEME?tab=decision&settings=0&sheet=task&range=24h&offline=0" ;;
        offline) link="$SCHEME?tab=decision&settings=0&sheet=none&range=24h&offline=1" ;;
      esac
      start=$(now_ms)
      pid=$(SIMCTL_CHILD_FIELDSAFETY_LINK="$link" xcrun simctl launch --terminate-running-process "$udid" "$BUNDLE_ID" | awk '{print $NF}')
      if [ "$appearance$shot" = lightdecision ]; then cold=$(( $(now_ms) - start )); fi
      sleep "$SETTLE"
      xcrun simctl io "$udid" screenshot "$OUT/$appearance-$shot.png" >/dev/null 2>&1
      if [ "$appearance$shot" = lightdecision ]; then
        mem=$(footprint -f bytes --noCategories -p "$pid" 2>/dev/null | awk '
          /phys_footprint:/ { print int(($2 + 524288) / 1048576); found=1; exit }
          /Footprint:/ { for (i=1; i<=NF; i++) if ($i == "Footprint:") { print int(($(i+1) + 524288) / 1048576); found=1; exit } }
          END { if (!found) print 0 }
        ')
      fi
    done
  done
  local os; os=$(xcrun simctl list devices | grep -F "$udid" -B200 | grep -E '^-- iOS' | tail -1 | tr -d '-' | xargs)
  write_metrics "$name" "$os" "$bytes" "$cold" "$mem"
}

verify_android() {
  if [ -n "${ANDROID_REMOTE:-}" ]; then
    verify_android_remote
    return
  fi
  export ANDROID_HOME="${ANDROID_HOME:-/opt/homebrew/share/android-commandlinetools}"
  export PATH="$ANDROID_HOME/platform-tools:$ANDROID_HOME/emulator:$PATH"
  command -v adb >/dev/null || die "adb not found (ANDROID_HOME=$ANDROID_HOME)"
  if ! adb get-state >/dev/null 2>&1; then
    local avd="${ANDROID_AVD:-hackstem-api35}"
    echo "verify: starting emulator $avd"
    nohup emulator -avd "$avd" -no-window -no-audio -no-boot-anim -no-snapshot-save >/dev/null 2>&1 &
  fi
  adb wait-for-device
  until [ "$(adb shell getprop sys.boot_completed | tr -d '\r')" = 1 ]; do sleep 2; done

  local abi; abi=$(adb shell getprop ro.product.cpu.abi | tr -d '\r')
  build --target android --abi "$abi"
  local apk="$BUILD_DIR/FieldSafety.apk"
  [ -f "$apk" ] || die "missing $apk"
  adb install -r "$apk" >/dev/null
  local bytes; bytes=$(wc -c <"$apk" | tr -d ' ')
  local activity; activity=$(adb shell cmd package resolve-activity --brief "$BUNDLE_ID" | tail -1 | tr -d '\r')

  local cold=0 mem=0 appearance tab mode
  for appearance in light dark; do
    if [ "$appearance" = dark ]; then mode=yes; else mode=no; fi
    adb shell cmd uimode night "$mode" >/dev/null
    adb shell am force-stop "$BUNDLE_ID"
    local total; total=$(adb shell am start -W -n "$activity" | awk -F': ' '/TotalTime/ {print $2}' | tr -d '\r')
    if [ "$appearance" = light ]; then cold="${total:-0}"; fi
    sleep 4
    for tab in $TABS; do
      adb shell "am start -a android.intent.action.VIEW -d '$SCHEME?tab=$tab&settings=0&sheet=none&range=24h&offline=0' -p $BUNDLE_ID" >/dev/null; sleep "$SETTLE"
      adb exec-out screencap -p >"$OUT/$appearance-$tab.png"
    done
    adb shell "am start -a android.intent.action.VIEW -d '$SCHEME?tab=windows&settings=0&sheet=none&range=7d&offline=0' -p $BUNDLE_ID" >/dev/null; sleep "$SETTLE"
    adb exec-out screencap -p >"$OUT/$appearance-windows-7d.png"
    adb shell "am start -a android.intent.action.VIEW -d '$SCHEME?tab=decision&settings=1&sheet=none&range=24h&offline=0' -p $BUNDLE_ID" >/dev/null; sleep "$SETTLE"
    adb exec-out screencap -p >"$OUT/$appearance-settings.png"
    adb shell "am start -a android.intent.action.VIEW -d '$SCHEME?tab=decision&settings=0&sheet=site&range=24h&offline=0' -p $BUNDLE_ID" >/dev/null; sleep "$SETTLE"
    adb exec-out screencap -p >"$OUT/$appearance-site-sheet.png"
    adb shell "am start -a android.intent.action.VIEW -d '$SCHEME?tab=decision&settings=0&sheet=task&range=24h&offline=0' -p $BUNDLE_ID" >/dev/null; sleep "$SETTLE"
    adb exec-out screencap -p >"$OUT/$appearance-task-sheet.png"
    adb shell "am start -a android.intent.action.VIEW -d '$SCHEME?tab=decision&settings=0&sheet=none&range=24h&offline=1' -p $BUNDLE_ID" >/dev/null; sleep "$SETTLE"
    adb exec-out screencap -p >"$OUT/$appearance-offline.png"
    adb shell "am start -a android.intent.action.VIEW -d '$SCHEME?tab=decision&settings=0&sheet=none&range=24h&offline=0' -p $BUNDLE_ID" >/dev/null
    if [ "$appearance" = light ]; then
      mem=$(adb shell dumpsys meminfo "$BUNDLE_ID" | awk '/TOTAL PSS:/ {print int($3/1024); exit} /^ *TOTAL / {print int($2/1024); exit}')
    fi
  done
  local model os
  model=$(adb shell getprop ro.product.model | tr -d '\r')
  os="Android $(adb shell getprop ro.build.version.release | tr -d '\r') (API $(adb shell getprop ro.build.version.sdk | tr -d '\r'))"
  write_metrics "$model" "$os" "$bytes" "$cold" "${mem:-0}"
}

verify_android_remote() {
  local host="$ANDROID_REMOTE"
  local serial="${ANDROID_SERIAL:-127.0.0.1:5555}"
  local remote_dir="/tmp/hackstem-verify-$SHA"
  local abi
  abi=$(ssh "$host" "adb connect '$serial' >/dev/null 2>&1 || true; adb -s '$serial' wait-for-device; adb -s '$serial' shell getprop ro.product.cpu.abi | tr -d '\r'")
  [ -n "$abi" ] || die "remote android device not reachable on $host ($serial)"

  export ANDROID_HOME="${ANDROID_HOME:-/opt/homebrew/share/android-commandlinetools}"
  export PATH="$ANDROID_HOME/platform-tools:$PATH"
  build --target android --abi "$abi"
  local apk="$BUILD_DIR/FieldSafety.apk"
  [ -f "$apk" ] || die "missing $apk"
  local bytes; bytes=$(wc -c <"$apk" | tr -d ' ')

  ssh "$host" "rm -rf '$remote_dir' && mkdir -p '$remote_dir'"
  scp -q "$apk" "$host:$remote_dir/FieldSafety.apk"

  ssh "$host" "cat > '$remote_dir/run.sh'" <<'REMOTE_EOF'
#!/usr/bin/env bash
set -euo pipefail
SERIAL="$1"; DIR="$2"; BUNDLE_ID="$3"; SCHEME="$4"; SETTLE="$5"; shift 5; TABS="$*"
adb connect "$SERIAL" >/dev/null 2>&1 || true
adb -s "$SERIAL" wait-for-device
until [ "$(adb -s "$SERIAL" shell getprop sys.boot_completed | tr -d '\r')" = "1" ]; do sleep 2; done
adb -s "$SERIAL" install -r "$DIR/FieldSafety.apk" >/dev/null
ACTIVITY=$(adb -s "$SERIAL" shell cmd package resolve-activity --brief "$BUNDLE_ID" | tail -1 | tr -d '\r')
COLD=0; MEM=0
for appearance in light dark; do
  if [ "$appearance" = dark ]; then mode=yes; else mode=no; fi
  adb -s "$SERIAL" shell cmd uimode night "$mode" >/dev/null
  adb -s "$SERIAL" shell am force-stop "$BUNDLE_ID"
  TOTAL=$(adb -s "$SERIAL" shell am start -W -n "$ACTIVITY" | awk -F': ' '/TotalTime/ {print $2}' | tr -d '\r')
  if [ "$appearance" = light ]; then COLD="${TOTAL:-0}"; fi
  sleep 4
  for tab in $TABS; do
    adb -s "$SERIAL" shell "am start -a android.intent.action.VIEW -d '$SCHEME?tab=$tab&settings=0&sheet=none&range=24h&offline=0' -p $BUNDLE_ID" >/dev/null
    sleep "$SETTLE"
    adb -s "$SERIAL" exec-out screencap -p >"$DIR/$appearance-$tab.png"
  done
  adb -s "$SERIAL" shell "am start -a android.intent.action.VIEW -d '$SCHEME?tab=windows&settings=0&sheet=none&range=7d&offline=0' -p $BUNDLE_ID" >/dev/null
  sleep "$SETTLE"
  adb -s "$SERIAL" exec-out screencap -p >"$DIR/$appearance-windows-7d.png"
  adb -s "$SERIAL" shell "am start -a android.intent.action.VIEW -d '$SCHEME?tab=decision&settings=1&sheet=none&range=24h&offline=0' -p $BUNDLE_ID" >/dev/null
  sleep "$SETTLE"
  adb -s "$SERIAL" exec-out screencap -p >"$DIR/$appearance-settings.png"
  adb -s "$SERIAL" shell "am start -a android.intent.action.VIEW -d '$SCHEME?tab=decision&settings=0&sheet=site&range=24h&offline=0' -p $BUNDLE_ID" >/dev/null
  sleep "$SETTLE"
  adb -s "$SERIAL" exec-out screencap -p >"$DIR/$appearance-site-sheet.png"
  adb -s "$SERIAL" shell "am start -a android.intent.action.VIEW -d '$SCHEME?tab=decision&settings=0&sheet=task&range=24h&offline=0' -p $BUNDLE_ID" >/dev/null
  sleep "$SETTLE"
  adb -s "$SERIAL" exec-out screencap -p >"$DIR/$appearance-task-sheet.png"
  adb -s "$SERIAL" shell "am start -a android.intent.action.VIEW -d '$SCHEME?tab=decision&settings=0&sheet=none&range=24h&offline=1' -p $BUNDLE_ID" >/dev/null
  sleep "$SETTLE"
  adb -s "$SERIAL" exec-out screencap -p >"$DIR/$appearance-offline.png"
  adb -s "$SERIAL" shell "am start -a android.intent.action.VIEW -d '$SCHEME?tab=decision&settings=0&sheet=none&range=24h&offline=0' -p $BUNDLE_ID" >/dev/null
  if [ "$appearance" = light ]; then
    MEM=$(adb -s "$SERIAL" shell dumpsys meminfo "$BUNDLE_ID" | awk '/TOTAL PSS:/ {print int($3/1024); exit} /^ *TOTAL / {print int($2/1024); exit}')
  fi
done
MODEL=$(adb -s "$SERIAL" shell getprop ro.product.model | tr -d '\r')
OS="Android $(adb -s "$SERIAL" shell getprop ro.build.version.release | tr -d '\r') (API $(adb -s "$SERIAL" shell getprop ro.build.version.sdk | tr -d '\r'))"
printf '%s\t%s\t%s\t%s\n' "${MODEL:-redroid}" "$OS" "${COLD:-0}" "${MEM:-0}"
REMOTE_EOF
  local info
  info=$(ssh "$host" bash "$remote_dir/run.sh" "$serial" "$remote_dir" "$BUNDLE_ID" "$SCHEME" "$SETTLE" "$TABS")
  scp -q "$host:$remote_dir/"*.png "$OUT/"
  ssh "$host" "rm -rf '$remote_dir'" >/dev/null 2>&1 || true

  local model os cold mem
  IFS=$'\t' read -r model os cold mem <<<"$info"
  write_metrics "$model" "$os" "$bytes" "$cold" "$mem"
}

"verify_$PLATFORM"
