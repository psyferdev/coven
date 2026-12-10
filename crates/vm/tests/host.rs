//! Host tests: the VM against hand-written Wasm spells.
//!
//! Dev notes:
//! - No Rust-to-Wasm toolchain needed here. The spells are written in the
//!   text format (WAT) and turned into bytes by the `wat` crate. They are
//!   small on purpose: each test shows one rule of the interface.
//! - `TOOLBOX` is one spell that does a different thing depending on the
//!   first byte of its call data (the "op"). It imports all nine functions,
//!   so loading it also proves the import table and the linker agree.
//!
//! | op | does                                                                 |
//! |----|----------------------------------------------------------------------|
//! |  0 | echo: returns the call data after the op byte                        |
//! |  1 | set: key = byte 1, value = bytes 2..                                 |
//! |  2 | get: key = byte 1, buffer size = byte 2; returns value, or code 50   |
//! |    |      (missing) or 51 (does not fit)                                  |
//! |  3 | delete: key = byte 1                                                 |
//! |  4 | set (as op 1), then fail with code 77                                |
//! |  5 | emit: event bytes = bytes 1..                                        |
//! |  6 | returns the caller's 20 bytes                                        |
//! |  7 | returns the slot as 8 little-endian bytes                            |
//! |  8 | loops forever                                                        |
//! |  9 | `unreachable`                                                        |
//! | 10 | output_write with a pointer outside memory                           |
//! | 11 | returns byte 1 as its result code                                    |
//! | 12 | memory.grow by byte 1 pages; returns the answer as 4 bytes           |
//! | 13 | recurses forever                                                     |
//! | 14 | returns -1                                                           |
//! | 15 | returns 256                                                          |
//! | 16 | output_write with a length over the limit                            |
//! | 17 | storage_get with a key length over the limit                         |

use coven_spells::{gas, Address, Error, Event, Outcome, State};
use coven_vm::{LoadError, Program, MAX_INPUT_LEN};

const GAS: u64 = 1_000_000;

const IMPORTS: &str = r#"
    (import "coven" "caller" (func $caller (param i32)))
    (import "coven" "slot" (func $slot (result i64)))
    (import "coven" "input_len" (func $input_len (result i32)))
    (import "coven" "input_read" (func $input_read (param i32)))
    (import "coven" "output_write" (func $output_write (param i32 i32)))
    (import "coven" "storage_get" (func $get (param i32 i32 i32 i32) (result i32)))
    (import "coven" "storage_set" (func $set (param i32 i32 i32 i32)))
    (import "coven" "storage_delete" (func $del (param i32 i32)))
    (import "coven" "emit" (func $emit (param i32 i32)))
    (memory (export "memory") 1)
"#;

