//! Events: the log a spell leaves behind for wallets and explorers.
//!
//! Dev notes:
//! - Events are NOT state. A spell cannot read them back; they exist so the
//!   outside world can follow what happened without replaying storage.
//! - A failed call emits nothing: `State::call` drops its events along with
//!   its writes.
//! - `Address::ZERO` stands for "nobody", as in Solidity. A `Transfer` from
//!   zero is a mint; a `Transfer` to zero is a burn.
//! - One enum for the whole library keeps every possible event visible in
//!   one file. Add your own spell's events at the bottom.
//! - Events have a byte encoding (`encode` / `decode`) because a Wasm spell
//!   sends them to the VM as bytes. The tag numbers below are part of that
//!   format: **never renumber one, only add new ones at the end.**

use crate::abi::{Reader, Writer};
use crate::error::{Error, Result};
use crate::types::{Address, Amount, Role};

// ── Wire tags (never renumber) ──────────────────────────────────────────
const OWNERSHIP_TRANSFERRED: u8 = 0;
const ROLE_GRANTED: u8 = 1;
const ROLE_REVOKED: u8 = 2;
const PAUSED: u8 = 3;
const UNPAUSED: u8 = 4;
const TRANSFER: u8 = 5;
const APPROVAL: u8 = 6;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    // ── Ownable ─────────────────────────────────────────────────────────
    OwnershipTransferred {
        previous: Address,
        new: Address,
    },

    // ── AccessControl ───────────────────────────────────────────────────
    RoleGranted {
        role: Role,
        account: Address,
        sender: Address,
    },
    RoleRevoked {
        role: Role,
        account: Address,
        sender: Address,
    },

    // ── Pausable ────────────────────────────────────────────────────────
    Paused {
        account: Address,
    },
    Unpaused {
        account: Address,
    },

    // ── Token ───────────────────────────────────────────────────────────
    Transfer {
        from: Address,
        to: Address,
        amount: Amount,
    },
    Approval {
        owner: Address,
        spender: Address,
        amount: Amount,
    },
}

impl Event {
    /// The event as bytes: one tag byte, then its fields in declaration order.
    pub fn encode(&self) -> Vec<u8> {
        let out = Writer::new();
        match *self {
            Self::OwnershipTransferred { previous, new } => out
                .byte(OWNERSHIP_TRANSFERRED)
                .address(previous)
                .address(new),
            Self::RoleGranted {
                role,
                account,
                sender,
            } => out
                .byte(ROLE_GRANTED)
                .role(role)
                .address(account)
                .address(sender),
            Self::RoleRevoked {
                role,
                account,
                sender,
            } => out
                .byte(ROLE_REVOKED)
                .role(role)
                .address(account)
                .address(sender),
            Self::Paused { account } => out.byte(PAUSED).address(account),
            Self::Unpaused { account } => out.byte(UNPAUSED).address(account),
            Self::Transfer { from, to, amount } => {
                out.byte(TRANSFER).address(from).address(to).amount(amount)
            }
            Self::Approval {
                owner,
                spender,
                amount,
            } => out
                .byte(APPROVAL)
                .address(owner)
                .address(spender)
                .amount(amount),
        }
        .finish()
    }

    /// The inverse of `encode`. `BadInput` for unknown tags, short input or
    /// leftover bytes.
    pub fn decode(bytes: &[u8]) -> Result<Self> {
        let mut input = Reader::new(bytes);
        let event = match input.byte()? {
            OWNERSHIP_TRANSFERRED => Self::OwnershipTransferred {
                previous: input.address()?,
                new: input.address()?,
            },
            ROLE_GRANTED => Self::RoleGranted {
                role: input.role()?,
                account: input.address()?,
                sender: input.address()?,
            },
            ROLE_REVOKED => Self::RoleRevoked {
                role: input.role()?,
                account: input.address()?,
                sender: input.address()?,
            },
            PAUSED => Self::Paused {
                account: input.address()?,
            },
            UNPAUSED => Self::Unpaused {
                account: input.address()?,
            },
            TRANSFER => Self::Transfer {
                from: input.address()?,
                to: input.address()?,
                amount: input.amount()?,
            },
            APPROVAL => Self::Approval {
                owner: input.address()?,
                spender: input.address()?,
                amount: input.amount()?,
            },
            _ => return Err(Error::BadInput),
        };
        input.end()?;
        Ok(event)
    }
}
