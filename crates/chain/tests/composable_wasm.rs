//! The same world, from inside the Wasm VM: a Wasm spell calls a native
//! spell and another Wasm spell, reads what they return, receives coins and
//! pays them out, through the `coven` imports.

use coven_chain::{native_code_hash, Coin, Ledger, Registry};
use coven_spells::{Address, Asset, Context, Error as SpellError, Writer};
use coven_vm::Vm;

const GAS: u64 = 2_000_000;
const ALICE: Address = Address([0xA1; 20]);
const BOB: Address = Address([0xB0; 20]);

/// Command byte, then:
/// 0 target(20) payload..  call target with payload, answer with its output
/// 1 to(20) amount(16)     send this spell's Sabbat to `to`
/// 2                       answer with the coins that came with this call
/// (an empty input is the setup call, and does nothing)
const FORWARDER: &str = r#"
(module
  (import "coven" "input_len" (func $input_len (result i32)))
  (import "coven" "input_read" (func $input_read (param i32)))
  (import "coven" "output_write" (func $output_write (param i32 i32)))
  (import "coven" "call" (func $call (param i32 i32 i32 i64 i32 i32 i32) (result i32)))
  (import "coven" "return_len" (func $return_len (result i32)))
  (import "coven" "return_read" (func $return_read (param i32)))
  (import "coven" "transfer" (func $transfer (param i32 i64 i32)))
  (import "coven" "value_count" (func $value_count (result i32)))
  (import "coven" "value_read" (func $value_read (param i32)))
  (memory (export "memory") 1)
  (func (export "call") (result i32)
    (local $len i32) (local $code i32) (local $cmd i32)
    (local.set $len (call $input_len))
    (if (i32.eqz (local.get $len)) (then (return (i32.const 0))))
    (call $input_read (i32.const 0))
    (local.set $cmd (i32.load8_u (i32.const 0)))
    (if (i32.eq (local.get $cmd) (i32.const 0))
      (then
        (local.set $code
          (call $call (i32.const 1) (i32.const 21) (i32.sub (local.get $len) (i32.const 21))
                      (i64.const 0) (i32.const 0) (i32.const 0) (i32.const 0)))
        (if (local.get $code) (then (return (local.get $code))))
        (call $return_read (i32.const 8192))
        (call $output_write (i32.const 8192) (call $return_len))
        (return (i32.const 0))))
    (if (i32.eq (local.get $cmd) (i32.const 1))
      (then
        (call $transfer (i32.const 1) (i64.const 1) (i32.const 21))
        (return (i32.const 0))))
    (if (i32.eq (local.get $cmd) (i32.const 2))
      (then
        (call $value_read (i32.const 8192))
        (call $output_write (i32.const 8192) (i32.mul (call $value_count) (i32.const 24)))
        (return (i32.const 0))))
    (i32.const 13))
)
"#;

/// `0` add one; `1` read; `2` add one then fail.
fn counter(ctx: &mut Context<'_>, input: &[u8]) -> coven_spells::Result<Vec<u8>> {
    let n = ctx.get_u128(&[b"n"])?;
    match input.first() {
        None => Ok(Vec::new()),
        Some(0) => {
            ctx.set_u128(&[b"n"], n + 1)?;
            Ok(Vec::new())
        }
        Some(1) => Ok(n.to_be_bytes().to_vec()),
        Some(2) => {
            ctx.set_u128(&[b"n"], n + 1)?;
            Err(SpellError::Reverted { code: 99 })
        }
        _ => Err(SpellError::BadInput),
    }
}

struct Setup {
    registry: Registry,
    counter: Address,
    first: Address,
    second: Address,
}

fn setup() -> Setup {
    let vm = Vm::new();
    let wasm = wat::parse_str(FORWARDER).expect("valid WAT");
    let mut registry = Registry::default();
    let counter = registry
        .deploy_native(ALICE, 0, "counter", counter, &[], 0, GAS)
        .unwrap()
        .address;
    let first = registry
        .deploy_wasm(&vm, ALICE, 0, &wasm, &[], 0, GAS)
        .expect("the VM accepts every new import")
        .address;
    let second = registry
        .deploy_wasm(&vm, ALICE, 1, &wasm, &[], 0, GAS)
        .unwrap()
        .address;
    assert_eq!(registry.code_of(counter), Some(native_code_hash("counter")));
    Setup {
        registry,
        counter,
        first,
        second,
    }
}

