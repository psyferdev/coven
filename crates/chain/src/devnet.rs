//! The devnet: a whole chain with its validators, running in one process.
//!
//! One call to `step` plays one slot: validators do their housekeeping (rotate
//! vote keys), a little demo traffic is created, the leader builds a block,
//! everyone votes, the chain finalizes it and pays out. The result is a
//! `SlotReport` that the log (or the front end) shows.
//!
//! Dev notes:
//! - **What is real:** every signature (identity and vote keys), every vote
//!   check, the spell execution, rotations, rewards. **What is simulated:**
//!   the network. All validators live in this process, so "sending a vote" is
//!   a function call. There is no gossip, latency or forking.
//! - **Devnet keys come from names.** `alice` always gets the same keys, so
//!   addresses stay the same between runs and logs are comparable. That also
//!   means these keys are public knowledge: never put value behind them.
//! - **The demo traffic** (token transfers around a ring, an occasional coin
//!   transfer) exists so a fresh chain has something to show. `Config::traffic`
//!   turns it off.
//! - **The last validator is flaky on purpose** (`Config::flaky`): it skips
//!   every third vote and turn, which makes the utility rewards visible.
//! - **Two networks, one process.** `Config::network` picks the rules
//!   (`network.rs`). The TESTNET gives every validator some Sabbat for fees and
//!   funds a `faucet` wallet that hands out a little to anyone, once per
//!   cooldown. The MAINNET is a REHEARSAL: the real genesis rules (exactly
//!   100,000,000 Sabbat, the real bond and rewards), no faucet, and the
//!   allocation held by wallets whose keys come from their names, so anyone can
//!   spend them. It shows what mainnet will look like; it is not mainnet.
//! - **The chain's own wallets** (`faucet`, and on the rehearsal `community`,
//!   `treasury`, `ecosystem`) are visible but cannot be driven by hand
//!   (`Devnet::submit_as` refuses them); only the faucet's own rule spends
//!   from the faucet.

use crate::block::Block;
use crate::chain::{block_capacity, Chain};
use crate::error::{Error, Result};
use crate::fees;
use crate::genesis::{Allocation, Genesis};
use crate::hash::shake;
use crate::ledger::Coin;
use crate::network::Network;
use crate::report::{SlotReport, SlotResult, TxKind, TxOutcome, TxReport};
use crate::settings::{
    MAINNET_ALLOCATION, MAINNET_SBBT_SUPPLY, MAX_TX_GAS, MIN_ACTIVATION_DELAY, SBBT_UNIT,
    SLOTS_PER_MOON, UNBOND_MOONS,
};
use crate::spells::NativeEntry;
use crate::tx::{Body, Tx};
use crate::validator::{Action, Behavior, Validator, ACTIVATION_SLACK, ROTATE_WHEN_LEFT};
use crate::wallet::Wallet;
use coven_spells::{method, Address, Amount, ManagedToken, Reader, Writer};
use coven_vm::Vm;
use std::collections::{BTreeMap, BTreeSet};

