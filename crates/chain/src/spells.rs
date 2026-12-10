//! The spell registry: every piece of code on the chain, every deployed
//! spell, and each spell's own storage.
//!
//! ```text
//! code hash      ->  code (native or Wasm)          many spells can share one
//! spell address  ->  { code hash, State }
//! ```
//!
//! Dev notes:
//! - **Code and spells are separate.** Deploying Wasm puts its code on the
//!   chain under its hash; any spell can then make more spells running the
//!   same code with `ctx.deploy(code_hash, ..)` (a factory), without
//!   uploading it again.
//! - **Transactions run in a journal** (`coven_spells::world`): calls between
//!   spells, coins moving, spells made by spells, events. `World` is what
//!   the journal reads (this registry plus the ledger); `apply` writes the
//!   finished journal back, all at once, only if the transaction succeeded.
//! - **One `State` per spell.** Two spells never share storage.
//! - **Native or Wasm, same interface.** A native spell is a Rust function
//!   compiled into the node (like `ManagedToken::dispatch`); a Wasm spell is
//!   uploaded bytes run by `coven-vm`. Callers cannot tell which is which,
//!   and the parity tests prove they behave the same.
//! - **Deploy runs the setup call.** If it fails, NOTHING is registered, so
//!   there are no half-set-up spells.
//! - **Built-in spells.** `Registry::with_built_ins` is what a new chain starts
//!   with: `Spaces` (small websites, see `coven_spells::Spaces`),
//!   `Streams` (names, profiles and posts, see `coven_spells::Streams`) and
//!   `Media` (files paid for on the chain, kept beside it; `coven_spells::Media`).
//!   They are deployed by `Address::ZERO` at slot 0 with a fixed salt, so
//!   their addresses are the same on every chain and every node. Because they
//!   are compiled into the node, every node must run the same version;
//!   changing their rules is a hard fork, like changing any other rule.
//! - **Signatures a spell checks** (`ctx.verify`) are over
//!   `SPELL_MESSAGE_DOMAIN || message`, never the bare message, so nothing a
//!   person signs for a spell can be replayed as a transaction (Ethereum's
//!   EIP-191 lesson).
//! - **Not built:** upgrades, deleting a spell, and saving the registry to
//!   disk (the journal replays it).

use crate::address::{address_of, native_code_hash, spell_address, wasm_code_hash};
use crate::error::{Error, Result};
use crate::hash::Hash;
use crate::ledger::{Coin, Ledger};
use coven_spells::{
    create, execute, media_method, space_method, stream_method, Address, Amount, Asset, Backend,
    Call, Changes, CodeHash, Context, Create, Event, HashKind, Journal, Media, Outcome, Spaces,
    State, Streams,
};
use coven_vm::{Program, Vm};
use sha2::{Digest as _, Sha256};
use sha3::{Keccak256, Sha3_256};
use std::collections::BTreeMap;

/// Who deploys the chain's built-in spells. Nobody holds a key for it.
const BUILT_IN_DEPLOYER: Address = Address::ZERO;
/// The name (and so the code id) of the Spaces spell.
const SPACES_NAME: &str = "coven/spaces";
/// Gas for a built-in spell's setup call.
const BUILT_IN_GAS: u64 = 100_000;
/// What every message a spell checks a signature on starts with.
pub const SPELL_MESSAGE_DOMAIN: &[u8] = b"coven/spell-message/v0\0";

/// Where the Spaces spell lives, on every chain.
pub fn spaces_address() -> Address {
    spell_address(BUILT_IN_DEPLOYER, 0, &native_code_hash(SPACES_NAME))
}

/// The name (and so the code id) of the Streams spell.
const STREAMS_NAME: &str = "coven/streams";

/// Where the Streams spell lives, on every chain.
pub fn streams_address() -> Address {
    spell_address(BUILT_IN_DEPLOYER, 0, &native_code_hash(STREAMS_NAME))
}

/// The name (and so the code id) of the Media spell.
const MEDIA_NAME: &str = "coven/media";

/// Where the Media spell lives, on every chain.
pub fn media_address() -> Address {
    spell_address(BUILT_IN_DEPLOYER, 0, &native_code_hash(MEDIA_NAME))
}

