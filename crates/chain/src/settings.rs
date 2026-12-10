//! Every chain rule you might want to tune, in one place.
//!
//! Dev notes:
//! - These are consensus rules: every node must use the same numbers, so
//!   change them on purpose and for everyone at once.
//! - Devnet-only settings (how many validators, how big a demo key is) live at
//!   the top of `devnet.rs` instead.

// ── Vote-key rotation ───────────────────────────────────────────────────
/// A new vote key may only go live this many slots after the block that
/// announces it. The gap gives everyone time to learn the new key, and lets a
/// validator keep signing with the old one until the switch.
pub const MIN_ACTIVATION_DELAY: u64 = 6;

/// How many keys per account the chain remembers. The newest is the one in
/// use (or about to be); older ones are kept so late votes near a switch can
/// still be checked. Smaller means less state; the chain wants it small.
pub const MAX_KEYS_KEPT: usize = 4;

// ── Finality ────────────────────────────────────────────────────────────
/// A block is final when MORE than this fraction of validators vote for it.
/// Two thirds is the classic Byzantine threshold: with it, two conflicting
/// blocks can never both be final unless over a third of validators cheat.
///
/// **One account, one vote** (decided), however many nodes it runs. Votes are
/// counted by account, never by money. When staking arrives, stake is a bond
/// that can be slashed, and it buys a seat; it does not buy extra weight. Keep
/// it that way: weighting by stake would let the richest validators decide
/// finality.
pub const QUORUM_NUM: usize = 2;
pub const QUORUM_DEN: usize = 3;

// ── Blocks ──────────────────────────────────────────────────────────────
/// Most transactions one block may carry (each is a signature to check).
pub const MAX_TXS_PER_BLOCK: usize = 64;
/// Most gas one transaction may ask for: room for a call tree of spells.
pub const MAX_TX_GAS: u64 = 5_000_000;
/// Most gas all of a block's transactions may ask for together. Counted by
/// what they ask for (their gas limits), so a block's size is known before
/// anything runs.
pub const BLOCK_GAS_LIMIT: u64 = 20_000_000;

// ── Seats ───────────────────────────────────────────────────────────────
/// TESTNET: Esbat each seat locks while it holds its place. Every seat locks
/// the same amount, which is what keeps one validator one vote fair: nobody can
/// buy a heavier vote, only more seats. Devnet-sized on purpose: one faucet
/// tap pays for a seat. Mainnet's bond is `MAINNET_SEAT_BOND`; the chain reads
/// the one for its network from `Params` (`network.rs`).
pub const SEAT_BOND: u128 = 200;
/// Most seats that can vote at once. A seat stops counting from the slot it
/// stops voting, even while its bond is still unbonding.
pub const MAX_SEATS: usize = 100;
/// Fewest seats that must stay. A seat may not leave if that would drop the
/// circle below this; 4 is the smallest circle that survives one silent
/// validator (more than two thirds of 4 is 3).
pub const MIN_SEATS: usize = 4;
/// How long a bond stays locked after its seat stops voting, in days. This is
/// the window in which evidence of misbehaviour can still take part of it
/// (slashing is decided but not built; see below).
pub const UNBOND_DAYS: u64 = 3;
/// The slot time the chain aims for, in seconds. The chain never reads a
/// clock, so this does nothing at run time: it only turns days into slots
/// (`UNBOND_MOONS`) and into the times the front end shows. Change it if you
/// change how fast slots should come.
pub const SLOT_SECONDS: u64 = 4;
/// `UNBOND_DAYS` as whole moons, rounded up: 3 days at 4 s slots is 25
/// moons of 2,664 slots (a little over 3 days). A devnet can use a shorter one (`Config::unbond_moons`,
/// `coven gather --unbond-moons`) so a leave can be watched; `0` releases the
/// bond with the last block the seat voted in.
pub const UNBOND_MOONS: u64 = (UNBOND_DAYS * 86_400).div_ceil(SLOT_SECONDS * SLOTS_PER_MOON);

