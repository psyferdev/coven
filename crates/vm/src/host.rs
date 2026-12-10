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
//!   and that type borrows the call's `Context`. It is a few dozen small inserts;
//!   if profiling ever shows it, this is where to look.

use crate::settings::{
    EXPORT_MEMORY, IMPORT_MODULE, MAX_EVENT_LEN, MAX_INPUT_LEN, MAX_KEY_LEN, MAX_OUTPUT_LEN,
};
use coven_spells::{
    Address, Asset, Context, Error, Event, HashKind, ADDRESS_LEN, MAX_VALUE_ITEMS, MAX_VALUE_LEN,
};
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
    /// What the last `call` returned (`return_len` / `return_read`).
    pub returned: Vec<u8>,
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

/// The imports: name, parameter types, result types. `Vm::load` checks a
/// spell's imports against this table, so a spell that asks for anything else,
/// or the right name with the wrong signature, never gets to run. Keep it in
/// step with `linker` below (`tests/host.rs` loads a spell importing all of them).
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
    // ── The world outside the spell (see coven_spells::world) ───────────
    ("me", &[ValType::I32], &[]),
    ("origin", &[ValType::I32], &[]),
    ("value_count", &[], &[ValType::I32]),
    ("value_read", &[ValType::I32], &[]),
    ("balance", &[ValType::I32, ValType::I64, ValType::I32], &[]),
    ("transfer", &[ValType::I32, ValType::I64, ValType::I32], &[]),
    (
        "call",
        &[
            ValType::I32,
            ValType::I32,
            ValType::I32,
            ValType::I64,
            ValType::I32,
            ValType::I32,
            ValType::I32,
        ],
        &[ValType::I32],
    ),
    ("return_len", &[], &[ValType::I32]),
    ("return_read", &[ValType::I32], &[]),
    (
        "deploy",
        &[
            ValType::I32,
            ValType::I64,
            ValType::I32,
            ValType::I32,
            ValType::I64,
            ValType::I32,
            ValType::I32,
            ValType::I32,
        ],
        &[ValType::I32],
    ),
    ("code_of", &[ValType::I32, ValType::I32], &[ValType::I32]),
    ("hash", &[ValType::I32; 4], &[]),
    ("verify", &[ValType::I32; 5], &[ValType::I32]),
];

/// Bytes per coin in a value list: asset id (u64) then amount (u128), big-endian.
const VALUE_ITEM_LEN: usize = 24;

