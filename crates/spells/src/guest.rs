//! The guest side: what `Context` is when a spell runs INSIDE the Wasm VM.
//!
//! Spell code is identical to the native version. The only difference is
//! that here every operation is a call to the host (the `coven` imports
//! below), and the host does the real work against the real `State`.
//!
//! This file only builds for `wasm32` (or with `COVEN_GUEST=1`, to type-check
//! on a normal machine). See `build.rs`.
//!
//! The imports are the VM's whole interface. They are documented, with
//! sizes and failure rules, in `crates/vm/src/lib.rs`; keep the two in step.
//!
//! Dev notes:
//! - **Guest memory is scratch.** Every call gets a fresh instance, so
//!   nothing a spell keeps in a `static` survives. Persistent state goes
//!   through `set`, exactly like the native Context.
//! - **Failures do not come back.** If the host refuses an operation (out of
//!   gas, bad pointer), it stops the guest on the spot. So these methods
//!   return `Ok` in practice; the `Result` is kept so spell code is the same
//!   in both worlds.
//! - `unsafe` appears only at the import calls, and every pointer passed is
//!   a live slice of this guest's own memory.

use crate::error::{Error, Result};
use crate::event::Event;
use crate::event::{MAX_LOG_DATA, MAX_TOPICS};
use crate::key::key;
use crate::types::{Address, Amount, ADDRESS_LEN, MAX_VALUE_LEN};
use std::marker::PhantomData;

#[link(wasm_import_module = "coven")]
extern "C" {
    fn caller(out: u32);
    fn slot() -> u64;
    fn input_len() -> u32;
    fn input_read(out: u32);
    fn output_write(ptr: u32, len: u32);
    fn storage_get(key_ptr: u32, key_len: u32, out_ptr: u32, out_cap: u32) -> i32;
    fn storage_set(key_ptr: u32, key_len: u32, val_ptr: u32, val_len: u32);
    fn storage_delete(key_ptr: u32, key_len: u32);
    fn emit(ptr: u32, len: u32);
    fn me(out: u32);
    fn origin(out: u32);
    fn value_count() -> u32;
    fn value_read(out: u32);
    fn balance(who: u32, asset: u64, out: u32);
    fn transfer(to: u32, asset: u64, amount: u32);
    fn call(
        spell: u32,
        input_ptr: u32,
        input_len: u32,
        gas: u64,
        value_ptr: u32,
        value_count: u32,
        read_only: u32,
    ) -> i32;
    fn return_len() -> u32;
    fn return_read(out: u32);
    #[allow(clippy::too_many_arguments)]
    fn deploy(
        code: u32,
        salt: u64,
        init_ptr: u32,
        init_len: u32,
        gas: u64,
        value_ptr: u32,
        value_count: u32,
        out: u32,
    ) -> i32;
    fn code_of(spell: u32, out: u32) -> i32;
    fn hash(kind: u32, ptr: u32, len: u32, out: u32);
    fn verify(sig_ptr: u32, sig_len: u32, msg_ptr: u32, msg_len: u32, out: u32) -> i32;
}

/// A coin or asset, by id (the same as `coven_spells::Asset` on the host).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Asset(pub u64);

impl Asset {
    pub const ESBAT: Asset = Asset(0);
    pub const SABBAT: Asset = Asset(1);
}

/// The code a spell runs, by hash.
pub type CodeHash = [u8; 32];

/// The hash functions the host offers (ids as in `HashKind::id`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HashKind {
    Sha256,
    Sha3_256,
    Keccak256,
    Blake3,
}

impl HashKind {
    const fn id(self) -> u32 {
        match self {
            Self::Sha256 => 0,
            Self::Sha3_256 => 1,
            Self::Keccak256 => 2,
            Self::Blake3 => 3,
        }
    }
}

/// Coins in the layout the host reads: asset id then amount, big-endian.
fn encode_value(value: &[(Asset, Amount)]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(value.len() * 24);
    for (asset, amount) in value {
        bytes.extend_from_slice(&asset.0.to_be_bytes());
        bytes.extend_from_slice(&amount.to_be_bytes());
    }
    bytes
}

/// A failure the host reported by code: across the Wasm boundary only the
/// code travels, so it comes back as `Reverted`.
fn failed(code: i32) -> Error {
    Error::Reverted { code: code as u8 }
}

/// Returned by `storage_get` when the key has no value.
const MISSING: i32 = -1;

/// Guest memory addresses are 32-bit, so a pointer is just a `u32`.
fn addr<T>(pointer: *const T) -> u32 {
    pointer as usize as u32
}

pub struct Context<'a> {
    _marker: PhantomData<&'a ()>,
}