// ── Decided, not built: slashing ────────────────────────────────────────
// Nothing reads these yet. They are here so the numbers live in one place
// and can be argued with before the code exists. See `seats.rs`.
/// Percent of a seat's bond taken when it signs two different things for the
/// same slot. A vote key cannot do this by itself (it signs once per slot), so
/// it takes a copied key or a bug: a mistake should hurt, not ruin.
pub const SLASH_DOUBLE_SIGN_PERCENT: u64 = 10;
/// Percent taken instead when more than a third of the seats are caught in the
/// same unbonding window. That many together is an attack, not an accident,
/// and it is the only way to break finality, so it costs the whole bond.
pub const SLASH_CORRELATED_PERCENT: u64 = 100;
/// Percent of a slashed amount paid to whoever sends the evidence; the rest is
/// burned. Being down earns nothing but is never slashed.
pub const SLASH_FINDER_PERCENT: u64 = 10;

// ── Fees (both networks) ────────────────────────────────────────────────
// Fees are paid in Sabbat, in its smallest unit (`SBBT_UNIT` of them make one
// whole coin). A transaction pays `FEE_BASE`, plus `FEE_PER_GAS` for each unit
// of gas it used, plus (for a deploy) `FEE_PER_DEPLOY_BYTE` for each byte of
// code it leaves on the chain. See `fees.rs` for the rule and the reasoning.
/// What every fee-paying transaction pays, however small it is: 0.001 SBBT.
/// This is the floor, and what makes spam cost something.
pub const FEE_BASE: u128 = 1_000;
/// Per unit of gas used: 10 units, so 10,000 gas costs 0.1 SBBT.
pub const FEE_PER_GAS: u128 = 10;
/// Per byte of code a deploy stores. Equal to the price of a unit of gas, so
/// one rule to remember: a byte stored costs as much as a step run.
pub const FEE_PER_DEPLOY_BYTE: u128 = 10;
/// Percent of each fee shared among the validators, split by the same utility
/// points as the reward. 100 means nothing burns, and that is the only value
/// the code supports (burning is not built); the compile-time check keeps the
/// number honest.
pub const FEE_SHARED_PERCENT: u64 = 100;
const _: () = assert!(FEE_SHARED_PERCENT == 100);

// ── The reward coin ─────────────────────────────────────────────────────
/// What the coin that pays validators is called. Display only: the chain
/// never reads these, so renaming is safe at any time.
pub const COIN_NAME: &str = "Esbat";
pub const COIN_SYMBOL: &str = "ESBT";

// ── The main coin ───────────────────────────────────────────────────────
/// The main native coin: pays fees, carries governance, stores value. A sabbat
/// is a yearly festival, the rare counterpart to the esbat (the monthly moon
/// gathering) that names the reward coin. The ticker had no exact match in a
/// search, but it is NOT cleared: a search miss is not a trademark or listing
/// check, and SBBTC and sBTC are close. Display only, like the Esbat names.
pub const MAIN_COIN_NAME: &str = "Sabbat";
pub const MAIN_COIN_SYMBOL: &str = "SBBT";
/// Sabbat has 6 decimals: `SBBT_UNIT` smallest units make one coin. The chain
/// only ever counts smallest units; the front end and logs do the dividing.
pub const SBBT_DECIMALS: u32 = 6;
pub const SBBT_UNIT: u128 = 1_000_000;

