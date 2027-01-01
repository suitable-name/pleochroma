//! The optical figures of the compare window: the data behind its metrics strip.
//!
//! Each solved side is measured table up (brilliance, windowing, extinction, fire and
//! scintillation, [`crate::metric_deltas::measure_table_up_finished`], concave tools and
//! frosted facets and girdle included) in its own material and under the grading tray
//! (`canonical_environment`, which `measure_table_up_finished` itself uses; scores never
//! follow the viewport's lighting).
//!
//! [`SessionMetrics`] is the pure state of one session: the measured figures and the state
//! of the tilt average and of the pattern rating, guarded by a run number, so a late report
//! of a cancelled or replaced run changes nothing. The front end runs the traces on threads
//! of its own: it takes a [`TiltRequest`] from [`SessionMetrics::begin_tilt`] and a
//! [`PatternRunRequest`] from [`SessionMetrics::begin_pattern`], feeds progress and results
//! back through [`SessionMetrics::tilt_progress`], [`SessionMetrics::tilt_finished`],
//! [`SessionMetrics::pattern_finished`] and the failure entries, and reads the text the
//! strip shows from [`SessionMetrics::strip`].
//!
//! The tilt average over four axes (2 x 721 traced poses) keeps the four 181-point profiles
//! of each side; the rows are their mean over the caller's "Tilt Average Range" (every tilt
//! to 90 degrees by default), taken when the strip is built, so a change of the range shows
//! at once without tracing again. The pattern rating traces the rock stack of each side
//! under the grading tray and hands back the figures and the maps in both palettes
//! ([`PaletteMaps`]).
//!
//! A front end that evaluates the tilts and the rock stacks elsewhere (the browser's
//! figures Worker) feeds the table-up figures through [`SessionMetrics::from_measured`] and
//! starts the tilt run and the pattern rating with [`SessionMetrics::begin_tilt_remote`]
//! and [`SessionMetrics::begin_pattern_remote`]; the results come in through the same
//! reporting calls.

#[cfg(test)]
mod tests;

use super::session::{CompareSession, CompareSide};
use crate::{
    metric_deltas::{
        DEFAULT_SUBJECT, MetricRow, OpticalFigures, PATTERN_REFLECTION_LABEL, aset_change_text,
        average_axis_profiles_within, describe_metric_deltas_within, measure_table_up_finished,
        metric_rows_with_pattern, pattern_sentence,
    },
    sweep::TiltAverages,
};
use pleochroma::{
    color::metrics::{
        AsetAreaShares, AxisProfile, FinishedStone, PatternFigures, PatternStack, total_evaluations,
    },
    optics::{materials::GemMaterial, raytracer::FacetFinish},
    renderer::{PatternLayer, pattern_map_rgba},
};
use pleochroma_solid::preview::StoneGeometryBuf;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

/// The side of one pattern map in pixels (4 px a cell at grid 64).
pub const MAP_SIZE: u32 = 256;

/// One side of a pattern run: the stone, the finish of each of its facets and its material.
pub struct PatternSide {
    /// The planes and concave tools.
    pub stone: StoneGeometryBuf,
    /// The frosted facets and girdle (`CompareSide::finishes`); empty for a polished stone.
    pub finishes: Vec<FacetFinish>,
    /// The material the figures are measured in.
    pub material: GemMaterial,
}

/// What a pattern run needs, owned so it can move to its thread.
pub struct PatternRunRequest {
    /// The run number the report carries.
    pub run: u64,
    /// Raised to stop the run.
    pub cancel: Arc<AtomicBool>,
    /// The two sides: the "before" side first.
    pub sides: [PatternSide; 2],
}

/// A straight-alpha RGBA8 map, `MAP_SIZE` pixels square, top row first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MapPixels {
    /// The pixels, four bytes each.
    pub rgba: Vec<u8>,
}

/// The two maps of one side.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SideMaps {
    /// "Static When Rocked".
    pub static_map: MapPixels,
    /// "Viewer's Reflection".
    pub reflection_map: MapPixels,
}

/// The two maps of one side in both palettes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaletteMaps {
    /// In the standard palette.
    pub standard: SideMaps,
    /// In the high-contrast palette.
    pub high_contrast: SideMaps,
}

impl PaletteMaps {
    /// Both palettes painted from one `stack`.
    #[must_use]
    pub fn of(stack: &PatternStack) -> Self {
        let paint = |high_contrast| {
            let (static_rgba, reflection_rgba) = pattern_maps(stack, high_contrast);
            SideMaps {
                static_map: MapPixels { rgba: static_rgba },
                reflection_map: MapPixels {
                    rgba: reflection_rgba,
                },
            }
        };
        Self {
            standard: paint(false),
            high_contrast: paint(true),
        }
    }

