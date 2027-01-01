//! What the Optimize tab remembers between clicks: whether the cutter has taken the
//! "Vary anchored tiers" default into their own hands, the angle ranges they typed, the
//! last finished run (so a candidate can be previewed, compared and applied) and the
//! measured speed of the last run (so the next time estimate is better).
//!
//! Slint-free, so the rules are tested without a window. The state is thread-local because
//! every reader and writer runs on the Slint event-loop thread.

use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::{
    Design, OptimizeCandidate, OptimizeOptions, OptimizeOutcome, OptimizeResult, TierId,
};
use std::{rc::Rc, sync::Arc};
use pleochroma_editor::{
    EditorSession, HistoryDesignId, ResultBasis,
    optimize_view::{RangeInput, RangeRow, candidate_outcome, look_badge},
    retarget::plan::tier_display_names,
};

/// One finished run, kept until the design moves on or a new run replaces it.
pub(in crate::gui::editor) struct StoredRun {
    /// What the run found.
    pub result: OptimizeResult,
    /// The design the run started from (names the tiers in the change table).
    pub design: Arc<Design>,
    /// The designs this run describes.
    pub basis: ResultBasis,
    /// The candidate the cutter picked, an index into `result.candidates`.
    pub selected: Option<usize>,
}

impl StoredRun {
    /// Whether the run still describes the design.
    pub fn is_current(&self, now: &HistoryDesignId) -> bool {
        self.basis.describes(now)
    }

    /// Carries the run over an edit that leaves its outcome valid.
    pub fn carry_over(&mut self, before: &HistoryDesignId, session: &EditorSession) {
        self.basis.carry_over(before, session);
    }

    /// The picked candidate.
    pub fn selected_candidate(&self) -> Option<&OptimizeCandidate> {
        self.selected
            .and_then(|index| self.result.candidates.get(index))
    }

    /// The outcome the picked candidate stands for (see
    /// [`pleochroma_editor::optimize_view::candidate_outcome`]).
    pub fn selected_outcome(&self) -> Option<OptimizeOutcome> {
        self.selected_candidate()
            .map(|candidate| candidate_outcome(&self.result.outcome, candidate))
    }

    /// The candidate that `outcome` was built from. Equal angles alone are not an
    /// identity: candidates may differ only in pinned depths or their source design.
    pub fn candidate_for(&self, outcome: &OptimizeOutcome) -> Option<&OptimizeCandidate> {
        self.result.candidates.iter().find(|candidate| {
            candidate.changes == outcome.changes && candidate.provenance == outcome.provenance
        })
    }

    /// The look badge text ("Look kept" or "Look changed") of the candidate that `outcome`
    /// was built from, or `None` when the run did not judge the look (a keep-look run, whose
    /// candidates all passed its gates, or a candidate without a report).
    pub fn look_label_for(&self, outcome: &OptimizeOutcome) -> Option<String> {
        let report = self.candidate_for(outcome)?.look.as_ref()?;
        let names = tier_display_names(&self.design);
        Some(look_badge(report, &names).label)
    }
}

/// What the cutter typed for one tier, keyed by the tier's identity:
/// a position is not an identity, so a reorder of equal-angle tiers must not hand the bounds to
/// another tier.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct TypedRange {
    /// The tier the bounds were typed for.
    pub id: TierId,
    /// The tier's angle when typed, as bits: the default range the cutter edited was centred on
    /// it, so bounds typed for another angle describe another range.
    pub angle_bits: u64,
    /// The minimum field, as typed.
    pub min_text: String,
    /// The maximum field, as typed.
    pub max_text: String,
}

impl TypedRange {
    /// The tier's current position when the bounds still describe it: the identity is in the
    /// design and its angle is the one the bounds were typed for.
    fn position_in(&self, design: &Design) -> Option<usize> {
        let position = design.tier_ids.iter().position(|&id| id == self.id)?;
        design
            .tiers
            .get(position)
            .is_some_and(|tier| tier.angle_deg.to_bits() == self.angle_bits)
            .then_some(position)
    }
}

/// The ranges table as the cutter left it.
pub(super) struct RangeTable {
    /// [`range_signature`] of the design the table was built for.
    pub signature: Vec<u64>,
    /// The tier each listed row stood for when the table was built: position, identity, angle
    /// bits. An edit arrives with the row's position only; this names the tier.
    owners: Vec<(usize, TierId, u64)>,
    /// The ranges the cutter typed; a tier without an entry uses its default.
    entries: Vec<TypedRange>,
}

