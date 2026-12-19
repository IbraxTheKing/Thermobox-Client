#!/usr/bin/env bash
# Linux files of a version (desktop.yml): the archive the app updates itself with (an executable
# it can replace) and the .deb package (updated with pkexec dpkg -i).
#
#   packaging/linux/package.sh <version> <executable> <output dir>
#
# The .deb version: a prerelease 26.12.1-beta.1 is 26.12.1~beta.1, sorted before the stable
# 26.12.1 by dpkg.
set -euo pipefail

v=$1
bin=$(realpath "$2")
out=$(realpath -m "$3")
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
mkdir -p "$out"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# Archive: thermobox/ with the executable, its .desktop and its icon
mkdir -p "$work/tar/thermobox"
install -m755 "$bin" "$work/tar/thermobox/thermobox"
install -m644 "$here/fr.ibrax.thermobox.desktop" "$work/tar/thermobox/"
install -m644 "$root/assets/icon-256.png" "$work/tar/thermobox/fr.ibrax.thermobox.png"
tar -C "$work/tar" -czf "$out/thermobox-$v-linux-x86_64.tar.gz" thermobox

# .deb
deb="$work/deb"
install -Dm755 "$bin" "$deb/usr/bin/thermobox"
install -Dm644 "$here/fr.ibrax.thermobox.desktop" "$deb/usr/share/applications/fr.ibrax.thermobox.desktop"
install -Dm644 "$root/assets/icon-256.png" "$deb/usr/share/icons/hicolor/256x256/apps/fr.ibrax.thermobox.png"
mkdir -p "$deb/DEBIAN"
cat > "$deb/DEBIAN/control" <<CONTROL
Package: thermobox
Version: ${v/-/\~}
Section: utils
Priority: optional
Architecture: amd64
Depends: libgtk-4-1 (>= 4.12), libadwaita-1-0 (>= 1.4), librsvg2-common
Maintainer: Ibrahim Bensaad <IbraxTheKing@users.noreply.github.com>
Homepage: https://github.com/IbraxTheKing/Thermobox-Client
Description: ThermoBox, native client
 Temperature monitoring per building, floor and room (GTK 4 / libadwaita).
CONTROL
dpkg-deb --root-owner-group --build "$deb" "$out/thermobox-$v-linux-amd64.deb"
ls -l "$out"
