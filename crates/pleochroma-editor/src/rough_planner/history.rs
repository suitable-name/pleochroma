//! The model history of the Rough Planner: the model, its settings, the layouts changed by
//! hand, the undo and redo stacks and the result bookkeeping the caller applies.

mod model_edit;

use super::{base::blank_model, cuts::replaced_scan_model};
use pleochroma_cut_core::rough_plan::{
    RoughBase, RoughLayout, RoughModel,
    job::locks_of,
    orientation::{PlanSettingsOverrides, StoneChoice},
    shape::hull::SourceFrame,
};
use std::collections::BTreeMap;

/// How many earlier models the undo and redo stacks each keep.
pub const UNDO_CAP: usize = 100;

/// The layouts the cutter changed on the shown results, by result index.
///
/// A layout here is a stone re-fitted to its piece or a stone turned by hand: the whole
/// layout as it is now. A result that is not in the map is as the planner made it.
pub type LayoutEdits = BTreeMap<u32, RoughLayout>;

/// One undo step of the model, its settings and the layouts changed by hand.
///
/// It holds the rough model and the orientation settings beside it (the plan's rule, the
/// rules and Reasons of the designs, the choices of the stones) and the layouts the cutter
/// changed, so a rule edit, an override and a re-fit are undone and redone like any edit of
/// the rough.
type UndoEntry = (
    RoughModel,
    PlanSettingsOverrides,
    LayoutEdits,
    Option<SourceFrame>,
);

/// What a history change asks the caller to do with the results on screen and the opens in
/// flight.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum HistoryEffect {
    /// Nothing changed: no step was recorded and nothing needs noting.
    None,
    /// A change of the model alone: an open in flight no longer belongs to the model.
    OpenRetired,
    /// A change of the settings or of the changed layouts: the results' content was edited.
    ResultsEdited,
}

/// The model being edited, with its undo and redo history.
#[derive(Debug, Clone)]
pub struct ModelHistory {
    /// The model being edited, including edits that are not committed yet.
    pub model: RoughModel,
    /// A frame owned by this model when its normalized hull came from a saved plan.
    pub source_frame: Option<SourceFrame>,
    /// The orientation settings and overrides of the plan, edited beside the model (the
    /// default for a plan that never used the crystal axis).
    pub overrides: PlanSettingsOverrides,
    /// The layouts the cutter changed, edited beside the model (empty for results as planned).
    pub edits: BTreeMap<u32, RoughLayout>,
    /// Earlier committed entries, oldest first (at most [`UNDO_CAP`]).
    undo: Vec<UndoEntry>,
    /// Entries undone, most recently undone last.
    redo: Vec<UndoEntry>,
    /// The entry as of the last commit, undo or redo: what [`ModelHistory::commit`] compares the
    /// live model and settings against.
    committed: UndoEntry,
    /// Bumped on every model change (live or committed); older shape results are stale.
    pub revision: u64,
    /// The strongest result effect since the caller last asked for it.
    effect: HistoryEffect,
}

impl Default for ModelHistory {
    fn default() -> Self {
        let model = blank_model();
        let committed = (
            model.clone(),
            PlanSettingsOverrides::default(),
            LayoutEdits::new(),
            None,
        );
        Self {
            model,
            source_frame: None,
            overrides: PlanSettingsOverrides::default(),
            edits: LayoutEdits::new(),
            undo: Vec::new(),
            redo: Vec::new(),
            committed,
            revision: 0,
            effect: HistoryEffect::None,
        }
    }
}

impl ModelHistory {
    /// The strongest result effect since the last call, clearing it.
    pub const fn take_effect(&mut self) -> HistoryEffect {
        std::mem::replace(&mut self.effect, HistoryEffect::None)
    }

    /// Records the result effect of a history change.
    fn note(&mut self, effect: HistoryEffect) {
        self.effect = self.effect.max(effect);
    }

    /// Whether the live model or settings differ from the last committed entry.
    fn is_dirty(&self) -> bool {
        self.model != self.committed.0
            || self.overrides != self.committed.1
            || self.edits != self.committed.2
            || self.source_frame != self.committed.3
    }

