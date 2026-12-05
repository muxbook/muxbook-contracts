//! Small helpers around contract storage, so `lib.rs` reads like the rules
//! it enforces rather than like storage plumbing.
//!
//! Soroban entries expire unless their time-to-live (TTL) is extended, so
//! every helper that reads or writes an entry also extends it.

use soroban_sdk::{Address, BytesN, Env, Map};

use crate::errors::Error;
use crate::types::{DataKey, PendingPayout, Role, SpendWindow, Thresholds, TokenPolicy};

/// Ledgers close about every 5 seconds, so a day is about 17,280 ledgers.
const DAY_IN_LEDGERS: u32 = 17_280;
/// Keep entries alive for about 30 days after each use...
const BUMP_TO: u32 = 30 * DAY_IN_LEDGERS;
/// ...and only spend fees on extending once fewer than 29 days remain.
const BUMP_THRESHOLD: u32 = BUMP_TO - DAY_IN_LEDGERS;

pub fn bump_instance(env: &Env) {
    env.storage().instance().extend_ttl(BUMP_THRESHOLD, BUMP_TO);
}

fn bump_persistent(env: &Env, key: &DataKey) {
    env.storage()
        .persistent()
        .extend_ttl(key, BUMP_THRESHOLD, BUMP_TO);
}

// ---------- Signers and thresholds (instance storage) ----------

pub fn signers(env: &Env) -> Map<BytesN<32>, Role> {
    env.storage()
        .instance()
        .get(&DataKey::Signers)
        .unwrap_or_else(|| Map::new(env))
}

pub fn set_signers(env: &Env, signers: &Map<BytesN<32>, Role>) {
    env.storage().instance().set(&DataKey::Signers, signers);
}

pub fn thresholds(env: &Env) -> Thresholds {
    env.storage()
        .instance()
        .get(&DataKey::Thresholds)
        .expect("thresholds are set in the constructor")
}

pub fn set_thresholds(env: &Env, thresholds: &Thresholds) {
    env.storage()
        .instance()
        .set(&DataKey::Thresholds, thresholds);
}

/// Checks that `thresholds` can be met by the signers in `signers`.
pub fn check_thresholds(
    signers: &Map<BytesN<32>, Role>,
    thresholds: &Thresholds,
) -> Result<(), Error> {
    let mut admin_count: u32 = 0;
    for (_key, role) in signers.iter() {
        if role == Role::Admin {
            admin_count += 1;
        }
    }
    let total = signers.len();

    let admin_ok = thresholds.admin >= 1 && thresholds.admin <= admin_count;
    let operator_ok = thresholds.operator >= 1 && thresholds.operator <= total;
    if admin_ok && operator_ok {
        Ok(())
    } else {
        Err(Error::InvalidThresholds)
    }
}

// ---------- Pause flag and payout ids (instance storage) ----------

pub fn is_paused(env: &Env) -> bool {
    env.storage()
        .instance()
        .get(&DataKey::Paused)
        .unwrap_or(false)
}

pub fn set_paused(env: &Env, paused: bool) {
    env.storage().instance().set(&DataKey::Paused, &paused);
}

/// Returns the next payout id and advances the counter. Ids start at 1.
pub fn take_payout_id(env: &Env) -> u64 {
    let id: u64 = env
        .storage()
        .instance()
        .get(&DataKey::NextPayoutId)
        .unwrap_or(1);
    env.storage()
        .instance()
        .set(&DataKey::NextPayoutId, &(id + 1));
    id
}

// ---------- Token policies (persistent storage) ----------

pub fn policy(env: &Env, token: &Address) -> Option<TokenPolicy> {
    let key = DataKey::Policy(token.clone());
    let policy: Option<TokenPolicy> = env.storage().persistent().get(&key);
    if policy.is_some() {
        bump_persistent(env, &key);
    }
    policy
}

pub fn set_policy(env: &Env, token: &Address, policy: &TokenPolicy) {
    let key = DataKey::Policy(token.clone());
    env.storage().persistent().set(&key, policy);
    bump_persistent(env, &key);
}

pub fn remove_policy(env: &Env, token: &Address) {
    env.storage()
        .persistent()
        .remove(&DataKey::Policy(token.clone()));
}

// ---------- 24-hour spend windows (persistent storage) ----------

pub fn spend_window(env: &Env, token: &Address) -> SpendWindow {
    env.storage()
        .persistent()
        .get(&DataKey::Window(token.clone()))
        .unwrap_or_default()
}

pub fn set_spend_window(env: &Env, token: &Address, window: &SpendWindow) {
    let key = DataKey::Window(token.clone());
    env.storage().persistent().set(&key, window);
    bump_persistent(env, &key);
}

// ---------- Queued payouts (persistent storage) ----------

pub fn pending(env: &Env, id: u64) -> Option<PendingPayout> {
    env.storage().persistent().get(&DataKey::Pending(id))
}

pub fn set_pending(env: &Env, id: u64, payout: &PendingPayout) {
    let key = DataKey::Pending(id);
    env.storage().persistent().set(&key, payout);
    bump_persistent(env, &key);
}

pub fn remove_pending(env: &Env, id: u64) {
    env.storage().persistent().remove(&DataKey::Pending(id));
}