impl RangeTable {
    /// A table for `rows` of `design`, keeping the `kept` entries that still describe a tier.
    pub(super) fn new(
        signature: Vec<u64>,
        design: &Design,
        rows: &[RangeRow],
        kept: Vec<TypedRange>,
    ) -> Self {
        let owners = rows
            .iter()
            .filter_map(|row| {
                let id = design.tier_id_at(row.tier)?;
                Some((row.tier, id, row.angle_deg.to_bits()))
            })
            .collect();
        let entries = kept
            .into_iter()
            .filter(|entry| entry.position_in(design).is_some())
            .collect();
        Self {
            signature,
            owners,
            entries,
        }
    }

    /// Records what the cutter typed for the row at `tier`, replacing an earlier entry of the
    /// same tier identity. A position the table does not list is ignored.
    pub(super) fn set(&mut self, tier: usize, min_text: String, max_text: String) {
        let Some(&(_, id, angle_bits)) = self.owners.iter().find(|owner| owner.0 == tier) else {
            return;
        };
        let entry = TypedRange {
            id,
            angle_bits,
            min_text,
            max_text,
        };
        match self.entries.iter_mut().find(|existing| existing.id == id) {
            Some(existing) => *existing = entry,
            None => self.entries.push(entry),
        }
    }

    /// Forgets every typed range.
    pub(super) fn clear(&mut self) {
        self.entries.clear();
    }

    /// The entries, for a rebuilt table to keep.
    pub(super) fn entries(&self) -> Vec<TypedRange> {
        self.entries.clone()
    }

    /// The typed ranges as the run reads them, by the CURRENT position of each tier. An entry
    /// whose tier is gone or moved to another angle is not part of the run.
    pub(super) fn inputs_for(&self, design: &Design) -> Vec<RangeInput> {
        self.entries
            .iter()
            .filter_map(|entry| {
                Some(RangeInput {
                    tier: entry.position_in(design)?,
                    min_text: entry.min_text.clone(),
                    max_text: entry.max_text.clone(),
                })
            })
            .collect()
    }

    /// The typed ranges of the rows the table lists, by their position in the table's design.
    pub(super) fn listed_inputs(&self) -> Vec<RangeInput> {
        self.entries
            .iter()
            .filter_map(|entry| {
                let owner = self.owners.iter().find(|owner| owner.1 == entry.id)?;
                Some(RangeInput {
                    tier: owner.0,
                    min_text: entry.min_text.clone(),
                    max_text: entry.max_text.clone(),
                })
            })
            .collect()
    }
}

/// The measured cost of an evaluation on the last run.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct MeasuredRate {
    /// How many tiers the design had.
    pub tier_count: usize,
    /// Milliseconds per evaluation.
    pub ms_per_evaluation: f64,
    /// How many lanes the measured run used.
    pub lanes: usize,
    /// Whether every try of the measured run carried the pattern term.
    pub pattern_term: bool,
}

/// What the tab's ticks let a search move in one design, measured once.
pub(super) struct SearchSpace {
    design: HistoryDesignId,
    vary: bool,
    /// Whether the hinges were measured from a solve, or none are needed.
    hinges: bool,
    /// The search options of the ticks alone, hinges included.
    pub(super) options: OptimizeOptions,
    /// The rows of the ranges table.
    pub(super) rows: Vec<RangeRow>,
}

impl SearchSpace {
    /// The space measured for `design` with "Vary anchored tiers" at `vary`.
    pub(super) const fn new(
        design: HistoryDesignId,
        vary: bool,
        hinges: bool,
        options: OptimizeOptions,
        rows: Vec<RangeRow>,
    ) -> Self {
        Self {
            design,
            vary,
            hinges,
            options,
            rows,
        }
    }

    /// Whether this answers for `design` and `vary`; with `solve_at_hand` also with its hinges.
    pub(super) fn serves(
        &self,
        design: &HistoryDesignId,
        vary: bool,
        solve_at_hand: bool,
    ) -> bool {
        self.design == *design && self.vary == vary && (self.hinges || !solve_at_hand)
    }
}

/// The note under the Tone slider as it was last worked out.
pub(super) struct ToneNote {
    /// The design the note describes.
    pub(super) design: HistoryDesignId,
    /// The list of custom materials it was resolved against.
    pub(super) custom: Arc<Vec<GemMaterial>>,
    /// The note.
    pub(super) text: String,
}

/// The held note's text, when it was made for `design` and this very list.
pub(super) fn kept_tone(
    held: Option<&ToneNote>,
    design: &HistoryDesignId,
    custom: &Arc<Vec<GemMaterial>>,
) -> Option<String> {
    held.filter(|note| note.design == *design && Arc::ptr_eq(&note.custom, custom))
        .map(|note| note.text.clone())
}