/// The built-ins' ABI manifests (the format `#[spell]` writes), so wallets
/// and explorers can say what a call to them does. Only the methods people
/// sign are listed, plus the views tools use most.
const SPACES_ABI: &str = r#"{"coven_abi":1,"name":"Spaces","methods":[{"id":1,"name":"create","kind":"call","payable":false,"args":[{"name":"name","type":"string"},{"name":"html","type":"string"},{"name":"js","type":"string"},{"name":"css","type":"string"}],"returns":["u64"]},{"id":2,"name":"update","kind":"call","payable":false,"args":[{"name":"space","type":"u64"},{"name":"name","type":"string"},{"name":"html","type":"string"},{"name":"js","type":"string"},{"name":"css","type":"string"}],"returns":[]},{"id":3,"name":"set","kind":"call","payable":false,"args":[{"name":"space","type":"u64"},{"name":"key","type":"string"},{"name":"value","type":"string"}],"returns":[]}],"events":[]}"#;
const STREAMS_ABI: &str = r#"{"coven_abi":1,"name":"Streams","methods":[{"id":1,"name":"claim_name","kind":"call","payable":false,"args":[{"name":"name","type":"string"}],"returns":[]},{"id":2,"name":"set_profile","kind":"call","payable":false,"args":[{"name":"display","type":"string"},{"name":"bio","type":"string"},{"name":"link","type":"string"},{"name":"avatar","type":"string"}],"returns":[]},{"id":3,"name":"post","kind":"call","payable":false,"args":[{"name":"text","type":"string"},{"name":"reply_to","type":"u64"},{"name":"media","type":"string"}],"returns":["u64"]},{"id":4,"name":"like","kind":"call","payable":false,"args":[{"name":"post","type":"u64"}],"returns":[]},{"id":5,"name":"unlike","kind":"call","payable":false,"args":[{"name":"post","type":"u64"}],"returns":[]},{"id":9,"name":"owner_of","kind":"view","payable":false,"args":[{"name":"name","type":"string"}],"returns":["address"]},{"id":11,"name":"post_count","kind":"view","payable":false,"args":[],"returns":["u64"]}],"events":[]}"#;
const MEDIA_ABI: &str = r#"{"coven_abi":1,"name":"Media","methods":[{"id":1,"name":"add","kind":"call","payable":false,"args":[{"name":"cid","type":"bytes"},{"name":"size","type":"u64"},{"name":"type","type":"string"}],"returns":[]}],"events":[]}"#;

/// A spell compiled into the node: the same function Wasm spells export.
pub type NativeEntry = fn(&mut Context<'_>, &[u8]) -> coven_spells::Result<Vec<u8>>;

#[derive(Clone)]
enum Code {
    Native(NativeEntry),
    Wasm(Program),
}

struct Spell {
    code_hash: Hash,
    state: State,
}

/// What a successful deploy tells you.
#[derive(Debug)]
pub struct Deployed {
    pub address: Address,
    pub events: Vec<Event>,
    pub emitters: Vec<Address>,
    pub gas_used: u64,
}

#[derive(Default)]
pub struct Registry {
    codes: BTreeMap<Hash, Code>,
    /// The ABI manifests that came with Wasm code (`coven_vm::abi_of`), by
    /// code hash. A description for tools; nothing on the chain reads it.
    abis: BTreeMap<Hash, String>,
    spells: BTreeMap<Address, Spell>,
}

/// What a transaction runs against: the registry and (on the chain) the
/// ledger. Without a ledger, every balance is 0 and coins cannot move.
pub struct World<'c> {
    registry: &'c Registry,
    ledger: Option<&'c Ledger>,
}

impl Backend for World<'_> {
    fn storage(&self, spell: Address, key: &[u8]) -> Option<Vec<u8>> {
        self.registry.spells.get(&spell)?.state.get(key).cloned()
    }

    fn balance(&self, who: Address, asset: Asset) -> Option<Amount> {
        let coin = Coin::from_asset(asset)?;
        Some(self.ledger.map_or(0, |ledger| ledger.balance_of(coin, who)))
    }

    fn code_of(&self, spell: Address) -> Option<CodeHash> {
        self.registry.spells.get(&spell).map(|s| s.code_hash)
    }

    fn has_code(&self, code: &CodeHash) -> bool {
        self.registry.codes.contains_key(code)
    }

    fn spell_address(&self, deployer: Address, salt: u64, code: &CodeHash) -> Address {
        spell_address(deployer, salt, code)
    }

    fn run(
        &self,
        code: &CodeHash,
        ctx: &mut Context<'_>,
        input: &[u8],
    ) -> coven_spells::Result<Vec<u8>> {
        match self.registry.codes.get(code) {
            Some(Code::Native(entry)) => entry(ctx, input),
            Some(Code::Wasm(program)) => program.run(ctx, input),
            None => Err(coven_spells::Error::NoSuchCode),
        }
    }

    fn hash(&self, kind: HashKind, data: &[u8]) -> Option<[u8; 32]> {
        Some(match kind {
            HashKind::Sha256 => Sha256::digest(data).into(),
            HashKind::Sha3_256 => Sha3_256::digest(data).into(),
            HashKind::Keccak256 => Keccak256::digest(data).into(),
            HashKind::Blake3 => *blake3::hash(data).as_bytes(),
        })
    }

    fn verify(&self, signature: &[u8], message: &[u8]) -> coven_spells::Result<Option<Address>> {
        let mut signed = Vec::with_capacity(SPELL_MESSAGE_DOMAIN.len() + message.len());
        signed.extend_from_slice(SPELL_MESSAGE_DOMAIN);
        signed.extend_from_slice(message);
        Ok(match pq_crypto::wire::verify(&signed, signature) {
            Ok(scheme) => {
                let (_, public_key, _) =
                    pq_crypto::wire::parse(signature).expect("verified, so it parses");
                Some(address_of(scheme.id(), public_key))
            }
            Err(_) => None,
        })
    }
}

