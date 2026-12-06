//! The two networks: what mainnet's genesis must satisfy (exactly 100,000,000
//! Sabbat), how the reward halves, and that a testnet transaction cannot be
//! replayed on mainnet.
//!
//! Dev notes:
//! - The numbers asserted here are the ones written on the tokenomics page.
//!   If one of these tests fails because you changed a constant on purpose,
//!   change the page too.

use coven_chain::{
    Allocation, Behavior, Body, Chain, Coin, Config, Devnet, Error, Genesis, Network, SlotResult,
    Tx, Validator, Wallet, MAINNET_ALLOCATION, MAINNET_HALVING_SLOTS, MAINNET_REWARD_PER_SEAT,
    MAINNET_SBBT_SUPPLY, MAINNET_SEAT_BOND, MIN_SEATS, SBBT_UNIT, SLOTS_PER_YEAR,
};
use coven_spells::Address;

const HEIGHT: u8 = 4;

fn founders(count: usize) -> Vec<Vec<u8>> {
    (0..count)
        .map(|i| {
            Validator::new(
                &format!("f{i}"),
                &[i as u8 + 1; 32],
                HEIGHT,
                Behavior::Steady,
            )
            .unwrap()
            .1
        })
        .collect()
}

/// A mainnet genesis with the stated allocation split over four addresses.
fn mainnet(founder_count: usize, sabbat: u128) -> Genesis {
    let mut genesis = Genesis::new(Network::Mainnet);
    genesis.founders = founders(founder_count);
    genesis.allocations.push(Allocation {
        label: "everything".into(),
        coin: Coin::Sabbat,
        who: Address([7; 20]),
        amount: sabbat,
    });
    genesis
}

// ── Mainnet's genesis ───────────────────────────────────────────────────

#[test]
fn mainnet_sabbat_is_exactly_one_hundred_million() {
    assert_eq!(MAINNET_SBBT_SUPPLY, 100_000_000 * SBBT_UNIT);
    let chain = Chain::from_genesis(&mainnet(4, MAINNET_SBBT_SUPPLY)).unwrap();
    assert_eq!(chain.ledger.issued_of(Coin::Sabbat), MAINNET_SBBT_SUPPLY);
    assert_eq!(chain.network(), Network::Mainnet);
}

#[test]
fn a_mainnet_genesis_with_a_different_total_is_refused() {
    for total in [
        MAINNET_SBBT_SUPPLY - 1,
        MAINNET_SBBT_SUPPLY + 1,
        2 * MAINNET_SBBT_SUPPLY,
        0,
    ] {
        let refused = Chain::from_genesis(&mainnet(4, total));
        assert!(
            matches!(refused, Err(Error::BadGenesis(_))),
            "a total of {total} should be refused"
        );
    }
}

#[test]
fn the_total_counts_every_allocation_not_just_one() {
    let mut genesis = mainnet(4, MAINNET_SBBT_SUPPLY - 10 * SBBT_UNIT);
    // Short by 10 coins until a second allocation makes up the difference.
    assert!(Chain::from_genesis(&genesis).is_err());
    genesis.allocations.push(Allocation {
        label: "rest".into(),
        coin: Coin::Sabbat,
        who: Address([8; 20]),
        amount: 10 * SBBT_UNIT,
    });
    assert!(Chain::from_genesis(&genesis).is_ok());
}

#[test]
fn esbat_allocations_do_not_count_towards_the_sabbat_total() {
    let mut genesis = mainnet(4, MAINNET_SBBT_SUPPLY);
    genesis.allocations.push(Allocation {
        label: "extra esbat".into(),
        coin: Coin::Esbat,
        who: Address([8; 20]),
        amount: 1_000,
    });
    let chain = Chain::from_genesis(&genesis).unwrap();
    assert_eq!(chain.ledger.issued_of(Coin::Sabbat), MAINNET_SBBT_SUPPLY);
}

#[test]
fn mainnet_needs_enough_founders_to_survive_one_silent_one() {
    let too_few = Chain::from_genesis(&mainnet(MIN_SEATS - 1, MAINNET_SBBT_SUPPLY));
    assert!(matches!(too_few, Err(Error::BadGenesis(_))));
    assert!(Chain::from_genesis(&mainnet(MIN_SEATS, MAINNET_SBBT_SUPPLY)).is_ok());
}

#[test]
fn an_allocation_of_zero_is_refused_on_either_network() {
    let mut genesis = Genesis::new(Network::Testnet);
    genesis.founders = founders(4);
    genesis.allocations.push(Allocation {
        label: "nothing".into(),
        coin: Coin::Sabbat,
        who: Address([1; 20]),
        amount: 0,
    });
    assert!(matches!(
        Chain::from_genesis(&genesis),
        Err(Error::BadGenesis(_))
    ));
}

#[test]
fn every_founder_gets_one_bond_of_the_mainnet_size() {
    let chain = Chain::from_genesis(&mainnet(4, MAINNET_SBBT_SUPPLY)).unwrap();
    assert_eq!(chain.ledger.issued(), 4 * MAINNET_SEAT_BOND);
    assert_eq!(chain.seats.bonded(), 4 * MAINNET_SEAT_BOND);
}