const TOOLBOX: &str = r#"
    (func $recurse (call $recurse))

    (func (export "call") (result i32)
        (local $n i32) (local $op i32) (local $r i32)
        (local.set $n (call $input_len))
        (call $input_read (i32.const 0))
        (local.set $op (i32.load8_u (i32.const 0)))

        ;; 0: echo
        (if (i32.eqz (local.get $op)) (then
            (call $output_write (i32.const 1) (i32.sub (local.get $n) (i32.const 1)))
            (return (i32.const 0))))

        ;; 1: set        4: set, then fail with 77
        (if (i32.or (i32.eq (local.get $op) (i32.const 1))
                    (i32.eq (local.get $op) (i32.const 4))) (then
            (call $set (i32.const 1) (i32.const 1)
                       (i32.const 2) (i32.sub (local.get $n) (i32.const 2)))
            (if (i32.eq (local.get $op) (i32.const 4)) (then (return (i32.const 77))))
            (return (i32.const 0))))

        ;; 2: get
        (if (i32.eq (local.get $op) (i32.const 2)) (then
            (local.set $r (call $get (i32.const 1) (i32.const 1)
                                     (i32.const 512) (i32.load8_u (i32.const 2))))
            (if (i32.eq (local.get $r) (i32.const -1)) (then (return (i32.const 50))))
            (if (i32.lt_s (local.get $r) (i32.const 0)) (then (return (i32.const 51))))
            (call $output_write (i32.const 512) (local.get $r))
            (return (i32.const 0))))

        ;; 3: delete
        (if (i32.eq (local.get $op) (i32.const 3)) (then
            (call $del (i32.const 1) (i32.const 1))
            (return (i32.const 0))))

        ;; 5: emit
        (if (i32.eq (local.get $op) (i32.const 5)) (then
            (call $emit (i32.const 1) (i32.sub (local.get $n) (i32.const 1)))
            (return (i32.const 0))))

        ;; 6: caller
        (if (i32.eq (local.get $op) (i32.const 6)) (then
            (call $caller (i32.const 256))
            (call $output_write (i32.const 256) (i32.const 20))
            (return (i32.const 0))))

        ;; 7: slot
        (if (i32.eq (local.get $op) (i32.const 7)) (then
            (i64.store (i32.const 256) (call $slot))
            (call $output_write (i32.const 256) (i32.const 8))
            (return (i32.const 0))))

        ;; 8: spin
        (if (i32.eq (local.get $op) (i32.const 8)) (then
            (loop $spin (br $spin))))

        ;; 9: crash
        (if (i32.eq (local.get $op) (i32.const 9)) (then unreachable))

        ;; 10: pointer outside memory
        (if (i32.eq (local.get $op) (i32.const 10)) (then
            (call $output_write (i32.const 65530) (i32.const 100))))

        ;; 11: return a code
        (if (i32.eq (local.get $op) (i32.const 11)) (then
            (return (i32.load8_u (i32.const 1)))))

        ;; 12: grow memory
        (if (i32.eq (local.get $op) (i32.const 12)) (then
            (i32.store (i32.const 256) (memory.grow (i32.load8_u (i32.const 1))))
            (call $output_write (i32.const 256) (i32.const 4))
            (return (i32.const 0))))

        ;; 13: recurse
        (if (i32.eq (local.get $op) (i32.const 13)) (then (call $recurse)))

        ;; 14, 15: codes the VM does not define
        (if (i32.eq (local.get $op) (i32.const 14)) (then (return (i32.const -1))))
        (if (i32.eq (local.get $op) (i32.const 15)) (then (return (i32.const 256))))

        ;; 16: output too long
        (if (i32.eq (local.get $op) (i32.const 16)) (then
            (call $output_write (i32.const 0) (i32.const 2000))))

        ;; 17: key too long
        (if (i32.eq (local.get $op) (i32.const 17)) (then
            (drop (call $get (i32.const 0) (i32.const 600) (i32.const 700) (i32.const 64)))))

        (i32.const 0))
"#;

// ── Helpers ─────────────────────────────────────────────────────────────

fn module(body: &str) -> Vec<u8> {
    wat::parse_str(format!("(module {IMPORTS} {body})")).expect("test WAT is valid")
}

fn load_bytes(wasm: &[u8]) -> Result<Program, LoadError> {
    coven_vm::Vm::new().load(wasm)
}

fn toolbox() -> Program {
    load_bytes(&module(TOOLBOX)).expect("toolbox loads")
}

/// Runs the toolbox with `op` and `args` against `state`.
fn run(state: &mut State, op: u8, args: &[u8]) -> Outcome<Vec<u8>> {
    let mut input = vec![op];
    input.extend_from_slice(args);
    toolbox().call(state, alice(), 5, GAS, &input)
}

fn alice() -> Address {
    Address::from_byte(0xA1)
}

fn code(outcome: &Outcome<Vec<u8>>) -> Option<u8> {
    outcome.result.as_ref().err().map(Error::code)
}

// ── Calling ─────────────────────────────────────────────────────────────

#[test]
fn echo_returns_the_input() {
    let outcome = run(&mut State::default(), 0, b"hello");
    assert_eq!(outcome.result, Ok(b"hello".to_vec()));
}

#[test]
fn the_spell_sees_its_caller_and_slot() {
    let mut state = State::default();
    assert_eq!(run(&mut state, 6, &[]).result, Ok(alice().0.to_vec()));
    let slot = run(&mut state, 7, &[]).result.unwrap();
    assert_eq!(u64::from_le_bytes(slot.try_into().unwrap()), 5);
}

#[test]
fn a_returned_code_becomes_reverted() {
    let outcome = run(&mut State::default(), 11, &[13]);
    assert_eq!(outcome.result, Err(Error::Reverted { code: 13 }));
}

#[test]
fn codes_the_vm_does_not_define_are_traps() {
    assert_eq!(code(&run(&mut State::default(), 14, &[])), Some(15));
    assert_eq!(code(&run(&mut State::default(), 15, &[])), Some(15));
}

#[test]
fn call_data_over_the_limit_is_refused_before_running() {
    let outcome = toolbox().call(
        &mut State::default(),
        alice(),
        0,
        GAS,
        &vec![0; MAX_INPUT_LEN + 1],
    );
    assert_eq!(outcome.result, Err(Error::BadInput));
    assert_eq!(outcome.gas_used, 0);
}

