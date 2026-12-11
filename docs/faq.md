# Questions integrators ask

**Do customers need a memo?** No. Each customer has a `W…` address: the omnibus account plus a sub-account id (CAP-84). A plain token `transfer` to it carries the id in the token's own event, and the backend credits that customer.

**What if someone pays an id we never registered?** The funds arrive in the omnibus account. The backend books them to suspense until you assign them with `book_transfer`, or refund them.

**Does the contract hold per-customer balances?** No. Customer balances are an off-chain ledger rebuilt from chain events. The contract holds the pooled funds and enforces limits on how much can leave. See [architecture.md](architecture.md).

**What stops one stolen operator key from draining the account?** The per-payout cap, the rolling 24-hour limit and the timelock on large payouts, all per token and all changeable only by admins. A single operator key can also be removed by admins at once. See [threat-model.md](threat-model.md).

**Who can execute a queued payout?** Anyone, once its release time has passed. The destination and amount were fixed when it was queued, so executing it needs no trust. Cancelling needs an operator or admin.

**Can a payout be sent to another exchange's `W…` address?** Yes. The destination's sub-account id is kept, so the other exchange can credit its own customer.

**Does pausing stop deposits?** No. Deposits are token transfers into the account and cannot be refused. Pause stops payouts, queue execution and book transfers; queued payouts can still be cancelled.

**What happens if the contract sits unused for a long time?** Its storage entries expire unless extended. Every call extends what it touches to about 30 days; see [operations.md](operations.md) for restoring an archived entry.

**How do I know the deployed contract is the code in this repo?** Run `scripts/verify-deployment.sh testnet --rebuild`. It rebuilds the recorded commit with the recorded Rust version and compares hashes with the chain.

**How big is the contract?** About 26 KB against a network limit of 128 KiB. CI fails above 40,000 bytes (`scripts/check-wasm-size.sh`).
