//! Parity: the real `ManagedToken`, compiled to Wasm and run through the VM,
//! must behave exactly like the native one.
//!
//! The same script of calls runs twice, once natively and once through the
//! VM, and after EVERY call these must match:
//!
//! - the result (the returned bytes, or the error code),
//! - the events,
//! - the whole state, byte for byte.
//!
//! Gas is the one thing that differs (Wasm pays for its instructions too).
//!
//! Dev notes:
//! - **These tests need the Wasm build of `guests/managed-token`**, which needs
//!   the `wasm32-unknown-unknown` target (`rustup target add
//!   wasm32-unknown-unknown`). If the target is missing, every test here
//!   SKIPS and says so loudly (a quiet skip would look like a pass). To make
//!   a skip a failure instead, set `COVEN_REQUIRE_WASM=1`; do that in CI.
//! - If the target is installed, the guest is built for you the first time.
//!   To use a Wasm file you built yourself, set `COVEN_GUEST_WASM=/path/to.wasm`.
//! - If the target IS installed and the build or the load fails, the tests
//!   fail (they do not skip): that is a real problem, not a missing tool.
//! - To add a case, add a line to `SCRIPT`'s builder in `full_script`.

use coven_spells::{method, Address, Amount, Error, Outcome, State, Writer};
use coven_vm::{Program, Vm};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

const GAS: u64 = 10_000_000;

// ── Getting the Wasm ────────────────────────────────────────────────────

/// The guest's bytes, or `None` if this machine cannot build them.
fn guest_wasm() -> Option<&'static [u8]> {
    static WASM: OnceLock<Option<Vec<u8>>> = OnceLock::new();
    WASM.get_or_init(find_or_build_guest).as_deref()
}

fn find_or_build_guest() -> Option<Vec<u8>> {
    let required = std::env::var("COVEN_REQUIRE_WASM").is_ok_and(|v| v == "1");

    if let Ok(path) = std::env::var("COVEN_GUEST_WASM") {
        return Some(
            std::fs::read(&path).unwrap_or_else(|e| panic!("COVEN_GUEST_WASM {path}: {e}")),
        );
    }

    if !wasm_target_installed() {
        let why = "the wasm32-unknown-unknown target is not installed \
                   (run: rustup target add wasm32-unknown-unknown)";
        assert!(!required, "COVEN_REQUIRE_WASM=1 but {why}");
        // Written straight to stderr: `eprintln!` is swallowed by the test
        // harness for passing tests, and a skip nobody sees looks like a pass.
        let _ = writeln!(std::io::stderr(), "\n*** PARITY TESTS SKIPPED: {why} ***\n");
        return None;
    }

    let guest_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../guests/managed-token");
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let status = Command::new(cargo)
        .args(["build", "--release", "--target", "wasm32-unknown-unknown"])
        .current_dir(&guest_dir)
        // Do not let the outer build's settings leak into the guest build.
        .env_remove("CARGO_TARGET_DIR")
        .env_remove("RUSTFLAGS")
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .status()
        .expect("could not run cargo");
    assert!(status.success(), "building guests/managed-token failed");

    let wasm: PathBuf =
        guest_dir.join("target/wasm32-unknown-unknown/release/managed_token_guest.wasm");
    Some(std::fs::read(&wasm).unwrap_or_else(|e| panic!("{}: {e}", wasm.display())))
}

/// True if rustc can build for wasm32 (the standard library for it exists).
fn wasm_target_installed() -> bool {
    let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".into());
    let Ok(output) = Command::new(rustc).args(["--print", "sysroot"]).output() else {
        return false;
    };
    let sysroot = String::from_utf8_lossy(&output.stdout);
    Path::new(sysroot.trim())
        .join("lib/rustlib/wasm32-unknown-unknown/lib")
        .is_dir()
}

fn program() -> Option<Program> {
    let wasm = guest_wasm()?;
    Some(
        Vm::new()
            .load(wasm)
            .unwrap_or_else(|e| panic!("the VM refused the ManagedToken guest: {e}")),
    )
}

// ── The twin: one native state, one Wasm state ──────────────────────────

struct Twin {
    program: Program,
    native: State,
    wasm: State,
    slot: u64,
    /// Gas used by each call, native then Wasm.
    gas: Vec<(u64, u64)>,
}

