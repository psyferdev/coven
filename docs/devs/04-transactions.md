# Transactions and signing

*The exact bytes, and how a wallet makes them.*

## Keys and addresses

An identity key is ML-DSA-44 (FIPS 204), made from a 32-byte seed. Its
address is the first 20 bytes of
`SHAKE256("coven/address/v0", [scheme id 2], public key)` (every part
length-prefixed), shown as `0x` and 40 hex digits.

## The bytes

All integers are little-endian; `bytes` is a u32 length then the bytes.

```text
Tx::Signed   = 0x00, nonce u64, body, bytes(wire)
wire         = scheme id (2), public key, signature
body         = Transfer  0x00, coin u8 (0 Esbat, 1 Sabbat), to [20], amount u128
             | Call      0x01, spell [20], gas_limit u64, bytes(input)
             | Leave     0x02
             | Deploy    0x03, salt u64, gas_limit u64, bytes(wasm), bytes(init)
signed bytes = "coven/tx/v0", network u8 (1 testnet, 2 mainnet), nonce u64, body
signature    = ML-DSA-44 with context "pqchain/tx/v0"
tx id        = SHAKE256("coven/tx-id/v0", [the whole transaction])
```

A transaction signed for the testnet is refused on the mainnet, and the other
way round. The nonce is the sender's next transaction number, counting ones
still waiting (`GET /api/account?address=` says it).

Spell call data (inside `input`) is a separate format: big-endian, a method
byte first; see `crates/spells/src/abi.rs`.

## Signing in a browser

`snap/src/coven.ts` is the one TypeScript implementation: keys, addresses,
transfers, calls, deploys, ids, and the call data for Spaces and Streams. The
MetaMask Snap uses it, and `npm run build:web` bundles it into the app's
`vendor/coven-core.js` for the app, and in Coven Wallet (`wallet-extension/`). Test vectors in
`crates/chain/tests/fixtures/` are made by each side and checked by the other,
so a drift fails a test.

```js
import * as core from "./vendor/coven-core.js";
const id = core.identityFromSeed(seed);                       // 32 bytes
const body = core.encodeCallBody(spell, 50_000n, core.streamPostInput("hi", 0n, ""));
const { tx } = core.signBody(id, "testnet", nonce, body);    // hex
await fetch(node + "/api/submit", { method: "POST", body: tx });
```

## Fees

`fee = 0.001 SBBT + 0.00001 SBBT × gas used (+ 0.00001 per deployed byte)`,
and a sender must hold the most it could cost (`gas_limit`) before it is
accepted. All of it goes to the validators.
