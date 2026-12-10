//! Deploying a spell by transaction, and calling a real compiled Wasm spell
//! through the whole transaction path.
//!
//! Dev notes:
//! - The first four tests use tiny hand-written spells (WAT), so they run on
//!   any machine. The last one needs the real compiled guest
//!   (`guests/managed-token`): it looks at `COVEN_GUEST_WASM`, then at the
//!   default build path, and otherwise SKIPS loudly. `COVEN_REQUIRE_WASM=1`
//!   turns a skip into a failure (use it in CI), as in `coven-vm`'s parity
//!   tests.

use coven_chain::{
    spell_address, wasm_code_hash, Body, Config, Devnet, SlotResult, TxKind, TxOutcome, TxReport,
    MAX_TX_GAS,
};
use coven_spells::{method, Reader, Writer};
use std::io::Write;
use std::path::Path;

fn steady() -> Config {
    Config {
        flaky: false,
        traffic: false,
        ..Config::default()
    }
}

/// The smallest valid spell: it exports `call` and `memory`, and succeeds.
fn do_nothing() -> Vec<u8> {
    wat::parse_str(
        r#"(module
             (memory (export "memory") 1)
             (func (export "call") (result i32) i32.const 0))"#,
    )
    .unwrap()
}

fn deploy(wasm: Vec<u8>, salt: u64) -> Body {
    Body::Deploy {
        salt,
        gas_limit: 200_000,
        wasm,
        init: Vec::new(),
    }
}

/// Plays slots until `alice`'s deploy shows up in a final block, and returns
/// its report.
fn play_until_deployed(net: &mut Devnet) -> TxReport {
    for _ in 0..12 {
        if let SlotResult::Finalized(done) = net.step().result {
            if let Some(tx) = done
                .txs
                .into_iter()
                .find(|tx| matches!(tx.kind, TxKind::Deploy { .. }))
            {
                return tx;
            }
        }
    }
    panic!("the deploy never made it into a block");
}

#[test]
fn a_deploy_transaction_puts_a_wasm_spell_on_the_chain() {
    let mut net = Devnet::new(&steady()).unwrap();
    let before = net.chain().spells.len();
    let wasm = do_nothing();
    let alice = net.submit_as("alice", deploy(wasm.clone(), 0)).unwrap();

    let tx = play_until_deployed(&mut net);
    assert_eq!(tx.kind, TxKind::Deploy { bytes: wasm.len() });
    let TxOutcome::Deployed { spell, .. } = tx.outcome else {
        panic!("not deployed: {:?}", tx.outcome);
    };
    assert_eq!(spell, spell_address(alice, 0, &wasm_code_hash(&wasm)));
    assert!(net.chain().spells.contains(spell));
    assert_eq!(net.chain().spells.len(), before + 1);
}

#[test]
fn the_same_spell_cannot_be_deployed_twice_by_one_account_with_one_salt() {
    let mut net = Devnet::new(&steady()).unwrap();
    let wasm = do_nothing();
    net.submit_as("alice", deploy(wasm.clone(), 0)).unwrap();
    net.submit_as("alice", deploy(wasm.clone(), 0)).unwrap();
    // A different salt is a different address, so it works.
    net.submit_as("alice", deploy(wasm, 1)).unwrap();

    let mut outcomes = Vec::new();
    for _ in 0..12 {
        if let SlotResult::Finalized(done) = net.step().result {
            outcomes.extend(
                done.txs
                    .into_iter()
                    .filter(|tx| matches!(tx.kind, TxKind::Deploy { .. }))
                    .map(|tx| tx.outcome),
            );
        }
    }
    assert_eq!(outcomes.len(), 3);
    assert!(matches!(outcomes[0], TxOutcome::Deployed { .. }));
    assert!(
        matches!(&outcomes[1], TxOutcome::Failed { reason, .. } if reason.contains("already deployed")),
        "{:?}",
        outcomes[1]
    );
    assert!(matches!(outcomes[2], TxOutcome::Deployed { .. }));
}

#[test]
fn bytes_the_vm_refuses_fail_and_register_nothing() {
    let mut net = Devnet::new(&steady()).unwrap();
    let before = net.chain().spells.len();
    net.submit_as("alice", deploy(b"not wasm at all".to_vec(), 0))
        .unwrap();

    let tx = play_until_deployed(&mut net);
    assert!(
        matches!(&tx.outcome, TxOutcome::Failed { reason, .. } if reason.contains("refused")),
        "{:?}",
        tx.outcome
    );
    assert_eq!(net.chain().spells.len(), before);
}