// ── Settings ────────────────────────────────────────────────────────────
/// Names given to validators, in order. Also the most you can run.
pub const NAMES: [&str; 10] = [
    "alice", "bob", "carol", "dave", "erin", "frank", "grace", "heidi", "ivan", "judy",
];
/// One whole token of the demo spell (it has 9 decimals).
pub const TOKEN_UNIT: Amount = 1_000_000_000;
/// Tokens created when the demo spell is deployed, all given to the first validator.
const TOKEN_SUPPLY: Amount = 1_000_000 * TOKEN_UNIT;
/// What the first validator sends to each of the others to get things going.
const TOKEN_FUNDING: Amount = 100 * TOKEN_UNIT;
/// Gas given to each demo transaction.
/// Gas limit the devnet gives its own demo calls (and the front end's token buttons).
pub const DEMO_GAS: u64 = 200_000;
/// Every this-many slots, one validator sends a few coins to another.
const COIN_TRANSFER_EVERY: u64 = 5;
const COIN_TRANSFER_AMOUNT: u128 = 25;
/// A flaky validator is silent in every slot divisible by this.
pub const FLAKY_EVERY: u64 = 3;
/// Most wallets people can create. Each holds a key in memory.
pub const MAX_WALLETS: usize = 20;
/// Most transactions that may wait for a block. Beyond this, new ones are refused.
pub const MAX_MEMPOOL: usize = 500;
/// Longest wallet name.
const MAX_NAME_LEN: usize = 16;
/// What the testnet faucet hands out each tap: 250 Esbat (enough for a seat),
/// 100 Sabbat (about 100,000 plain transfers of fees), and 100 demo tokens
/// (base units). The faucet is one wallet with its own balance, so it can run
/// dry; it never borrows from a validator.
pub const FAUCET_ESBT: u128 = 250;
pub const FAUCET_SBBT: u128 = 100 * SBBT_UNIT;
pub const FAUCET_TOKENS: Amount = 100 * TOKEN_UNIT;
/// How long an address waits between taps, in slots (30 slots is 2 minutes at
/// the 4 s slot time). Per address, so making wallets gets round it, but a
/// devnet has at most `MAX_WALLETS` of them.
pub const FAUCET_COOLDOWN_SLOTS: u64 = 30;
/// How many taps the faucet is stocked for at genesis (`Config::faucet_taps`).
/// It is created with exactly that many taps' worth of Esbat, Sabbat (the
/// testnet's Sabbat is play money, with no fixed total) and tokens, plus
/// `FAUCET_FEE_ALLOWANCE` of Sabbat per tap to pay its own fees. When the stock
/// is gone the faucet says so (`Error::FaucetDry`) and stays dry: nothing
/// tops it up.
pub const FAUCET_TAPS: u64 = 1_000;
/// Sabbat per tap set aside for the faucet's own fees: 5 SBBT, far more than
/// the three transactions of a tap ever cost (about 0.003 SBBT plus gas).
pub const FAUCET_FEE_ALLOWANCE: u128 = 5 * SBBT_UNIT;
/// The faucet's wallet name. Reserved: nobody else can create it.
pub const FAUCET_NAME: &str = "faucet";
/// Each testnet validator starts with this much Sabbat, so it can pay fees.
pub const TESTNET_VALIDATOR_SBBT: u128 = 1_000 * SBBT_UNIT;
/// Shortest vote key a devnet accepts: at least twice the rotation window.
pub const MIN_KEY_HEIGHT: u8 = 5;
/// Longest: making a key takes time proportional to its slots, and every
/// validator makes one at start and again at each rotation.
pub const MAX_KEY_HEIGHT: u8 = 10;

const _: () = assert!((1u64 << MIN_KEY_HEIGHT) >= 2 * ROTATE_WHEN_LEFT);

#[derive(Debug, Clone)]
pub struct Config {
    /// How many validators (4 to 10 is sensible; fewer than 4 cannot tolerate
    /// a silent one).
    pub validators: usize,
    /// Each vote key lasts `2^key_height` slots. Small on purpose, so rotation
    /// happens within a short run.
    pub key_height: u8,
    /// Make the last validator flaky.
    pub flaky: bool,
    /// Create demo transactions.
    pub traffic: bool,
    /// Moons a bond stays locked after its seat stops voting. The real value
    /// is 3 days (`UNBOND_MOONS`); use a small one to watch a leave finish.
    pub unbond_moons: u64,
    /// The demo token as compiled Wasm (`guests/managed-token`), run through
    /// the VM. `None` runs the same spell natively, compiled into the node.
    /// The two behave the same (see the parity tests); this option exists so
    /// a devnet can exercise the whole path: transaction, registry, VM.
    pub token_wasm: Option<Vec<u8>>,
    /// Which rules to run (see `network.rs`). `Mainnet` is a rehearsal.
    pub network: Network,
    /// How many taps the testnet faucet is stocked for (`FAUCET_TAPS`).
    pub faucet_taps: u64,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            validators: 4,
            key_height: 5,
            flaky: true,
            traffic: true,
            unbond_moons: UNBOND_MOONS,
            token_wasm: None,
            network: Network::Testnet,
            faucet_taps: FAUCET_TAPS,
        }
    }
}