#[test]
fn every_call_gets_a_fresh_instance() {
    // This spell counts in a Wasm global. If instances were reused, the second
    // call would see 2.
    let wasm = module(
        r#"(global $count (mut i32) (i32.const 0))
           (func (export "call") (result i32)
               (global.set $count (i32.add (global.get $count) (i32.const 1)))
               (i32.store (i32.const 0) (global.get $count))
               (call $output_write (i32.const 0) (i32.const 4))
               (i32.const 0))"#,
    );
    let program = load_bytes(&wasm).unwrap();
    let mut state = State::default();
    for _ in 0..3 {
        let outcome = program.call(&mut state, alice(), 0, GAS, &[]);
        assert_eq!(outcome.result, Ok(vec![1, 0, 0, 0]));
    }
}

// ── Storage ─────────────────────────────────────────────────────────────

#[test]
fn storage_roundtrip() {
    let mut state = State::default();
    assert_eq!(run(&mut state, 1, &[7, 1, 2, 3]).result, Ok(vec![]));
    assert_eq!(state.len(), 1);
    assert_eq!(run(&mut state, 2, &[7, 64]).result, Ok(vec![1, 2, 3]));

    assert_eq!(run(&mut state, 3, &[7]).result, Ok(vec![]));
    assert!(state.is_empty());
    assert_eq!(code(&run(&mut state, 2, &[7, 64])), Some(16)); // Reverted
    assert_eq!(
        run(&mut state, 2, &[7, 64]).result,
        Err(Error::Reverted { code: 50 }) // missing
    );
}

#[test]
fn a_value_bigger_than_the_buffer_reports_it_does_not_fit() {
    let mut state = State::default();
    run(&mut state, 1, &[7, 1, 2, 3, 4, 5, 6]).result.unwrap();
    assert_eq!(
        run(&mut state, 2, &[7, 4]).result,
        Err(Error::Reverted { code: 51 })
    );
}

#[test]
fn a_failed_call_changes_nothing() {
    let mut state = State::default();
    let outcome = run(&mut state, 4, &[7, 9, 9]); // sets, then fails with 77
    assert_eq!(outcome.result, Err(Error::Reverted { code: 77 }));
    assert!(state.is_empty());
    assert!(outcome.events.is_empty());
}

#[test]
fn a_value_over_the_limit_is_refused() {
    let mut args = vec![7, 0];
    args.extend_from_slice(&[0xEE; 65]);
    let outcome = run(&mut State::default(), 1, &args);
    assert_eq!(outcome.result, Err(Error::ValueTooLarge));
}

#[test]
fn a_key_over_the_limit_is_refused() {
    assert_eq!(
        run(&mut State::default(), 17, &[]).result,
        Err(Error::BadInput)
    );
}

#[test]
fn output_over_the_limit_is_refused() {
    assert_eq!(
        run(&mut State::default(), 16, &[]).result,
        Err(Error::ValueTooLarge)
    );
}

#[test]
fn dry_run_shows_the_result_but_keeps_nothing() {
    let program = toolbox();
    let mut state = State::default();
    let preview = program.dry_run(&state, alice(), 0, GAS, &[1, 7, 42]);
    assert!(preview.result.is_ok());
    assert!(preview.gas_used > 0);
    assert!(state.is_empty());

    let real = program.call(&mut state, alice(), 0, GAS, &[1, 7, 42]);
    assert_eq!(real.gas_used, preview.gas_used);
    assert_eq!(state.len(), 1);
}

// ── Events ──────────────────────────────────────────────────────────────

#[test]
fn a_spell_can_emit_an_event() {
    let event = Event::Paused {
        account: Address::from_byte(9),
    };
    let outcome = run(&mut State::default(), 5, &event.encode());
    assert!(outcome.result.is_ok());
    assert_eq!(outcome.events, vec![event]);
}

#[test]
fn a_spell_cannot_emit_garbage() {
    let outcome = run(&mut State::default(), 5, &[200, 1, 2]);
    assert_eq!(outcome.result, Err(Error::BadInput));
    assert!(outcome.events.is_empty());
}

// ── Gas ─────────────────────────────────────────────────────────────────

#[test]
fn an_endless_loop_runs_out_of_gas_and_pays_all_of_it() {
    let outcome = run_with_gas(8, &[], 10_000);
    assert_eq!(outcome.result, Err(Error::OutOfGas));
    assert_eq!(outcome.gas_used, 10_000);
}

