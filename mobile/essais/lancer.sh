#!/usr/bin/env bash
# The app and the demo server (demo/, a checkout of Thermobox-Ng-Client), on the device seen by adb.
set -euo pipefail
cd "$(dirname "$0")/../.."
(cd demo && npm install --no-save --no-package-lock --ignore-scripts --prefix mock fflate >/dev/null)
node demo/mock/demo-server.mjs > demo.log 2>&1 &
trap 'tail -20 demo.log; kill %1 || true' EXIT
for _ in $(seq 1 30); do curl -sf http://localhost:8080/api/v2/server >/dev/null && break; sleep 1; done
curl -sf http://localhost:8080/api/v2/server >/dev/null
# The device's own localhost:8080 leads to this machine: the same for a phone and an emulator
adb reverse tcp:8080 tcp:8080
adb install -r mobile/android/app/build/outputs/apk/release/app-release.apk
adb shell 'settings put secure show_ime_with_hard_keyboard 1'
python3 mobile/essais/parcours.py http://localhost:8080 "${1:-captures}"
