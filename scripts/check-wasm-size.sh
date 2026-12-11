#!/usr/bin/env bash
# Fails if the built contract is larger than the budget. Soroban limits a
# contract to 128 KiB; we hold ourselves to far less so growth is noticed.
#
#   scripts/check-wasm-size.sh [wasm file] [max bytes]
set -euo pipefail

wasm="${1:-target/wasm32v1-none/release/muxbook_omnibus.wasm}"
max="${2:-40000}"

[ -f "$wasm" ] || { echo "no such file: $wasm (run: stellar contract build)" >&2; exit 2; }
size=$(wc -c < "$wasm" | tr -d ' ')

echo "$wasm: $size bytes (budget $max, network limit 131072)"
if [ "$size" -gt "$max" ]; then
  echo "over budget: raise the budget in a commit that says why" >&2
  exit 1
fi
