//! The node's state, and how it is turned into JSON for the front end.
//!
//! `Node` wraps the devnet with what a web page needs and a devnet does not
//! keep: a short history of slots, the pace, a pause switch, and a version
//! number that goes up whenever anything changes (the page watches it).
//!
//! Dev notes:
//! - **Everything the page shows comes from `snapshot`.** One JSON document,
//!   rebuilt on demand. The page never has to merge partial updates, so it
//!   cannot drift out of step with the chain. At devnet sizes (a few
//!   validators, 120 slots of history) it is a few tens of kilobytes.
//! - History is stored already rendered (one JSON string per slot), because a
//!   slot never changes once final.
//! - Names (`alice`, a wallet's name) are only a display layer. The chain
//!   knows addresses; `Log` turns them into names.

use super::explorer::{now_ms, Explorer};
use super::json::{array, quote, Obj};
use super::store::Store;
use crate::log::{Log, Style};
use coven_chain::{
    next_new_moon, Chain, Coin, Devnet, Input, Moon, Phase, SlotReport, SlotResult, COIN_NAME,
    COIN_SYMBOL, FAUCET_COOLDOWN_SLOTS, FAUCET_ESBT, FAUCET_SBBT, FEE_BASE, FEE_PER_DEPLOY_BYTE,
    FEE_PER_GAS, MAIN_COIN_NAME, MAIN_COIN_SYMBOL, MAX_SEATS, MAX_TXS_PER_BLOCK, MAX_WALLETS,
    MIN_ACTIVATION_DELAY, MIN_SEATS, POINTS_PER_TX, POINTS_PROPOSE, POINTS_VOTE, SBBT_DECIMALS,
    SBBT_UNIT, SLOTS_PER_MOON, SLOTS_PER_PHASE, SLOTS_PER_YEAR, SLOT_SECONDS,
};
use coven_spells::Address;
use std::collections::VecDeque;

// ── Settings ────────────────────────────────────────────────────────────
/// Slots kept in memory, and the most the page can ask for.
/// Public nodes: minutes between faucet taps from one visitor.
const FAUCET_IP_MINUTES: u64 = 30;
const HISTORY: usize = 300;
/// Slots sent in each snapshot (enough for a chart, small enough to be quick).
const SNAPSHOT_SLOTS: usize = 120;
/// Upcoming events listed on the moon page.
const UPCOMING: usize = 12;
/// How many of the moon's next turns are among them.
const MOON_TURNS_LISTED: usize = 3;

pub struct Node {
    pub net: Devnet,
    /// The terminal log (coloured on a terminal).
    terminal: Log,
    /// Plain text for the page.
    web: Log,
    history: VecDeque<String>,
    /// What the explorer pages read (see `explorer.rs`).
    pub(super) explorer: Explorer,
    pub paused: bool,
    pub pace_ms: u64,
    /// Goes up on every change. The page re-reads the snapshot when it moves.
    pub version: u64,
    pub(super) played: u64,
    pub(super) finalized: u64,
    pub(super) skipped: u64,
    /// Slots the node plays by itself before it stops (`None` = forever).
    limit: Option<u64>,
    /// Terminal log text not printed yet. Printing happens outside the lock.
    outbox: Vec<String>,
    /// Where the chain is kept between runs (`--data`), if anywhere.
    pub(super) store: Option<Store>,
    /// Spaces being written, shown in the editor's preview (see `spaces.rs`).
    pub(super) previews: std::collections::HashMap<String, super::spaces::Preview>,
    /// Public nodes: when each visitor last used the faucet.
    faucet_visits: std::collections::HashMap<std::net::IpAddr, std::time::Instant>,
}

impl Node {
    pub fn new(net: Devnet, quiet: bool, pace_ms: u64, limit: Option<u64>) -> Self {
        let network = net.network();
        let mut terminal = Log::new(Style::detect(), quiet).for_network(network);
        let mut web = Log::new(Style::plain(), false).for_network(network);
        for (name, address) in net.accounts() {
            terminal.name(address, &name);
            web.name(address, &name);
        }
        Self {
            net,
            terminal,
            web,
            history: VecDeque::new(),
            explorer: Explorer::default(),
            paused: false,
            pace_ms,
            version: 1,
            played: 0,
            finalized: 0,
            skipped: 0,
            limit,
            outbox: Vec::new(),
            store: None,
            faucet_visits: std::collections::HashMap::new(),
            previews: std::collections::HashMap::new(),
        }
    }