pub struct Devnet {
    chain: Chain,
    validators: Vec<Validator>,
    wallets: Vec<Wallet>,
    mempool: Vec<Tx>,
    token: Address,
    traffic: bool,
    /// How many validators the chain started with. The demo traffic uses only
    /// these, so seats that come and go do not disturb it.
    founders: usize,
    key_height: u8,
    /// Accounts that have applied for a seat and are waiting for the chain to
    /// say yes. They become validators when it does.
    applicants: Vec<Validator>,
    /// Names of the chain's own wallets (see the dev notes).
    system: BTreeSet<String>,
    /// The slot each address last tapped the faucet.
    taps: BTreeMap<Address, u64>,
}

impl Devnet {
    pub fn new(config: &Config) -> Result<Self> {
        if !(1..=NAMES.len()).contains(&config.validators) {
            return Err(Error::Malformed("validator count (1 to 10)"));
        }
        // A key must outlast the rotation window twice over, or a validator
        // could run dry before its replacement goes live.
        if !(MIN_KEY_HEIGHT..=MAX_KEY_HEIGHT).contains(&config.key_height) {
            return Err(Error::Malformed("key height (5 to 10)"));
        }

        let mut validators = Vec::new();
        let mut genesis = Vec::new();
        for (index, name) in NAMES.iter().take(config.validators).enumerate() {
            let behavior =
                if config.flaky && config.validators > 1 && index + 1 == config.validators {
                    Behavior::Flaky { every: FLAKY_EVERY }
                } else {
                    Behavior::Steady
                };
            let seed = shake::<32>("coven/devnet/v0", &[name.as_bytes()]);
            let (validator, announcement) =
                Validator::new(name, &seed, config.key_height, behavior)?;
            validators.push(validator);
            genesis.push(announcement);
        }

        let network = config.network;
        let mut start = Genesis::new(network);
        start.founders = genesis;
        let mut system = BTreeSet::new();
        let mut wallets = Vec::new();
        let addresses: Vec<Address> = validators.iter().map(|v| v.address).collect();
        let mut chain_wallet = |name: &str| -> Result<Address> {
            let seed = shake::<32>("coven/devnet/wallet/v0", &[name.as_bytes()]);
            let wallet = Wallet::new(name, &seed)?;
            let address = wallet.address;
            system.insert(name.to_string());
            wallets.push(wallet);
            Ok(address)
        };
        let mut give = |label: &str, coin: Coin, who: Address, amount: u128| {
            start.allocations.push(Allocation {
                label: label.to_string(),
                coin,
                who,
                amount,
            });
        };
        match network {
            Network::Testnet => {
                for who in &addresses {
                    give("validator", Coin::Sabbat, *who, TESTNET_VALIDATOR_SBBT);
                }
                let faucet = chain_wallet(FAUCET_NAME)?;
                let taps = u128::from(config.faucet_taps);
                give(FAUCET_NAME, Coin::Esbat, faucet, taps * FAUCET_ESBT);
                give(
                    FAUCET_NAME,
                    Coin::Sabbat,
                    faucet,
                    taps * (FAUCET_SBBT + FAUCET_FEE_ALLOWANCE),
                );
            }
            Network::Mainnet => {
                for (label, percent) in MAINNET_ALLOCATION {
                    let total = MAINNET_SBBT_SUPPLY / 100 * percent;
                    if label == "founders" {
                        // Split evenly among the founders; any rounding
                        // left over goes to the first.
                        let each = total / addresses.len() as u128;
                        let rest = total - each * addresses.len() as u128;
                        for (index, who) in addresses.iter().enumerate() {
                            let extra = if index == 0 { rest } else { 0 };
                            give(label, Coin::Sabbat, *who, each + extra);
                        }
                    } else {
                        let who = chain_wallet(label)?;
                        give(label, Coin::Sabbat, who, total);
                    }
                }
            }
        }
        let mut chain = Chain::from_genesis(&start)?;
        chain.seats.set_unbond_moons(config.unbond_moons);
        let admin = validators[0].address;
        let init = Writer::new()
            .byte(method::DEPLOY)
            .address(admin)
            .amount(TOKEN_SUPPLY)
            .finish();
        let token = match &config.token_wasm {
            Some(wasm) => {
                chain
                    .spells
                    .deploy_wasm(&Vm::default(), admin, 0, wasm, &init, 0, MAX_TX_GAS)?
                    .address
            }
            None => {
                let entry: NativeEntry = ManagedToken::dispatch;
                chain
                    .spells
                    .deploy_native(admin, 0, "managed_token", entry, &init, 0, DEMO_GAS)?
                    .address
            }
        };

        // The faucet's stock of demo tokens is part of genesis too: the admin
        // hands it over before the first block, as a plain call.
        if network.has_faucet() {
            let faucet = wallets[0].address;
            let input = Writer::new()
                .byte(method::TRANSFER)
                .address(faucet)
                .amount(Amount::from(config.faucet_taps) * FAUCET_TOKENS)
                .finish();
            let done = chain.spells.call(token, admin, 0, DEMO_GAS, &input)?;
            done.result
                .map_err(|_| Error::Malformed("faucet token stock"))?;
        }

        Ok(Self {
            chain,
            validators,
            wallets,
            mempool: Vec::new(),
            token,
            traffic: config.traffic,
            founders: config.validators,
            key_height: config.key_height,
            applicants: Vec::new(),
            system,
            taps: BTreeMap::new(),
        })
    }

