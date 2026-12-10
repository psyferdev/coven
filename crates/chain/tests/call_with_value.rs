//! Calls that carry coins, end to end through a devnet: signed, put in a
//! block, coins moved, fees charged; and the block limits.

use coven_chain::{
    block_gas, Body, Coin, Config, Devnet, SlotResult, Tx, TxKind, TxOutcome, TxReport,
    BLOCK_GAS_LIMIT, FEE_BASE, FEE_PER_GAS, MAX_TXS_PER_BLOCK,
};
use coven_spells::Address;

fn steady() -> Config {
    Config {
        flaky: false,
        traffic: false,
        ..Config::default()
    }
}

/// `2`: answer with the coins that came with the call; else accept quietly.
const ECHO: &str = r#"
(module
  (import "coven" "input_len" (func $input_len (result i32)))
  (import "coven" "input_read" (func $input_read (param i32)))
  (import "coven" "output_write" (func $output_write (param i32 i32)))
  (import "coven" "value_count" (func $value_count (result i32)))
  (import "coven" "value_read" (func $value_read (param i32)))
  (memory (export "memory") 1)
  (func (export "call") (result i32)
    (if (i32.eqz (call $input_len)) (then (return (i32.const 0))))
    (call $input_read (i32.const 0))
    (if (i32.eq (i32.load8_u (i32.const 0)) (i32.const 9)) (then (return (i32.const 16))))
    (call $value_read (i32.const 1024))
    (call $output_write (i32.const 1024) (i32.mul (call $value_count) (i32.const 24)))
    (i32.const 0))
)
"#;

fn play_until(net: &mut Devnet, want: impl Fn(&TxReport) -> bool) -> TxReport {
    for _ in 0..16 {
        if let SlotResult::Finalized(done) = net.step().result {
            if let Some(tx) = done.txs.into_iter().find(|tx| want(tx)) {
                return tx;
            }
        }
    }
    panic!("the transaction never made it into a block");
}

fn deploy_echo(net: &mut Devnet) -> Address {
    let wasm = wat::parse_str(ECHO).unwrap();
    net.submit_as(
        "alice",
        Body::Deploy {
            salt: 0,
            gas_limit: 200_000,
            wasm,
            init: Vec::new(),
        },
    )
    .unwrap();
    let tx = play_until(net, |tx| matches!(tx.kind, TxKind::Deploy { .. }));
    let TxOutcome::Deployed { spell, .. } = tx.outcome else {
        panic!("not deployed: {:?}", tx.outcome);
    };
    spell
}

#[test]
fn a_call_carries_coins_to_a_spell() {
    let mut net = Devnet::new(&steady()).unwrap();
    let spell = deploy_echo(&mut net);
    let alice = net.address_of("alice").unwrap();
    let sbbt_before = net.chain().ledger.balance_of(Coin::Sabbat, alice);
    let esbt_before = net.chain().ledger.balance_of(Coin::Esbat, alice);

    net.submit_as(
        "alice",
        Body::CallWith {
            spell,
            gas_limit: 100_000,
            value: vec![(Coin::Esbat, 7), (Coin::Sabbat, 5_000)],
            input: vec![2],
        },
    )
    .unwrap();
    let tx = play_until(&mut net, |tx| matches!(tx.kind, TxKind::Call { .. }));
    assert_eq!(
        tx.kind,
        TxKind::Call {
            spell,
            value: vec![(Coin::Esbat, 7), (Coin::Sabbat, 5_000)],
            input: vec![2],
        }
    );
    let TxOutcome::Ok { gas_used, .. } = tx.outcome else {
        panic!("failed: {:?}", tx.outcome);
    };
    let ledger = &net.chain().ledger;
    assert_eq!(ledger.balance_of(Coin::Sabbat, spell), 5_000);
    assert_eq!(ledger.balance_of(Coin::Esbat, spell), 7);
    assert_eq!(tx.fee, FEE_BASE + u128::from(gas_used) * FEE_PER_GAS);
    // Alice may also have earned validator rewards meanwhile; her Sabbat
    // went down by exactly the value and the fee, less any fee share back.
    assert!(ledger.balance_of(Coin::Sabbat, alice) <= sbbt_before - 5_000);
    assert!(ledger.balance_of(Coin::Esbat, alice) >= esbt_before - 7);
}

