#!/usr/bin/env bash
# Builds an app and starts it on the Windows desktop (from WSL):
# ./run-windows.sh tasks|files [win-run.sh's arguments]
set -euo pipefail
cd "$(dirname "$0")"
app=${1:?tasks or files}; shift
./build-windows.sh "$app" -r
APP=winoxide-$app ENV=${app^^} EXE="$HOME/.cargo-target/x86_64-pc-windows-msvc/release/$app.exe" \
  ../lithe/tools/win-run.sh "$@"
