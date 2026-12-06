//! The optical figures of the compare window: the data behind its metrics strip.
//!
//! The optical figures of the compare window: the data behind its metrics strip.
//!
//! Each solved side is measured table up (brilliance, windowing, extinction, fire and
//! scintillation, [`pleochroma_editor::metric_deltas::measure_table_up_finished`], concave
//! tools and frosted facets and girdle included) in its own material and under the
//! viewport's lighting, right after the session is built, on the solve's worker thread.
//! The tilt averages over four axes (2 x 724 traced poses) start by themselves as soon as the
//! strip is shown (`super::host::on_session_built`), on a worker thread of their own that the
//! cutter can cancel and start again. They are scored under the tilt standard
//! (`pleochroma_cut_core::optimize::canonical_environment`), as every tilt curve is, not under
//! the viewport's lighting. The run keeps the four 181-point profiles of
//! each side; the rows are their mean over the Preferences range "Tilt Average Range" (every
//! tilt to 90 degrees by default), taken when the strip is built, so a change of the range
//! shows at once without tracing again.
//!
//! Everything here is Slint-free. [`SessionMetrics`] is the state, with the transitions of
//! a tilt run ([`SessionMetrics::begin_tilt`], [`SessionMetrics::cancel_tilt`],
//! [`SessionMetrics::tilt_progress`], [`SessionMetrics::tilt_finished`]) guarded by a run
//! number, so a late report of a cancelled or replaced run changes nothing, and
//! [`SessionMetrics::strip`] is the text the strip shows. `super::host` pushes that text
//! into the model and posts the worker's reports to the UI thread.
//!
//! The tilt thread itself (its request, its reports and the guard that always reports its
//! end) is in [`tilt_run`].
//!
//! "Rate the Pattern" is a second, separate run ([`pattern_run`]): the rock stack of each side
//! under the grading tray, which gives the three pattern rows, the sentence and the maps. It
//! starts by itself beside the tilt run when the strip is shown; its button only starts it again
//! after a failure. Both runs end with the session.

mod pattern_run;
mod tilt_run;

use super::session::{CompareSession, CompareSide, resolve_metrics_material, sized_for_design};
use crate::gui::solid_preview::cut_slider::cut_geometry_no_solve;
use pattern_run::{PatternOutcome, PatternSide, RatedSide};
use pleochroma::{
    color::metrics::{
        AsetAreaShares, AxisProfile, FinishedStone, PatternFigures, total_evaluations,
    },
    geometry::{
        facet_finishes_with_frosted,
        meet_solver::SolvedTier,
        stone_metrics::{SolidStatus, build_solid_mesh},
    },
    optics::{LightingPreset, materials::GemMaterial, raytracer::EnvironmentSource},
};
use pleochroma_cut_core::{
    Design,
    optimize::{CANONICAL_LIGHT_PITCH, CANONICAL_LIGHT_YAW},
};
use pleochroma_editor::{
    metric_deltas::{
        DEFAULT_SUBJECT, MetricRow, OpticalFigures, PATTERN_REFLECTION_LABEL, aset_change_text,
        average_axis_profiles_within, describe_metric_deltas_for, describe_metric_deltas_within,
        measure_table_up_finished, metric_rows_with_pattern, pattern_sentence,
    },
    sweep::TiltAverages,
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use tilt_run::{TiltOutcome, TiltSide};
// What `super::host` names: a rating's request, the reports a pattern thread posts and the call
// that starts one.
pub(super) use pattern_run::{MAP_SIZE, PatternReport, PatternRunRequest, spawn_pattern};
// What `super::host` names: a tilt run's request, the reports a tilt thread posts and the call
// that starts one.
pub(super) use tilt_run::{TiltEvent, TiltReport, TiltRequest, spawn_tilt};

/// The subject of the snapshot dialog's sentence: the design on the bench now, compared
/// against the snapshot.
const SNAPSHOT_SUBJECT: &str = "The current design";

/// What the snapshot dialog says when one of the two designs has no figures.
const SNAPSHOT_NO_FIGURES: &str =
    "No optical comparison: one of the two designs does not close into a stone.";

/// The studio the figures are measured under: the viewport's lighting preset at the
/// canonical light pose Optimize and the angle sweep score under.
const fn environment(lighting: LightingPreset) -> EnvironmentSource<'static> {
    lighting.studio(1.0, CANONICAL_LIGHT_YAW, CANONICAL_LIGHT_PITCH)
}

/// The table-up figures of `side` in its own material, concave tools and frosted facets and
/// girdle included, or `None` when it does not solve into a closed stone (there is nothing
/// honest to measure).
fn figures_for(side: &CompareSide, lighting: LightingPreset) -> Option<OpticalFigures> {
    if !side.is_solved() || side.bounding_radius.is_none() || side.stone.planes.is_empty() {
        return None;
    }
    let finishes = side.finishes();
    Some(measure_table_up_finished(
        FinishedStone::new(side.stone.as_geometry(), &finishes),
        &side.metrics_material,
        environment(lighting),
    ))
}

/// Stops its run when dropped: a tilt run whose session is replaced or closed ends with
/// the session instead of burning a core for seconds.
#[derive(Debug)]
struct CancelOnDrop(Arc<AtomicBool>);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// Where the tilt average of a session stands.
#[derive(Debug)]
enum TiltState {
    /// Not started yet (the host starts it as soon as the strip is shown), or cancelled.
    NotRun,
    /// Running on its worker thread.
    Running {
        /// The run this state belongs to; reports of any other run are stale.
        run: u64,
        /// Stops the run when the state goes away.
        _stop: CancelOnDrop,
        /// Evaluations finished, over both sides.
        done: usize,
        /// Evaluations in all.
        total: usize,
    },
    /// Both sides' profiles are in; the averages are taken when the strip is built.
    Done {
        /// The "before" side's four axis profiles.
        before: Vec<AxisProfile>,
        /// The "after" side's four axis profiles.
        after: Vec<AxisProfile>,
    },
    /// The run stopped without a result (an internal error, or the thread would not
    /// start); the sentence says so.
    Failed(String),
}

