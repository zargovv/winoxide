#!/usr/bin/env bash
# Render the app icons to PNGs and pack an .ico of each (commit the result).
set -euo pipefail
cd "$(dirname "$0")"
for app in tasks files winoxide; do
  tmp=$(mktemp -d)
  for n in 16 20 24 32; do rsvg-convert -w $n -h $n "$app-small.svg" -o "$tmp/$n.png"; done
  for n in 40 48 64 96 128 256; do rsvg-convert -w $n -h $n "$app.svg" -o "$tmp/$n.png"; done
  icotool -c -o "$app.ico" "$tmp"/{16,20,24,32,40,48,64,96,128}.png -r "$tmp/256.png"
  rm -rf "$tmp"
done
