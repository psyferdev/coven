//! `ManagedToken` as a Wasm spell: the same code as the native one, compiled
//! for the VM. The whole spell is the one function below.
//!
//! Dev notes:
//! - `coven_spells::run` reads the call data from the host, hands it to
//!   `ManagedToken::dispatch`, and reports the result. Nothing else is needed.
//! - The function is named `call` because that is the export the VM looks for.
//! - To make a different spell, replace `ManagedToken` with your own type
//!   that has the same `dispatch(ctx, input)` function.

use coven_spells::ManagedToken;

#[no_mangle]
pub extern "C" fn call() -> i32 {
    coven_spells::run(ManagedToken::dispatch)
}
