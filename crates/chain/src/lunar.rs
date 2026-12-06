//! The lunar module: chain time, told in phases of the moon.
//!
//! A moon is `SLOTS_PER_MOON` slots long and has eight phases of equal length.
//! Slot 0 is a new moon, the half-way slot is the full moon, and then it
//! starts again. Everything here is plain arithmetic on the slot number, so
//! every node agrees on the moon without any extra messages.
//!
//! Dev notes:
//! - The moon is a **calendar with one rule on it**: the circle of validators
//!   changes only at a new moon (see `seats.rs`). It does not change what
//!   anyone earns or when keys rotate; otherwise it just gives time-based
//!   events a name ("rotation lands at the first quarter") that is easier to
//!   read than a slot number. The rule uses `is_new_moon(slot)` in `seats.rs`
//!   (plain arithmetic on `SLOTS_PER_MOON`), not `Moon`, so the chain does not
//!   depend on the drawing code.
//! - Phases begin at multiples of `SLOTS_PER_PHASE`. The smooth shape of the
//!   lit part (for drawing) is `age / SLOTS_PER_MOON`; the front end turns
//!   that into an angle, so the picture is exact even though the names are
//!   in steps.
//! - Nothing in here uses floating point.

use crate::settings::SLOTS_PER_MOON;

/// Phases in one moon.
pub const PHASES: u64 = 8;
/// Slots each phase lasts.
pub const SLOTS_PER_PHASE: u64 = SLOTS_PER_MOON / PHASES;

const _: () = assert!(
    SLOTS_PER_MOON > 0 && SLOTS_PER_MOON.is_multiple_of(PHASES),
    "SLOTS_PER_MOON must be a multiple of 8"
);

/// The eight phases, in order. The discriminant is the phase's place in the moon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    New = 0,
    WaxingCrescent,
    FirstQuarter,
    WaxingGibbous,
    Full,
    WaningGibbous,
    LastQuarter,
    WaningCrescent,
}

impl Phase {
    /// Every phase, in order.
    pub const ALL: [Phase; 8] = [
        Self::New,
        Self::WaxingCrescent,
        Self::FirstQuarter,
        Self::WaxingGibbous,
        Self::Full,
        Self::WaningGibbous,
        Self::LastQuarter,
        Self::WaningCrescent,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::New => "new moon",
            Self::WaxingCrescent => "waxing crescent",
            Self::FirstQuarter => "first quarter",
            Self::WaxingGibbous => "waxing gibbous",
            Self::Full => "full moon",
            Self::WaningGibbous => "waning gibbous",
            Self::LastQuarter => "last quarter",
            Self::WaningCrescent => "waning crescent",
        }
    }

    /// The moon emoji for this phase (as seen from the northern hemisphere).
    pub fn glyph(self) -> &'static str {
        match self {
            Self::New => "🌑",
            Self::WaxingCrescent => "🌒",
            Self::FirstQuarter => "🌓",
            Self::WaxingGibbous => "🌔",
            Self::Full => "🌕",
            Self::WaningGibbous => "🌖",
            Self::LastQuarter => "🌗",
            Self::WaningCrescent => "🌘",
        }
    }

    /// Where this phase starts inside a moon, in slots after the new moon.
    pub fn starts_at_age(self) -> u64 {
        self as u64 * SLOTS_PER_PHASE
    }
}

/// What the moon is doing at one slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Moon {
    pub slot: u64,
    /// Which moon this is, counting from 1.
    pub number: u64,
    /// Slots since this moon's new moon, from 0 up to `SLOTS_PER_MOON - 1`.
    pub age: u64,
    pub phase: Phase,
}

impl Moon {
    pub fn at(slot: u64) -> Self {
        let age = slot % SLOTS_PER_MOON;
        Self {
            slot,
            number: slot / SLOTS_PER_MOON + 1,
            age,
            // `age / SLOTS_PER_PHASE` is always below 8.
            phase: Phase::ALL[(age / SLOTS_PER_PHASE) as usize],
        }
    }

    /// True on the first slot of a new phase (the moments worth logging).
    pub fn starts_phase(&self) -> bool {
        self.age.is_multiple_of(SLOTS_PER_PHASE)
    }

    /// True on the slot a new moon begins.
    pub fn is_new(&self) -> bool {
        self.age == 0
    }

    /// True on the slot the full moon begins.
    pub fn is_full(&self) -> bool {
        self.age == Phase::Full.starts_at_age()
    }

    /// Slots from now until `phase` next begins: 0 if it begins right now,
    /// and a nearly full moon's length if it began a moment ago.
    pub fn slots_until(&self, phase: Phase) -> u64 {
        (phase.starts_at_age() + SLOTS_PER_MOON - self.age) % SLOTS_PER_MOON
    }
}
