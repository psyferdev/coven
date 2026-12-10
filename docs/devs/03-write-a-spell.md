# Write a spell

*Programs on the chain: what they can do, how they are built, how to deploy one.*

A **spell** is Coven's word for a smart contract. Some are built into every
chain (Spaces, Streams); anyone can deploy their own as WebAssembly.

## The interface

A Wasm spell **exports** `call` (`() -> i32`: 0 for success, or an error
code 1 to 255) and `memory`, and may **import** only these, from the module
`coven`:

| Import | Signature | Does |
|---|---|---|
| `caller` | `(out)` | writes the caller's 20-byte address |
| `slot` | `() -> i64` | the slot of this call |
| `input_len` / `input_read` | `() -> i32` / `(out)` | the call data |
| `output_write` | `(ptr, len)` | the return value |
| `storage_get` | `(kptr, klen, out, cap) -> i32` | a value's length, -1 if missing, -2 if bigger than `cap` |
| `storage_set` / `storage_delete` | `(kptr, klen, vptr, vlen)` / `(kptr, klen)` | write, remove (values up to 64 bytes) |
| `emit` | `(ptr, len)` | an event |
| `me` / `origin` | `(out)` | this spell's address / who signed the transaction |
| `value_count` / `value_read` | `() -> i32` / `(out)` | the coins that came with this call |
| `balance` / `transfer` | `(who, asset, out)` / `(to, asset, amount)` | anyone's balance / send this spell's coins |
| `call` | `(spell, in, len, gas, value, count, read_only) -> i32` | call a spell; 0 or its error code |
| `return_len` / `return_read` | `() -> i32` / `(out)` | what the last call returned |
| `deploy` | `(code, salt, init, len, gas, value, count, out) -> i32` | make a spell from code on the chain |
| `code_of` | `(spell, out) -> i32` | which code a spell runs |
| `hash` | `(kind, ptr, len, out)` | SHA-256, SHA3-256, Keccak-256, BLAKE3 |
| `verify` | `(sig, len, msg, len, out) -> i32` | check a post-quantum signature; who signed |

Every instruction and every storage access costs gas. A call that runs out of
gas, or returns an error, changes nothing (but still pays its fee). The full
contract is in `crates/vm/src/lib.rs`.

## Spells working together

Spells are not islands. Within one transaction they call each other, pass
coins and make new spells, and the whole thing either happens or, where a
part fails, that part is undone.

| On Ethereum | On Coven (`ctx.` in Rust) |
|---|---|
| `otherContract.f(...)` | `call(spell, input, gas, &value)` |
| `STATICCALL` | `view_call(spell, input, gas)`: may not write, emit or move coins |
| `msg.value` | `value(Asset::SABBAT)`, `values()`: any of the chain's coins |
| `address(this).balance`, `transfer` | `balance(me(), asset)`, `transfer(to, asset, amount)` |
| `new C{salt: s}()` (CREATE2) | `deploy(code_hash, salt, init, gas, &value)` |
| `keccak256`, `sha256` | `hash(HashKind::Keccak256, data)` and friends |
| `ecrecover` | `verify(signature, message)`, post-quantum (ML-DSA) |
| `emit Sold(a, b)` | `log(&[topic, ...], data)`: up to 4 topics |

The rules, in short:

- **A failed call is undone, and only it.** Its writes, coin moves, new
  spells and events vanish. The caller gets the error back and decides:
  carry on, or fail too (`?`). If the caller fails, everything it did goes.
- **No reentrancy unless you ask.** A spell already running further up the
  call cannot be called again: that one rule closes the door the DAO hack
  walked through. Spells that want callbacks call `allow_reentry(true)` and
  must then be safe to enter twice.
- **Gas.** A call gets at most 63/64 of what is left, so the caller always
  has enough to handle a failure. Calls nest at most 32 deep.
- **Coins are never made here.** They move from the caller to the callee
  before it runs (and back if it fails). A spell's coins are an ordinary
  balance at its address.
- **Factories without the bytes.** `deploy` copies code that is already on
  the chain (any deployed spell's code hash), so a factory never carries
  256 KB of Wasm around. The address depends only on the factory, the salt
  and the code.
- **Signatures for spells have a prefix.** `verify` checks signatures over
  `coven/spell-message/v0\0` followed by the message, so nothing anyone
  signs for a spell can be replayed as a transaction. Wallets sign spell
  messages with that prefix (`Wallet::sign_for_spell`).
- Across the Wasm boundary only an error's *code* travels: a Wasm spell sees
  a failed call as `Reverted { code }`.

## Write it in Rust

The easy way is the spell library (`crates/spells`), which has OpenZeppelin-
style building blocks (ownable, roles, pausable, tokens) and compiles to Wasm.
`guests/managed-token/` is a complete example: read its `src/lib.rs`, then
build it:

```sh
rustup target add wasm32-unknown-unknown
cd guests/managed-token && cargo build --release --target wasm32-unknown-unknown
```

The smallest spell that works is 51 bytes of hand-written Wasm (a `call` that
returns 0, and a memory). Anything in between is up to you.

## Deploy and link

From a space's editor, open **Backend**, choose the `.wasm`, and **Deploy and
link**. Coven Wallet signs two things: the deploy (a fee of 0.001 SBBT,
plus 0.00001 per byte, plus its setup gas) and the link. A spell's address
depends only on who deployed it, a salt and its code, so the node can tell you
the address before it exists.

Without a space, deploy with a signed `Body::Deploy` (see
[Transactions](04-transactions.md)) through `POST /api/submit`, after
`POST /api/deploy/quote?from=0x…&salt=N` with the Wasm as hex for the fee and
address.

## Call it

- From a space: `coven.spell.read(input)` (free, nothing kept) and
  `coven.spell.call(input)` (signed by the visitor).
- From anywhere: a signed `Body::Call { spell, gas_limit, input }`, or
  `Body::CallWith { spell, gas_limit, value, input }` to send coins along
  (one entry per coin, in coin order; the sender must hold them and the
  fee). Blocks hold at most 64 transactions and 20,000,000 gas, counted by
  what each transaction asks for; one may ask for up to 5,000,000.

## Native spells

Spells compiled into the node (`crates/spells/src/spaces.rs`,
`streams.rs`) follow the same rules and the same call-data format, and are
deployed at genesis at fixed addresses. Changing one is a change to the
chain's rules.
