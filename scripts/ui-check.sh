#!/bin/bash
# UI checks for the iPhone and iPad app: builds LuntaiOS and its UI tests (apple/iOSUITests) once,
# runs them on each simulator configuration (device × appearance × text size) on the fixture
# library, offline, then exports every screenshot from the result bundles as
# <out>/<config>/<screen>.png, makes a contact sheet per configuration (<out>/contact-<config>.png)
# and writes <out>/report.md with the layout checks' failures and warnings.
#
#   scripts/ui-check.sh                        all configurations, into apple/build/ui-check
#   scripts/ui-check.sh --out DIR              somewhere else
#   scripts/ui-check.sh --configs se-light-default,ipad-dark-default
#   scripts/ui-check.sh --only info-,reader    only screens whose names contain one of these
#   scripts/ui-check.sh --no-build             reuse the last build (test-without-building)
#   scripts/ui-check.sh --report-only          just export, contact sheets and report from the result bundles there
#   scripts/ui-check.sh --keep-devices         leave the simulators this made (Lunta-UITest-*) in place
#
# See docs/development.md, "UI checks".
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
apple="$root/apple"
out="$apple/build/ui-check"
dd="$apple/build/dd-uitest"
only=""
build=1
report_only=0
keep=0
# name: simulator device type (the Lunta-UITest-<type> device is made if missing), appearance, text size
all_configs="se-light-default se-dark-default se-light-xxxl se-light-axl iphone17-light-default iphone17-dark-axl ipad-light-default ipad-dark-default ipad-light-axl"
configs="$all_configs"

while [ $# -gt 0 ]; do
  case "$1" in
    --out) out="$2"; shift 2 ;;
    --configs) configs="${2//,/ }"; shift 2 ;;
    --only) only="$2"; shift 2 ;;
    --no-build) build=0; shift ;;
    --report-only) report_only=1; build=0; shift ;;
    --keep-devices) keep=1; shift ;;
    -h|--help) sed -n '2,17p' "$0"; exit 0 ;;
    *) echo "unknown option $1" >&2; exit 2 ;;
  esac
done
mkdir -p "$out"

device_type() {
  case "$1" in
    se) echo "com.apple.CoreSimulator.SimDeviceType.iPhone-SE-3rd-generation" ;;
    iphone17e) echo "com.apple.CoreSimulator.SimDeviceType.iPhone-17e" ;;
    iphone17) echo "com.apple.CoreSimulator.SimDeviceType.iPhone-17" ;;
    ipad) echo "com.apple.CoreSimulator.SimDeviceType.iPad-mini-A20-Pro" ;;
    *) echo "unknown device $1" >&2; exit 2 ;;
  esac
}

# the newest iOS runtime that runs device type $1 (a runtime made for one new model, such as
# iOS-27-2-iPhone19-4, has the same version but runs only that model)
runtime() {
  xcrun simctl list runtimes -j | /usr/bin/python3 -I -c '
import json, sys
t = sys.argv[1]
rs = [r for r in json.load(sys.stdin)["runtimes"] if r["platform"] == "iOS" and r["isAvailable"]
      and any(d["identifier"] == t for d in r.get("supportedDeviceTypes", []))]
print(sorted(rs, key=lambda r: (r["version"], len(r.get("supportedDeviceTypes", []))))[-1]["identifier"])' "$1"
}

# the simulators this run made (a file: device_udid runs in a subshell)
made="$out/.made-devices"
# the UDID of Lunta-UITest-<device>, made if missing (its own simulator: nothing else runs there)
device_udid() {
  local name="Lunta-UITest-$1" udid
  udid=$(xcrun simctl list devices -j | /usr/bin/python3 -I -c '
import json, sys
for rt, ds in json.load(sys.stdin)["devices"].items():
    for d in ds:
        if d["name"] == sys.argv[1] and d["isAvailable"]: print(d["udid"]); sys.exit()' "$name")
  if [ -z "$udid" ]; then
    udid=$(xcrun simctl create "$name" "$(device_type "$1")" "$(runtime "$(device_type "$1")")")
    echo "$udid" >>"$made"
  fi
  echo "$udid"
}

if [ "$build" = 1 ]; then
  if pgrep -x xcodebuild >/dev/null || pgrep -x cargo >/dev/null; then
    echo "Another xcodebuild or cargo is running: wait for it (one heavy build at a time)." >&2; exit 1
  fi
  (cd "$apple" && xcodegen generate --quiet)
  echo "== Building LuntaiOS and its UI tests (log: $out/build.log)"
  xcodebuild -project "$apple/Lunta.xcodeproj" -scheme LuntaiOS -configuration Debug \
    -destination 'generic/platform=iOS Simulator' -derivedDataPath "$dd" \
    build-for-testing >"$out/build.log" 2>&1 \
    || { grep -E " error: |\*\* TEST BUILD" "$out/build.log" | tail -20; exit 1; }
fi

failed=0
if [ "$report_only" = 0 ]; then
  xctestrun=$(ls -t "$dd"/Build/Products/LuntaiOS_*iphonesimulator*.xctestrun 2>/dev/null | head -1)
  [ -n "$xctestrun" ] || { echo "No build to test: run without --no-build" >&2; exit 1; }
  for c in $configs; do
    IFS=- read -r dev look text <<<"$c"
    udid=$(device_udid "$dev")
    echo "== $c ($dev, $look, text $text) on $udid"
    xcrun simctl boot "$udid" 2>/dev/null || true
    xcrun simctl bootstatus "$udid" -b >/dev/null
    xcrun simctl ui "$udid" appearance "$look"
    # the status bar as in screenshots (time, full signal and battery)
    xcrun simctl status_bar "$udid" override --time 9:41 --batteryState charged --batteryLevel 100 --cellularBars 4 --wifiBars 3 2>/dev/null || true
    rm -rf "$out/$c.xcresult"
    TEST_RUNNER_LUNTA_UI_CONFIG="$c" TEST_RUNNER_LUNTA_UI_TEXT="$text" TEST_RUNNER_LUNTA_UI_ONLY="$only" \
      xcodebuild test-without-building -xctestrun "$xctestrun" -destination "id=$udid" \
      -resultBundlePath "$out/$c.xcresult" >"$out/$c.log" 2>&1 || { failed=1; echo "   (failures: see $out/$c.log and the report)"; }
    grep -E "Executed [0-9]+ tests" "$out/$c.log" | tail -1 || true
    xcrun simctl shutdown "$udid" 2>/dev/null || true
  done
  if [ "$keep" = 0 ] && [ -f "$made" ]; then
    while read -r u; do xcrun simctl delete "$u" || true; done <"$made"
    rm -f "$made"
  fi
fi

echo "== Exporting screenshots, contact sheets and the report"
for c in $configs; do
  [ -d "$out/$c.xcresult" ] || continue
  rm -rf "$out/$c.attachments" "$out/$c"
  xcrun xcresulttool export attachments --path "$out/$c.xcresult" --output-path "$out/$c.attachments" >/dev/null
done
/usr/bin/python3 -I "$root/scripts/ui-check-report.py" "$out" $configs
xcrun swift "$root/scripts/ui-contact-sheet.swift" "$out" $configs
echo "Report: $out/report.md"
exit $failed
