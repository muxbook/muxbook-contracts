# Threat model

What the omnibus account defends against, what it leaves to the operator, and where a compromise stops. Read it with [SECURITY.md](../SECURITY.md). The code has not been audited.

## What is trusted

- **The operator keys.** They authorize payouts and book transfers. The contract cannot tell whether a payout matches what a customer is owed: deposits never call it, so it does not know customer balances.
- **The admin keys.** They change signers, thresholds, token policies and the contract code. Admin threshold signatures can do anything the contract allows, including `upgrade`.
- **The token contracts.** A token that misreports balances or blocks transfers can break the books. Stellar Asset Contracts are the tested case.

## Attackers and what stops them

| Attacker | Can do | Stopped by |
|---|---|---|
| One stolen operator key (threshold 1) | Pay out up to the per-payout, daily and timelock limits to any address, naming any customer | The daily limit caps the loss per 24 hours; payouts above the delay threshold wait in a queue; any operator or admin can pause or cancel queued payouts; every payout names a `sub_id` and emits an event the backend reconciles |
| Operator key plus a malicious backend | Same as above, plus hiding it in the off-chain ledger | The public events and the token balance are the record; an independent indexer sees the mismatch |
| One stolen admin key (threshold 2) | Pause the account, and sign operator-level calls, since admin signatures count toward the operator threshold | Admin-only changes need two admins; an admin key alone cannot raise limits or upgrade |
| Stolen admin threshold of keys | Raise limits, add signers, upgrade | Nothing in the contract. This is the root of trust: keep admin keys offline, separate people, separate hardware |
| Anyone, no keys | Pay to deposit addresses; call `execute_payout` once the timelock passed | `execute_payout` re-checks the current policy and the pause flag and only sends what was queued; it cannot change a payout |
| A payer using a plain `C…` address | Send funds that belong to no customer | The backend books them to suspense until an operator assigns them |
| A replayed or reordered signature | Reuse a signed authorization | Soroban's authorization payload covers the call, arguments, nonce and expiry; signatures must be sorted and unique |
| A direct token `transfer` from the account | Move funds without a `sub_id` | `__check_auth` only authorizes calls to the account itself, so an authorization for another contract is rejected |

## Rules that hold the model together

1. Every outflow carries a `sub_id` and emits an event.
2. Configuration needs the admin threshold; the operator threshold cannot change it.
3. Limits apply when a payout executes, not only when it is queued.
4. Pause stops outflows but never blocks cancelling a queued payout.
5. Only the account itself is authorized: there is no path for it to call another contract with its own authority except the token calls it makes itself.

These are the rules [CONTRIBUTING.md](../CONTRIBUTING.md) tells contributors to preserve, and each has a test.

## Not defended

- Compromise of the admin threshold.
- A malicious or buggy token contract.
- Loss of too many keys: if fewer signers remain than a threshold, the account is stuck. Set thresholds below the number of keys and keep backups.
- Operators paying out more than a customer is owed, within the limits. The backend refuses this, but the contract cannot check it.
- Contract storage expiring if nobody touches the account for a long time; the contract extends its entries on use, so keep it active or extend them.