/// What one transaction's run of the spells produced.
pub struct Ran<T> {
    pub outcome: Outcome<T>,
    /// The finished journal, if the run succeeded and should be applied.
    pub changes: Option<Changes>,
}

impl Registry {
    /// The spells every chain starts with.
    pub fn with_built_ins() -> Result<Self> {
        let mut registry = Self::default();
        for (name, entry, init) in [
            (
                SPACES_NAME,
                Spaces::dispatch as NativeEntry,
                space_method::DEPLOY,
            ),
            (STREAMS_NAME, Streams::dispatch, stream_method::DEPLOY),
            (MEDIA_NAME, Media::dispatch, media_method::DEPLOY),
        ] {
            registry.deploy_native(BUILT_IN_DEPLOYER, 0, name, entry, &[init], 0, BUILT_IN_GAS)?;
        }
        registry.set_native_abi(native_code_hash(SPACES_NAME), SPACES_ABI);
        registry.set_native_abi(native_code_hash(STREAMS_NAME), STREAMS_ABI);
        registry.set_native_abi(native_code_hash(MEDIA_NAME), MEDIA_ABI);
        Ok(registry)
    }

    /// The registry as a transaction sees it.
    pub fn world<'c>(&'c self, ledger: Option<&'c Ledger>) -> World<'c> {
        World {
            registry: self,
            ledger,
        }
    }

    /// Deploys a spell that is compiled into the node. `name` identifies the
    /// code (it is hashed into the address), `init` is the setup call.
    #[allow(clippy::too_many_arguments)]
    pub fn deploy_native(
        &mut self,
        deployer: Address,
        salt: u64,
        name: &str,
        entry: NativeEntry,
        init: &[u8],
        slot: u64,
        gas_limit: u64,
    ) -> Result<Deployed> {
        let code_hash = native_code_hash(name);
        let added = self.add_code(code_hash, Code::Native(entry));
        let ran = self.run_create(None, deployer, code_hash, salt, &[], init, slot, gas_limit);
        self.finish_deploy(
            ran,
            code_hash,
            added,
            spell_address(deployer, salt, &code_hash),
            None,
        )
    }

    /// Deploys a spell from Wasm bytes, without coins (tests and tools).
    /// The VM checks the bytes first; a spell it refuses is never registered.
    #[allow(clippy::too_many_arguments)]
    pub fn deploy_wasm(
        &mut self,
        vm: &Vm,
        deployer: Address,
        salt: u64,
        wasm: &[u8],
        init: &[u8],
        slot: u64,
        gas_limit: u64,
    ) -> Result<Deployed> {
        let program = vm
            .load(wasm)
            .map_err(|why| Error::BadProgram(why.to_string()))?;
        let code_hash = wasm_code_hash(wasm);
        let added = self.add_wasm(code_hash, program, wasm);
        let ran = self.run_create(None, deployer, code_hash, salt, &[], init, slot, gas_limit);
        self.finish_deploy(
            ran,
            code_hash,
            added,
            spell_address(deployer, salt, &code_hash),
            None,
        )
    }

