# Integrating with the omnibus account

For a team that wants to accept customer deposits at `W…` addresses and pay out from one account, without running Muxbook's backend. (The backend does all of this for you; this page is what it does.)

## 1. Give each customer an address

A customer's deposit address is the account's `C…` id plus a 64-bit number you assign. With the JavaScript SDK:

```ts
import { encodeMuxedContractAddress } from "@stellar/stellar-sdk";

const address = encodeMuxedContractAddress(OMNIBUS_CONTRACT_ID, "42"); // W…
```

Use a counter, never a customer-visible or guessable value that you might reuse. Number 0 is not a customer: payers who send to the plain `C…` address have no id, and you should book them as unassigned.

## 2. Read deposits from token events

Nothing calls the account when a customer is paid. Read the token contract's events instead (`getEvents` on Stellar RPC), filtered to topics `[transfer, *, <omnibus C…>, **]`, `[mint, <omnibus C…>, **]` and `[clawback, <omnibus C…>, **]`. A transfer's data is a map `{ amount, to_muxed_id }`, or a bare amount when the payer used a plain address. `to_muxed_id` is the customer's number. See [events.md](events.md).

RPC keeps events for a limited time, so index continuously and store your own cursor. Apply each event once, keyed by its id.

## 3. Pay out

Call `payout(sub_id, token, to, amount, reference)` on the account, authorized by operator signatures:

| Argument | Value |
|---|---|
| `sub_id` | The customer paying; it appears in the event |
| `token` | The token contract id |
| `to` | A `G…`, `C…`, `M…` or `W…` address |
| `amount` | Base units, at most the token's `delay_above` (use `queue_payout` for more) |
| `reference` | 32 bytes you choose, for example a hash of your withdrawal id |

Check the customer's balance in your own ledger first: the contract cannot. The account is a custom account, so the transaction's authorization entry carries `Vec<{ public_key, signature }>` sorted by public key. In the SDK, sign the entry with `authorizeEntry` and a callback that returns that vector; [`end_to_end_payout_with_real_signatures`](../contracts/omnibus/src/test.rs) shows the payload, and the backend's `src/stellar/accountAuth.ts` does it in TypeScript.

Make the withdrawal idempotent on your side: derive `reference` from your withdrawal id, and look for an existing `payout_sent` or `payout_queued` event with that reference before retrying a transaction whose outcome you don't know.

## 4. Large payouts

Amounts above the policy's `delay_above` need `queue_payout`. It returns an id and emits `payout_queued` with `release_at`. After that time anyone can call `execute_payout(id)`; before it, an operator or admin can `cancel_payout(id)`. Treat the amount as reserved for the customer while it waits.

## 5. Reconcile

Daily or continuously: sum your customer balances, unassigned deposits and queued payouts, and compare with the token's `balance(<omnibus C…>)`, read at the same ledger your index has reached. If they differ, stop paying out (any operator can `pause`) and investigate. The formulas are at the end of [events.md](events.md).

## What to decide before mainnet

- Who holds the admin keys and how many are needed (the thresholds), and where they are kept.
- The policy per token: per-payout cap, daily limit, delay threshold and delay.
- Who watches the reconciliation and who may pause.
- An independent audit of this contract and of your own integration.