/// Where the pattern rating of a session stands.
#[derive(Debug)]
enum PatternState {
    /// Not started yet: the host starts it as soon as the strip is shown.
    NotRated,
    /// Running on its worker thread.
    Running {
        /// The run this state belongs to; a report of any other run is stale.
        run: u64,
        /// Stops the run when the state goes away.
        _stop: CancelOnDrop,
    },
    /// Both sides are rated.
    Rated(Box<[RatedSide; 2]>),
    /// The run stopped without a result; the note says so.
    Failed(String),
}

/// The measurements of one session and the state of its tilt run and its pattern rating.
#[derive(Debug)]
pub(super) struct SessionMetrics {
    before: Option<OpticalFigures>,
    after: Option<OpticalFigures>,
    tilt: TiltState,
    pattern: PatternState,
    runs: u64,
}

/// `CompareModel.pattern_state`: no pattern row at all (a side has no figures).
pub(super) const PATTERN_NONE: i32 = 0;
/// `CompareModel.pattern_state`: the "Rate the Pattern" row and the frame.
pub(super) const PATTERN_UNRATED: i32 = 1;
/// `CompareModel.pattern_state`: the rating runs; the button reads "Rating...".
pub(super) const PATTERN_RATING: i32 = 2;
/// `CompareModel.pattern_state`: the three rows, the sentence and the pair.
pub(super) const PATTERN_RATED: i32 = 3;

/// The row's line while neither side has pattern figures and no rating runs (it failed).
const PATTERN_MISSING_TEXT: &str = "Pattern (center): neither side has pattern figures";

/// The row's line while the rating runs.
const PATTERN_RATING_TEXT: &str = "Pattern (center): measuring both stones";

/// The Zones (ASET-style) row of the strip: both sides' shares and the words for the change.
/// The row is neutral: it carries no better or worse.
#[derive(Debug, Default, Clone, PartialEq)]
pub(super) struct ZonesRow {
    /// The "before" side's Red, Green, Blue and Dark shares, percent of the stone's face.
    pub(super) before: [f32; 4],
    /// The "after" side's Red, Green, Blue and Dark shares.
    pub(super) after: [f32; 4],
    /// `Blue −17 · Dark −15` (real minus sign, middle dot), or `about the same`.
    pub(super) change: String,
}

/// The four bar parts of `shares`: Red, Green, Blue and Dark (Leak plus Lost).
fn zone_parts(shares: &AsetAreaShares) -> [f32; 4] {
    [
        shares.red_pct,
        shares.green_pct,
        shares.blue_pct,
        shares.dark_pct(),
    ]
}

/// The strip's wording of the zone change: the shared `Blue -17, Dark -15` text with a real minus
/// sign and a middle dot between the parts (`Blue −17 · Dark −15`). `about the same` is untouched.
fn zones_change_display(text: &str) -> String {
    text.replace(", ", " · ").replace('-', "\u{2212}")
}

impl ZonesRow {
    /// The row for two stones that both carry zone shares.
    fn between(before: &AsetAreaShares, after: &AsetAreaShares) -> Self {
        Self {
            before: zone_parts(before),
            after: zone_parts(after),
            change: zones_change_display(&aset_change_text(before, after)),
        }
    }
}

/// The text of the strip, ready to push into the model.
#[derive(Debug, Default, Clone, PartialEq)]
pub(super) struct StripText {
    /// The table rows; empty when there are no figures.
    pub(super) rows: Vec<MetricRow>,
    /// The Zones (ASET-style) row; `None` unless both sides were traced for zones.
    pub(super) zones: Option<ZonesRow>,
    /// The sentences, one per line.
    pub(super) summary: String,
    /// A dimmed line: why there are no figures, or why the tilt run failed.
    pub(super) note: String,
    /// Whether the "Tilt average" button works: both sides have figures and no run is going
    /// or finished.
    pub(super) tilt_available: bool,
    /// Whether a tilt run is going.
    pub(super) tilt_running: bool,
    /// Whether the tilt averages are in the table.
    pub(super) tilt_done: bool,
    /// How far the tilt run is, 0 to 1.
    pub(super) tilt_progress: f32,
    /// `PATTERN_NONE`, `PATTERN_UNRATED`, `PATTERN_RATING` or `PATTERN_RATED`.
    pub(super) pattern_state: i32,
    /// The index in `rows` before which the pattern rows (or the "Rate the Pattern" row) stand: after
    /// Contrast, before the tilt rows.
    pub(super) pattern_first_row: i32,
    /// How many pattern rows `rows` holds (0 or 3).
    pub(super) pattern_row_count: i32,
    /// The line of the "Rate the Pattern" row; empty in the other states.
    pub(super) pattern_missing: String,
    /// The sentence over the map pair; empty unless both sides are rated.
    pub(super) pattern_sentence: String,
}

impl SessionMetrics {
    /// Measures both sides of `session` table up under `lighting`. A later tilt run is scored
    /// under the tilt standard instead (`tilt_run`).
    #[must_use]
    pub(super) fn measure(session: &CompareSession, lighting: LightingPreset) -> Self {
        Self {
            before: figures_for(&session.before, lighting),
            after: figures_for(&session.after, lighting),
            tilt: TiltState::NotRun,
            pattern: PatternState::NotRated,
            runs: 0,
        }
    }