    /// A public node's faucet: one tap per visitor per `FAUCET_IP_MINUTES`.
    /// A request with no known sender is refused rather than let through.
    /// Returns the visitor, to `faucet_used` once the tap went through.
    pub(super) fn faucet_gate(
        &mut self,
        client: Option<std::net::IpAddr>,
    ) -> Result<std::net::IpAddr, String> {
        let who = client.ok_or("the faucet cannot tell who is asking")?;
        let wait = std::time::Duration::from_secs(FAUCET_IP_MINUTES * 60);
        let now = std::time::Instant::now();
        self.faucet_visits
            .retain(|_, at| now.duration_since(*at) < wait);
        if let Some(at) = self.faucet_visits.get(&who) {
            let left = wait
                .saturating_sub(now.duration_since(*at))
                .as_secs()
                .div_ceil(60);
            return Err(format!(
                "the faucet already gave to you; try again in {left} min"
            ));
        }
        Ok(who)
    }

    pub(super) fn faucet_used(&mut self, who: std::net::IpAddr) {
        self.faucet_visits.insert(who, std::time::Instant::now());
    }

    /// Whether the node should keep playing slots by itself.
    pub fn should_play(&self) -> bool {
        !self.paused && self.limit.is_none_or(|limit| self.played < limit)
    }

    /// Plays one slot. Its terminal log text waits in the outbox.
    pub fn step(&mut self) {
        let report = self.net.step();
        self.absorb(&report, now_ms());
        let text = self.terminal.slot(&report);
        self.outbox.push(text);
    }

    /// Plays a journal again (see `store.rs`). Returns how many slots it
    /// replayed. Nothing is printed per slot; the explorer and the history
    /// fill up as if the slots had just been played, with their old times.
    pub fn replay(&mut self, inputs: &[Input]) -> Result<u64, String> {
        let mut slots = 0;
        for (line, input) in inputs.iter().enumerate() {
            let report = self.net.replay(input).map_err(|e| {
                format!(
                    "the journal does not fit the chain at input {} ({}): {e}",
                    line + 1,
                    input.to_line().chars().take(60).collect::<String>()
                )
            })?;
            if let (Some(report), Input::Step { seen_ms, .. }) = (report, input) {
                self.absorb(&report, *seen_ms);
                slots += 1;
            }
        }
        // Accounts made during the replay get their names in the logs.
        let named: Vec<(String, Address)> = self
            .net
            .accounts()
            .into_iter()
            .chain(self.net.wallets())
            .collect();
        for (name, address) in named {
            self.name(address, &name);
        }
        Ok(slots)
    }

    /// Writes what happened since the last call to the journal, if there is
    /// one. `sync` waits for the disk (done once per slot).
    pub fn persist(&mut self, sync: bool) -> Result<(), String> {
        let inputs = self.net.take_inputs();
        match &mut self.store {
            Some(store) if !inputs.is_empty() || sync => store.append(&inputs, sync),
            _ => Ok(()),
        }
    }

    /// Counts a played slot and keeps it for the pages.
    fn absorb(&mut self, report: &SlotReport, seen_ms: u64) {
        self.explorer.record(report, seen_ms);
        self.played += 1;
        match &report.result {
            SlotResult::Finalized(_) => self.finalized += 1,
            SlotResult::Skipped { .. } => self.skipped += 1,
        }
        let record = self.slot_json(report);
        if self.history.len() == HISTORY {
            self.history.pop_front();
        }
        self.history.push_back(record);
        self.version += 1;
    }

    /// Takes the terminal text waiting to be printed.
    pub fn take_outbox(&mut self) -> Vec<String> {
        std::mem::take(&mut self.outbox)
    }

    /// The name the node was told for an address, if any.
    pub fn name_of(&self, address: Address) -> Option<String> {
        self.web.name_of(address)
    }

    /// Introduces a new account name to both logs.
    pub fn name(&mut self, address: Address, name: &str) {
        self.terminal.name(address, name);
        self.web.name(address, name);
    }

    /// Something changed that is not a slot (a wallet, a queued transaction).
    pub fn touch(&mut self) {
        self.version += 1;
    }

    pub fn banner(&self, config: &coven_chain::Config) -> String {
        self.terminal.banner(config, &self.net.accounts())
    }