/// Everything the tab remembers.
#[derive(Default)]
pub(in crate::gui::editor) struct PanelState {
    /// The cutter ticked or unticked "Vary anchored tiers" themselves, so the default
    /// rule (on when nothing else is free) stops overriding it.
    pub(super) vary_touched: bool,
    /// The design epoch this state belongs to; a new design resets it.
    pub(super) epoch: Option<u64>,
    /// The ranges table, once it has been opened.
    pub(super) ranges: Option<RangeTable>,
    /// The last finished run.
    pub(in crate::gui::editor) run: Option<StoredRun>,
    /// The speed of the last run.
    pub(super) measured: Option<MeasuredRate>,
    /// The search space of the open design, measured once per design, tick and solve.
    pub(super) space: Option<Rc<SearchSpace>>,
    /// The Tone note last worked out.
    pub(super) tone: Option<ToneNote>,
}

impl PanelState {
    /// Forgets everything that belonged to the previous design.
    pub(super) fn reset_for_new_design(&mut self, epoch: u64) {
        self.vary_touched = false;
        self.epoch = Some(epoch);
        self.ranges = None;
        self.run = None;
        self.measured = None;
        self.space = None;
        self.tone = None;
    }
}

crate::gui::window_local::window_local! {
    static PANEL: PanelState, holds: |_| false;
}

/// Runs `f` on the panel state. Keep `f` short and free of UI calls: the state is borrowed
/// for its whole length.
pub(in crate::gui::editor) fn with_panel<R>(f: impl FnOnce(&mut PanelState) -> R) -> R {
    PANEL.with_mut(f)
}

/// The candidate that `outcome` stands for, copied out of the last run, if the outcome came
/// from it. The preview and the compare window use this to show the candidate's masts too.
pub(in crate::gui::editor) fn candidate_for_outcome(
    outcome: &OptimizeOutcome,
) -> Option<OptimizeCandidate> {
    with_panel(|panel| {
        panel
            .run
            .as_ref()
            .and_then(|run| run.candidate_for(outcome).cloned())
    })
}

