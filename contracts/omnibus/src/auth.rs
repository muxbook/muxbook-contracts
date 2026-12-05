//! The account's authorization rules, used by `__check_auth`.
//!
//! Soroban calls `__check_auth` whenever something calls `require_auth()` on
//! this contract's address. It happens in two steps here:
//!
//! 1. `authenticate`: verify each signature and count how many valid
//!    signatures came from admins and from all signers.
//! 2. `authorize`: for each call being authorized, check that the count meets
//!    the threshold for that function.
//!
//! The account only ever authorizes calls to *itself*. A transaction that
//! tries to use this account to authorize a call on another contract, such as
//! a direct `transfer` on a token, is rejected. Every outflow therefore goes
//! through `payout` or the payout queue, which always record the customer's
//! sub-account id.

use soroban_sdk::{auth::Context, crypto::Hash, Address, BytesN, Env, Map, Symbol, Vec};

use crate::errors::Error;
use crate::types::{Role, SignerSig, Thresholds};

/// How many valid signatures were presented, by role.
pub struct Tally {
    pub admins: u32,
    pub total: u32,
}

/// The kind of approval a function needs.
#[derive(PartialEq)]
enum Needs {
    /// `Thresholds::operator` signatures from any signer.
    Operator,
    /// `Thresholds::admin` signatures from admin signers.
    Admin,
}

/// Verifies every signature and counts valid signers by role.
///
/// Requirements: at least one signature, sorted by public key with no
/// duplicates, and every key must belong to a current signer. An invalid
/// ed25519 signature makes the host abort the whole call.
pub fn authenticate(
    env: &Env,
    payload: &Hash<32>,
    signatures: &Vec<SignerSig>,
    signers: &Map<BytesN<32>, Role>,
) -> Result<Tally, Error> {
    if signatures.is_empty() {
        return Err(Error::NoSignatures);
    }

    let mut tally = Tally {
        admins: 0,
        total: 0,
    };
    let mut previous: Option<BytesN<32>> = None;

    for sig in signatures.iter() {
        // Sorted and unique: each key must be strictly greater than the last.
        if let Some(prev) = &previous {
            if *prev >= sig.public_key {
                return Err(Error::SignaturesNotSorted);
            }
        }

        let role = match signers.get(sig.public_key.clone()) {
            Some(role) => role,
            None => return Err(Error::UnknownSigner),
        };

        env.crypto()
            .ed25519_verify(&sig.public_key, &payload.clone().into(), &sig.signature);

        tally.total += 1;
        if role == Role::Admin {
            tally.admins += 1;
        }
        previous = Some(sig.public_key.clone());
    }

    Ok(tally)
}

/// Checks one authorization context against the thresholds.
pub fn authorize(
    env: &Env,
    this_contract: &Address,
    context: &Context,
    tally: &Tally,
    thresholds: &Thresholds,
) -> Result<(), Error> {
    let call = match context {
        Context::Contract(call) => call,
        // Deploying contracts on this account's behalf is never allowed.
        _ => return Err(Error::ExternalCallDenied),
    };

    if call.contract != *this_contract {
        return Err(Error::ExternalCallDenied);
    }

    match needs(env, &call.fn_name) {
        Some(Needs::Operator) if tally.total >= thresholds.operator => Ok(()),
        Some(Needs::Operator) => Err(Error::NotEnoughOperatorSignatures),
        Some(Needs::Admin) if tally.admins >= thresholds.admin => Ok(()),
        Some(Needs::Admin) => Err(Error::NotEnoughAdminSignatures),
        None => Err(Error::UnknownFunction),
    }
}

/// Which approval each self-authorized function needs.
///
/// `pause` is an operator action so any operator can stop payouts in an
/// emergency; `unpause` needs admins.
fn needs(env: &Env, fn_name: &Symbol) -> Option<Needs> {
    const OPERATOR_FNS: [&str; 5] = [
        "payout",
        "queue_payout",
        "cancel_payout",
        "book_transfer",
        "pause",
    ];
    const ADMIN_FNS: [&str; 7] = [
        "add_signer",
        "remove_signer",
        "set_thresholds",
        "set_policy",
        "remove_policy",
        "unpause",
        "upgrade",
    ];

    for name in OPERATOR_FNS {
        if *fn_name == Symbol::new(env, name) {
            return Some(Needs::Operator);
        }
    }
    for name in ADMIN_FNS {
        if *fn_name == Symbol::new(env, name) {
            return Some(Needs::Admin);
        }
    }
    None
}
