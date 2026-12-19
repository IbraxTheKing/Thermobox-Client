#!/usr/bin/env bash
# macOS files of a version (desktop.yml): ThermoBox.app (universal: Apple silicon and Intel), in
# a .zip the app updates itself with (src/update.rs) and in a .dmg to install it.
#
#   packaging/macos/package.sh <version> <arm64 executable> <x86_64 executable> <output dir>
#
# Signed with the Developer ID certificate when APPLE_SIGNING_IDENTITY is set (the certificate in
# the keychain, desktop.yml), notarized too with APPLE_ID, APPLE_PASSWORD and APPLE_TEAM_ID;
# else signed ad hoc (it opens after a right click › Ouvrir the first time).
set -euo pipefail

v=$1
arm=$2
x86=$3
out=$(mkdir -p "$4" && cd "$4" && pwd)
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

app="$work/ThermoBox.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
lipo -create -output "$app/Contents/MacOS/thermobox" "$arm" "$x86"
chmod 755 "$app/Contents/MacOS/thermobox"
short="${v%%-*}"
sed -e "s/@SHORT@/$short/" -e "s/@VERSION@/$v/" "$here/Info.plist" > "$app/Contents/Info.plist"

# Icon: icon-256.png at every size of the .icns
set_dir="$work/thermobox.iconset"
mkdir -p "$set_dir"
for s in 16 32 128 256; do
  sips -z $s $s "$root/assets/icon-256.png" --out "$set_dir/icon_${s}x${s}.png" >/dev/null
  d=$((s * 2))
  [ $d -le 256 ] && sips -z $d $d "$root/assets/icon-256.png" --out "$set_dir/icon_${s}x${s}@2x.png" >/dev/null
done
iconutil -c icns "$set_dir" -o "$app/Contents/Resources/thermobox.icns"

identity="${APPLE_SIGNING_IDENTITY:--}"
if [ "$identity" = "-" ]; then
  codesign --force --deep --sign - "$app"
else
  codesign --force --deep --options runtime --timestamp --sign "$identity" "$app"
fi

zip="$out/thermobox-$v-macos-universal.app.zip"
ditto -c -k --keepParent "$app" "$zip"
if [ "$identity" != "-" ] && [ -n "${APPLE_ID:-}" ] && [ -n "${APPLE_PASSWORD:-}" ] && [ -n "${APPLE_TEAM_ID:-}" ]; then
  xcrun notarytool submit "$zip" --apple-id "$APPLE_ID" --password "$APPLE_PASSWORD" --team-id "$APPLE_TEAM_ID" --wait
  xcrun stapler staple "$app"
  rm "$zip"
  ditto -c -k --keepParent "$app" "$zip"
fi

mkdir -p "$work/dmg"
cp -R "$app" "$work/dmg/"
ln -s /Applications "$work/dmg/Applications"
hdiutil create -volname "ThermoBox" -srcfolder "$work/dmg" -ov -format UDZO "$out/thermobox-$v-macos-universal.dmg"
ls -l "$out"
