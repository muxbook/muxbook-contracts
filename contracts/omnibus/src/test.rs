#![cfg(test)]
//! Tests for the omnibus account.
//!
//! Most tests use `env.mock_all_auths()` so they can focus on the business
//! rules. The `check_auth_*` tests call `__check_auth` directly with real
//! ed25519 signatures, and `end_to_end_payout_with_real_signatures` runs a
//! whole payout with no mocking at all.
extern crate std;

use std::string::ToString;

use ed25519_dalek::{Keypair, Signer};
use rand::{rngs::StdRng, Rng, SeedableRng};
use soroban_sdk::{
    auth::{Context, ContractContext},
    testutils::{Address as _, BytesN as _, Events as _, Ledger as _, MuxedAddress as _},
    token::{StellarAssetClient, TokenClient},
    vec,
    xdr::{
        self, HashIdPreimage, HashIdPreimageSorobanAuthorization, InvokeContractArgs, Limits,
        ScVal, SorobanAddressCredentials, SorobanAuthorizationEntry, SorobanAuthorizedFunction,
        SorobanAuthorizedInvocation, SorobanCredentials, StringM, VecM, WriteXdr,
    },
    Address, Bytes, BytesN, Env, Event as _, IntoVal, MuxedAddress, Symbol, TryFromVal, Val, Vec,
};

use crate::events;
use crate::{Error, OmnibusAccount, OmnibusAccountClient, Role, SignerSig, TokenPolicy};

// ----------------------------------------------------------------------
// Fixtures
// ----------------------------------------------------------------------

/// Two admin keys and two operator keys, generated from a fixed seed so the
/// tests are repeatable.
struct Keys {
    admins: [Keypair; 2],
    operators: [Keypair; 2],
}

fn keys() -> Keys {
    let mut rng = StdRng::seed_from_u64(7);
    Keys {
        admins: [Keypair::generate(&mut rng), Keypair::generate(&mut rng)],
        operators: [Keypair::generate(&mut rng), Keypair::generate(&mut rng)],
    }
}

fn public_key(env: &Env, key: &Keypair) -> BytesN<32> {
    BytesN::from_array(env, &key.public.to_bytes())
}

struct Setup<'a> {
    env: Env,
    keys: Keys,
    account: OmnibusAccountClient<'a>,
    token: Address,
    token_client: TokenClient<'a>,
    token_admin: StellarAssetClient<'a>,
}

const POLICY: TokenPolicy = TokenPolicy {
    max_per_payout: 10_000,
    daily_limit: 15_000,
    delay_above: 5_000,
    delay_seconds: 3_600,
};

/// An account with 2 admins (threshold 2) and 2 operators (threshold 1),
/// a Stellar Asset Contract token with a policy, and 100,000 units of it
/// already in the account.
fn setup<'a>() -> Setup<'a> {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(1_000_000);

    let keys = keys();
    let admins = vec![
        &env,
        public_key(&env, &keys.admins[0]),
        public_key(&env, &keys.admins[1]),
    ];
    let operators = vec![
        &env,
        public_key(&env, &keys.operators[0]),
        public_key(&env, &keys.operators[1]),
    ];
    let account_id = env.register(OmnibusAccount, (admins, operators, 2_u32, 1_u32));
    let account = OmnibusAccountClient::new(&env, &account_id);

    let issuer = Address::generate(&env);
    let sac = env.register_stellar_asset_contract_v2(issuer);
    let token = sac.address();
    let token_client = TokenClient::new(&env, &token);
    let token_admin = StellarAssetClient::new(&env, &token);
    token_admin.mint(&account_id, &100_000);

    account.set_policy(&token, &POLICY);

    Setup {
        env,
        keys,
        account,
        token,
        token_client,
        token_admin,
    }
}

fn reference(env: &Env, n: u8) -> BytesN<32> {
    BytesN::from_array(env, &[n; 32])
}

// ----------------------------------------------------------------------
// Constructor
// ----------------------------------------------------------------------

#[test]
fn constructor_stores_signers_and_thresholds() {
    let s = setup();
    let signers = s.account.signers();
    assert_eq!(signers.len(), 4);
    assert_eq!(
        signers.get(public_key(&s.env, &s.keys.admins[0])),
        Some(Role::Admin)
    );
    assert_eq!(
        signers.get(public_key(&s.env, &s.keys.operators[1])),
        Some(Role::Operator)
    );
    let thresholds = s.account.thresholds();
    assert_eq!((thresholds.admin, thresholds.operator), (2, 1));
    assert!(!s.account.is_paused());
}

/// Deploys with the given shape and returns the contract error it panicked
/// with, or None if it deployed.
fn constructor_error(
    admins: usize,
    operators: usize,
    admin_t: u32,
    operator_t: u32,
) -> Option<u32> {
    use std::panic::{catch_unwind, AssertUnwindSafe};
    let env = Env::default();
    let ids = |n: usize| {
        let mut out = Vec::new(&env);
        for _ in 0..n {
            out.push_back(BytesN::<32>::random(&env));
        }
        out
    };
    let (a, o) = (ids(admins), ids(operators));
    let result = catch_unwind(AssertUnwindSafe(|| {
        env.register(OmnibusAccount, (a, o, admin_t, operator_t));
    }));
    result.err().map(|payload| {
        let text = payload
            .downcast_ref::<std::string::String>()
            .cloned()
            .or_else(|| payload.downcast_ref::<&str>().map(|s| (*s).into()))
            .unwrap_or_default();
        // "HostError: Error(Contract, #N)"
        text.split("Contract, #")
            .nth(1)
            .and_then(|rest| rest.split(')').next())
            .and_then(|n| n.parse().ok())
            .unwrap_or(0)
    })
}

#[test]
fn constructor_rejects_thresholds_that_could_never_be_met() {
    let invalid = Error::InvalidThresholds as u32;
    // Valid shapes deploy.
    assert_eq!(constructor_error(1, 0, 1, 1), None);
    assert_eq!(constructor_error(2, 3, 2, 5), None);
    // No admins: nothing could ever change the configuration.
    assert_eq!(constructor_error(0, 2, 1, 1), Some(invalid));
    // A zero threshold would let anyone authorize.
    assert_eq!(constructor_error(2, 1, 0, 1), Some(invalid));
    assert_eq!(constructor_error(2, 1, 2, 0), Some(invalid));
    // More signatures than there are signers.
    assert_eq!(constructor_error(2, 1, 3, 1), Some(invalid));
    assert_eq!(constructor_error(2, 1, 2, 4), Some(invalid));
}