    // ── One slot as JSON ────────────────────────────────────────────────
    fn slot_json(&self, report: &SlotReport) -> String {
        let moon = Moon::at(report.slot);
        let names = |list: &[Address]| array(list.iter().map(|a| quote(&self.web.who(*a))));
        let base = Obj::new()
            .num("slot", report.slot)
            .num("phase", moon.phase as u64)
            .num("validators", report.validators as u64)
            .raw("activated", &names(&report.activated));
        match &report.result {
            SlotResult::Finalized(done) => {
                let txs = array(done.txs.iter().map(|tx| {
                    let (worked, text) = self.web.tx_text(tx);
                    let kind = match tx.kind {
                        coven_chain::TxKind::Transfer { .. } => "transfer",
                        coven_chain::TxKind::Call { .. } => "call",
                        coven_chain::TxKind::Announce => "announce",
                        coven_chain::TxKind::Leave => "leave",
                        coven_chain::TxKind::Deploy { .. } => "deploy",
                    };
                    Obj::new()
                        .str(
                            "sender",
                            &tx.sender.map_or(String::new(), |a| self.web.who(a)),
                        )
                        .str("kind", kind)
                        .big("fee", tx.fee)
                        .flag("ok", worked)
                        .str("text", &text)
                        .finish()
                }));
                let rewards = array(done.rewards.iter().map(|reward| {
                    Obj::new()
                        .str("who", &self.web.who(reward.who))
                        .num("points", reward.points)
                        .big("amount", reward.amount)
                        .big("fees", reward.fees)
                        .finish()
                }));
                let released = array(done.released.iter().map(|bond| {
                    Obj::new()
                        .str("who", &self.web.who(bond.who))
                        .big("amount", bond.amount)
                        .finish()
                }));
                base.str("result", "final")
                    .str("proposer", &self.web.who(done.proposer))
                    .num("voters", done.voters.len() as u64)
                    .raw("absent", &names(&done.absent))
                    .num("bad_votes", done.bad_votes as u64)
                    .num("gas", done.gas_used)
                    .big("fees", done.fees)
                    .raw("txs", &txs)
                    .raw("rewards", &rewards)
                    .raw("released", &released)
                    .finish()
            }
            SlotResult::Skipped { leader, reason } => base
                .str("result", "skip")
                .str("leader", &leader.map_or(String::new(), |a| self.web.who(a)))
                .str("reason", &reason.to_string())
                .finish(),
        }
    }

    // ── The whole picture ───────────────────────────────────────────────
    pub fn snapshot(&self) -> String {
        let chain = self.net.chain();
        let now = chain.next_slot();
        let skip = self.history.len().saturating_sub(SNAPSHOT_SLOTS);
        let slots = array(self.history.iter().skip(skip).cloned());

        let validators = array(
            self.net
                .accounts()
                .iter()
                .map(|(name, address)| self.validator_json(chain, name, *address, now)),
        );
        let wallets = array(self.net.wallets().iter().map(|(name, address)| {
            // The chain's own wallets (the faucet, the rehearsal's allocation
            // pools) are shown, but nobody can send from them by hand.
            let kind = if self.net.is_system(name) {
                "chain"
            } else {
                "wallet"
            };
            let account = self.account_json(chain, name, *address, kind);
            match self.net.faucet_ready_at(*address) {
                Some(slot) => account.num("faucet_ready_at", slot),
                None => account,
            }
            .finish()
        }));

        Obj::new()
            .num("version", self.version)
            .flag("running", self.should_play())
            .flag("paused", self.paused)
            .num("pace_ms", self.pace_ms)
            .num("slot", now)
            .str("network", self.net.network().name())
            .flag("public", super::http::access().public)
            .str(
                "ipfs_gateway",
                super::http::access().ipfs_gateway.as_deref().unwrap_or(""),
            )
            .raw("coin", &self.coin_json())
            .raw("main_coin", &self.main_coin_json())
            .raw("stats", &self.stats_json())
            .raw("params", &params_json(chain, now))
            .raw("seats", &self.seats_json(chain, now))
            .raw("chain", &self.chain_json(chain))
            .str(
                "next_leader",
                &chain.leader(now).map_or(String::new(), |a| self.web.who(a)),
            )
            .raw("moon", &moon_json(now))
            .raw("upcoming", &self.upcoming_json(chain, now))
            .raw("validators", &validators)
            .raw("wallets", &wallets)
            .raw("slots", &slots)
            .finish()
    }

    fn coin_json(&self) -> String {
        Obj::new()
            .str("name", COIN_NAME)
            .str("symbol", COIN_SYMBOL)
            .finish()
    }