/// A fingerprint of the rows the ranges table lists: their positions, tier identities, angles
/// and whether they follow a relation or keep a target. Rebuild only on a change, so
/// typing in it is never overwritten by an unrelated refresh, and a reorder of equal-angle
/// tiers (same positions, same angles, other identities) relabels the rows.
pub(super) fn range_signature(design: &Design, rows: &[RangeRow]) -> Vec<u64> {
    rows.iter()
        .flat_map(|row| {
            [
                row.tier as u64,
                design.tier_id_at(row.tier).map_or(u64::MAX, |id| id.0),
                row.angle_deg.to_bits(),
                u64::from(row.driven),
                u64::from(row.keeps_target),
            ]
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma::geometry::meet_solver::MeetConstraint;
    use pleochroma_cut_core::{AngleChange, ConstraintTier, ObjectiveComponents};

    fn tier(angle_deg: f64, constraint: MeetConstraint) -> ConstraintTier {
        ConstraintTier {
            angle_deg,
            name: String::new(),
            indices: vec![0.0],
            constraint,
            imported_meet: None,
            original_notes: None,
            detached: Vec::new(),
        }
    }

    fn design() -> Design {
        let mut design = pleochroma_editor::EditorSession::fresh().design;
        design
            .tiers
            .push(tier(40.0, MeetConstraint::ScaleReference(0.6)));
        design.tiers.push(tier(-41.0, MeetConstraint::MeetExisting));
        design
    }

    fn components() -> ObjectiveComponents {
        ObjectiveComponents {
            windowing_pct: 10.0,
            extinction_pct: 10.0,
            tilt_brilliance_pct: 80.0,
        }
    }

    fn candidate(to_deg: f64, score: f32) -> OptimizeCandidate {
        OptimizeCandidate {
            provenance: None,
            preservation_baseline: None,
            changes: vec![AngleChange {
                index: 1,
                from_deg: -41.0,
                to_deg,
            }],
            mast_changes: Vec::new(),
            after: components(),
            score,
            yield_loss_pct: 5.0,
            tone: None,
            look: None,
        }
    }

    fn stored(session: &EditorSession, selected: Option<usize>) -> StoredRun {
        let best = candidate(-42.0, 9.0);
        let second = candidate(-43.0, 9.5);
        StoredRun {
            result: OptimizeResult {
                outcome: OptimizeOutcome {
                    provenance: None,
                    before: components(),
                    before_score: 10.0,
                    before_yield_loss_pct: 6.0,
                    after: best.after,
                    after_score: best.score,
                    after_yield_loss_pct: best.yield_loss_pct,
                    evaluations: 30,
                    changes: best.changes.clone(),
                    cancelled: false,
                    polish_evaluations: 0,
                    polish_improvement: 0.0,
                },
                mast_changes: Vec::new(),
                candidates: vec![best, second],
                tone_before: None,
                tone_goal: None,
                lighting: pleochroma_cut_core::CANONICAL_LIGHTING_PRESET,
                starts_run: 1,
                best_start: 0,
                keep_look: false,
            },
            design: Arc::new(design()),
            basis: ResultBasis::of(session),
            selected,
        }
    }

    #[test]
    fn the_picked_candidate_and_its_outcome_come_from_the_selection() {
        let run = stored(&EditorSession::fresh(), Some(1));
        assert_eq!(run.selected_candidate().map(|c| c.score), Some(9.5));
        let outcome = run.selected_outcome().expect("a candidate is picked");
        assert_eq!(outcome.changes[0].to_deg, -43.0);
        assert_eq!(outcome.after_score, 9.5);
        assert_eq!(outcome.before_score, 10.0);

        let none = stored(&EditorSession::fresh(), None);
        assert!(none.selected_candidate().is_none());
        assert!(none.selected_outcome().is_none());
        assert!(stored(&EditorSession::fresh(), Some(9)).selected_candidate().is_none());
    }

    #[test]
    fn a_run_is_current_only_for_a_design_it_describes() {
        let mut session = EditorSession::fresh();
        let run = stored(&session, Some(0));
        assert!(run.is_current(&session.current_design_id()));
        session
            .apply(pleochroma_cut_core::Edit::SetGirdleDiameterMm {
                girdle_diameter_mm: Some(8.0),
            })
            .expect("the edit applies");
        assert!(!run.is_current(&session.current_design_id()));
        assert!(!run.is_current(&EditorSession::fresh().current_design_id()));
    }

    #[test]
    fn an_outcome_finds_the_candidate_it_was_built_from() {
        let run = stored(&EditorSession::fresh(), Some(1));
        let outcome = run.selected_outcome().expect("picked");
        let found = run.candidate_for(&outcome).expect("found");
        assert_eq!(found.score, 9.5);
        let mut other = outcome;
        other.changes[0].to_deg = -50.0;
        assert!(run.candidate_for(&other).is_none());
    }

    #[test]
    fn the_panel_state_looks_up_the_candidate_of_an_outcome_and_forgets_on_a_new_design() {
        let run = stored(&EditorSession::fresh(), Some(0));
        let outcome = run.selected_outcome().expect("picked");
        with_panel(|panel| panel.run = Some(run));
        assert_eq!(candidate_for_outcome(&outcome).map(|c| c.score), Some(9.0));

        with_panel(|panel| panel.reset_for_new_design(3));
        assert!(candidate_for_outcome(&outcome).is_none());
        assert_eq!(with_panel(|panel| panel.epoch), Some(3));
    }

    /// Two equal-angle tiers (the last two of the fixture) with their identities assigned, and
    /// the rows a table lists for them.
    fn equal_angle_pair() -> (Design, usize, usize) {
        let mut design = design();
        design.ensure_tier_ids();
        let (a, b) = (design.tiers.len() - 2, design.tiers.len() - 1);
        design.tiers[a].angle_deg = -41.0;
        design.tiers[b].angle_deg = -41.0;
        (design, a, b)
    }

    fn rows_of(design: &Design, tiers: &[usize]) -> Vec<RangeRow> {
        tiers
            .iter()
            .map(|&tier| RangeRow {
                tier,
                name: String::new(),
                angle_deg: design.tiers[tier].angle_deg,
                driven: false,
                keeps_target: false,
                min_deg: -46.0,
                max_deg: -36.0,
            })
            .collect()
    }

    fn table_for(design: &Design, tiers: &[usize]) -> RangeTable {
        let rows = rows_of(design, tiers);
        RangeTable::new(range_signature(design, &rows), design, &rows, Vec::new())
    }

    #[test]
    fn typing_a_range_twice_keeps_the_last_entry() {
        let (design, a, b) = equal_angle_pair();
        let mut table = table_for(&design, &[a, b]);
        table.set(a, "35".to_string(), "45".to_string());
        table.set(b, "10".to_string(), "20".to_string());
        table.set(a, "36".to_string(), "44".to_string());
        let inputs = table.inputs_for(&design);
        assert_eq!(inputs.len(), 2);
        assert_eq!(inputs[0].min_text, "36");
        assert_eq!(inputs[1].tier, b);
    }

    /// Bounds typed for a tier follow that tier when two equal-angle
    /// tiers swap places, instead of staying on the position: a table keyed by position and
    /// angle would move the bounds to the other tier.
    #[test]
    fn typed_bounds_follow_their_tier_through_an_equal_angle_reorder() {
        let (mut design, a, b) = equal_angle_pair();
        let before_signature = range_signature(&design, &rows_of(&design, &[a, b]));
        let mut table = table_for(&design, &[a, b]);
        table.set(a, "35".to_string(), "45".to_string());
        let id = design.tier_id_at(a).expect("identity");

        design.tiers.swap(a, b);
        design.tier_ids.swap(a, b);
        let inputs = table.inputs_for(&design);
        assert_eq!(inputs.len(), 1);
        assert_eq!(design.tier_id_at(inputs[0].tier), Some(id), "the same tier");
        assert_eq!(inputs[0].tier, b, "now at the other position");
        assert_ne!(
            before_signature,
            range_signature(&design, &rows_of(&design, &[a, b])),
            "the rows are relabelled for the new order"
        );
    }

    /// A table rebuilt for a changed design keeps the bounds of the
    /// tiers it still describes and drops those of a tier that is gone or moved to another angle.
    #[test]
    fn a_rebuilt_table_keeps_only_bounds_that_still_describe_their_tier() {
        let (mut design, a, b) = equal_angle_pair();
        let mut table = table_for(&design, &[a, b]);
        table.set(a, "35".to_string(), "45".to_string());
        table.set(b, "30".to_string(), "40".to_string());

        design.tiers[b].angle_deg = -40.0;
        let rows = rows_of(&design, &[a, b]);
        let rebuilt = RangeTable::new(
            range_signature(&design, &rows),
            &design,
            &rows,
            table.entries(),
        );
        let inputs = rebuilt.listed_inputs();
        assert_eq!(inputs.len(), 1, "the moved tier's bounds are dropped");
        assert_eq!(inputs[0].tier, a);
        assert_eq!(inputs[0].min_text, "35");

        design.tier_ids.remove(a);
        design.tiers.remove(a);
        assert!(
            table.inputs_for(&design).is_empty(),
            "a removed tier has no range"
        );
    }

    #[test]
    fn the_signature_changes_with_an_angle_and_with_the_rows() {
        let (design, a, b) = equal_angle_pair();
        let both = range_signature(&design, &rows_of(&design, &[a, b]));
        let one = range_signature(&design, &rows_of(&design, &[b]));
        assert_ne!(both, one, "the pinned crown tier joins");
        assert_eq!(both, range_signature(&design, &rows_of(&design, &[a, b])));

        let mut targeted = rows_of(&design, &[a, b]);
        targeted[0].keeps_target = true;
        assert_ne!(both, range_signature(&design, &targeted));

        let mut moved = design;
        moved.tiers[b].angle_deg = -41.5;
        assert_ne!(both, range_signature(&moved, &rows_of(&moved, &[a, b])));
    }

    #[test]
    fn a_space_serves_only_its_design_its_tick_and_its_hinges() {
        let mut session = EditorSession::fresh();
        let a = session.current_design_id();
        session
            .apply(pleochroma_cut_core::Edit::SetGirdleDiameterMm {
                girdle_diameter_mm: Some(8.0),
            })
            .expect("the edit applies");
        let b = session.current_design_id();
        let space = |vary: bool, hinges: bool| {
            SearchSpace::new(a.clone(), vary, hinges, OptimizeOptions::default(), Vec::new())
        };
        let rows = [
            ((true, false), (&a, true, false), true),
            ((true, false), (&a, true, true), false),
            ((true, true), (&a, true, true), true),
            ((true, true), (&a, false, true), false),
            ((true, true), (&b, true, true), false),
            ((false, true), (&a, false, true), true),
        ];
        for ((vary, hinges), (design, asked_vary, solve_at_hand), expected) in rows {
            assert_eq!(
                space(vary, hinges).serves(design, asked_vary, solve_at_hand),
                expected,
                "({vary}, {hinges}) asked ({asked_vary}, {solve_at_hand})"
            );
        }
    }

    #[test]
    fn the_signature_of_a_design_with_nothing_listed_is_empty() {
        let design = pleochroma_editor::EditorSession::fresh().design;
        assert_eq!(range_signature(&design, &[]).len(), 0);
    }
}