#[test]
#[should_panic(expected = "Error(Contract, #1)")]
fn constructor_rejects_admin_threshold_above_admin_count() {
    let env = Env::default();
    let k = keys();
    let admins = vec![&env, public_key(&env, &k.admins[0])];
    let operators = vec![&env, public_key(&env, &k.operators[0])];
    env.register(OmnibusAccount, (admins, operators, 2_u32, 1_u32));
}

#[test]
#[should_panic(expected = "Error(Contract, #2)")]
fn constructor_rejects_duplicate_keys() {
    let env = Env::default();
    let k = keys();
    let key = public_key(&env, &k.admins[0]);
    let admins = vec![&env, key.clone()];
    let operators = vec![&env, key];
    env.register(OmnibusAccount, (admins, operators, 1_u32, 1_u32));
}

// ----------------------------------------------------------------------
// Deposits: the token, not this contract, records the sub-account id
// ----------------------------------------------------------------------

#[test]
fn deposit_to_w_address_credits_account_and_emits_muxed_id() {
    let s = setup();
    let customer_w = MuxedAddress::new(&s.account.address, 42);
    assert!(customer_w.to_strkey().to_string().starts_with('W'));

    let payer = Address::generate(&s.env);
    s.token_admin.mint(&payer, &700);
    s.token_client.transfer(&payer, &customer_w, &700);
    // Tests only keep the events of the latest call, so read them first.
    let all = s.env.events().all();

    // One balance, held by the contract's C… address.
    assert_eq!(s.token_client.balance(&s.account.address), 100_700);

    // The token's transfer event carries the sub-account id in `to_muxed_id`.
    let last = all.events().last().expect("transfer event");
    let xdr::ContractEventBody::V0(body) = &last.body;
    assert_eq!(
        body.topics[0],
        ScVal::Symbol("transfer".try_into().unwrap())
    );
    let ScVal::Map(Some(map)) = &body.data else {
        panic!("muxed transfers carry a map: {:?}", body.data)
    };
    let muxed_id = map
        .iter()
        .find(|entry| entry.key == ScVal::Symbol("to_muxed_id".try_into().unwrap()))
        .map(|entry| entry.val.clone());
    assert_eq!(muxed_id, Some(ScVal::U64(42)));
}

// ----------------------------------------------------------------------
// Payouts
// ----------------------------------------------------------------------

#[test]
fn payout_sends_tokens_and_records_sub_id() {
    let s = setup();
    let recipient = Address::generate(&s.env);
    let to: MuxedAddress = recipient.clone().into();

    let id = s
        .account
        .payout(&42, &s.token, &to, &4_000, &reference(&s.env, 1));
    let own_events = s.env.events().all().filter_by_contract(&s.account.address);

    assert_eq!(id, 1);
    assert_eq!(s.token_client.balance(&recipient), 4_000);
    assert_eq!(s.token_client.balance(&s.account.address), 96_000);

    let expected = events::PayoutSent {
        token: s.token.clone(),
        sub_id: 42,
        id: 1,
        to: recipient,
        to_muxed_id: None,
        amount: 4_000,
        reference: reference(&s.env, 1),
    };
    assert_eq!(own_events, [expected.to_xdr(&s.env, &s.account.address)]);
}

#[test]
fn payout_to_another_w_address_keeps_the_destination_id() {
    let s = setup();
    // Another exchange's omnibus account, paid at its customer id 9.
    let other_exchange = s.env.register(
        OmnibusAccount,
        (
            vec![&s.env, public_key(&s.env, &s.keys.admins[0])],
            Vec::<BytesN<32>>::new(&s.env),
            1_u32,
            1_u32,
        ),
    );
    let to = MuxedAddress::new(&other_exchange, 9);

    s.account
        .payout(&42, &s.token, &to, &1_000, &reference(&s.env, 2));
    let own_events = s.env.events().all().filter_by_contract(&s.account.address);

    assert_eq!(s.token_client.balance(&other_exchange), 1_000);
    let expected = events::PayoutSent {
        token: s.token.clone(),
        sub_id: 42,
        id: 1,
        to: other_exchange,
        to_muxed_id: Some(9),
        amount: 1_000,
        reference: reference(&s.env, 2),
    };
    assert_eq!(own_events, [expected.to_xdr(&s.env, &s.account.address)]);
}

#[test]
fn payout_requires_the_accounts_own_authorization() {
    let s = setup();
    let to: MuxedAddress = Address::generate(&s.env).into();
    s.account
        .payout(&1, &s.token, &to, &10, &reference(&s.env, 3));

    let auths = s.env.auths();
    assert_eq!(auths.len(), 1);
    assert_eq!(auths[0].0, s.account.address);
}

#[test]
fn payout_rejects_tokens_without_a_policy() {
    let s = setup();
    let other_token = s
        .env
        .register_stellar_asset_contract_v2(Address::generate(&s.env))
        .address();
    let to: MuxedAddress = Address::generate(&s.env).into();
    let result = s
        .account
        .try_payout(&1, &other_token, &to, &10, &reference(&s.env, 4));
    assert_eq!(result, Err(Ok(Error::TokenNotEnabled)));
}

#[test]
fn payout_rejects_zero_and_oversized_amounts() {
    let s = setup();
    let to: MuxedAddress = Address::generate(&s.env).into();
    assert_eq!(
        s.account
            .try_payout(&1, &s.token, &to, &0, &reference(&s.env, 5)),
        Err(Ok(Error::InvalidAmount))
    );
    assert_eq!(
        s.account
            .try_payout(&1, &s.token, &to, &10_001, &reference(&s.env, 5)),
        Err(Ok(Error::AboveMaxPerPayout))
    );
}

#[test]
fn payout_above_delay_threshold_must_be_queued() {
    let s = setup();
    let to: MuxedAddress = Address::generate(&s.env).into();
    assert_eq!(
        s.account
            .try_payout(&1, &s.token, &to, &5_001, &reference(&s.env, 6)),
        Err(Ok(Error::MustQueue))
    );
}