    /// The maps of the palette that is on.
    #[must_use]
    pub const fn shown(&self, high_contrast: bool) -> &SideMaps {
        if high_contrast {
            &self.high_contrast
        } else {
            &self.standard
        }
    }
}

/// What a pattern run measured on one side.
#[derive(Debug, Clone, PartialEq)]
pub struct RatedSide {
    /// The rock stack's figures.
    pub figures: PatternFigures,
    /// The maps drawn from the same stack.
    pub maps: PaletteMaps,
}

/// How a pattern run ended.
pub enum PatternOutcome {
    /// Both sides were rated: the "before" side first.
    Rated(Box<[RatedSide; 2]>),
    /// The run was stopped, or its thread died.
    Stopped,
}

/// One side of a tilt run: the stone, the finish of each of its facets and its material.
pub struct TiltSide {
    /// The planes and concave tools.
    pub stone: StoneGeometryBuf,
    /// The frosted facets and girdle (`CompareSide::finishes`); empty for a polished stone.
    pub finishes: Vec<FacetFinish>,
    /// The material the figures are measured in.
    pub material: GemMaterial,
}

/// What a tilt run needs, owned so it can move to its thread.
pub struct TiltRequest {
    /// The run number the reports carry.
    pub run: u64,
    /// Raised to stop the run.
    pub cancel: Arc<AtomicBool>,
    /// The two sides: the "before" side first.
    pub sides: [TiltSide; 2],
}

/// How a tilt run ended.
pub enum TiltOutcome {
    /// Both sides finished: the four axis profiles of each.
    Profiles {
        /// The "before" side's profiles.
        before: Vec<AxisProfile>,
        /// The "after" side's profiles.
        after: Vec<AxisProfile>,
    },
    /// The run was stopped, or its thread died.
    Stopped,
    /// The run could not trace its poses: the sentence for the strip.
    Failed(String),
}

/// The two maps of one side's rock stack as straight-alpha RGBA8, top row first.
///
/// "Static When Rocked" first, then "Viewer's Reflection", each `MAP_SIZE` pixels square;
/// the palette is the high-contrast one when `high_contrast` is set.
#[must_use]
pub fn pattern_maps(stack: &PatternStack, high_contrast: bool) -> (Vec<u8>, Vec<u8>) {
    (
        pattern_map_rgba(
            stack,
            PatternLayer::StaticWhenRocked,
            MAP_SIZE,
            high_contrast,
        ),
        pattern_map_rgba(
            stack,
            PatternLayer::ViewerReflection,
            MAP_SIZE,
            high_contrast,
        ),
    )
}