    /// A deploy transaction: put the Wasm on the chain and make a spell from
    /// it, its setup call carrying `value` from `deployer`, coins moving in
    /// `ledger`.
    #[allow(clippy::too_many_arguments)]
    pub fn deploy_wasm_tx(
        &mut self,
        vm: &Vm,
        ledger: &mut Ledger,
        deployer: Address,
        salt: u64,
        wasm: &[u8],
        init: &[u8],
        value: &[(Asset, Amount)],
        slot: u64,
        gas_limit: u64,
    ) -> Result<Deployed> {
        let program = vm
            .load(wasm)
            .map_err(|why| Error::BadProgram(why.to_string()))?;
        let code_hash = wasm_code_hash(wasm);
        let added = self.add_wasm(code_hash, program, wasm);
        let ran = self.run_create(
            Some(ledger),
            deployer,
            code_hash,
            salt,
            value,
            init,
            slot,
            gas_limit,
        );
        self.finish_deploy(
            ran,
            code_hash,
            added,
            spell_address(deployer, salt, &code_hash),
            Some(ledger),
        )
    }

    /// Calls a spell, with no coins and no ledger (tests and tools). `Err`
    /// means the call never ran (no such spell); a call that ran and failed
    /// is `Ok` with the failure inside the `Outcome`.
    pub fn call(
        &mut self,
        spell: Address,
        caller: Address,
        slot: u64,
        gas_limit: u64,
        input: &[u8],
    ) -> Result<Outcome<Vec<u8>>> {
        if !self.contains(spell) {
            return Err(Error::UnknownSpell(spell));
        }
        let ran = self.run_call(None, spell, caller, &[], slot, gas_limit, input);
        if let Some(changes) = ran.changes {
            self.apply(changes, None);
        }
        Ok(ran.outcome)
    }

    /// A call transaction: `value` moves from `caller` to the spell first,
    /// and every coin the spells move lands in `ledger`, all only if the
    /// call succeeds.
    #[allow(clippy::too_many_arguments)]
    pub fn call_tx(
        &mut self,
        ledger: &mut Ledger,
        spell: Address,
        caller: Address,
        value: &[(Asset, Amount)],
        slot: u64,
        gas_limit: u64,
        input: &[u8],
    ) -> Result<Outcome<Vec<u8>>> {
        if !self.contains(spell) {
            return Err(Error::UnknownSpell(spell));
        }
        let ran = self.run_call(Some(ledger), spell, caller, value, slot, gas_limit, input);
        if let Some(changes) = ran.changes {
            self.apply(changes, Some(ledger));
        }
        Ok(ran.outcome)
    }

    /// Like `call`, but never changes anything. For queries ("what is my
    /// balance?") and for previewing a call before sending it.
    pub fn dry_run(
        &self,
        spell: Address,
        caller: Address,
        slot: u64,
        gas_limit: u64,
        input: &[u8],
    ) -> Result<Outcome<Vec<u8>>> {
        self.dry_run_with(None, spell, caller, &[], slot, gas_limit, input)
    }

    /// `dry_run` with balances from `ledger` and coins attached.
    #[allow(clippy::too_many_arguments)]
    pub fn dry_run_with(
        &self,
        ledger: Option<&Ledger>,
        spell: Address,
        caller: Address,
        value: &[(Asset, Amount)],
        slot: u64,
        gas_limit: u64,
        input: &[u8],
    ) -> Result<Outcome<Vec<u8>>> {
        if !self.contains(spell) {
            return Err(Error::UnknownSpell(spell));
        }
        Ok(self
            .run_call(ledger, spell, caller, value, slot, gas_limit, input)
            .outcome)
    }

    pub fn contains(&self, spell: Address) -> bool {
        self.spells.contains_key(&spell)
    }

    /// Whether the spell at `spell` runs as Wasm in the VM. `false` for a
    /// native spell, and for an address with no spell.
    pub fn is_wasm(&self, spell: Address) -> bool {
        self.spells
            .get(&spell)
            .and_then(|s| self.codes.get(&s.code_hash))
            .is_some_and(|code| matches!(code, Code::Wasm(_)))
    }

    /// The code a spell runs.
    pub fn code_of(&self, spell: Address) -> Option<Hash> {
        self.spells.get(&spell).map(|s| s.code_hash)
    }

    /// Whether code with this hash is on the chain.
    pub fn has_code(&self, code: &Hash) -> bool {
        self.codes.contains_key(code)
    }

    /// Every spell with its code id and number of stored values, in address
    /// order. For explorers and the front end.
    pub fn list(&self) -> Vec<(Address, Hash, usize)> {
        self.spells
            .iter()
            .map(|(address, spell)| (*address, spell.code_hash, spell.state.len()))
            .collect()
    }

    pub fn len(&self) -> usize {
        self.spells.len()
    }