impl Context<'_> {
    pub fn new() -> Self {
        Self {
            _marker: PhantomData,
        }
    }

    pub fn caller(&self) -> Address {
        let mut out = [0u8; ADDRESS_LEN];
        // SAFETY: `out` is ADDRESS_LEN bytes of this guest's memory.
        unsafe { caller(addr(out.as_mut_ptr())) };
        Address(out)
    }

    pub fn slot(&self) -> u64 {
        // SAFETY: no pointers involved.
        unsafe { slot() }
    }

    pub fn get(&self, parts: &[&[u8]]) -> Result<Option<Vec<u8>>> {
        let key = key(parts);
        let mut buffer = [0u8; MAX_VALUE_LEN];
        // SAFETY: both slices are live and the lengths passed are theirs.
        let len = unsafe {
            storage_get(
                addr(key.as_ptr()),
                key.len() as u32,
                addr(buffer.as_mut_ptr()),
                buffer.len() as u32,
            )
        };
        match len {
            MISSING => Ok(None),
            0..=i32::MAX => buffer
                .get(..len as usize)
                .map(|bytes| Some(bytes.to_vec()))
                .ok_or(Error::CorruptStorage),
            _ => Err(Error::CorruptStorage), // value did not fit: cannot happen
        }
    }

    pub fn set(&mut self, parts: &[&[u8]], value: &[u8]) -> Result<()> {
        if value.len() > MAX_VALUE_LEN {
            return Err(Error::ValueTooLarge);
        }
        let key = key(parts);
        // SAFETY: both slices are live and the lengths passed are theirs.
        unsafe {
            storage_set(
                addr(key.as_ptr()),
                key.len() as u32,
                addr(value.as_ptr()),
                value.len() as u32,
            )
        };
        Ok(())
    }

    pub fn delete(&mut self, parts: &[&[u8]]) -> Result<()> {
        let key = key(parts);
        // SAFETY: the slice is live and the length passed is its own.
        unsafe { storage_delete(addr(key.as_ptr()), key.len() as u32) };
        Ok(())
    }

    pub fn emit(&mut self, event: Event) -> Result<()> {
        let bytes = event.encode();
        // SAFETY: the slice is live and the length passed is its own.
        unsafe { emit(addr(bytes.as_ptr()), bytes.len() as u32) };
        Ok(())
    }

    /// A spell's own event, with up to four topics (see `Event::Log`).
    pub fn log(&mut self, topics: &[[u8; 32]], data: &[u8]) -> Result<()> {
        if topics.len() > MAX_TOPICS || data.len() > MAX_LOG_DATA {
            return Err(Error::BadInput);
        }
        self.emit(Event::Log {
            topics: topics.to_vec(),
            data: data.to_vec(),
        })
    }

    // ── The world outside the spell (see `world.rs` on the host) ────────
    pub fn me(&self) -> Address {
        let mut out = [0u8; ADDRESS_LEN];
        // SAFETY: `out` is ADDRESS_LEN bytes of this guest's memory.
        unsafe { me(addr(out.as_mut_ptr())) };
        Address(out)
    }

    pub fn origin(&self) -> Address {
        let mut out = [0u8; ADDRESS_LEN];
        // SAFETY: `out` is ADDRESS_LEN bytes of this guest's memory.
        unsafe { origin(addr(out.as_mut_ptr())) };
        Address(out)
    }

    /// Everything that came with this call.
    pub fn values(&self) -> Vec<(Asset, Amount)> {
        // SAFETY: the buffer is exactly as long as the host said it needs.
        let bytes = unsafe {
            let mut bytes = vec![0u8; value_count() as usize * 24];
            value_read(addr(bytes.as_mut_ptr()));
            bytes
        };
        bytes
            .chunks_exact(24)
            .map(|item| {
                let mut asset = [0u8; 8];
                let mut amount = [0u8; 16];
                asset.copy_from_slice(&item[..8]);
                amount.copy_from_slice(&item[8..]);
                (
                    Asset(u64::from_be_bytes(asset)),
                    u128::from_be_bytes(amount),
                )
            })
            .collect()
    }

    /// How much of `asset` came with this call.
    pub fn value(&self, asset: Asset) -> Amount {
        self.values()
            .into_iter()
            .filter(|(a, _)| *a == asset)
            .map(|(_, amount)| amount)
            .sum()
    }

    pub fn balance(&self, who: Address, asset: Asset) -> Result<Amount> {
        let mut out = [0u8; 16];
        // SAFETY: both buffers are live and the right size.
        unsafe { balance(addr(who.0.as_ptr()), asset.0, addr(out.as_mut_ptr())) };
        Ok(u128::from_be_bytes(out))
    }

    /// Sends this spell's own coins.
    pub fn transfer(&mut self, to: Address, asset: Asset, amount: Amount) -> Result<()> {
        let amount = amount.to_be_bytes();
        // SAFETY: both buffers are live and the right size.
        unsafe { transfer(addr(to.0.as_ptr()), asset.0, addr(amount.as_ptr())) };
        Ok(())
    }

    /// Calls another spell (see the native `Context::call`). A failure comes
    /// back as `Reverted { code }`, and this spell carries on.
    pub fn call(
        &mut self,
        spell: Address,
        input: &[u8],
        gas: u64,
        value: &[(Asset, Amount)],
    ) -> Result<Vec<u8>> {
        self.invoke(spell, input, gas, value, false)
    }

    /// Calls another spell that may not change anything.
    pub fn view_call(&mut self, spell: Address, input: &[u8], gas: u64) -> Result<Vec<u8>> {
        self.invoke(spell, input, gas, &[], true)
    }

    fn invoke(
        &mut self,
        spell: Address,
        input: &[u8],
        gas: u64,
        value: &[(Asset, Amount)],
        read_only: bool,
    ) -> Result<Vec<u8>> {
        let value_bytes = encode_value(value);
        // SAFETY: every slice is live and the lengths passed are their own.
        let code = unsafe {
            call(
                addr(spell.0.as_ptr()),
                addr(input.as_ptr()),
                input.len() as u32,
                gas,
                addr(value_bytes.as_ptr()),
                value.len() as u32,
                u32::from(read_only),
            )
        };
        if code != 0 {
            return Err(failed(code));
        }
        // SAFETY: the buffer is exactly as long as the host said it is.
        Ok(unsafe {
            let mut out = vec![0u8; return_len() as usize];
            return_read(addr(out.as_mut_ptr()));
            out
        })
    }

    /// Makes a new spell running `code` (like CREATE2); see the native one.
    pub fn deploy(
        &mut self,
        code: CodeHash,
        salt: u64,
        init: &[u8],
        gas: u64,
        value: &[(Asset, Amount)],
    ) -> Result<Address> {
        let value_bytes = encode_value(value);
        let mut out = [0u8; ADDRESS_LEN];
        // SAFETY: every slice is live and the lengths passed are their own.
        let status = unsafe {
            deploy(
                addr(code.as_ptr()),
                salt,
                addr(init.as_ptr()),
                init.len() as u32,
                gas,
                addr(value_bytes.as_ptr()),
                value.len() as u32,
                addr(out.as_mut_ptr()),
            )
        };
        if status != 0 {
            return Err(failed(status));
        }
        Ok(Address(out))
    }

    pub fn code_of(&self, spell: Address) -> Result<Option<CodeHash>> {
        let mut out = [0u8; 32];
        // SAFETY: both buffers are live and the right size.
        let found = unsafe { code_of(addr(spell.0.as_ptr()), addr(out.as_mut_ptr())) };
        Ok((found == 1).then_some(out))
    }

    /// Lets other spells call this one while it is running (see native).
    pub fn allow_reentry(&mut self, allow: bool) -> Result<()> {
        if allow {
            self.set(&[b"coven/reentry"], &[1])
        } else {
            self.delete(&[b"coven/reentry"])
        }
    }

    pub fn hash(&self, kind: HashKind, data: &[u8]) -> Result<[u8; 32]> {
        let mut out = [0u8; 32];
        // SAFETY: both buffers are live and the lengths are their own.
        unsafe {
            hash(
                kind.id(),
                addr(data.as_ptr()),
                data.len() as u32,
                addr(out.as_mut_ptr()),
            )
        };
        Ok(out)
    }

    /// Checks a post-quantum signature; who signed it, or `None`.
    pub fn verify(&self, signature: &[u8], message: &[u8]) -> Result<Option<Address>> {
        let mut out = [0u8; ADDRESS_LEN];
        // SAFETY: every slice is live and the lengths passed are their own.
        let valid = unsafe {
            verify(
                addr(signature.as_ptr()),
                signature.len() as u32,
                addr(message.as_ptr()),
                message.len() as u32,
                addr(out.as_mut_ptr()),
            )
        };
        Ok((valid == 1).then_some(Address(out)))
    }
}

impl Default for Context<'_> {
    fn default() -> Self {
        Self::new()
    }
}

/// The body of a spell's exported `call` function.
///
/// Reads the call data from the host, runs `entry`, and reports back: `0` on
/// success (after writing the result), otherwise the error's code.
///
/// ```ignore
/// #[no_mangle]
/// pub extern "C" fn call() -> i32 {
///     coven_spells::run(ManagedToken::dispatch)
/// }
/// ```
pub fn run(entry: fn(&mut Context<'_>, &[u8]) -> Result<Vec<u8>>) -> i32 {
    // SAFETY: the buffer is exactly as long as the host said the input is.
    let input = unsafe {
        let mut input = vec![0u8; input_len() as usize];
        input_read(addr(input.as_mut_ptr()));
        input
    };

    let mut ctx = Context::new();
    match entry(&mut ctx, &input) {
        Ok(output) => {
            // SAFETY: the slice is live and the length passed is its own.
            unsafe { output_write(addr(output.as_ptr()), output.len() as u32) };
            0
        }
        Err(error) => i32::from(error.code()),
    }
}
