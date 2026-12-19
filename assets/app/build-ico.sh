#!/usr/bin/env bash
# Render the app icons to PNGs and pack an .ico of each (commit the result).
set -euo pipefail
cd "$(dirname "$0")"
for app in ${@:-tasks files shutter taskbar cursor viewer picker editor winoxide}; do
  tmp=$(mktemp -d)
  for n in 16 20 24 32; do rsvg-convert -w $n -h $n "$app-small.svg" -o "$tmp/$n.png"; done
  # One drawn for the smallest size, where there is.
  [[ -e $app-16.svg ]] && rsvg-convert -w 16 -h 16 "$app-16.svg" -o "$tmp/16.png"
  for n in 40 48 64 96 128 256; do rsvg-convert -w $n -h $n "$app.svg" -o "$tmp/$n.png"; done
  icotool -c -o "$app.ico" "$tmp"/{16,20,24,32,40,48,64,96,128}.png -r "$tmp/256.png"
  rm -rf "$tmp"
done
