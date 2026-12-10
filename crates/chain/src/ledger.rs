//! The ledger: coin balances and transaction numbers for every account.
//!
//! Two coins live here: Esbat (the reward and bond coin) and Sabbat (the main
//! coin: fees, governance, store of value). Each account holds a balance of
//! each, and one transaction counter.
//!
//! Dev notes:
//! - **Zero is never stored.** An account with no coins and no history has no
//!   entry, same rule as spell storage. State stays as small as the activity.
//! - **Deterministic.** A `BTreeMap`, so every node that replays the same
//!   blocks ends with byte-identical state.
//! - **`nonce` is the transaction counter** that stops a signed transaction
//!   from being replayed: a transaction is valid only for the account's
//!   current nonce, and using it moves the nonce on by one.
//! - **Esbat is created by `mint`**, which `Chain` calls to pay rewards (and
//!   once per founding seat). **Sabbat is created only at genesis** and then
//!   only moves, so its total never changes. `issued_of` is the running total
//!   of each coin, so supply is always auditable: for Esbat, balances plus
//!   bonds add up to `issued_of(Esbat)`; for Sabbat, balances add up to
//!   `issued_of(Sabbat)`.
//! - The methods without a coin in the name (`balance`, `mint`, `transfer`,
//!   `issued`) are Esbat's, because that is what most of the chain moves. The
//!   `_of` and `_coin` forms take the coin.
//! - `lock` and `unlock` move Esbat in and out of a seat bond without
//!   creating any. The bonds themselves are kept by `Seats`.

use crate::error::{Error, Result};
use coven_spells::Address;
use std::collections::BTreeMap;

/// One of the chain's two coins.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Coin {
    /// The reward and bond coin (ESBT).
    Esbat,
    /// The main coin (SBBT): fees, governance, store of value.
    Sabbat,
}

impl Coin {
    /// The byte used for this coin in a signed transaction. Never reuse one.
    pub const fn id(self) -> u8 {
        match self {
            Self::Esbat => 0,
            Self::Sabbat => 1,
        }
    }

    pub const fn from_id(id: u8) -> Option<Self> {
        match id {
            0 => Some(Self::Esbat),
            1 => Some(Self::Sabbat),
            _ => None,
        }
    }

    /// The spells' name for this coin (`coven_spells::Asset`).
    pub const fn asset(self) -> coven_spells::Asset {
        coven_spells::Asset(self.id() as u64)
    }

    /// The coin a spell means by `asset`, if it is one of the chain's own.
    pub fn from_asset(asset: coven_spells::Asset) -> Option<Self> {
        u8::try_from(asset.0).ok().and_then(Self::from_id)
    }