impl Twin {
    fn new(program: Program) -> Self {
        Self {
            program,
            native: State::default(),
            wasm: State::default(),
            slot: 0,
            gas: Vec::new(),
        }
    }

    /// Runs one call both ways and insists they agree. Returns the outcome.
    fn call(&mut self, step: &str, caller: Address, input: &[u8]) -> Outcome<Vec<u8>> {
        self.slot += 1;
        let native = self.native.call(caller, self.slot, GAS, |ctx| {
            coven_spells::ManagedToken::dispatch(ctx, input)
        });
        let wasm = self
            .program
            .call(&mut self.wasm, caller, self.slot, GAS, input);

        assert_eq!(
            result_code(&native.result),
            result_code(&wasm.result),
            "{step}: results differ\n  native: {:?}\n  wasm:   {:?}",
            native.result,
            wasm.result
        );
        assert_eq!(native.events, wasm.events, "{step}: events differ");
        assert_eq!(self.native, self.wasm, "{step}: state differs");
        assert!(
            wasm.gas_used >= native.gas_used,
            "{step}: Wasm gas ({}) should include the native gas ({})",
            wasm.gas_used,
            native.gas_used
        );
        self.gas.push((native.gas_used, wasm.gas_used));
        wasm
    }
}

/// A result reduced to what both worlds can agree on: the bytes, or the code.
/// (The Wasm side only carries the one-byte code, not the error's details.)
fn result_code(result: &Result<Vec<u8>, Error>) -> Result<Vec<u8>, u8> {
    result.clone().map_err(|e| match e {
        Error::Reverted { code } => code,
        other => other.code(),
    })
}

// ── Building call data ──────────────────────────────────────────────────

fn admin() -> Address {
    Address::from_byte(1)
}
fn bob() -> Address {
    Address::from_byte(2)
}
fn carol() -> Address {
    Address::from_byte(3)
}

fn call_data(method: u8) -> Writer {
    Writer::new().byte(method)
}
fn deploy(admin: Address, supply: Amount) -> Vec<u8> {
    call_data(method::DEPLOY)
        .address(admin)
        .amount(supply)
        .finish()
}
fn transfer(to: Address, amount: Amount) -> Vec<u8> {
    call_data(method::TRANSFER)
        .address(to)
        .amount(amount)
        .finish()
}
fn transfer_from(from: Address, to: Address, amount: Amount) -> Vec<u8> {
    call_data(method::TRANSFER_FROM)
        .address(from)
        .address(to)
        .amount(amount)
        .finish()
}
fn approve(spender: Address, amount: Amount) -> Vec<u8> {
    call_data(method::APPROVE)
        .address(spender)
        .amount(amount)
        .finish()
}
fn mint(to: Address, amount: Amount) -> Vec<u8> {
    call_data(method::MINT).address(to).amount(amount).finish()
}
fn burn(amount: Amount) -> Vec<u8> {
    call_data(method::BURN).amount(amount).finish()
}
fn bare(method: u8) -> Vec<u8> {
    call_data(method).finish()
}
fn balance_of(who: Address) -> Vec<u8> {
    call_data(method::BALANCE_OF).address(who).finish()
}
fn allowance(owner: Address, spender: Address) -> Vec<u8> {
    call_data(method::ALLOWANCE)
        .address(owner)
        .address(spender)
        .finish()
}

