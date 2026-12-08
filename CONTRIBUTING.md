# Contributing to muxbook-contracts

Thanks for helping. This repo holds the omnibus smart account that every Muxbook deployment trusts with customer funds, so changes are reviewed for safety first and features second.

## Set up

- Rust through rustup. `rust-toolchain.toml` pins 1.98.0 with the `wasm32v1-none` target, and rustup installs both on first use.
- Stellar CLI **30.0.1 or later** (Protocol 30). Older CLIs can't build `soroban-sdk` 30 contracts.

Change the pinned Rust version only in its own pull request: it changes the Wasm hash, and the hash recorded for the next deployment must come from the pinned toolchain.

```bash
cargo test                                 # all tests
cargo fmt --all && cargo clippy --all-targets -- -D warnings
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps   # docs must build without warnings
stellar contract build                     # target/wasm32v1-none/release/muxbook_omnibus.wasm
```

CI runs the same four steps on every pull request.

## What counts as a breaking change

Other repos depend on this contract's surface, so treat these as public API:

| Surface | Why it matters |
|---|---|
| Event names, topics and data fields (`src/events.rs`) | `muxbook-backend` rebuilds every customer balance from them. Renaming a field silently breaks the ledger |
| Error codes (`src/errors.rs`) | The backend maps codes to names. Add new codes; never renumber or reuse old ones |
| Function names and argument order | Signed authorization entries name them |
| The `SignerSig` signature format | Every signer's tooling builds it |

If a change needs one of these to move, open an issue first.

## Rules the contract must keep

- **Every outflow carries a `sub_id`.** `__check_auth` only authorizes calls to the account itself; don't add a path that lets the account authorize a direct token call.
- **Configuration needs admins.** New configuration functions go in the admin list in `src/auth.rs`, and `authorize` must reject anything it doesn't know.
- **No muxed addresses in storage keys.** The host forbids them; values are fine.
- **Limits apply at execution time.** Queued payouts are re-checked against the current policy when executed.

## Tests

- Business-rule tests use `setup()` and `env.mock_all_auths()`.
- Authorization tests (`check_auth_*`) call `__check_auth` with real ed25519 signatures; add one for any new function to show which role can call it.
- Read `env.events().all()` right after the call under test: it only holds the last invocation's events.
- Name tests after the behaviour they pin down (`queued_payouts_can_be_cancelled_while_paused`).

## Deploying

`scripts/deploy-testnet.sh` creates `muxbook-*` CLI identities and refuses to deploy if any of them shares a key with another identity in your keystore. Use keys that belong to this deployment only; never reuse a key from another project.

After a deployment or upgrade, update `deployments/testnet.json` with the contract id, Wasm hash, source commit and ledger, so CI keeps checking that the code on chain is the code in this repo.

## Commits and pull requests

- One-line commit messages in the imperative ("Test queue cap…", "Reject …").
- Keep pull requests focused, and say in the description which rule or test covers the change.

## Security

Please don't open public issues for vulnerabilities. Email the maintainers listed on the [muxbook organisation](https://github.com/muxbook) profile, or use GitHub's private vulnerability reporting on this repo.
