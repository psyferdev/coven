//! `coven-chain`: the chain layer that ties the pieces together.
//!
//! ```text
//!   pq-crypto    signatures (ML-DSA, ...)          \
//!   pq-votes     forward-secure vote keys           \
//!   coven-spells smart contracts (native)            >  coven-chain  ->  coven (CLI)
//!   coven-vm     smart contracts (Wasm)             /
//! ```
//!
//! | You want to understand...        | Read                                   |
//! |----------------------------------|----------------------------------------|
//! | who an account is                | `address.rs`                           |
//! | how a validator changes its key  | `announce.rs`, then `votekeys.rs`      |
//! | how a block becomes final        | `chain.rs`                             |
//! | who holds a seat, and the bond   | `seats.rs`                             |
//! | how validators are paid          | `rewards.rs`                           |
//! | the whole thing running          | `devnet.rs`                            |
//! | the numbers you can tune         | `settings.rs`                          |
//!
//! # What is real and what is not yet
//!
//! Real: post-quantum signatures on transactions and announcements, one-time
//! vote keys checked against an on-chain registry, instant finality at two
//! thirds, one account one vote, bonded seats that change only at a new moon
//! (a leaver's bond comes back after 3 days), spells (native and Wasm, deployable
//! by transaction) with gas, utility-based
//! rewards.
//!
//! Two networks (`network.rs`: a testnet with a faucet, and a mainnet with a
//! fixed 100,000,000 Sabbat), two coins, and fees paid in Sabbat and shared by
//! the validators (`fees.rs`).
//!
//! Not built: networking between machines (so mainnet only runs as a
//! rehearsal on one machine), a fee market, slashing (a bond is locked and
//! returned, never taken), vesting of the genesis allocations, leader
//! selection by randomness, persistence to disk, and spells calling spells. See the notes at the top of `chain.rs` and `rewards.rs`.
//! Nothing here has been audited.

mod address;
mod announce;
mod block;
mod chain;
mod codec;
mod devnet;
mod error;
mod fees;
mod genesis;
mod hash;
pub mod journal;
mod ledger;
mod lunar;
mod network;
mod report;
mod rewards;
mod seats;
mod settings;
mod spells;
mod tx;
mod validator;
mod votekeys;
mod wallet;

pub use address::{address_of, address_of_wire, native_code_hash, spell_address, wasm_code_hash};
pub use announce::{build as build_announcement, verify as verify_announcement, Verified};
pub use block::{vote_message, Block, Vote};
pub use chain::Chain;
pub use chain::{block_gas, tx_gas};
pub use devnet::{
    Config, Devnet, DEMO_GAS, FAUCET_COOLDOWN_SLOTS, FAUCET_ESBT, FAUCET_FEE_ALLOWANCE,
    FAUCET_NAME, FAUCET_SBBT, FAUCET_TAPS, FLAKY_EVERY, MAX_KEY_HEIGHT, MAX_MEMPOOL, MAX_WALLETS,
    MIN_KEY_HEIGHT, NAMES, TESTNET_VALIDATOR_SBBT,
};
pub use error::{Error, Result};
pub use fees::{cap as fee_cap, due as fee_due, FEE_POOL};
pub use genesis::{Allocation, Genesis};
pub use hash::{shake, short, Hash};
pub use journal::Input;
pub use ledger::{Coin, Ledger};
pub use lunar::{Moon, Phase, PHASES, SLOTS_PER_PHASE};
pub use network::{Network, Params};
pub use report::{
    Finalized, Released, Reward, SlotReport, SlotResult, TxKind, TxOutcome, TxReport,
};
pub use rewards::{split, Utility};
pub use seats::{is_new_moon, next_new_moon, Seat, Seats};
pub use settings::*;
pub use spells::{
    media_address, spaces_address, streams_address, Deployed, NativeEntry, Registry, World,
    SPELL_MESSAGE_DOMAIN,
};
pub use tx::{Body, SignedTx, Tx};
pub use validator::{Action, Behavior, Validator, ROTATE_WHEN_LEFT};
pub use votekeys::{Accepted, VoteKeys};
pub use wallet::Wallet;
