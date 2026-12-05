//! # Muxbook omnibus account
//!
//! One smart account holds funds for many customers. Each customer gets a
//! `W…` address (a muxed contract address, CAP-84): this contract's `C…`
//! address plus the customer's 64-bit sub-account id.
//!
//! ## How money moves
//!
//! - **In:** anyone pays a customer's `W…` address with a token `transfer`.
//!   The token credits this contract's single balance and emits a `transfer`
//!   event with `to_muxed_id` = the customer's sub-account id. This contract
//!   is not called during a deposit, so it cannot see deposits; off-chain
//!   ledgers read them from the token's events.
//! - **Out:** operators call `payout` (or `queue_payout` for large amounts).
//!   Every outflow names the customer's `sub_id` in a contract event.
//! - **Between customers:** `book_transfer` records the move in an event; no
//!   tokens move.
//!
//! So every change to a customer's balance is on chain with their sub-account
//! id, and anyone can rebuild all balances from public events. The ledger
//! service in `muxbook-backend` does exactly that.
//!
//! ## What the contract enforces
//!
//! - Ed25519 signers with two roles (admin, operator) and a threshold each.
//! - The account authorizes calls to itself only, so funds can't leave
//!   through a direct token `transfer`.
//! - Per-token policies: a cap per payout, a rolling 24-hour limit, and a
//!   timelock for payouts above a set size.
//! - An emergency pause any operator can trigger; only admins can lift it.
//!
//! ## What it does not enforce
//!
//! The contract does not know each customer's balance, because deposits never
//! call it. The operator is trusted to pay a customer only what their
//! sub-account holds. The limits above cap the damage if an operator key is
//! misused, and the public event trail makes any misattribution visible.
#![no_std]

mod auth;
mod errors;
mod events;
mod storage;
mod types;

#[cfg(test)]
mod test;

use soroban_sdk::{
    auth::{Context, CustomAccountInterface},
    contract, contractimpl,
    crypto::Hash,
    panic_with_error, token, Address, BytesN, ContractExecutable, Env, Map, MuxedAddress, Vec,
};

pub use crate::errors::Error;
pub use crate::types::{PendingPayout, Role, SignerSig, SpendWindow, Thresholds, TokenPolicy};

/// The longest timelock a policy may set: 30 days.
const MAX_DELAY_SECONDS: u64 = 30 * 24 * 60 * 60;
/// Length of the rolling spend window: 24 hours.
const WINDOW_SECONDS: u64 = 24 * 60 * 60;

#[contract]
pub struct OmnibusAccount;

#[contractimpl]
impl OmnibusAccount {
    /// Creates the account with its first signers and thresholds.
    ///
    /// A key may appear only once across `admins` and `operators`.
    pub fn __constructor(
        env: Env,
        admins: Vec<BytesN<32>>,
        operators: Vec<BytesN<32>>,
        admin_threshold: u32,
        operator_threshold: u32,
    ) {
        let mut signers: Map<BytesN<32>, Role> = Map::new(&env);
        for key in admins.iter() {
            if signers.contains_key(key.clone()) {
                panic_with_error!(&env, Error::DuplicateSigner);
            }
            signers.set(key, Role::Admin);
        }
        for key in operators.iter() {
            if signers.contains_key(key.clone()) {
                panic_with_error!(&env, Error::DuplicateSigner);
            }
            signers.set(key, Role::Operator);
        }

        let thresholds = Thresholds {
            admin: admin_threshold,
            operator: operator_threshold,
        };
        if let Err(error) = storage::check_thresholds(&signers, &thresholds) {
            panic_with_error!(&env, error);
        }

        storage::set_signers(&env, &signers);
        storage::set_thresholds(&env, &thresholds);
        storage::set_paused(&env, false);
        storage::bump_instance(&env);
    }

    // ------------------------------------------------------------------
    // Operations (operator threshold)
    // ------------------------------------------------------------------

