# Build a space

*An HTML, a JavaScript and a CSS file, a sandbox, and `window.coven`.*

## The shape of a space

A space is three files stored on the chain, up to **128 KB together**. The
node serves it at `/spaces/<id>/` and adds three tags unless your HTML already
has them:

```html
<script src="/spaces-sdk.js"></script>      <!-- in <head>: window.coven -->
<link rel="stylesheet" href="style.css">    <!-- your CSS -->
<script src="app.js"></script>              <!-- end of <body>: your JS -->
```

Storage costs gas by the byte (about 4.5 gas a byte), so a 10 KB page costs
about 45,000 gas. Changing a space pays only for the 64-byte pieces that
changed.

In the editor, start from a template (hello, tip jar, guestbook), and watch the
**live preview**: the node keeps your draft for 15 minutes and serves it
exactly like a real space, under `/spaces/preview/<token>/`.

## The sandbox

Every space runs with this policy (the first word is the important one):

```text
sandbox allow-scripts allow-forms allow-modals; default-src 'none';
script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline';
img-src data: blob: <node>/media/; font-src data: <node>/media/; media-src data: blob: <node>/media/;
connect-src <node>/spaces/<id>/api/; form-action 'none'; frame-ancestors 'self' <allowed sites>
```

- No `allow-same-origin`: your page is a stranger to the app around it. It
  cannot touch the visitor's wallet, keys or storage.
- `fetch` reaches only your space's own API. Requests carry `Origin: null`,
  which the node accepts for reads under `/spaces/` and nothing else.
- Forms work in JavaScript (handle `submit`), but cannot be sent anywhere.
- Pictures, video and fonts come inline (`data:`, `blob:`) or from the
  chain's media store (`<node>/media/<cid>`, see `coven.media` below and
  [Media and IPFS](07-media-and-ipfs.md)).

## `window.coven`

Everything returns a promise. Errors are `Error`s with a message you can show.

### Reading the chain

| Call | Returns |
|---|---|
| `coven.info()` | `{ space, chain }`: your space (id, name, owner, sizes, `spell` if linked) and the head |
| `coven.head()` | `{ chain, stats }`: the slot, and block time, finality, throughput |
| `coven.onSlot(fn)` | calls `fn(chain)` on each new slot; returns a function that stops it |
| `coven.blocks({ limit, before })` | recent blocks, newest first |
| `coven.block(slot or "0x…")` | one block with its transactions |
| `coven.txs({ limit, before, address })` | recent transactions, everyone's or one account's |
| `coven.tx(id)` | one transaction: `status` is `ok`, `failed` or `rejected` |
| `coven.address(who)` | an account's balances, seat and history (`who`: `0x…`, a name or `@name`) |
| `coven.holders("sabbat" or "esbat")` | the biggest balances |
| `coven.streams.feed()`, `.profile("@name")`, `.post(id)`, `.name("moon")` | Streams |
| `coven.media.url(cid)` | the address of a file kept on the chain (no promise) |
| `coven.media.info(cid)` | its `type`, `size`, `owner` and `slot`, or `known: false` |
| `coven.media.show(cid, { alt })` | an element that becomes the `<img>`, `<video>` or `<audio>` (no promise) |

Amounts arrive as strings of the smallest unit (Sabbat has 6 decimals).

### The visitor

| Call | Does |
|---|---|
| `coven.account()` | `{ address, name }` if the visitor chose an account in *Visit as*, else `null` |
| `coven.kv.get(key, who)` | a value on `who`'s shelf in this space (default: the owner's), or `null` |
| `coven.kv.set(key, value)` | saves on the **visitor's** shelf (they approve); empty deletes; keys up to 32 bytes, values up to 64 |
| `coven.pay({ to, amount, coin, memo })` | asks the visitor to pay (they approve in their wallet); returns `{ id }` |

`coven.pay` returns as soon as the payment is signed. To know it landed,
check `coven.tx(id)` on the next slots (the tip jar template does exactly this).

### Your spell

| Call | Does |
|---|---|
| `coven.spell.address()` | the Wasm spell the owner linked, or `null` |
| `coven.spell.read(input, { as })` | runs it without keeping anything: `{ success, output, gas }` |
| `coven.spell.call(input, { gas })` | runs it for real as the visitor (they approve, warned that the bytes are your code): `{ id }` |
| `coven.hex.from(text)`, `.text(hex)`, `.bytes(hex)` | helpers |

`input` is a `Uint8Array`, a `"0x…"` hex string, or else text (sent as UTF-8).
Link a spell from the editor's **Backend** panel: deploy a `.wasm`, or link one
already on the chain (the link is the key `spell` on the owner's shelf). See
[Write a spell](03-write-a-spell.md).

## Patterns

- **A market**: list items in your HTML; `coven.pay` the owner; confirm with
  `coven.tx(id)`; record the sale on the buyer's shelf or in your spell.
- **A game**: keep the rules in a spell; `spell.read` to show the state,
  `spell.call` to move; read the leaderboard from shelves or the spell.
- **A community page**: `coven.streams.feed()` and `coven.onSlot`.

Everything in a space, and every shelf, is public.
