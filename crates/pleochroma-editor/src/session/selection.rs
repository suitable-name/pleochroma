//! Follow the same tier across a command, even when it disappears inside a
//! batch or a history jump. Only the starting and ending lists matter.

use pleochroma_cut_core::{Design, Edit, TierId};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy)]
enum Row {
    Flat(usize),
    Concave(usize),
}

/// Both kinds draw from one ID space. A repeated ID (even across kinds)
/// identifies no single tier.
struct Identities {
    positions: BTreeMap<TierId, Option<Row>>,
    flat_ids: usize,
    concave_ids: usize,
}

impl Identities {
    fn capture(design: &Design) -> Self {
        let mut positions = BTreeMap::new();
        let flat = design.tier_ids.iter().take(design.tiers.len());
        let concave = design
            .concave_tier_ids
            .iter()
            .take(design.concave_tiers.len());
        let flat_ids = flat.len();
        let concave_ids = concave.len();
        let flats = flat.enumerate().map(|(i, &id)| (id, Row::Flat(i)));
        let concaves = concave.enumerate().map(|(i, &id)| (id, Row::Concave(i)));
        for (id, row) in flats.chain(concaves) {
            positions
                .entry(id)
                .and_modify(|slot| *slot = None)
                .or_insert(Some(row));
        }
        Self {
            positions,
            flat_ids,
            concave_ids,
        }
    }
}

/// Counts always bound source rows. Only an edit that can change identity
/// needs an index of the old rows. Ordinary drags need no allocation here.
pub(super) struct TierRows {
    pub(super) counts: (usize, usize),
    ids: Option<Identities>,
}

impl TierRows {
    pub(super) fn capture(design: &Design, edit: Option<&Edit>) -> Self {
        let counts = (design.tiers.len(), design.concave_tiers.len());
        let capture = !edit.is_some_and(keeps_rows)
            || counts != (design.tier_ids.len(), design.concave_tier_ids.len());
        Self {
            counts,
            ids: capture.then(|| Identities::capture(design)),
        }
    }
}

/// Only skip the identity index for edits known to leave every row in
/// place. New edit variants and a jump across unknown steps take the full path.
fn keeps_rows(edit: &Edit) -> bool {
    match edit {
        Edit::Batch(edits) => edits.iter().all(keeps_rows),
        Edit::RetargetAngles { .. }
        | Edit::SetConstraint { .. }
        | Edit::SetIndices { .. }
        | Edit::SetTierTarget { .. }
        | Edit::SetTierMeetPick { .. }
        | Edit::SetTierRelation { .. }
        | Edit::SetTierNote { .. }
        | Edit::SetCheaterOffset { .. }
        | Edit::ModifyTier { .. }
        | Edit::ModifyConcaveTier { .. }
        | Edit::RestoreConcaveIndices { .. } => true,
        _ => false,
    }
}

/// IDs form a prefix of each list. Only the shared unidentified suffix
/// is eligible for positional fallback.
fn unidentified_rows(before: usize, after: usize, identified: usize) -> Vec<Option<usize>> {
    (0..before)
        .map(|index| (identified..after).contains(&index).then_some(index))
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Rows {
    Unchanged(usize),
    Mapped(Vec<Option<usize>>),
}

impl Rows {
    fn map(&self, index: usize) -> Option<usize> {
        match self {
            Self::Unchanged(count) => (index < *count).then_some(index),
            Self::Mapped(rows) => rows.get(index).copied().flatten(),
        }
    }

    fn extend(&mut self, later: &Self) {
        match self {
            Self::Unchanged(count) => match later {
                Self::Unchanged(next) => *count = (*count).min(*next),
                Self::Mapped(rows) => *self = Self::Mapped(rows[..rows.len().min(*count)].to_vec()),
            },
            Self::Mapped(rows) => {
                for row in rows {
                    *row = row.and_then(|index| later.map(index));
                }
            }
        }
    }
}

/// Selection mapping for one command. A row survives only within its own
/// tier kind. A row without an ID can keep its position only if the resulting
/// row also lacks an ID.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TierIndexMap {
    flat: Rows,
    concave: Rows,
}

