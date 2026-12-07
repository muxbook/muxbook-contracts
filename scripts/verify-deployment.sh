#!/usr/bin/env bash
# Checks that the Wasm running on a network is the one recorded in
# deployments/<network>.json, and (with --rebuild) that the recorded source
# commit still builds to the same hash.
#
#   scripts/verify-deployment.sh [network] [--rebuild]
#
# Needs: stellar CLI >= 30.0.1, jq, shasum or sha256sum. --rebuild also needs
# rustup and a clean git tree; it builds in a temporary worktree.
set -euo pipefail

NETWORK="testnet"
REBUILD=0
for arg in "$@"; do
  case "$arg" in
    --rebuild) REBUILD=1 ;;
    *) NETWORK="$arg" ;;
  esac
done

STELLAR="${STELLAR:-stellar}"
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
RECORD="$ROOT/deployments/$NETWORK.json"
[ -f "$RECORD" ] || { echo "no deployment record at $RECORD" >&2; exit 1; }

sha() { if command -v sha256sum >/dev/null; then sha256sum | cut -d' ' -f1; else shasum -a 256 | cut -d' ' -f1; fi; }

contract_id=$(jq -r .contract_id "$RECORD")
recorded=$(jq -r .wasm_hash "$RECORD")

onchain=$("$STELLAR" contract fetch --network "$NETWORK" --id "$contract_id" | sha)
echo "recorded  $recorded"
echo "on chain  $onchain"
[ "$onchain" = "$recorded" ] || { echo "MISMATCH: the deployed code is not the recorded code" >&2; exit 1; }

if [ "$REBUILD" -eq 1 ]; then
  commit=$(jq -r .source_commit "$RECORD")
  rust=$(jq -r .toolchain.rust "$RECORD")
  work=$(mktemp -d)
  trap 'git -C "$ROOT" worktree remove --force "$work" 2>/dev/null || true' EXIT
  git -C "$ROOT" worktree add --detach "$work" "$commit" >/dev/null
  (cd "$work" && RUSTUP_TOOLCHAIN="$rust" "$STELLAR" contract build >/dev/null)
  rebuilt=$(sha < "$work/target/wasm32v1-none/release/muxbook_omnibus.wasm")
  echo "rebuilt   $rebuilt (commit ${commit:0:8}, rust $rust)"
  [ "$rebuilt" = "$recorded" ] || { echo "MISMATCH: the source commit does not rebuild to the recorded hash" >&2; exit 1; }
fi
echo "ok: $contract_id on $NETWORK matches the record"
