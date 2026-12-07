# Architecture

A guide to the code in `contracts/omnibus/src`, for someone about to change it.

## Files

| File | Holds |
|---|---|
| `lib.rs` | The contract: constructor, operations, configuration, views, and the `__check_auth` entry point |
| `auth.rs` | `authenticate` (verify signatures, count roles) and `authorize` (check the count against the function's threshold) |
| `storage.rs` | Every read and write of contract storage, each extending its own time-to-live |
| `types.rs` | `Role`, `Thresholds`, `TokenPolicy`, `SpendWindow`, `PendingPayout`, `SignerSig`, and the storage keys |
| `events.rs` | Every event the contract publishes |
| `errors.rs` | The error codes clients see |
| `test.rs` | All tests |

## A call, step by step

A payout request from the backend:

1. The backend builds a transaction calling `payout` on the account, and simulates it. The simulation says the account must authorize the call.
2. It signs the authorization payload with operator keys and attaches the signatures as `Vec<SignerSig>`, sorted by public key.
3. The host calls `__check_auth`. `authenticate` rejects empty, unsorted or duplicated signatures and keys that aren't current signers, verifies each ed25519 signature, and counts admins and total. `authorize` then checks every call being authorized: it must be a call to this account itself, to a function the table knows, with enough signatures for it.
4. `payout` runs: not paused, token has a policy, amount within the cap, not above the timelock threshold, inside the daily limit. It takes a payout id, transfers the tokens, and publishes `payout_sent` with the `sub_id`.

`execute_payout` is the only operation that needs no signatures: it can only send what an operator queued, after the timelock, under the current policy.

## Storage

| Key | Where | Contents |
|---|---|---|
| `Signers`, `Thresholds`, `Paused`, `NextPayoutId` | instance | Live and expire with the contract instance |
| `Policy(token)` | persistent | The token's limits |
| `Window(token)` | persistent | The current 24-hour spend window |
| `Pending(id)` | persistent | A queued payout |

Soroban expires entries that aren't touched, so every helper in `storage.rs` extends the entry it uses, and entry points call `bump_instance`. Muxed addresses are allowed in stored values (`PendingPayout.to`) but never in keys; the host forbids it.

## Where a rule lives

| Rule | Code |
|---|---|
| Who may call what | the function table in `auth.rs`; a new function must be added or it is refused |
| Payout limits | `check_amount`, `consume_daily_limit` in `lib.rs` |
| Timelock | `queue_payout` stores `release_at`; `execute_payout` checks it and re-checks the policy |
| Thresholds stay satisfiable | `storage::check_thresholds`, called when signers or thresholds change |
| Pause | `ensure_not_paused` on every outflow; `cancel_payout` deliberately skips it |

## Adding a function

1. Write it in `lib.rs`; call `env.current_contract_address().require_auth()` first if it needs signatures.
2. Add its name to the right list in `auth.rs`: operator or admin.
3. If it changes state others rely on, publish an event in `events.rs` and document it in [events.md](events.md).
4. Add a business-rule test and a `check_auth_*` test showing which role can call it.
5. If the change touches events, errors, function signatures or the signature format, read the breaking-change table in [CONTRIBUTING.md](../CONTRIBUTING.md) first.
