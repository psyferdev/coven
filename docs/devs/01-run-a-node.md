# Run a node

*A devnet on your own computer in one command, or a public node others can use.*

## Build

Coven is Rust. Install it with [rustup](https://rustup.rs) (not a system
package: the Wasm guest needs `rustup target add wasm32-unknown-unknown`).

```sh
cargo build --release
./target/release/coven gather --serve
```

Open the printed address (`http://127.0.0.1:7878`). You are watching a devnet:
four validators voting every slot, with a faucet, devnet wallets, Spaces,
Streams and the explorer. Useful flags:

| Flag | Does |
|---|---|
| `--pace MS` | time between slots (300 by default; 0 is as fast as it goes) |
| `--validators N` | 4 to 10 validators |
| `--steady` | nobody is flaky (by default the last validator skips now and then, to show rewards) |
| `--network mainnet` | rehearse the mainnet rules: 100,000,000 Sabbat, no faucet |
| `--port N` | the port (`0` picks a free one) |
| `--quiet` | only slot lines, key changes and skips |

On a devnet **the node holds every account's key, and devnet keys come from
their names**. Anyone who knows the name `alice` can sign as alice. That is
fine on your own computer and never fine anywhere else.

## Keep the chain: `--data`

```sh
coven gather --serve --data ~/coven-data
```

The node writes every input it receives to `~/coven-data/journal.log` (each
signed transaction as its exact bytes, each slot with who voted) and replays
it on the next start. Balances, spaces, names and transaction ids all come
back. The journal's settings win over the flags you pass, because a chain
cannot change its rules halfway.

- It is synced to disk once per slot, and before any action is answered.
- A line cut off by a crash is dropped on the next start.
- Replay is quick (roughly 750 slots a second on a laptop) but grows with the
  chain's age. Snapshots are not built yet.
- Back it up by copying the file. Never edit it: replay trusts it.

## A public node: `--public`

```sh
coven gather --public --data ~/coven-data \
  --host node.example.org \
  --public-url https://node.example.org \
  --allow-origin https://coven.example.org \
  --trust-proxy
```

A public node **signs for nobody**:

- Its validators' and faucet's keys come from `DATA/secret.key` (made once,
  owner-only, never written to the journal). Back it up with the journal and
  keep it private: it *is* the validators.
- There are no devnet wallets, and no sending, seat changes, key rotations or
  pausing through the API. It takes only transactions signed by the sender's
  own wallet (`POST /api/submit`), and reads.
- The faucet gives each visitor one tap per 30 minutes, as well as each
  address one per 30 slots.
- Slots default to the real 4 seconds and vote keys to 1,024 slots.

| Flag | Does |
|---|---|
| `--host NAME` | also answer to this name (your HTTPS proxy's domain); repeat for more |
| `--public-url URL` | how the world reaches the node; used in the spaces' security policy |
| `--allow-origin URL` | let this website call the API from a browser (CORS) and show spaces; repeat for more |
| `--listen ADDR` | listen address (127.0.0.1 by default; keep a proxy in front) |
| `--trust-proxy` | read the visitor's address from `X-Forwarded-For` (only behind your own proxy) |

### Media

| Flag | Does |
|---|---|
| `--ipfs URL` | an IPFS daemon's RPC (`http://127.0.0.1:5001`): files up to 1 MiB are pinned there and not kept by the node |
| `--ipfs-keep` | keep the node's own copy of those as well |
| `--ipfs-gateway URL` | a public gateway pages fall back to (`https://ipfs.io`) |

With `--data`, media files live in `DATA/media/`; back them up with the
journal. Without it they are kept in memory (up to 512 MB). See
[Media and IPFS](07-media-and-ipfs.md).

Put an HTTPS reverse proxy (Caddy, nginx) in front, forwarding to
`127.0.0.1:7878`. Run one node per data directory.

## What a node is not (yet)

There is no peer-to-peer networking yet: a node runs the whole circle itself.
A public node is the chain's one home until networking exists.
