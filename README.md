# Coven

A prototype post-quantum blockchain toolkit in Rust: signature layer, fast
verification engine, forward-secure vote keys, a CLI, and smart contracts
("spells"). Not audited. Do not use with real funds.

## Commands

Short names for the long ones. Run them as `cargo coven <command>`, or install
once with `cargo install --path crates/coven` and type `coven <command>`.

| Command                          | What it does                                  | Replaces                            |
|----------------------------------|-----------------------------------------------|-------------------------------------|
| `coven test [FILTER]`            | run every test                                | `cargo test --release --workspace`  |
| `coven scry [--blake3]`          | run the benchmarks                            | `cargo run --release -p pq-bench`   |
| `coven seal MESSAGE [--slot N]`  | sign with your vote key, burning one slot     | (no cargo equivalent)               |
| `coven burn [--height N]`        | rotate: new vote key, old one retired + shredded | (no cargo equivalent)            |
| `coven gather [--slots N]`       | start a devnet and watch it (`--help` for options) | (no cargo equivalent)          |
| `coven gather --serve [--port N]` | the same devnet, with the web front end        | (no cargo equivalent)               |
| `coven gather --network mainnet` | rehearse the mainnet rules on this machine (100,000,000 Sabbat, no faucet) | (no cargo equivalent) |
| `coven wallet new\|balance\|faucet\|send` | a real wallet: random key on your machine, signs locally | (no cargo equivalent) |
| `coven validator new\|show`      | make a validator's keys and its announcement   | (no cargo equivalent)               |
| `coven genesis check FILE`       | check a genesis file without starting a chain  | (no cargo equivalent)               |

`coven gather` is the quickest way to see everything working: validators vote
with one-time keys, rotate them on-chain, run a demo token spell, and are paid
by how useful they were. Try `coven gather --slots 0` to let it run until you
press Ctrl-C.

`coven gather --serve` runs the same devnet and serves a web front end on
`http://127.0.0.1:7878` (it prints the address; `--port 0` picks a free port;
`--pace MS` sets the slot speed). It has pages for the live circle of validators, earnings, accounts and
wallets (with a faucet on the testnet), a MetaMask connection (via the Snap in `snap/`), the demo token spell, vote-key lanes, and a 3D moon.
By default it binds to localhost only, and the devnet keys are public, so treat it as a
toy (see *Running a public node* below for the other mode). Everything is plain HTML, CSS and JavaScript in `crates/coven/web/`, with
no build step and no CDN; the files are baked into the binary, so rebuild after
editing them.

Keys live in `$COVEN_HOME` (default `~/.coven`). Add `--data DIR` to keep the
chain between restarts (see below). Lint check:
`cargo clippy --release --workspace --all-targets -- -D warnings`.

## Running a public node

```sh
coven gather --serve --public --data ./coven-data --host 0.0.0.0 \
  --allow-origin https://your-site.example --public-url https://node.example
```

- `--data DIR` keeps a journal (`DIR/journal.log`) of every input the node
  accepted and replays it at start-up, so the chain survives a restart. Replay
  skips vote signatures it already checked and runs at roughly 770 slots/s;
  there are no snapshots yet, so start-up time grows with the chain. Block ids
  of node-signed transactions change after a replay (ML-DSA signing is
  randomized); transactions people signed keep theirs.
- `--public` (needs `--data`) makes the validator and faucet keys from a secret
  in `DIR/secret.key` instead of public names, refuses every endpoint where the
  node would sign for someone, limits the faucet to one tap per IP every 30
  minutes (`--trust-proxy` reads the last `X-Forwarded-For` entry), and
  defaults to 4 s slots. People sign in their browser instead.
- `--allow-origin` lets a separate website (the one in `site/`) call the API.
  `--public-url` is the address Spaces use in their CSP.

## The website and the Grimoire

`docs/` is the Grimoire: the user and developer documentation, as Markdown that
reads fine on GitHub. `site/` turns it into the website, with a landing page
whose moon shows the chain's live phase, and a copy of the app under `/app/`:

```sh
cd site && npm install
COVEN_NODE_URL=https://node.example npm run build   # writes site/dist
```

`site/dist` is static, with a `vercel.json` carrying its CSP, so it can go on
Vercel (or any static host). Without `COVEN_NODE_URL` the app falls back to
the page's own origin.

## Layout