#[test]
fn gas_is_one_pool_and_exact() {
    // Find what a set costs, then check the boundary on both sides: that much
    // gas succeeds, one less does not. This only holds if instruction fuel and
    // storage gas are really drawn from the same budget.
    let used = run_with_gas(1, &[7, 1, 2, 3], GAS).gas_used;
    assert!(used > gas::WRITE, "storage gas is part of the total");

    let exact = run_with_gas(1, &[7, 1, 2, 3], used);
    assert!(exact.result.is_ok(), "exactly enough gas succeeds");
    assert_eq!(exact.gas_used, used);

    let short = run_with_gas(1, &[7, 1, 2, 3], used - 1);
    assert_eq!(short.result, Err(Error::OutOfGas));
    assert_eq!(short.gas_used, used - 1);
}

#[test]
fn a_limit_below_the_first_block_still_pays_all_of_it() {
    // wasmi stops on a block it cannot afford WITHOUT charging for it, so a
    // limit smaller than the spell's first block leaves the fuel untouched.
    // The VM must still bill the whole limit, as a native call does.
    let outcome = run_with_gas(1, &[7, 1, 2, 3], 3);
    assert_eq!(outcome.result, Err(Error::OutOfGas));
    assert_eq!(outcome.gas_used, 3);
}

#[test]
fn gas_is_the_same_every_time() {
    let first = run_with_gas(1, &[7, 1, 2, 3], GAS).gas_used;
    for _ in 0..5 {
        assert_eq!(run_with_gas(1, &[7, 1, 2, 3], GAS).gas_used, first);
    }
}

fn run_with_gas(op: u8, args: &[u8], gas_limit: u64) -> Outcome<Vec<u8>> {
    let mut input = vec![op];
    input.extend_from_slice(args);
    toolbox().call(&mut State::default(), alice(), 0, gas_limit, &input)
}

// ── Crashes ─────────────────────────────────────────────────────────────

#[test]
fn a_crash_is_a_trap_and_still_costs_gas() {
    let outcome = run(&mut State::default(), 9, &[]);
    assert_eq!(outcome.result, Err(Error::Trap));
    assert!(outcome.gas_used > 0);
}

#[test]
fn a_pointer_outside_memory_is_a_trap() {
    assert_eq!(run(&mut State::default(), 10, &[]).result, Err(Error::Trap));
}

#[test]
fn endless_recursion_is_a_trap_not_a_host_crash() {
    assert_eq!(run(&mut State::default(), 13, &[]).result, Err(Error::Trap));
}

#[test]
fn memory_growth_is_capped() {
    // The cap is 4 MiB = 64 pages and the spell starts with 1.
    let small = run(&mut State::default(), 12, &[10]).result.unwrap();
    assert_eq!(i32::from_le_bytes(small.try_into().unwrap()), 1); // old size
    let big = run(&mut State::default(), 12, &[100]).result.unwrap();
    assert_eq!(i32::from_le_bytes(big.try_into().unwrap()), -1); // refused
}

// ── What load refuses ───────────────────────────────────────────────────

fn load_err(wat: &str) -> LoadError {
    match load_bytes(&wat::parse_str(wat).expect("test WAT is valid")) {
        Ok(_) => panic!("expected the spell to be refused"),
        Err(error) => error,
    }
}

const OK_BODY: &str = r#"(memory (export "memory") 1)
                         (func (export "call") (result i32) (i32.const 0))"#;

#[test]
fn imports_outside_the_interface_are_refused() {
    let err = load_err(&format!(
        r#"(module (import "env" "clock" (func (result i64))) {OK_BODY})"#
    ));
    assert!(matches!(err, LoadError::BadImport(name) if name == "env.clock"));
}

#[test]
fn an_import_with_the_wrong_signature_is_refused() {
    let err = load_err(&format!(
        r#"(module (import "coven" "slot" (func (result i32))) {OK_BODY})"#
    ));
    assert!(matches!(err, LoadError::BadImport(name) if name == "coven.slot"));
}

#[test]
fn imported_memory_is_refused() {
    let err = load_err(
        r#"(module (import "coven" "memory" (memory 1))
                   (func (export "call") (result i32) (i32.const 0)))"#,
    );
    assert!(matches!(err, LoadError::BadImport(_)));
}