    /// Sabbat: the fee, governance and store-of-value coin.
    fn main_coin_json(&self) -> String {
        Obj::new()
            .str("name", MAIN_COIN_NAME)
            .str("symbol", MAIN_COIN_SYMBOL)
            .num("decimals", u64::from(SBBT_DECIMALS))
            .num("unit", SBBT_UNIT as u64)
            .finish()
    }

    fn chain_json(&self, chain: &Chain) -> String {
        let head: String = chain.head().iter().map(|b| format!("{b:02x}")).collect();
        let spells = array(chain.spells.list().iter().map(|(address, code, entries)| {
            let hash: String = code.iter().take(8).map(|b| format!("{b:02x}")).collect();
            Obj::new()
                .str("name", &self.web.who(*address))
                .str("address", &address.to_string())
                .str("code", &hash)
                .str(
                    "runs",
                    if chain.spells.is_wasm(*address) {
                        "wasm"
                    } else {
                        "native"
                    },
                )
                .num("entries", *entries as u64)
                .finish()
        }));
        Obj::new()
            .str("head", &head)
            .num("played", self.played)
            .num("finalized", self.finalized)
            .num("skipped", self.skipped)
            .big("issued", chain.ledger.issued())
            .big("sabbat_issued", chain.ledger.issued_of(Coin::Sabbat))
            .big("bonded", chain.seats.bonded())
            .num("mempool", self.net.mempool_len() as u64)
            .raw("spells", &spells)
            .finish()
    }

    fn account_json(&self, chain: &Chain, name: &str, address: Address, kind: &str) -> Obj {
        Obj::new()
            .str("name", name)
            .str("kind", kind)
            .str("address", &address.to_string())
            .big("coins", chain.ledger.balance(address))
            .big("sabbat", chain.ledger.balance_of(Coin::Sabbat, address))
            .num("nonce", chain.ledger.nonce(address))
    }

    fn validator_json(&self, chain: &Chain, name: &str, address: Address, now: u64) -> String {
        let utility = chain.utility().get(&address).cloned().unwrap_or_default();
        let (first, capacity) = self.net.key_span(name).unwrap_or((0, 0));
        let ends = first + u64::from(capacity);
        let key = Obj::new()
            .num("first_slot", first)
            .num("capacity", u64::from(capacity))
            .num("ends", ends)
            .num("left", ends.saturating_sub(now))
            .finish();
        let pending = chain
            .votekeys
            .pending(now)
            .into_iter()
            .find(|(who, _)| *who == address)
            .map(|(_, first_slot)| first_slot);
        let account = self.account_json(chain, name, address, "validator");
        let account = match pending {
            Some(slot) => account.num("next_key_slot", slot),
            None => account,
        };
        let seat = chain.seats.get(address);
        let status = match seat {
            None => "left",
            Some(seat) if seat.leaves_at.is_some() => "leaving",
            Some(_) => "seated",
        };
        let account = account
            .str("status", status)
            .big("bond", seat.map_or(0, |seat| seat.bond));
        let account = match seat.and_then(|seat| seat.leaves_at) {
            Some(slot) => account.num("leaves_at", slot),
            None => account,
        };
        let account = match chain.seats.release_at(address) {
            Some(slot) => account.num("release_at", slot),
            None => account,
        };
        account
            .flag("flaky", self.net.is_flaky(name))
            .flag("active", chain.validators(now).contains(&address))
            .flag("rotating", self.net.rotation_pending(name))
            .num("votes", utility.votes)
            .num("proposals", utility.proposals)
            .num("txs_served", utility.txs_served)
            .num("missed_votes", utility.missed_votes)
            .num("missed_turns", utility.missed_turns)
            .num("points", utility.points)
            .big("earned", utility.earned)
            .big("earned_fees", utility.earned_fees)
            .raw("key", &key)
            .finish()
    }

    /// The circle: how many seats, what one costs, and when the next change can
    /// happen (only at a new moon).
    fn seats_json(&self, chain: &Chain, now: u64) -> String {
        let waiting = array(self.net.applicants().iter().map(|(name, address, first)| {
            Obj::new()
                .str("name", name)
                .str("address", &address.to_string())
                .num("first_slot", *first)
                .finish()
        }));
        Obj::new()
            .big("bond", chain.params().seat_bond)
            .num("held", chain.seats.len() as u64)
            .num("staying", chain.seats.staying() as u64)
            .num("min", MIN_SEATS as u64)
            .num("max", MAX_SEATS as u64)
            .num("unbond_moons", chain.seats.unbond_moons())
            .num("slot_seconds", SLOT_SECONDS)
            .num("voting", chain.seats.voting_at(now) as u64)
            .big("bonded", chain.seats.bonded())
            .num("next_change", next_new_moon(now))
            .raw("waiting", &waiting)
            .finish()
    }

