//! What each operation costs. Tune the numbers here; nothing else changes.
//!
//! Dev notes:
//! - Gas exists so a spell that loops forever, or writes too much, stops. It
//!   is the only defense, because spells are just code.
//! - Reads are cheap, writes cost per byte. On a chain built for the smallest
//!   possible state, the per-byte write price IS the storage fee.
//! - These are placeholders until we benchmark real nodes. What matters now
//!   is the shape: reads < events < writes, and writes grow with size.

/// Reading one storage value.
pub const READ: u64 = 10;

/// Starting price of a write...
pub const WRITE: u64 = 100;
/// ...plus this much for every byte of key and value.
pub const WRITE_PER_BYTE: u64 = 2;

/// Deleting a value. Cheaper than writing: it frees space.
pub const DELETE: u64 = 50;

/// Emitting one event.
pub const EVENT: u64 = 40;

/// Gas given to `State::view` calls (read-only queries).
pub const VIEW_LIMIT: u64 = 1_000_000;