    /// Pays `amount` of `token` out of customer `sub_id`'s funds to `to`.
    ///
    /// `to` may be a `G…`, `C…`, `M…` or `W…` address. `reference` is an
    /// identifier chosen by the caller (for example a hash of a withdrawal
    /// request id) that ties the payout to off-chain records.
    ///
    /// Returns the payout id.
    pub fn payout(
        env: Env,
        sub_id: u64,
        token: Address,
        to: MuxedAddress,
        amount: i128,
        reference: BytesN<32>,
    ) -> Result<u64, Error> {
        env.current_contract_address().require_auth();
        storage::bump_instance(&env);
        ensure_not_paused(&env)?;

        let policy = enabled_policy(&env, &token)?;
        check_amount(amount, &policy)?;
        if amount > policy.delay_above {
            return Err(Error::MustQueue);
        }
        consume_daily_limit(&env, &token, &policy, amount)?;

        let id = storage::take_payout_id(&env);
        send(&env, &token, &to, amount);

        events::PayoutSent {
            token,
            sub_id,
            id,
            to: to.address(),
            to_muxed_id: to.id(),
            amount,
            reference,
        }
        .publish(&env);
        Ok(id)
    }

    /// Puts a payout in the timelocked queue. Required for amounts above the
    /// token's `delay_above`; allowed for any amount.
    ///
    /// After `delay_seconds`, anyone may call `execute_payout`. Until then,
    /// an operator or admin can `cancel_payout`.
    ///
    /// Returns the payout id.
    pub fn queue_payout(
        env: Env,
        sub_id: u64,
        token: Address,
        to: MuxedAddress,
        amount: i128,
        reference: BytesN<32>,
    ) -> Result<u64, Error> {
        env.current_contract_address().require_auth();
        storage::bump_instance(&env);
        ensure_not_paused(&env)?;

        let policy = enabled_policy(&env, &token)?;
        check_amount(amount, &policy)?;

        let id = storage::take_payout_id(&env);
        let release_at = env.ledger().timestamp() + policy.delay_seconds;
        let pending = PendingPayout {
            sub_id,
            token: token.clone(),
            to: to.clone(),
            amount,
            reference: reference.clone(),
            release_at,
        };
        storage::set_pending(&env, id, &pending);

        events::PayoutQueued {
            token,
            sub_id,
            id,
            to: to.address(),
            to_muxed_id: to.id(),
            amount,
            reference,
            release_at,
        }
        .publish(&env);
        Ok(id)
    }

    /// Sends a queued payout once its timelock has passed. Anyone may call
    /// this: the payout was approved when it was queued.
    ///
    /// The token's current policy still applies, so tightening a policy
    /// also holds back payouts already in the queue.
    pub fn execute_payout(env: Env, id: u64) -> Result<(), Error> {
        storage::bump_instance(&env);
        ensure_not_paused(&env)?;

        let pending = storage::pending(&env, id).ok_or(Error::PayoutNotFound)?;
        if env.ledger().timestamp() < pending.release_at {
            return Err(Error::NotYetReleasable);
        }

        let policy = enabled_policy(&env, &pending.token)?;
        if pending.amount > policy.max_per_payout {
            return Err(Error::AboveMaxPerPayout);
        }
        consume_daily_limit(&env, &pending.token, &policy, pending.amount)?;

        storage::remove_pending(&env, id);
        send(&env, &pending.token, &pending.to, pending.amount);

        events::PayoutSent {
            token: pending.token,
            sub_id: pending.sub_id,
            id,
            to: pending.to.address(),
            to_muxed_id: pending.to.id(),
            amount: pending.amount,
            reference: pending.reference,
        }
        .publish(&env);
        Ok(())
    }

    /// Cancels a queued payout. The funds stay in the account.
    pub fn cancel_payout(env: Env, id: u64) -> Result<(), Error> {
        env.current_contract_address().require_auth();
        storage::bump_instance(&env);

        let pending = storage::pending(&env, id).ok_or(Error::PayoutNotFound)?;
        storage::remove_pending(&env, id);

        events::PayoutCancelled {
            token: pending.token,
            sub_id: pending.sub_id,
            id,
            amount: pending.amount,
        }
        .publish(&env);
        Ok(())
    }

