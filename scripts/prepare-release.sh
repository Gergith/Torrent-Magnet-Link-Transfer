#!/bin/bash
# prepare-release.sh TAG OWNER/REPO BUILT_DIR OUT_DIR
# Gives the installers plain names and writes latest.json, which running copies
# of the app read to find the new version.
set -euo pipefail
tag=$1 repo=$2 built=$3 out=$4
version=${tag#v}
wanted=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
if [ "$version" != "$wanted" ]; then
  echo "The tag is $tag but Cargo.toml says $wanted" >&2
  exit 1
fi
mkdir -p "$out"

one() { # the only file matching a pattern
  local found
  found=$(find "$built" -type f -name "$1")
  if [ -z "$found" ] || [ "$(wc -l <<<"$found")" -ne 1 ]; then
    echo "Expected one $1, found: ${found:-none}" >&2
    exit 1
  fi
  echo "$found"
}
name=torrent-link-relay-$version
cp "$(one '*.dmg')" "$out/$name-mac.dmg"
cp "$(one '*.app.tar.gz')" "$out/$name-mac-update.tar.gz"
cp "$(one '*-setup.exe')" "$out/$name-windows-setup.exe"
cp "$(one '*.AppImage')" "$out/$name-linux.AppImage"
cp "$(one '*.deb')" "$out/$name-linux.deb"
for arch in amd64 arm64; do
  cp "$(one "torrent-link-relay-server-$arch.tar.gz")" "$out/torrent-link-relay-server-$version-linux-$arch.tar.gz"
done

mac=$(cat "$(one '*.app.tar.gz.sig')")
windows=$(cat "$(one '*-setup.exe.sig')")
linux=$(cat "$(one '*.AppImage.sig')")
jq -n --arg v "$version" --arg url "https://github.com/$repo/releases/download/$tag/$name" \
  --arg mac "$mac" --arg windows "$windows" --arg linux "$linux" '{
    version: $v,
    pub_date: (now | todate),
    platforms: {
      "darwin-aarch64": {url: ($url + "-mac-update.tar.gz"), signature: $mac},
      "darwin-x86_64": {url: ($url + "-mac-update.tar.gz"), signature: $mac},
      "windows-x86_64": {url: ($url + "-windows-setup.exe"), signature: $windows},
      "linux-x86_64": {url: ($url + "-linux.AppImage"), signature: $linux}
    }
  }' > "$out/latest.json"
