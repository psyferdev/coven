//! Every limit and name the VM uses, in one place. Edit numbers here.
//!
//! Dev notes:
//! - These are consensus rules. Two nodes with different limits would
//!   disagree about whether a call succeeded, so change them like you would
//!   change gas prices: on purpose, for everyone at once.
//! - The limits exist so a hostile spell cannot make a node allocate or loop
//!   without bound. Gas stops loops; these stop big allocations.
//! - The sizes match the library: a storage value is at most
//!   `coven_spells::MAX_VALUE_LEN` bytes, and events are small.

// ── The guest's interface (see lib.rs for what each import does) ────────
/// Every import a spell may use lives under this module name.
pub(crate) const IMPORT_MODULE: &str = "coven";
/// The function a spell exports: `call() -> i32`.
pub(crate) const EXPORT_CALL: &str = "call";
/// The memory a spell exports. The host reads and writes through it.
pub(crate) const EXPORT_MEMORY: &str = "memory";

// ── Sizes ───────────────────────────────────────────────────────────────
/// Biggest spell accepted, in bytes of Wasm.
pub const MAX_PROGRAM_LEN: usize = 256 * 1024;
/// Most memory a spell may use while running. Rust spells start near 1 MiB.
pub const MAX_MEMORY_BYTES: usize = 4 * 1024 * 1024;
/// Most elements a spell's function table may hold.
pub(crate) const MAX_TABLE_ELEMENTS: usize = 1_000;
/// Longest call data, in bytes.
pub const MAX_INPUT_LEN: usize = 4096;
/// Longest return value, in bytes.
pub const MAX_OUTPUT_LEN: usize = 1024;
/// Longest storage key, in bytes. Keys are built from short labels and
/// addresses, so this is generous.
pub(crate) const MAX_KEY_LEN: usize = 512;
/// Longest encoded event, in bytes. The biggest real one is under 80.
pub(crate) const MAX_EVENT_LEN: usize = 1024;

// ── Wasm execution ──────────────────────────────────────────────────────
/// How deep calls may nest inside a spell. Going past it traps.
pub(crate) const MAX_RECURSION_DEPTH: usize = 512;
/// Wasm page size, fixed by the Wasm standard.
pub(crate) const WASM_PAGE_BYTES: u64 = 65_536;