    // ── Reading ─────────────────────────────────────────────────────────
    pub fn chain(&self) -> &Chain {
        &self.chain
    }

    /// Which rules this devnet runs.
    pub fn network(&self) -> Network {
        self.chain.network()
    }

    /// The demo token spell.
    pub fn token(&self) -> Address {
        self.token
    }

    /// `(name, address)` for every validator, in the order they were made.
    pub fn accounts(&self) -> Vec<(String, Address)> {
        self.validators
            .iter()
            .map(|v| (v.name.clone(), v.address))
            .collect()
    }

    /// The vote key a validator is using: first slot and number of slots.
    pub fn key_span(&self, name: &str) -> Option<(u64, u32)> {
        self.validators
            .iter()
            .find(|v| v.name == name)
            .map(Validator::key_span)
    }

    /// Transactions waiting for a block.
    pub fn mempool_len(&self) -> usize {
        self.mempool.len()
    }

    /// How much of the demo token `who` holds (a read-only call).
    pub fn token_balance(&self, who: Address) -> Amount {
        let input = Writer::new().byte(method::BALANCE_OF).address(who).finish();
        self.chain
            .spells
            .dry_run(self.token, who, self.chain.next_slot(), DEMO_GAS, &input)
            .ok()
            .and_then(|outcome| outcome.result.ok())
            .and_then(|bytes| Reader::new(&bytes).amount().ok())
            .unwrap_or(0)
    }

    // ── Accounts people can use ─────────────────────────────────────────
    /// Makes a wallet: an account with no vote key, for sending and holding.
    /// Names are 1 to 16 letters, digits, `-` or `_`, and unique among all
    /// validators and wallets.
    pub fn create_wallet(&mut self, name: &str) -> Result<Address> {
        let name = name.to_ascii_lowercase();
        let usable = !name.is_empty()
            && name.len() <= MAX_NAME_LEN
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        let theirs = self
            .wallets
            .iter()
            .filter(|w| !self.system.contains(&w.name))
            .count();
        if !usable || self.address_of(&name).is_some() || theirs >= MAX_WALLETS {
            return Err(Error::BadName(name));
        }
        let seed = shake::<32>("coven/devnet/wallet/v0", &[name.as_bytes()]);
        let wallet = Wallet::new(&name, &seed)?;
        let address = wallet.address;
        self.wallets.push(wallet);
        Ok(address)
    }

    /// `(name, address)` for every wallet, in the order they were made.
    pub fn wallets(&self) -> Vec<(String, Address)> {
        self.wallets
            .iter()
            .map(|w| (w.name.clone(), w.address))
            .collect()
    }

    /// The address of a validator or wallet by name.
    pub fn address_of(&self, name: &str) -> Option<Address> {
        let validators = self.validators.iter().map(|v| (&v.name, v.address));
        let wallets = self.wallets.iter().map(|w| (&w.name, w.address));
        validators
            .chain(wallets)
            .find(|(n, _)| n.as_str() == name)
            .map(|(_, address)| address)
    }

