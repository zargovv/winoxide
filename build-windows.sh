#!/usr/bin/env bash
# Windows build of the Task Manager (cross-compiled from WSL): ./build-windows.sh [-r]
exec "$(dirname "$0")/../lithe/tools/build-windows.sh" -p tasks "$@"
