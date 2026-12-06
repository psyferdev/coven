//! Everything that can go wrong in a spell.
//!
//! Dev notes:
//! - There is no `revert` and no `require`. A spell returns `Err(...)` and
//!   `State::call` throws away every write the call made. Use `?` freely.
//! - Variants carry the numbers or addresses involved, so a failed call
//!   explains itself without a debugger.
//! - Add your own spell's errors here, one variant each, in the section at the
//!   bottom, and give each a new `code()` number.
//! - **Codes are an ABI.** A Wasm spell reports failure as a one-byte code
//!   (see `code()`), and tools translate it back. Never renumber a code; only
//!   add new ones at the end. Code 0 means success and is never used here.

use crate::types::{Address, Amount, Role};
use std::fmt;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    // ── The engine ──────────────────────────────────────────────────────
    /// The call used more gas than it was given.
    OutOfGas,
    /// A value in storage has the wrong shape. Only a bug can cause this.
    CorruptStorage,
    /// `init_once` was called a second time for the same label.
    AlreadyInitialized,

    // ── Shared ──────────────────────────────────────────────────────────
    /// An address was zero where a real one is required.
    ZeroAddress,
    /// A number would have gone past `u128::MAX`.
    Overflow,

    // ── Access ──────────────────────────────────────────────────────────
    NotOwner {
        caller: Address,
    },
    MissingRole {
        account: Address,
        role: Role,
    },
    /// You may only give up your own roles.
    CanOnlyRenounceForSelf,

    // ── Pausable ────────────────────────────────────────────────────────
    Paused,
    NotPaused,

    // ── Token ───────────────────────────────────────────────────────────
    InsufficientBalance {
        have: Amount,
        need: Amount,
    },
    InsufficientAllowance {
        have: Amount,
        need: Amount,
    },

    // ── Calls and the VM ────────────────────────────────────────────────
    /// Call data could not be understood: unknown method, or the wrong
    /// number of bytes for its arguments.
    BadInput,
    /// A value was longer than `MAX_VALUE_LEN`.
    ValueTooLarge,
    /// The Wasm guest crashed: a panic, an out-of-bounds access, or a call
    /// the host refused.
    Trap,
    /// The Wasm guest reported failure with this code (see `code()`). The
    /// details (like which balance was short) are not carried across.
    Reverted {
        code: u8,
    },
}

impl Error {
    /// The one-byte code a Wasm spell uses to report this error. Never 0.
    pub const fn code(&self) -> u8 {
        match self {
            Self::OutOfGas => 1,
            Self::CorruptStorage => 2,
            Self::AlreadyInitialized => 3,
            Self::ZeroAddress => 4,
            Self::Overflow => 5,
            Self::NotOwner { .. } => 6,
            Self::MissingRole { .. } => 7,
            Self::CanOnlyRenounceForSelf => 8,
            Self::Paused => 9,
            Self::NotPaused => 10,
            Self::InsufficientBalance { .. } => 11,
            Self::InsufficientAllowance { .. } => 12,
            Self::BadInput => 13,
            Self::ValueTooLarge => 14,
            Self::Trap => 15,
            Self::Reverted { .. } => 16,
        }
    }

    /// A readable name for a code, for logs and `Display`.
    pub const fn code_name(code: u8) -> &'static str {
        match code {
            1 => "out of gas",
            2 => "corrupt storage",
            3 => "already initialized",
            4 => "zero address",
            5 => "overflow",
            6 => "not owner",
            7 => "missing role",
            8 => "can only renounce for self",
            9 => "paused",
            10 => "not paused",
            11 => "insufficient balance",
            12 => "insufficient allowance",
            13 => "bad input",
            14 => "value too large",
            15 => "trap",
            16 => "reverted",
            _ => "unknown error",
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotOwner { caller } => write!(f, "{caller} is not the owner"),
            Self::MissingRole { account, role } => {
                write!(f, "{account} does not have role {role}")
            }
            Self::InsufficientBalance { have, need } => {
                write!(f, "insufficient balance: have {have}, need {need}")
            }
            Self::InsufficientAllowance { have, need } => {
                write!(f, "insufficient allowance: have {have}, need {need}")
            }
            Self::Reverted { code } => {
                write!(f, "reverted: {} (code {code})", Self::code_name(*code))
            }
            other => f.write_str(Self::code_name(other.code())),
        }
    }
}

impl std::error::Error for Error {}
