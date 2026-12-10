//! End-to-end: a whole devnet playing slots. These tests exercise nearly
//! everything at once (signatures, vote keys, rotation, spells, rewards), so
//! when one fails, run `coven gather` and read the log.

use coven_chain::{
    Coin, Config, Devnet, SlotResult, TxKind, TxOutcome, FAUCET_ESBT, FAUCET_TAPS, REWARD_PER_SEAT,
    SEAT_BOND,
};

fn run(config: &Config, slots: u64) -> (Devnet, Vec<coven_chain::SlotReport>) {
    let mut net = Devnet::new(config).expect("devnet starts");
    let reports = (0..slots).map(|_| net.step()).collect();
    (net, reports)
}

fn steady() -> Config {
    Config {
        flaky: false,
        ..Config::default()
    }
}

#[test]
fn a_steady_network_finalizes_every_slot() {
    let (_, reports) = run(&steady(), 20);
    for report in &reports {
        assert!(
            matches!(report.result, SlotResult::Finalized(_)),
            "slot {} was not final: {:?}",
            report.slot,
            report.result
        );
    }
}

#[test]
fn every_slot_pays_exactly_the_reward_pool() {
    let config = Config::default();
    let (net, reports) = run(&config, 30);
    let mut created = 0u128;
    for report in &reports {
        if let SlotResult::Finalized(done) = &report.result {
            // The pool is the testnet's per-seat reward for each seat in the circle.
            let pool = REWARD_PER_SEAT * report.validators as u128;
            let paid: u128 = done.rewards.iter().map(|r| r.amount).sum();
            assert_eq!(paid, pool, "slot {}", report.slot);
            created += pool;
        }
    }
    // Every founder starts with a bond minted at genesis, and the testnet
    // faucet starts with a stock of Esbat; both come on top of the rewards.
    let founding = config.validators as u128 * SEAT_BOND;
    assert_eq!(
        net.chain().ledger.issued(),
        created + founding + FAUCET_TAPS as u128 * FAUCET_ESBT
    );
}

#[test]
fn a_flaky_validator_earns_less_than_a_steady_one() {
    let (net, _) = run(&Config::default(), 60);
    let utility = net.chain().utility();
    let accounts = net.accounts();
    let earned = |name: &str| {
        let (_, address) = accounts.iter().find(|(n, _)| n == name).unwrap();
        utility.get(address).map_or(0, |u| u.earned)
    };
    let flaky = earned("dave");
    for steady in ["alice", "bob", "carol"] {
        assert!(
            flaky < earned(steady),
            "dave earned {flaky}, {steady} earned {}",
            earned(steady)
        );
    }
    let (_, dave) = accounts.iter().find(|(n, _)| n == "dave").unwrap();
    assert!(
        utility[dave].missed_votes > 0,
        "dave should have missed votes"
    );
}

#[test]
fn a_silent_leader_means_a_skipped_slot_and_no_reward() {
    let (_, reports) = run(&Config::default(), 30);
    let skipped: Vec<_> = reports
        .iter()
        .filter(|r| matches!(r.result, SlotResult::Skipped { .. }))
        .collect();
    assert!(!skipped.is_empty(), "the flaky leader should skip a slot");
}

#[test]
fn vote_keys_rotate_before_they_run_out() {
    // Keys of 2^5 = 32 slots. 100 slots needs at least three keys in a row;
    // if rotation failed, votes would stop and slots would be skipped.
    let (net, reports) = run(&steady(), 100);
    assert!(reports
        .iter()
        .all(|r| matches!(r.result, SlotResult::Finalized(_))));
    let (first_slot, _) = net.key_span("alice").unwrap();
    assert!(first_slot > 0, "alice should be on a later key by now");
    assert!(
        reports.iter().any(|r| !r.activated.is_empty()),
        "some slot should have reported a key going live"
    );
}

#[test]
fn announcements_are_accepted_on_chain() {
    let (_, reports) = run(&steady(), 40);
    let announced = reports
        .iter()
        .filter_map(|r| match &r.result {
            SlotResult::Finalized(done) => Some(done),
            _ => None,
        })
        .flat_map(|done| &done.txs)
        .filter(|tx| tx.kind == TxKind::Announce)
        .filter(|tx| matches!(tx.outcome, TxOutcome::Announced { .. }))
        .count();
    assert!(
        announced >= 4,
        "every validator should rotate once; saw {announced}"
    );
}

#[test]
fn the_demo_traffic_moves_sabbat() {
    let (net, reports) = run(&steady(), 20);
    let ok = reports
        .iter()
        .filter_map(|r| match &r.result {
            SlotResult::Finalized(done) => Some(done),
            _ => None,
        })
        .flat_map(|done| &done.txs)
        .filter(|tx| {
            matches!(
                tx.kind,
                TxKind::Transfer {
                    coin: Coin::Sabbat,
                    ..
                }
            ) && matches!(tx.outcome, TxOutcome::Moved)
        })
        .count();
    assert!(ok > 5, "Sabbat transfers should succeed; saw {ok}");
    // A fresh devnet has only the chain's built-in spells (Spaces, Streams
    // and Media); everything else arrives in Deploy transactions.
    let spells: Vec<_> = net.chain().spells.list().into_iter().map(|s| s.0).collect();
    assert_eq!(spells.len(), 3);
    assert!(spells.contains(&coven_chain::spaces_address()));
    assert!(spells.contains(&coven_chain::streams_address()));
    assert!(spells.contains(&coven_chain::media_address()));
}

#[test]
fn a_chain_without_traffic_still_runs_and_pays() {
    let config = Config {
        traffic: false,
        flaky: false,
        ..Config::default()
    };
    let (net, reports) = run(&config, 10);
    assert!(reports
        .iter()
        .all(|r| matches!(r.result, SlotResult::Finalized(_))));
    let founding = config.validators as u128 * SEAT_BOND;
    let pool = REWARD_PER_SEAT * config.validators as u128;
    assert_eq!(
        net.chain().ledger.issued(),
        10 * pool + founding + FAUCET_TAPS as u128 * FAUCET_ESBT
    );
}

#[test]
fn bad_validator_counts_are_refused() {
    for validators in [0, 11] {
        let config = Config {
            validators,
            ..Config::default()
        };
        assert!(Devnet::new(&config).is_err(), "{validators} validators");
    }
}

#[test]
fn bad_key_heights_are_refused() {
    for key_height in [0, 4, 11] {
        let config = Config {
            key_height,
            ..Config::default()
        };
        assert!(Devnet::new(&config).is_err(), "height {key_height}");
    }
}
