# The node's HTTP API

*Everything a page, a wallet or a script can ask a node.*

Answers are JSON. A refusal is `{"ok": false, "error": "…"}` with status 400.
Inputs are query parameters, except bodies where noted (form-encoded, or hex).
Endpoints marked **devnet** are refused by a public node: they would have it
sign for someone.

## The chain

| | |
|---|---|
| `GET /api/state` | everything the app shows: the head, validators, accounts, seats, stats, params, `public` |
| `GET /api/events` | server-sent events: a ping on every change |
| `GET /api/account?address=` | balances, the next nonce, the network, fee figures |
| `POST /api/submit` | body: a signed transaction as hex. Queues it for the next block |
| `POST /api/faucet?to=` | testnet: 100 SBBT and 250 ESBT |

## The explorer

| | |
|---|---|
| `GET /api/explorer/blocks?before=&limit=` | recent blocks |
| `GET /api/explorer/block?slot=` or `?hash=` | one block, its transactions, votes and rewards |
| `GET /api/explorer/txs?before=&limit=&address=` | recent transactions |
| `GET /api/explorer/tx?id=` | one transaction |
| `GET /api/explorer/address?address=` | balances, seat, utility, spell, history (`0x…`, a name or `@name`) |
| `GET /api/explorer/holders?coin=&limit=` | the biggest balances |
| `GET /api/explorer/search?q=` | what a slot, name, address or id points to |

## Spaces

| | |
|---|---|
| `GET /api/spaces?limit=&owner=` | the newest spaces |
| `GET /api/space?id=` | one space |
| `GET /api/space/files?id=` | its three files |
| `POST /api/space/quote?from=[&id=]` | body: name, html, js, css. Exact gas, the fee, and the call bytes |
| `POST /api/space/preview?owner=` | body: html, js, css. A draft at `/spaces/preview/<token>/` |
| `POST /api/space/set?from=&id=&key=&value=&quote=1` | prices saving a value (without `quote=1`: **devnet**) |
| `POST /api/space/create`, `/api/space/update` | **devnet**: the node signs |
| `POST /api/deploy/quote?from=&salt=` | body: Wasm as hex. The fee cap and the spell's address |

Each space also has its own read-only API at `/spaces/<id>/api/`: `info`,
`head`, `kv?key=&who=`, `spell?input=&as=`, `explorer/*` and `streams/*`.

## Streams

| | |
|---|---|
| `GET /api/streams/feed?before=&limit=` | newest posts first |
| `GET /api/streams/post?id=` | a post, the one it answers, its replies |
| `GET /api/streams/profile?who=&start=&limit=` | a profile and its posts |
| `GET /api/streams/name?name=` | who has it, or what it costs |
| `POST /api/streams/quote?from=` | body: `action` (name, profile, post, like, unlike) and its fields. Gas, fee, call bytes |
| `POST /api/streams/send?from=` | **devnet**: the node signs |

## Media

| | |
|---|---|
| `POST /api/media/quote?from=` | body `cid`, `size`, `type`: gas, fee, call bytes (or `exists: true`) |
| `POST /api/media/send?from=` | **devnet**: the node signs |
| `GET /api/media/info?cid=` | what the chain knows about a file |
| `GET /api/media/mine?who=&start=` | an account's files, newest first |
| `POST /api/media/upload?cid=` | the file's bytes (up to 32 MiB); `409` until it is paid for |
| `GET /media/<cid>` | the file, with ranges |

See [Media and IPFS](07-media-and-ipfs.md).

## Devnet only

`POST /api/send`, `/api/wallet`, `/api/join`, `/api/leave`, `/api/rotate`,
`/api/control`.

## Who may call

A node answers only to its own host names (`localhost`, plus `--host`), and
only to pages from itself or an `--allow-origin` site. A sandboxed space
(`Origin: null`) may only read under `/spaces/` and `/media/`.
