//! `coven-vm`: runs spells compiled to WebAssembly, inside the same state
//! engine that runs native spells.
//!
//! ```ignore
//! let vm = Vm::new();
//! let program = vm.load(&wasm_bytes)?;           // checked once
//! let mut state = State::default();
//! let outcome = program.call(&mut state, caller, slot, gas_limit, &call_data);
//! ```
//!
//! `outcome` is the same `Outcome` a native call gives: the result bytes (or
//! the error), the events, and the gas used. A failed call changes nothing.
//!
//! # The interface (the whole contract between a spell and the VM)
//!
//! A spell is a Wasm module that **exports**:
//!
//! | Export   | Type          | Meaning                                         |
//! |----------|---------------|-------------------------------------------------|
//! | `call`   | `() -> i32`   | The entry point. Returns 0 for success, or the  |
//! |          |               | error's code (1..=255, see `Error::code`).      |
//! | `memory` | linear memory | The host reads and writes through it.           |
//!
//! and may **import** only these functions, all from the module `coven`:
//!
//! | Import           | Signature                                 | Does                                              |
//! |------------------|-------------------------------------------|---------------------------------------------------|
//! | `caller`         | `(out: i32)`                              | Writes the 20-byte caller address at `out`.       |
//! | `slot`           | `() -> i64`                               | The chain slot of this call.                      |
//! | `input_len`      | `() -> i32`                               | Length of the call data.                          |
//! | `input_read`     | `(out: i32)`                              | Writes the call data at `out`.                    |
//! | `output_write`   | `(ptr: i32, len: i32)`                    | Sets the return value (last write wins).          |
//! | `storage_get`    | `(kptr, klen, out, cap: i32) -> i32`      | Value length, `-1` if missing, `-2` if > `cap`.   |
//! | `storage_set`    | `(kptr, klen, vptr, vlen: i32)`           | Stores a value (at most `MAX_VALUE_LEN` bytes).   |
//! | `storage_delete` | `(kptr, klen: i32)`                       | Removes a key.                                    |
//! | `emit`           | `(ptr, len: i32)`                         | Emits an event, encoded as `Event::encode`.       |
//!
//! Keys are already encoded (the spell library builds them with `key()`
//! inside the guest). Sizes are limited in `settings.rs`. If an import fails
//! (out of gas, bad pointer, oversize value) the spell is stopped on the spot
//! and the call ends with that error; the spell never sees the failure.
//!
//! # Gas
//!
//! One pool. Every Wasm instruction costs wasmi's fuel (about 1 per
//! instruction), every storage operation costs what `coven_spells::gas` says,
//! and both come out of the same `gas_limit`. See `host.rs` for how they are
//! kept in step.
//!
//! # Dev notes
//!
//! - **Source of truth.** The guest half of this interface is
//!   `crates/spells/src/guest.rs`. If you add or change an import, change
//!   `IMPORTS` and `linker` in `host.rs`, that file, and the table above.
//! - **Writing a spell for the VM.** Write it with the library as usual and
//!   compile it for `wasm32-unknown-unknown`; see `guests/managed-token` for
//!   the pattern (a ten-line crate). Hand-written Wasm works too, and the
//!   tests in `tests/host.rs` do exactly that.
//! - **Not built yet.** Spells calling spells, fuel-cost tuning, and caching
//!   of compiled programs between calls (`Program` is already cheap to clone,
//!   so a registry can hold them).

mod host;
mod program;
mod settings;

pub use program::{LoadError, Program, Vm};
pub use settings::{MAX_INPUT_LEN, MAX_MEMORY_BYTES, MAX_OUTPUT_LEN, MAX_PROGRAM_LEN};