    /// What is coming up, each with the moon it lands on.
    fn upcoming_json(&self, chain: &Chain, now: u64) -> String {
        // (slot, what, who)
        let mut events: Vec<(u64, &str, String)> = Vec::new();
        let here = Moon::at(now);
        // Only the next few turns of the moon, so they do not crowd out key events.
        let mut turns: Vec<(u64, Phase)> = Phase::ALL
            .iter()
            .map(|phase| (here.slots_until(*phase), *phase))
            .filter(|(wait, _)| *wait > 0)
            .collect();
        turns.sort_by_key(|turn| turn.0);
        for (wait, phase) in turns.into_iter().take(MOON_TURNS_LISTED) {
            events.push((now + wait, "the moon turns", phase.name().to_string()));
        }
        for (address, first_slot) in chain.votekeys.pending(now) {
            events.push((
                first_slot,
                "a new vote key goes live",
                self.web.who(address),
            ));
        }
        for (address, seat) in chain.seats.iter() {
            if let Some(slot) = seat.leaves_at.filter(|slot| *slot > now) {
                events.push((slot, "a seat closes", self.web.who(address)));
            }
        }
        for (name, _, first_slot) in self.net.applicants() {
            events.push((first_slot, "a seat opens", name));
        }
        for (name, _) in self.net.accounts() {
            if let Some((first, capacity)) = self.net.key_span(&name) {
                let ends = first + u64::from(capacity);
                if ends > now {
                    events.push((ends, "a vote key runs out", name));
                }
            }
        }
        events.sort_by_key(|event| event.0);
        array(events.into_iter().take(UPCOMING).map(|(slot, what, who)| {
            let moon = Moon::at(slot);
            Obj::new()
                .num("slot", slot)
                .num("in", slot - now)
                .num("phase", moon.phase as u64)
                .num("moon", moon.number)
                .str("what", what)
                .str("who", &who)
                .finish()
        }))
    }
}

fn moon_json(now: u64) -> String {
    let moon = Moon::at(now);
    Obj::new()
        .num("slot", now)
        .num("number", moon.number)
        .num("age", moon.age)
        .num("per_moon", SLOTS_PER_MOON)
        .num("per_phase", SLOTS_PER_PHASE)
        .num("phase", moon.phase as u64)
        .str("name", moon.phase.name())
        .str("glyph", moon.phase.glyph())
        .num("until_full", moon.slots_until(Phase::Full))
        .num("until_new", moon.slots_until(Phase::New))
        .raw(
            "phases",
            &array(Phase::ALL.iter().map(|phase| {
                Obj::new()
                    .str("name", phase.name())
                    .str("glyph", phase.glyph())
                    .finish()
            })),
        )
        .finish()
}

/// The chain's rules, so the page can explain them without hard-coding numbers.
fn params_json(chain: &Chain, now: u64) -> String {
    let validators = chain.validators(now).len();
    let rules = chain.params();
    Obj::new()
        .big("reward_per_seat", rules.reward_per_seat_at(now))
        .big("reward_per_slot", rules.reward_pool(now, validators))
        .num("halving_slots", rules.halving_slots)
        .num("slots_per_year", SLOTS_PER_YEAR)
        .num("points_vote", POINTS_VOTE)
        .num("points_propose", POINTS_PROPOSE)
        .num("points_per_tx", POINTS_PER_TX)
        .num("max_txs_per_block", MAX_TXS_PER_BLOCK as u64)
        .num("quorum", Chain::quorum(validators) as u64)
        .num("min_activation_delay", MIN_ACTIVATION_DELAY)
        .num("max_wallets", MAX_WALLETS as u64)
        .big("fee_base", FEE_BASE)
        .big("fee_per_gas", FEE_PER_GAS)
        .big("fee_per_deploy_byte", FEE_PER_DEPLOY_BYTE)
        .flag("faucet", rules.network.has_faucet())
        .big("faucet_coins", FAUCET_ESBT)
        .big("faucet_sabbat", FAUCET_SBBT)
        .num("faucet_cooldown", FAUCET_COOLDOWN_SLOTS)
        .finish()
}