/// Every kind of call, succeeding and failing, in an order that makes each
/// one meaningful (you cannot burn before you have tokens).
fn full_script(twin: &mut Twin) {
    let zero = Address::ZERO;

    // Setup
    twin.call("deploy", admin(), &deploy(admin(), 1_000_000));
    twin.call("deploy twice", admin(), &deploy(admin(), 1));
    twin.call("deploy to zero", bob(), &deploy(zero, 1));

    // Moving tokens
    twin.call("transfer", admin(), &transfer(bob(), 250));
    twin.call("transfer on", bob(), &transfer(carol(), 100));
    twin.call("overdraw", bob(), &transfer(carol(), 1_000));
    twin.call("send to zero", bob(), &transfer(zero, 1));
    twin.call("send everything", carol(), &transfer(bob(), 100));
    twin.call("send from nothing", carol(), &transfer(bob(), 1));

    // Allowances
    twin.call("approve", bob(), &approve(carol(), 50));
    twin.call(
        "spend allowance",
        carol(),
        &transfer_from(bob(), carol(), 30),
    );
    twin.call(
        "overspend allowance",
        carol(),
        &transfer_from(bob(), carol(), 30),
    );
    twin.call(
        "spend with none",
        admin(),
        &transfer_from(bob(), admin(), 1),
    );

    // Roles
    twin.call("mint without role", bob(), &mint(bob(), 5));
    twin.call("mint", admin(), &mint(bob(), 5));
    twin.call("mint to overflow", admin(), &mint(bob(), Amount::MAX));
    twin.call("burn", admin(), &burn(100));
    twin.call("burn too much", bob(), &burn(1_000_000));

    // Pausing
    twin.call("pause without role", bob(), &bare(method::PAUSE));
    twin.call("pause", admin(), &bare(method::PAUSE));
    twin.call("pause again", admin(), &bare(method::PAUSE));
    twin.call("transfer while paused", bob(), &transfer(carol(), 1));
    twin.call("approve while paused", bob(), &approve(carol(), 7));
    twin.call("unpause", admin(), &bare(method::UNPAUSE));
    twin.call("unpause again", admin(), &bare(method::UNPAUSE));

    // Queries
    twin.call("total supply", bob(), &bare(method::TOTAL_SUPPLY));
    twin.call("balance admin", bob(), &balance_of(admin()));
    twin.call("balance bob", bob(), &balance_of(bob()));
    twin.call("balance carol", bob(), &balance_of(carol()));
    twin.call("allowance", bob(), &allowance(bob(), carol()));
    twin.call("paused?", bob(), &bare(method::PAUSED));

    // Bad call data
    twin.call("empty", bob(), &[]);
    twin.call("unknown method", bob(), &[200]);
    twin.call("short arguments", bob(), &transfer(carol(), 1)[..10]);
    let mut long = transfer(carol(), 1);
    long.push(0);
    twin.call("trailing byte", bob(), &long);
}

// ── Tests ───────────────────────────────────────────────────────────────

#[test]
fn wasm_and_native_agree_on_a_full_script() {
    let Some(program) = program() else { return };
    let mut twin = Twin::new(program);
    full_script(&mut twin);

    // The script really did something (guards against a test that compares
    // two empty states).
    assert!(twin.native.len() > 3, "script left almost no state");
}

#[test]
fn the_wasm_token_works_on_its_own_terms() {
    // Not a comparison: a plain end-to-end check through the VM only.
    let Some(program) = program() else { return };
    let mut state = State::default();
    let run = |state: &mut State, who, input: &[u8]| program.call(state, who, 1, GAS, input);

    run(&mut state, admin(), &deploy(admin(), 1_000))
        .result
        .unwrap();
    run(&mut state, admin(), &transfer(bob(), 400))
        .result
        .unwrap();

    let bytes = run(&mut state, bob(), &balance_of(bob())).result.unwrap();
    assert_eq!(Amount::from_be_bytes(bytes.try_into().unwrap()), 400);
    let bytes = run(&mut state, bob(), &balance_of(admin())).result.unwrap();
    assert_eq!(Amount::from_be_bytes(bytes.try_into().unwrap()), 600);

    // Failures come back as `Reverted` with the library's own code.
    let overdraw = run(&mut state, bob(), &transfer(carol(), 401));
    assert_eq!(
        overdraw.result,
        Err(Error::Reverted {
            code: Error::InsufficientBalance { have: 0, need: 0 }.code()
        })
    );
}

#[test]
fn wasm_gas_is_deterministic() {
    let Some(program) = program() else { return };
    let gas_of = |program: &Program| {
        let mut twin = Twin::new(program.clone());
        full_script(&mut twin);
        twin.gas
    };
    assert_eq!(gas_of(&program), gas_of(&program));
}

#[test]
fn a_call_with_too_little_gas_fails_cleanly() {
    let Some(program) = program() else { return };
    let mut state = State::default();
    let outcome = program.call(&mut state, admin(), 1, 500, &deploy(admin(), 1_000));
    assert_eq!(outcome.result, Err(Error::OutOfGas));
    assert_eq!(outcome.gas_used, 500);
    assert!(state.is_empty());
}
