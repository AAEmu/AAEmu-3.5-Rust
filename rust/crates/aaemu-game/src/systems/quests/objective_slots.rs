//! 3.5 `QuestObjectiveSlotRules`: objective slot assignment for quest acts
//! (`0xFF` = not an objective, at most 5 slots per component).

/// `QuestObjectiveSlotRules.NoSlot`.
pub const NO_SLOT: u8 = 0xFF;
/// `QuestObjectiveSlotRules.MaxSlots`.
pub const MAX_SLOTS: usize = 5;

/// `QuestObjectiveSlotRules.SlotForProgressComponent`.
pub fn slot_for_progress_component(progress_component_index: i32, max_slots: usize) -> u8 {
    if progress_component_index < 0 || progress_component_index >= max_slots as i32 {
        NO_SLOT
    } else {
        progress_component_index as u8
    }
}

/// `QuestObjectiveSlotRules.NextIndex`: assigns the current slot to an objective act and advances
/// `act_index`, or returns [`NO_SLOT`] for non-objectives / exhausted slots.
pub fn next_index(act_index: &mut u8, counts_as_objective: bool, max_slots: usize) -> u8 {
    if !counts_as_objective || usize::from(*act_index) >= max_slots {
        return NO_SLOT;
    }
    let assigned = *act_index;
    *act_index = assigned.saturating_add(1);
    assigned
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn objective_slots_follow_csharp_rules() {
        assert_eq!(NO_SLOT, 0xFF);
        assert_eq!(MAX_SLOTS, 5);
        assert_eq!(slot_for_progress_component(0, MAX_SLOTS), 0);
        assert_eq!(slot_for_progress_component(4, MAX_SLOTS), 4);
        assert_eq!(slot_for_progress_component(-1, MAX_SLOTS), NO_SLOT);
        assert_eq!(slot_for_progress_component(5, MAX_SLOTS), NO_SLOT);

        let mut index = 0u8;
        assert_eq!(next_index(&mut index, false, MAX_SLOTS), NO_SLOT);
        assert_eq!(index, 0);
        for want in 0..5 {
            assert_eq!(next_index(&mut index, true, MAX_SLOTS), want);
        }
        // Exhausted: no wrap-around, extra objective acts get NO_SLOT.
        assert_eq!(index, 5);
        assert_eq!(next_index(&mut index, true, MAX_SLOTS), NO_SLOT);
        assert_eq!(index, 5);
        assert_eq!(next_index(&mut index, false, MAX_SLOTS), NO_SLOT);
    }
}
