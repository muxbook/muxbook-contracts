#!/usr/bin/env bash
# Builds the omnibus account and deploys it to testnet.
#
# Creates four CLI identities if they don't exist yet:
#   muxbook-deployer    pays fees (funded by friendbot)
#   muxbook-admin-1/2   admin signers (threshold 2)
#   muxbook-operator-1  operator signer (threshold 1)
#
# Usage: scripts/deploy-testnet.sh
# Env:   STELLAR=/path/to/stellar  (needs Stellar CLI 30.0.1 or later)
set -euo pipefail

STELLAR="${STELLAR:-stellar}"
NETWORK="${NETWORK:-testnet}"
WASM="target/wasm32v1-none/release/muxbook_omnibus.wasm"

cd "$(dirname "$0")/.."

version=$("$STELLAR" --version | head -1 | awk '{print $2}')
major=${version%%.*}
if [ "$major" -lt 30 ]; then
  echo "Stellar CLI $version found; Protocol 30 contracts need 30.0.1 or later." >&2
  exit 1
fi

ensure_identity() {
  local name=$1 fund=${2:-}
  if ! "$STELLAR" keys address "$name" >/dev/null 2>&1; then
    if [ -n "$fund" ]; then
      "$STELLAR" keys generate "$name" --network "$NETWORK" --fund
    else
      "$STELLAR" keys generate "$name"
    fi
  fi
}

# Raw 32-byte ed25519 public key, hex encoded, for a CLI identity.
public_key_hex() {
  "$STELLAR" strkey decode "$("$STELLAR" keys address "$1")" \
    | sed -n 's/.*"public_key_ed25519": "\([0-9a-f]*\)".*/\1/p'
}

ensure_identity muxbook-deployer fund
ensure_identity muxbook-admin-1
ensure_identity muxbook-admin-2
ensure_identity muxbook-operator-1

# Muxbook's keys must belong to Muxbook alone. Stop if any muxbook-* address
# is also held by another identity in the keystore (another project's key, or
# an identity created from the same seed).
ensure_unshared_keys() {
  local ours="" theirs="" name address
  for name in $("$STELLAR" keys ls); do
    address=$("$STELLAR" keys address "$name" 2>/dev/null) || continue
    if [[ "$name" == muxbook-* ]]; then
      ours+="$address"$'\n'
    else
      theirs+="$address"$'\n'
    fi
  done
  ours=$(printf '%s' "$ours" | sort)
  theirs=$(printf '%s' "$theirs" | sort)
  if [ -n "$(printf '%s\n' "$ours" | uniq -d)" ] || [ -n "$(comm -12 <(printf '%s\n' "$ours") <(printf '%s\n' "$theirs"))" ]; then
    echo "A muxbook-* key is shared with another identity; generate fresh keys before deploying." >&2
    exit 1
  fi
}
ensure_unshared_keys

"$STELLAR" contract build

admins="[\"$(public_key_hex muxbook-admin-1)\",\"$(public_key_hex muxbook-admin-2)\"]"
operators="[\"$(public_key_hex muxbook-operator-1)\"]"

contract_id=$("$STELLAR" contract deploy \
  --wasm "$WASM" \
  --source muxbook-deployer \
  --network "$NETWORK" \
  --alias muxbook-omnibus \
  -- \
  --admins "$admins" \
  --operators "$operators" \
  --admin_threshold 2 \
  --operator_threshold 1)

echo
echo "Omnibus account: $contract_id"
echo "Next: enable a token with the backend's admin CLI (see muxbook-backend README)."