#[test]
fn a_setup_call_that_fails_registers_nothing_but_still_costs_gas() {
    let wasm = wat::parse_str(
        r#"(module
             (memory (export "memory") 1)
             (func (export "call") (result i32) i32.const 7))"#,
    )
    .unwrap();
    let mut net = Devnet::new(&steady()).unwrap();
    let before = net.chain().spells.len();
    net.submit_as("alice", deploy(wasm, 0)).unwrap();

    let tx = play_until_deployed(&mut net);
    match tx.outcome {
        TxOutcome::Failed { reason, gas_used } => {
            assert!(reason.contains("setup"), "{reason}");
            assert!(gas_used > 0, "a failed setup is not free");
        }
        other => panic!("expected a failure, got {other:?}"),
    }
    assert_eq!(net.chain().spells.len(), before);
}

// ── A real compiled spell ─────────────────────────────────────────

/// The compiled guest, or `None` (after saying so) if there isn't one.
fn guest_wasm() -> Option<Vec<u8>> {
    let default = Path::new(env!("CARGO_MANIFEST_DIR")).join(
        "../../guests/managed-token/target/wasm32-unknown-unknown/release/managed_token_guest.wasm",
    );
    let path = std::env::var("COVEN_GUEST_WASM")
        .map(Into::into)
        .unwrap_or(default);
    match std::fs::read(&path) {
        Ok(bytes) => Some(bytes),
        Err(error) => {
            let why = format!("no compiled guest at {}: {error}", path.display());
            let required = std::env::var("COVEN_REQUIRE_WASM").is_ok_and(|v| v == "1");
            assert!(!required, "COVEN_REQUIRE_WASM=1 but {why}");
            // Straight to stderr: a skip nobody sees looks like a pass.
            let _ = writeln!(
                std::io::stderr(),
                "\n*** WASM DEVNET TEST SKIPPED: {why} ***\n"
            );
            None
        }
    }
}

#[test]
fn the_compiled_token_guest_deploys_and_runs_through_transactions() {
    let Some(wasm) = guest_wasm() else { return };
    let mut net = Devnet::new(&steady()).unwrap();
    let alice = net.address_of("alice").unwrap();
    let bob = net.address_of("bob").unwrap();

    // Deploy the real guest, handing all 1,000 of its tokens to alice.
    let init = Writer::new()
        .byte(method::DEPLOY)
        .address(alice)
        .amount(1_000)
        .finish();
    let body = Body::Deploy {
        salt: 0,
        gas_limit: MAX_TX_GAS,
        wasm,
        init,
    };
    net.submit_as("alice", body).unwrap();
    let TxOutcome::Deployed { spell, .. } = play_until_deployed(&mut net).outcome else {
        panic!("the compiled guest did not deploy");
    };
    assert!(net.chain().spells.is_wasm(spell));

    // Call it like anyone would: alice sends 25 tokens to bob.
    let input = Writer::new()
        .byte(method::TRANSFER)
        .address(bob)
        .amount(25)
        .finish();
    net.submit_as(
        "alice",
        Body::Call {
            spell,
            gas_limit: 200_000,
            input,
        },
    )
    .unwrap();
    let mut called = None;
    for _ in 0..12 {
        if let SlotResult::Finalized(done) = net.step().result {
            called = done
                .txs
                .into_iter()
                .find(|tx| matches!(tx.kind, TxKind::Call { .. }));
            if called.is_some() {
                break;
            }
        }
    }
    let called = called.expect("the call made it into a block");
    assert!(matches!(called.outcome, TxOutcome::Ok { .. }), "{called:?}");

    let balance = |who| {
        let input = Writer::new().byte(method::BALANCE_OF).address(who).finish();
        let outcome = net
            .chain()
            .spells
            .dry_run(spell, who, net.chain().next_slot(), 200_000, &input)
            .unwrap();
        Reader::new(&outcome.result.unwrap()).amount().unwrap()
    };
    assert_eq!(balance(bob), 25);
    assert_eq!(balance(alice), 975);
}