#[test]
fn daily_limit_is_enforced_and_resets_after_24_hours() {
    let s = setup();
    let to: MuxedAddress = Address::generate(&s.env).into();

    // 3 × 5,000 = 15,000 reaches the daily limit exactly.
    for n in 0..3 {
        s.account
            .payout(&1, &s.token, &to, &5_000, &reference(&s.env, n));
    }
    assert_eq!(
        s.account
            .try_payout(&1, &s.token, &to, &1, &reference(&s.env, 9)),
        Err(Ok(Error::DailyLimitExceeded))
    );
    assert_eq!(s.account.spend_window(&s.token).spent, 15_000);

    // One second short of 24 hours: still blocked.
    s.env.ledger().set_timestamp(1_000_000 + 86_399);
    assert_eq!(
        s.account
            .try_payout(&1, &s.token, &to, &1, &reference(&s.env, 9)),
        Err(Ok(Error::DailyLimitExceeded))
    );

    // At 24 hours a new window starts.
    s.env.ledger().set_timestamp(1_000_000 + 86_400);
    assert_eq!(s.account.spend_window(&s.token).spent, 0);
    s.account
        .payout(&1, &s.token, &to, &5_000, &reference(&s.env, 10));
    assert_eq!(s.account.spend_window(&s.token).spent, 5_000);
}

#[test]
fn payout_limits_are_inclusive_at_their_boundaries() {
    let s = setup();
    let to: MuxedAddress = Address::generate(&s.env).into();

    // Exactly `delay_above` is still an immediate payout.
    s.account.payout(
        &1,
        &s.token,
        &to,
        &POLICY.delay_above,
        &reference(&s.env, 40),
    );

    // Exactly `max_per_payout` is allowed, but only through the queue.
    assert_eq!(
        s.account.try_payout(
            &1,
            &s.token,
            &to,
            &POLICY.max_per_payout,
            &reference(&s.env, 41)
        ),
        Err(Ok(Error::MustQueue))
    );
    let id = s.account.queue_payout(
        &1,
        &s.token,
        &to,
        &POLICY.max_per_payout,
        &reference(&s.env, 41),
    );
    assert_eq!(s.account.pending_payout(&id).unwrap().amount, 10_000);
}

#[test]
fn a_payout_larger_than_the_balance_fails_and_changes_nothing() {
    let s = setup();
    let to: MuxedAddress = Address::generate(&s.env).into();
    // A second token with a policy, but only 3,000 in the account.
    let poor_token = s
        .env
        .register_stellar_asset_contract_v2(Address::generate(&s.env))
        .address();
    StellarAssetClient::new(&s.env, &poor_token).mint(&s.account.address, &3_000);
    s.account.set_policy(&poor_token, &POLICY);

    assert!(s
        .account
        .try_payout(&1, &poor_token, &to, &5_000, &reference(&s.env, 42))
        .is_err());
    assert_eq!(
        TokenClient::new(&s.env, &poor_token).balance(&s.account.address),
        3_000
    );
    assert_eq!(s.account.spend_window(&poor_token).spent, 0);
}

#[test]
fn token_policies_and_spend_windows_are_independent() {
    let s = setup();
    let to: MuxedAddress = Address::generate(&s.env).into();

    let other = s
        .env
        .register_stellar_asset_contract_v2(Address::generate(&s.env))
        .address();
    StellarAssetClient::new(&s.env, &other).mint(&s.account.address, &50_000);
    let tight = TokenPolicy {
        max_per_payout: 100,
        daily_limit: 100,
        delay_above: 100,
        delay_seconds: 60,
    };
    s.account.set_policy(&other, &tight);

    // Spending the other token's whole day does not touch this token's.
    s.account
        .payout(&1, &other, &to, &100, &reference(&s.env, 50));
    assert_eq!(
        s.account
            .try_payout(&1, &other, &to, &1, &reference(&s.env, 51)),
        Err(Ok(Error::DailyLimitExceeded))
    );
    assert_eq!(s.account.spend_window(&s.token).spent, 0);
    s.account
        .payout(&1, &s.token, &to, &5_000, &reference(&s.env, 52));
    assert_eq!(s.account.spend_window(&other).spent, 100);

    // Removing one token's policy leaves the other usable.
    s.account.remove_policy(&other);
    assert_eq!(
        s.account
            .try_payout(&1, &other, &to, &1, &reference(&s.env, 53)),
        Err(Ok(Error::TokenNotEnabled))
    );
    s.account
        .payout(&1, &s.token, &to, &1, &reference(&s.env, 54));
}

/// Runs a few hundred random operations and checks the rules that must
/// hold after every one: tokens are conserved, no 24-hour window is over the
/// daily limit, and the account never pays out while paused.
#[test]
fn random_operations_never_break_the_limits() {
    let s = setup();
    let mut rng = StdRng::seed_from_u64(2026);
    let recipient = Address::generate(&s.env);
    let to: MuxedAddress = recipient.clone().into();
    let mut now = 1_000_000_u64;
    let mut queued: std::vec::Vec<u64> = std::vec::Vec::new();

    for step in 0..300_u32 {
        let paused = s.account.is_paused();
        match rng.gen_range(0, 7) {
            0 | 1 => {
                let amount = rng.gen_range(1, 6_001_i128);
                let r = s.account.try_payout(
                    &1,
                    &s.token,
                    &to,
                    &amount,
                    &reference(&s.env, (step % 250) as u8),
                );
                if r.is_ok() {
                    assert!(!paused, "paid out while paused at step {step}");
                    assert!(amount <= POLICY.delay_above);
                }
            }
            2 => {
                let amount = rng.gen_range(1, 11_001_i128);
                if let Ok(Ok(id)) =
                    s.account
                        .try_queue_payout(&2, &s.token, &to, &amount, &reference(&s.env, 1))
                {
                    assert!(amount <= POLICY.max_per_payout);
                    queued.push(id);
                }
            }
            3 => {
                if let Some(id) = queued.pop() {
                    if s.account.try_execute_payout(&id).is_ok() {
                        assert!(!paused);
                    } else if rng.gen_bool(0.5) {
                        s.account.cancel_payout(&id);
                    } else {
                        queued.push(id);
                    }
                }
            }
            4 => now += rng.gen_range(0, 40_000),
            5 => {
                if paused {
                    s.account.unpause();
                } else if rng.gen_bool(0.2) {
                    s.account.pause();
                }
            }
            _ => {}
        }
        s.env.ledger().set_timestamp(now);

        // Tokens are conserved.
        assert_eq!(
            s.token_client.balance(&s.account.address) + s.token_client.balance(&recipient),
            100_000,
            "tokens leaked at step {step}"
        );
        // The contract's own window total never passes the limit.
        assert!(s.account.spend_window(&s.token).spent <= POLICY.daily_limit);
    }
    // Something real happened.
    assert!(s.token_client.balance(&recipient) > 0);
}

// ----------------------------------------------------------------------
// Timelocked queue
// ----------------------------------------------------------------------