    /// Whether `name` is one of the chain's own wallets (the faucet, and the
    /// mainnet rehearsal's allocation wallets).
    pub fn is_system(&self, name: &str) -> bool {
        self.system.contains(name)
    }

    /// Hands `to` a little to start with: `FAUCET_ESBT` Esbat, `FAUCET_SBBT`
    /// Sabbat and `FAUCET_TOKENS` demo tokens, sent by the faucet wallet as
    /// three ordinary transactions. Testnet only, and once per address per
    /// `FAUCET_COOLDOWN_SLOTS`. The faucet pays the fees itself.
    pub fn faucet(&mut self, to: Address) -> Result<()> {
        if !self.network().has_faucet() {
            return Err(Error::FaucetOff);
        }
        let slot = self.chain.next_slot();
        if let Some(last) = self.taps.get(&to) {
            let ready_at = last + FAUCET_COOLDOWN_SLOTS;
            if slot < ready_at {
                return Err(Error::FaucetCooldown { ready_at });
            }
        }
        // Three taps' worth of fees is far less than this; the check is for
        // the coins the tap itself hands out.
        let faucet = self.address_of(FAUCET_NAME).ok_or(Error::FaucetOff)?;
        let ledger = &self.chain.ledger;
        if ledger.balance_of(Coin::Esbat, faucet) < FAUCET_ESBT
            || ledger.balance_of(Coin::Sabbat, faucet)
                < FAUCET_SBBT + fees::cap(&token_transfer_body(self.token, to, 0))
            || self.token_balance(faucet) < FAUCET_TOKENS
        {
            return Err(Error::FaucetDry);
        }
        for body in [
            Body::Transfer {
                coin: Coin::Esbat,
                to,
                amount: FAUCET_ESBT,
            },
            Body::Transfer {
                coin: Coin::Sabbat,
                to,
                amount: FAUCET_SBBT,
            },
            token_transfer_body(self.token, to, FAUCET_TOKENS),
        ] {
            self.submit_signed(FAUCET_NAME, body)?;
        }
        self.taps.insert(to, slot);
        Ok(())
    }

    /// The slot after which `to` may tap the faucet again, if it must wait.
    pub fn faucet_ready_at(&self, to: Address) -> Option<u64> {
        let ready_at = self.taps.get(&to)? + FAUCET_COOLDOWN_SLOTS;
        (self.chain.next_slot() < ready_at).then_some(ready_at)
    }

    // ── Sending transactions ────────────────────────────────────────────
    /// Signs `body` as the named validator or wallet (we hold all the devnet
    /// keys) and puts it in the waiting list. Returns the account's address.
    /// Refused for the chain's own wallets, and for a sender that cannot cover
    /// the most the transaction could cost in Sabbat.
    pub fn submit_as(&mut self, name: &str, body: Body) -> Result<Address> {
        if self.system.contains(name) {
            return Err(Error::Malformed("account name (it belongs to the chain)"));
        }
        self.submit_signed(name, body)
    }

    /// `submit_as` without the guard on the chain's own wallets.
    fn submit_signed(&mut self, name: &str, body: Body) -> Result<Address> {
        if self.mempool.len() >= MAX_MEMPOOL {
            return Err(Error::MempoolFull(self.mempool.len()));
        }
        let network = self.network();
        let nonce = self.next_nonce(name)?;
        let sender = self
            .address_of(name)
            .ok_or(Error::Malformed("account name"))?;
        let need = fees::cap(&body);
        let have = self.chain.ledger.balance_of(Coin::Sabbat, sender);
        if have < need {
            return Err(Error::CannotPayFee { have, need });
        }
        let signed = if let Some(v) = self.validators.iter_mut().find(|v| v.name == name) {
            (v.address, v.sign_tx(network, nonce, body)?)
        } else if let Some(w) = self.wallets.iter_mut().find(|w| w.name == name) {
            (w.address, w.sign_tx(network, nonce, body)?)
        } else {
            return Err(Error::Malformed("account name"));
        };
        self.mempool.push(Tx::Signed(signed.1));
        Ok(signed.0)
    }

