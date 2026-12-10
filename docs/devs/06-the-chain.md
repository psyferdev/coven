# How the chain works

*Slots, votes, seats, rewards, and the journal.*

## A slot

Every 4 seconds:

1. The **leader** for the slot (the circle takes turns) builds a block from up
   to 8 waiting transactions.
2. Every validator in the circle **votes** for it, each with a one-time vote
   key for that exact slot. A key cannot sign twice, so nobody can vote for
   two blocks.
3. With votes from **two thirds** of the circle, the block is **final** at
   once: there are no forks to wait out. The transactions run, fees are
   collected, and the slot's reward is paid.
4. A silent leader or too few votes means a skipped slot. Its transactions
   wait for the next.

## Vote keys

Identity keys are ML-DSA and stay cold. Vote keys are hash-based and
forward-secure: one signature per slot, burned as it goes, so a key stolen
today cannot sign for slots already past. Before a key runs out, its validator
announces the next one on the chain; it goes live a few slots later.

## Seats and the moon

A validator holds a **seat** by locking a bond in Esbat (200 ESBT on the
testnet). Seats change only at a **new moon** (every 2,664 slots), and the
circle keeps between 4 and 100 seats. One account, one seat, one vote,
however many machines it runs. A seat given up keeps its bond locked for 25
moons (about three days), then pays it back.

## Rewards

Each slot pays a reward per seat (250 ESBT on the testnet; 16 on the mainnet,
halving every two years) plus every fee. It is shared by **utility points**:
10 for a vote, 20 for proposing the block, 2 per transaction carried. A
validator that skips work earns less.

## Built-in spells

Every chain starts with two native spells at fixed addresses: **Spaces**
(pages, and visitors' shelves) and **Streams** (names, profiles, posts).

## The journal

A node with `--data` keeps the chain as a journal of inputs: each signed
transaction as its bytes, each slot with who voted. Replay rebuilds the same
state, and trusts the recorded votes rather than checking each signature
again, which is why the journal must only ever be written by its node.

## Where to read the code

`crates/chain/src/lib.rs` is the map: `chain.rs` (blocks and finality),
`seats.rs`, `rewards.rs`, `fees.rs`, `votekeys.rs`, `lunar.rs`, `journal.rs`,
`devnet.rs`.