    /// Records a move of `amount` from customer `from_sub` to customer
    /// `to_sub`. No tokens move; the event keeps the public record complete.
    pub fn book_transfer(
        env: Env,
        from_sub: u64,
        to_sub: u64,
        token: Address,
        amount: i128,
        reference: BytesN<32>,
    ) -> Result<(), Error> {
        env.current_contract_address().require_auth();
        storage::bump_instance(&env);
        ensure_not_paused(&env)?;

        if from_sub == to_sub {
            return Err(Error::SameSubAccount);
        }
        if amount <= 0 {
            return Err(Error::InvalidAmount);
        }
        enabled_policy(&env, &token)?;

        events::BookTransfer {
            token,
            from_sub,
            to_sub,
            amount,
            reference,
        }
        .publish(&env);
        Ok(())
    }

    /// Stops payouts, queue execution and book transfers. Any operator can
    /// pause; only admins can unpause.
    pub fn pause(env: Env) -> Result<(), Error> {
        env.current_contract_address().require_auth();
        storage::bump_instance(&env);
        ensure_not_paused(&env)?;
        storage::set_paused(&env, true);
        events::Paused {}.publish(&env);
        Ok(())
    }

    // ------------------------------------------------------------------
    // Configuration (admin threshold)
    // ------------------------------------------------------------------

    pub fn unpause(env: Env) -> Result<(), Error> {
        env.current_contract_address().require_auth();
        storage::bump_instance(&env);
        if !storage::is_paused(&env) {
            return Err(Error::NotPaused);
        }
        storage::set_paused(&env, false);
        events::Unpaused {}.publish(&env);
        Ok(())
    }

    pub fn add_signer(env: Env, public_key: BytesN<32>, role: Role) -> Result<(), Error> {
        env.current_contract_address().require_auth();
        storage::bump_instance(&env);

        let mut signers = storage::signers(&env);
        if signers.contains_key(public_key.clone()) {
            return Err(Error::DuplicateSigner);
        }
        signers.set(public_key.clone(), role);
        storage::set_signers(&env, &signers);

        events::SignerAdded { public_key, role }.publish(&env);
        Ok(())
    }

    /// Removes a signer. Fails if the remaining signers could no longer meet
    /// the thresholds; lower the thresholds first.
    pub fn remove_signer(env: Env, public_key: BytesN<32>) -> Result<(), Error> {
        env.current_contract_address().require_auth();
        storage::bump_instance(&env);

        let mut signers = storage::signers(&env);
        if !signers.contains_key(public_key.clone()) {
            return Err(Error::SignerNotFound);
        }
        signers.remove(public_key.clone());
        if storage::check_thresholds(&signers, &storage::thresholds(&env)).is_err() {
            return Err(Error::WouldBreakThresholds);
        }
        storage::set_signers(&env, &signers);

        events::SignerRemoved { public_key }.publish(&env);
        Ok(())
    }

    pub fn set_thresholds(env: Env, admin: u32, operator: u32) -> Result<(), Error> {
        env.current_contract_address().require_auth();
        storage::bump_instance(&env);

        let thresholds = Thresholds { admin, operator };
        storage::check_thresholds(&storage::signers(&env), &thresholds)?;
        storage::set_thresholds(&env, &thresholds);

        events::ThresholdsChanged { admin, operator }.publish(&env);
        Ok(())
    }

    /// Enables payouts of `token` under `policy`, or replaces its policy.
    pub fn set_policy(env: Env, token: Address, policy: TokenPolicy) -> Result<(), Error> {
        env.current_contract_address().require_auth();
        storage::bump_instance(&env);

        let valid = policy.max_per_payout > 0
            && policy.daily_limit >= policy.max_per_payout
            && policy.delay_above >= 0
            && policy.delay_seconds <= MAX_DELAY_SECONDS;
        if !valid {
            return Err(Error::InvalidPolicy);
        }
        storage::set_policy(&env, &token, &policy);

        events::PolicySet { token, policy }.publish(&env);
        Ok(())
    }

    /// Disables payouts of `token`. Deposits still arrive; they just can't
    /// leave until a policy is set again.
    pub fn remove_policy(env: Env, token: Address) -> Result<(), Error> {
        env.current_contract_address().require_auth();
        storage::bump_instance(&env);

        enabled_policy(&env, &token)?;
        storage::remove_policy(&env, &token);

        events::PolicyRemoved { token }.publish(&env);
        Ok(())
    }

