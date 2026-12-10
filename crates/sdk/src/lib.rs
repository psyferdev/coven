//! `coven-sdk`: the one crate a spell needs.
//!
//! ```ignore
//! use coven_sdk::*;
//!
//! pub struct Tips;
//!
//! #[spell(events("Tipped(address from, amount value)"))]
//! impl Tips {
//!     #[call(payable)]
//!     fn tip(ctx: &mut Context<'_>) -> Result<()> {
//!         let value = ctx.value(Asset::SABBAT);
//!         let from = ctx.caller();
//!         Self::emit_tipped(ctx, from, value)
//!     }
//!
//!     #[view]
//!     fn total(ctx: &Context<'_>) -> Result<Amount> {
//!         let me = ctx.me();
//!         ctx.balance(me, Asset::SABBAT)
//!     }
//! }
//! ```
//!
//! That generates `Tips::dispatch` (the entry point), `Tips::ABI` (the JSON
//! manifest that explorers, wallets and `coven spell` read), `Tips::TIPPED`
//! (the event's topic) and `Tips::emit_tipped`. Built for `wasm32`, it also
//! exports `call` and puts the manifest in the `coven-abi` custom section.
//! See `docs/devs/03-write-a-spell.md`.

pub use coven_spell_macros::spell;
pub use coven_spells::*;
