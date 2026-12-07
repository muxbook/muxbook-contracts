# Event reference

Everything that changes a customer's balance is a public event, so any indexer can rebuild the books. This page lists them as they appear on the wire. The source of truth is [`events.rs`](../contracts/omnibus/src/events.rs); a change there is a breaking change (see [CONTRIBUTING](../CONTRIBUTING.md)).

An event has topics (the first is its name in snake_case, then the fields marked topic) and a data map holding the other fields. Amounts are `i128` base units; ids are `u64`.

## Money events

| Event | Topics after the name | Data | Meaning |
|---|---|---|---|
| `payout_sent` | `token`, `sub_id` | `id`, `to`, `to_muxed_id`, `amount`, `reference` | A payout left the account, immediately or after its timelock |
| `payout_queued` | `token`, `sub_id` | `id`, `to`, `to_muxed_id`, `amount`, `reference`, `release_at` | A payout entered the queue; the funds stay in the account but belong to no sub-account until sent or cancelled |
| `payout_cancelled` | `token`, `sub_id` | `id`, `amount` | A queued payout was cancelled; the funds return to the sub-account |
| `book_transfer` | `token` | `from_sub`, `to_sub`, `amount`, `reference` | Value moved between two sub-accounts; no tokens move |

`to` is the base `G…` or `C…` address; `to_muxed_id` is set when the destination was an `M…` or `W…` address. `reference` is 32 bytes chosen by the caller. The backend derives it from its idempotency key, which is how it matches an event to the request that caused it.

A queued payout produces `payout_queued` and then one of `payout_sent` (same `id`) or `payout_cancelled`.

## Deposits are not here

A deposit to a `W…` address never calls the contract. The token emits its own event, and an indexer reads the destination sub-account from it:

| Token event | Topics | Data |
|---|---|---|
| `transfer` | `from`, `to` (the omnibus `C…`), asset | `{ amount, to_muxed_id }`, or a bare amount when the payer used a plain address |
| `mint` | `to`, asset | same shape; the issuer paying in |
| `clawback` | `from` (the omnibus `C…`), asset | amount; the issuer took funds out |

A deposit without `to_muxed_id` belongs to no customer. The backend books it to suspense (sub-account 0) until someone assigns it.

## Configuration events

| Event | Topics after the name | Data |
|---|---|---|
| `signer_added` | `public_key` | `role` |
| `signer_removed` | `public_key` | |
| `thresholds_changed` | | `admin`, `operator` |
| `policy_set` | `token` | `policy` (`max_per_payout`, `daily_limit`, `delay_above`, `delay_seconds`) |
| `policy_removed` | `token` | |
| `paused`, `unpaused` | | |
| `upgraded` | | `wasm_hash` |

## Rebuilding a balance

For one sub-account and token, in ledger order:

```
+ deposits to the sub-account (token transfer/mint events with to_muxed_id = sub_id)
- payout_sent where it was not queued first
- payout_queued
+ payout_cancelled
- book_transfer where from_sub = sub_id
+ book_transfer where to_sub = sub_id
```

The sum over all sub-accounts, suspense and queued payouts equals the token balance of the account. [`muxbook-backend`](https://github.com/muxbook/muxbook-backend) checks this on every reconciliation.
