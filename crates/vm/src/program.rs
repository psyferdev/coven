//! `Vm` and `Program`: load a spell once, call it as often as you like.
//!
//! Dev notes:
//! - **Loading checks everything it can, once.** `Vm::load` rejects a spell
//!   that is too big, invalid, uses floats, has a start function, imports
//!   anything outside the `coven` interface (or with the wrong signature),
//!   or lacks the `call` and `memory` exports. After that, a `Program` is
//!   safe to call.
//! - **A fresh instance for every call.** Nothing a spell keeps in Wasm
//!   memory or globals survives. All lasting state goes through storage, same
//!   as for a native spell. It also means one call can never be affected by
//!   an earlier one.
//! - **Calls ride on `State::call`.** The VM does not reimplement atomic
//!   writes, event dropping or gas; it hands `State` a closure that runs the
//!   Wasm against the same `Context` a native spell would get. A Wasm spell
//!   and a native spell are therefore interchangeable to the rest of the
//!   chain, and the parity tests in `tests/` hold them to it.
//! - **Why floats are off.** Float results can differ between CPUs in corner
//!   cases (NaN payloads). A chain cannot allow that. Spells use integers.
//! - **Why `Eager` compilation.** wasmi can translate a function on first
//!   use, and when it does, the fuel it charges depends on what ran before.
//!   Eager translation makes fuel a pure function of the program and the
//!   input, which is what consensus needs.
//! - **What a spell's failure looks like.** `OutOfGas` if it ran out, `Trap`
//!   if it crashed (panic, bad pointer, too much memory, stack overflow),
//!   `Reverted { code }` if it returned a non-zero code, and any error the
//!   host itself raised (like `ValueTooLarge`) as that error.

use crate::host::{self, Fail, Host};
use crate::settings::{
    EXPORT_CALL, EXPORT_MEMORY, MAX_INPUT_LEN, MAX_MEMORY_BYTES, MAX_PROGRAM_LEN,
    MAX_RECURSION_DEPTH, MAX_TABLE_ELEMENTS, WASM_PAGE_BYTES,
};
use coven_spells::{Address, Context, Error, Outcome, State};
use std::fmt;
use wasmi::{
    CompilationMode, Config, Engine, ExternType, Module, Store, StoreLimitsBuilder, TrapCode,
    ValType,
};

/// Why a spell was refused at load time.
#[derive(Debug)]
pub enum LoadError {
    /// More than `MAX_PROGRAM_LEN` bytes.
    TooBig { len: usize },
    /// wasmi rejected the bytes: not Wasm, not valid, or using something
    /// switched off (floats, a start function, SIMD). The text says which.
    Invalid(String),
    /// An import that is not part of the `coven` interface, or has the wrong
    /// signature. Carries `module.name`.
    BadImport(String),
    /// The spell does not export this name.
    MissingExport(&'static str),
    /// The spell exports this name, but as the wrong kind of thing.
    BadExport(&'static str),
    /// The spell's memory starts out bigger than `MAX_MEMORY_BYTES`.
    MemoryTooBig { bytes: u64 },
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooBig { len } => write!(f, "spell is {len} bytes, limit is {MAX_PROGRAM_LEN}"),
            Self::Invalid(why) => write!(f, "invalid spell: {why}"),
            Self::BadImport(name) => {
                write!(f, "import `{name}` is not part of the coven interface")
            }
            Self::MissingExport(name) => write!(f, "spell does not export `{name}`"),
            Self::BadExport(name) => write!(f, "spell exports `{name}` as the wrong kind of thing"),
            Self::MemoryTooBig { bytes } => {
                write!(
                    f,
                    "spell memory starts at {bytes} bytes, limit is {MAX_MEMORY_BYTES}"
                )
            }
        }
    }
}

impl std::error::Error for LoadError {}

/// The engine settings every node must share. Build it once, load spells
/// from it.
pub struct Vm {
    engine: Engine,
}

impl Default for Vm {
    fn default() -> Self {
        Self::new()
    }
}

impl Vm {
    pub fn new() -> Self {
        let mut config = Config::default();
        config
            .consume_fuel(true) // gas: see host.rs
            .floats(false) // determinism
            .allow_start_fn(false) // nothing runs before `call`
            .compilation_mode(CompilationMode::Eager) // fuel must not depend on history
            .set_max_recursion_depth(MAX_RECURSION_DEPTH);
        Self {
            engine: Engine::new(&config),
        }
    }

    /// Checks a spell and prepares it to run. See the module notes for what
    /// is checked.
    pub fn load(&self, wasm: &[u8]) -> Result<Program, LoadError> {
        if wasm.len() > MAX_PROGRAM_LEN {
            return Err(LoadError::TooBig { len: wasm.len() });
        }
        let module =
            Module::new(&self.engine, wasm).map_err(|why| LoadError::Invalid(why.to_string()))?;
        check_imports(&module)?;
        check_exports(&module)?;
        Ok(Program {
            engine: self.engine.clone(),
            module,
        })
    }
}

