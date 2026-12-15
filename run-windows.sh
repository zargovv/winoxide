#!/usr/bin/env bash
# Builds the Task Manager and starts it on the Windows desktop (from WSL).
set -euo pipefail
cd "$(dirname "$0")"
./build-windows.sh -r
APP=winoxide-tasks ENV=TASKS EXE="$HOME/.cargo-target/x86_64-pc-windows-msvc/release/tasks.exe" \
  ../lithe/tools/win-run.sh "$@"
