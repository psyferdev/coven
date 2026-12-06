//! Genesis: how a chain begins. Who the founding validators are, and who holds
//! what before the first block.
//!
//! A genesis is plain data, so everyone who starts a chain can check they
//! started the same one: `Genesis::id` is a hash of all of it, and it becomes
//! the first block's parent (`Chain::head`), so a block only fits the chain
//! that began with exactly this genesis.
//!
//! The file form, one fact per line (`#` starts a comment):
//!
//! ```text
//! network mainnet
//! founder   <hex of a first-key announcement, see `coven validator new`>
//! sabbat    0x<address> 45000000 community
//! esbat     0x<address> 100 anything-after-the-amount-is-a-label
//! ```
//!
//! Dev notes:
//! - **The founders' bonds are not listed.** Every founder gets one seat and
//!   its bond (`Params::seat_bond`, in Esbat) created at genesis, as before.
//!   `esbat` lines are for extra Esbat beyond that.
//! - **Sabbat is only ever created here.** On mainnet the total must be
//!   EXACTLY `MAINNET_SBBT_SUPPLY` (100,000,000 whole coins), and the genesis
//!   is refused otherwise (`Chain::from_genesis`). That check is what makes
//!   "100,000,000 total" a rule of the chain and not a promise.
//! - **Labels are for people.** The chain stores balances, not labels; they
//!   exist so a reader of the file can see the community, treasury, founder
//!   and ecosystem shares and add them up.
//! - **Vesting is not built.** Every allocation is spendable from the first
//!   block. A real mainnet should lock the founder, treasury and ecosystem
//!   shares in a vesting spell and put that spell's address here; until that
//!   exists, a founder could sell the lot on day one.
//! - Amounts are whole coins; Sabbat accepts up to 6 decimals (its smallest
//!   unit), Esbat none.

use crate::announce;
use crate::codec::Put;
use crate::error::{Error, Result};
use crate::hash::{shake, Hash};
use crate::ledger::Coin;
use crate::network::Network;
use crate::settings::SBBT_DECIMALS;
use coven_spells::Address;

const GENESIS_DOMAIN: &str = "coven/genesis/v0";

/// Coins created at genesis for one account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Allocation {
    /// A name for the reader: `community`, `treasury`, ...
    pub label: String,
    pub coin: Coin,
    pub who: Address,
    /// In the coin's smallest unit.
    pub amount: u128,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Genesis {
    pub network: Network,
    /// Each founding validator's first-key announcement (live at slot 0).
    pub founders: Vec<Vec<u8>>,
    pub allocations: Vec<Allocation>,
}

impl Genesis {
    pub fn new(network: Network) -> Self {
        Self {
            network,
            founders: Vec::new(),
            allocations: Vec::new(),
        }
    }

    /// A hash of the whole genesis, in the order it is written. Founders who
    /// compare this number know they began the same chain.
    pub fn id(&self) -> Hash {
        let mut put = Put::new().byte(self.network.id());
        for founder in &self.founders {
            put = put.byte(0).bytes(founder);
        }
        for a in &self.allocations {
            put = put
                .byte(1)
                .byte(a.coin.id())
                .address(a.who)
                .u128(a.amount)
                .bytes(a.label.as_bytes());
        }
        shake::<32>(GENESIS_DOMAIN, &[&put.finish()])
    }

    /// Total of `coin` this genesis creates through `allocations` (not
    /// counting founders' bonds).
    pub fn allocated(&self, coin: Coin) -> u128 {
        self.allocations
            .iter()
            .filter(|a| a.coin == coin)
            .map(|a| a.amount)
            .sum()
    }

    /// The accounts of the founders, in the order given.
    pub fn founder_accounts(&self) -> Result<Vec<Address>> {
        self.founders
            .iter()
            .map(|bytes| announce::verify(bytes).map(|v| v.account))
            .collect()
    }