#[test]
fn the_genesis_id_is_the_first_blocks_parent_and_changes_with_any_edit() {
    let genesis = mainnet(4, MAINNET_SBBT_SUPPLY);
    let chain = Chain::from_genesis(&genesis).unwrap();
    assert_eq!(chain.head(), genesis.id());

    let mut other = genesis.clone();
    other.allocations[0].amount -= 1;
    other.allocations.push(Allocation {
        label: "x".into(),
        coin: Coin::Sabbat,
        who: Address([1; 20]),
        amount: 1,
    });
    assert_ne!(other.id(), genesis.id());
    // The same data on the other network is a different chain.
    let mut testnet = genesis.clone();
    testnet.network = Network::Testnet;
    assert_ne!(testnet.id(), genesis.id());
}

// ── The numbers on the page ─────────────────────────────────────────────

#[test]
fn the_split_is_forty_five_twenty_five_fifteen_fifteen() {
    assert_eq!(
        MAINNET_ALLOCATION,
        [
            ("community", 45),
            ("treasury", 25),
            ("founders", 15),
            ("ecosystem", 15)
        ]
    );
    assert_eq!(MAINNET_ALLOCATION.iter().map(|a| a.1).sum::<u128>(), 100);
}

#[test]
fn a_year_is_seven_point_eight_eight_four_million_slots() {
    assert_eq!(SLOTS_PER_YEAR, 7_884_000);
    assert_eq!(MAINNET_HALVING_SLOTS, 15_768_000);
}

#[test]
fn the_mainnet_bond_is_a_years_pay_at_the_first_year_rate() {
    assert_eq!(MAINNET_REWARD_PER_SEAT, 16);
    assert_eq!(MAINNET_SEAT_BOND, 126_144_000);
    assert_eq!(MAINNET_SEAT_BOND, 16 * SLOTS_PER_YEAR as u128);
}

#[test]
fn the_reward_halves_every_two_years_and_ends_at_year_ten() {
    let p = Network::Mainnet.params();
    let at_year = |years: u64| p.reward_per_seat_at(years * SLOTS_PER_YEAR);
    assert_eq!(p.reward_per_seat_at(0), 16);
    assert_eq!(at_year(1), 16);
    assert_eq!(p.reward_per_seat_at(2 * SLOTS_PER_YEAR - 1), 16);
    assert_eq!(at_year(2), 8);
    assert_eq!(at_year(4), 4);
    assert_eq!(at_year(6), 2);
    assert_eq!(at_year(8), 1);
    assert_eq!(at_year(10), 0);
    assert_eq!(at_year(1_000), 0, "never comes back, never overflows");
    assert_eq!(p.reward_per_seat_at(u64::MAX), 0);
}

#[test]
fn a_seats_pay_does_not_depend_on_how_crowded_the_circle_is() {
    let p = Network::Mainnet.params();
    assert_eq!(p.reward_pool(0, 4), 4 * 16);
    assert_eq!(p.reward_pool(0, 100), 100 * 16);
}

#[test]
fn the_testnet_never_halves() {
    let p = Network::Testnet.params();
    assert_eq!(p.reward_per_seat_at(0), p.reward_per_seat_at(u64::MAX));
    assert_eq!(p.reward_pool(5, 4), 1_000);
}

// ── The mainnet rehearsal ───────────────────────────────────────────────

fn rehearsal() -> Config {
    Config {
        network: Network::Mainnet,
        flaky: false,
        ..Config::default()
    }
}

#[test]
fn the_rehearsal_starts_with_exactly_one_hundred_million_sabbat_split_as_stated() {
    let net = Devnet::new(&rehearsal()).unwrap();
    let ledger = &net.chain().ledger;
    assert_eq!(ledger.issued_of(Coin::Sabbat), MAINNET_SBBT_SUPPLY);

    let held = |name: &str| ledger.balance_of(Coin::Sabbat, net.address_of(name).unwrap());
    assert_eq!(held("community"), 45_000_000 * SBBT_UNIT);
    assert_eq!(held("treasury"), 25_000_000 * SBBT_UNIT);
    assert_eq!(held("ecosystem"), 15_000_000 * SBBT_UNIT);
    // The founders' 15% is shared by the four founding validators.
    let founders: u128 = net.accounts().iter().map(|a| held(&a.0)).sum();
    assert_eq!(founders, 15_000_000 * SBBT_UNIT);
}

#[test]
fn the_rehearsal_pays_the_mainnet_reward_and_never_changes_the_supply() {
    let mut net = Devnet::new(&rehearsal()).unwrap();
    for _ in 0..30 {
        let report = net.step();
        if let SlotResult::Finalized(done) = &report.result {
            let paid: u128 = done.rewards.iter().map(|r| r.amount).sum();
            assert_eq!(paid, 16 * report.validators as u128, "slot {}", report.slot);
        }
        assert_eq!(
            net.chain().ledger.issued_of(Coin::Sabbat),
            MAINNET_SBBT_SUPPLY
        );
    }
}