fn forward(target: Address, payload: &[u8]) -> Vec<u8> {
    let mut input = vec![0];
    input.extend_from_slice(&target.0);
    input.extend_from_slice(payload);
    input
}

fn count(s: &Setup) -> u128 {
    let out = s.registry.dry_run(s.counter, ALICE, 1, GAS, &[1]).unwrap();
    u128::from_be_bytes(out.result.unwrap().try_into().unwrap())
}

#[test]
fn a_wasm_spell_calls_a_native_one_and_reads_the_answer() {
    let mut s = setup();
    let done = s
        .registry
        .call(s.first, ALICE, 1, GAS, &forward(s.counter, &[0]))
        .unwrap();
    done.result.expect("forwarded");
    assert_eq!(count(&s), 1);
    let read = s
        .registry
        .call(s.first, ALICE, 1, GAS, &forward(s.counter, &[1]))
        .unwrap();
    assert_eq!(read.result.unwrap(), 1u128.to_be_bytes().to_vec());
}

#[test]
fn wasm_calls_wasm_calls_native() {
    let mut s = setup();
    // first -> second -> counter, two Wasm instances deep.
    let inner = forward(s.counter, &[0]);
    let done = s
        .registry
        .call(s.first, ALICE, 1, GAS, &forward(s.second, &inner))
        .unwrap();
    done.result.expect("nested");
    assert_eq!(count(&s), 1);
    // A Wasm spell calling itself is refused (reentry), and says so by code.
    let me_again = forward(s.first, &forward(s.counter, &[0]));
    let refused = s.registry.call(s.first, ALICE, 1, GAS, &me_again).unwrap();
    assert_eq!(
        refused.result,
        Err(SpellError::Reverted {
            code: SpellError::Reentrant.code()
        })
    );
}

#[test]
fn a_failure_below_a_wasm_spell_comes_back_as_its_code_and_is_undone() {
    let mut s = setup();
    let done = s
        .registry
        .call(s.first, ALICE, 1, GAS, &forward(s.counter, &[2]))
        .unwrap();
    assert!(done.result.is_err());
    assert_eq!(count(&s), 0);
}

#[test]
fn a_wasm_spell_receives_coins_sees_them_and_pays_them_out() {
    let mut s = setup();
    let mut ledger = Ledger::default();
    ledger.mint_coin(Coin::Sabbat, ALICE, 10_000).unwrap();

    let seen = s
        .registry
        .call_tx(
            &mut ledger,
            s.first,
            ALICE,
            &[(Asset::SABBAT, 900)],
            1,
            GAS,
            &[2],
        )
        .unwrap()
        .result
        .unwrap();
    let mut expected = 1u64.to_be_bytes().to_vec();
    expected.extend_from_slice(&900u128.to_be_bytes());
    assert_eq!(seen, expected, "value_read gives asset then amount");
    assert_eq!(ledger.balance_of(Coin::Sabbat, s.first), 900);

    let mut pay = vec![1];
    pay.extend_from_slice(&BOB.0);
    pay.extend_from_slice(&250u128.to_be_bytes());
    s.registry
        .call_tx(&mut ledger, s.first, ALICE, &[], 1, GAS, &pay)
        .unwrap()
        .result
        .expect("pays");
    assert_eq!(ledger.balance_of(Coin::Sabbat, BOB), 250);
    assert_eq!(ledger.balance_of(Coin::Sabbat, s.first), 650);

    // Paying more than it holds stops the spell (a host refusal, not a code).
    let mut too_much = vec![1];
    too_much.extend_from_slice(&BOB.0);
    too_much.extend_from_slice(&1_000u128.to_be_bytes());
    let failed = s
        .registry
        .call_tx(&mut ledger, s.first, ALICE, &[], 1, GAS, &too_much)
        .unwrap();
    assert!(matches!(
        failed.result,
        Err(SpellError::InsufficientBalance { .. })
    ));
    assert_eq!(ledger.balance_of(Coin::Sabbat, s.first), 650);
    let _ = Writer::new();
}