#[test]
fn queued_payout_waits_for_its_timelock_then_anyone_can_execute() {
    let s = setup();
    // Queue to a muxed destination, so the stored PendingPayout holds a
    // muxed address (allowed in values, not in keys).
    let recipient = Address::generate(&s.env);
    let to = MuxedAddress::new(&recipient, 77);

    let id = s
        .account
        .queue_payout(&42, &s.token, &to, &8_000, &reference(&s.env, 11));
    let pending = s.account.pending_payout(&id).expect("queued");
    assert_eq!(pending.to, to);
    assert_eq!(pending.release_at, 1_000_000 + 3_600);
    // Nothing moved yet.
    assert_eq!(s.token_client.balance(&s.account.address), 100_000);

    assert_eq!(
        s.account.try_execute_payout(&id),
        Err(Ok(Error::NotYetReleasable))
    );

    s.env.ledger().set_timestamp(1_000_000 + 3_600);
    s.account.execute_payout(&id);

    assert_eq!(s.token_client.balance(&recipient), 8_000);
    assert_eq!(s.account.pending_payout(&id), None);
    assert_eq!(s.account.spend_window(&s.token).spent, 8_000);
    assert_eq!(
        s.account.try_execute_payout(&id),
        Err(Ok(Error::PayoutNotFound))
    );
}

#[test]
fn queued_payout_can_be_cancelled() {
    let s = setup();
    let to: MuxedAddress = Address::generate(&s.env).into();
    let id = s
        .account
        .queue_payout(&42, &s.token, &to, &8_000, &reference(&s.env, 12));

    s.account.cancel_payout(&id);

    assert_eq!(s.account.pending_payout(&id), None);
    s.env.ledger().set_timestamp(1_000_000 + 3_600);
    assert_eq!(
        s.account.try_execute_payout(&id),
        Err(Ok(Error::PayoutNotFound))
    );
    assert_eq!(s.token_client.balance(&s.account.address), 100_000);
}

#[test]
fn queued_payouts_get_sequential_ids_and_unknown_ids_are_rejected() {
    let s = setup();
    let to: MuxedAddress = Address::generate(&s.env).into();

    let first = s
        .account
        .queue_payout(&1, &s.token, &to, &6_000, &reference(&s.env, 30));
    let second = s
        .account
        .queue_payout(&2, &s.token, &to, &7_000, &reference(&s.env, 31));
    assert_eq!(second, first + 1);

    // Cancelling one leaves the other, and ids are never reused.
    s.account.cancel_payout(&first);
    assert!(s.account.pending_payout(&second).is_some());
    let third = s
        .account
        .queue_payout(&3, &s.token, &to, &6_500, &reference(&s.env, 32));
    assert_eq!(third, second + 1);

    // Ids that were never issued, or already cancelled, are not found.
    assert_eq!(
        s.account.try_cancel_payout(&first),
        Err(Ok(Error::PayoutNotFound))
    );
    assert_eq!(
        s.account.try_cancel_payout(&999),
        Err(Ok(Error::PayoutNotFound))
    );
    assert_eq!(
        s.account.try_execute_payout(&999),
        Err(Ok(Error::PayoutNotFound))
    );
    assert_eq!(s.account.pending_payout(&999), None);
}

#[test]
fn tightened_policy_holds_back_a_queued_payout() {
    let s = setup();
    let to: MuxedAddress = Address::generate(&s.env).into();
    let id = s
        .account
        .queue_payout(&42, &s.token, &to, &8_000, &reference(&s.env, 13));

    let tighter = TokenPolicy {
        max_per_payout: 2_000,
        daily_limit: 2_000,
        delay_above: 1_000,
        delay_seconds: 3_600,
    };
    s.account.set_policy(&s.token, &tighter);

    s.env.ledger().set_timestamp(1_000_000 + 3_600);
    assert_eq!(
        s.account.try_execute_payout(&id),
        Err(Ok(Error::AboveMaxPerPayout))
    );
}

#[test]
fn queue_payout_still_respects_the_per_payout_cap() {
    let s = setup();
    let to: MuxedAddress = Address::generate(&s.env).into();
    assert_eq!(
        s.account
            .try_queue_payout(&42, &s.token, &to, &10_001, &reference(&s.env, 40)),
        Err(Ok(Error::AboveMaxPerPayout))
    );
    assert_eq!(
        s.account
            .try_queue_payout(&42, &s.token, &to, &0, &reference(&s.env, 41)),
        Err(Ok(Error::InvalidAmount))
    );
}

#[test]
fn queueing_does_not_use_the_daily_limit_until_execution() {
    let s = setup();
    let to: MuxedAddress = Address::generate(&s.env).into();
    let id = s
        .account
        .queue_payout(&42, &s.token, &to, &9_000, &reference(&s.env, 42));
    assert_eq!(s.account.spend_window(&s.token).spent, 0);

    // Immediate payouts can still use the whole daily limit meanwhile...
    for n in 0..3 {
        s.account
            .payout(&1, &s.token, &to, &5_000, &reference(&s.env, 43 + n));
    }
    // ...and then the queued payout waits for the next window.
    s.env.ledger().set_timestamp(1_000_000 + 3_600);
    assert_eq!(
        s.account.try_execute_payout(&id),
        Err(Ok(Error::DailyLimitExceeded))
    );
    s.env.ledger().set_timestamp(1_000_000 + 86_400);
    s.account.execute_payout(&id);
    assert_eq!(s.account.spend_window(&s.token).spent, 9_000);
}

/// Entries expire unless extended, and an expired signer list or policy
/// would lock the account. Using the account must push every entry it
/// touches back out to about 30 days.
#[test]
fn using_the_account_extends_the_life_of_what_it_touches() {
    use crate::types::DataKey;
    use soroban_sdk::testutils::storage::{Instance as _, Persistent as _};

    let s = setup();
    let day: u32 = 17_280;
    let full = 30 * day;
    let to: MuxedAddress = Address::generate(&s.env).into();
    let id = s
        .account
        .queue_payout(&42, &s.token, &to, &8_000, &reference(&s.env, 30));

    let ttls = |s: &Setup| {
        s.env.as_contract(&s.account.address, || {
            (
                s.env.storage().instance().get_ttl(),
                s.env.storage().persistent().get_ttl(&DataKey::Pending(id)),
                s.env
                    .storage()
                    .persistent()
                    .get_ttl(&DataKey::Policy(s.token.clone())),
            )
        })
    };

    let (instance, pending, policy) = ttls(&s);
    assert_eq!((instance, pending, policy), (full, full, full));

    // Ten days pass; the entries are older, not yet extended.
    let now = s.env.ledger().sequence();
    s.env.ledger().set_sequence_number(now + 10 * day);
    let (instance, _, policy) = ttls(&s);
    assert_eq!(instance, full - 10 * day);
    assert_eq!(policy, full - 10 * day);

    // A payout touches the instance (signers, thresholds) and the policy.
    s.account
        .payout(&1, &s.token, &to, &10, &reference(&s.env, 31));
    let (instance, _, policy) = ttls(&s);
    assert_eq!(instance, full);
    assert_eq!(policy, full);
}

