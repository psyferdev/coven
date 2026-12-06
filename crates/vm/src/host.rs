//! The host side of the `coven` imports: what a spell can ask the VM to do.
//!
//! Every import follows the same three steps (see `guard`):
//!   1. bill the Wasm instructions the spell ran since its last import,
//!   2. do the work (which bills its own gas, like native storage does),
//!   3. hand the spell whatever gas is left as fresh fuel.
//!
//! Dev notes:
//! - **One gas pool.** The spell's Wasm instructions and its storage
//!   operations are paid from the same `ctx.gas_left()`. wasmi's "fuel" is a
//!   mirror of it: it is set to `gas_left` before the spell runs and again
//!   after every import. So fuel never needs its own limit.
//! - **A failed import stops the spell.** The error rides out of wasmi inside
//!   a `Fail` and `program.rs` turns it back into the real `Error`. That is
//!   why the guest-side `Context` methods in `coven-spells/src/guest.rs`
//!   return `Ok` in practice.
//! - **Every length is checked before memory is touched.** A spell chooses
//!   the pointers and lengths it passes; nothing here trusts them. A bad
//!   pointer is a `Trap`, an oversize length is `ValueTooLarge` or `BadInput`.
//! - The `Linker` is built for each call, because it names the `Host` type
//!   and that type borrows the call's `Context`. It is nine small inserts;
//!   if profiling ever shows it, this is where to look.

use crate::settings::{EXPORT_MEMORY, IMPORT_MODULE, MAX_EVENT_LEN, MAX_KEY_LEN, MAX_OUTPUT_LEN};
use coven_spells::{Context, Error, Event, ADDRESS_LEN, MAX_VALUE_LEN};
use std::fmt;
use wasmi::errors::{HostError, LinkerError};
use wasmi::ValType;
use wasmi::{Caller, Engine, Extern, Linker, Memory, StoreLimits};

/// What the imports can see: this call's `Context`, its input, and the output
/// the spell has written so far. Lives inside the wasmi `Store`.
pub(crate) struct Host<'c, 's> {
    pub ctx: &'c mut Context<'s>,
    pub input: &'c [u8],
    pub output: Vec<u8>,
    pub limits: StoreLimits,
}

/// A spell-facing failure: the `Error` the whole call will end with.
#[derive(Debug)]
pub(crate) struct Fail(pub Error);

impl fmt::Display for Fail {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl HostError for Fail {}

impl From<Error> for Fail {
    fn from(error: Error) -> Self {
        Self(error)
    }
}

impl From<Fail> for wasmi::Error {
    fn from(fail: Fail) -> Self {
        wasmi::Error::host(fail)
    }
}

/// What every import receives: wasmi's `Caller`, carrying our `Host`.
type Env<'a, 'c, 's> = Caller<'a, Host<'c, 's>>;

// ── Wiring ──────────────────────────────────────────────────────────────

/// The nine imports: name, parameter types, result types. `Vm::load` checks a
/// spell's imports against this table, so a spell that asks for anything else,
/// or the right name with the wrong signature, never gets to run. Keep it in
/// step with `linker` below (a test instantiates a spell using all nine).
pub(crate) const IMPORTS: &[(&str, &[ValType], &[ValType])] = &[
    ("caller", &[ValType::I32], &[]),
    ("slot", &[], &[ValType::I64]),
    ("input_len", &[], &[ValType::I32]),
    ("input_read", &[ValType::I32], &[]),
    ("output_write", &[ValType::I32, ValType::I32], &[]),
    ("storage_get", &[ValType::I32; 4], &[ValType::I32]),
    ("storage_set", &[ValType::I32; 4], &[]),
    ("storage_delete", &[ValType::I32; 2], &[]),
    ("emit", &[ValType::I32; 2], &[]),
];

/// A linker holding exactly the nine `coven` imports and nothing else. A
/// spell that imports anything more cannot be instantiated.
pub(crate) fn linker<'c, 's>(engine: &Engine) -> Result<Linker<Host<'c, 's>>, LinkerError> {
    let mut linker = Linker::new(engine);
    let m = IMPORT_MODULE;

    linker.func_wrap(m, "caller", |mut env: Env<'_, 'c, 's>, out: u32| {
        guard(&mut env, |env| {
            let who = env.data().ctx.caller();
            write_memory(env, out, &who.0)
        })
    })?;
    linker.func_wrap(m, "slot", |mut env: Env<'_, 'c, 's>| {
        guard(&mut env, |env| Ok(env.data().ctx.slot()))
    })?;
    linker.func_wrap(m, "input_len", |mut env: Env<'_, 'c, 's>| {
        guard(&mut env, |env| Ok(env.data().input.len() as u32))
    })?;
    linker.func_wrap(m, "input_read", |mut env: Env<'_, 'c, 's>, out: u32| {
        guard(&mut env, |env| {
            let input = env.data().input.to_vec();
            write_memory(env, out, &input)
        })
    })?;
    linker.func_wrap(
        m,
        "output_write",
        |mut env: Env<'_, 'c, 's>, ptr: u32, len: u32| {
            guard(&mut env, |env| {
                if len as usize > MAX_OUTPUT_LEN {
                    return Err(Error::ValueTooLarge.into());
                }
                let bytes = read_memory(env, ptr, len)?;
                env.data_mut().output = bytes;
                Ok(())
            })
        },
    )?;
    linker.func_wrap(
        m,
        "storage_get",
        |mut env: Env<'_, 'c, 's>, key_ptr: u32, key_len: u32, out_ptr: u32, out_cap: u32| {
            guard(&mut env, |env| {
                let key = read_key(env, key_ptr, key_len)?;
                Ok(match env.data().ctx.get_raw(&key)? {
                    None => MISSING,
                    Some(value) if value.len() > out_cap as usize => TOO_BIG,
                    Some(value) => {
                        write_memory(env, out_ptr, &value)?;
                        value.len() as i32
                    }
                })
            })
        },
    )?;
    linker.func_wrap(
        m,
        "storage_set",
        |mut env: Env<'_, 'c, 's>, key_ptr: u32, key_len: u32, val_ptr: u32, val_len: u32| {
            guard(&mut env, |env| {
                if val_len as usize > MAX_VALUE_LEN {
                    return Err(Error::ValueTooLarge.into());
                }
                let key = read_key(env, key_ptr, key_len)?;
                let value = read_memory(env, val_ptr, val_len)?;
                env.data_mut().ctx.set_raw(key, &value)?;
                Ok(())
            })
        },
    )?;
    linker.func_wrap(
        m,
        "storage_delete",
        |mut env: Env<'_, 'c, 's>, key_ptr: u32, key_len: u32| {
            guard(&mut env, |env| {
                let key = read_key(env, key_ptr, key_len)?;
                env.data_mut().ctx.delete_raw(key)?;
                Ok(())
            })
        },
    )?;
    linker.func_wrap(m, "emit", |mut env: Env<'_, 'c, 's>, ptr: u32, len: u32| {
        guard(&mut env, |env| {
            if len as usize > MAX_EVENT_LEN {
                return Err(Error::BadInput.into());
            }
            let bytes = read_memory(env, ptr, len)?;
            // A spell cannot emit something the decoder would not accept.
            let event = Event::decode(&bytes)?;
            env.data_mut().ctx.emit(event)?;
            Ok(())
        })
    })?;
    Ok(linker)
}