    /// Whether the live settings or changed layouts differ from the committed ones.
    fn content_changed(&self) -> bool {
        self.overrides != self.committed.1 || self.edits != self.committed.2
    }

    /// Whether the live model differs from the last committed model.
    #[must_use]
    pub fn model_differs_from_committed(&self) -> bool {
        self.model != self.committed.0
    }

    /// Makes the current model and settings an undo step if they differ from the last
    /// committed ones.
    ///
    /// Committing an unchanged model (Enter followed by the focus-out that ends the same
    /// edit) does nothing. Returns whether a step was recorded.
    pub fn commit(&mut self) -> bool {
        if !self.is_dirty() {
            return false;
        }
        if self.undo.len() >= UNDO_CAP {
            self.undo.remove(0);
        }
        let live = (
            self.model.clone(),
            self.overrides.clone(),
            self.edits.clone(),
            self.source_frame,
        );
        self.note(if self.content_changed() {
            HistoryEffect::ResultsEdited
        } else {
            HistoryEffect::OpenRetired
        });
        let previous = std::mem::replace(&mut self.committed, live);
        self.undo.push(previous);
        self.redo.clear();
        true
    }

    /// Steps back to the previous committed entry (committing pending edits first).
    /// Returns whether the model or the settings changed.
    pub fn undo_step(&mut self) -> bool {
        self.commit();
        let Some(previous) = self.undo.pop() else {
            return false;
        };
        if self.redo.len() >= UNDO_CAP {
            self.redo.remove(0);
        }
        self.note(
            if self.overrides != previous.1 || self.edits != previous.2 {
                HistoryEffect::ResultsEdited
            } else {
                HistoryEffect::OpenRetired
            },
        );
        let current = std::mem::replace(&mut self.committed, previous.clone());
        self.redo.push(current);
        (self.model, self.overrides, self.edits, self.source_frame) = previous;
        self.revision += 1;
        true
    }

    /// Steps forward to the entry that was undone. Returns whether anything changed.
    ///
    /// Refused while a live edit is pending: redoing would silently throw that edit away,
    /// so the edit has to be committed (or undone) first.
    pub fn redo_step(&mut self) -> bool {
        if self.is_dirty() {
            return false;
        }
        let Some(next) = self.redo.pop() else {
            return false;
        };
        if self.undo.len() >= UNDO_CAP {
            self.undo.remove(0);
        }
        self.note(if self.overrides != next.1 || self.edits != next.2 {
            HistoryEffect::ResultsEdited
        } else {
            HistoryEffect::OpenRetired
        });
        let current = std::mem::replace(&mut self.committed, next.clone());
        self.undo.push(current);
        (self.model, self.overrides, self.edits, self.source_frame) = next;
        self.revision += 1;
        true
    }

    /// Replaces the model (a reset, or a rough picked anew) as one undo step. The settings go
    /// back to the default: they belonged to the old rough.
    pub fn replace_model(&mut self, model: RoughModel) {
        self.replace_model_with(model, PlanSettingsOverrides::default(), None);
    }

    /// Replaces the model and the settings (a plan loaded from the library or a file) as one
    /// undo step.
    pub fn replace_model_with(
        &mut self,
        model: RoughModel,
        overrides: PlanSettingsOverrides,
        source_frame: Option<SourceFrame>,
    ) {
        self.model = model;
        self.source_frame = source_frame;
        self.overrides = overrides;
        self.edits.clear();
        self.revision += 1;
        self.commit();
    }

    /// Makes `base` the model's base as one undo step: a different base starts a fresh
    /// model (see [`replaced_scan_model`]), because the cuts, the inclusions and the
    /// crystal orientation were placed against the geometry that is gone, and it drops a
    /// frame kept for a saved plan's normalized hull; the old model stays in the undo
    /// history. A base equal to the current one changes nothing. Returns whether the model
    /// changed.
    pub fn replace_base(&mut self, base: RoughBase) -> bool {
        let replaced = replaced_scan_model(&self.model, base);
        let changed = replaced != self.model;
        if changed {
            self.model = replaced;
            self.source_frame = None;
        }
        self.commit();
        changed
    }