#[test]
fn a_queued_payout_is_one_second_too_early_before_its_release_time() {
    let s = setup();
    let to: MuxedAddress = Address::generate(&s.env).into();
    let id = s
        .account
        .queue_payout(&42, &s.token, &to, &8_000, &reference(&s.env, 32));

    s.env.ledger().set_timestamp(1_000_000 + 3_600 - 1);
    assert_eq!(
        s.account.try_execute_payout(&id),
        Err(Ok(Error::NotYetReleasable))
    );
    s.env.ledger().set_timestamp(1_000_000 + 3_600);
    s.account.execute_payout(&id);
}

#[test]
fn executing_a_queued_payout_publishes_what_was_queued() {
    let s = setup();
    let recipient = Address::generate(&s.env);
    let to = MuxedAddress::new(&recipient, 77);
    let id = s
        .account
        .queue_payout(&42, &s.token, &to, &8_000, &reference(&s.env, 33));

    s.env.ledger().set_timestamp(1_000_000 + 3_600);
    s.account.execute_payout(&id);

    // The send event repeats the queued destination, muxed id and reference,
    // so an indexer can match it to the queue event by `id`.
    let expected = events::PayoutSent {
        token: s.token.clone(),
        sub_id: 42,
        id,
        to: recipient,
        to_muxed_id: Some(77),
        amount: 8_000,
        reference: reference(&s.env, 33),
    };
    let own_events = s.env.events().all().filter_by_contract(&s.account.address);
    assert_eq!(own_events, [expected.to_xdr(&s.env, &s.account.address)]);
}

#[test]
fn payout_ids_are_never_reused_after_a_cancel_or_an_execution() {
    let s = setup();
    let to: MuxedAddress = Address::generate(&s.env).into();
    let first = s
        .account
        .queue_payout(&42, &s.token, &to, &6_000, &reference(&s.env, 34));
    s.account.cancel_payout(&first);
    let second = s
        .account
        .queue_payout(&42, &s.token, &to, &6_000, &reference(&s.env, 35));
    s.env.ledger().set_timestamp(1_000_000 + 3_600);
    s.account.execute_payout(&second);
    let third = s
        .account
        .queue_payout(&42, &s.token, &to, &6_000, &reference(&s.env, 36));
    assert_eq!((first, second, third), (1, 2, 3));
}

/// A rough guard against a change that makes the common calls much more
/// expensive. Tests run the contract natively, so these numbers leave out
/// Wasm execution; the ceilings are about three times what the calls use
/// today, enough to catch an accidental loop or a pile of extra storage
/// reads, not to predict fees.
#[test]
fn common_calls_stay_within_a_resource_ceiling() {
    let s = setup();
    let to: MuxedAddress = Address::generate(&s.env).into();

    s.account
        .payout(&1, &s.token, &to, &10, &reference(&s.env, 40));
    let payout = s.env.cost_estimate().resources();
    assert!(payout.instructions < 1_000_000, "{payout:?}");
    assert!(payout.write_entries <= 8, "{payout:?}");
    assert!(payout.write_bytes < 4_000, "{payout:?}");

    let id = s
        .account
        .queue_payout(&1, &s.token, &to, &8_000, &reference(&s.env, 41));
    let queue = s.env.cost_estimate().resources();
    assert!(queue.instructions < 600_000, "{queue:?}");
    assert!(queue.write_entries <= 6, "{queue:?}");

    s.account.cancel_payout(&id);
    let cancel = s.env.cost_estimate().resources();
    assert!(cancel.instructions < 300_000, "{cancel:?}");
    assert!(cancel.write_entries <= 4, "{cancel:?}");
}

#[test]
fn queued_payouts_can_be_cancelled_while_paused() {
    // Pausing is the emergency brake; cancelling a suspicious queued payout
    // must still work while it is on.
    let s = setup();
    let to: MuxedAddress = Address::generate(&s.env).into();
    let id = s
        .account
        .queue_payout(&42, &s.token, &to, &8_000, &reference(&s.env, 50));
    s.account.pause();
    assert_eq!(
        s.account
            .try_queue_payout(&42, &s.token, &to, &1, &reference(&s.env, 51)),
        Err(Ok(Error::Paused))
    );
    s.account.cancel_payout(&id);
    assert_eq!(s.account.pending_payout(&id), None);
    assert_eq!(
        s.account.try_cancel_payout(&id),
        Err(Ok(Error::PayoutNotFound))
    );
}

// ----------------------------------------------------------------------
// Book transfers, pause, configuration
// ----------------------------------------------------------------------

#[test]
fn book_transfer_emits_an_event_and_moves_no_tokens() {
    let s = setup();
    s.account
        .book_transfer(&1, &2, &s.token, &300, &reference(&s.env, 14));
    let own_events = s.env.events().all().filter_by_contract(&s.account.address);

    assert_eq!(s.token_client.balance(&s.account.address), 100_000);
    let expected = events::BookTransfer {
        token: s.token.clone(),
        from_sub: 1,
        to_sub: 2,
        amount: 300,
        reference: reference(&s.env, 14),
    };
    assert_eq!(own_events, [expected.to_xdr(&s.env, &s.account.address)]);

    assert_eq!(
        s.account
            .try_book_transfer(&1, &1, &s.token, &300, &reference(&s.env, 15)),
        Err(Ok(Error::SameSubAccount))
    );
}

/// Deposits to the plain `C…` address have no sub-account id. The backend
/// books them to sub-account 0 ("suspense") and assigns them to a customer
/// with a book transfer, so the contract must accept 0 on either side.
#[test]
fn book_transfer_can_assign_suspense_funds_and_refund_to_suspense() {
    let s = setup();
    s.account
        .book_transfer(&0, &7, &s.token, &250, &reference(&s.env, 60));
    assert_eq!(
        s.env.events().all().filter_by_contract(&s.account.address),
        [events::BookTransfer {
            token: s.token.clone(),
            from_sub: 0,
            to_sub: 7,
            amount: 250,
            reference: reference(&s.env, 60),
        }
        .to_xdr(&s.env, &s.account.address)]
    );
    s.account
        .book_transfer(&7, &0, &s.token, &250, &reference(&s.env, 61));

    // A payout may also name sub-account 0, to refund an unassigned deposit.
    let to: MuxedAddress = Address::generate(&s.env).into();
    s.account
        .payout(&0, &s.token, &to, &100, &reference(&s.env, 62));
}