#[test]
fn the_rehearsals_allocation_wallets_cannot_be_driven_by_hand() {
    let mut net = Devnet::new(&rehearsal()).unwrap();
    let to = net.address_of("bob").unwrap();
    for name in ["community", "treasury", "ecosystem"] {
        assert!(net.is_system(name));
        let sent = net.submit_as(
            name,
            Body::Transfer {
                coin: Coin::Sabbat,
                to,
                amount: 1,
            },
        );
        assert!(sent.is_err(), "{name} must not sign for a stranger");
    }
}

#[test]
fn only_a_founder_can_afford_a_mainnet_seat_in_the_rehearsal() {
    // A seat costs 126,144,000 Esbat, and Esbat only comes from rewards and
    // founders' bonds. Nobody can tap it from anywhere.
    let mut net = Devnet::new(&rehearsal()).unwrap();
    let mina = net.create_wallet("mina").unwrap();
    assert!(matches!(
        net.join("mina"),
        Err(Error::InsufficientFunds { need, .. }) if need == MAINNET_SEAT_BOND
    ));
    let _ = mina;
}

// ── Keeping the networks apart ──────────────────────────────────────────

#[test]
fn a_testnet_transaction_is_refused_by_a_mainnet_chain() {
    let chain = Chain::from_genesis(&mainnet(4, MAINNET_SBBT_SUPPLY)).unwrap();
    let mut wallet = Wallet::new("w", &[3; 32]).unwrap();
    let body = Body::Transfer {
        coin: Coin::Esbat,
        to: Address([1; 20]),
        amount: 1,
    };
    let for_testnet = wallet.sign_tx(Network::Testnet, 0, body.clone()).unwrap();
    let for_mainnet = wallet.sign_tx(Network::Mainnet, 0, body).unwrap();
    // It has no Sabbat, so even a right signature is refused for the fee: the
    // difference is WHICH reason. A wrong-network signature never gets that far.
    let wrong = chain.admit(0, &Tx::Signed(for_testnet), &mut Default::default());
    let right = chain.admit(0, &Tx::Signed(for_mainnet), &mut Default::default());
    assert!(matches!(wrong, Err(Error::Crypto(_))), "{wrong:?}");
    assert!(
        matches!(right, Err(Error::CannotPayFee { .. })),
        "{right:?}"
    );
}

// ── The genesis file ────────────────────────────────────────────────────

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[test]
fn a_genesis_file_reads_back_to_the_same_genesis() {
    let originals = founders(4);
    let mut text = String::from("# a comment\nnetwork mainnet\n\n");
    for f in &originals {
        text += &format!("founder {}\n", hex(f));
    }
    text += &format!(
        "sabbat {} 45000000 community # trailing comment\n",
        Address([1; 20])
    );
    text += &format!("sabbat {} 25000000 treasury\n", Address([2; 20]));
    text += &format!(
        "sabbat {} 15000000 founders (vesting not built)\n",
        Address([3; 20])
    );
    text += &format!("sabbat {} 15000000 ecosystem\n", Address([4; 20]));
    text += &format!("esbat {} 5 a little esbat\n", Address([5; 20]));

    let genesis = Genesis::parse(&text).unwrap();
    assert_eq!(genesis.network, Network::Mainnet);
    assert_eq!(genesis.founders, originals);
    assert_eq!(genesis.allocated(Coin::Sabbat), MAINNET_SBBT_SUPPLY);
    assert_eq!(genesis.allocations[2].label, "founders (vesting not built)");
    assert_eq!(genesis.allocations[4].coin, Coin::Esbat);
    assert!(Chain::from_genesis(&genesis).is_ok());
}

#[test]
fn a_bad_genesis_file_says_which_line() {
    let cases = [
        ("", "no `network`"),
        ("network mainnet\nnetwork mainnet\n", "line 2"),
        ("network moonnet\n", "line 1"),
        ("network testnet\nfounder zz\n", "line 2"),
        ("network testnet\nsabbat 0x01 5 x\n", "line 2"),
        (
            "network testnet\nsabbat 0x0101010101010101010101010101010101010101 five x\n",
            "line 2",
        ),
        (
            "network testnet\nsabbat 0x0101010101010101010101010101010101010101 5\n",
            "label",
        ),
        ("network testnet\nmint 0x01 5 x\n", "unknown line type"),
        // Esbat has no decimals; Sabbat has six and no more.
        (
            "network testnet\nesbat 0x0101010101010101010101010101010101010101 1.5 x\n",
            "line 2",
        ),
        (
            "network testnet\nsabbat 0x0101010101010101010101010101010101010101 0.1234567 x\n",
            "line 2",
        ),
    ];
    for (text, expect) in cases {
        let error = Genesis::parse(text).unwrap_err().to_string();
        assert!(error.contains(expect), "`{text}` gave `{error}`");
    }
}

#[test]
fn sabbat_amounts_may_have_six_decimals() {
    let text = "network testnet\nsabbat 0x0101010101010101010101010101010101010101 1.000001 tiny\n";
    let genesis = Genesis::parse(text).unwrap();
    assert_eq!(genesis.allocations[0].amount, SBBT_UNIT + 1);
}