    /// Reads the file form described at the top of this file.
    pub fn parse(text: &str) -> Result<Self> {
        let bad = |line: usize, why: &str| Error::BadGenesis(format!("line {line}: {why}"));
        let mut network = None;
        let mut genesis = Self::new(Network::Testnet);
        for (index, raw) in text.lines().enumerate() {
            let line = index + 1;
            let content = raw.split('#').next().unwrap_or("").trim();
            if content.is_empty() {
                continue;
            }
            let (word, rest) = content
                .split_once(char::is_whitespace)
                .map_or((content, ""), |(w, r)| (w, r.trim()));
            match word {
                "network" => {
                    if network.is_some() {
                        return Err(bad(line, "`network` appears twice"));
                    }
                    network = Some(
                        Network::parse(rest)
                            .ok_or_else(|| bad(line, "network must be testnet or mainnet"))?,
                    );
                }
                "founder" => {
                    let bytes = unhex(rest).ok_or_else(|| bad(line, "founder is not hex"))?;
                    genesis.founders.push(bytes);
                }
                "sabbat" | "esbat" => {
                    let coin = if word == "sabbat" {
                        Coin::Sabbat
                    } else {
                        Coin::Esbat
                    };
                    let mut parts = rest.splitn(3, char::is_whitespace);
                    let who = parts
                        .next()
                        .and_then(parse_address)
                        .ok_or_else(|| bad(line, "expected an address (0x and 40 hex digits)"))?;
                    let decimals = if coin == Coin::Sabbat {
                        SBBT_DECIMALS
                    } else {
                        0
                    };
                    let amount = parts
                        .next()
                        .and_then(|text| parse_amount(text, decimals))
                        .ok_or_else(|| bad(line, "expected an amount in whole coins"))?;
                    let label = parts.next().unwrap_or("").trim().to_string();
                    if label.is_empty() {
                        return Err(bad(line, "every allocation needs a label"));
                    }
                    genesis.allocations.push(Allocation {
                        label,
                        coin,
                        who,
                        amount,
                    });
                }
                other => return Err(bad(line, &format!("unknown line type `{other}`"))),
            }
        }
        genesis.network = network.ok_or_else(|| Error::BadGenesis("no `network` line".into()))?;
        Ok(genesis)
    }
}

fn parse_address(text: &str) -> Option<Address> {
    let digits = text.strip_prefix("0x").unwrap_or(text);
    Address::from_slice(&unhex(digits)?)
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    let digits = text.as_bytes();
    if digits.is_empty() || !digits.len().is_multiple_of(2) {
        return None;
    }
    digits
        .chunks(2)
        .map(|pair| Some(nibble(pair[0])? << 4 | nibble(pair[1])?))
        .collect()
}

fn nibble(digit: u8) -> Option<u8> {
    match digit {
        b'0'..=b'9' => Some(digit - b'0'),
        b'a'..=b'f' => Some(digit - b'a' + 10),
        b'A'..=b'F' => Some(digit - b'A' + 10),
        _ => None,
    }
}

/// `"45000000"` or `"0.5"` into smallest units, with at most `decimals`
/// digits after the point. Underscores and commas are not accepted, so an
/// amount means one thing.
pub(crate) fn parse_amount(text: &str, decimals: u32) -> Option<u128> {
    let (whole, fraction) = text.split_once('.').unwrap_or((text, ""));
    let all_digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    if whole.is_empty() || !all_digits(whole) || !all_digits(fraction) {
        return None;
    }
    if fraction.len() > decimals as usize {
        return None;
    }
    let unit = 10u128.checked_pow(decimals)?;
    let padded = format!("{fraction:0<width$}", width = decimals as usize);
    let small: u128 = if padded.is_empty() {
        0
    } else {
        padded.parse().ok()?
    };
    whole
        .parse::<u128>()
        .ok()?
        .checked_mul(unit)?
        .checked_add(small)
}