// ── Mainnet ─────────────────────────────────────────────────────────────
// Everything above is shared by both networks unless it says TESTNET. These
// are the numbers only mainnet uses. The whole story, and why these numbers,
// is in the tokenomics doc (`claude/tokenomics.md` in the project).
/// Sabbat on mainnet: exactly this many smallest units are created at genesis
/// and never again. 100,000,000 whole coins. (Testnet Sabbat is play money
/// and has no fixed total.)
pub const MAINNET_SBBT_SUPPLY: u128 = 100_000_000 * SBBT_UNIT;
/// How the 100,000,000 is split at genesis, in percent, by name. The names are
/// labels in the genesis file (`genesis.rs`); the chain only checks the total.
pub const MAINNET_ALLOCATION: [(&str, u128); 4] = [
    ("community", 45),
    ("treasury", 25),
    ("founders", 15),
    ("ecosystem", 15),
];
const _: () = {
    let mut total = 0;
    let mut i = 0;
    while i < MAINNET_ALLOCATION.len() {
        total += MAINNET_ALLOCATION[i].1;
        i += 1;
    }
    assert!(total == 100);
};
/// Slots in a year at the target slot time (`SLOT_SECONDS`): 7,884,000.
pub const SLOTS_PER_YEAR: u64 = 365 * 86_400 / SLOT_SECONDS;
/// Esbat a mainnet seat earns per slot in year one, before any halving. Every
/// seat earns the same pool share (split by utility), so total creation grows
/// with the number of seats and a seat's pay does not depend on how crowded the
/// circle is.
pub const MAINNET_REWARD_PER_SEAT: u128 = 16;
/// The reward halves every two years and is zero from year ten (16 > 8 > 4 > 2
/// > 1 > 0). After that, validators live on fees.
pub const MAINNET_HALVING_SLOTS: u64 = 2 * SLOTS_PER_YEAR;
/// The mainnet bond is one year of first-year pay: 126,144,000 ESBT. That sets
/// the first-year yield on a bond at 100%, falling by half every two years.
/// Why so high: Esbat is a bootstrap coin, only useful for bonding, and early
/// seats carry the risk of an unproven chain. It falls to nothing on schedule.
pub const MAINNET_SEAT_BOND: u128 = MAINNET_REWARD_PER_SEAT * SLOTS_PER_YEAR as u128;

// ── The moon ───────────────────────────────────────────────────────────
/// Slots in one phase of the moon. There are eight phases in a moon.
pub const SLOTS_PER_PHASE: u64 = 333;
/// Slots in one moon, a full turn from new moon to new moon: eight phases of
/// `SLOTS_PER_PHASE`, so 2,664 (about 3 hours at 4 s slots). The circle of
/// validators changes only on a new moon, so this is also how long a new seat
/// may wait to start (up to one moon), and how long a leaving seat keeps
/// voting (see `seats.rs`). A vote key (height 10 at most, 1,024 slots) is
/// shorter than a moon, so a seat rotates keys several times inside one;
/// nothing breaks if you change either one.
pub const SLOTS_PER_MOON: u64 = 8 * SLOTS_PER_PHASE;

// ── Rewards (utility) ───────────────────────────────────────────────────
/// TESTNET: new ESBT created for every finalized slot, for each seat that could
/// vote, shared by the validators in proportion to the utility points they
/// earned that slot (see `rewards.rs`). With the devnet's four seats that is
/// 1,000 a slot. Testnet never halves.
pub const REWARD_PER_SEAT: u128 = 250;
/// Points for a vote that counted towards finality.
pub const POINTS_VOTE: u64 = 10;
/// Points for proposing a block that became final.
pub const POINTS_PROPOSE: u64 = 20;
/// Extra points to the proposer for each transaction that ran successfully.
pub const POINTS_PER_TX: u64 = 2;

// ── Domain strings (never reuse one for two jobs) ───────────────────────
pub(crate) const ADDRESS_DOMAIN: &str = "coven/address/v0";
pub(crate) const SPELL_DOMAIN: &str = "coven/spell/v0";
pub(crate) const CODE_DOMAIN: &str = "coven/code/v0";
pub(crate) const BLOCK_DOMAIN: &str = "coven/block/v0";
/// A transaction's id: a hash of its encoded bytes (see `Tx::id`).
pub(crate) const TX_ID_DOMAIN: &str = "coven/tx-id/v0";
/// v1: a vote now names its voter (v0 did not), see `block::vote_message`.
pub(crate) const VOTE_DOMAIN: &[u8] = b"coven/vote/v1";
pub(crate) const TX_DOMAIN: &[u8] = b"coven/tx/v0";
pub(crate) const ANNOUNCE_DOMAIN: &[u8] = b"coven/rotate/v0";