```text
crates/
├── crypto/        pq-crypto    signature schemes, wire format, verification engine
├── votes/         pq-votes     forward-secure, one-signature-per-slot vote keys
├── spells/        coven-spells smart contracts + OpenZeppelin-style library
├── vm/            coven-vm     runs spells compiled to WebAssembly (wasmi), with gas
├── chain/         coven-chain  addresses, spell registry, vote-key registry, blocks, rewards, devnet
├── coven/         coven-cli    the `coven` command
│   ├── src/node/  the web server (std only; one thread owns the chain)
│   └── web/       the front end (ES modules, shaders, fonts)
└── bench/         pq-bench     benchmarks (`coven scry`)
guests/
└── managed-token/              ManagedToken compiled to Wasm (its own workspace)
```

Each crate has dev notes at the top of its files. Start with:

| To understand...        | Read                                              |
|-------------------------|---------------------------------------------------|
| smart contracts         | `crates/spells/src/lib.rs`, then `managed_token.rs` |
| the VM                  | `crates/vm/src/lib.rs` (the interface), then `host.rs` |
| the chain               | `crates/chain/src/lib.rs` (a reading map), then `chain.rs` |
| how validators get paid | `crates/chain/src/rewards.rs`                     |
| the devnet and its log  | `crates/chain/src/devnet.rs`, `crates/coven/src/log.rs` |
| seats and bonds         | `crates/chain/src/seats.rs`                       |
| the two networks, supply and halving | `crates/chain/src/network.rs`, `settings.rs`, then `claude/tokenomics.md` in the project |
| fees                    | `crates/chain/src/fees.rs`                        |
| genesis files           | `crates/chain/src/genesis.rs`, `crates/coven/src/genesis.rs` |
| a wallet you hold yourself | `crates/coven/src/wallet.rs`, and `Tx::decode` / `Devnet::submit_raw` in the chain |
| MetaMask                | `snap/` (`snap/README.md`), `crates/coven/web/snap.js` |
| the moon (time)         | `crates/chain/src/lunar.rs`                       |
| the web server          | `crates/coven/src/node/mod.rs`, then `state.rs` (what the page sees) and `actions.rs` (what it can do) |
| the front end           | `crates/coven/web/app.js` (pages and routing), then one file per page |
| vote keys               | `crates/votes/src/lib.rs`                         |
| the CLI                 | `crates/coven/src/main.rs`                        |
| signature schemes       | `crates/crypto/src/scheme.rs`                     |

## Common edits

| I want to...                         | Edit                                                        |
|--------------------------------------|-------------------------------------------------------------|
| Add a CLI command                    | New file in `crates/coven/src/`, one line in `main.rs` (steps in its header) |
| Write a spell                        | Copy `crates/spells/src/managed_token.rs`; the `Counter` in `lib.rs` is the smallest one |
| Add a reusable spell module          | New file next to `pausable.rs`, a storage label of its own, `_unchecked` suffix on anything that skips permission checks |
| Change gas prices                    | Constants in `crates/spells/src/gas.rs`                     |
| Change VM limits (memory, sizes)     | `crates/vm/src/settings.rs`                                 |
| Run a spell in the VM                | Copy `guests/managed-token`, change the one line in `src/lib.rs`, build it (below) |
| Add a VM import                      | `IMPORTS` and `linker` in `crates/vm/src/host.rs`, `guest.rs` in spells, the table in `crates/vm/src/lib.rs` |
| Change address length                | `ADDRESS_LEN` in `crates/spells/src/types.rs`               |
| Rename the reward coin               | `COIN_NAME` / `COIN_SYMBOL` in `crates/chain/src/settings.rs` (display only) |
| Change what a validator earns for    | `POINTS_*` in `settings.rs` (the split) and `REWARD_PER_SEAT` / `MAINNET_REWARD_PER_SEAT` / `MAINNET_HALVING_SLOTS` (the size); the rule is in `rewards.rs` |
| Change what a transaction costs      | `FEE_BASE`, `FEE_PER_GAS`, `FEE_PER_DEPLOY_BYTE` in `crates/chain/src/settings.rs`; the rule is in `fees.rs` |
| Change the mainnet supply or split   | `MAINNET_SBBT_SUPPLY` and `MAINNET_ALLOCATION` in `settings.rs` (a genesis file must still total the supply exactly) |
| Change finality, rotation timing     | `QUORUM_*`, `MIN_ACTIVATION_DELAY`, `MAX_KEYS_KEPT` in `crates/chain/src/settings.rs` |
| Change the demo traffic or flaky validator | Settings at the top of `crates/chain/src/devnet.rs`   |
| Change how the log looks             | `crates/coven/src/log.rs` (formatting only; the chain never prints) |
| Change the length of a moon        | `SLOTS_PER_MOON` in `crates/chain/src/settings.rs` (it is also how often the circle can change) |
| Change the seat bond, seat count, or unbonding time | `SEAT_BOND` (testnet) and `MAINNET_SEAT_BOND` (it follows the reward), `MIN_SEATS`, `MAX_SEATS`, `UNBOND_DAYS`, `SLOT_SECONDS` in `crates/chain/src/settings.rs` |
| Add or change a front-end page       | One file in `crates/coven/web/` exporting `title`, `lede`, `mount`, `update`; add it to the `PAGES` list in `app.js` (the sidebar is built from that list) |
| Change colours, fonts, spacing       | The variables at the top of `crates/coven/web/style.css`    |
| Change the faucet or wallet limits   | `FAUCET_*` constants at the top of `crates/chain/src/devnet.rs` (the faucet is a wallet with its own stock; it is testnet only) |
| Change vote-key size or default      | `DEFAULT_HEIGHT` in `crates/coven/src/burn.rs`              |
| Hash vote keys with BLAKE3           | `--features blake3` on `pq-votes`; `coven scry --blake3` benchmarks it |
| Add a signature scheme               | Copy `schemes/slh_dsa.rs`, add an id in `schemes/mod.rs`, add one line to `SCHEMES` in `lib.rs` |
| Switch the ML-DSA backend            | `DEFAULT_BACKEND` in `schemes/ml_dsa/mod.rs`                |
| Resize the verification caches       | `Config` in `crates/crypto/src/verifier.rs`                 |
| Change benchmark size or schemes     | Settings at the top of `crates/bench/src/main.rs`           |

