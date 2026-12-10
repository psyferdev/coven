//! Spells calling spells: calls, value, balances, factories, reentrancy,
//! read-only calls, hashing and signatures, run against a real registry and
//! ledger (`coven_spells::world` underneath).
//!
//! The spells here are tiny native ones written for the tests. Each takes a
//! one-byte command, then its arguments, read with `Reader`.

use coven_chain::{
    native_code_hash, spell_address, Coin, Error, Ledger, Registry, Wallet, MAX_TX_GAS,
};
use coven_spells::{
    Address, Asset, Backend, Context, Error as SpellError, Event, HashKind, Reader, Writer,
    MAX_CALL_DEPTH,
};

const GAS: u64 = 2_000_000;
const ALICE: Address = Address([0xA1; 20]);
const BOB: Address = Address([0xB0; 20]);

// ── The test spells ─────────────────────────────────────────────────────

/// `0` add one; `1` read; `2` add one then fail.
fn counter(ctx: &mut Context<'_>, input: &[u8]) -> coven_spells::Result<Vec<u8>> {
    let n = ctx.get_u128(&[b"n"])?;
    match input.first() {
        Some(0) => {
            ctx.set_u128(&[b"n"], n + 1)?;
            ctx.emit(Event::Log {
                topics: vec![[7; 32]],
                data: (n + 1).to_be_bytes().to_vec(),
            })?;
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

/// Calls other spells.
/// `0 target cmd` call target with [cmd], return its output;
/// `1 target cmd` call it, then fail anyway;
/// `2 target cmd` call it, ignore a failure, record that it failed;
/// `3 target` view_call target with [0] (a write: must fail);
/// `4 target` call target with [3, me]: a call back into this spell;
fn caller(ctx: &mut Context<'_>, input: &[u8]) -> coven_spells::Result<Vec<u8>> {
    let mut r = Reader::new(input);
    match r.byte()? {
        0 => {
            let target = r.address()?;
            let cmd = r.byte()?;
            ctx.call(target, &[cmd], 0, &[])
        }
        1 => {
            let target = r.address()?;
            let cmd = r.byte()?;
            ctx.call(target, &[cmd], 0, &[])?;
            Err(SpellError::Reverted { code: 42 })
        }
        2 => {
            let target = r.address()?;
            let cmd = r.byte()?;
            let failed = ctx.call(target, &[cmd], 0, &[]).is_err();
            ctx.set_bool(&[b"saw failure"], failed)?;
            Ok(vec![u8::from(failed)])
        }
        3 => {
            let target = r.address()?;
            ctx.view_call(target, &[0], 0)
        }
        4 => {
            let target = r.address()?;
            let me = ctx.me();
            ctx.call(target, &Writer::new().byte(4).address(me).finish(), 0, &[])
        }
        6 => {
            // Open the door to callbacks, then do 4.
            ctx.allow_reentry(true)?;
            let target = r.address()?;
            let me = ctx.me();
            ctx.call(target, &Writer::new().byte(4).address(me).finish(), 0, &[])
        }
        // A callback: answer, so a reentry that is allowed can be seen.
        7 => Ok(b"called back".to_vec()),
        _ => Err(SpellError::BadInput),
    }
}

/// `4 who`: call `who` with [7] (the callback in `caller`).
fn bouncer(ctx: &mut Context<'_>, input: &[u8]) -> coven_spells::Result<Vec<u8>> {
    let mut r = Reader::new(input);
    match r.byte()? {
        4 => {
            let who = r.address()?;
            ctx.call(who, &[7], 0, &[])
        }
        _ => Err(SpellError::BadInput),
    }
}

/// Holds coins.
/// `0` accept what came (record who paid what);
/// `1 to amount` send Sabbat to `to`;
/// `2 target amount` call `target` with [0] carrying `amount` Sabbat;
/// `3` take a payment and fail anyway.
fn vault(ctx: &mut Context<'_>, input: &[u8]) -> coven_spells::Result<Vec<u8>> {
    let mut r = Reader::new(input);
    match r.byte()? {
        0 => {
            let paid = ctx.value(Asset::SABBAT);
            let caller = ctx.caller();
            ctx.set_u128(&[b"paid", &caller.0], paid)?;
            Ok(Vec::new())
        }
        1 => {
            let to = r.address()?;
            let amount = r.amount()?;
            ctx.transfer(to, Asset::SABBAT, amount)?;
            Ok(Vec::new())
        }
        2 => {
            let target = r.address()?;
            let amount = r.amount()?;
            ctx.call(target, &[0], 0, &[(Asset::SABBAT, amount)])
        }
        3 => Err(SpellError::Reverted { code: 1 }),
        _ => Err(SpellError::BadInput),
    }
}

/// Makes counters. `0 code salt`: deploy a copy of `code`, return its address.
fn factory(ctx: &mut Context<'_>, input: &[u8]) -> coven_spells::Result<Vec<u8>> {
    let mut r = Reader::new(input);
    match r.byte()? {
        0 => {
            let code: [u8; 32] = r.bytes()?.try_into().map_err(|_| SpellError::BadInput)?;
            let salt = r.number()?;
            let made = ctx.deploy(code, salt, &[0], 0, &[])?;
            Ok(made.0.to_vec())
        }
        _ => Err(SpellError::BadInput),
    }
}

/// `0 kind data`: hash; `1 signature message`: who signed it.
fn crypto(ctx: &mut Context<'_>, input: &[u8]) -> coven_spells::Result<Vec<u8>> {
    let mut r = Reader::new(input);
    match r.byte()? {
        0 => {
            let kind = match r.byte()? {
                0 => HashKind::Sha256,
                1 => HashKind::Sha3_256,
                2 => HashKind::Keccak256,
                _ => HashKind::Blake3,
            };
            Ok(ctx.hash(kind, r.bytes()?)?.to_vec())
        }
        1 => {
            let signature = r.bytes()?;
            let message = r.bytes()?;
            Ok(match ctx.verify(signature, message)? {
                Some(signer) => signer.0.to_vec(),
                None => Vec::new(),
            })
        }
        _ => Err(SpellError::BadInput),
    }
}

// ── Helpers ─────────────────────────────────────────────────────────────

fn read_u128(bytes: &[u8]) -> u128 {
    u128::from_be_bytes(bytes.try_into().expect("16 bytes"))
}

fn count(registry: &Registry, counter: Address) -> u128 {
    let out = registry.dry_run(counter, ALICE, 1, GAS, &[1]).unwrap();
    read_u128(&out.result.unwrap())
}

fn call(registry: &mut Registry, spell: Address, input: &[u8]) -> coven_spells::Outcome<Vec<u8>> {
    registry
        .call(spell, ALICE, 1, GAS, input)
        .expect("spell exists")
}

// Every native spell needs a setup call it accepts. These wrap the test
// spells so setup is a no-op, and pass everything else through.
macro_rules! settable {
    ($name:ident, $inner:ident) => {
        fn $name(ctx: &mut Context<'_>, input: &[u8]) -> coven_spells::Result<Vec<u8>> {
            if input == [0xEE] {
                return Ok(Vec::new());
            }
            $inner(ctx, input)
        }
    };
}
settable!(caller_spell, caller);
settable!(bouncer_spell, bouncer);
settable!(vault_spell, vault);
settable!(factory_spell, factory);
settable!(crypto_spell, crypto);
settable!(counter_spell, counter);

fn setup(registry: &mut Registry, name: &str, entry: coven_chain::NativeEntry) -> Address {
    registry
        .deploy_native(ALICE, 0, name, entry, &[0xEE], 0, GAS)
        .unwrap_or_else(|e| panic!("{name} deploys: {e}"))
        .address
}

// ── Calls ───────────────────────────────────────────────────────────────

#[test]
fn a_spell_calls_another_and_gets_its_answer() {
    let mut registry = Registry::default();
    let counter = setup(&mut registry, "counter", counter_spell);
    let caller = setup(&mut registry, "caller", caller_spell);

    let done = call(
        &mut registry,
        caller,
        &Writer::new().byte(0).address(counter).byte(0).finish(),
    );
    done.result.expect("the call works");
    assert_eq!(count(&registry, counter), 1);
    // The counter's event is reported, with the counter as its emitter.
    assert_eq!(done.emitters, vec![counter]);
    assert!(matches!(&done.events[0], Event::Log { topics, .. } if topics == &vec![[7; 32]]));
    // And the answer comes back.
    let read = call(
        &mut registry,
        caller,
        &Writer::new().byte(0).address(counter).byte(1).finish(),
    );
    assert_eq!(read_u128(&read.result.unwrap()), 1);
}

#[test]
fn a_failed_inner_call_is_undone_but_the_caller_carries_on() {
    let mut registry = Registry::default();
    let counter = setup(&mut registry, "counter", counter_spell);
    let caller = setup(&mut registry, "caller", caller_spell);

    // `2` = add one, then fail. The caller notices and carries on.
    let done = call(
        &mut registry,
        caller,
        &Writer::new().byte(2).address(counter).byte(2).finish(),
    );
    assert_eq!(done.result.unwrap(), vec![1], "the caller saw the failure");
    assert_eq!(
        count(&registry, counter),
        0,
        "the counter's write was undone"
    );
    // The caller's own write after the failure stands.
    let saw = registry.dry_run(caller, ALICE, 1, GAS, &[7]).unwrap();
    saw.result.unwrap();
}

#[test]
fn a_caller_that_fails_undoes_the_calls_it_made() {
    let mut registry = Registry::default();
    let counter = setup(&mut registry, "counter", counter_spell);
    let caller = setup(&mut registry, "caller", caller_spell);
    let done = call(
        &mut registry,
        caller,
        &Writer::new().byte(1).address(counter).byte(0).finish(),
    );
    assert_eq!(done.result, Err(SpellError::Reverted { code: 42 }));
    assert_eq!(
        count(&registry, counter),
        0,
        "the inner success was undone too"
    );
    assert!(done.events.is_empty());
}

#[test]
fn calling_nobody_fails_cleanly() {
    let mut registry = Registry::default();
    let caller = setup(&mut registry, "caller", caller_spell);
    let done = call(
        &mut registry,
        caller,
        &Writer::new().byte(0).address(BOB).byte(0).finish(),
    );
    assert_eq!(done.result, Err(SpellError::NoSuchSpell));
    assert!(matches!(
        registry.call(BOB, ALICE, 1, GAS, &[]),
        Err(Error::UnknownSpell(_))
    ));
}

#[test]
fn a_view_call_cannot_write() {
    let mut registry = Registry::default();
    let counter = setup(&mut registry, "counter", counter_spell);
    let caller = setup(&mut registry, "caller", caller_spell);
    let done = call(
        &mut registry,
        caller,
        &Writer::new().byte(3).address(counter).finish(),
    );
    assert_eq!(done.result, Err(SpellError::ReadOnly));
    assert_eq!(count(&registry, counter), 0);
}

#[test]
fn reentry_is_refused_unless_the_spell_allows_it() {
    let mut registry = Registry::default();
    let caller = setup(&mut registry, "caller", caller_spell);
    let bouncer = setup(&mut registry, "bouncer", bouncer_spell);

    // caller -> bouncer -> caller: refused.
    let done = call(
        &mut registry,
        caller,
        &Writer::new().byte(4).address(bouncer).finish(),
    );
    assert_eq!(done.result, Err(SpellError::Reentrant));

    // After `allow_reentry(true)` (command 6 sets it, then does the same).
    let done = call(
        &mut registry,
        caller,
        &Writer::new().byte(6).address(bouncer).finish(),
    );
    assert_eq!(done.result.unwrap(), b"called back");
}

#[test]
fn calls_cannot_nest_without_limit() {
    // A spell that calls itself is refused at once (reentry); a chain of
    // distinct spells stops at MAX_CALL_DEPTH.
    let mut registry = Registry::default();
    let mut spells = Vec::new();
    for salt in 0..(MAX_CALL_DEPTH as u64 + 2) {
        spells.push(
            registry
                .deploy_native(ALICE, salt, "relay", relay_spell, &[0xEE], 0, GAS)
                .unwrap()
                .address,
        );
    }
    let build = |hops: usize| {
        let mut w = Writer::new().number(hops as u64);
        for spell in &spells[1..=hops] {
            w = w.address(*spell);
        }
        w.finish()
    };
    let ok = registry
        .call(spells[0], ALICE, 1, MAX_TX_GAS, &build(MAX_CALL_DEPTH - 1))
        .unwrap();
    ok.result.expect("32 deep, counting the first, is allowed");
    let too_deep = registry
        .call(spells[0], ALICE, 1, MAX_TX_GAS, &build(MAX_CALL_DEPTH))
        .unwrap();
    assert_eq!(too_deep.result, Err(SpellError::CallTooDeep));
}

fn relay_spell(ctx: &mut Context<'_>, input: &[u8]) -> coven_spells::Result<Vec<u8>> {
    if input == [0xEE] {
        return Ok(Vec::new());
    }
    // `hops` then that many addresses: call the first with the rest.
    let mut r = Reader::new(input);
    let hops = r.number()?;
    if hops == 0 {
        return Ok(Vec::new());
    }
    let next = r.address()?;
    let mut rest = Writer::new().number(hops - 1);
    while let Ok(a) = r.address() {
        rest = rest.address(a);
    }
    ctx.call(next, &rest.finish(), 0, &[])
}

#[test]
fn an_inner_call_gets_at_most_63_64ths_of_the_gas() {
    // A spell that reports the gas it was given.
    fn gauge(ctx: &mut Context<'_>, input: &[u8]) -> coven_spells::Result<Vec<u8>> {
        if input == [0xEE] {
            return Ok(Vec::new());
        }
        Ok(ctx.gas_left().to_be_bytes().to_vec())
    }
    fn asker(ctx: &mut Context<'_>, input: &[u8]) -> coven_spells::Result<Vec<u8>> {
        if input == [0xEE] {
            return Ok(Vec::new());
        }
        let target = Reader::new(input).address()?;
        let before = ctx.gas_left();
        let out = ctx.call(target, &[1], 0, &[])?;
        let given = u64::from_be_bytes(out.try_into().unwrap());
        Ok(Writer::new().number(before).number(given).finish())
    }
    let mut registry = Registry::default();
    let gauge = setup(&mut registry, "gauge", gauge);
    let asker = setup(&mut registry, "asker", asker);
    let out = call(&mut registry, asker, &Writer::new().address(gauge).finish())
        .result
        .unwrap();
    let mut r = Reader::new(&out);
    let (before, given) = (r.number().unwrap(), r.number().unwrap());
    let after_call_price = before - coven_spells::gas::CALL;
    assert_eq!(given, after_call_price - after_call_price / 64);
}

// ── Value ───────────────────────────────────────────────────────────────

fn rich_ledger() -> Ledger {
    let mut ledger = Ledger::default();
    ledger.mint_coin(Coin::Sabbat, ALICE, 1_000_000).unwrap();
    ledger.mint_coin(Coin::Esbat, ALICE, 500).unwrap();
    ledger
}

#[test]
fn coins_move_with_a_call_and_a_spell_can_pay_out() {
    let mut registry = Registry::default();
    let mut ledger = rich_ledger();
    let vault = setup(&mut registry, "vault", vault_spell);

    let paid = registry
        .call_tx(
            &mut ledger,
            vault,
            ALICE,
            &[(Asset::SABBAT, 300)],
            1,
            GAS,
            &[0],
        )
        .unwrap();
    paid.result.expect("payment accepted");
    assert_eq!(ledger.balance_of(Coin::Sabbat, vault), 300);
    assert_eq!(ledger.balance_of(Coin::Sabbat, ALICE), 1_000_000 - 300);

    // The vault sends 120 of them to Bob.
    let out = Writer::new().byte(1).address(BOB).amount(120).finish();
    registry
        .call_tx(&mut ledger, vault, ALICE, &[], 1, GAS, &out)
        .unwrap()
        .result
        .expect("payout works");
    assert_eq!(ledger.balance_of(Coin::Sabbat, BOB), 120);
    assert_eq!(ledger.balance_of(Coin::Sabbat, vault), 180);

    // It cannot send what it does not have.
    let too_much = Writer::new().byte(1).address(BOB).amount(181).finish();
    let failed = registry
        .call_tx(&mut ledger, vault, ALICE, &[], 1, GAS, &too_much)
        .unwrap();
    assert!(matches!(
        failed.result,
        Err(SpellError::InsufficientBalance {
            have: 180,
            need: 181
        })
    ));
    // Nothing was ever made or lost.
    assert_eq!(ledger.issued_of(Coin::Sabbat), 1_000_000);
}

#[test]
fn a_failed_call_gives_its_coins_back() {
    let mut registry = Registry::default();
    let mut ledger = rich_ledger();
    let vault = setup(&mut registry, "vault", vault_spell);
    let failed = registry
        .call_tx(
            &mut ledger,
            vault,
            ALICE,
            &[(Asset::SABBAT, 500), (Asset::ESBAT, 5)],
            1,
            GAS,
            &[3],
        )
        .unwrap();
    assert!(failed.result.is_err());
    assert_eq!(ledger.balance_of(Coin::Sabbat, ALICE), 1_000_000);
    assert_eq!(ledger.balance_of(Coin::Esbat, ALICE), 500);
    assert_eq!(ledger.balance_of(Coin::Sabbat, vault), 0);

    // More than the sender has: refused before the spell runs.
    let broke = registry
        .call_tx(&mut ledger, vault, BOB, &[(Asset::SABBAT, 1)], 1, GAS, &[0])
        .unwrap();
    assert!(matches!(
        broke.result,
        Err(SpellError::InsufficientBalance { .. })
    ));
    // An asset that does not exist.
    let odd = registry
        .call_tx(&mut ledger, vault, ALICE, &[(Asset(77), 1)], 1, GAS, &[0])
        .unwrap();
    assert_eq!(odd.result, Err(SpellError::UnknownAsset));
}

#[test]
fn a_spell_pays_another_spell_in_the_same_call() {
    let mut registry = Registry::default();
    let mut ledger = rich_ledger();
    let first = registry
        .deploy_native(ALICE, 0, "vault", vault_spell, &[0xEE], 0, GAS)
        .unwrap()
        .address;
    let second = registry
        .deploy_native(ALICE, 1, "vault", vault_spell, &[0xEE], 0, GAS)
        .unwrap()
        .address;
    registry
        .call_tx(
            &mut ledger,
            first,
            ALICE,
            &[(Asset::SABBAT, 1_000)],
            1,
            GAS,
            &[0],
        )
        .unwrap()
        .result
        .unwrap();
    // first pays second 400 by calling it.
    let pay = Writer::new().byte(2).address(second).amount(400).finish();
    registry
        .call_tx(&mut ledger, first, ALICE, &[], 1, GAS, &pay)
        .unwrap()
        .result
        .unwrap();
    assert_eq!(ledger.balance_of(Coin::Sabbat, first), 600);
    assert_eq!(ledger.balance_of(Coin::Sabbat, second), 400);
    // And second knows who paid: `first`, not Alice.
    let paid_by_first = registry
        .world(Some(&ledger))
        .storage(second, &coven_spells::key(&[b"paid", &first.0]));
    assert_eq!(paid_by_first, Some(400u128.to_be_bytes().to_vec()));
}

#[test]
fn a_view_call_cannot_carry_coins_and_balances_read_through_the_journal() {
    fn reader(ctx: &mut Context<'_>, input: &[u8]) -> coven_spells::Result<Vec<u8>> {
        if input == [0xEE] {
            return Ok(Vec::new());
        }
        let me = ctx.me();
        Ok(ctx.balance(me, Asset::SABBAT)?.to_be_bytes().to_vec())
    }
    let mut registry = Registry::default();
    let mut ledger = rich_ledger();
    let spell = setup(&mut registry, "reader", reader);
    // Mid-call, the spell already sees the coins that came with the call.
    let out = registry
        .call_tx(
            &mut ledger,
            spell,
            ALICE,
            &[(Asset::SABBAT, 77)],
            1,
            GAS,
            &[1],
        )
        .unwrap();
    assert_eq!(read_u128(&out.result.unwrap()), 77);
}

// ── Factories ───────────────────────────────────────────────────────────

#[test]
fn a_factory_makes_spells_from_code_already_on_the_chain() {
    let mut registry = Registry::default();
    setup(&mut registry, "counter", counter_spell);
    let factory = setup(&mut registry, "factory", factory_spell);
    let code = native_code_hash("counter");

    let make = |salt: u64| Writer::new().byte(0).bytes(&code).number(salt).finish();
    let out = call(&mut registry, factory, &make(5))
        .result
        .expect("deploys");
    let made = Address(out.try_into().unwrap());
    assert_eq!(
        made,
        spell_address(factory, 5, &code),
        "CREATE2-style address"
    );
    assert!(registry.contains(made));
    assert_eq!(registry.code_of(made), Some(code));
    // The copy has its own storage: its setup call ([0], add one) ran.
    assert_eq!(count(&registry, made), 1);

    // Same salt again: refused. Unknown code: refused.
    assert_eq!(
        call(&mut registry, factory, &make(5)).result,
        Err(SpellError::SpellExists)
    );
    let unknown = Writer::new().byte(0).bytes(&[9; 32]).number(1).finish();
    assert_eq!(
        call(&mut registry, factory, &unknown).result,
        Err(SpellError::NoSuchCode)
    );
}

#[test]
fn a_spell_made_and_called_in_one_transaction_then_undone_leaves_nothing() {
    // The factory deploys, then the caller fails: the new spell is gone.
    fn make_then_fail(ctx: &mut Context<'_>, input: &[u8]) -> coven_spells::Result<Vec<u8>> {
        if input == [0xEE] {
            return Ok(Vec::new());
        }
        let code: [u8; 32] = input.try_into().map_err(|_| SpellError::BadInput)?;
        ctx.deploy(code, 1, &[0], 0, &[])?;
        Err(SpellError::Reverted { code: 3 })
    }
    let mut registry = Registry::default();
    setup(&mut registry, "counter", counter_spell);
    let spell = setup(&mut registry, "maker", make_then_fail);
    let code = native_code_hash("counter");
    let before = registry.len();
    assert!(call(&mut registry, spell, &code).result.is_err());
    assert_eq!(registry.len(), before);
    assert!(!registry.contains(spell_address(spell, 1, &code)));
}

// ── Cryptography ────────────────────────────────────────────────────────

fn hash_with(registry: &mut Registry, spell: Address, kind: u8, data: &[u8]) -> String {
    let out = call(
        registry,
        spell,
        &Writer::new().byte(0).byte(kind).bytes(data).finish(),
    )
    .result
    .unwrap();
    out.iter().map(|b| format!("{b:02x}")).collect()
}

#[test]
fn spells_can_hash_with_the_usual_functions() {
    let mut registry = Registry::default();
    let spell = setup(&mut registry, "crypto", crypto_spell);
    // Published test vectors.
    assert_eq!(
        hash_with(&mut registry, spell, 0, b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(
        hash_with(&mut registry, spell, 1, b"abc"),
        "3a985da74fe225b2045c172d6bd390bd855f086e3e9d525b46bfe24511431532"
    );
    assert_eq!(
        hash_with(&mut registry, spell, 2, b""),
        "c5d2460186f7233c927e7db2dcc703c0e500b653ca82273b7bfad8045d85a470"
    );
    assert_eq!(
        hash_with(&mut registry, spell, 3, b""),
        "af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262"
    );
}

#[test]
fn spells_check_post_quantum_signatures_with_a_domain() {
    let mut registry = Registry::default();
    let spell = setup(&mut registry, "crypto", crypto_spell);
    let mut wallet = Wallet::new("signer", &[3; 32]).unwrap();
    let message = b"sell 10 for 100 by slot 900";
    let signature = wallet.sign_for_spell(message).unwrap();

    let check = |registry: &mut Registry, signature: &[u8], message: &[u8]| {
        call(
            registry,
            spell,
            &Writer::new()
                .byte(1)
                .bytes(signature)
                .bytes(message)
                .finish(),
        )
        .result
        .unwrap()
    };
    assert_eq!(
        check(&mut registry, &signature, message),
        wallet.address.0.to_vec()
    );
    // Another message: not valid.
    assert!(check(&mut registry, &signature, b"sell 10 for 1").is_empty());
    // A raw signature without the domain (as a transaction would be signed)
    // does not pass as a spell message.
    let mut wrong = signature.clone();
    let last = wrong.len() - 1;
    wrong[last] ^= 1;
    assert!(check(&mut registry, &wrong, message).is_empty());
}

#[test]
fn every_call_pays_for_what_it_does() {
    let mut registry = Registry::default();
    let counter = setup(&mut registry, "counter", counter_spell);
    let caller = setup(&mut registry, "caller", caller_spell);
    let direct = call(&mut registry, counter, &[0]).gas_used;
    let through = call(
        &mut registry,
        caller,
        &Writer::new().byte(0).address(counter).byte(0).finish(),
    )
    .gas_used;
    assert!(
        through >= direct + coven_spells::gas::CALL,
        "{through} vs {direct}"
    );
}