/// The table-up figures of `side` in its own material, concave tools and frosted facets and
/// girdle included.
///
/// `None` when it does not solve into a closed stone or its material is refused (there is
/// nothing honest to measure).
#[must_use]
pub fn figures_for(side: &CompareSide) -> Option<OpticalFigures> {
    if !side.is_solved() || side.bounding_radius.is_none() || side.stone.planes.is_empty() {
        return None;
    }
    let material = side.material.as_ref().ok()?;
    let finishes = side.finishes();
    Some(measure_table_up_finished(
        FinishedStone::new(side.stone.as_geometry(), &finishes),
        material,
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
    /// Not started yet (the front end starts it as soon as the strip is shown), or
    /// cancelled.
    NotRun,
    /// Running on a worker thread of the front end.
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
    /// Not started yet: the front end starts it as soon as the strip is shown.
    NotRated,
    /// Running on a worker thread of the front end.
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
pub struct SessionMetrics {
    before: Option<OpticalFigures>,
    after: Option<OpticalFigures>,
    /// The refused material's sentence of the first side that has one: the reason that side has
    /// no figures, shown instead of the closed-stone note.
    material_refusal: Option<String>,
    /// A side of the session is absent: there is nothing to compare and the strip is empty.
    one_sided: bool,
    tilt: TiltState,
    pattern: PatternState,
    runs: u64,
}

/// The strip's pattern state: no pattern row at all (a side has no figures).
pub const PATTERN_NONE: i32 = 0;
/// The strip's pattern state: the "Rate the Pattern" row and the frame.
pub const PATTERN_UNRATED: i32 = 1;
/// The strip's pattern state: the rating runs; the button reads "Rating...".
pub const PATTERN_RATING: i32 = 2;
/// The strip's pattern state: the three rows, the sentence and the pair.
pub const PATTERN_RATED: i32 = 3;

/// The line of the "Rate the Pattern" row and its full sentence for each state of the rating;
/// both are empty once the pattern is rated.
fn pattern_row_text(state: &PatternState) -> (&'static str, String) {
    match state {
        PatternState::NotRated => (
            "Pattern: not rated yet",
            "The rating of both stones starts by itself in a moment.".to_owned(),
        ),
        PatternState::Running { .. } => (
            "Pattern: measuring",
            "The viewer's reflection, the static area and the light mix of both stones are \
             being measured."
                .to_owned(),
        ),
        PatternState::Failed(reason) => ("Pattern: rating failed", reason.clone()),
        PatternState::Rated(_) => ("", String::new()),
    }
}

/// The Zones (ASET-style) row of the strip: both sides' shares and the words for the change.
/// The row is neutral: it carries no better or worse.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct ZonesRow {
    /// The "before" side's Red, Green, Blue and Dark shares, percent of the stone's face.
    pub before: [f32; 4],
    /// The "after" side's Red, Green, Blue and Dark shares.
    pub after: [f32; 4],
    /// `Blue −17 · Dark −15` (real minus sign, middle dot), or `about the same`.
    pub change: String,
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

/// The text of the strip, ready to push into the front end's model.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct StripText {
    /// The table rows; empty when there are no figures.
    pub rows: Vec<MetricRow>,
    /// The Zones (ASET-style) row; `None` unless both sides were traced for zones.
    pub zones: Option<ZonesRow>,
    /// The sentences, one per line.
    pub summary: String,
    /// A dimmed line: why there are no figures, or why the tilt run failed.
    pub note: String,
    /// Whether the "Tilt average" button works: both sides have figures and no run is going
    /// or finished.
    pub tilt_available: bool,
    /// Whether a tilt run is going.
    pub tilt_running: bool,
    /// Whether the tilt averages are in the table.
    pub tilt_done: bool,
    /// How far the tilt run is, 0 to 1.
    pub tilt_progress: f32,
    /// `PATTERN_NONE`, `PATTERN_UNRATED`, `PATTERN_RATING` or `PATTERN_RATED`.
    pub pattern_state: i32,
    /// The index in `rows` before which the pattern rows (or the "Rate the Pattern" row) stand: after
    /// Contrast, before the tilt rows.
    pub pattern_first_row: i32,
    /// How many pattern rows `rows` holds (0 or 3).
    pub pattern_row_count: i32,
    /// The short line of the "Rate the Pattern" row; empty without that row.
    pub pattern_missing: String,
    /// The full sentence behind `pattern_missing`, its tooltip; empty without that row.
    pub pattern_missing_hint: String,
    /// The sentence over the map pair; empty unless both sides are rated.
    pub pattern_sentence: String,
}

impl SessionMetrics {
    /// Measures the sides of `session` that are there table up under the grading tray, as the
    /// tilt run and the pattern rating score.
    #[must_use]
    pub fn measure<S: AsRef<CompareSide>>(session: &CompareSession<S>) -> Self {
        let [before, after] = session.sides();
        Self {
            before: before.and_then(figures_for),
            after: after.and_then(figures_for),
            material_refusal: [before, after]
                .into_iter()
                .flatten()
                .find_map(|side| side.material.as_ref().err().cloned()),
            one_sided: before.is_none() || after.is_none(),
            tilt: TiltState::NotRun,
            pattern: PatternState::NotRated,
            runs: 0,
        }
    }

    /// The metrics of a session whose table-up figures were measured elsewhere (on the
    /// figures Worker): each side's figures, `None` when that side gave none, and the
    /// refused material's sentence of the first side that has one, if any. Start the tilt
    /// run and the pattern rating with [`Self::begin_tilt_remote`] and
    /// [`Self::begin_pattern_remote`].
    #[must_use]
    pub const fn from_measured(
        before: Option<OpticalFigures>,
        after: Option<OpticalFigures>,
        material_refusal: Option<String>,
    ) -> Self {
        Self {
            before,
            after,
            material_refusal,
            one_sided: false,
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
    /// request goes to the front end's pattern worker.
    pub fn begin_pattern<S: AsRef<CompareSide>>(
        &mut self,
        session: &CompareSession<S>,
    ) -> Option<PatternRunRequest> {
        if !self.can_begin_pattern() {
            return None;
        }
        // A side with figures has a usable material; one without is never rated.
        let [Some(before), Some(after)] = session.sides().map(|side| {
            let side = side?;
            let material = side.material.clone().ok()?;
            Some(PatternSide {
                stone: side.stone.clone(),
                finishes: side.finishes(),
                material,
            })
        }) else {
            return None;
        };
        self.runs += 1;
        let cancel = Arc::new(AtomicBool::new(false));
        self.pattern = PatternState::Running {
            run: self.runs,
            _stop: CancelOnDrop(Arc::clone(&cancel)),
        };
        Some(PatternRunRequest {
            run: self.runs,
            cancel,
            sides: [before, after],
        })
    }

    /// Starts a pattern rating whose rock stacks are traced elsewhere (on the figures
    /// Worker): `None` unless [`SessionMetrics::can_begin_pattern`]. The returned run number
    /// tags the reports ([`SessionMetrics::pattern_finished`],
    /// [`SessionMetrics::pattern_failed_to_start`]).
    pub fn begin_pattern_remote(&mut self) -> Option<u64> {
        if !self.can_begin_pattern() || !self.both_measured() {
            return None;
        }
        self.runs += 1;
        let cancel = Arc::new(AtomicBool::new(false));
        self.pattern = PatternState::Running {
            run: self.runs,
            _stop: CancelOnDrop(cancel),
        };
        Some(self.runs)
    }

    /// Records the end of pattern run `run`; `false` when it is not the running run.
    pub fn pattern_finished(&mut self, run: u64, outcome: PatternOutcome) -> bool {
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
    pub fn pattern_failed_to_start(&mut self, run: u64, reason: String) -> bool {
        if !matches!(&self.pattern, PatternState::Running { run: current, .. } if *current == run) {
            return false;
        }
        self.pattern = PatternState::Failed(reason);
        true
    }

    /// The rated sides' maps once both are in: the "before" side first.
    #[must_use]
    pub fn pattern_sides(&self) -> Option<&[RatedSide; 2]> {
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
    /// request goes to the front end's tilt worker.
    pub fn begin_tilt<S: AsRef<CompareSide>>(
        &mut self,
        session: &CompareSession<S>,
    ) -> Option<TiltRequest> {
        if !self.can_begin_tilt() {
            return None;
        }
        // A side with figures has a usable material; one without is never rated.
        let [Some(before), Some(after)] = session.sides().map(|side| {
            let side = side?;
            let material = side.material.clone().ok()?;
            Some(TiltSide {
                stone: side.stone.clone(),
                finishes: side.finishes(),
                material,
            })
        }) else {
            return None;
        };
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
            sides: [before, after],
        })
    }

    /// Starts a tilt run whose poses are evaluated elsewhere (on the figures Worker): `None`
    /// unless [`SessionMetrics::can_begin_tilt`]. The returned run number tags the reports
    /// ([`SessionMetrics::tilt_progress`], [`SessionMetrics::tilt_finished`],
    /// [`SessionMetrics::tilt_failed_to_start`]).
    pub fn begin_tilt_remote(&mut self) -> Option<u64> {
        if !self.can_begin_tilt() || !self.both_measured() {
            return None;
        }
        self.runs += 1;
        let cancel = Arc::new(AtomicBool::new(false));
        self.tilt = TiltState::Running {
            run: self.runs,
            _stop: CancelOnDrop(cancel),
            done: 0,
            total: 2 * total_evaluations(),
        };
        Some(self.runs)
    }

    /// Cancels a running tilt run; `false` when none is running. The run's late reports
    /// are ignored from here on.
    pub fn cancel_tilt(&mut self) -> bool {
        if matches!(self.tilt, TiltState::Running { .. }) {
            // Dropping the state stops the thread.
            self.tilt = TiltState::NotRun;
            true
        } else {
            false
        }
    }

    /// Records a progress report of `run`; `false` when it is not the running run.
    pub const fn tilt_progress(&mut self, run: u64, finished: usize) -> bool {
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
    pub fn tilt_finished(&mut self, run: u64, outcome: &TiltOutcome) -> bool {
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
            TiltOutcome::Failed(sentence) => TiltState::Failed(sentence.clone()),
        };
        true
    }

    /// Records that the tilt thread of `run` could not be started.
    pub fn tilt_failed_to_start(&mut self, run: u64, reason: String) -> bool {
        if !matches!(&self.tilt, TiltState::Running { run: current, .. } if *current == run) {
            return false;
        }
        self.tilt = TiltState::Failed(reason);
        true
    }

    /// How far the running tilt run is, 0 to 1 (0 when none is running).
    #[must_use]
    pub fn progress_fraction(&self) -> f32 {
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
                    average_axis_profiles_within(before, max_tilt)?,
                    average_axis_profiles_within(after, max_tilt)?,
                ))
            }
            _ => None,
        }
    }

    /// What the strip shows now, with the tilt rows and the tilt sentence over the tilts up to
    /// `window_deg` each way -- the caller's "Tilt Average Range" choice. Nothing is traced:
    /// the tilt averages are taken from the kept profiles.
    #[must_use]
    pub fn strip(&self, window_deg: u8) -> StripText {
        // An absent side is not a side that does not solve: nothing is said about it.
        if self.one_sided {
            return StripText::default();
        }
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
            let (line, hint) = pattern_row_text(&self.pattern);
            line.clone_into(&mut text.pattern_missing);
            text.pattern_missing_hint = hint;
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
        } else if let Some(reason) = &self.material_refusal {
            text.note.clone_from(reason);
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
