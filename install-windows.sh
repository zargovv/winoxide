#!/usr/bin/env bash
# Builds all of Winoxide and puts it in one folder for this user (from WSL),
# then starts the launcher: ./install-windows.sh [folder, as Linux sees it]
# Programs that are running are replaced without being stopped: they go on as
# they were until they are closed.
set -euo pipefail
cd "$(dirname "$0")"
PS=/mnt/c/Windows/System32/WindowsPowerShell/v1.0/powershell.exe
to=${1:-$(wslpath "$(cd /mnt/c && $PS -NoProfile -Command '$env:LOCALAPPDATA' | tr -d '\r')")/Programs/Winoxide}
for app in files tasks launcher; do ./build-windows.sh "$app" -r; done
mkdir -p "$to"
# Set aside by an earlier update; those still running stay.
rm -f "$to"/*.old 2>/dev/null || true
for app in files tasks launcher; do
  exe="$to/winoxide-$app.exe"
  # Windows lets a running program be renamed, but not overwritten.
  if [[ -e $exe ]]; then mv "$exe" "$exe.$(date +%s).old"; fi
  cp "$HOME/.cargo-target/x86_64-pc-windows-msvc/release/$app.exe" "$exe"
done
echo "Installed in $(wslpath -w "$to")"
if cd /mnt/c && $PS -NoProfile -Command "exit @(Get-Process winoxide-launcher,launcher -EA 0 | ? Description -eq 'Winoxide').Count"; then :; else
  echo "A launcher is running already: quit it from its menu, then start the new one."
  exit
fi
$PS -NoProfile -Command "Start-Process '$(wslpath -w "$to")\\winoxide-launcher.exe'"
