//! Check identity allocation before any part of an edit runs, even on a scratch copy.

use pleochroma_cut_core::{Design, Edit, EditError, TierId};
use std::collections::BTreeSet;

const REFUSAL: &str =
    "Cannot allocate tier identities safely. Check the tier lists and the next tier identity.";

fn changes_identities(edit: &Edit) -> bool {
    match edit {
        Edit::Batch(parts) => parts.iter().any(changes_identities),
        Edit::AddTier { .. }
        | Edit::AddConcaveTier { .. }
        | Edit::RestoreTierId { .. }
        | Edit::RestoreConcaveTierId { .. }
        | Edit::InsertTier { .. }
        | Edit::InsertConcaveTier { .. }
        | Edit::ReplaceSchedule(_) => true,
        _ => false,
    }
}

/// Flat and concave rows draw from the same counter. Previously saved identities
/// must stay below it, even if an edit later removes those rows.
fn valid_ids(flat: &[TierId], concave: &[TierId], next: u64) -> bool {
    let mut seen = BTreeSet::new();
    flat.iter()
        .chain(concave)
        .all(|id| id.0 < next && seen.insert(*id))
}

/// Applying the Tier form fills the flat list before committing the planned edit.
pub fn can_seed_flat_ids(design: &Design, add: bool) -> bool {
    let Some(missing) = design.tiers.len().checked_sub(design.tier_ids.len()) else {
        return false;
    };
    design.concave_tier_ids.len() == design.concave_tiers.len()
        && valid_ids(
            &design.tier_ids,
            &design.concave_tier_ids,
            design.next_tier_id,
        )
        && design
            .next_tier_id
            .checked_add(missing as u64)
            .and_then(|next| next.checked_add(u64::from(add)))
            .is_some()
}

/// Simulate only the two identity lists and counter. Never apply an edit here:
/// the core can allocate several identities before returning from one call.
struct Ids {
    flat: Vec<TierId>,
    concave: Vec<TierId>,
    next: u64,
}

impl Ids {
    fn seed(design: &Design) -> Option<Self> {
        let mut ids = Self {
            flat: design.tier_ids.clone(),
            concave: design.concave_tier_ids.clone(),
            next: design.next_tier_id,
        };
        for (list, len) in [
            (&mut ids.flat, design.tiers.len()),
            (&mut ids.concave, design.concave_tiers.len()),
        ] {
            let count = len.checked_sub(list.len())?;
            let next = ids.next.checked_add(count as u64)?;
            list.extend((ids.next..next).map(TierId));
            ids.next = next;
        }
        Some(ids)
    }

    fn step(&mut self, edit: &Edit) -> Option<()> {
        match edit {
            Edit::Batch(parts) => {
                for part in parts {
                    self.step(part)?;
                }
            }
            Edit::AddTier { index, .. } | Edit::AddConcaveTier { index, .. } => {
                let id = TierId(self.next);
                self.next = self.next.checked_add(1)?;
                self.insert(matches!(edit, Edit::AddTier { .. }), *index, id);
            }
            Edit::InsertTier { index, id, .. } | Edit::InsertConcaveTier { index, id, .. } => {
                if id.0 >= self.next || self.flat.contains(id) || self.concave.contains(id) {
                    return None;
                }
                self.insert(matches!(edit, Edit::InsertTier { .. }), *index, *id);
            }
            Edit::RestoreTierId { index, id } | Edit::RestoreConcaveTierId { index, id } => {
                let list = if matches!(edit, Edit::RestoreTierId { .. }) {
                    &mut self.flat
                } else {
                    &mut self.concave
                };
                if let Some(slot) = list.get_mut(*index) {
                    *slot = *id;
                    if !valid_ids(&self.flat, &self.concave, self.next) {
                        return None;
                    }
                }
            }
            Edit::ReplaceSchedule(state) => {
                self.next = self.next.max(state.next_tier_id);
                if state.tiers.len() != state.tier_ids.len()
                    || !valid_ids(&state.tier_ids, &self.concave, self.next)
                {
                    return None;
                }
                self.flat.clone_from(&state.tier_ids);
            }
            Edit::RemoveTier { index } if *index < self.flat.len() => {
                self.flat.remove(*index);
            }
            Edit::RemoveConcaveTier { index } if *index < self.concave.len() => {
                self.concave.remove(*index);
            }
            Edit::MoveTier { from, to } => move_id(&mut self.flat, *from, *to),
            Edit::MoveConcaveTier { from, to } => move_id(&mut self.concave, *from, *to),
            _ => {}
        }
        Some(())
    }

