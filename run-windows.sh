#!/usr/bin/env bash
# Builds Winoxide and starts it on the Windows desktop (from WSL), apart from
# one that is in use: ./run-windows.sh [explorer|tasks] [win-run.sh's arguments]
set -euo pipefail
cd "$(dirname "$0")"
app=${1:-}; [[ $# -gt 0 ]] && shift
case $app in
  explorer) env=FILES;;
  tasks) env=TASKS;;
  "") env=WINOXIDE;;
  *) echo "explorer, tasks or nothing, not $app" >&2; exit 2;;
esac
# Opens the app as its menu would.
[[ -n $app ]] && EXTRA_ENV="WINOXIDE_DEMO=0.1:app=$app ${EXTRA_ENV:-}"
./build-windows.sh -r
APP=winoxide-dev ENV=$env EXE="$HOME/.cargo-target/x86_64-pc-windows-msvc/release/winoxide.exe" \
  EXTRA_ENV="WINOXIDE_APART=-dev ${EXTRA_ENV:-}" ../lithe/tools/win-run.sh "$@"
