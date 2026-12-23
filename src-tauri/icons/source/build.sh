#!/bin/sh
# Redraws every icon from the SVGs here. Needs rsvg-convert, ImageMagick and
# `npm install`. The small sizes use the simpler "tiny" drawing.
set -e
cd "$(dirname "$0")"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
rsvg-convert -w 1024 send-full.svg -o "$tmp/full.png"
(cd ../../.. && npx tauri icon "$tmp/full.png" -o "$tmp/set" >/dev/null)
for f in icon.icns icon.png 128x128.png 128x128@2x.png; do cp "$tmp/set/$f" ..; done
rsvg-convert -w 32 send-tiny.svg -o ../32x32.png
for z in 16 20 24 32; do rsvg-convert -w $z send-tiny.svg -o "$tmp/$z.png"; done
for z in 48 64 256; do rsvg-convert -w $z send-full.svg -o "$tmp/$z.png"; done
(cd "$tmp" && convert 16.png 20.png 24.png 32.png 48.png 64.png 256.png icon.ico)
cp "$tmp/icon.ico" ..
for role in send receive; do
  rsvg-convert -w 64 $role-tiny.svg -o ../$role-tray.png
  rsvg-convert -w 128 $role-full.svg -o ../$role-window.png
  cp $role-full.svg ../../../ui/$role.svg
done