    fn insert(&mut self, flat: bool, index: usize, id: TierId) {
        let list = if flat {
            &mut self.flat
        } else {
            &mut self.concave
        };
        // Invalid positions are reported by the normal edit validator.
        if index <= list.len() {
            list.insert(index, id);
        }
    }
}

fn move_id(list: &mut Vec<TierId>, from: usize, to: usize) {
    if from < list.len() && to < list.len() {
        let id = list.remove(from);
        list.insert(to, id);
    }
}

pub fn check_tier_capacity(design: &Design, edit: &Edit) -> Result<(), EditError> {
    let complete = design.tiers.len() == design.tier_ids.len()
        && design.concave_tiers.len() == design.concave_tier_ids.len();
    if complete && !changes_identities(edit) {
        return Ok(());
    }
    let refused = || EditError::whole_design(design.tiers.len()).with_detail(REFUSAL.to_owned());
    if !valid_ids(
        &design.tier_ids,
        &design.concave_tier_ids,
        design.next_tier_id,
    ) {
        return Err(refused());
    }
    Ids::seed(design)
        .and_then(|mut ids| ids.step(edit))
        .ok_or_else(refused)
}

#[cfg(test)]
mod tests {
    use crate::session::{
        EditorSession, SessionEditError,
        tests::saved::{seed_pending_notice, session_state},
    };
    use pleochroma_cut_core::{Design, Edit, EditError, History, ScheduleState, TierId};
    use std::time::Duration;

    const NO_IDS: &str =
        "Cannot allocate tier identities safely. Check the tier lists and the next tier identity.";

    fn seeded(next: u64) -> EditorSession {
        let mut design = Design::concave_fixture();
        design.ensure_tier_ids();
        design.next_tier_id = next;
        let mut session = EditorSession::with_history(design, History::new());
        session.multi_selected.insert(0);
        session.selected_concave = Some(0);
        session.mark_saved();
        seed_pending_notice(&mut session);
        session
    }

    fn flat(design: &Design) -> Edit {
        Edit::AddTier {
            index: design.tiers.len(),
            tier: design.tiers[0].clone(),
        }
    }

    fn groove(design: &Design) -> Edit {
        Edit::AddConcaveTier {
            index: design.concave_tiers.len(),
            tier: design.concave_tiers[0].clone(),
        }
    }

    fn refused(session: &mut EditorSession, edit: Edit) {
        let before = session_state(session);
        let reason =
            EditError::whole_design(session.design.tiers.len()).with_detail(NO_IDS.to_owned());
        assert_eq!(
            session.try_apply_mapped(edit.clone(), None),
            Err(SessionEditError::Edit(reason.clone()))
        );
        assert_eq!(session_state(session), before);
        assert_eq!(
            session.apply_coalescing(edit, 1, Duration::ZERO),
            Err(reason)
        );
        assert_eq!(session_state(session), before);
    }

    #[test]
    fn both_series_reserve_every_identity_before_starting_the_ladder() {
        for linked in [false, true] {
            for available in 0..=2 {
                let mut session = seeded(u64::MAX - available);
                let before = session_state(&session);
                let start = session.design.tiers.len();
                let result = if linked {
                    session.generate_step_series_linked("Step", "40", "2", 2, "0 12", "")
                } else {
                    session.generate_step_series("Step", "40", "2", 2, "0 12", "")
                };
                if available < 2 {
                    assert_eq!(result.unwrap_err(), NO_IDS);
                    assert_eq!(session_state(&session), before);
                } else {
                    assert_eq!(result.unwrap().start_index, start);
                    assert_eq!(session.design.next_tier_id, u64::MAX);
                    assert_eq!(
                        session.design.tier_ids[start..],
                        [TierId(u64::MAX - 2), TierId(u64::MAX - 1)]
                    );
                    assert_eq!(session.is_driven(start + 1), linked);
                    if linked {
                        assert_eq!(session.drivers_of(start + 1), [start]);
                    }
                }
            }
        }
    }

    #[test]
    fn nested_flat_and_concave_edits_respect_the_replacement_counter() {
        for replace in [false, true] {
            for available in 0..=2 {
                let next = u64::MAX - available;
                let mut session = seeded(if replace { 100 } else { next });
                let mut parts = Vec::new();
                if replace {
                    let mut state = ScheduleState::of(&session.design);
                    state.next_tier_id = next;
                    parts.push(Edit::ReplaceSchedule(Box::new(state)));
                }
                parts.push(flat(&session.design));
                parts.push(Edit::Batch(vec![Edit::Batch(vec![groove(
                    &session.design,
                )])]));
                let command = Edit::Batch(parts);
                if available < 2 {
                    refused(&mut session, command);
                } else {
                    session.try_apply(command).unwrap();
                    assert_eq!(session.design.tier_ids.last(), Some(&TierId(next)));
                    assert_eq!(
                        session.design.concave_tier_ids.last(),
                        Some(&TierId(next + 1))
                    );
                    assert_eq!(session.design.next_tier_id, u64::MAX);
                    assert_eq!(session.current_generation(), 1);
                }
            }
        }
    }