    /// Whether a pattern rating can be started now: both sides were measured and none is going
    /// or finished (a failed one can be asked for again).
    const fn can_begin_pattern(&self) -> bool {
        self.both_measured()
            && !matches!(
                self.pattern,
                PatternState::Running { .. } | PatternState::Rated(_)
            )
    }

    /// Starts a pattern rating: `None` unless [`SessionMetrics::can_begin_pattern`]. The returned
    /// request goes to [`spawn_pattern`]. `high_contrast` is the palette of the maps.
    pub(super) fn begin_pattern(
        &mut self,
        session: &CompareSession,
        high_contrast: bool,
    ) -> Option<PatternRunRequest> {
        if !self.can_begin_pattern() {
            return None;
        }
        self.runs += 1;
        let cancel = Arc::new(AtomicBool::new(false));
        self.pattern = PatternState::Running {
            run: self.runs,
            _stop: CancelOnDrop(Arc::clone(&cancel)),
        };
        Some(PatternRunRequest {
            run: self.runs,
            cancel,
            high_contrast,
            sides: [&session.before, &session.after].map(|side| PatternSide {
                stone: side.stone.clone(),
                finishes: side.finishes(),
                material: side.metrics_material.clone(),
            }),
        })
    }

    /// Records the end of pattern run `run`; `false` when it is not the running run.
    pub(super) fn pattern_finished(&mut self, run: u64, outcome: PatternOutcome) -> bool {
        if !matches!(&self.pattern, PatternState::Running { run: current, .. } if *current == run) {
            return false;
        }
        self.pattern = match outcome {
            PatternOutcome::Rated(sides) => PatternState::Rated(sides),
            PatternOutcome::Stopped => PatternState::Failed(
                "The pattern rating stopped after an internal error. Press Rate the Pattern to try again."
                    .to_owned(),
            ),
        };
        true
    }

    /// Records that the pattern thread of `run` could not be started.
    pub(super) fn pattern_failed_to_start(&mut self, run: u64, reason: String) -> bool {
        if !matches!(&self.pattern, PatternState::Running { run: current, .. } if *current == run) {
            return false;
        }
        self.pattern = PatternState::Failed(reason);
        true
    }

    /// The rated sides' maps once both are in: the "before" side first.
    #[must_use]
    pub(super) fn pattern_sides(&self) -> Option<&[RatedSide; 2]> {
        match &self.pattern {
            PatternState::Rated(sides) => Some(&**sides),
            _ => None,
        }
    }

    /// The pattern figures of both sides, once rated.
    fn pattern_pair(&self) -> Option<(&PatternFigures, &PatternFigures)> {
        self.pattern_sides()
            .map(|sides| (&sides[0].figures, &sides[1].figures))
    }

    /// Whether both sides have figures, so a tilt average can be asked for.
    const fn both_measured(&self) -> bool {
        self.before.is_some() && self.after.is_some()
    }

    /// Whether a tilt run can be started now: both sides were measured and no run is going
    /// or finished (a cancelled or failed run can be asked for again). The strip's
    /// `tilt_available` and [`SessionMetrics::begin_tilt`] both ask this, so the button is
    /// never offered for a request that would be refused.
    const fn can_begin_tilt(&self) -> bool {
        self.both_measured()
            && !matches!(
                self.tilt,
                TiltState::Running { .. } | TiltState::Done { .. }
            )
    }

    /// Starts a tilt run: `None` unless [`SessionMetrics::can_begin_tilt`]. The returned
    /// request goes to [`spawn_tilt`].
    pub(super) fn begin_tilt(&mut self, session: &CompareSession) -> Option<TiltRequest> {
        if !self.can_begin_tilt() {
            return None;
        }
        self.runs += 1;
        let cancel = Arc::new(AtomicBool::new(false));
        self.tilt = TiltState::Running {
            run: self.runs,
            _stop: CancelOnDrop(Arc::clone(&cancel)),
            done: 0,
            total: 2 * total_evaluations(),
        };
        Some(TiltRequest {
            run: self.runs,
            cancel,
            sides: [&session.before, &session.after].map(|side| TiltSide {
                stone: side.stone.clone(),
                finishes: side.finishes(),
                material: side.metrics_material.clone(),
            }),
        })
    }

    /// Cancels a running tilt run; `false` when none is running. The run's late reports
    /// are ignored from here on.
    pub(super) fn cancel_tilt(&mut self) -> bool {
        if matches!(self.tilt, TiltState::Running { .. }) {
            // Dropping the state stops the thread.
            self.tilt = TiltState::NotRun;
            true
        } else {
            false
        }
    }

    /// Records a progress report of `run`; `false` when it is not the running run.
    pub(super) const fn tilt_progress(&mut self, run: u64, finished: usize) -> bool {
        match &mut self.tilt {
            TiltState::Running {
                run: current, done, ..
            } if *current == run => {
                *done = finished;
                true
            }
            _ => false,
        }
    }

    /// Records the end of `run`; `false` when it is not the running run (cancelled or
    /// replaced meanwhile). A stop nobody asked for becomes a visible failure.
    pub(super) fn tilt_finished(&mut self, run: u64, outcome: &TiltOutcome) -> bool {
        if !matches!(&self.tilt, TiltState::Running { run: current, .. } if *current == run) {
            return false;
        }
        self.tilt = match outcome {
            TiltOutcome::Profiles { before, after } => TiltState::Done {
                before: before.clone(),
                after: after.clone(),
            },
            TiltOutcome::Stopped => TiltState::Failed(
                "The tilt average stopped after an internal error. Press Tilt Average to try again."
                    .to_owned(),
            ),
        };
        true
    }

    /// Records that the tilt thread of `run` could not be started.
    pub(super) fn tilt_failed_to_start(&mut self, run: u64, reason: String) -> bool {
        if !matches!(&self.tilt, TiltState::Running { run: current, .. } if *current == run) {
            return false;
        }
        self.tilt = TiltState::Failed(reason);
        true
    }

