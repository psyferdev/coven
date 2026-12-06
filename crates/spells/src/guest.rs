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
use crate::key::key;
use crate::types::{Address, ADDRESS_LEN, MAX_VALUE_LEN};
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
