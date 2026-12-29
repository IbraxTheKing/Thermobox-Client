#!/usr/bin/env bash
# The app and the demo server (demo/, a checkout of Thermobox-Ng-Client), on the device seen by adb.
set -euo pipefail
cd "$(dirname "$0")/../.."
node demo/mock/demo-server.mjs > demo.log 2>&1 &
trap 'kill %1' EXIT
adb install -r mobile/android/app/build/outputs/apk/release/app-release.apk
adb shell 'settings put secure show_ime_with_hard_keyboard 1'
python3 mobile/essais/parcours.py http://10.0.2.2:8080 "${1:-captures}"