New signature schemes are picked up automatically by the tests and the benchmark.

## Things to know

- **Naming:** the command and chain are Coven. The crates.io name `coven` is already taken (an unrelated Claude Code tool), and several crypto projects already use the name Coven. Nothing here is published (`publish = false`), so only a future release or trademark question is affected. The CLI package is `coven-cli` so it never clashes; the binary is still `coven`.
- **Spells run two ways.** Natively (Rust compiled into the node) and in the VM (the same Rust compiled to Wasm and uploaded). Spell code is identical; `Context` is the boundary. See the end of `crates/spells/src/lib.rs` for what is still missing (spell-to-spell calls). The registry and real addresses now live in `coven-chain`.
- **The chain layer** (`coven-chain`) is a state machine plus a devnet that runs entirely in one process. Real: every signature, vote check, rotation, spell call and reward. Simulated: the network (validators call each other as functions), so there is no gossip, latency or forking. Not built: networking, slashing, leader selection by randomness, snapshots (state is kept as a replayed journal, see above), vesting, and governance. Two coins exist: Esbat (ESBT) is the reward and the bond; Sabbat (SBBT) is the main coin, it pays fees, and its supply is fixed at genesis (100,000,000 on mainnet). Voting is one account, one vote, however many nodes it runs: a vote names its voter, and a vote key can belong to only one account. The numbers and the reasoning are in `claude/tokenomics.md` in the project.
- **The moon** (`crates/chain/src/lunar.rs`) is the chain's calendar: one moon is `SLOTS_PER_MOON` (2,664) slots, eight phases of 333 (about three hours at 4 s slots), counted from slot 0 (a new moon). It is plain integer arithmetic on the slot number, so every node agrees; the log and the front end use it to mark time, and one rule depends on it: the circle of validators changes only at a new moon (see seats). The front end's "sky moon" toggle shows the real moon from the average month length (29.53 days), which can be off by a day or so and is never used by the chain, because wall-clock time is not agreed between nodes.
- **The front end** is dark only, and its moon is drawn by a WebGL shader (with a flat 2D fallback). In the default mode the server accepts only localhost `Host` and `Origin` headers and has no login: anyone who can reach the port can use the faucet and send as any devnet account. In `--public` mode it signs for nobody. Validators past the eighth share one neutral colour.
- **Seats and bonds** (`crates/chain/src/seats.rs`): a seat is one account's vote and costs a fixed bond (`SEAT_BOND` = 200 ESBT, locked, not spent). The circle changes only at a new moon: a new seat's first vote key must go live on one, and a seat that asks to leave stops voting at the next one. After that its bond stays locked for `UNBOND_DAYS` (3), the window in which evidence of misbehaviour can still take part of it (slashing is decided in `settings.rs` but not built). Days become moons through `SLOT_SECONDS` (a target of 4 s, never read by the chain at run time), so 3 days is 25 moons (`UNBOND_MOONS`). A devnet can use a shorter one so a leave can be watched: `coven gather --serve --unbond-moons 1` (0 = instant). The circle holds `MIN_SEATS` (4) to `MAX_SEATS` (100) seats; a seat that has stopped voting no longer counts against the cap, but its account cannot apply again until the bond is released. Nobody can leave a default 4-validator devnet until someone joins. Genesis validators get their bond minted at genesis. The bond is 200 ESBT on the testnet and 126,144,000 ESBT on mainnet (one year of the first reward, so the first year's yield is 100% and halves every two years; see below). Weaknesses: the chain enforces one vote per ACCOUNT, not per person; nothing on-chain says who anyone is, so one party can hold many accounts, each with its own seat and bond (in practice one bond, one vote). On the testnet the reward (250 ESBT per seat per slot) is far above the bond on purpose, so seats are cheap to try; mainnet's is in proportion.
- **Decided, not built:** slashing is 10% of the bond for signing two things in one slot, 100% if more than a third of the seats are caught in the same unbonding window, with 10% of what is taken paid to whoever sends the evidence and the rest burned; being down is never slashed, it just earns nothing. The numbers are in `settings.rs`; nothing reads them yet.
- **Two networks** (`network.rs`). The testnet is play money with a faucet. Mainnet has no faucet and a genesis with exactly 100,000,000 Sabbat (6 decimals) split 45% community, 25% treasury, 15% founders, 15% ecosystem (`MAINNET_ALLOCATION`). **Allocations are liquid at genesis: vesting is not built.** Transactions are signed for one network (the network id is in the signed bytes), so a testnet transaction is not valid on mainnet. Vote and rotation messages are NOT network-tagged yet: tag them before a real launch. `coven gather --network mainnet` is a rehearsal on one machine with public keys, not a live chain: the chain has no networking, so nobody can run a mainnet across machines yet.
- **Fees** (`fees.rs`): every transaction except `Leave` and key announcements pays in Sabbat: 0.001 base, plus 0.00001 per gas used, plus 0.00001 per byte of deployed code. A sender must hold the most a transaction could cost (gas LIMIT, not gas used) or it is refused before using its transaction number; the unused part is refunded. The whole fee goes to the validators, split by the same utility points as the reward, nothing burned. There is no fee market yet: the price is fixed.
- **Real wallets** (`coven wallet`): the key is a random seed in `$COVEN_HOME/wallets/NAME/seed.bin` (0600, **not encrypted, no recovery phrase yet**), the transaction is signed in the CLI, and the node only checks it (`POST /api/submit`, `Devnet::submit_raw`). You name the network (`--network`, testnet by default) and the node must agree, so a node cannot get you to sign for the other one. The front end also has a real **browser wallet**: an ML-DSA key made in the browser, stored encrypted (PBKDF2 600k + AES-GCM) in localStorage, unlocked into memory, locked after 30 idle minutes, and every signature shown in a confirm dialog first. Its code is the Snap's (`snap/src/coven.ts`, bundled by `npm run build:web` into `web/vendor/coven-core.js`), checked against the chain by shared test vectors. The node-signed devnet accounts are still there on a local node: never put value behind them.

- **Streams** (built-in spell, `crates/spells/src/streams.rs`): permanent `@names` (3–20 characters; shorter costs more gas: 500k/200k/80k/20k), editable profiles, posts up to 500 bytes with replies and likes. **Posts are permanent.**
- **Media** (built-in spell, `crates/spells/src/media.rs`; node store in `crates/coven/src/node/media.rs`): pictures, video and sound are shrunk in the browser (WebP; AV1/VP9 + Opus in WebM via WebCodecs and the vendored Mediabunny, MPL-2.0), paid for by CID (CIDv1 raw sha2-256; 25 gas per KiB, 32 MiB max) and uploaded beside the chain. With `--ipfs URL` files up to 1 MiB are pinned to an IPFS daemon and not kept by the node; `--ipfs-gateway` lets pages fall back to a public gateway. The IPFS client is tested against a stand-in for Kubo, not a real daemon. See `docs/devs/07-media-and-ipfs.md`.
- **Spaces** (built-in spell, `crates/spells/src/spaces.rs`): small websites (HTML + JS + CSS, up to 128 KB) served from the chain in a sandbox, with a live preview editor, templates, `window.coven` for reading the chain, paying (each payment confirmed by the visitor) and calling a linked Wasm spell. See `docs/devs/02-build-a-space.md`.
- **MetaMask** (`snap/`): MetaMask signs secp256k1, which a quantum computer breaks and which Coven refuses, so it cannot sign Coven transactions by itself. The Snap holds an ML-DSA key derived from your MetaMask recovery phrase and signs transfers you approve in MetaMask; the front end submits them. MetaMask does not show Coven balances in its own UI (that needs MetaMask's non-EVM account support, a draft proposal), so balances show on the Accounts page. Tested here: the Snap's code against the real chain (`crates/chain/tests/snap.rs`) and the front end against a stand-in MetaMask. **Not tested in a real MetaMask.** See `snap/README.md`.

- **Rewards by utility:** each final slot creates `reward per seat x seats that could vote` Esbat and splits it by points (vote 10, propose 20, +2 per transaction carried), plus the slot's fees. A validator that is absent earns nothing that slot. On mainnet the per-seat reward starts at 16 ESBT and halves every two years until it ends in year 10. Weakness: fees make farming transaction points cost something, but a proposer who sends itself transactions still gets some of its fee back (see `rewards.rs`). One validator is one vote (decided).
- **Devnet keys come from names** (`alice` always gets the same keys) so addresses are stable between runs. Those keys are public knowledge; never put value behind them.
- **Addresses are 20 bytes.** Finding a second key for an existing address takes about 2^80 steps with Grover's search, below the 128-bit target of the signature schemes. Set `ADDRESS_LEN` to 32 for the full margin before anything real depends on it (see `crates/chain/src/address.rs`).
- **`coven burn` does not announce keys on-chain yet.** The chain side exists and `coven gather` shows validators rotating through it, but the CLI key files and the devnet validators are separate.
- **The VM** (`coven-vm`) is wasmi with gas: one pool shared by Wasm instructions and storage. Floats, start functions and imports outside the nine `coven` functions are refused at load. Every call gets a fresh instance. Gas prices and limits are placeholders until benchmarked.
- **Building the Wasm guest** needs the `wasm32-unknown-unknown` target. Normally: `rustup target add wasm32-unknown-unknown`, then `cd guests/managed-token && cargo build --release --target wasm32-unknown-unknown`. Where rustup cannot download it (an offline or locked-down machine), Ubuntu packages the same thing: `apt install rustc-1.97 cargo-1.97 libstd-rust-1.97-dev-wasm32`, then in the guest folder `RUSTC=/usr/bin/rustc-1.97 cargo-1.97 build --release --target wasm32-unknown-unknown`, and point the tests at the result with `COVEN_GUEST_WASM=<path to managed_token_guest.wasm>`. `coven test` does the build for you when rustup has the target, then runs the parity tests (Wasm vs native, same results, events and state after every call). **Without the target those tests skip, and print a banner saying so.** Set `COVEN_REQUIRE_WASM=1` to make a skip a failure.

- **The Wasm guest compiles and runs.** It builds to wasm32 (about 27 KB), passes all four parity tests (same results, events and state as the native spell after every call), and `coven gather --wasm <file>` starts a devnet whose demo token runs from it (a transfer costs about 27,000 to 29,000 gas there). `crates/chain/tests/deploy.rs` checks that a devnet on the Wasm token and one on the native token end with the same balances. A Wasm spell can be put on the chain by a `Deploy` transaction (`Body::Deploy`, Wasm only); it pays a fee in Sabbat (base plus gas plus code size), and the front end has no upload button yet. Not built: spells calling spells, upgrades, and saving spells to disk.

- **Vote keys:** a custom instantiation of FIPS 205-style hash-based signatures with no official test vectors. It needs review by a cryptographer before it guards anything. The seal/burn CLI uses a file lock so two processes cannot sign the same slot, but a vote key copied to a second machine can still double-sign. Run each key in one place.
- **Shredding** a retired secret is best effort on SSDs and copy-on-write filesystems. The real protection is the chain no longer accepting the old public key.
- **FN-DSA (Falcon):** FIPS 206 is not final, so keys and signatures may not match the finished standard.
- **libcrux:** keep `libcrux-ml-dsa` at 0.0.9 or newer (earlier AVX2 code had RUSTSEC-2026-0126).
- **Verified cache:** assumes `CTX` never changes while a node runs. Bump `CTX` only with a restart.
- **Benchmarks:** wall-clock means on a shared 2-vCPU cloud box. Compare runs on the same machine, and rerun on yours.