/// What `storage_get` returns when the key has no value.
const MISSING: i32 = -1;
/// What `storage_get` returns when the value is longer than the buffer given.
const TOO_BIG: i32 = -2;

// ── Gas sync ────────────────────────────────────────────────────────────

/// Wraps one import: bill the spell's instructions, do the work, refill fuel.
///
/// If the work fails, the call is over, so the refill is skipped; what
/// `program.rs` does with the leftover fuel is correct either way.
fn guard<T>(
    env: &mut Env<'_, '_, '_>,
    work: impl FnOnce(&mut Env<'_, '_, '_>) -> Result<T, Fail>,
) -> Result<T, wasmi::Error> {
    bill_instructions(env)?;
    let value = work(env)?;
    refill_fuel(env)?;
    Ok(value)
}

/// Charges the call for the instructions the spell has run since the last
/// sync. Fuel started equal to `gas_left`, so the difference is what it used.
fn bill_instructions(env: &mut Env<'_, '_, '_>) -> Result<(), Fail> {
    let fuel = env.get_fuel().map_err(|_| Error::Trap)?;
    let ctx = &env.data().ctx;
    let used = ctx.gas_left().saturating_sub(fuel);
    ctx.consume_gas(used)?;
    Ok(())
}

/// Gives the spell the rest of the call's gas as fuel, ready to run on.
fn refill_fuel(env: &mut Env<'_, '_, '_>) -> Result<(), Fail> {
    let left = env.data().ctx.gas_left();
    env.set_fuel(left).map_err(|_| Error::Trap)?;
    Ok(())
}

// ── Guest memory ────────────────────────────────────────────────────────

/// The spell's exported memory. A spell without one fails at load time, so
/// a miss here means something is badly wrong: trap.
fn memory(env: &mut Env<'_, '_, '_>) -> Result<Memory, Fail> {
    match env.get_export(EXPORT_MEMORY) {
        Some(Extern::Memory(memory)) => Ok(memory),
        _ => Err(Error::Trap.into()),
    }
}

/// Copies `len` bytes out of the spell's memory. Out of bounds is a trap.
fn read_memory(env: &mut Env<'_, '_, '_>, ptr: u32, len: u32) -> Result<Vec<u8>, Fail> {
    let memory = memory(env)?;
    // Check the range BEFORE allocating, so a huge `len` cannot make the
    // host allocate more than the spell's own memory holds.
    let end = (ptr as usize).saturating_add(len as usize);
    if end > memory.data_size(&*env) {
        return Err(Error::Trap.into());
    }
    let mut bytes = vec![0; len as usize];
    memory
        .read(&*env, ptr as usize, &mut bytes)
        .map_err(|_| Error::Trap)?;
    Ok(bytes)
}

/// A storage key from the spell's memory, with the length limit applied.
fn read_key(env: &mut Env<'_, '_, '_>, ptr: u32, len: u32) -> Result<Vec<u8>, Fail> {
    if len as usize > MAX_KEY_LEN {
        return Err(Error::BadInput.into());
    }
    read_memory(env, ptr, len)
}

/// Copies bytes into the spell's memory. Out of bounds is a trap.
fn write_memory(env: &mut Env<'_, '_, '_>, ptr: u32, bytes: &[u8]) -> Result<(), Fail> {
    let memory = memory(env)?;
    memory
        .write(&mut *env, ptr as usize, bytes)
        .map_err(|_| Error::Trap)?;
    Ok(())
}

// The address size is part of the interface: `caller` writes this many bytes.
const _: () = assert!(ADDRESS_LEN == 20);