    /// How far the running tilt run is, 0 to 1 (0 when none is running).
    #[must_use]
    pub(super) fn progress_fraction(&self) -> f32 {
        match &self.tilt {
            TiltState::Running { done, total, .. } => *done as f32 / (*total).max(1) as f32,
            _ => 0.0,
        }
    }

    /// The tilt averages over the tilts up to `window_deg` each way, once both sides' profiles
    /// are in. Nothing is traced: this is the mean of the kept profiles.
    fn tilt_pair(&self, window_deg: u8) -> Option<(TiltAverages, TiltAverages)> {
        match &self.tilt {
            TiltState::Done { before, after } => {
                let max_tilt = f32::from(window_deg);
                Some((
                    average_axis_profiles_within(before, max_tilt),
                    average_axis_profiles_within(after, max_tilt),
                ))
            }
            _ => None,
        }
    }

    /// What the strip shows now, with the tilt rows averaged over the range in force
    /// ([`crate::gui::preferences::display_tilt_window_deg`]).
    #[must_use]
    pub(super) fn strip(&self) -> StripText {
        self.strip_within(crate::gui::preferences::display_tilt_window_deg())
    }

    /// [`SessionMetrics::strip`] with the tilt rows and the tilt sentence over the tilts up to
    /// `window_deg` each way.
    #[must_use]
    pub(super) fn strip_within(&self, window_deg: u8) -> StripText {
        let tilt_pair = self.tilt_pair(window_deg);
        let running = matches!(self.tilt, TiltState::Running { .. });
        let mut text = StripText {
            tilt_available: self.can_begin_tilt(),
            tilt_running: running,
            tilt_done: tilt_pair.is_some(),
            tilt_progress: self.progress_fraction(),
            pattern_state: PATTERN_NONE,
            ..StripText::default()
        };
        if let (Some(before), Some(after)) = (&self.before, &self.after) {
            let tilt = tilt_pair.as_ref().map(|(was, now)| (was, now));
            let pattern = self.pattern_pair();
            text.rows = metric_rows_with_pattern(before, after, pattern, tilt);
            text.pattern_state = match &self.pattern {
                PatternState::Rated(_) => PATTERN_RATED,
                PatternState::Running { .. } => PATTERN_RATING,
                PatternState::NotRated | PatternState::Failed(_) => PATTERN_UNRATED,
            };
            if let Some((was, now)) = pattern {
                text.pattern_sentence = pattern_sentence(was, now);
                text.pattern_first_row = text
                    .rows
                    .iter()
                    .position(|row| row.label == PATTERN_REFLECTION_LABEL)
                    .and_then(|index| i32::try_from(index).ok())
                    .unwrap_or(-1);
                text.pattern_row_count = 3;
            } else {
                let line = if matches!(self.pattern, PatternState::Running { .. }) {
                    PATTERN_RATING_TEXT
                } else {
                    PATTERN_MISSING_TEXT
                };
                line.clone_into(&mut text.pattern_missing);
                // The "Rate the Pattern" row stands after Contrast, before the tilt rows.
                let tilt_rows = if tilt.is_some() { 3 } else { 0 };
                text.pattern_first_row =
                    i32::try_from(text.rows.len().saturating_sub(tilt_rows)).unwrap_or(0);
            }
            if let (Some(was), Some(now)) = (&before.aset, &after.aset) {
                text.zones = Some(ZonesRow::between(was, now));
            }
            text.summary =
                describe_metric_deltas_within(DEFAULT_SUBJECT, before, after, tilt, window_deg)
                    .join("\n");
            if let TiltState::Failed(reason) = &self.tilt {
                text.note.clone_from(reason);
            } else if let PatternState::Failed(reason) = &self.pattern {
                text.note.clone_from(reason);
            }
        } else {
            text.note = missing_figures_note(self.before.is_some(), self.after.is_some());
        }
        text
    }
}

/// Why there are no figures.
fn missing_figures_note(before_measured: bool, after_measured: bool) -> String {
    let text = match (before_measured, after_measured) {
        (false, false) => {
            "Neither side solves into a closed stone, so there are no optical figures."
        }
        (false, true) => {
            "The before side does not solve into a closed stone, so there are no optical figures to compare."
        }
        _ => {
            "The after side does not solve into a closed stone, so there are no optical figures to compare."
        }
    };
    text.to_owned()
}

/// The table-up figures of `design`, whose masts are `solved`, in its own material; `None`
/// when it has no masts or its facets do not close into a stone.
fn design_figures(
    design: &Design,
    solved: Option<&[SolvedTier]>,
    custom: &[GemMaterial],
    lighting: LightingPreset,
) -> Option<OpticalFigures> {
    let solved = solved?;
    let halfspaces = design.planes_from_solved(solved);
    if !matches!(build_solid_mesh(&halfspaces), SolidStatus::Closed(_)) {
        return None;
    }
    // Never solves (the masts are in hand) and, without concave tiers, holds exactly the
    // planes `design_to_gpu_planes_from_solved` gives.
    let stone = cut_geometry_no_solve(design, Some(solved), None);
    let material = sized_for_design(
        &resolve_metrics_material(design, custom),
        design,
        &stone.planes,
    );
    // The frosted facets the stone carries and the design's frosted girdle: the stone the
    // render shows.
    let finishes = facet_finishes_with_frosted(
        &stone.planes,
        design.render_effects.girdle_frosted,
        &stone.frosted,
    );
    Some(measure_table_up_finished(
        FinishedStone::new(stone.as_geometry(), &finishes),
        &material,
        environment(lighting),
    ))
}

