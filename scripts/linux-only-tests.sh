#!/usr/bin/env bash
# Runs the tests that exist only outside Windows. Everything else is tested on Windows.
# usage: bash scripts/linux-only-tests.sh [--list]
set -euo pipefail
cd "$(dirname "$0")/.."
export LC_ALL=C.UTF-8
names=$(grep -rhE -A4 '^ *#\[cfg\((unix|not\(windows\)|target_os = "linux")\)\]' crates --include='*.rs' \
  | awk '/^ *#\[test\]/ { t = 1 } /fn / { if (t) { sub(/.*fn /, ""); sub(/\(.*/, ""); print } t = 0 } /^--/ { t = 0 }' | sort -u)
want=$(printf '%s\n' "$names" | grep -c .)
if [ "$want" -lt 10 ]; then echo "Found only $want tests; the search is broken."; exit 1; fi
if [ "${1:-}" = --list ]; then printf '%s\n' "$names"; exit 0; fi
code=0
# shellcheck disable=SC2086
cargo test --locked --workspace --no-fail-fast -- $names 2>&1 | tee linux-tests.txt || code=$?
passed=$(awk '/^test result/ { for (i = 2; i <= NF; i++) if ($i ~ /^passed/) n += $(i - 1) } END { print n + 0 }' linux-tests.txt)
echo "linux-only: wanted $want passed $passed" | tee -a "${GITHUB_STEP_SUMMARY:-/dev/null}"
[ "$code" -eq 0 ] && [ "$passed" -ge "$want" ]
