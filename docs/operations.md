# Operations runbook

Procedures for the people who run an omnibus account. Commands use [muxbook-backend](https://github.com/muxbook/muxbook-backend)'s admin CLI (`npm run admin -- …`) because it signs for the custom account; the Stellar CLI cannot sign `__check_auth` signatures for this contract. Read [threat-model.md](threat-model.md) first.

## Before relying on any procedure

Rehearse it on testnet with throwaway keys. A threshold that cannot be met leaves the account stuck, and there is no recovery path outside the contract.

## Incident: something looks wrong

1. **Pause.** Any operator key can do it: `npm run admin -- pause`. Outflows stop (payouts, queueing, executing, book transfers). Deposits still arrive, and queued payouts can still be cancelled.
2. **Find the cause.** Open Reconciliation in the console, or `GET /v1/reconciliations`. A mismatch means the ledger and the chain disagree; the `difference` says by how much and in which direction. Check Chain events for payouts nobody requested.
3. **Contain.** Cancel queued payouts you did not intend (`POST /v1/payouts/:id/cancel`, or an operator calling `cancel_payout`). If an operator key may be stolen, rotate it (below) before unpausing: only admins can unpause.
4. **Resume.** With the admin threshold, `npm run admin -- unpause`.

A stolen operator key can pay out only up to the per-payout cap and daily limit, and only from the token policies set. Lower them while you investigate: `npm run admin -- set-policy <token> --max … --daily … --delay-above … --delay-seconds …`.

## Rotate an operator key

Add the new key first, then remove the old one. Never remove before the new key works.

```bash
npm run admin -- add-signer <new G… or hex> operator
# switch the backend's OPERATOR_SECRETS to the new key and confirm a small payout works
npm run admin -- remove-signer <old G… or hex>
npm run admin -- info          # check signers and thresholds
```

`remove-signer` is refused if it would leave fewer signers than a threshold needs.

## Rotate an admin key

Same order. With an admin threshold of 2 you need both current admins' secrets in `ADMIN_SECRETS` for each step, so schedule it when both are available.

```bash
npm run admin -- add-signer <new admin> admin
npm run admin -- remove-signer <old admin>
```

Changing who the admins are changes who can upgrade the contract. Do it in person, and update the key inventory.

## Change limits or add a token

```bash
npm run admin -- set-policy <token> --max 1000 --daily 5000 --delay-above 250 --delay-seconds 300
npm run admin -- remove-policy <token>      # disables payouts of that token
```

Amounts are in whole tokens. Raising limits needs the admin threshold, so it is a deliberate act; lowering them needs the same. Add the token to the backend's `WATCH_TOKENS` so deposits are indexed.

## Upgrade the contract

An upgrade replaces the code that guards customer funds. Treat it as the highest-risk change.

1. Build with the pinned toolchain: `stellar contract build`. Review the diff since the deployed commit, and have someone else review it.
2. Test the new code against a copy of the deployment on testnet, including `upgrade` itself.
3. Upload: `stellar contract upload --wasm target/wasm32v1-none/release/muxbook_omnibus.wasm --source <fee payer> --network <network>`. It prints the hash and changes nothing yet.
4. Check the hash against what your reviewers built, from the same commit and Rust version.
5. Pause outflows.
6. Upgrade: `npm run admin -- upgrade <hash>`. It needs the admin threshold.
7. Verify on chain and update the record: set `wasm_hash`, `source_commit`, `deployed_ledger` and the toolchain in `deployments/<network>.json`, then run `scripts/verify-deployment.sh <network> --rebuild`.
8. Unpause after a reconciliation matches.

Storage layout changes need a migration plan before step 6; the contract has no migration function.

## Key custody

- Keep admin keys offline and in different hands. The threshold, not the count, is the protection.
- Operator keys live on the backend host. Use as few as the operator threshold needs, and keep the fee payer separate: it pays fees and holds no customer funds.
- Keep an inventory of which key is which, who holds it, and when it was last checked.
- Never reuse a key from another project or deployment.

## Routine checks

- Reconciliation matched, at a recent ledger.
- Indexer lag low and healthy (`/health`, `/v1/metrics`).
- No failed webhooks.
- Suspense empty or explained.
- The deployed Wasm still matches the record: `scripts/verify-deployment.sh <network>`.
- Contract storage kept alive: every call extends the entries it touches to about 30 days (tested in `using_the_account_extends_the_life_of_what_it_touches`). Signers and thresholds are instance storage, extended by any call; policies and queued payouts are persistent entries, extended when read or written. If the account will sit idle for weeks, make a cheap call such as `pause` then `unpause` is not needed: any operator call that touches the instance is enough, and an archived entry can be restored with `stellar contract restore`.
