//! The spell registry: every deployed spell, its code, and its own storage.
//!
//! ```text
//! spell address  ->  { code (native or Wasm), code hash, State }
//! ```
//!
//! Dev notes:
//! - **One `State` per spell.** Two spells never share storage; that is what
//!   `coven_spells::State` was built for.
//! - **Native or Wasm, same interface.** A native spell is a Rust function
//!   compiled into the node (like `ManagedToken::dispatch`); a Wasm spell is
//!   uploaded bytes run by `coven-vm`. Callers cannot tell which is which,
//!   and the parity tests prove they behave the same.
//! - **Deploy runs the setup call.** The first call (the constructor, for
//!   `ManagedToken`: method `DEPLOY`) runs as part of deploying. If it fails,
//!   NOTHING is registered, so there are no half-set-up spells.
//! - **Not built:** spells calling other spells, upgrades, deleting a spell,
//!   and saving the registry to disk. A Wasm spell's bytes are not kept after
//!   loading; keep them when persistence arrives.

use crate::address::{native_code_hash, spell_address, wasm_code_hash};
use crate::error::{Error, Result};
use crate::hash::Hash;
use coven_spells::{Address, Context, Event, Outcome, State};
use coven_vm::{Program, Vm};
use std::collections::BTreeMap;

/// A spell compiled into the node: the same function Wasm spells export.
pub type NativeEntry = fn(&mut Context<'_>, &[u8]) -> coven_spells::Result<Vec<u8>>;

#[derive(Clone)]
enum Code {
    Native(NativeEntry),
    Wasm(Program),
}

struct Spell {
    code: Code,
    code_hash: Hash,
    state: State,
}

/// What a successful deploy tells you.
#[derive(Debug)]
pub struct Deployed {
    pub address: Address,
    pub events: Vec<Event>,
    pub gas_used: u64,
}

#[derive(Default)]
pub struct Registry {
    spells: BTreeMap<Address, Spell>,
}

impl Registry {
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
        let code = Code::Native(entry);
        self.deploy(
            deployer,
            salt,
            code,
            native_code_hash(name),
            init,
            slot,
            gas_limit,
        )
    }

    /// Deploys a spell from Wasm bytes. The VM checks the bytes first; a spell
    /// it refuses is never registered.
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
        self.deploy(
            deployer,
            salt,
            Code::Wasm(program),
            wasm_code_hash(wasm),
            init,
            slot,
            gas_limit,
        )
    }

    /// Calls a spell. `Err` means the call never ran (no such spell); a call
    /// that ran and failed is `Ok` with the failure inside the `Outcome`.
    pub fn call(
        &mut self,
        spell: Address,
        caller: Address,
        slot: u64,
        gas_limit: u64,
        input: &[u8],
    ) -> Result<Outcome<Vec<u8>>> {
        let spell = self
            .spells
            .get_mut(&spell)
            .ok_or(Error::UnknownSpell(spell))?;
        Ok(run(
            &spell.code,
            &mut spell.state,
            caller,
            slot,
            gas_limit,
            input,
        ))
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
        let spell = self.spells.get(&spell).ok_or(Error::UnknownSpell(spell))?;
        Ok(match &spell.code {
            Code::Native(entry) => spell
                .state
                .dry_run(caller, slot, gas_limit, |ctx| entry(ctx, input)),
            Code::Wasm(program) => program.dry_run(&spell.state, caller, slot, gas_limit, input),
        })
    }

    pub fn contains(&self, spell: Address) -> bool {
        self.spells.contains_key(&spell)
    }

    /// Whether the spell at `spell` runs as Wasm in the VM. `false` for a
    /// native spell, and for an address with no spell.
    pub fn is_wasm(&self, spell: Address) -> bool {
        self.spells
            .get(&spell)
            .is_some_and(|spell| matches!(spell.code, Code::Wasm(_)))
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

    #[allow(clippy::too_many_arguments)]
    fn deploy(
        &mut self,
        deployer: Address,
        salt: u64,
        code: Code,
        code_hash: Hash,
        init: &[u8],
        slot: u64,
        gas_limit: u64,
    ) -> Result<Deployed> {
        let address = spell_address(deployer, salt, &code_hash);
        if self.spells.contains_key(&address) {
            return Err(Error::AlreadyDeployed(address));
        }

        let mut state = State::default();
        let outcome = run(&code, &mut state, deployer, slot, gas_limit, init);
        if let Err(error) = outcome.result {
            return Err(Error::InitFailed {
                error,
                gas_used: outcome.gas_used,
            });
        }

        self.spells.insert(
            address,
            Spell {
                code,
                code_hash,
                state,
            },
        );
        Ok(Deployed {
            address,
            events: outcome.events,
            gas_used: outcome.gas_used,
        })
    }
}

/// Runs one call on a spell's state, whichever kind of code it is.
fn run(
    code: &Code,
    state: &mut State,
    caller: Address,
    slot: u64,
    gas_limit: u64,
    input: &[u8],
) -> Outcome<Vec<u8>> {
    match code {
        Code::Native(entry) => state.call(caller, slot, gas_limit, |ctx| entry(ctx, input)),
        Code::Wasm(program) => program.call(state, caller, slot, gas_limit, input),
    }
}