    /// Queues a transaction that was signed somewhere else (a wallet on the
    /// user's own device). Everything is checked here, because nobody else
    /// has: the signature is valid *for this network*, the sender is not one
    /// of the chain's own wallets, the transaction number is the next one
    /// (counting what is already waiting), and the sender can cover the most
    /// it could cost. Returns the sender.
    pub fn submit_raw(&mut self, tx: Tx) -> Result<Address> {
        let Tx::Signed(signed) = tx else {
            // Rotation announcements come from validators' own nodes, not wallets.
            return Err(Error::Malformed(
                "transaction (only signed transfers and calls)",
            ));
        };
        if self.mempool.len() >= MAX_MEMPOOL {
            return Err(Error::MempoolFull(self.mempool.len()));
        }
        let sender = signed.sender(self.network())?;
        if self
            .system
            .iter()
            .any(|name| self.address_of(name) == Some(sender))
        {
            return Err(Error::Malformed("sender (it belongs to the chain)"));
        }
        let expected = self.next_nonce_of(sender);
        if signed.nonce != expected {
            return Err(Error::BadNonce {
                expected,
                got: signed.nonce,
            });
        }
        let need = fees::cap(&signed.body);
        let have = self.chain.ledger.balance_of(Coin::Sabbat, sender);
        if have < need {
            return Err(Error::CannotPayFee { have, need });
        }
        self.mempool.push(Tx::Signed(signed));
        Ok(sender)
    }

    // ── Seats ───────────────────────────────────────────────────────────
    /// Applies for a seat in the circle. The account (a wallet, or a validator
    /// that gave its seat up) must hold the network's seat bond; the chain locks it when the
    /// application goes into a block. The seat starts voting at the next new
    /// moon that is far enough away. Returns that slot.
    pub fn join(&mut self, name: &str) -> Result<u64> {
        let name = name.to_ascii_lowercase();
        let address = self
            .address_of(&name)
            .ok_or(Error::Malformed("account name"))?;
        if self.chain.seats.holds(address) {
            return Err(Error::AlreadySeated(address));
        }
        if self.system.contains(&name) {
            return Err(Error::Malformed("account name (it belongs to the chain)"));
        }
        let have = self.chain.ledger.balance(address);
        let need = self.chain.params().seat_bond;
        if have < need {
            return Err(Error::InsufficientFunds { have, need });
        }
        if self.mempool.len() >= MAX_MEMPOOL {
            return Err(Error::MempoolFull(self.mempool.len()));
        }
        let earliest = self.chain.next_slot() + MIN_ACTIVATION_DELAY + ACTIVATION_SLACK;
        let first_slot = earliest.next_multiple_of(SLOTS_PER_MOON);
        self.chain.seats.check_join(first_slot)?;

        let bytes = if let Some(validator) = self.validators.iter_mut().find(|v| v.name == name) {
            // It held a seat before: apply again with a fresh vote key.
            let Action::Announce(bytes) = validator.reapply(first_slot)?;
            bytes
        } else {
            // A wallet applies with its own identity, so its address stays the same.
            let seed = shake::<32>("coven/devnet/wallet/v0", &[name.as_bytes()]);
            let (applicant, bytes) =
                Validator::new_joining(&name, &seed, self.key_height, first_slot)?;
            self.applicants.retain(|a| a.name != name);
            self.applicants.push(applicant);
            bytes
        };
        self.mempool.push(Tx::Announce(bytes));
        Ok(first_slot)
    }

    /// Asks the account's seat to stop voting at the next new moon. Its bond
    /// comes back in the same slot.
    pub fn leave(&mut self, name: &str) -> Result<()> {
        let address = self
            .address_of(name)
            .ok_or(Error::Malformed("account name"))?;
        self.chain.seats.check_exit(address)?;
        self.submit_as(name, Body::Leave).map(|_| ())
    }

    /// `(name, address, first slot)` for accounts that have applied for a seat
    /// and are still waiting for a block to carry the application.
    pub fn applicants(&self) -> Vec<(String, Address, u64)> {
        self.applicants
            .iter()
            .map(|a| (a.name.clone(), a.address, a.key_span().0))
            .collect()
    }