#[test]
fn book_transfer_rejects_zero_amounts_and_disabled_tokens() {
    let s = setup();
    assert_eq!(
        s.account
            .try_book_transfer(&1, &2, &s.token, &0, &reference(&s.env, 30)),
        Err(Ok(Error::InvalidAmount))
    );
    assert_eq!(
        s.account
            .try_book_transfer(&1, &2, &s.token, &-5, &reference(&s.env, 31)),
        Err(Ok(Error::InvalidAmount))
    );

    // A token the account has no policy for can't be booked either: the
    // public record would show moves of an asset the account doesn't handle.
    let other = s
        .env
        .register_stellar_asset_contract_v2(Address::generate(&s.env))
        .address();
    assert_eq!(
        s.account
            .try_book_transfer(&1, &2, &other, &10, &reference(&s.env, 32)),
        Err(Ok(Error::TokenNotEnabled))
    );
}

#[test]
fn book_transfer_is_blocked_while_paused() {
    let s = setup();
    s.account.pause();
    assert_eq!(
        s.account
            .try_book_transfer(&0, &2, &s.token, &10, &reference(&s.env, 33)),
        Err(Ok(Error::Paused))
    );
    s.account.unpause();
    s.account
        .book_transfer(&0, &2, &s.token, &10, &reference(&s.env, 33));
}

#[test]
fn pause_blocks_outflows_until_unpaused() {
    let s = setup();
    let to: MuxedAddress = Address::generate(&s.env).into();
    let id = s
        .account
        .queue_payout(&42, &s.token, &to, &100, &reference(&s.env, 16));

    s.account.pause();
    assert!(s.account.is_paused());
    assert_eq!(
        s.account
            .try_payout(&1, &s.token, &to, &10, &reference(&s.env, 17)),
        Err(Ok(Error::Paused))
    );
    s.env.ledger().set_timestamp(1_000_000 + 3_600);
    assert_eq!(s.account.try_execute_payout(&id), Err(Ok(Error::Paused)));
    assert_eq!(s.account.try_pause(), Err(Ok(Error::Paused)));

    s.account.unpause();
    s.account.execute_payout(&id);
    assert_eq!(s.account.try_unpause(), Err(Ok(Error::NotPaused)));
}

#[test]
fn set_policy_validates_limits() {
    let s = setup();
    let bad = TokenPolicy {
        max_per_payout: 10_000,
        daily_limit: 9_999, // below max_per_payout
        delay_above: 0,
        delay_seconds: 0,
    };
    assert_eq!(
        s.account.try_set_policy(&s.token, &bad),
        Err(Ok(Error::InvalidPolicy))
    );
}

#[test]
fn removing_a_policy_disables_payouts() {
    let s = setup();
    s.account.remove_policy(&s.token);
    assert_eq!(s.account.policy(&s.token), None);
    let to: MuxedAddress = Address::generate(&s.env).into();
    assert_eq!(
        s.account
            .try_payout(&1, &s.token, &to, &10, &reference(&s.env, 18)),
        Err(Ok(Error::TokenNotEnabled))
    );
}

#[test]
fn signers_can_be_added_and_removed_within_thresholds() {
    let s = setup();
    let new_key = BytesN::<32>::random(&s.env);
    s.account.add_signer(&new_key, &Role::Operator);
    assert_eq!(s.account.signers().len(), 5);
    assert_eq!(
        s.account.try_add_signer(&new_key, &Role::Admin),
        Err(Ok(Error::DuplicateSigner))
    );

    s.account.remove_signer(&new_key);
    assert_eq!(s.account.signers().len(), 4);

    // Admin threshold is 2 with exactly 2 admins: removing one would break it.
    assert_eq!(
        s.account
            .try_remove_signer(&public_key(&s.env, &s.keys.admins[0])),
        Err(Ok(Error::WouldBreakThresholds))
    );
    assert_eq!(
        s.account.try_set_thresholds(&3, &1),
        Err(Ok(Error::InvalidThresholds))
    );
    s.account.set_thresholds(&1, &2);
    s.account
        .remove_signer(&public_key(&s.env, &s.keys.admins[0]));
    assert_eq!(s.account.signers().len(), 3);
}

#[test]
fn signer_and_threshold_changes_reject_invalid_requests() {
    let s = setup();

    // Removing a key that was never added.
    assert_eq!(
        s.account.try_remove_signer(&BytesN::<32>::random(&s.env)),
        Err(Ok(Error::SignerNotFound))
    );

    // A threshold of zero would let anyone authorize.
    assert_eq!(
        s.account.try_set_thresholds(&0, &1),
        Err(Ok(Error::InvalidThresholds))
    );
    assert_eq!(
        s.account.try_set_thresholds(&2, &0),
        Err(Ok(Error::InvalidThresholds))
    );
    // Operator signatures can come from admins too, so the operator threshold
    // may be as high as the number of all signers, but no higher.
    assert_eq!(
        s.account.try_set_thresholds(&2, &5),
        Err(Ok(Error::InvalidThresholds))
    );
    s.account.set_thresholds(&2, &4);
    assert_eq!(s.account.thresholds().operator, 4);

    // With 4 signers needed, removing any one of them would break it.
    assert_eq!(
        s.account
            .try_remove_signer(&public_key(&s.env, &s.keys.operators[0])),
        Err(Ok(Error::WouldBreakThresholds))
    );
    // Nothing changed after the failed calls.
    assert_eq!(s.account.signers().len(), 4);
}

#[test]
fn configuration_changes_publish_events() {
    let s = setup();
    let key = BytesN::<32>::random(&s.env);

    s.account.add_signer(&key, &Role::Operator);
    assert_eq!(
        s.env.events().all().filter_by_contract(&s.account.address),
        [events::SignerAdded {
            public_key: key.clone(),
            role: Role::Operator
        }
        .to_xdr(&s.env, &s.account.address)]
    );

    s.account.remove_signer(&key);
    assert_eq!(
        s.env.events().all().filter_by_contract(&s.account.address),
        [events::SignerRemoved {
            public_key: key.clone()
        }
        .to_xdr(&s.env, &s.account.address)]
    );

    s.account.set_thresholds(&1, &2);
    assert_eq!(
        s.env.events().all().filter_by_contract(&s.account.address),
        [events::ThresholdsChanged {
            admin: 1,
            operator: 2
        }
        .to_xdr(&s.env, &s.account.address)]
    );

    s.account.pause();
    assert_eq!(
        s.env.events().all().filter_by_contract(&s.account.address),
        [events::Paused {}.to_xdr(&s.env, &s.account.address)]
    );
    s.account.unpause();
    assert_eq!(
        s.env.events().all().filter_by_contract(&s.account.address),
        [events::Unpaused {}.to_xdr(&s.env, &s.account.address)]
    );

    s.account.remove_policy(&s.token);
    assert_eq!(
        s.env.events().all().filter_by_contract(&s.account.address),
        [events::PolicyRemoved {
            token: s.token.clone()
        }
        .to_xdr(&s.env, &s.account.address)]
    );
    s.account.set_policy(&s.token, &POLICY);
    assert_eq!(
        s.env.events().all().filter_by_contract(&s.account.address),
        [events::PolicySet {
            token: s.token.clone(),
            policy: POLICY
        }
        .to_xdr(&s.env, &s.account.address)]
    );
}

