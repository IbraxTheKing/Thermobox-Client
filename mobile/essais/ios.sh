#!/usr/bin/env bash
# The app and the demo server (demo/, a checkout of Thermobox-Ng-Client) in an iOS simulator:
# sign-in, every tab, a room, light and dark. The simulator shares this machine's network.
#
#   mobile/essais/ios.sh ThermoBox.app "iPhone 17" captures
set -euo pipefail
app=$(cd "$(dirname "$1")" && pwd)/$(basename "$1") device=$2 out=$3
id=fr.ibrax.thermobox.mobile base=http://localhost:8080
mkdir -p "$out"
root=$(cd "$(dirname "$0")/../.." && pwd)
(cd "$root/demo" && npm install --no-save --no-package-lock --ignore-scripts --prefix mock fflate >/dev/null)
node "$root/demo/mock/demo-server.mjs" >"$out/demo.log" 2>&1 &
trap 'kill %1 || true; xcrun simctl shutdown "$device" || true' EXIT
for _ in $(seq 1 30); do curl -sf $base/api/v2/server >/dev/null && break; sleep 1; done

xcrun simctl boot "$device" || true
xcrun simctl bootstatus "$device" -b >/dev/null
xcrun simctl status_bar "$device" override --time 9:41 --batteryState charged --batteryLevel 100 --wifiBars 3 --cellularBars 4 || true

# One plain colour under the status bar: the launch screen, still there.
blank() {
    sips -Z 200 -s format bmp "$1" --out /tmp/screen.bmp >/dev/null
    # A BMP starts with the bottom row: the last tenth is the status bar.
    python3 -c "import sys; d=open('/tmp/screen.bmp','rb').read()[200:]; sys.exit(0 if len(set(d[:len(d)*9//10])) < 6 else 1)"
}

# Slow, or blocked? What the app is doing, then a second look.
stuck() {
    local pid
    pid=$(xcrun simctl spawn "$device" launchctl list | awk -v id="$id" '$3 ~ id { print $1; exit }')
    echo "::group::$1: still blank, process $pid"
    sample "$pid" 2 -mayDie 2>/dev/null | head -150 || true
    cat "$out/$1.log"
    echo "::endgroup::"
    sleep 15
    xcrun simctl io "$device" screenshot "$out/$1.png" >/dev/null 2>&1
    if blank "$out/$1.png"; then echo "::error::$1: blocked at launch"; return 1; fi
    echo "::warning::$1: slow to appear"
}

shot() { # name, seconds to wait, arguments of the app
    local name=$1 wait=$2
    shift 2
    xcrun simctl terminate "$device" $id 2>/dev/null || true
    xcrun simctl launch --stdout="$PWD/$out/$name.log" --stderr="$PWD/$out/$name.log" "$device" $id "$@" >/dev/null
    sleep "$wait"
    xcrun simctl io "$device" screenshot "$out/$name.png" >/dev/null 2>&1
    if blank "$out/$name.png"; then stuck "$name" || return 1; fi
    # Still there? A panic closes it.
    xcrun simctl spawn "$device" launchctl list | grep "$id" >/dev/null || { echo "::error::$name: the app closed"; cat "$out/$name.log"; return 1; }
}

# The language of the simulator is English: French, as the app is written.
fr=(-AppleLanguages "(fr)" -AppleLocale fr_FR)
xcrun simctl ui "$device" appearance light
xcrun simctl install "$device" "$app"
shot 1-connexion 12 "${fr[@]}" || failed=1

