# muxbook-contracts

Soroban contracts for **Muxbook**: one smart account that holds funds for many customers, where each customer is paid at their own `W…` address.

`W…` addresses are muxed contract addresses, added to Stellar in Protocol 30 ("Bell", [CAP-84](https://github.com/stellar/stellar-protocol/blob/master/core/cap-0084.md)). A `W…` address is a contract's `C…` address plus a 64-bit id. Payments to it land in the contract's single balance, and the token's `transfer` event records the id. Exchanges, ramps, payment companies and custodial wallets can give every customer a deposit address without memos and without one account per customer.

Muxbook has three repos:

| Repo | What it is |
|---|---|
| **muxbook-contracts** (this repo) | The omnibus smart account |
| [muxbook-backend](https://github.com/muxbook/muxbook-backend) | Event indexer, double-entry customer ledger, reconciliation, REST API, webhooks, payout signer |
| [muxbook-frontend](https://github.com/muxbook/muxbook-frontend) | Operations console |

## How money moves

```
            customer 42 pays W…(C, 42)              operator calls payout(42, …)
 payer ───────────────────────────────▶  C  ───────────────────────────────────▶ recipient
            token emits                  │           contract emits
            transfer{to: C,              │           payout_sent{sub_id: 42, …}
                     to_muxed_id: 42}    │
                                         │  book_transfer(1 → 2): event only
```

- **In.** Anyone pays a customer's `W…` address. The contract is not called: the token credits the contract's balance and emits `transfer` with `to_muxed_id`.
- **Out.** Operators call `payout`, or `queue_payout` for large amounts. Every outflow emits an event with the customer's `sub_id`.
- **Between customers.** `book_transfer` emits an event; no tokens move.

Every change to every customer's balance is therefore on chain with its sub-account id. Anyone can rebuild all balances from public events and check that they add up to the contract's token balance.

## What the contract enforces

| Rule | Detail |
|---|---|
| Signers | Ed25519 keys with a role: `Admin` or `Operator` |
| Thresholds | Operations need `operator` signatures from any signers; configuration needs `admin` signatures from admins |
| Self-only authorization | The account authorizes calls to itself only. A direct token `transfer` from the account is rejected, so every outflow carries a `sub_id` |
| Token policies | A token can't be paid out until an admin sets its policy: a cap per payout, a rolling 24-hour limit, and a size above which payouts must wait in a timelocked queue |
| Timelock | Queued payouts can be cancelled by an operator or admin until `delay_seconds` pass, then anyone can execute them |
| Pause | Any operator can pause outflows; only admins can unpause |

The contract does **not** know each customer's balance, because deposits never call it. The operator is trusted to pay customers only what their sub-accounts hold. The limits cap the damage a misused operator key can do, and the public event trail makes misattribution visible. `muxbook-backend` refuses payouts larger than the customer's ledger balance.

## Functions

| Function | Who | What |
|---|---|---|
| `payout(sub_id, token, to, amount, reference)` | operators | Pays out up to `delay_above`; `to` may be `G…`, `C…`, `M…` or `W…` |
| `queue_payout(…)` | operators | Queues any payout up to `max_per_payout` |
| `execute_payout(id)` | anyone | Sends a queued payout after its timelock |
| `cancel_payout(id)` | operators | Cancels a queued payout |
| `book_transfer(from_sub, to_sub, token, amount, reference)` | operators | Records an internal move |
| `pause()` / `unpause()` | operators / admins | Stops and resumes outflows |
| `add_signer`, `remove_signer`, `set_thresholds` | admins | Signer management |
| `set_policy(token, policy)`, `remove_policy(token)` | admins | Enables and limits a token |
| `upgrade(wasm_hash)` | admins | Replaces the contract code |
| `signers`, `thresholds`, `is_paused`, `policy`, `spend_window`, `pending_payout` | anyone | Views |

## Events

Topics come first, then the data map.

| Event | Topics | Data |
|---|---|---|
| `payout_sent` | `token`, `sub_id` | `id`, `to`, `to_muxed_id`, `amount`, `reference` |
| `payout_queued` | `token`, `sub_id` | `id`, `to`, `to_muxed_id`, `amount`, `reference`, `release_at` |
| `payout_cancelled` | `token`, `sub_id` | `id`, `amount` |
| `book_transfer` | `token` | `from_sub`, `to_sub`, `amount`, `reference` |
| `signer_added`, `signer_removed`, `thresholds_changed`, `policy_set`, `policy_removed`, `paused`, `unpaused`, `upgraded` | | configuration changes |

Deposits are the token's own events: `transfer` with topics `[transfer, from, to, asset]` and data `{amount, to_muxed_id}`, or `mint` when the issuer pays.

The full list, with how to rebuild a balance from it, is in [docs/events.md](docs/events.md).

## Signing

`__check_auth` expects the signature to be a list of `{ public_key: BytesN<32>, signature: BytesN<64> }`, sorted by public key with no duplicates. Each signs the standard Soroban authorization payload. `muxbook-backend` builds these for payouts and admin changes; [`src/test.rs`](contracts/omnibus/src/test.rs) shows the payload construction in Rust (`end_to_end_payout_with_real_signatures`).

## Build and test

Requires Stellar CLI **30.0.1 or later** (Protocol 30). Rust is pinned to 1.98.0 in [`rust-toolchain.toml`](rust-toolchain.toml); rustup installs it, with the `wasm32v1-none` target, the first time you build.

```bash
cargo test                 # 50 tests, including a payout signed with real ed25519 keys
stellar contract build     # target/wasm32v1-none/release/muxbook_omnibus.wasm
```

The Rust version is part of the contract's metadata, so building with a different compiler gives a different Wasm hash even when the code is the same.

## Deploy to testnet

```bash
STELLAR=/path/to/stellar scripts/deploy-testnet.sh
```

The script creates CLI identities `muxbook-deployer` (funded), `muxbook-admin-1`, `muxbook-admin-2` and `muxbook-operator-1`, then deploys with 2-of-2 admins and a 1-signature operator threshold. Enable a token afterwards with the backend's admin CLI.

### Current testnet deployment

| | |
|---|---|
| Omnibus account | [`CBDG2VD2A6KRCA5Z3VNBTPV5YBDUXR4MAQJ5LYSABBABPHR54NOBX6X6`](https://stellar.expert/explorer/testnet/contract/CBDG2VD2A6KRCA5Z3VNBTPV5YBDUXR4MAQJ5LYSABBABPHR54NOBX6X6) |
| Wasm hash | `612d1c00c477eefc6567be832078f289452e668983e733a0e6062180d9fd0143` |
| Enabled token | Native XLM SAC `CDLZFC3SYJYDZT7K67VZ75HPJVIEUVNIXF47ZG2FB2RMQQVU2HHGCYSC`: max 1000 XLM per payout, 5000 XLM per day, payouts above 250 XLM wait 300 s ([`set_policy` tx](https://stellar.expert/explorer/testnet/tx/64bb950b9c49f18f69debe632dd26d4b1269ab6c1890fffac66013af48dff48a)) |

The backend README lists a full testnet run against this deployment: deposits to `W…` addresses, immediate and timelocked payouts, a cancellation, and a book transfer, each with its transaction.

### Verify the deployment

[`deployments/testnet.json`](deployments/testnet.json) records the contract id, the Wasm hash, the commit it was built from, the toolchain, and the signers it was deployed with. CI's `verify-testnet-deployment` job rebuilds that commit and checks that the result matches both the recorded hash and the Wasm fetched from the network. To check it yourself:

```bash
scripts/verify-deployment.sh testnet --rebuild
```

It fetches the Wasm from the network, then rebuilds the recorded commit in a temporary worktree with the recorded Rust version, and fails if either hash differs from the record. Without `--rebuild` it only checks the chain. The same steps by hand:

```bash
git checkout f78b341b83b4687ef32cf53c89659ddc2deea7bb
RUSTUP_TOOLCHAIN=1.98.0 stellar contract build
shasum -a 256 target/wasm32v1-none/release/muxbook_omnibus.wasm
stellar contract fetch --network testnet --id CBDG2VD2A6KRCA5Z3VNBTPV5YBDUXR4MAQJ5LYSABBABPHR54NOBX6X6 | shasum -a 256
```

Both hashes should be `612d1c00…0143`. Read the live signers with `stellar contract invoke --network testnet --id CBDG2VD2… --send=no -- signers`.

## Security

The code has not been audited. Running an account? [docs/operations.md](docs/operations.md) covers incidents, key rotation and upgrades. [docs/threat-model.md](docs/threat-model.md) says what the contract defends against and what it leaves to the operator; report vulnerabilities as described in [SECURITY.md](SECURITY.md).

## Token compatibility

Stellar Asset Contracts support `W…` destinations natively. A custom SEP-41 token works if its `transfer` takes `to: MuxedAddress` and emits `to_muxed_id` as CAP-67 describes; tokens whose `transfer` takes a plain `Address` reject `M…` and `W…` destinations.

## Contributing

Start with [docs/architecture.md](docs/architecture.md), a tour of the code; building an integration? Read [docs/integration.md](docs/integration.md) and the [FAQ](docs/faq.md). Changes are listed in [CHANGELOG.md](CHANGELOG.md). See [CONTRIBUTING.md](CONTRIBUTING.md): setup, what counts as a breaking change, the rules the contract must keep, and how tests are written.

## License

[Apache-2.0](LICENSE)