impl Default for TierIndexMap {
    /// Identity before any step has been taken.
    fn default() -> Self {
        Self {
            flat: Rows::Unchanged(usize::MAX),
            concave: Rows::Unchanged(usize::MAX),
        }
    }
}

impl TierIndexMap {
    pub(super) fn between(before: &TierRows, after: &Design) -> Self {
        let (flats, concaves) = before.counts;
        let Some(old) = &before.ids else {
            return Self {
                flat: Rows::Unchanged(flats.min(after.tiers.len())),
                concave: Rows::Unchanged(concaves.min(after.concave_tiers.len())),
            };
        };
        let new = Identities::capture(after);
        let mut flat = unidentified_rows(flats, after.tiers.len(), old.flat_ids.max(new.flat_ids));
        let mut concave = unidentified_rows(
            concaves,
            after.concave_tiers.len(),
            old.concave_ids.max(new.concave_ids),
        );
        for (id, from) in &old.positions {
            match (from, new.positions.get(id)) {
                (Some(Row::Flat(i)), Some(Some(Row::Flat(j)))) => flat[*i] = Some(*j),
                (Some(Row::Concave(i)), Some(Some(Row::Concave(j)))) => concave[*i] = Some(*j),
                _ => {}
            }
        }
        Self {
            flat: Rows::Mapped(flat),
            concave: Rows::Mapped(concave),
        }
    }

    /// The new position of a concave tier, if it survives.
    #[must_use]
    pub fn map_concave(&self, index: usize) -> Option<usize> {
        self.concave.map(index)
    }

    /// The new position of a flat tier, if it survives.
    #[must_use]
    pub fn map(&self, index: usize) -> Option<usize> {
        self.flat.map(index)
    }

    /// Follow the surviving flat tiers of a selection.
    #[must_use]
    pub fn remap(&self, selection: &BTreeSet<usize>) -> BTreeSet<usize> {
        selection
            .iter()
            .filter_map(|&index| self.map(index))
            .collect()
    }

    pub(super) fn renumber(&self, selection: &mut BTreeSet<usize>) {
        if let Rows::Unchanged(count) = &self.flat {
            // A drag needs only to prune stale rows. Keep the existing tree.
            selection.retain(|index| index < count);
        } else {
            *selection = self.remap(selection);
        }
    }

    /// Compose two separate commands. Rows removed by the first stay
    /// deselected even if the second command restores them. For one jump,
    /// use the map returned by [`super::EditorSession::jump_to_mapped`].
    pub fn extend(&mut self, later: &Self) {
        self.flat.extend(&later.flat);
        self.concave.extend(&later.concave);
    }