#[test]
fn a_failed_call_keeps_the_fee_and_returns_the_coins() {
    let mut net = Devnet::new(&steady()).unwrap();
    let spell = deploy_echo(&mut net);
    net.submit_as(
        "alice",
        Body::CallWith {
            spell,
            gas_limit: 100_000,
            value: vec![(Coin::Sabbat, 5_000)],
            input: vec![9], // the spell fails on 9
        },
    )
    .unwrap();
    let tx = play_until(&mut net, |tx| matches!(tx.kind, TxKind::Call { .. }));
    assert!(
        matches!(tx.outcome, TxOutcome::Failed { .. }),
        "{:?}",
        tx.outcome
    );
    assert!(tx.fee >= FEE_BASE);
    assert_eq!(net.chain().ledger.balance_of(Coin::Sabbat, spell), 0);
}

#[test]
fn a_sender_must_hold_the_coins_and_the_fee() {
    let mut net = Devnet::new(&steady()).unwrap();
    let spell = deploy_echo(&mut net);
    let alice = net.address_of("alice").unwrap();
    let all = net.chain().ledger.balance_of(Coin::Sabbat, alice);
    // Everything she has, with the fee on top: the chain will not admit it,
    // so no leader puts it in a block and it costs nothing.
    net.submit_as(
        "alice",
        Body::CallWith {
            spell,
            gas_limit: 100_000,
            value: vec![(Coin::Sabbat, all)],
            input: vec![2],
        },
    )
    .unwrap();
    for _ in 0..6 {
        if let SlotResult::Finalized(done) = net.step().result {
            assert!(
                !done
                    .txs
                    .iter()
                    .any(|tx| matches!(tx.kind, TxKind::Call { .. })),
                "a call she cannot pay for landed"
            );
        }
    }
    assert_eq!(net.chain().ledger.balance_of(Coin::Sabbat, spell), 0);
}

#[test]
fn coins_on_a_call_have_one_encoding() {
    let body = Body::CallWith {
        spell: Address([4; 20]),
        gas_limit: 9,
        value: vec![(Coin::Esbat, 1), (Coin::Sabbat, 2)],
        input: vec![1, 2, 3],
    };
    let mut encoded = body.encode();
    assert_eq!(encoded[0], 4, "kind 4");
    // A plain call keeps kind 1, so older signers still work.
    let plain = Body::Call {
        spell: Address([4; 20]),
        gas_limit: 9,
        input: vec![],
    };
    assert_eq!(plain.encode()[0], 1);

    // Out of order, or no coins at all: not a valid transaction.
    let wrap = |body: Vec<u8>| {
        let mut tx = Vec::new();
        tx.push(0u8); // `Tx::Signed`
        tx.extend_from_slice(&0u64.to_le_bytes());
        tx.extend_from_slice(&body);
        tx.extend_from_slice(&0u32.to_le_bytes());
        tx
    };
    // Swap the two coins (ids are at fixed places: after kind, address, gas, count).
    let first = 1 + 20 + 8 + 1;
    encoded.swap(first, first + 17);
    assert!(Tx::decode(&wrap(encoded)).is_err());
    let mut none = vec![4];
    none.extend_from_slice(&[4; 20]);
    none.extend_from_slice(&9u64.to_le_bytes());
    none.push(0);
    none.extend_from_slice(&0u32.to_le_bytes());
    assert!(Tx::decode(&wrap(none)).is_err());
}

#[test]
fn blocks_are_limited_by_gas_as_well_as_count() {
    let mut net = Devnet::new(&steady()).unwrap();
    let spell = deploy_echo(&mut net);
    // Ask for the most gas a transaction may, many times over.
    for _ in 0..10 {
        net.submit_as(
            "alice",
            Body::Call {
                spell,
                gas_limit: 5_000_000,
                input: vec![2],
            },
        )
        .unwrap();
    }
    let mut largest = 0;
    for _ in 0..8 {
        if let SlotResult::Finalized(done) = net.step().result {
            largest = largest.max(done.txs.len());
        }
    }
    assert!(
        largest <= (BLOCK_GAS_LIMIT / 5_000_000) as usize,
        "{largest} txs in one block"
    );
    assert!(largest >= 1);
    assert_eq!(block_gas(&[]), 0);
    const { assert!(MAX_TXS_PER_BLOCK >= 64) };
}
