//! Addresses: who an account is, and where a spell lives.
//!
//! The pinned values at the bottom are regression guards. If one of them
//! changes, every account and spell on every chain gets a new address:
//! that is a breaking change, so change it on purpose or not at all.

use coven_chain::{
    address_of, address_of_wire, native_code_hash, spell_address, wasm_code_hash, Error,
};
use coven_spells::Address;
use pq_crypto::schemes::ml_dsa::DEFAULT_BACKEND;
use pq_crypto::wire;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[test]
fn the_same_key_always_gives_the_same_address() {
    let a = address_of(1, b"public key bytes");
    let b = address_of(1, b"public key bytes");
    assert_eq!(a, b);
}

#[test]
fn the_scheme_is_part_of_the_address() {
    // The same bytes under two schemes are two different accounts.
    assert_ne!(address_of(1, b"key"), address_of(2, b"key"));
}

#[test]
fn different_keys_give_different_addresses() {
    assert_ne!(address_of(1, b"key a"), address_of(1, b"key b"));
}

#[test]
fn the_wire_form_gives_the_signers_address() {
    let mut signer = DEFAULT_BACKEND.generate_from_seed(&[7; 32]).unwrap();
    let signature = signer.sign(b"hello").unwrap();
    let bytes = wire::encode(DEFAULT_BACKEND, &signer.public_key(), &signature);
    assert_eq!(
        address_of_wire(&bytes).unwrap(),
        address_of(DEFAULT_BACKEND.id(), &signer.public_key())
    );
}

#[test]
fn garbage_has_no_address() {
    assert!(matches!(address_of_wire(&[]), Err(Error::Crypto(_))));
}

#[test]
fn a_spell_address_depends_on_deployer_salt_and_code() {
    let deployer = Address([1; 20]);
    let code = native_code_hash("managed_token");
    let base = spell_address(deployer, 0, &code);

    assert_eq!(base, spell_address(deployer, 0, &code));
    assert_ne!(base, spell_address(Address([2; 20]), 0, &code));
    assert_ne!(base, spell_address(deployer, 1, &code));
    assert_ne!(base, spell_address(deployer, 0, &native_code_hash("other")));
}

#[test]
fn native_and_wasm_code_never_share_a_hash() {
    // Same bytes, different kind of code: different identity.
    assert_ne!(native_code_hash("x"), wasm_code_hash(b"x"));
}

#[test]
fn a_seed_always_makes_the_same_account() {
    let make = || {
        let signer = DEFAULT_BACKEND.generate_from_seed(&[42; 32]).unwrap();
        address_of(DEFAULT_BACKEND.id(), &signer.public_key())
    };
    assert_eq!(make(), make());
}

// ── Pinned values ───────────────────────────────────────────────────────
// These were produced by this code, so they guard against ACCIDENTAL change;
// they are not an independent check that the construction is right.
#[test]
fn pinned_addresses() {
    let account = address_of(1, b"coven");
    let spell = spell_address(Address([0xAB; 20]), 7, &native_code_hash("managed_token"));
    assert_eq!(hex(&account.0), "f7bf1a6c0272629f00b3e985fb07074b6c4b9c44");
    assert_eq!(hex(&spell.0), "7357ad5beea46537ea9332a2c1a92c5d13f863c5");
    assert_eq!(
        hex(&native_code_hash("managed_token")),
        "c7838aea683734546a011f7f796a9eb94a27d9a170378e70fc62a3a2d2a66c8f"
    );
    assert_eq!(
        hex(&wasm_code_hash(b"\0asm")),
        "634fabc6125461633235e3b39a374049fa63e4fb8c87d8618fb414911f7808e9"
    );
}
