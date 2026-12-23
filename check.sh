#!/usr/bin/env bash
# Formatting, the house lints for Linux and Windows, and the tests.
set -euo pipefail
cd "$(dirname "$0")"
LINTS=(-Wclippy::pedantic -Wclippy::unwrap_used -Wclippy::panic -Aclippy::module_name_repetitions
  -Aclippy::cast_possible_truncation -Aclippy::cast_possible_wrap -Aclippy::cast_sign_loss
  -Aclippy::indexing_slicing -Aclippy::cast_precision_loss -Aclippy::unreadable_literal -Dwarnings)
cargo fmt -p cursor -p keys -p tasks -p tasks-core -p files -p files-core -p icons -p look -p plugin -p settings -p shutter -p shutter-core -p taskbar -p viewer -p viewer-core -p screen -p words -p recorder -p photos -p editor -p editor-core -p picker -p winoxide --check
cargo clippy --workspace --all-targets --all-features -- "${LINTS[@]}"
CARGO_SUBCOMMAND=clippy ../lithe/tools/build-windows.sh --workspace --all-targets -- "${LINTS[@]}"
# gpui links xkbcommon; without its dev packages the runtime libraries do.
LIBS=$(mktemp -d); trap 'rm -rf "$LIBS"' EXIT
for l in xkbcommon xkbcommon-x11; do
  so=/usr/lib/x86_64-linux-gnu/lib$l.so.0
  [[ -e $so ]] && ln -s "$so" "$LIBS/lib$l.so"
done
LIBRARY_PATH="$LIBS" cargo test --workspace
