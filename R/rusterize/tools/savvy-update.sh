#!/usr/bin/env bash
# Regenerate savvy bindings and docs after development

set -euo pipefail

pkg="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$pkg"
Rscript -e "savvy::savvy_update('${pkg}'); devtools::document('${pkg}')"

# savvy regenerates src/Makevars.win.in without two Windows fixes; re-apply them (tools/makevars-win.patch):
#  - -lsynchronization: needed by recent Rust std on windows-gnu (WaitOnAddress & co.)
#  - Windows ARM64: savvy hardcodes x86_64-pc-windows-gnu; use aarch64-pc-windows-gnullvm there
grep -q 'aarch64-pc-windows-gnullvm' src/Makevars.win.in ||
  patch -p1 src/Makevars.win.in < tools/makevars-win.patch