    /// Follow a row in a combined table. Concave rows follow all the flat
    /// rows, so their starting offset can change with the flat tier count.
    #[must_use]
    pub fn map_table_row(
        &self,
        row: usize,
        flat_before: usize,
        flat_after: usize,
        concave_after: usize,
    ) -> Option<usize> {
        if row < flat_before {
            return self.map(row).filter(|&mapped| mapped < flat_after);
        }
        let mapped = self.map_concave(row - flat_before)?;
        if mapped >= concave_after {
            return None;
        }
        flat_after
            .checked_add(mapped)
            .filter(|&row| row < usize::MAX)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{EditorSession, test_support::tier_with_indices};
    use pleochroma::geometry::meet_solver::MeetConstraint;
    use pleochroma_cut_core::{ConstraintTier, ScheduleState, design::ConcaveTier};
    use std::time::Duration;

    mod replay;

    fn tier(name: &str) -> ConstraintTier {
        tier_with_indices(name, -40.0, &[0.0], MeetConstraint::ScaleReference(0.5))
    }

    fn groove(number: usize) -> ConcaveTier {
        let mut tier = Design::concave_fixture().concave_tiers.remove(0);
        tier.name = format!("Groove{number}");
        tier
    }

    fn session(flat: usize, concave: usize) -> EditorSession {
        let mut session = EditorSession::fresh();
        // Keep the IDs used by the explicit restoration edits below the counter.
        session.design.next_tier_id = 100;
        for index in 0..flat {
            let tier = tier(&format!("P{}", index + 1));
            session.apply(Edit::AddTier { index, tier }).unwrap();
        }
        for index in 0..concave {
            session
                .apply(Edit::AddConcaveTier {
                    index,
                    tier: groove(index + 1),
                })
                .unwrap();
        }
        session
    }

    fn mapped(session: &mut EditorSession, edit: Edit) -> TierIndexMap {
        session.try_apply_mapped(edit, None).unwrap().1
    }

    #[test]
    fn an_insertion_pushes_the_rows_at_and_after_it_down() {
        let map = mapped(
            &mut session(4, 0),
            Edit::AddTier {
                index: 2,
                tier: tier("New"),
            },
        );
        assert_eq!(
            [0, 1, 2, 3].map(|index| map.map(index)),
            [Some(0), Some(1), Some(3), Some(4)]
        );
    }

    #[test]
    fn a_removal_drops_its_row_and_pulls_later_rows_up() {
        let map = mapped(&mut session(4, 0), Edit::RemoveTier { index: 1 });
        assert_eq!(
            [0, 1, 2, 3].map(|index| map.map(index)),
            [Some(0), None, Some(1), Some(2)]
        );
    }

    #[test]
    fn a_move_follows_remove_then_insert() {
        let down = mapped(&mut session(5, 0), Edit::MoveTier { from: 0, to: 2 });
        assert_eq!(
            [0, 1, 2, 3, 4].map(|index| down.map(index)),
            [Some(2), Some(0), Some(1), Some(3), Some(4)]
        );
        let up = mapped(&mut session(5, 0), Edit::MoveTier { from: 3, to: 1 });
        assert_eq!(
            [0, 1, 2, 3, 4].map(|index| up.map(index)),
            [Some(0), Some(2), Some(3), Some(1), Some(4)]
        );
    }

    #[test]
    fn a_batch_composes_its_parts_in_order() {
        let batch = Edit::Batch(vec![
            Edit::AddTier {
                index: 1,
                tier: tier("New"),
            },
            Edit::RestoreTierId {
                index: 1,
                id: TierId(9),
            },
        ]);
        let map = mapped(&mut session(3, 0), batch);
        assert_eq!([0, 1, 2].map(|i| map.map(i)), [Some(0), Some(2), Some(3)]);
    }

    #[test]
    fn the_undo_of_a_removal_pushes_rows_down_like_an_insertion() {
        let edit = Edit::InsertTier {
            index: 1,
            tier: tier("New"),
            id: TierId(9),
        };
        let map = mapped(&mut session(3, 0), edit);
        assert_eq!([0, 1, 2].map(|i| map.map(i)), [Some(0), Some(2), Some(3)]);
    }

    #[test]
    fn tier_index_map_is_identity_for_concave_edits() {
        let edits = [
            Edit::AddConcaveTier {
                index: 0,
                tier: groove(9),
            },
            Edit::RemoveConcaveTier { index: 0 },
            Edit::ModifyConcaveTier {
                index: 0,
                tier: groove(9),
            },
            Edit::MoveConcaveTier { from: 0, to: 1 },
            Edit::RestoreConcaveTierId {
                index: 0,
                id: TierId(90),
            },
            Edit::RestoreConcaveIndices {
                tiers: vec![(0, vec![1.0])],
            },
        ];
        for edit in edits {
            let map = mapped(&mut session(4, 2), edit);
            assert_eq!(
                [0, 1, 2, 3].map(|index| map.map(index)),
                [Some(0), Some(1), Some(2), Some(3)]
            );
        }
    }

    #[test]
    fn edits_that_do_not_move_rows_leave_the_selection_alone() {
        let edit = Edit::RetargetAngles {
            changes: vec![(1, -40.0, -41.0)],
        };
        let map = mapped(&mut session(5, 0), edit);
        let selection = BTreeSet::from([0, 2, 4]);
        assert_eq!(map.remap(&selection), selection);
    }

    #[test]
    fn relation_edits_move_no_rows_and_leave_a_batch_to_its_other_parts() {
        let mut session = session(4, 0);
        let relation = session.design.parse_relation("P1 - 2").unwrap();
        for relation in [Some(relation), None] {
            let map = mapped(&mut session, Edit::SetTierRelation { index: 1, relation });
            assert_eq!(
                [0, 1, 2, 3].map(|index| map.map(index)),
                [Some(0), Some(1), Some(2), Some(3)]
            );
        }
        let batch = Edit::Batch(vec![
            Edit::RemoveTier { index: 0 },
            Edit::SetTierRelation {
                index: 0,
                relation: None,
            },
            Edit::RetargetAngles {
                changes: vec![(0, session.design.tiers[1].angle_deg, -41.0)],
            },
        ]);
        let map = mapped(&mut session, batch);
        assert_eq!(
            [0, 1, 2].map(|index| map.map(index)),
            [None, Some(0), Some(1)]
        );
    }

    #[test]
    fn remapping_a_selection_drops_removed_rows_and_renumbers_the_rest() {
        let map = mapped(&mut session(2, 0), Edit::RemoveTier { index: 0 });
        assert_eq!(map.remap(&BTreeSet::from([0, 1])), BTreeSet::from([0]));
    }

    #[test]
    fn replacing_the_schedule_keeps_the_selected_tiers_by_id() {
        let mut session = session(3, 2);
        session.multi_selected.extend([1, 2]);
        session.selected_concave = Some(1);
        let mut state = ScheduleState::of(&session.design);
        state.tiers.rotate_right(1);
        state.tier_ids.rotate_right(1);
        let map = mapped(&mut session, Edit::ReplaceSchedule(Box::new(state)));
        assert_eq!(session.multi_selected, BTreeSet::from([0, 2]));
        assert_eq!([0, 1, 2].map(|i| map.map(i)), [Some(1), Some(2), Some(0)]);
        assert_eq!(session.selected_concave, Some(1));
        assert_eq!(map.map_concave(1), Some(1));

        let (_, undo) = session.undo_mapped().unwrap().unwrap();
        assert_eq!(session.multi_selected, BTreeSet::from([1, 2]));
        assert_eq!([0, 1, 2].map(|i| undo.map(i)), [Some(2), Some(0), Some(1)]);
        let (_, redo) = session.redo_mapped().unwrap().unwrap();
        assert_eq!(session.multi_selected, BTreeSet::from([0, 2]));
        assert_eq!(redo, map);
    }

    #[test]
    fn concave_edits_renumber_the_concave_list_only() {
        for edit in [
            Edit::AddConcaveTier {
                index: 1,
                tier: groove(9),
            },
            Edit::InsertConcaveTier {
                index: 1,
                tier: groove(9),
                id: TierId(9),
            },
        ] {
            let map = mapped(&mut session(1, 3), edit);
            assert_eq!(
                [0, 1, 2].map(|index| map.map_concave(index)),
                [Some(0), Some(2), Some(3)]
            );
        }
        let remove = mapped(&mut session(1, 2), Edit::RemoveConcaveTier { index: 0 });
        assert_eq!(
            [0, 1].map(|index| remove.map_concave(index)),
            [None, Some(0)]
        );
        let mv = mapped(&mut session(1, 3), Edit::MoveConcaveTier { from: 0, to: 1 });
        assert_eq!(
            [0, 1, 2].map(|index| mv.map_concave(index)),
            [Some(1), Some(0), Some(2)]
        );
        let flat = mapped(&mut session(1, 1), Edit::RemoveTier { index: 0 });
        assert_eq!(flat.map_concave(0), Some(0));
    }

    #[test]
    fn two_changes_extended_into_one_map_move_a_row_like_the_changes_in_turn() {
        let mut session = session(4, 3);
        let first = mapped(&mut session, Edit::MoveTier { from: 3, to: 0 });
        let second = mapped(&mut session, Edit::RemoveTier { index: 2 });
        let mut both = first.clone();
        both.extend(&second);
        assert_eq!(
            [0, 1, 2, 3].map(|index| both.map(index)),
            [Some(1), None, Some(2), Some(0)]
        );
        for index in 0..4 {
            assert_eq!(
                both.map(index),
                first.map(index).and_then(|moved| second.map(moved))
            );
        }
        let mut concave = mapped(&mut session, Edit::RemoveConcaveTier { index: 0 });
        concave.extend(&mapped(&mut session, Edit::RemoveConcaveTier { index: 0 }));
        assert_eq!(
            [0, 1, 2].map(|index| concave.map_concave(index)),
            [None, None, Some(0)]
        );
    }

    #[test]
    fn a_table_row_follows_its_tier_whether_it_is_flat_or_concave() {
        let mut session = session(4, 2);
        let mut map = mapped(&mut session, Edit::RemoveTier { index: 1 });
        map.extend(&mapped(
            &mut session,
            Edit::AddConcaveTier {
                index: 0,
                tier: groove(9),
            },
        ));
        let after = |row| map.map_table_row(row, 4, 3, 3);
        assert_eq!([0, 1, 2, 3].map(after), [Some(0), None, Some(1), Some(2)]);
        assert_eq!([4, 5].map(after), [Some(4), Some(5)]);
        assert_eq!(after(6), None);
        assert_eq!(map.map_table_row(4, 4, usize::MAX, 3), None);
        assert_eq!(map.map_table_row(4, 4, usize::MAX - 1, 3), None);
    }

    #[test]
    fn a_table_row_that_lands_outside_the_new_table_is_dropped() {
        let map = mapped(
            &mut session(3, 0),
            Edit::AddTier {
                index: 0,
                tier: tier("New"),
            },
        );
        assert_eq!(map.map_table_row(2, 3, 4, 0), Some(3));
        assert_eq!(map.map_table_row(2, 3, 3, 0), None);
    }

    #[test]
    fn only_a_still_unidentified_row_can_keep_its_old_position() {
        let mut session = session(3, 2);
        let mut state = ScheduleState::of(&session.design);
        state.tier_ids.swap(0, 2);
        state.tiers.swap(0, 2);
        session.design.tier_ids.pop();
        session.design.concave_tier_ids.pop();
        let before = TierRows::capture(&session.design, None);
        let unchanged = TierIndexMap::between(&before, &session.design);
        assert_eq!(unchanged.map(2), Some(2));
        assert_eq!(unchanged.map_concave(1), Some(1));
        let mut moved = session.design.clone();
        moved.concave_tiers.reverse();
        moved.concave_tier_ids.insert(0, TierId(90));
        let map = TierIndexMap::between(&before, &moved);
        assert_eq!(map.map_concave(0), Some(1));
        assert_eq!(map.map_concave(1), None);

        let mut shorter = session.design.clone();
        shorter.tiers.pop();
        shorter.concave_tiers.pop();
        let map = TierIndexMap::between(&before, &shorter);
        assert_eq!(map.map(2), None);
        assert_eq!(map.map_concave(1), None);

        session.multi_selected.extend([1, 2]);
        let map = mapped(&mut session, Edit::ReplaceSchedule(Box::new(state)));
        assert_eq!(map.map(0), Some(2));
        assert_eq!(map.map(2), None, "P1 now occupies the unidentified row");
        assert_eq!(session.multi_selected, BTreeSet::from([1]));
    }

    #[test]
    fn duplicates_and_cross_kind_transfers_never_select_a_different_tier() {
        let design = session(3, 2).design;
        let before = TierRows::capture(&design, None);
        let mut swapped = design.clone();
        std::mem::swap(&mut swapped.tier_ids[0], &mut swapped.concave_tier_ids[1]);
        let map = TierIndexMap::between(&before, &swapped);
        assert_eq!(map.map(0), None);
        assert_eq!(map.map_concave(1), None);
        assert_eq!(map.map(1), Some(1));

        let mut repeated = design.clone();
        repeated.tier_ids[1] = repeated.tier_ids[0];
        repeated.concave_tier_ids[1] = repeated.tier_ids[2];
        for map in [
            TierIndexMap::between(&before, &repeated),
            TierIndexMap::between(&TierRows::capture(&repeated, None), &design),
        ] {
            assert_eq!([0, 1, 2].map(|i| map.map(i)), [None; 3]);
            assert_eq!(map.map_concave(0), Some(0));
            assert_eq!(map.map_concave(1), None);
        }
    }

    fn assert_source_bounds(mut session: EditorSession, edit: Edit, expected: usize) {
        let stale = [2, 3, usize::MAX];
        session.multi_selected.extend(stale);
        session.multi_selected.insert(1);
        session.selected_concave = Some(1);
        let (change, map) = session.try_apply_mapped(edit, None).unwrap();
        let table =
            |row| map.map_table_row(row, 2, change.tier_count_after, change.concave_count_after);
        assert_eq!(map.map(1), Some(expected));
        assert_eq!(map.map_concave(1), Some(1));
        assert_eq!(table(3), Some(change.tier_count_after + 1));
        assert_eq!(session.multi_selected, BTreeSet::from([expected]));
        assert_eq!(session.selected_concave, Some(1));
        for row in stale {
            assert_eq!(map.map(row), None);
            assert_eq!(map.map_concave(row), None);
        }
        assert_eq!([4, 5, usize::MAX].map(table), [None; 3]);
    }

    #[test]
    fn an_insert_rejects_stale_rows_even_when_both_lists_grow() {
        let edit = Edit::Batch(vec![
            Edit::AddTier {
                index: 0,
                tier: tier("New"),
            },
            Edit::AddConcaveTier {
                index: 2,
                tier: groove(9),
            },
            Edit::AddConcaveTier {
                index: 3,
                tier: groove(10),
            },
        ]);
        assert_source_bounds(session(2, 2), edit, 2);
    }

    #[test]
    fn a_larger_replacement_does_not_promote_a_stale_row() {
        let session = session(2, 2);
        let mut state = ScheduleState::of(&session.design);
        for name in ["New", "Extra"] {
            state.tiers.insert(0, tier(name));
            state.tier_ids.insert(0, TierId(state.next_tier_id));
            state.next_tier_id += 1;
        }
        assert_source_bounds(session, Edit::ReplaceSchedule(Box::new(state)), 3);
    }

    #[test]
    fn nonstructural_maps_are_bounded_by_the_original_lists() {
        let edit = Edit::RetargetAngles {
            changes: vec![(1, -40.0, -41.0)],
        };
        assert_source_bounds(session(2, 2), edit, 1);
        for row in [2, 3, usize::MAX] {
            let mut session = session(2, 2);
            session.selected_concave = Some(row);
            session
                .apply(Edit::AddConcaveTier {
                    index: 2,
                    tier: groove(9),
                })
                .unwrap();
            assert_eq!(session.selected_concave, None);
        }
    }

    #[test]
    fn refusal_leaves_pending_selections_including_stale_rows_untouched() {
        let mut session = session(2, 2);
        let selection = BTreeSet::from([1, 2, 3, usize::MAX]);
        session.multi_selected.clone_from(&selection);
        session.selected_concave = Some(usize::MAX);
        let edit = Edit::RemoveTier { index: 9 };
        assert!(session.try_apply_mapped(edit.clone(), None).is_err());
        assert!(
            session
                .try_apply_coalescing(edit, 1, Duration::ZERO)
                .is_err()
        );
        assert_eq!(session.multi_selected, selection);
        assert_eq!(session.selected_concave, Some(usize::MAX));
    }
}
