#!/usr/bin/env bash
# Compile l'application et la met en paquet : ThermoBox.app. Demande un Mac et Xcode 26, sans lequel
# iOS 26 n'affiche pas Liquid Glass.
#
#   mobile/ios/assembler.sh aarch64-apple-ios-sim sortie/    # simulateur
#   mobile/ios/assembler.sh aarch64-apple-ios sortie/        # iPhone et iPad, non signé
set -euo pipefail
target=$1 out=$2
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
version="${THERMOBOX_VERSION:-$(sed -nE 's/^version = "(.*)"/\1/p' "$root/mobile/Cargo.toml" | head -1)}"
version="${version#v}"
export IPHONEOS_DEPLOYMENT_TARGET=17.0

(cd "$root" && cargo build --release -p thermobox-mobile --bin thermobox-mobile --target "$target")
mkdir -p "$out"
app=$(cd "$out" && pwd)/ThermoBox.app
rm -rf "$app"
mkdir "$app"
cp "${CARGO_TARGET_DIR:-$root/target}/$target/release/thermobox-mobile" "$app/"
# Apple n'accepte que des chiffres : 27.1-beta.4 devient 27.1.
sed -e "s/@VERSION@/${version%%-*}/" -e "s/@BUILD@/${GITHUB_RUN_NUMBER:-1}/" "$here/Info.plist" >"$app/Info.plist"

platform=iphoneos
[[ $target == *-sim ]] && platform=iphonesimulator
partial=$(mktemp)
xcrun actool "$here/Assets.xcassets" --compile "$app" --app-icon AppIcon --platform "$platform" \
    --minimum-deployment-target 17.0 --target-device iphone --target-device ipad \
    --output-partial-info-plist "$partial" >/dev/null
/usr/libexec/PlistBuddy -c "Merge $partial" "$app/Info.plist"
rm -f "$partial"
# Le simulateur accepte une signature vide ; un vrai appareil demande celle d'un compte Apple.
[[ $target == *-sim ]] && codesign --force --sign - "$app"
echo "$app"
