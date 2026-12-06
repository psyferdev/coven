//! `Context`: everything a spell can see and do during one call.
//!
//! This is the whole API between a spell and the chain. If a spell can only
//! touch `Context`, it cannot touch anything else.
//!
//! | Solidity                 | Here                               |
//! |--------------------------|------------------------------------|
//! | `msg.sender`             | `ctx.caller()`                     |
//! | `block.number`           | `ctx.slot()`                       |
//! | `view` function          | takes `&Context` (cannot write)    |
//! | state-changing function  | takes `&mut Context`               |
//! | `emit Event(...)`        | `ctx.emit(Event::...)`             |
//! | `initializer` modifier   | `ctx.init_once(label)`             |
//!
//! This file is the **native** Context: it runs a spell directly against a
//! `State`. Inside the Wasm VM the same API exists in `guest.rs`, where each
//! method calls out to the host. The typed helpers (`get_u128`, `set_bool`,
//! `init_once`, ...) are shared by both and live in `context_typed.rs`.
//!
//! Dev notes:
//! - **Zero is the default, and zero is never stored.** `get_u128` returns 0
//!   for a missing key, and `set_u128(.., 0)` deletes the key. Same for bools
//!   (`false`). A wallet that spends everything leaves no trace in state,
//!   which is exactly what a chain that wants the smallest state should do.
//! - **Keys are built from parts**: `ctx.get_u128(&[b"token/balance", &who.0])`.
//!   Each part is length-prefixed (see `key.rs`), so `["a", "bc"]` and
//!   `["ab", "c"]` can never produce the same key. The first part is the
//!   module's label; every module uses its own, which is how composed modules
//!   avoid stepping on each other.
//! - Reads take `&self` and writes take `&mut self`. Gas is tracked in a
//!   `Cell` so that reads can still be charged; that is why a read-only
//!   function can honestly be typed `fn(&Context)`.
//! - Writes land in a scratch map (`pending`) and only reach real state if
//!   the whole call succeeds. See `state.rs`.

use crate::error::{Error, Result};
use crate::event::Event;
use crate::gas;
use crate::key::key;
use crate::types::{Address, MAX_VALUE_LEN};
use std::cell::Cell;
use std::collections::BTreeMap;

/// Raw storage: encoded key to encoded value.
pub(crate) type Map = BTreeMap<Vec<u8>, Vec<u8>>;
/// One call's writes. `None` means "deleted".
pub(crate) type Writes = BTreeMap<Vec<u8>, Option<Vec<u8>>>;

pub struct Context<'a> {
    base: &'a Map,
    pending: Writes,
    events: Vec<Event>,
    caller: Address,
    slot: u64,
    gas_limit: u64,
    gas_left: Cell<u64>,
}

/// What `State` takes back from a finished `Context`.
pub(crate) struct Finished {
    pub writes: Writes,
    pub events: Vec<Event>,
    pub gas_used: u64,
}

impl<'a> Context<'a> {
    pub(crate) fn new(base: &'a Map, caller: Address, slot: u64, gas_limit: u64) -> Self {
        Self {
            base,
            pending: BTreeMap::new(),
            events: Vec::new(),
            caller,
            slot,
            gas_limit,
            gas_left: Cell::new(gas_limit),
        }
    }

    pub(crate) fn finish(self) -> Finished {
        Finished {
            gas_used: self.gas_limit - self.gas_left.get(),
            writes: self.pending,
            events: self.events,
        }
    }

    // ── Who and when ────────────────────────────────────────────────────
    /// Who is making this call.
    pub fn caller(&self) -> Address {
        self.caller
    }

    /// The chain slot this call runs in. Use it for deadlines and vesting.
    pub fn slot(&self) -> u64 {
        self.slot
    }

    pub fn gas_left(&self) -> u64 {
        self.gas_left.get()
    }

    /// Spends `cost` gas. Fails with `OutOfGas` (and leaves nothing) if there
    /// is not enough. The VM uses this to bill Wasm instructions to the same
    /// budget as storage operations.
    pub fn consume_gas(&self, cost: u64) -> Result<()> {
        let left = self.gas_left.get();
        if cost > left {
            self.gas_left.set(0);
            return Err(Error::OutOfGas);
        }
        self.gas_left.set(left - cost);
        Ok(())
    }

    // ── Raw bytes ───────────────────────────────────────────────────────
    pub fn get(&self, parts: &[&[u8]]) -> Result<Option<Vec<u8>>> {
        self.get_raw(&key(parts))
    }

    pub fn set(&mut self, parts: &[&[u8]], value: &[u8]) -> Result<()> {
        self.set_raw(key(parts), value)
    }

    pub fn delete(&mut self, parts: &[&[u8]]) -> Result<()> {
        self.delete_raw(key(parts))
    }

    // ── Raw keys (for the Wasm VM) ──────────────────────────────────────
    // A Wasm spell builds its keys itself (with `key()`, inside the guest)
    // and sends them across already encoded. These are the same three
    // operations as above, minus the key encoding, with the same gas and
    // the same limits. Spell code never needs them; use `get`/`set`/`delete`.
    pub fn get_raw(&self, key: &[u8]) -> Result<Option<Vec<u8>>> {
        self.consume_gas(gas::READ)?;
        Ok(match self.pending.get(key) {
            Some(written) => written.clone(),
            None => self.base.get(key).cloned(),
        })
    }

    pub fn set_raw(&mut self, key: Vec<u8>, value: &[u8]) -> Result<()> {
        if value.len() > MAX_VALUE_LEN {
            return Err(Error::ValueTooLarge);
        }
        self.consume_gas(gas::WRITE + gas::WRITE_PER_BYTE * (key.len() + value.len()) as u64)?;
        self.pending.insert(key, Some(value.to_vec()));
        Ok(())
    }

    pub fn delete_raw(&mut self, key: Vec<u8>) -> Result<()> {
        self.consume_gas(gas::DELETE)?;
        self.pending.insert(key, None);
        Ok(())
    }

    // ── Events ──────────────────────────────────────────────────────────
    pub fn emit(&mut self, event: Event) -> Result<()> {
        self.consume_gas(gas::EVENT)?;
        self.events.push(event);
        Ok(())
    }
}
