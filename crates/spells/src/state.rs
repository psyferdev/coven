//! `State`: one spell's storage, and the only way to run code against it.
//!
//! Dev notes:
//! - **Calls are atomic.** `State::call` gives your code a scratch pad. If
//!   your code returns `Ok`, every write lands at once. If it returns `Err`
//!   (or runs out of gas), nothing lands and no events are emitted. You never
//!   have to "undo" half a transfer.
//! - **Dry runs.** `dry_run` does everything `call` does and then throws the
//!   writes away. Use it for read-only queries and for "what would happen
//!   if" checks (the equivalent of Ethereum's `eth_call`).
//! - **Deterministic by construction.** Storage is a `BTreeMap` (sorted), not
//!   a `HashMap` (random order), and nothing here reads a clock, a random
//!   number or the network. Every node that replays the same calls ends with
//!   byte-identical state. This is the property a chain cannot live without.
//! - **One `State` per spell.** Two spells never share storage. A chain keeps
//!   a map from spell address to `State` (not built yet).
//! - Gas is charged even when a call fails, so a failing call is not free.

use crate::context::{Context, Finished, Map, Writes};
use crate::error::Result;
use crate::event::Event;
use crate::gas;
use crate::types::Address;

/// What a call produced.
#[derive(Debug)]
pub struct Outcome<T> {
    /// The spell's return value, or why it failed.
    pub result: Result<T>,
    /// Empty if the call failed.
    pub events: Vec<Event>,
    /// Charged whether or not the call succeeded.
    pub gas_used: u64,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct State {
    map: Map,
}

impl State {
    /// Runs `run` as `caller` in chain slot `slot`, allowing up to `gas_limit`
    /// gas. Changes are kept only if `run` returns `Ok`.
    pub fn call<T>(
        &mut self,
        caller: Address,
        slot: u64,
        gas_limit: u64,
        run: impl FnOnce(&mut Context<'_>) -> Result<T>,
    ) -> Outcome<T> {
        let (outcome, writes) = self.execute(caller, slot, gas_limit, run);
        if outcome.result.is_ok() {
            for (key, value) in writes {
                match value {
                    Some(value) => {
                        self.map.insert(key, value);
                    }
                    None => {
                        self.map.remove(&key);
                    }
                }
            }
        }
        outcome
    }

    /// Like `call`, but never changes the state. The outcome shows what the
    /// call would have done, events and gas included.
    pub fn dry_run<T>(
        &self,
        caller: Address,
        slot: u64,
        gas_limit: u64,
        run: impl FnOnce(&mut Context<'_>) -> Result<T>,
    ) -> Outcome<T> {
        self.execute(caller, slot, gas_limit, run).0
    }

    /// Read-only query. Cannot change state, and the type system enforces it:
    /// `run` only receives a `&Context`.
    pub fn view<T>(&self, run: impl FnOnce(&Context<'_>) -> Result<T>) -> Result<T> {
        run(&Context::new(&self.map, Address::ZERO, 0, gas::VIEW_LIMIT))
    }

    /// Number of stored values. Handy for checking that state stays small.
    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    /// Runs the call and hands back the outcome plus the writes it wants.
    /// The caller decides whether to apply them.
    fn execute<T>(
        &self,
        caller: Address,
        slot: u64,
        gas_limit: u64,
        run: impl FnOnce(&mut Context<'_>) -> Result<T>,
    ) -> (Outcome<T>, Writes) {
        let mut ctx = Context::new(&self.map, caller, slot, gas_limit);
        let result = run(&mut ctx);
        let Finished {
            writes,
            events,
            gas_used,
        } = ctx.finish();

        let events = if result.is_ok() { events } else { Vec::new() };
        (
            Outcome {
                result,
                events,
                gas_used,
            },
            writes,
        )
    }
}
