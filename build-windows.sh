#!/usr/bin/env bash
# Windows build of an app (cross-compiled from WSL): ./build-windows.sh tasks|files|launcher [-r]
exec "$(dirname "$0")/../lithe/tools/build-windows.sh" -p "${1:?tasks, files or launcher}" "${@:2}"
