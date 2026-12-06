//! Decides whether this build is a *guest* build (code that runs inside the
//! Wasm VM) and sets `cfg(guest)` if so.
//!
//! A guest build swaps `Context` for a version whose every operation is a call
//! out to the VM host (see `src/guest.rs`). Spell code does not change.
//!
//! Dev notes:
//! - Building for `wasm32` turns it on by itself.
//! - To type-check the guest side on your own machine without the Wasm target:
//!   `COVEN_GUEST=1 cargo check -p coven-spells --lib`
//! - A cfg flag rather than a Cargo feature, because features are additive and
//!   unify across a workspace; one crate asking for "guest" must never flip
//!   everyone else's native build.

fn main() {
    println!("cargo::rustc-check-cfg=cfg(guest)");
    println!("cargo::rerun-if-env-changed=COVEN_GUEST");

    let is_wasm = std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("wasm32");
    if is_wasm || std::env::var_os("COVEN_GUEST").is_some() {
        println!("cargo::rustc-cfg=guest");
    }
}