/// The sentence for the snapshot dialog: how the design on the bench now differs optically
/// from the snapshot, on one line. `custom` is the custom materials catalogue the designs
/// may name. The measuring takes a few milliseconds a design, so it runs on the UI thread.
#[must_use]
pub(in crate::gui::editor) fn snapshot_summary(
    snapshot: &Design,
    snapshot_solved: Option<&[SolvedTier]>,
    current: &Design,
    current_solved: Option<&[SolvedTier]>,
    custom: &[GemMaterial],
    lighting: LightingPreset,
) -> String {
    let before = design_figures(snapshot, snapshot_solved, custom, lighting);
    let after = design_figures(current, current_solved, custom, lighting);
    match (before, after) {
        (Some(before), Some(after)) => {
            describe_metric_deltas_for(SNAPSHOT_SUBJECT, &before, &after, None).join(" ")
        }
        _ => SNAPSHOT_NO_FIGURES.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::{
        editor::compare::session::{CompareOrigin, SideInput, resolve_side_material},
        solid_preview::preview_state::CameraPose,
    };
    use pleochroma::{geometry::meet_solver::MeetConstraint, optics::raytracer::FacetFinish};
    use pleochroma_cut_core::{
        ConstraintTier, Edit, MaterialSelection, PreformSpec, ScheduleMeta, TierFrosting,
    };
    use pleochroma_editor::metric_deltas::{
        DEFAULT_DISPLAY_TILT_WINDOW_DEG, average_axis_profiles, metric_rows,
    };
    use std::{
        sync::Mutex,
        thread,
        time::{Duration, Instant},
    };

    const POSE: CameraPose = CameraPose {
        roll: 0.0,
        yaw: 0.0,
        pitch: 0.0,
        distance: 3.0,
        pan: [0.0, 0.0],
    };

    fn round_brilliant() -> Design {
        let mut design = Design::new(
            PreformSpec::block(2.0, 1.0, 2.0),
            ScheduleMeta::standard_round_brilliant(),
            ConstraintTier::standard_round_brilliant(),
        );
        design.material = MaterialSelection {
            name: Some("Diamond".to_string()),
            ..MaterialSelection::default()
        };
        design
    }

    fn steeper_crown() -> Design {
        let mut design = round_brilliant();
        let main = design
            .tiers
            .iter_mut()
            .find(|tier| tier.name == "Crown Main")
            .expect("the standard round brilliant has a Crown Main tier");
        main.angle_deg = 37.0;
        design
    }

    /// The standard brilliant with every tier frosted.
    fn frosted_brilliant() -> Design {
        let mut design = round_brilliant();
        for index in 0..design.tiers.len() {
            design
                .apply_edit(Edit::SetTierFrosting {
                    index,
                    frosting: Some(TierFrosting::Tier),
                })
                .expect("the tier exists");
        }
        design
    }

    /// The standard brilliant with a frosted girdle and nothing else frosted.
    fn frosted_girdle_brilliant() -> Design {
        let mut design = round_brilliant();
        design.render_effects.girdle_frosted = true;
        design
    }

    /// A design with no scale-reference anchor at all: it cannot solve.
    fn unsolvable() -> Design {
        let mut design = Design::fresh(PreformSpec::block(2.0, 1.0, 2.0), 96, 4, 1.62);
        design.tiers.push(ConstraintTier {
            angle_deg: 30.0,
            name: "A".to_string(),
            indices: vec![0.0, 24.0, 48.0, 72.0],
            constraint: MeetConstraint::MeetExisting,
            imported_meet: None,
            original_notes: None,
            detached: Vec::new(),
        });
        design
    }

    fn input(design: Design) -> SideInput {
        let material = resolve_side_material(&design, &[]);
        let metrics_material = resolve_metrics_material(&design, &[]);
        SideInput {
            ray_fluorescent: false,
            design,
            label: "side".to_string(),
            material,
            metrics_material,
        }
    }

    fn session(before: Design, after: Design) -> CompareSession {
        CompareSession::build(input(before), input(after), CompareOrigin::Optimize, POSE)
    }

    fn lighting() -> LightingPreset {
        LightingPreset::RingLights
    }

    /// Four axes whose brilliance is `brilliance` at table up and rises with the square of the
    /// tilt, so a narrower window gives a lower mean; windowing and extinction are flat.
    fn profiles(brilliance: f32) -> Vec<AxisProfile> {
        (0..4)
            .map(|_| AxisProfile {
                brilliance: std::array::from_fn(|index| {
                    let tilt = index as f32 - 90.0;
                    tilt.mul_add(tilt * 0.001, brilliance)
                }),
                windowing: [10.0; 181],
                extinction: [20.0; 181],
                measured: true,
            })
            .collect()
    }

    /// A metrics state whose tilt run has finished with `before` and `after` profiles.
    fn finished_with(before: Vec<AxisProfile>, after: Vec<AxisProfile>) -> SessionMetrics {
        let session = session(round_brilliant(), steeper_crown());
        let mut metrics = SessionMetrics::measure(&session, lighting());
        let _request = metrics.begin_tilt(&session).expect("started");
        assert!(metrics.tilt_finished(1, &TiltOutcome::Profiles { before, after }));
        metrics
    }

    #[test]
    fn two_solving_sides_are_measured_and_the_same_stone_twice_is_no_difference() {
        let session = session(round_brilliant(), round_brilliant());
        let metrics = SessionMetrics::measure(&session, lighting());
        let strip = metrics.strip();
        assert_eq!(strip.rows.len(), 6);
        assert_eq!(strip.rows[5].label, "Contrast");
        let zones = strip.zones.as_ref().expect("both sides carry zone shares");
        assert_eq!(zones.before, zones.after);
        assert_eq!(zones.change, "about the same");
        assert!(
            (zones.before.iter().sum::<f32>() - 100.0).abs() < 1.0,
            "the four parts fill the face"
        );
        assert_eq!(strip.summary, "No clear optical difference.");
        assert_eq!(strip.note, "");
        assert!(strip.tilt_available && !strip.tilt_running && !strip.tilt_done);
        for row in &strip.rows {
            assert_eq!(
                row.before, row.after,
                "{}: the same planes, the same figures",
                row.label
            );
        }
    }

    #[test]
    fn a_changed_crown_angle_gives_a_different_row_set_and_some_words() {
        let session = session(round_brilliant(), steeper_crown());
        let strip = SessionMetrics::measure(&session, lighting()).strip();
        assert_eq!(strip.rows.len(), 6);
        assert!(
            strip.rows.iter().any(|row| row.before != row.after),
            "a steeper crown must move at least one figure"
        );
        assert_ne!(strip.summary, "", "the change is put into words");
    }

    #[test]
    fn the_zones_row_is_built_from_both_sides_and_names_the_moves() {
        let session = session(round_brilliant(), steeper_crown());
        let strip = SessionMetrics::measure(&session, lighting()).strip();
        let zones = strip.zones.expect("both sides carry zone shares");
        let figures = |side: &CompareSide| {
            figures_for(side, lighting())
                .and_then(|figures| figures.aset)
                .expect("a solving side carries zone shares")
        };
        let (was, now) = (figures(&session.before), figures(&session.after));
        assert_eq!(zones.before, zone_parts(&was));
        assert_eq!(zones.after, zone_parts(&now));
        assert_eq!(
            zones.change,
            zones_change_display(&aset_change_text(&was, &now))
        );
    }

    #[test]
    fn the_zone_change_uses_a_real_minus_sign_and_a_middle_dot() {
        assert_eq!(
            zones_change_display("Blue -17, Dark -15"),
            "Blue \u{2212}17 \u{b7} Dark \u{2212}15"
        );
        assert_eq!(zones_change_display("Blue +12"), "Blue +12");
        assert_eq!(zones_change_display("about the same"), "about the same");
    }

    #[test]
    fn a_strip_without_both_sides_has_no_zones_row() {
        let broken = SessionMetrics::measure(&session(round_brilliant(), unsolvable()), lighting());
        assert_eq!(broken.strip().zones, None);
    }

    #[test]
    fn a_frosted_side_is_measured_on_the_frosted_stone() {
        let session = session(round_brilliant(), frosted_brilliant());
        assert!(
            session.before.finishes().is_empty(),
            "a polished side is the all-polished form"
        );
        assert!(
            session.after.finishes().contains(&FacetFinish::Frosted),
            "the frosted tiers reach the finish list"
        );
        let strip = SessionMetrics::measure(&session, lighting()).strip();
        assert!(
            strip.rows.iter().any(|row| row.before != row.after),
            "frosting every facet must move at least one figure"
        );

        let twice = SessionMetrics::measure(
            &self::session(frosted_brilliant(), frosted_brilliant()),
            lighting(),
        )
        .strip();
        for row in &twice.rows {
            assert_eq!(
                row.before, row.after,
                "{}: the same frosted stone gives the same figures",
                row.label
            );
        }
    }

    #[test]
    fn a_polished_side_is_measured_exactly_as_before_frosting_was_scored() {
        let session = session(round_brilliant(), round_brilliant());
        let side = &session.before;
        let direct = pleochroma_editor::metric_deltas::measure_table_up_geom(
            side.stone.as_geometry(),
            &side.metrics_material,
            environment(lighting()),
        );
        let measured = figures_for(side, lighting()).expect("a solving side");
        assert_eq!(
            measured, direct,
            "no frosted facet: the geometry call, bit for bit"
        );
    }

    #[test]
    fn the_frosted_girdle_of_a_side_design_reaches_its_finishes_and_the_tilt_request() {
        let session = session(round_brilliant(), frosted_girdle_brilliant());
        assert_eq!(session.before.finishes(), [] as [FacetFinish; 0]);
        let girdle = session.after.finishes();
        assert!(
            girdle.contains(&FacetFinish::Frosted),
            "the girdle band is frosted"
        );
        assert!(
            girdle.contains(&FacetFinish::Polished),
            "and only the girdle band"
        );
        let mut metrics = SessionMetrics::measure(&session, lighting());
        let request = metrics.begin_tilt(&session).expect("both sides measured");
        assert_eq!(request.sides[0].finishes, [] as [FacetFinish; 0]);
        assert_eq!(
            request.sides[1].finishes, girdle,
            "the tilt run measures the same finishes as the table-up figures"
        );
    }

    #[test]
    fn the_snapshot_sentence_sees_frosting() {
        let polished = round_brilliant();
        let frosted = frosted_brilliant();
        let solved_polished = polished.solve().expect("solves");
        let solved_frosted = frosted.solve().expect("solves");
        let same = snapshot_summary(
            &frosted,
            Some(&solved_frosted),
            &frosted,
            Some(&solved_frosted),
            &[],
            lighting(),
        );
        assert_eq!(same, "No clear optical difference.");
        let moved = snapshot_summary(
            &polished,
            Some(&solved_polished),
            &frosted,
            Some(&solved_frosted),
            &[],
            lighting(),
        );
        assert_ne!(
            moved, "No clear optical difference.",
            "frosting every facet is an optical change"
        );
    }

    #[test]
    fn a_side_that_does_not_solve_has_no_figures_and_the_note_names_it() {
        let after_broken =
            SessionMetrics::measure(&session(round_brilliant(), unsolvable()), lighting());
        let strip = after_broken.strip();
        assert!(strip.rows.is_empty() && strip.summary.is_empty());
        assert_eq!(
            strip.note,
            "The after side does not solve into a closed stone, so there are no optical figures to compare."
        );
        assert!(!strip.tilt_available);

        let before_broken =
            SessionMetrics::measure(&session(unsolvable(), round_brilliant()), lighting());
        assert!(
            before_broken
                .strip()
                .note
                .starts_with("The before side does not solve")
        );

        let both = SessionMetrics::measure(&session(unsolvable(), unsolvable()), lighting());
        assert!(both.strip().note.starts_with("Neither side solves"));
    }

    #[test]
    fn a_tilt_run_starts_once_and_is_tracked_by_its_run_number() {
        let session = session(round_brilliant(), steeper_crown());
        let mut metrics = SessionMetrics::measure(&session, lighting());
        let request = metrics
            .begin_tilt(&session)
            .expect("both sides are measured");
        assert_eq!(request.run, 1);
        assert!(metrics.begin_tilt(&session).is_none(), "one run at a time");
        let strip = metrics.strip();
        assert!(strip.tilt_running && !strip.tilt_available && !strip.tilt_done);

        assert!(metrics.tilt_progress(1, 724));
        assert!((metrics.progress_fraction() - 0.5).abs() < 1e-6);
        assert!(
            !metrics.tilt_progress(2, 800),
            "another run's report is stale"
        );

        assert!(metrics.tilt_finished(
            1,
            &TiltOutcome::Profiles {
                before: profiles(50.0),
                after: profiles(53.0),
            }
        ));
        let strip = metrics.strip();
        assert!(strip.tilt_done && !strip.tilt_running && !strip.tilt_available);
        assert_eq!(strip.rows.len(), 9);
        assert_eq!(strip.rows[6].label, "Tilt Brilliance");
        assert!(
            strip
                .summary
                .lines()
                .last()
                .is_some_and(|line| line.starts_with(
                    "Averaged over all tilts, the after design returns more light (+3 %)"
                )),
            "{}",
            strip.summary
        );
        assert!(
            metrics.begin_tilt(&session).is_none(),
            "the averages are in: nothing to ask for"
        );
        assert!(
            !metrics.tilt_finished(1, &TiltOutcome::Stopped),
            "the run is over"
        );
    }

    #[test]
    fn the_default_range_gives_the_plus_minus_ninety_mean_bit_for_bit() {
        let before = profiles(50.0);
        let after = profiles(53.0);
        let full_before = average_axis_profiles(&before);
        let full_after = average_axis_profiles(&after);
        let metrics = finished_with(before, after);
        let strip = metrics.strip_within(DEFAULT_DISPLAY_TILT_WINDOW_DEG);
        let expected = metric_rows(
            &metrics.before.expect("measured"),
            &metrics.after.expect("measured"),
            Some((&full_before, &full_after)),
        );
        assert_eq!(
            strip.rows, expected,
            "every tilt row is the plus-minus 90 mean"
        );
        assert!(
            strip
                .summary
                .lines()
                .last()
                .is_some_and(|line| line.starts_with("Averaged over all tilts, ")),
            "{}",
            strip.summary
        );
    }

    #[test]
    fn a_new_range_averages_the_kept_profiles_again_and_back_to_ninety_is_bit_equal() {
        let metrics = finished_with(profiles(50.0), profiles(53.0));
        let first = metrics.strip_within(90);
        let narrow = metrics.strip_within(30);
        assert_ne!(
            first.rows, narrow.rows,
            "a window of 30 degrees reads other means"
        );
        assert!(narrow.tilt_done && !narrow.tilt_running);
        assert!(
            narrow
                .summary
                .lines()
                .last()
                .is_some_and(|line| line.starts_with("Averaged over tilts up to 30°, ")),
            "{}",
            narrow.summary
        );
        let again = metrics.strip_within(90);
        assert_eq!(first, again, "back at 90 the first rows return bit for bit");
        let hand = average_axis_profiles_within(&profiles(50.0), 30.0);
        assert_eq!(
            narrow.rows[6].before,
            format!("{:.1} %", hand.brilliance_pct),
            "the 30 degree row is the mean of the kept profiles"
        );
    }

    #[test]
    fn cancelling_stops_the_thread_and_makes_late_reports_stale() {
        let session = session(round_brilliant(), steeper_crown());
        let mut metrics = SessionMetrics::measure(&session, lighting());
        let request = metrics.begin_tilt(&session).expect("started");
        assert!(!request.cancel.load(Ordering::Relaxed));
        assert!(metrics.cancel_tilt());
        assert!(
            request.cancel.load(Ordering::Relaxed),
            "cancel flag is raised"
        );
        assert!(!metrics.cancel_tilt(), "nothing left to cancel");
        assert!(!metrics.tilt_progress(1, 10));
        assert!(!metrics.tilt_finished(1, &TiltOutcome::Stopped));
        let strip = metrics.strip();
        assert!(strip.tilt_available && !strip.tilt_running);
        assert_eq!(strip.note, "", "a cancel is not a failure");
        // A new run can be started and gets a new number.
        let second = metrics.begin_tilt(&session).expect("again");
        assert_eq!(second.run, 2);
    }

    #[test]
    fn dropping_the_session_metrics_stops_a_running_tilt() {
        let session = session(round_brilliant(), steeper_crown());
        let mut metrics = SessionMetrics::measure(&session, lighting());
        let request = metrics.begin_tilt(&session).expect("started");
        drop(metrics);
        assert!(request.cancel.load(Ordering::Relaxed));
    }

    #[test]
    fn a_stop_nobody_asked_for_shows_as_a_failure_and_can_be_retried() {
        let session = session(round_brilliant(), steeper_crown());
        let mut metrics = SessionMetrics::measure(&session, lighting());
        let _request = metrics.begin_tilt(&session).expect("started");
        assert!(metrics.tilt_finished(1, &TiltOutcome::Stopped));
        let strip = metrics.strip();
        assert!(
            strip
                .note
                .starts_with("The tilt average stopped after an internal error")
        );
        assert!(strip.tilt_available, "Failed allows another try");
        assert_eq!(strip.rows.len(), 6);
        assert!(metrics.begin_tilt(&session).is_some());
    }

    #[test]
    fn a_thread_that_would_not_start_is_reported_and_retryable() {
        let session = session(round_brilliant(), steeper_crown());
        let mut metrics = SessionMetrics::measure(&session, lighting());
        let _request = metrics.begin_tilt(&session).expect("started");
        assert!(
            metrics
                .tilt_failed_to_start(1, "The tilt average could not start: no thread.".to_owned())
        );
        assert_eq!(
            metrics.strip().note,
            "The tilt average could not start: no thread."
        );
        assert!(
            !metrics.tilt_failed_to_start(1, "again".to_owned()),
            "no longer running"
        );
    }

    static REPORTS: Mutex<Vec<(u64, u64, bool)>> = Mutex::new(Vec::new());

    fn collect(report: TiltReport) {
        let TiltReport {
            session_id,
            run,
            event,
        } = report;
        let stopped = matches!(event, TiltEvent::Finished(TiltOutcome::Stopped));
        REPORTS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push((session_id, run, stopped));
    }

    #[test]
    fn a_cancelled_tilt_thread_still_reports_that_it_is_over() {
        let session = session(round_brilliant(), steeper_crown());
        let mut metrics = SessionMetrics::measure(&session, lighting());
        let request = metrics.begin_tilt(&session).expect("started");
        // Cancelled before the thread looks: its first step answers no.
        request.cancel.store(true, Ordering::Relaxed);
        spawn_tilt(77, request, collect).expect("the thread starts");
        let give_up = Instant::now() + Duration::from_secs(60);
        loop {
            let seen = REPORTS
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .iter()
                .any(|&(session_id, run, stopped)| session_id == 77 && run == 1 && stopped);
            if seen {
                break;
            }
            assert!(
                Instant::now() < give_up,
                "the thread never reported its end"
            );
            thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn the_snapshot_sentence_names_the_current_design_and_needs_both_to_close() {
        let snapshot = round_brilliant();
        let steeper = steeper_crown();
        let solved_a = snapshot.solve().expect("solves");
        let solved_b = steeper.solve().expect("solves");
        let same = snapshot_summary(
            &snapshot,
            Some(&solved_a),
            &snapshot,
            Some(&solved_a),
            &[],
            lighting(),
        );
        assert_eq!(same, "No clear optical difference.");
        let moved = snapshot_summary(
            &snapshot,
            Some(&solved_a),
            &steeper,
            Some(&solved_b),
            &[],
            lighting(),
        );
        assert!(!moved.contains('\n'), "one line");
        assert!(
            moved == "No clear optical difference." || moved.starts_with("The current design"),
            "{moved}"
        );
        let missing = snapshot_summary(&snapshot, None, &steeper, Some(&solved_b), &[], lighting());
        assert_eq!(missing, SNAPSHOT_NO_FIGURES);
    }

    #[test]
    fn a_measured_session_is_unrated_until_the_host_starts_the_rating() {
        let session = session(round_brilliant(), steeper_crown());
        let metrics = SessionMetrics::measure(&session, lighting());
        let strip = metrics.strip();
        assert_eq!(strip.pattern_state, PATTERN_UNRATED);
        assert_eq!(strip.pattern_row_count, 0);
        assert_eq!(strip.rows.len(), 6, "no pattern rows before the rating");
        assert_eq!(strip.pattern_missing, PATTERN_MISSING_TEXT);
        assert_eq!(strip.pattern_sentence, "");
    }

    #[test]
    fn a_shown_session_begins_the_rating_and_the_tilt_run_at_once() {
        let session = session(round_brilliant(), steeper_crown());
        let mut metrics = SessionMetrics::measure(&session, lighting());
        let pattern = metrics
            .begin_pattern(&session, false)
            .expect("the rating starts");
        let tilt = metrics.begin_tilt(&session).expect("the tilt run starts");
        assert_ne!(pattern.run, tilt.run, "each run has its own number");
        let strip = metrics.strip();
        assert_eq!(strip.pattern_state, PATTERN_RATING);
        assert_eq!(strip.pattern_missing, PATTERN_RATING_TEXT);
        assert!(strip.tilt_running && !strip.tilt_available && !strip.tilt_done);
        assert!(strip.note.is_empty(), "nothing failed: {:?}", strip.note);
    }

    #[test]
    fn a_side_that_does_not_solve_cannot_be_rated() {
        let session = session(round_brilliant(), unsolvable());
        let mut metrics = SessionMetrics::measure(&session, lighting());
        assert!(metrics.begin_pattern(&session, false).is_none());
        assert_eq!(metrics.strip().pattern_state, PATTERN_NONE);
    }

    #[test]
    fn a_running_rating_blocks_a_second_one_and_a_stale_report_changes_nothing() {
        let session = session(round_brilliant(), steeper_crown());
        let mut metrics = SessionMetrics::measure(&session, lighting());
        let request = metrics.begin_pattern(&session, false).expect("started");
        assert_eq!(metrics.strip().pattern_state, PATTERN_RATING);
        assert_eq!(metrics.strip().pattern_missing, PATTERN_RATING_TEXT);
        assert!(metrics.begin_pattern(&session, false).is_none());
        assert!(!metrics.pattern_finished(request.run + 1, PatternOutcome::Stopped));
        assert!(metrics.pattern_finished(request.run, PatternOutcome::Stopped));
        let strip = metrics.strip();
        assert_eq!(strip.pattern_state, PATTERN_UNRATED);
        assert!(strip.note.contains("pattern rating stopped"));
        assert!(
            metrics.begin_pattern(&session, false).is_some(),
            "asked again"
        );
    }
}
