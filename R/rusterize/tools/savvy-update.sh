#!/usr/bin/env bash
# Regenerate savvy bindings and docs after development

set -euo pipefail

pkg="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$pkg"
Rscript -e "savvy::savvy_update('${pkg}'); devtools::document('${pkg}')"

# savvy regenerates src/Makevars.win.in without the `synchronization` import lib, which
# recent Rust std needs on windows-gnu (WaitOnAddress & co.). Re-add it, idempotently.
grep -q -- '-lsynchronization' src/Makevars.win.in ||
  sed -i 's/-lntdll/-lntdll -lsynchronization/' src/Makevars.win.in
