//! Events the contract publishes.
//!
//! Deposits are not here: when someone pays a customer's `W…` address, the
//! token contract itself emits a `transfer` event whose topics name this
//! contract and whose data carries `to_muxed_id` (CAP-67 / CAP-84).
//!
//! Every way money leaves a customer's sub-account is here, always with the
//! `sub_id`. Together with the token's deposit events, that lets anyone
//! rebuild every customer's balance from public chain data.
//!
//! The first topic of each event is its name in snake_case, for example
//! `payout_sent`. Fields marked `#[topic]` follow it; the rest form the data
//! map.

use soroban_sdk::{contractevent, Address, BytesN};

use crate::types::{Role, TokenPolicy};

/// A payout left the account (immediately, or after its timelock).
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PayoutSent {
    #[topic]
    pub token: Address,
    #[topic]
    pub sub_id: u64,
    pub id: u64,
    pub to: Address,
    pub to_muxed_id: Option<u64>,
    pub amount: i128,
    pub reference: BytesN<32>,
}

/// A large payout entered the timelocked queue. The funds are still in the
/// account; off-chain ledgers should treat them as reserved.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PayoutQueued {
    #[topic]
    pub token: Address,
    #[topic]
    pub sub_id: u64,
    pub id: u64,
    pub to: Address,
    pub to_muxed_id: Option<u64>,
    pub amount: i128,
    pub reference: BytesN<32>,
    pub release_at: u64,
}

/// A queued payout was cancelled before it was executed.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PayoutCancelled {
    #[topic]
    pub token: Address,
    #[topic]
    pub sub_id: u64,
    pub id: u64,
    pub amount: i128,
}

/// Value moved between two customers inside the account. No tokens move on
/// chain; the event exists so the public record stays complete.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BookTransfer {
    #[topic]
    pub token: Address,
    pub from_sub: u64,
    pub to_sub: u64,
    pub amount: i128,
    pub reference: BytesN<32>,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SignerAdded {
    #[topic]
    pub public_key: BytesN<32>,
    pub role: Role,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SignerRemoved {
    #[topic]
    pub public_key: BytesN<32>,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ThresholdsChanged {
    pub admin: u32,
    pub operator: u32,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PolicySet {
    #[topic]
    pub token: Address,
    pub policy: TokenPolicy,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PolicyRemoved {
    #[topic]
    pub token: Address,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Paused {}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Unpaused {}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Upgraded {
    pub wasm_hash: BytesN<32>,
}
