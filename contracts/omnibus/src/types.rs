//! Data types the contract stores or receives.
//!
//! Every type here is a `#[contracttype]`, which means the SDK knows how to
//! turn it into an on-chain value (`ScVal`) and back.

use soroban_sdk::{contracttype, Address, BytesN, MuxedAddress};

/// What a signer key is allowed to do.
///
/// - `Admin` keys change configuration (signers, thresholds, token policies)
///   and can also do everything an operator can.
/// - `Operator` keys run day-to-day operations: payouts, the payout queue,
///   book transfers and the emergency pause.
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Role {
    Admin,
    Operator,
}

/// How many valid signatures each kind of action needs.
///
/// - `admin`: number of `Admin` signatures for configuration changes.
/// - `operator`: number of signatures (from any signer) for operations.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Thresholds {
    pub admin: u32,
    pub operator: u32,
}

/// Limits that apply to every payout of one token.
///
/// A token can only be paid out once an admin has set a policy for it.
/// Amounts are in the token's smallest unit (stroops for 7-decimal assets).
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TokenPolicy {
    /// Largest single payout allowed, queued or not.
    pub max_per_payout: i128,
    /// Largest total paid out in any 24-hour window.
    pub daily_limit: i128,
    /// Payouts strictly above this amount must go through the timelocked
    /// queue (`queue_payout`), so admins have time to cancel them.
    pub delay_above: i128,
    /// How long a queued payout waits before anyone can execute it.
    pub delay_seconds: u64,
}

/// Tracks how much of a token has been paid out in the current 24-hour window.
#[contracttype]
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct SpendWindow {
    /// Ledger timestamp (seconds) when the current window started.
    pub started_at: u64,
    /// Amount paid out since `started_at`.
    pub spent: i128,
}

/// A large payout waiting out its timelock.
///
/// `to` keeps the full destination, including a muxed id when the
/// destination is an `M…` or `W…` address. CAP-84 forbids muxed addresses
/// in storage *keys*; storing one inside a value like this is allowed.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PendingPayout {
    pub sub_id: u64,
    pub token: Address,
    pub to: MuxedAddress,
    pub amount: i128,
    pub reference: BytesN<32>,
    pub release_at: u64,
}

/// One signature inside the authorization payload for this account.
///
/// Signatures must be sorted by `public_key` (ascending, no duplicates).
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SignerSig {
    pub public_key: BytesN<32>,
    pub signature: BytesN<64>,
}

/// Storage keys.
///
/// Instance storage (lives and expires with the contract instance):
/// `Signers`, `Thresholds`, `Paused`, `NextPayoutId`.
///
/// Persistent storage (one ledger entry each): `Policy`, `Window`, `Pending`.
#[contracttype]
#[derive(Clone)]
pub enum DataKey {
    Signers,
    Thresholds,
    Paused,
    NextPayoutId,
    Policy(Address),
    Window(Address),
    Pending(u64),
}
