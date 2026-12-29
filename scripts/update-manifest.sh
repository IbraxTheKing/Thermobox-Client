#!/usr/bin/env bash
# latest.json of a release, for the app to update itself (src/update.rs): for each system whose
# file is already in the release, its address, size, SHA-256 and, with the signing key, its
# Ed25519 signature. Run by the job "Update manifest" of desktop.yml, once the files of every
# system are uploaded (a system whose build failed is left out; run it again after a new try).
#
#   scripts/update-manifest.sh <tag>      (GH_TOKEN, GITHUB_REPOSITORY; THERMOBOX_SIGNING_KEY)
#
# THERMOBOX_SIGNING_KEY: the private key, PEM (openssl genpkey -algorithm ed25519). Its public
# key, built into the app (variable THERMOBOX_UPDATER_PUBKEY), checks the files it downloads:
#   openssl pkey -in thermobox-update.pem -pubout -outform DER | tail -c 32 | base64
set -euo pipefail

tag=$1
repo=${GITHUB_REPOSITORY:?}
v="${tag#v}"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cd "$work"

key=""
if [ -n "${THERMOBOX_SIGNING_KEY:-}" ]; then
  key="$work/key.pem"
  # A secret pasted on one line, or without its BEGIN / END lines, is the same key
  body=$(printf '%s' "$THERMOBOX_SIGNING_KEY" | sed -E 's/-----[A-Z ]+-----//g; s/\\n//g' | tr -d '[:space:]"')
  (umask 077; printf -- '-----BEGIN PRIVATE KEY-----\n%s\n-----END PRIVATE KEY-----\n' "$(fold -w 64 <<<"$body")" > "$key")
  if ! openssl pkey -in "$key" -noout 2>/dev/null; then
    echo "::error::The secret THERMOBOX_SIGNING_KEY is not a private key: put the whole content of thermobox-update.pem there (README, « Mises à jour »)."
    exit 1
  fi
else
  echo "::notice::No THERMOBOX_SIGNING_KEY secret: latest.json without signatures (SHA-256 only)."
fi

base="https://github.com/$repo/releases/download/$tag"
platforms='{}'
add() { # add <file> <platform>
  local file=$1 platform=$2
  gh release download "$tag" --repo "$repo" --pattern "$file" --clobber >/dev/null 2>&1 || return 0
  [ -f "$file" ] || return 0
  local sum size sig=null
  sum=$(sha256sum "$file" | cut -d' ' -f1)
  size=$(stat -c %s "$file")
  if [ -n "$key" ]; then
    openssl pkeyutl -sign -inkey "$key" -rawin -in "$file" -out "$file.sig"
    sig=$(base64 -w0 "$file.sig" | jq -R .)
  fi
  platforms=$(jq -c --arg p "$platform" --arg u "$base/$file" --arg s "$sum" --argjson n "$size" --argjson g "$sig" \
    '. + {($p): {url: $u, sha256: $s, size: $n, signature: $g}}' <<<"$platforms")
  echo "$platform: $file ($size bytes)"
  rm -f "$file" "$file.sig"
}
add "thermobox-$v-windows-x64-setup.exe" windows-x86_64
add "thermobox-$v-macos-universal.app.zip" macos-universal
add "thermobox-$v-linux-x86_64.tar.gz" linux-x86_64
add "thermobox-$v-linux-amd64.deb" linux-x86_64-deb

if [ "$platforms" = '{}' ]; then
  echo "::notice::No file of the app in $tag yet: no latest.json."
  exit 0
fi
notes=$(gh release view "$tag" --repo "$repo" --json url --jq .url)
jq -n --arg v "$v" --arg n "$notes" --arg d "$(date -u +%Y-%m-%dT%H:%M:%SZ)" --argjson p "$platforms" \
  '{version: $v, notes: $n, pub_date: $d, platforms: $p}' > latest.json
cat latest.json
gh release upload "$tag" latest.json --repo "$repo" --clobber