fn check_imports(module: &Module) -> Result<(), LoadError> {
    for import in module.imports() {
        let allowed = match import.ty() {
            ExternType::Func(func) => host::IMPORTS.iter().any(|(name, params, results)| {
                import.module() == crate::settings::IMPORT_MODULE
                    && import.name() == *name
                    && func.params() == *params
                    && func.results() == *results
            }),
            _ => false,
        };
        if !allowed {
            return Err(LoadError::BadImport(format!(
                "{}.{}",
                import.module(),
                import.name()
            )));
        }
    }
    Ok(())
}

fn check_exports(module: &Module) -> Result<(), LoadError> {
    let find = |wanted: &'static str| {
        module
            .exports()
            .find(|export| export.name() == wanted)
            .ok_or(LoadError::MissingExport(wanted))
    };

    match find(EXPORT_CALL)?.ty() {
        ExternType::Func(func) if func.params().is_empty() && func.results() == [ValType::I32] => {}
        _ => return Err(LoadError::BadExport(EXPORT_CALL)),
    }
    match find(EXPORT_MEMORY)?.ty() {
        ExternType::Memory(memory) => {
            let bytes = memory.minimum().saturating_mul(WASM_PAGE_BYTES);
            if bytes > MAX_MEMORY_BYTES as u64 {
                return Err(LoadError::MemoryTooBig { bytes });
            }
        }
        _ => return Err(LoadError::BadExport(EXPORT_MEMORY)),
    }
    Ok(())
}

/// A loaded spell. Cheap to clone and to keep around.
#[derive(Clone)]
pub struct Program {
    engine: Engine,
    module: Module,
}

impl Program {
    /// Runs the spell as `caller` in chain slot `slot`, with up to `gas_limit`
    /// gas, against `state`. Like `State::call`: the writes and events land
    /// only if the spell succeeds. Gas is charged either way.
    pub fn call(
        &self,
        state: &mut State,
        caller: Address,
        slot: u64,
        gas_limit: u64,
        input: &[u8],
    ) -> Outcome<Vec<u8>> {
        state.call(caller, slot, gas_limit, |ctx| self.run(ctx, input))
    }

    /// Like `call`, but never changes `state`. Use it for queries and for
    /// "what would happen if" checks.
    pub fn dry_run(
        &self,
        state: &State,
        caller: Address,
        slot: u64,
        gas_limit: u64,
        input: &[u8],
    ) -> Outcome<Vec<u8>> {
        state.dry_run(caller, slot, gas_limit, |ctx| self.run(ctx, input))
    }

    /// One call: a fresh instance, run once, then thrown away. The chain
    /// calls this with a `Context` from a transaction's journal, so the
    /// spell can call other spells, move coins and so on.
    pub fn run(&self, ctx: &mut Context<'_>, input: &[u8]) -> Result<Vec<u8>, Error> {
        if input.len() > MAX_INPUT_LEN {
            return Err(Error::BadInput);
        }
        let limits = StoreLimitsBuilder::new()
            .memory_size(MAX_MEMORY_BYTES)
            .table_elements(MAX_TABLE_ELEMENTS)
            .instances(1)
            .memories(1)
            .tables(1)
            .build();
        let host = Host {
            ctx,
            input,
            output: Vec::new(),
            returned: Vec::new(),
            limits,
        };
        let mut store = Store::new(&self.engine, host);
        store.limiter(|host| &mut host.limits);

        // Fuel starts equal to the gas left, and `host.rs` keeps it that way.
        let gas = store.data().ctx.gas_left();
        store.set_fuel(gas).map_err(|_| Error::Trap)?;

        let ran = self.invoke(&mut store);

        // Whatever the spell ran since its last import is not billed yet.
        // (On a crash or a timeout this is how its instructions get paid for.)
        let fuel_left = store.get_fuel().unwrap_or(0);
        let host = store.into_data();
        let unbilled = host.ctx.gas_left().saturating_sub(fuel_left);
        host.ctx.consume_gas(unbilled)?;

        // Running out of gas costs ALL of it, as it does natively (see
        // `Context::consume_gas`). wasmi stops on a block it cannot afford
        // WITHOUT charging for it, so the fuel looks untouched and the call
        // would otherwise be billed for nothing: failing on purpose would
        // be nearly free.
        if matches!(ran, Err(Error::OutOfGas)) {
            host.ctx.consume_gas(host.ctx.gas_left())?;
        }

        ran.map(|()| host.output)
    }

    fn invoke(&self, store: &mut Store<Host<'_, '_>>) -> Result<(), Error> {
        let linker = host::linker(&self.engine).map_err(|_| Error::Trap)?;
        let instance = linker
            .instantiate_and_start(&mut *store, &self.module)
            .map_err(to_error)?;
        let call = instance
            .get_typed_func::<(), i32>(&*store, EXPORT_CALL)
            .map_err(|_| Error::Trap)?;

        match call.call(&mut *store, ()).map_err(to_error)? {
            0 => Ok(()),
            code @ 1..=255 => Err(Error::Reverted { code: code as u8 }),
            _ => Err(Error::Trap), // not a code we defined
        }
    }
}

/// What a wasmi failure means to the chain.
fn to_error(error: wasmi::Error) -> Error {
    if let Some(Fail(inner)) = error.downcast_ref::<Fail>() {
        return inner.clone(); // an import refused: its own error
    }
    if error.as_trap_code() == Some(TrapCode::OutOfFuel) {
        return Error::OutOfGas;
    }
    Error::Trap
}