// ----------------------------------------------------------------------
// __check_auth, with real signatures
// ----------------------------------------------------------------------

fn signature(env: &Env, key: &Keypair, payload: &BytesN<32>) -> SignerSig {
    SignerSig {
        public_key: public_key(env, key),
        signature: BytesN::from_array(env, &key.sign(&payload.to_array()).to_bytes()),
    }
}

/// Signatures from `signers`, sorted by public key as the contract requires.
fn signatures(env: &Env, signers: &[&Keypair], payload: &BytesN<32>) -> Vec<SignerSig> {
    let mut sorted: std::vec::Vec<&Keypair> = signers.to_vec();
    sorted.sort_by_key(|k| k.public.to_bytes());
    let mut out = Vec::new(env);
    for key in sorted {
        out.push_back(signature(env, key, payload));
    }
    out
}

fn self_call(env: &Env, account: &Address, fn_name: &str) -> Context {
    Context::Contract(ContractContext {
        contract: account.clone(),
        fn_name: Symbol::new(env, fn_name),
        args: Vec::<Val>::new(env),
    })
}

fn check_auth(
    s: &Setup,
    signers: &[&Keypair],
    contexts: std::vec::Vec<Context>,
) -> Result<(), Result<Error, soroban_sdk::InvokeError>> {
    let payload = BytesN::<32>::random(&s.env);
    let sigs = signatures(&s.env, signers, &payload);
    let mut ctx = Vec::new(&s.env);
    for c in contexts {
        ctx.push_back(c);
    }
    s.env.try_invoke_contract_check_auth::<Error>(
        &s.account.address,
        &payload,
        sigs.into_val(&s.env),
        &ctx,
    )
}

#[test]
fn check_auth_one_operator_can_pay_out() {
    let s = setup();
    let ctx = self_call(&s.env, &s.account.address, "payout");
    assert_eq!(
        check_auth(&s, &[&s.keys.operators[0]], std::vec![ctx]),
        Ok(())
    );
}

#[test]
fn check_auth_operators_cannot_change_configuration() {
    let s = setup();
    for fn_name in ["set_policy", "add_signer", "unpause", "upgrade"] {
        let ctx = self_call(&s.env, &s.account.address, fn_name);
        assert_eq!(
            check_auth(
                &s,
                &[&s.keys.operators[0], &s.keys.operators[1]],
                std::vec![ctx]
            ),
            Err(Ok(Error::NotEnoughAdminSignatures)),
            "{fn_name}"
        );
    }
}

const OPERATOR_FUNCTIONS: [&str; 5] = [
    "payout",
    "queue_payout",
    "cancel_payout",
    "book_transfer",
    "pause",
];
const ADMIN_FUNCTIONS: [&str; 7] = [
    "add_signer",
    "remove_signer",
    "set_thresholds",
    "set_policy",
    "remove_policy",
    "unpause",
    "upgrade",
];

/// Every function the account authorizes, checked against every signer
/// combination. A new function that is not added to `auth.rs` is refused
/// (see the next test); one added to the wrong list shows up here.
#[test]
fn check_auth_every_function_needs_exactly_its_role() {
    let s = setup();
    let [a1, a2] = &s.keys.admins;
    let [o1, o2] = &s.keys.operators;

    for name in OPERATOR_FUNCTIONS {
        let ctx = || std::vec![self_call(&s.env, &s.account.address, name)];
        // Threshold 1: any single signer, operator or admin, is enough.
        for signer in [o1, o2, a1, a2] {
            assert_eq!(check_auth(&s, &[signer], ctx()), Ok(()), "{name}");
        }
    }

    for name in ADMIN_FUNCTIONS {
        let ctx = || std::vec![self_call(&s.env, &s.account.address, name)];
        // Threshold 2 admins: no operator, and no single admin, is enough.
        for signers in [
            std::vec![o1],
            std::vec![o1, o2],
            std::vec![a1],
            std::vec![a1, o1],
            std::vec![a1, o1, o2],
        ] {
            assert_eq!(
                check_auth(&s, &signers, ctx()),
                Err(Ok(Error::NotEnoughAdminSignatures)),
                "{name} with {} signer(s)",
                signers.len()
            );
        }
        assert_eq!(check_auth(&s, &[a1, a2], ctx()), Ok(()), "{name}");
        assert_eq!(check_auth(&s, &[a1, a2, o1, o2], ctx()), Ok(()), "{name}");
    }
}

/// Functions anyone can call (`execute_payout`, the views) never need the
/// account's authorization, so the account refuses to authorize them: it
/// only signs for functions it knows.
#[test]
fn check_auth_refuses_functions_it_does_not_know() {
    let s = setup();
    for name in [
        "execute_payout",
        "signers",
        "thresholds",
        "is_paused",
        "policy",
        "spend_window",
        "pending_payout",
        "transfer",
        "__constructor",
    ] {
        let ctx = self_call(&s.env, &s.account.address, name);
        assert_eq!(
            check_auth(&s, &[&s.keys.admins[0], &s.keys.admins[1]], std::vec![ctx]),
            Err(Ok(Error::UnknownFunction)),
            "{name}"
        );
    }
}

/// One signature set authorizes a whole transaction's contexts, so the
/// strictest function in it decides.
#[test]
fn check_auth_applies_the_strictest_requirement_in_a_batch() {
    let s = setup();
    let ctx = || {
        std::vec![
            self_call(&s.env, &s.account.address, "payout"),
            self_call(&s.env, &s.account.address, "set_policy"),
        ]
    };
    assert_eq!(
        check_auth(&s, &[&s.keys.operators[0]], ctx()),
        Err(Ok(Error::NotEnoughAdminSignatures))
    );
    assert_eq!(
        check_auth(&s, &[&s.keys.admins[0], &s.keys.admins[1]], ctx()),
        Ok(())
    );
}