    // ── Vote keys ───────────────────────────────────────────────────────
    /// Asks a validator to start rotating its vote key now. Returns `false`
    /// if one is already on its way.
    pub fn rotate(&mut self, name: &str) -> Result<bool> {
        let slot = self.chain.next_slot();
        let validator = self
            .validators
            .iter_mut()
            .find(|v| v.name == name)
            .ok_or(Error::Malformed("validator name"))?;
        // Without a seat, a new key from this account would be read as an
        // application (see `Chain::accept_announcement`), not a rotation.
        if !self.chain.seats.holds(validator.address) {
            return Err(Error::NoSeat(validator.address));
        }
        match validator.rotate_now(slot)? {
            Some(Action::Announce(bytes)) => {
                self.mempool.push(Tx::Announce(bytes));
                Ok(true)
            }
            None => Ok(false),
        }
    }

    /// Whether the named validator is the flaky one.
    pub fn is_flaky(&self, name: &str) -> bool {
        self.validators
            .iter()
            .find(|v| v.name == name)
            .is_some_and(|v| matches!(v.behavior(), Behavior::Flaky { .. }))
    }

    /// Whether the named validator has a new vote key on its way.
    pub fn rotation_pending(&self, name: &str) -> bool {
        self.validators
            .iter()
            .find(|v| v.name == name)
            .is_some_and(Validator::rotation_pending)
    }

    // ── Playing a slot ──────────────────────────────────────────────────
    /// Plays one slot and says what happened.
    pub fn step(&mut self) -> SlotReport {
        let slot = self.chain.next_slot();
        self.housekeeping(slot);
        if self.traffic {
            self.make_traffic(slot);
        }
        let activated = self.chain.votekeys.activating_at(slot);
        let validators = self.chain.validators(slot).len();
        let report = |result| SlotReport {
            slot,
            validators,
            activated: activated.clone(),
            result,
        };

        let Some(leader) = self.chain.leader(slot) else {
            self.chain.skip_slot();
            return report(SlotResult::Skipped {
                leader: None,
                reason: "no validators can vote".into(),
            });
        };
        let silent = self
            .validators
            .iter()
            .find(|v| v.address == leader)
            .is_none_or(|v| !v.will_propose(slot));
        if silent {
            self.chain.skip_slot();
            return report(SlotResult::Skipped {
                leader: Some(leader),
                reason: "the leader stayed silent".into(),
            });
        }

        let block = self.build_block(slot, leader);
        let id = block.hash();
        let circle = self.chain.validators(slot);
        let votes: Vec<_> = self
            .validators
            .iter_mut()
            .filter(|v| circle.contains(&v.address))
            .filter_map(|v| v.vote(slot, &id))
            .collect();

        match self.chain.finalize(&block, &votes) {
            Ok(done) => {
                self.learn_from(&done.txs);
                report(SlotResult::Finalized(done))
            }
            Err(error) => {
                self.chain.skip_slot();
                // The block did not make it; its transactions get another try.
                let mut again = block.txs;
                again.append(&mut self.mempool);
                self.mempool = again;
                report(SlotResult::Skipped {
                    leader: Some(leader),
                    reason: error.to_string(),
                })
            }
        }
    }

    // ── Internals ───────────────────────────────────────────────────────
    /// Lets every validator rotate keys; announcements join the waiting list.
    fn housekeeping(&mut self, slot: u64) {
        // An application whose moon has come and gone without being accepted is dead.
        self.applicants.retain(|a| a.key_span().0 > slot);
        for validator in &mut self.validators {
            // Only a seat holder keeps its vote key fresh; one that left would
            // have its rotation refused as a new application.
            if !self.chain.seats.holds(validator.address) {
                continue;
            }
            if let Ok((_, actions)) = validator.maintain(slot) {
                for action in actions {
                    match action {
                        Action::Announce(bytes) => self.mempool.push(Tx::Announce(bytes)),
                    }
                }
            }
        }
    }