    /// Edits the orientation settings through `edit` and records the change as one undo step.
    /// Returns whether anything changed.
    pub fn edit_overrides(&mut self, edit: impl FnOnce(&mut PlanSettingsOverrides)) -> bool {
        self.edit_stones(|overrides, _| edit(overrides))
    }

    /// Edits the orientation settings and the changed layouts through `edit` and records the
    /// change as one undo step. Returns whether anything changed.
    pub fn edit_stones(
        &mut self,
        edit: impl FnOnce(&mut PlanSettingsOverrides, &mut LayoutEdits),
    ) -> bool {
        self.commit();
        edit(&mut self.overrides, &mut self.edits);
        if self.overrides == self.committed.1 && self.edits == self.committed.2 {
            return false;
        }
        self.revision += 1;
        self.commit()
    }

    /// Replace the rule keys when a search has translated loaded source IDs to the local catalogue.
    pub fn adopt_local_design_rules(&mut self, local: &PlanSettingsOverrides) {
        self.overrides.designs.clone_from(&local.designs);
        self.committed.1.designs.clone_from(&local.designs);
        for entry in self.undo.iter_mut().chain(self.redo.iter_mut()) {
            entry.1.designs.clone_from(&local.designs);
        }
    }

    /// The shown results are new (a plan finished, or a saved plan was opened): the choices for
    /// their stones are `stones`, no layout was changed by hand, and the history of the model
    /// keeps no choice or change for results that are gone.
    pub fn reset_stone_choices(&mut self, stones: &BTreeMap<(u32, u32), StoneChoice>) {
        self.overrides.stones.clone_from(stones);
        self.edits.clear();
        self.committed.1.stones.clone_from(stones);
        self.committed.2.clear();
        for entry in self.undo.iter_mut().chain(self.redo.iter_mut()) {
            entry.1.stones.clone_from(stones);
            entry.2.clear();
        }
    }

    /// The shown results are new (a plan finished with `layouts`, or a saved plan was opened):
    /// fresh results carry as their choices only the locked stones at the end of each layout,
    /// with the `reasons` the cutter gave them before the plan ran ([`locks_of`]); opened
    /// results keep the choices their file brought. Neither keeps a layout changed by hand, and
    /// the history keeps no choice or changed layout for results that are gone.
    pub fn reset_for_shown(&mut self, fresh: bool, layouts: &[RoughLayout], reasons: &[String]) {
        let stones = if fresh {
            locks_of(layouts, reasons)
        } else {
            self.overrides.stones.clone()
        };
        self.reset_stone_choices(&stones);
    }