    #[test]
    fn missing_source_ids_count_before_a_linked_ladder_reads_its_driver() {
        for available in [2, 3] {
            let mut session = seeded(u64::MAX - available);
            let start = session.design.tiers.len();
            session.design.tier_ids.pop();
            let before = session_state(&session);
            let result = session.generate_step_series_linked("Steps", "40", "1", 2, "0 12", "");
            if available == 2 {
                assert_eq!(result.unwrap_err(), NO_IDS);
                assert_eq!(session_state(&session), before);
            } else {
                assert_eq!(result.unwrap().start_index, start);
                assert_eq!(
                    session.design.tier_ids[start - 1..],
                    [
                        TierId(u64::MAX - 3),
                        TierId(u64::MAX - 2),
                        TierId(u64::MAX - 1),
                    ]
                );
                assert_eq!(session.design.next_tier_id, u64::MAX);
                assert_eq!(session.drivers_of(start + 1), [start]);
            }
        }
        let mut session = seeded(u64::MAX - 1);
        session.design.concave_tier_ids.pop();
        let addition = groove(&session.design);
        refused(&mut session, addition);
    }

    #[test]
    fn duplicate_needs_one_id_but_changing_an_angle_needs_none() {
        let mut session = seeded(u64::MAX - 1);
        session.duplicate_tier(0).unwrap().unwrap();
        assert_eq!(session.design.tier_ids[1], TierId(u64::MAX - 1));
        assert_eq!(session.design.next_tier_id, u64::MAX);
        seed_pending_notice(&mut session);
        let before = session_state(&session);
        assert_eq!(session.duplicate_tier(0).unwrap_err().to_string(), NO_IDS);
        assert_eq!(session_state(&session), before);
        session
            .set_tier_angle(0, 37.25, Duration::ZERO)
            .unwrap()
            .unwrap();
        assert_eq!(session.design.next_tier_id, u64::MAX);
        assert_eq!(session.design.tiers[0].angle_deg, 37.25);
    }

    #[test]
    fn stale_counters_and_restorations_that_would_reuse_an_identity_are_refused() {
        let mut session = seeded(100);
        let flat_id = session.design.tier_ids[0];
        let groove_id = session.design.concave_tier_ids[0];
        for edit in [
            Edit::RestoreTierId {
                index: 0,
                id: groove_id,
            },
            Edit::RestoreConcaveTierId {
                index: 0,
                id: flat_id,
            },
            Edit::RestoreTierId {
                index: 0,
                id: TierId(100),
            },
            Edit::RestoreConcaveTierId {
                index: 0,
                id: TierId(100),
            },
            Edit::InsertTier {
                index: 0,
                tier: session.design.tiers[0].clone(),
                id: groove_id,
            },
            Edit::InsertConcaveTier {
                index: 0,
                tier: session.design.concave_tiers[0].clone(),
                id: flat_id,
            },
        ] {
            let command = Edit::Batch(vec![edit, flat(&session.design)]);
            refused(&mut session, command);
        }
        session.design.next_tier_id = flat_id.0;
        let add = groove(&session.design);
        refused(&mut session, add);
    }

    #[test]
    fn explicit_ids_in_a_variant_and_replay_consume_no_fresh_id() {
        let mut session = seeded(100);
        let mut saved = session.design.clone();
        let restored = TierId(u64::MAX - 2);
        saved.concave_tier_ids[0] = restored;
        let variant = crate::variants::replacement_edit(&session.design, &saved)
            .unwrap()
            .unwrap();
        let add = flat(&session.design);
        session.try_apply(Edit::Batch(vec![variant, add])).unwrap();
        assert_eq!(session.design.next_tier_id, u64::MAX);
        assert_eq!(session.design.concave_tier_ids[0], restored);
        assert_eq!(session.design.tier_ids.last(), Some(&TierId(u64::MAX - 1)));
        session.undo().unwrap().unwrap();
        session.redo().unwrap().unwrap();
        assert_eq!(session.design.next_tier_id, u64::MAX);
        assert_eq!(session.design.concave_tier_ids[0], restored);
        assert_eq!(session.design.tier_ids.last(), Some(&TierId(u64::MAX - 1)));
    }
}