#[test]
fn the_required_exports_must_exist_and_have_the_right_type() {
    let no_call = load_err(r#"(module (memory (export "memory") 1))"#);
    assert!(matches!(no_call, LoadError::MissingExport("call")));

    let no_memory = load_err(r#"(module (func (export "call") (result i32) (i32.const 0)))"#);
    assert!(matches!(no_memory, LoadError::MissingExport("memory")));

    let wrong_call = load_err(r#"(module (memory (export "memory") 1) (func (export "call")))"#);
    assert!(matches!(wrong_call, LoadError::BadExport("call")));

    let wrong_memory = load_err(
        r#"(module (global (export "memory") i32 (i32.const 0))
                   (func (export "call") (result i32) (i32.const 0)))"#,
    );
    assert!(matches!(wrong_memory, LoadError::BadExport("memory")));
}

#[test]
fn floats_are_refused() {
    let err = load_err(
        r#"(module (memory (export "memory") 1)
                   (func (export "call") (result i32)
                       (drop (f32.add (f32.const 1) (f32.const 2)))
                       (i32.const 0)))"#,
    );
    assert!(matches!(err, LoadError::Invalid(_)), "{err}");
}

#[test]
fn a_start_function_is_refused() {
    let err = load_err(&format!(r#"(module (func $boot) (start $boot) {OK_BODY})"#));
    assert!(matches!(err, LoadError::Invalid(_)), "{err}");
}

#[test]
fn an_invalid_module_is_refused() {
    // Promises an i32 and returns nothing. If wasmi's validation were off
    // (see the dev notes in Cargo.toml) this would get through.
    let err = load_err(
        r#"(module (memory (export "memory") 1)
                   (func (export "call") (result i32)))"#,
    );
    assert!(matches!(err, LoadError::Invalid(_)), "{err}");
}

#[test]
fn bytes_that_are_not_wasm_are_refused() {
    assert!(matches!(
        load_bytes(b"definitely not wasm"),
        Err(LoadError::Invalid(_))
    ));
}

#[test]
fn a_spell_that_starts_with_too_much_memory_is_refused() {
    let err = load_err(
        r#"(module (memory (export "memory") 100)
                   (func (export "call") (result i32) (i32.const 0)))"#,
    );
    assert!(matches!(err, LoadError::MemoryTooBig { bytes: 6_553_600 }));
}

#[test]
fn a_spell_that_is_too_big_is_refused() {
    let err = load_bytes(&vec![0; coven_vm::MAX_PROGRAM_LEN + 1]);
    assert!(matches!(err, Err(LoadError::TooBig { .. })));
}

/// Every import a spell may use, with exactly the signatures the host
/// offers: a spell importing all of them loads, and one wrong signature
/// is refused at load time.
const EVERY_IMPORT: &str = r#"
  (import "coven" "caller" (func (param i32)))
  (import "coven" "slot" (func (result i64)))
  (import "coven" "input_len" (func (result i32)))
  (import "coven" "input_read" (func (param i32)))
  (import "coven" "output_write" (func (param i32 i32)))
  (import "coven" "storage_get" (func (param i32 i32 i32 i32) (result i32)))
  (import "coven" "storage_set" (func (param i32 i32 i32 i32)))
  (import "coven" "storage_delete" (func (param i32 i32)))
  (import "coven" "emit" (func (param i32 i32)))
  (import "coven" "me" (func (param i32)))
  (import "coven" "origin" (func (param i32)))
  (import "coven" "value_count" (func (result i32)))
  (import "coven" "value_read" (func (param i32)))
  (import "coven" "balance" (func (param i32 i64 i32)))
  (import "coven" "transfer" (func (param i32 i64 i32)))
  (import "coven" "call" (func (param i32 i32 i32 i64 i32 i32 i32) (result i32)))
  (import "coven" "return_len" (func (result i32)))
  (import "coven" "return_read" (func (param i32)))
  (import "coven" "deploy" (func (param i32 i64 i32 i32 i64 i32 i32 i32) (result i32)))
  (import "coven" "code_of" (func (param i32 i32) (result i32)))
  (import "coven" "hash" (func (param i32 i32 i32 i32)))
  (import "coven" "verify" (func (param i32 i32 i32 i32 i32) (result i32)))
"#;

#[test]
fn a_spell_may_import_the_whole_world_interface() {
    let wasm = wat::parse_str(format!(
        "(module {EVERY_IMPORT}
           (memory (export \"memory\") 1)
           (func (export \"call\") (result i32) i32.const 0))"
    ))
    .unwrap();
    let program = load_bytes(&wasm).expect("all 22 imports load");
    let mut state = State::default();
    let done = state.call(alice(), 1, GAS, |ctx| program.run(ctx, &[]));
    done.result.expect("and the spell runs");

    // `call` with a value count as i64 instead of i32: refused.
    let wrong = wat::parse_str(
        r#"(module
             (import "coven" "call" (func (param i32 i32 i32 i64 i32 i64 i32) (result i32)))
             (memory (export "memory") 1)
             (func (export "call") (result i32) i32.const 0))"#,
    )
    .unwrap();
    assert!(matches!(load_bytes(&wrong), Err(LoadError::BadImport(_))));
}
