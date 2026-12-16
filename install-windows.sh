#!/usr/bin/env bash
# Builds Winoxide and puts it in a folder for this user (from WSL), then
# starts it: ./install-windows.sh [folder, as Linux sees it]
# A copy that is running is replaced without being stopped: it goes on as it
# was until it is quit.
set -euo pipefail
cd "$(dirname "$0")"
PS=/mnt/c/Windows/System32/WindowsPowerShell/v1.0/powershell.exe
to=${1:-$(wslpath "$(cd /mnt/c && $PS -NoProfile -Command '$env:LOCALAPPDATA' | tr -d '\r')")/Programs/Winoxide}
./build-windows.sh -r
mkdir -p "$to"
# Set aside by an earlier update; those still running stay.
rm -f "$to"/*.old 2>/dev/null || true
# Windows lets a running program be renamed, but not overwritten. The three
# programs Winoxide used to be go the same way.
for name in winoxide winoxide-{files,tasks,launcher}; do
  exe="$to/$name.exe"
  if [[ -e $exe ]]; then mv "$exe" "$exe.$(date +%s).old"; fi
done
cp "$HOME/.cargo-target/x86_64-pc-windows-msvc/release/winoxide.exe" "$to/winoxide.exe"
echo "Installed in $(wslpath -w "$to")"
if cd /mnt/c && $PS -NoProfile -Command "exit @(Get-Process | ? Description -eq 'Winoxide').Count"; then :; else
  echo "Winoxide is running already: quit it from its menu, then start the new one."
  exit
fi
$PS -NoProfile -Command "Start-Process '$(wslpath -w "$to")\\winoxide.exe'"
