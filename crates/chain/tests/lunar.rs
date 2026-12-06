//! The moon is plain arithmetic on the slot, so these tests are exact.

use coven_chain::{Moon, Phase, PHASES, SLOTS_PER_MOON, SLOTS_PER_PHASE};

#[test]
fn slot_zero_is_a_new_moon_and_the_middle_is_full() {
    let start = Moon::at(0);
    assert!(start.is_new() && start.phase == Phase::New && start.number == 1);
    let middle = Moon::at(SLOTS_PER_MOON / 2);
    assert!(middle.is_full() && middle.phase == Phase::Full);
}

#[test]
fn each_phase_lasts_the_same_number_of_slots() {
    let mut counts = [0u64; 8];
    for slot in 0..SLOTS_PER_MOON {
        counts[Moon::at(slot).phase as usize] += 1;
    }
    assert!(counts.iter().all(|&n| n == SLOTS_PER_PHASE), "{counts:?}");
    assert_eq!(counts.len() as u64, PHASES);
}

#[test]
fn the_moon_repeats_and_counts_up() {
    let again = Moon::at(5 + SLOTS_PER_MOON * 3);
    assert_eq!(again.age, Moon::at(5).age);
    assert_eq!(again.phase, Moon::at(5).phase);
    assert_eq!(again.number, 4);
}

#[test]
fn phases_change_exactly_on_their_first_slot() {
    for slot in 0..SLOTS_PER_MOON * 2 {
        let now = Moon::at(slot);
        let before = Moon::at(slot.saturating_sub(1));
        if slot > 0 {
            assert_eq!(now.starts_phase(), now.phase != before.phase, "slot {slot}");
        }
    }
}

#[test]
fn countdowns_land_on_the_phase() {
    for slot in 0..SLOTS_PER_MOON {
        for phase in Phase::ALL {
            let wait = Moon::at(slot).slots_until(phase);
            assert!(wait < SLOTS_PER_MOON);
            let later = Moon::at(slot + wait);
            assert_eq!(later.age, phase.starts_at_age(), "slot {slot} -> {phase:?}");
        }
    }
    assert_eq!(Moon::at(0).slots_until(Phase::New), 0);
    assert_eq!(Moon::at(1).slots_until(Phase::New), SLOTS_PER_MOON - 1);
}

#[test]
fn every_phase_has_a_name_and_a_glyph() {
    for phase in Phase::ALL {
        assert!(!phase.name().is_empty() && !phase.glyph().is_empty());
    }
}