# Signed in: the account the app would have saved.
data=$(xcrun simctl get_app_container "$device" $id data)
python3 - "$data" "$base" <<'PY'
import json, pathlib, sys, urllib.request
data, base = sys.argv[1:]
q = urllib.request.Request(base + "/api/v2/auth/login", json.dumps({"username": "admin", "password": "admin1234"}).encode(), {"Content-Type": "application/json"})
r = json.load(urllib.request.urlopen(q))
server = base + "/api"
key = f"{server}|{r['user']['username'].lower()}"
d = pathlib.Path(data, "Library/Application Support/ThermoBox")
d.mkdir(parents=True, exist_ok=True)
acc = {"key": key, "server": server, "user": r["user"], "token": r["token"], "expiresAt": r.get("expiresAt"), "seen": 1}
(d / "accounts.json").write_text(json.dumps({"list": [acc], "active": key}))
q = urllib.request.Request(base + "/api/v2/hierarchy/tree", headers={"Authorization": "Bearer " + r["token"]})
nodes = json.load(urllib.request.urlopen(q))["nodes"]
rooms = [n for n in nodes if n["kind"] == "ROOM"]
floor = next(str(n["id"]) for n in nodes if n["kind"] == "FLOOR")
# The demo server has no photos: some free ones, for most of the rooms.
for k, n in zip([1031, 180, 366, 1076, 225, 1048, 20, 1067], [n for i, n in enumerate(rooms[:12]) if i % 3 != 2]):
    try:
        with urllib.request.urlopen(f"https://picsum.photos/id/{k}/900/1200", timeout=20) as p:
            q = urllib.request.Request(f"{base}/api/v2/rooms/{n['id']}/image", p.read(), {"Content-Type": "image/jpeg", "Authorization": "Bearer " + r["token"]}, method="PUT")
        urllib.request.urlopen(q)
        n["image"] = 1
    except Exception as e:
        print("no photo", k, e, file=sys.stderr)
pick = lambda photo: next((str(n["id"]) for n in rooms if bool(n.get("image")) == photo), str(rooms[0]["id"]))
pathlib.Path("/tmp/salles").write_text(pick(True) + " " + pick(False) + " " + floor + "\n")
PY
read -r photo plain floor </tmp/salles
shot 1-guide 10 "${fr[@]}" || failed=1
# Then without the guide, which opens once per account.
echo "{\"guided\": [\"$base/api|admin@1\"]}" >"$data/Library/Application Support/ThermoBox/preferences.json"
for look in light dark; do
    xcrun simctl ui "$device" appearance $look
    shot "2-apercu-$look" 10 "${fr[@]}" || failed=1
    shot "3-salle-$look" 10 --room "$photo" "${fr[@]}" || failed=1
done
xcrun simctl ui "$device" appearance light
shot 4-salle-sans-photo 9 --room "$plain" "${fr[@]}" || failed=1
shot 5-mesures 9 --tab 1 "${fr[@]}" || failed=1
shot 6-gerer 8 --tab 2 "${fr[@]}" || failed=1
shot 6-gerer-etage 8 --tab 2 --manage "level/$floor" "${fr[@]}" || failed=1
shot 6-gerer-comptes 8 --tab 2 --manage users "${fr[@]}" || failed=1
shot 7-plus 7 --tab 3 "${fr[@]}" || failed=1
if [[ $device == iPad* ]]; then
    # No command turns a simulator: an app that only accepts landscape does.
    wide=$(mktemp -d)/ThermoBox.app
    cp -R "$app" "$wide"
    for k in "UISupportedInterfaceOrientations" "UISupportedInterfaceOrientations~ipad"; do
        plutil -replace "$k" -json '["UIInterfaceOrientationLandscapeRight"]' "$wide/Info.plist"
    done
    plutil -replace UIRequiresFullScreen -bool YES "$wide/Info.plist"
    codesign --force --sign - "$wide"
    xcrun simctl install "$device" "$wide"
    shot 8-apercu-paysage 10 "${fr[@]}" || failed=1
    shot 9-salle-paysage 10 --room "$photo" "${fr[@]}" || failed=1
fi
# Launched again and again: a start must never block.
for i in $(seq 1 12); do
    shot "lancement-$i" 5 --room "$photo" "${fr[@]}" || failed=1
done
rm -f "$out"/lancement-*
exit "${failed:-0}"