    /// Replaces this contract's code with an uploaded Wasm.
    pub fn upgrade(env: Env, wasm_hash: BytesN<32>) {
        env.current_contract_address().require_auth();
        env.deployer()
            .update_current_contract(ContractExecutable::Wasm(wasm_hash.clone()));
        events::Upgraded { wasm_hash }.publish(&env);
    }

    // ------------------------------------------------------------------
    // Read-only views
    // ------------------------------------------------------------------

    pub fn signers(env: Env) -> Map<BytesN<32>, Role> {
        storage::signers(&env)
    }

    pub fn thresholds(env: Env) -> Thresholds {
        storage::thresholds(&env)
    }

    pub fn is_paused(env: Env) -> bool {
        storage::is_paused(&env)
    }

    pub fn policy(env: Env, token: Address) -> Option<TokenPolicy> {
        storage::policy(&env, &token)
    }

    /// The current 24-hour window for `token`, as the next payout would see
    /// it (a window older than 24 hours reads as empty).
    pub fn spend_window(env: Env, token: Address) -> SpendWindow {
        current_window(&env, &token)
    }

    pub fn pending_payout(env: Env, id: u64) -> Option<PendingPayout> {
        storage::pending(&env, id)
    }
}

#[contractimpl(contracttrait)]
impl CustomAccountInterface for OmnibusAccount {
    type Signature = Vec<SignerSig>;
    type Error = Error;

    /// Called by the host for every `require_auth()` on this account.
    ///
    /// The host only calls this during auth checks, so it may not call
    /// `require_auth` on this contract itself (that would recurse).
    #[allow(non_snake_case)]
    fn __check_auth(
        env: Env,
        signature_payload: Hash<32>,
        signatures: Vec<SignerSig>,
        auth_contexts: Vec<Context>,
    ) -> Result<(), Error> {
        let signers = storage::signers(&env);
        let tally = auth::authenticate(&env, &signature_payload, &signatures, &signers)?;

        let thresholds = storage::thresholds(&env);
        let this_contract = env.current_contract_address();
        for context in auth_contexts.iter() {
            auth::authorize(&env, &this_contract, &context, &tally, &thresholds)?;
        }
        Ok(())
    }
}

// ----------------------------------------------------------------------
// Helpers
// ----------------------------------------------------------------------

fn ensure_not_paused(env: &Env) -> Result<(), Error> {
    if storage::is_paused(env) {
        Err(Error::Paused)
    } else {
        Ok(())
    }
}

/// The token's policy, or `TokenNotEnabled` if an admin hasn't set one.
fn enabled_policy(env: &Env, token: &Address) -> Result<TokenPolicy, Error> {
    storage::policy(env, token).ok_or(Error::TokenNotEnabled)
}

fn check_amount(amount: i128, policy: &TokenPolicy) -> Result<(), Error> {
    if amount <= 0 {
        return Err(Error::InvalidAmount);
    }
    if amount > policy.max_per_payout {
        return Err(Error::AboveMaxPerPayout);
    }
    Ok(())
}

/// The spend window as of now: a window that started 24 hours or more ago
/// is replaced by a fresh, empty one starting now.
fn current_window(env: &Env, token: &Address) -> SpendWindow {
    let now = env.ledger().timestamp();
    let window = storage::spend_window(env, token);
    if now >= window.started_at + WINDOW_SECONDS {
        SpendWindow {
            started_at: now,
            spent: 0,
        }
    } else {
        window
    }
}

/// Adds `amount` to the token's 24-hour total, or fails if that would pass
/// the daily limit.
fn consume_daily_limit(
    env: &Env,
    token: &Address,
    policy: &TokenPolicy,
    amount: i128,
) -> Result<(), Error> {
    let mut window = current_window(env, token);
    let new_total = window.spent + amount;
    if new_total > policy.daily_limit {
        return Err(Error::DailyLimitExceeded);
    }
    window.spent = new_total;
    storage::set_spend_window(env, token, &window);
    Ok(())
}

/// Moves tokens from this account to `to`. The token sees this contract as
/// the direct caller, so `from.require_auth()` passes without `__check_auth`.
fn send(env: &Env, token: &Address, to: &MuxedAddress, amount: i128) {
    token::TokenClient::new(env, token).transfer(&env.current_contract_address(), to, &amount);
}