/// A linker holding exactly the `coven` imports and nothing else. A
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

    // ── The world outside the spell ─────────────────────────────────────
    linker.func_wrap(m, "me", |mut env: Env<'_, 'c, 's>, out: u32| {
        guard(&mut env, |env| {
            let me = env.data().ctx.me();
            write_memory(env, out, &me.0)
        })
    })?;
    linker.func_wrap(m, "origin", |mut env: Env<'_, 'c, 's>, out: u32| {
        guard(&mut env, |env| {
            let origin = env.data().ctx.origin();
            write_memory(env, out, &origin.0)
        })
    })?;
    linker.func_wrap(m, "value_count", |mut env: Env<'_, 'c, 's>| {
        guard(&mut env, |env| Ok(env.data().ctx.values().len() as u32))
    })?;
    linker.func_wrap(m, "value_read", |mut env: Env<'_, 'c, 's>, out: u32| {
        guard(&mut env, |env| {
            let mut bytes = Vec::new();
            for (asset, amount) in env.data().ctx.values() {
                bytes.extend_from_slice(&asset.0.to_be_bytes());
                bytes.extend_from_slice(&amount.to_be_bytes());
            }
            write_memory(env, out, &bytes)
        })
    })?;
    linker.func_wrap(
        m,
        "balance",
        |mut env: Env<'_, 'c, 's>, who: u32, asset: u64, out: u32| {
            guard(&mut env, |env| {
                let who = read_address(env, who)?;
                let amount = env.data().ctx.balance(who, Asset(asset))?;
                write_memory(env, out, &amount.to_be_bytes())
            })
        },
    )?;
    linker.func_wrap(
        m,
        "transfer",
        |mut env: Env<'_, 'c, 's>, to: u32, asset: u64, amount: u32| {
            guard(&mut env, |env| {
                let to = read_address(env, to)?;
                let amount = read_u128(env, amount)?;
                env.data_mut().ctx.transfer(to, Asset(asset), amount)?;
                Ok(())
            })
        },
    )?;
    linker.func_wrap(
        m,
        "call",
        |mut env: Env<'_, 'c, 's>,
         spell: u32,
         input_ptr: u32,
         input_len: u32,
         gas: u64,
         value_ptr: u32,
         value_count: u32,
         read_only: u32| {
            guard(&mut env, |env| {
                if input_len as usize > MAX_INPUT_LEN {
                    return Err(Error::BadInput.into());
                }
                let spell = read_address(env, spell)?;
                let input = read_memory(env, input_ptr, input_len)?;
                let value = read_value(env, value_ptr, value_count)?;
                let ctx = &mut env.data_mut().ctx;
                let result = if read_only != 0 {
                    ctx.view_call(spell, &input, gas)
                } else {
                    ctx.call(spell, &input, gas, &value)
                };
                Ok(match result {
                    Ok(output) => {
                        env.data_mut().returned = output;
                        0
                    }
                    Err(error) => {
                        env.data_mut().returned = Vec::new();
                        i32::from(error.code())
                    }
                })
            })
        },
    )?;
    linker.func_wrap(m, "return_len", |mut env: Env<'_, 'c, 's>| {
        guard(&mut env, |env| Ok(env.data().returned.len() as u32))
    })?;
    linker.func_wrap(m, "return_read", |mut env: Env<'_, 'c, 's>, out: u32| {
        guard(&mut env, |env| {
            let returned = env.data().returned.clone();
            write_memory(env, out, &returned)
        })
    })?;
    linker.func_wrap(
        m,
        "deploy",
        |mut env: Env<'_, 'c, 's>,
         code: u32,
         salt: u64,
         init_ptr: u32,
         init_len: u32,
         gas: u64,
         value_ptr: u32,
         value_count: u32,
         out: u32| {
            guard(&mut env, |env| {
                if init_len as usize > MAX_INPUT_LEN {
                    return Err(Error::BadInput.into());
                }
                let code: [u8; 32] = read_memory(env, code, 32)?
                    .try_into()
                    .map_err(|_| Error::Trap)?;
                let init = read_memory(env, init_ptr, init_len)?;
                let value = read_value(env, value_ptr, value_count)?;
                match env.data_mut().ctx.deploy(code, salt, &init, gas, &value) {
                    Ok(address) => {
                        write_memory(env, out, &address.0)?;
                        Ok(0)
                    }
                    Err(error) => Ok(i32::from(error.code())),
                }
            })
        },
    )?;
    linker.func_wrap(
        m,
        "code_of",
        |mut env: Env<'_, 'c, 's>, spell: u32, out: u32| {
            guard(&mut env, |env| {
                let spell = read_address(env, spell)?;
                match env.data().ctx.code_of(spell)? {
                    Some(code) => {
                        write_memory(env, out, &code)?;
                        Ok(1)
                    }
                    None => Ok(0),
                }
            })
        },
    )?;
    linker.func_wrap(
        m,
        "hash",
        |mut env: Env<'_, 'c, 's>, kind: u32, ptr: u32, len: u32, out: u32| {
            guard(&mut env, |env| {
                let kind = HashKind::from_id(kind).ok_or(Error::BadInput)?;
                if len as usize > MAX_HASH_INPUT {
                    return Err(Error::BadInput.into());
                }
                let data = read_memory(env, ptr, len)?;
                let digest = env.data().ctx.hash(kind, &data)?;
                write_memory(env, out, &digest)
            })
        },
    )?;
    linker.func_wrap(
        m,
        "verify",
        |mut env: Env<'_, 'c, 's>,
         sig_ptr: u32,
         sig_len: u32,
         msg_ptr: u32,
         msg_len: u32,
         out: u32| {
            guard(&mut env, |env| {
                if sig_len as usize > MAX_SIGNATURE_LEN || msg_len as usize > MAX_HASH_INPUT {
                    return Err(Error::BadInput.into());
                }
                let signature = read_memory(env, sig_ptr, sig_len)?;
                let message = read_memory(env, msg_ptr, msg_len)?;
                match env.data().ctx.verify(&signature, &message)? {
                    Some(signer) => {
                        write_memory(env, out, &signer.0)?;
                        Ok(1)
                    }
                    None => Ok(0),
                }
            })
        },
    )?;
    Ok(linker)
}

/// Most bytes one `hash` or `verify` reads (a whole spell input's worth and more).
const MAX_HASH_INPUT: usize = 64 * 1024;
/// Most bytes of a signature in wire format (an ML-DSA-87 one is under 7 KB).
const MAX_SIGNATURE_LEN: usize = 8 * 1024;

fn read_address(env: &mut Env<'_, '_, '_>, ptr: u32) -> Result<Address, Fail> {
    let bytes = read_memory(env, ptr, ADDRESS_LEN as u32)?;
    Ok(Address(bytes.try_into().map_err(|_| Error::Trap)?))
}

fn read_u128(env: &mut Env<'_, '_, '_>, ptr: u32) -> Result<u128, Fail> {
    let bytes = read_memory(env, ptr, 16)?;
    Ok(u128::from_be_bytes(
        bytes.try_into().map_err(|_| Error::Trap)?,
    ))
}

/// A list of coins in guest memory (`VALUE_ITEM_LEN` bytes each).
fn read_value(env: &mut Env<'_, '_, '_>, ptr: u32, count: u32) -> Result<Vec<(Asset, u128)>, Fail> {
    if count as usize > MAX_VALUE_ITEMS {
        return Err(Error::BadInput.into());
    }
    let bytes = read_memory(env, ptr, count * VALUE_ITEM_LEN as u32)?;
    Ok(bytes
        .chunks_exact(VALUE_ITEM_LEN)
        .map(|item| {
            let asset = u64::from_be_bytes(item[..8].try_into().expect("8 bytes"));
            let amount = u128::from_be_bytes(item[8..].try_into().expect("16 bytes"));
            (Asset(asset), amount)
        })
        .collect())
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