#[test]
fn check_auth_admin_changes_need_two_admins() {
    let s = setup();
    let ctx = self_call(&s.env, &s.account.address, "set_policy");
    assert_eq!(
        check_auth(&s, &[&s.keys.admins[0]], std::vec![ctx.clone()]),
        Err(Ok(Error::NotEnoughAdminSignatures))
    );
    assert_eq!(
        check_auth(&s, &[&s.keys.admins[0], &s.keys.admins[1]], std::vec![ctx]),
        Ok(())
    );
}

#[test]
fn check_auth_admins_count_toward_the_operator_threshold() {
    let s = setup();
    let ctx = self_call(&s.env, &s.account.address, "queue_payout");
    assert_eq!(check_auth(&s, &[&s.keys.admins[1]], std::vec![ctx]), Ok(()));
}

#[test]
fn check_auth_denies_direct_token_transfers() {
    let s = setup();
    let ctx = Context::Contract(ContractContext {
        contract: s.token.clone(),
        fn_name: Symbol::new(&s.env, "transfer"),
        args: Vec::<Val>::new(&s.env),
    });
    assert_eq!(
        check_auth(&s, &[&s.keys.admins[0], &s.keys.admins[1]], std::vec![ctx]),
        Err(Ok(Error::ExternalCallDenied))
    );
}

#[test]
fn check_auth_denies_unknown_functions_and_unknown_signers() {
    let s = setup();
    let ctx = self_call(&s.env, &s.account.address, "execute_payout");
    assert_eq!(
        check_auth(&s, &[&s.keys.admins[0], &s.keys.admins[1]], std::vec![ctx]),
        Err(Ok(Error::UnknownFunction))
    );

    let stranger = Keypair::generate(&mut StdRng::seed_from_u64(99));
    let ctx = self_call(&s.env, &s.account.address, "payout");
    assert_eq!(
        check_auth(&s, &[&stranger], std::vec![ctx]),
        Err(Ok(Error::UnknownSigner))
    );
}

#[test]
fn check_auth_rejects_unsorted_or_empty_signatures() {
    let s = setup();
    let payload = BytesN::<32>::random(&s.env);
    let ctx = vec![&s.env, self_call(&s.env, &s.account.address, "payout")];

    let mut sorted = signatures(
        &s.env,
        &[&s.keys.operators[0], &s.keys.operators[1]],
        &payload,
    );
    let first = sorted.pop_front().unwrap();
    sorted.push_back(first); // now descending
    assert_eq!(
        s.env.try_invoke_contract_check_auth::<Error>(
            &s.account.address,
            &payload,
            sorted.into_val(&s.env),
            &ctx
        ),
        Err(Ok(Error::SignaturesNotSorted))
    );

    assert_eq!(
        s.env.try_invoke_contract_check_auth::<Error>(
            &s.account.address,
            &payload,
            Vec::<SignerSig>::new(&s.env).into_val(&s.env),
            &ctx
        ),
        Err(Ok(Error::NoSignatures))
    );
}

#[test]
fn check_auth_rejects_a_forged_signature() {
    let s = setup();
    let payload = BytesN::<32>::random(&s.env);
    let other_payload = BytesN::<32>::random(&s.env);
    // Signed over a different payload.
    let sigs = signatures(&s.env, &[&s.keys.operators[0]], &other_payload);
    let ctx = vec![&s.env, self_call(&s.env, &s.account.address, "payout")];
    let result = s.env.try_invoke_contract_check_auth::<Error>(
        &s.account.address,
        &payload,
        sigs.into_val(&s.env),
        &ctx,
    );
    assert!(result.is_err());
}

// ----------------------------------------------------------------------
// End to end, no mocked auth
// ----------------------------------------------------------------------

/// Builds the signed authorization entry a wallet or backend would attach
/// to a `payout` transaction, then runs the payout with only that entry.
#[test]
fn end_to_end_payout_with_real_signatures() {
    let s = setup();
    let recipient = Address::generate(&s.env);
    let to: MuxedAddress = MuxedAddress::new(&recipient, 5);
    let reference = reference(&s.env, 20);
    let (sub_id, amount): (u64, i128) = (42, 2_500);

    // From here on, no mocked auth: only the entry built below counts.
    s.env.set_auths(&[]);

    // 1. The invocation being authorized: payout(42, token, to, 2500, ref).
    let args: Vec<Val> = (
        sub_id,
        s.token.clone(),
        to.clone(),
        amount,
        reference.clone(),
    )
        .into_val(&s.env);
    let mut sc_args: std::vec::Vec<ScVal> = std::vec::Vec::new();
    for arg in args.iter() {
        sc_args.push(ScVal::try_from_val(&s.env, &arg).unwrap());
    }
    let invocation = SorobanAuthorizedInvocation {
        function: SorobanAuthorizedFunction::ContractFn(InvokeContractArgs {
            contract_address: s.account.address.clone().into(),
            function_name: StringM::try_from("payout").unwrap().into(),
            args: sc_args.try_into().unwrap(),
        }),
        sub_invocations: VecM::default(),
    };

    // 2. The payload the signers sign: sha256 of the authorization preimage.
    let nonce = 1_i64;
    let signature_expiration_ledger = s.env.ledger().sequence() + 100;
    let preimage = HashIdPreimage::SorobanAuthorization(HashIdPreimageSorobanAuthorization {
        network_id: s.env.ledger().network_id().to_array().into(),
        nonce,
        signature_expiration_ledger,
        invocation: invocation.clone(),
    });
    let preimage_xdr = preimage.to_xdr(Limits::none()).unwrap();
    let payload: BytesN<32> = s
        .env
        .crypto()
        .sha256(&Bytes::from_slice(&s.env, &preimage_xdr))
        .into();

    // 3. One operator signs (operator threshold is 1).
    let sigs = signatures(&s.env, &[&s.keys.operators[1]], &payload);
    let sig_val: Val = sigs.into_val(&s.env);
    let entry = SorobanAuthorizationEntry {
        credentials: SorobanCredentials::Address(SorobanAddressCredentials {
            address: s.account.address.clone().into(),
            nonce,
            signature_expiration_ledger,
            signature: ScVal::try_from_val(&s.env, &sig_val).unwrap(),
        }),
        root_invocation: invocation,
    };
    s.env.set_auths(&[entry]);

    let id = s
        .account
        .payout(&sub_id, &s.token, &to, &amount, &reference);
    assert_eq!(id, 1);
    assert_eq!(s.token_client.balance(&recipient), 2_500);
}
