//! The MetaMask Snap (`snap/`) and the Rust chain must agree on keys,
//! addresses and transaction bytes. Each side signs a transfer, writes it to
//! `tests/fixtures/`, and the other side must accept it:
//!
//! - `snap-vector.txt` is made by the Snap's TypeScript (`npm test` in `snap/`;
//!   `UPDATE_VECTORS=1` rewrites it) and checked here.
//! - `rust-vector.txt` is made here (`cargo test -p coven-chain --test snap --
//!   --ignored make_the_rust_vector`) and checked by the Snap's tests.
//!
//! If one of these fails, a Snap-signed transaction would be refused by a
//! real node: the Snap and the chain disagree about the bytes.

use coven_chain::{Body, Coin, Network, SignedTx, Tx, Wallet};
use coven_spells::Address;
use std::collections::BTreeMap;

fn unhex(text: &str) -> Vec<u8> {
    assert!(text.len().is_multiple_of(2), "odd hex");
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).expect("hex"))
        .collect()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn address(text: &str) -> Address {
    Address(
        unhex(text.trim_start_matches("0x"))
            .try_into()
            .expect("20 bytes"),
    )
}

fn vector(name: &str) -> BTreeMap<String, String> {
    let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("{path}: {e}"))
        .lines()
        .filter_map(|line| line.split_once('='))
        .map(|(k, v)| (k.to_string(), v.trim().to_string()))
        .collect()
}

/// Bytes 0, 1, 2, ... 31: the seed both sides use.
fn seed() -> [u8; 32] {
    std::array::from_fn(|i| i as u8)
}

fn signed(tx: &str) -> SignedTx {
    match Tx::decode(&unhex(tx)).expect("decodes") {
        Tx::Signed(signed) => signed,
        other => panic!("expected a signed transaction, got {other:?}"),
    }
}

#[test]
fn a_transfer_signed_by_the_snap_is_accepted_by_the_chain() {
    let v = vector("snap-vector.txt");
    assert_eq!(v["seed"], hex(&seed()), "both sides must use the same seed");

    // Same seed, same key, same address.
    let wallet = Wallet::new("snap", &seed()).unwrap();
    assert_eq!(v["address"], wallet.address.to_string());

    // The testnet transfer: decodes, verifies for the testnet, says what the Snap said.
    let tx = signed(&v["tx"]);
    assert_eq!(tx.sender(Network::Testnet).unwrap(), wallet.address);
    assert_eq!(tx.nonce, 3);
    assert_eq!(
        tx.body,
        Body::Transfer {
            coin: Coin::Sabbat,
            to: address(&v["to"]),
            amount: v["amount_units"].parse().unwrap(),
        }
    );
    // The chain re-encodes it to exactly the bytes the Snap sent.
    assert_eq!(hex(&Tx::Signed(tx.clone()).encode()), v["tx"]);
    // The same bytes are not a valid transaction on the other network.
    assert!(tx.sender(Network::Mainnet).is_err());

    // The mainnet Esbat transfer verifies for mainnet only.
    let other = signed(&v["mainnet_esbat_tx"]);
    assert_eq!(other.sender(Network::Mainnet).unwrap(), wallet.address);
    assert!(other.sender(Network::Testnet).is_err());
    assert_eq!(other.nonce, 0);
    assert!(matches!(
        other.body,
        Body::Transfer { coin: Coin::Esbat, amount, .. } if amount.to_string() == v["mainnet_esbat_units"]
    ));
}

/// Writes the fixture the Snap's tests read. Run it on purpose, not in CI.
#[test]
#[ignore = "writes tests/fixtures/rust-vector.txt for the Snap's tests"]
fn make_the_rust_vector() {
    let mut wallet = Wallet::new("snap", &seed()).unwrap();
    let to = Address([0xcd; 20]);
    let amount = 250_000u128;
    let tx = wallet
        .sign_tx(
            Network::Testnet,
            3,
            Body::Transfer {
                coin: Coin::Sabbat,
                to,
                amount,
            },
        )
        .unwrap();
    let text = format!(
        "seed={}\naddress={}\nnetwork=testnet\nnonce=3\ncoin=sabbat\nto={}\namount=0.25\ntx={}\n",
        hex(&seed()),
        wallet.address,
        to,
        hex(&Tx::Signed(tx).encode()),
    );
    let path = format!(
        "{}/tests/fixtures/rust-vector.txt",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::write(path, text).unwrap();
}
