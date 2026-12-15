#!/usr/bin/env bash
# Render the app icon to PNGs and pack tasks.ico (commit the result).
set -euo pipefail
cd "$(dirname "$0")"
tmp=$(mktemp -d)
for n in 16 20 24 32; do rsvg-convert -w $n -h $n tasks-small.svg -o "$tmp/$n.png"; done
for n in 40 48 64 96 128 256; do rsvg-convert -w $n -h $n tasks.svg -o "$tmp/$n.png"; done
icotool -c -o tasks.ico "$tmp"/{16,20,24,32,40,48,64,96,128}.png -r "$tmp/256.png"
rm -rf "$tmp"