    /// `ESBT` or `SBBT`.
    pub const fn symbol(self) -> &'static str {
        match self {
            Self::Esbat => crate::settings::COIN_SYMBOL,
            Self::Sabbat => crate::settings::MAIN_COIN_SYMBOL,
        }
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Ledger {
    accounts: BTreeMap<Address, Account>,
    esbat_issued: u128,
    sabbat_issued: u128,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct Account {
    esbat: u128,
    sabbat: u128,
    nonce: u64,
}

impl Account {
    fn get(&self, coin: Coin) -> u128 {
        match coin {
            Coin::Esbat => self.esbat,
            Coin::Sabbat => self.sabbat,
        }
    }

    fn slot(&mut self, coin: Coin) -> &mut u128 {
        match coin {
            Coin::Esbat => &mut self.esbat,
            Coin::Sabbat => &mut self.sabbat,
        }
    }
}

impl Ledger {
    /// Esbat held by `who` (not counting any locked in a seat bond).
    pub fn balance(&self, who: Address) -> u128 {
        self.balance_of(Coin::Esbat, who)
    }

    /// Balance of `coin` held by `who`.
    pub fn balance_of(&self, coin: Coin, who: Address) -> u128 {
        self.accounts.get(&who).map_or(0, |a| a.get(coin))
    }

    /// The number the account's next transaction must carry.
    pub fn nonce(&self, who: Address) -> u64 {
        self.accounts.get(&who).map_or(0, |a| a.nonce)
    }

    /// Total Esbat ever created, including the ones locked in seat bonds.
    pub fn issued(&self) -> u128 {
        self.issued_of(Coin::Esbat)
    }

    /// Total of `coin` ever created.
    pub fn issued_of(&self, coin: Coin) -> u128 {
        match coin {
            Coin::Esbat => self.esbat_issued,
            Coin::Sabbat => self.sabbat_issued,
        }
    }

    /// Every account that holds some of `coin`, richest first (ties by
    /// address, so the order is the same everywhere).
    pub fn holders(&self, coin: Coin) -> Vec<(Address, u128)> {
        let mut all: Vec<(Address, u128)> = self
            .accounts
            .iter()
            .map(|(who, account)| (*who, account.get(coin)))
            .filter(|(_, amount)| *amount > 0)
            .collect();
        all.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        all
    }

    /// Number of accounts with any state.
    pub fn len(&self) -> usize {
        self.accounts.len()
    }

    pub fn is_empty(&self) -> bool {
        self.accounts.is_empty()
    }

    /// Creates new Esbat in `who`'s account.
    pub fn mint(&mut self, who: Address, amount: u128) -> Result<()> {
        self.mint_coin(Coin::Esbat, who, amount)
    }

    /// Creates new `coin` in `who`'s account. For Sabbat this is only for
    /// genesis; `Chain` never calls it for Sabbat afterwards.
    pub fn mint_coin(&mut self, coin: Coin, who: Address, amount: u128) -> Result<()> {
        let issued = self
            .issued_of(coin)
            .checked_add(amount)
            .ok_or(Error::Overflow)?;
        let mut account = self.get(who);
        let held = account.slot(coin);
        *held = held.checked_add(amount).ok_or(Error::Overflow)?;
        match coin {
            Coin::Esbat => self.esbat_issued = issued,
            Coin::Sabbat => self.sabbat_issued = issued,
        }
        self.put(who, account);
        Ok(())
    }

    /// Takes Esbat out of the account into a bond. It is still counted in
    /// `issued`; `Seats` holds it until `unlock` gives it back. Nothing
    /// changes if it fails.
    pub fn lock(&mut self, who: Address, amount: u128) -> Result<()> {
        let mut account = self.get(who);
        if account.esbat < amount {
            return Err(Error::InsufficientFunds {
                have: account.esbat,
                need: amount,
            });
        }
        account.esbat -= amount;
        self.put(who, account);
        Ok(())
    }

    /// Gives back Esbat that was locked in a bond.
    pub fn unlock(&mut self, who: Address, amount: u128) -> Result<()> {
        let mut account = self.get(who);
        account.esbat = account.esbat.checked_add(amount).ok_or(Error::Overflow)?;
        self.put(who, account);
        Ok(())
    }

    /// Moves Esbat. Nothing changes if it fails.
    pub fn transfer(&mut self, from: Address, to: Address, amount: u128) -> Result<()> {
        self.transfer_coin(Coin::Esbat, from, to, amount)
    }

    /// Moves `coin`. Nothing changes if it fails.
    pub fn transfer_coin(
        &mut self,
        coin: Coin,
        from: Address,
        to: Address,
        amount: u128,
    ) -> Result<()> {
        let mut source = self.get(from);
        if source.get(coin) < amount {
            return Err(Error::InsufficientFunds {
                have: source.get(coin),
                need: amount,
            });
        }
        *source.slot(coin) -= amount;
        self.put(from, source);

        // Read the target AFTER writing the source: when `from == to` the
        // account must end where it started, not gain a copy.
        let mut target = self.get(to);
        // Cannot overflow: `issued_of` is a u128 and checked every mint.
        *target.slot(coin) += amount;
        self.put(to, target);
        Ok(())
    }

    /// Sets a balance a finished transaction's journal arrived at. Only for
    /// applying a journal (`spells.rs`): the journal moves coins and never
    /// makes any, so the totals stay what they were.
    pub(crate) fn set_coin(&mut self, coin: Coin, who: Address, amount: u128) {
        let mut account = self.get(who);
        *account.slot(coin) = amount;
        self.put(who, account);
    }

    /// Checks `nonce` is the account's next one and moves it on.
    pub fn use_nonce(&mut self, who: Address, nonce: u64) -> Result<()> {
        let mut account = self.get(who);
        if nonce != account.nonce {
            return Err(Error::BadNonce {
                expected: account.nonce,
                got: nonce,
            });
        }
        account.nonce += 1;
        self.put(who, account);
        Ok(())
    }

    fn get(&self, who: Address) -> Account {
        self.accounts.get(&who).copied().unwrap_or_default()
    }

    fn put(&mut self, who: Address, account: Account) {
        if account == Account::default() {
            self.accounts.remove(&who);
        } else {
            self.accounts.insert(who, account);
        }
    }
}