    pub fn is_empty(&self) -> bool {
        self.spells.is_empty()
    }

    /// The ABI manifest of the code a spell runs, if it came with one.
    pub fn abi_of(&self, spell: Address) -> Option<&str> {
        let code = self.spells.get(&spell)?.code_hash;
        self.abis.get(&code).map(String::as_str)
    }

    /// The ABI manifest of some code, by hash.
    pub fn abi_of_code(&self, code: &Hash) -> Option<&str> {
        self.abis.get(code).map(String::as_str)
    }

    /// Describes a native spell's code (the built-ins), for tools.
    pub fn set_native_abi(&mut self, code: Hash, abi: &str) {
        self.abis.insert(code, abi.to_string());
    }

    fn add_wasm(&mut self, hash: Hash, program: Program, wasm: &[u8]) -> bool {
        let added = self.add_code(hash, Code::Wasm(program));
        if added {
            if let Some(abi) = coven_vm::abi_of(wasm) {
                self.abis.insert(hash, abi);
            }
        }
        added
    }

    /// Adds code under its hash. `true` if it was not there before.
    fn add_code(&mut self, hash: Hash, code: Code) -> bool {
        if self.codes.contains_key(&hash) {
            return false;
        }
        self.codes.insert(hash, code);
        true
    }

    #[allow(clippy::too_many_arguments)]
    fn run_call(
        &self,
        ledger: Option<&Ledger>,
        spell: Address,
        caller: Address,
        value: &[(Asset, Amount)],
        slot: u64,
        gas_limit: u64,
        input: &[u8],
    ) -> Ran<Vec<u8>> {
        let world = self.world(ledger);
        let mut journal = Journal::new();
        let outcome = execute(
            &world,
            &mut journal,
            Call {
                to: spell,
                caller,
                origin: caller,
                value,
                gas_limit,
                slot,
                read_only: false,
            },
            input,
        );
        let changes = outcome.result.is_ok().then(|| journal.finish());
        Ran { outcome, changes }
    }

    #[allow(clippy::too_many_arguments)]
    fn run_create(
        &self,
        ledger: Option<&Ledger>,
        deployer: Address,
        code: Hash,
        salt: u64,
        value: &[(Asset, Amount)],
        init: &[u8],
        slot: u64,
        gas_limit: u64,
    ) -> Ran<Address> {
        let world = self.world(ledger);
        let mut journal = Journal::new();
        let outcome = create(
            &world,
            &mut journal,
            Create {
                deployer,
                origin: deployer,
                code,
                salt,
                value,
                gas_limit,
                slot,
            },
            init,
        );
        let changes = outcome.result.is_ok().then(|| journal.finish());
        Ran { outcome, changes }
    }

    fn finish_deploy(
        &mut self,
        ran: Ran<Address>,
        code_hash: Hash,
        added: bool,
        address: Address,
        ledger: Option<&mut Ledger>,
    ) -> Result<Deployed> {
        let outcome = ran.outcome;
        match (outcome.result, ran.changes) {
            (Ok(address), Some(changes)) => {
                self.apply(changes, ledger);
                Ok(Deployed {
                    address,
                    events: outcome.events,
                    emitters: outcome.emitters,
                    gas_used: outcome.gas_used,
                })
            }
            (Ok(_), None) => unreachable!("a successful run always has changes"),
            (Err(error), _) => {
                if added {
                    // Nobody ended up using it: do not keep code for free.
                    self.codes.remove(&code_hash);
                    self.abis.remove(&code_hash);
                }
                Err(match error {
                    coven_spells::Error::SpellExists => Error::AlreadyDeployed(address),
                    error => Error::InitFailed {
                        error,
                        gas_used: outcome.gas_used,
                    },
                })
            }
        }
    }

    /// Writes a finished, successful transaction's journal: new spells, then
    /// storage, then balances.
    pub fn apply(&mut self, changes: Changes, ledger: Option<&mut Ledger>) {
        for (address, code_hash) in changes.created {
            self.spells.insert(
                address,
                Spell {
                    code_hash,
                    state: State::default(),
                },
            );
        }
        for (address, writes) in changes.storage {
            let spell = self
                .spells
                .get_mut(&address)
                .expect("the journal only writes to spells that exist");
            for (key, value) in writes {
                spell.state.apply(key, value);
            }
        }
        if let Some(ledger) = ledger {
            for (who, asset, amount) in changes.balances {
                let coin = Coin::from_asset(asset).expect("the journal checks assets");
                ledger.set_coin(coin, who, amount);
            }
        }
    }
}