    /// Picks waiting transactions the chain will accept, up to the block limit.
    fn build_block(&mut self, slot: u64, proposer: Address) -> Block {
        let mut nonces = BTreeMap::new();
        let mut txs = Vec::new();
        let mut later = Vec::new();
        for tx in std::mem::take(&mut self.mempool) {
            if txs.len() >= block_capacity() {
                later.push(tx);
            } else if self.chain.admit(slot, &tx, &mut nonces).is_ok() {
                txs.push(tx);
            } // anything the chain refuses is dropped
        }
        self.mempool = later;
        Block {
            slot,
            parent: self.chain.head(),
            proposer,
            txs,
        }
    }

    /// Learns what the chain did with announcements: an accepted application
    /// turns its applicant into a validator, and a refused one is forgotten
    /// (a validator is told, so it can try again).
    fn learn_from(&mut self, txs: &[TxReport]) {
        for tx in txs {
            let (TxKind::Announce, Some(sender)) = (&tx.kind, tx.sender) else {
                continue;
            };
            match &tx.outcome {
                TxOutcome::Announced { joined: true, .. } => self.seat_applicant(sender),
                TxOutcome::Rejected { .. } => {
                    self.applicants.retain(|a| a.address != sender);
                    if let Some(v) = self.validators.iter_mut().find(|v| v.address == sender) {
                        v.announcement_failed();
                    }
                }
                _ => {}
            }
        }
    }

    /// The chain accepted this applicant: it is a validator now, not a wallet.
    fn seat_applicant(&mut self, who: Address) {
        if let Some(index) = self.applicants.iter().position(|a| a.address == who) {
            let applicant = self.applicants.remove(index);
            self.wallets.retain(|w| w.address != who);
            self.validators.push(applicant);
        }
    }

    /// The number a new transaction from `name` must carry: the ledger's
    /// count plus transactions of theirs already waiting.
    fn next_nonce(&self, name: &str) -> Result<u64> {
        let address = self
            .address_of(name)
            .ok_or(Error::Malformed("account name"))?;
        Ok(self.next_nonce_of(address))
    }

    /// The same, for any address.
    pub fn next_nonce_of(&self, address: Address) -> u64 {
        let network = self.network();
        let waiting = self
            .mempool
            .iter()
            .filter(|tx| matches!(tx, Tx::Signed(s) if s.sender(network).ok() == Some(address)))
            .count() as u64;
        self.chain.ledger.nonce(address) + waiting
    }

    /// A little demo activity so a new chain has something to show.
    fn make_traffic(&mut self, slot: u64) {
        let count = self.founders;
        if count < 2 {
            return;
        }
        let index = slot as usize % count;
        let (from, to) = (
            self.validators[index].name.clone(),
            self.validators[(index + 1) % count].address,
        );

        // First, the first validator hands out starting tokens, one per slot.
        if (1..count as u64).contains(&slot) {
            let receiver = self.validators[slot as usize].address;
            let first = self.validators[0].name.clone();
            let _ = self.send_tokens(&first, receiver, TOKEN_FUNDING);
        } else if slot >= count as u64 {
            // Then everyone passes a few tokens to the next in a ring.
            let _ = self.send_tokens(&from, to, (1 + slot % 9) as Amount * TOKEN_UNIT);
        }

        if slot > 0 && slot.is_multiple_of(COIN_TRANSFER_EVERY) {
            let sender = &self.validators[index];
            if self.chain.ledger.balance(sender.address) >= COIN_TRANSFER_AMOUNT * 2 {
                let _ = self.submit_as(
                    &from,
                    Body::Transfer {
                        coin: Coin::Esbat,
                        to,
                        amount: COIN_TRANSFER_AMOUNT,
                    },
                );
            }
        }
    }

    fn send_tokens(&mut self, from: &str, to: Address, amount: Amount) -> Result<()> {
        let body = token_transfer_body(self.token, to, amount);
        self.submit_as(from, body).map(|_| ())
    }
}

/// A call to the demo token's `transfer`.
fn token_transfer_body(token: Address, to: Address, amount: Amount) -> Body {
    let input = Writer::new()
        .byte(method::TRANSFER)
        .address(to)
        .amount(amount)
        .finish();
    Body::Call {
        spell: token,
        gas_limit: DEMO_GAS,
        input,
    }
}
