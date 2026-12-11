# Changelog

Notable changes to the contract and its tooling. The contract is pre-release: until a version is audited and tagged, treat any change to events, error codes, function signatures or the signature format as breaking (see [CONTRIBUTING.md](CONTRIBUTING.md)).

## Unreleased

### Contract

- Omnibus account with multisig custom-account authorization (admin and operator roles with thresholds), per-token policies (per-payout cap, rolling 24-hour limit, timelock above a threshold), pause, signer and threshold management, and upgrade.
- Payouts to `G…`, `C…`, `M…` and `W…` destinations, each naming the customer's `sub_id` in an event; `book_transfer` for moves between customers.
- 50 tests, a resource ceiling for common calls, including real ed25519 authorization, boundary cases, event assertions and a randomized check that limits hold.

### Tooling

- `scripts/deploy-testnet.sh` creates the `muxbook-*` identities, refuses to run if any key is shared with another identity, deploys, and sets thresholds.
- `scripts/verify-deployment.sh` checks the Wasm on a network against `deployments/<network>.json`, and with `--rebuild` rebuilds the recorded commit with the recorded Rust version.
- `scripts/check-wasm-size.sh` holds the built Wasm to a size budget.
- CI formats, lints, tests, builds with Stellar CLI 30.0.1 and verifies the testnet deployment.

### Deployments

- Testnet: `CBDG2VD2A6KRCA5Z3VNBTPV5YBDUXR4MAQJ5LYSABBABPHR54NOBX6X6`, Wasm `612d1c00…0143`, built from `f78b341` with Rust 1.98.0.

### Documentation

- Architecture, event reference, threat model, integration guide, operations runbook, security policy.