    /// Whether the window's Undo has anything to undo.
    #[must_use]
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty() || self.is_dirty()
    }

    /// Whether the window's Redo has anything to redo (not while a live edit is pending,
    /// see [`ModelHistory::redo_step`]).
    #[must_use]
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty() && !self.is_dirty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_cut_core::rough_plan::{BoxFace, PlacedStone, RoughCut};

    fn block(x: f64) -> RoughModel {
        RoughModel::new(
            RoughBase::Block {
                x_mm: x,
                y_mm: 8.0,
                z_mm: 6.0,
            },
            Vec::new(),
        )
    }

    fn edit(session: &mut ModelHistory, x: f64) {
        session.model = block(x);
        session.commit();
    }

    #[test]
    fn committing_the_same_model_twice_records_one_step() {
        let mut session = ModelHistory::default();
        assert!(session.undo.is_empty() && !session.can_undo());
        session.model = block(10.0);
        assert!(session.commit());
        // Enter and then the focus-out that follows it commit the same edit.
        assert!(!session.commit());
        assert_eq!(session.undo.len(), 1);
        assert_eq!(session.undo[0].0, blank_model());
    }

    #[test]
    fn a_live_edit_is_not_a_step_until_it_is_committed() {
        let mut session = ModelHistory::default();
        edit(&mut session, 10.0);
        session.model = block(11.0);
        session.model = block(12.0);
        assert_eq!(session.undo.len(), 1, "typing alone records nothing");
        assert!(session.can_undo());
        assert!(session.commit());
        assert_eq!(session.undo.len(), 2);
        assert_eq!(session.undo[1].0, block(10.0));
    }

    #[test]
    fn undo_and_redo_walk_the_committed_models() {
        let mut session = ModelHistory::default();
        edit(&mut session, 10.0);
        edit(&mut session, 11.0);
        edit(&mut session, 12.0);

        assert!(session.undo_step());
        assert_eq!(session.model, block(11.0));
        assert!(session.undo_step());
        assert_eq!(session.model, block(10.0));
        assert!(session.can_redo());
        assert!(session.redo_step());
        assert_eq!(session.model, block(11.0));
        assert!(session.redo_step());
        assert_eq!(session.model, block(12.0));
        assert!(!session.redo_step(), "nothing left to redo");
        assert!(!session.can_redo());
    }

    #[test]
    fn undo_first_commits_the_pending_edit_and_a_new_edit_clears_redo() {
        let mut session = ModelHistory::default();
        edit(&mut session, 10.0);
        session.model = block(11.0);
        assert!(session.undo_step());
        assert!(
            session.model == block(10.0),
            "undo returns to before the pending edit"
        );
        assert!(session.can_redo());
        edit(&mut session, 13.0);
        assert!(!session.can_redo(), "a new edit ends the redo branch");
    }

    #[test]
    fn a_pending_live_edit_blocks_redo_and_keeps_the_redo_stack() {
        let mut session = ModelHistory::default();
        edit(&mut session, 10.0);
        edit(&mut session, 11.0);
        assert!(session.undo_step());
        assert!(session.can_redo());
        // A live edit that is not committed yet.
        session.model = block(20.0);
        assert!(!session.can_redo(), "redo would discard the live edit");
        assert!(!session.redo_step());
        assert_eq!(session.model, block(20.0), "the live edit survives");
        assert_eq!(session.redo.len(), 1, "the redo stack is untouched");
        // Back to the committed model, redo works again.
        session.model = block(10.0);
        assert!(session.can_redo());
        assert!(session.redo_step());
        assert_eq!(session.model, block(11.0));
    }

    #[test]
    fn undo_on_an_empty_history_does_nothing() {
        let mut session = ModelHistory::default();
        assert!(!session.undo_step());
        assert!(!session.can_undo());
        assert_eq!(session.model, blank_model());
    }

    #[test]
    fn the_history_keeps_at_most_the_cap_and_drops_the_oldest() {
        let mut session = ModelHistory::default();
        for i in 1..=150_u32 {
            edit(&mut session, f64::from(i));
        }
        assert_eq!(session.undo.len(), UNDO_CAP);
        // The oldest kept model is the one 100 edits back: x = 150 - 100 = 50.
        assert_eq!(session.undo[0].0, block(50.0));
        assert_eq!(session.undo[UNDO_CAP - 1].0, block(149.0));
        for _ in 0..UNDO_CAP {
            assert!(session.undo_step());
        }
        assert_eq!(session.model, block(50.0));
        assert!(!session.undo_step());
        assert_eq!(session.redo.len(), UNDO_CAP);
    }

    #[test]
    fn replacing_the_model_is_one_undo_step_and_bumps_the_revision() {
        let mut session = ModelHistory::default();
        edit(&mut session, 10.0);
        let before = session.revision;
        let shaped = RoughModel::new(
            RoughBase::Block {
                x_mm: 20.0,
                y_mm: 8.0,
                z_mm: 6.0,
            },
            vec![RoughCut::Edge {
                faces: [BoxFace::Top, BoxFace::Front],
                setbacks_mm: [1.0, 1.0],
            }],
        );
        session.replace_model(shaped.clone());
        assert!(session.revision > before);
        assert_eq!(session.undo.len(), 2);
        assert!(session.undo_step());
        assert_eq!(session.model, block(10.0));
        assert!(session.redo_step());
        assert_eq!(session.model, shaped);
    }

    #[test]
    fn a_changed_layout_is_one_undo_step_and_undo_brings_the_planned_one_back() {
        use pleochroma_cut_core::rough_plan::{CutOrder, CutPlan};
        let changed = RoughLayout {
            cut_order: CutOrder::Xyz,
            stones: Vec::new(),
            cut_plan: CutPlan { slabs: Vec::new() },
            total_carat: 2.5,
            total_volume_mm3: 10.0,
            yield_fraction: 0.2,
            exact_fit: true,
        };
        let mut session = ModelHistory::default();
        edit(&mut session, 10.0);
        let before = session.undo.len();
        assert!(session.edit_stones(|_, edits| {
            edits.insert(1, changed.clone());
        }));
        assert_eq!(session.undo.len(), before + 1);
        assert_eq!(session.edits.get(&1), Some(&changed));
        // The same edit again changes nothing.
        assert!(!session.edit_stones(|_, edits| {
            edits.insert(1, changed.clone());
        }));
        assert_eq!(session.undo.len(), before + 1);

        assert!(session.undo_step());
        assert!(session.edits.is_empty());
        assert!(session.redo_step());
        assert_eq!(session.edits.get(&1), Some(&changed));
    }

    #[test]
    fn new_results_drop_the_choices_and_the_changed_layouts_of_the_old_ones_from_the_history() {
        let lock = StoneChoice {
            locked: true,
            ..StoneChoice::default()
        };
        let mut session = ModelHistory::default();
        edit(&mut session, 10.0);
        session.edit_overrides(|overrides| overrides.set_stone_choice(0, 0, lock.clone()));
        edit(&mut session, 11.0);
        let fresh = BTreeMap::from([((0, 3), lock.clone())]);
        session.reset_stone_choices(&fresh);
        assert_eq!(session.overrides.stones, fresh);
        assert!(session.edits.is_empty());
        // Going back in time brings no choice for a stone of results that are gone.
        while session.undo_step() {
            assert_eq!(session.overrides.stones, fresh);
        }
    }

    #[test]
    fn a_settings_edit_is_one_undo_step_beside_the_model() {
        use pleochroma_cut_core::rough_plan::orientation::{RuleChoice, RuleSetting};
        let setting = || RuleSetting {
            choice: RuleChoice::Ignore,
            reason: "cut for color".to_string(),
            remembered_weight: None,
        };
        let mut session = ModelHistory::default();
        edit(&mut session, 10.0);
        let before = session.undo.len();
        assert!(session.edit_overrides(|overrides| overrides.set_plan(setting())));
        assert_eq!(session.undo.len(), before + 1);
        assert_eq!(session.model, block(10.0), "the model is untouched");
        // The same edit again changes nothing and records nothing.
        assert!(!session.edit_overrides(|overrides| overrides.set_plan(setting())));
        assert_eq!(session.undo.len(), before + 1);

        assert!(session.undo_step());
        assert!(session.overrides.is_default());
        assert_eq!(session.model, block(10.0));
        assert!(session.redo_step());
        assert_eq!(session.overrides.plan.reason, "cut for color");

        // A new rough drops the settings that belonged to the old one.
        session.replace_model(block(12.0));
        assert!(session.overrides.is_default());
    }

    /// Installing another base (a new scan, a unit correction or another base kind) starts a
    /// fresh model as one undo step. The cuts (millimetre depths and setbacks placed from the
    /// old surface), the inclusions (positions in the old rough's frame) and the crystal
    /// orientation (a direction of the old rough) were all placed against the geometry that
    /// is gone, so none of them is carried over, and a frame kept for a saved plan's
    /// normalized hull goes with it. A base equal to the current one (the same file read
    /// again in the same unit) changes nothing.
    #[test]
    fn a_replaced_scan_drops_cuts_inclusions_and_orientation() {
        use glam::DVec3;
        use pleochroma_cut_core::{
            crystal_axis::CrystalOrientation,
            rough_plan::{PrimitivePose, PrimitiveShape, import_hull, primitive_mesh},
        };
        let block = || RoughBase::Block {
            x_mm: 10.0,
            y_mm: 8.0,
            z_mm: 6.0,
        };
        let inclusion = primitive_mesh(
            PrimitiveShape::Box { size_mm: [2.0; 3] },
            PrimitivePose::at([5.0, 4.0, 3.0]),
        )
        .expect("a box");
        let previous = RoughModel::new(
            block(),
            vec![RoughCut::Face {
                normal: [0.0, 1.0, 0.0],
                depth_mm: 1.0,
            }],
        )
        .with_inclusions_added(&[inclusion], 0.0)
        .expect("the inclusion fits the block")
        .with_orientation(Some(CrystalOrientation::from_angles(10.0, 0.0, None)));
        assert_eq!(previous.cuts.len(), 1);
        assert_eq!(previous.inclusion_count(), 1);
        assert!(previous.orientation.is_some());

        let frame = SourceFrame {
            scale: 2.0,
            offset: DVec3::ZERO,
        };
        let mut session = ModelHistory {
            model: previous.clone(),
            source_frame: Some(frame),
            ..ModelHistory::default()
        };
        assert!(session.commit());

        // The corners of a cube as a second scan: a registered hull of its own.
        let cube: Vec<DVec3> = [0.0, 10.0]
            .iter()
            .flat_map(|&x| {
                [0.0, 10.0]
                    .iter()
                    .flat_map(move |&y| [0.0, 10.0].iter().map(move |&z| DVec3::new(x, y, z)))
            })
            .collect();
        let scan = import_hull(&cube).expect("a hull");
        let other_kind = super::super::base::switch_base_kind(&block(), 1);
        for new_base in [scan, other_kind] {
            assert!(
                session.replace_base(new_base),
                "a changed base is one undo step"
            );
            assert_eq!(session.model.base, new_base);
            assert_eq!(
                session.model.cuts,
                [] as [RoughCut; 0],
                "a cut entered on the old geometry must not clip the new one"
            );
            assert_eq!(
                session.model.inclusion_count(),
                0,
                "an inclusion placed in the old geometry's frame must not stay"
            );
            assert!(
                session.model.orientation.is_none(),
                "the crystal axis belonged to the old geometry"
            );
            assert!(
                session.source_frame.is_none(),
                "the frame of a saved plan's old hull goes with the old base"
            );
            // One undo brings back the old model with everything that belonged to it.
            assert!(session.undo_step());
            assert_eq!(session.model, previous);
            assert_eq!(session.source_frame, Some(frame));
        }

        // Reading the same file again in the same unit gives the same base: nothing is dropped
        // and no undo step is recorded.
        let steps = session.undo.len();
        assert!(!session.replace_base(block()));
        assert_eq!(session.model, previous);
        assert_eq!(session.source_frame, Some(frame));
        assert_eq!(session.undo.len(), steps);
        assert_eq!(
            replaced_scan_model(&previous, block()),
            previous,
            "an equal base keeps the model"
        );
    }

    #[test]
    fn a_model_edit_only_retires_an_open_while_a_settings_edit_marks_results_edited() {
        let mut session = ModelHistory::default();
        assert_eq!(session.take_effect(), HistoryEffect::None);
        edit(&mut session, 10.0);
        assert_eq!(session.take_effect(), HistoryEffect::OpenRetired);
        assert_eq!(session.take_effect(), HistoryEffect::None);
        session.edit_overrides(|overrides| {
            overrides.set_plan(pleochroma_cut_core::rough_plan::orientation::RuleSetting {
                choice: pleochroma_cut_core::rough_plan::orientation::RuleChoice::Ignore,
                reason: String::new(),
                remembered_weight: None,
            });
        });
        assert_eq!(session.take_effect(), HistoryEffect::ResultsEdited);
        assert!(session.undo_step());
        assert_eq!(session.take_effect(), HistoryEffect::ResultsEdited);
        assert!(session.undo_step());
        assert_eq!(session.take_effect(), HistoryEffect::OpenRetired);
    }

    fn placed_stone(entry_id: i64) -> PlacedStone {
        use pleochroma_cut_core::rough_plan::{Axis, fit::StonePose};

        PlacedStone {
            entry_id,
            piece_origin_mm: [0.0; 3],
            piece_size_mm: [2.0; 3],
            stone_size_mm: [1.5; 3],
            table_axis: Axis::Y,
            carat: 0.1,
            volume_mm3: 1.0,
            pose: StonePose {
                center_mm: [1.0; 3],
                axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
                mm_per_unit: 1.0,
            },
        }
    }

    /// One saw piece holding stone 1 with `extra` as its locked tail.
    fn scanned_layout(extra: &[PlacedStone]) -> RoughLayout {
        use pleochroma_cut_core::rough_plan::{BarCut, CutOrder, CutPlan, SlabCut};

        let mut layout = RoughLayout {
            cut_order: CutOrder::Xyz,
            stones: vec![placed_stone(1)],
            cut_plan: CutPlan {
                slabs: vec![SlabCut {
                    thickness_mm: 2.0,
                    bars: vec![BarCut {
                        width_mm: 2.0,
                        pieces_mm: vec![2.0],
                    }],
                }],
            },
            total_carat: 0.1,
            total_volume_mm3: 1.0,
            yield_fraction: 0.1,
            exact_fit: false,
        };
        pleochroma_cut_core::rough_plan::job::append_locked(&mut layout, extra, None);
        layout
    }

    #[test]
    fn new_results_keep_only_the_locked_tail_stones_of_a_fresh_plan_and_drop_changed_layouts() {
        // The plan on screen: locked and posed choices, and a layout changed by hand.
        let mut session = ModelHistory::default();
        edit(&mut session, 10.0);
        session.edit_overrides(|overrides| {
            overrides.set_stone_choice(
                0,
                0,
                StoneChoice {
                    locked: true,
                    reason: "old".into(),
                    ..StoneChoice::default()
                },
            );
            overrides.set_stone_choice(
                0,
                1,
                StoneChoice {
                    pose: 2,
                    ..StoneChoice::default()
                },
            );
        });
        assert!(session.edit_stones(|_, edits| {
            edits.insert(0, scanned_layout(&[]));
        }));

        // A fresh plan finished: each result lists the locked stone the run kept as its tail.
        let kept = placed_stone(7);
        let fresh = vec![scanned_layout(&[kept]), scanned_layout(&[kept])];
        session.reset_for_shown(true, &fresh, &["for the window".to_string()]);
        assert!(session.edits.is_empty(), "old changed layouts are gone");
        assert_eq!(session.overrides.stones.len(), 2);
        for result in [0_u32, 1_u32] {
            let choice = session
                .overrides
                .stone_choice(result, 1)
                .expect("the tail stone is locked");
            assert!(choice.locked);
            assert_eq!(choice.reason, "for the window");
            assert!(
                session.overrides.stone_choice(result, 0).is_none(),
                "the old plan's choices are gone"
            );
        }
        while session.undo_step() {
            assert!(session.edits.is_empty());
            assert!(session.overrides.stone_choice(0, 0).is_none());
        }

        // An opened plan keeps its own choices and only drops changed layouts.
        let mut session = ModelHistory::default();
        edit(&mut session, 10.0);
        session.edit_overrides(|overrides| {
            overrides.set_stone_choice(
                0,
                2,
                StoneChoice {
                    locked: true,
                    reason: "kept".into(),
                    ..StoneChoice::default()
                },
            );
        });
        assert!(session.edit_stones(|_, edits| {
            edits.insert(0, scanned_layout(&[]));
        }));
        session.reset_for_shown(false, &[scanned_layout(&[])], &[]);
        assert!(session.edits.is_empty());
        assert_eq!(
            session
                .overrides
                .stone_choice(0, 2)
                .map(|choice| choice.reason.as_str()),
            Some("kept")
        );
    }
}
