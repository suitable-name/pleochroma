//! The Baseline's figures rule: what the Baseline holds, which scoring job comes next, when
//! the figures are out of date and what the strip shows.
//!
//! The book is the rule; front ends feed it.
//!
//! It holds the Slint-free state of the Baseline
//! strip, and every time is a `u64` millisecond value the caller passes in, so the crate
//! keeps no clock. A front end calls, on its own timer:
//!
//! 1. [`BaselineBook::sync_baseline`] with its Baseline store's marker (the epoch and whether
//!    a Baseline is held);
//! 2. [`BaselineBook::tick`] with the design's current generation and whether a solve runs;
//! 3. [`BaselineBook::next_job`] while no job is in flight and no other job holds the cores,
//!    runs the scoring it answers and hands the result to [`BaselineBook::file_parts`], or a
//!    scoring that died to [`BaselineBook::fail_job`];
//! 4. [`BaselineBook::view`] with the store marker, the origin word
//!    ([`Origin::label`]) and the Tilt Average Range, and pushes the view when it changed.
//!
//! The front end also calls [`BaselineBook::baseline_installed`] after its store installed a
//! Baseline, [`BaselineBook::feed`] with the solved masts every time the editor publishes a
//! solve, and [`BaselineBook::toggle_tilt`] for "Measure Tilt".
//!
//! Figures belong to the material the scoring traces: before it asks for a job or files one,
//! the front end hands that resolved material to [`BaselineBook::set_material`]. A result of
//! another material is dropped when it arrives and is not handed out when it is asked for.
//!
//! The scoring itself is the caller's one scoring call. "Measure Tilt" asks for the tilt
//! profiles of the Baseline and of the design now; the book remembers which side still owes
//! them and never measures again when only the Tilt Average Range changes: the cells average
//! the kept profiles over the range each time the view is built.
//!
//! What the strip says, sentence and cells, is in `shown`.

use super::present::{self, Origin, Status, View};
use crate::{
    material_lookup::{MaterialProblem, StoneMaterial},
    metric_deltas::average_axis_profiles_within,
    sweep::RowMetrics,
};
use pleochroma::{color::metrics::AxisProfile, geometry::meet_solver::SolvedTier};
use pleochroma_cut_core::{Design, MaterialSelection};
use std::sync::Arc;

mod host;
mod shown;

pub use host::{Optics, baseline_subject};

/// How often the strip's clock ticks, in milliseconds.
pub const TICK_MS: u64 = 100;

/// How long after the last solve the design is scored, in milliseconds: a drag or a burst
/// of edits scores once, at its end.
pub const DEBOUNCE_MS: u64 = 300;

/// How long the design may be ahead of its last solve before the figures are called out of
/// date, in milliseconds: the auto-solve normally catches up within this.
pub const STALE_GRACE_MS: u64 = 1000;

/// How long a sentence about a passing event (a refused tilt measurement, a re-scored
/// Baseline) stays under the figures, in milliseconds.
pub const NOTE_HOLD_MS: u64 = 6000;

/// Which design of the strip a scoring job scores: the Baseline or the design now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Side {
    /// The Baseline held in the front end's store.
    Baseline,
    /// The fed design, from the masts of its last solve.
    Design,
}

impl Side {
    const fn index(self) -> usize {
        match self {
            Self::Baseline => 0,
            Self::Design => 1,
        }
    }
}

/// A scoring job for the front end to run on its scoring path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScoreJob {
    /// The design to score.
    pub side: Side,
    /// The design generation whose masts the figures describe (the fed design's).
    pub generation: u64,
    /// Also measure the tilt performance (the four axis profiles).
    pub tilt: bool,
    /// Counts the changes of the traced material ([`BaselineBook::set_material`]): a result
    /// of a job handed out before the last change is not filed.
    pub material_revision: u64,
}

/// What [`BaselineBook::feed`] asks the front end to do besides storing the masts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FeedOutcome {
    /// The fed masts fill the masts of the Baseline that is awaiting them: the front end
    /// stores the masts on its Baseline snapshot.
    pub fill_baseline_masts: bool,
    /// The running tilt measurement is of an older design: the front end cancels it.
    pub cancel_tilt: bool,
}

/// The figures one finished scoring job hands back for its side.
#[derive(Debug, Clone, PartialEq)]
pub struct ScoredPart {
    /// The whole comparison key the figures are filed under: the trial key of the design
    /// scored (material, optics, effects and axis).
    pub key: String,
    /// The scored figures; `None` is a design that gives no stone.
    pub metrics: Option<RowMetrics>,
    /// The tilt profiles behind the tilt average, when the job measured tilt.
    pub tilt_profiles: Option<Vec<AxisProfile>>,
}

/// The masts of the design now, as the last solve produced them.
#[derive(Debug, Clone)]
pub struct Fed {
    /// The design the masts belong to.
    pub design: Arc<Design>,
    /// The solved masts, one per tier.
    pub solved: Vec<SolvedTier>,
    /// The design generation the masts belong to.
    pub generation: u64,
    /// Counts the feeds, so figures scored from an older feed are told from these.
    pub serial: u64,
    /// When the feed arrived, in milliseconds (the debounce counts from it).
    pub at_ms: u64,
}

/// The figures of the design now.
#[derive(Debug, Clone)]
struct DesignFigures {
    /// The feed they were scored from.
    serial: u64,
    /// The design generation they describe.
    generation: u64,
    /// The material they were scored under.
    key: MaterialSelection,
    /// The optics they were scored under ([`BaselineBook::optics_of`]).
    under: Optics,
    /// The whole comparison key they were scored under (the trial key of the design).
    full_key: String,
    /// `None`: the design gives no stone.
    metrics: Option<RowMetrics>,
    /// The tilt profiles behind `metrics.tilt`, when "Measure Tilt" ran for this design.
    tilt_profiles: Option<Vec<AxisProfile>>,
}

/// The Baseline's own state: which one it is, and its figures once scored.
#[derive(Debug, Clone)]
pub struct BaselineFigures {
    /// The held Baseline's epoch: another epoch is another Baseline, whose figures are not
    /// these.
    pub epoch: u64,
    /// Whether a Baseline is held at all.
    pub present: bool,
    /// How the Baseline came to be, for the strip's label.
    pub origin: Origin,
    /// When the Baseline was installed, in milliseconds.
    pub since_ms: u64,
    /// The design generation the Baseline was taken at, while it still lacks masts: the
    /// solve of that generation fills them in.
    pub awaiting_generation: Option<u64>,
    /// The optics the figures were scored under, and the figures (`None`: no stone).
    pub scored: Option<(Optics, Option<RowMetrics>)>,
    /// The figures and tilt profiles of the optics before the last re-score: what the figures of
    /// the design are still compared with until it is scored under the new optics too.
    replaced: Option<Replaced>,
    /// The whole comparison key the Baseline was scored under (material, optics, the
    /// Baseline's own effects and axis): what the Trials compare their keys with.
    pub scored_key: String,
    /// The tilt profiles behind the Baseline's `tilt` average, when they were measured.
    pub scored_profiles: Option<Vec<AxisProfile>>,
    /// The material the Baseline was re-scored for after a change, until the view has said so.
    pub rescored_for: Option<String>,
    /// The `Debug` text of the held design, when the book was given it: what compares a design
    /// with the held one without storing the design twice.
    pub design_text: Option<String>,
}

impl BaselineFigures {
    /// A Baseline with no figures yet.
    #[must_use]
    pub const fn new(
        epoch: u64,
        origin: Origin,
        since_ms: u64,
        awaiting_generation: Option<u64>,
    ) -> Self {
        Self {
            epoch,
            present: true,
            origin,
            since_ms,
            awaiting_generation,
            scored: None,
            replaced: None,
            scored_key: String::new(),
            scored_profiles: None,
            rescored_for: None,
            design_text: None,
        }
    }
}

/// Baseline figures that a re-score under other optics has replaced.
#[derive(Debug, Clone)]
struct Replaced {
    under: Optics,
    metrics: Option<RowMetrics>,
    profiles: Option<Vec<AxisProfile>>,
}

/// A job in flight, with what its figures will be filed under.
#[derive(Debug, Clone)]
struct Run {
    side: Side,
    tilt: bool,
    /// The tilt request the job belongs to ([`BaselineBook::tilt_serial`]).
    tilt_serial: u64,
    serial: u64,
    generation: u64,
    epoch: u64,
    key: MaterialSelection,
    under: Optics,
    /// [`ScoreJob::material_revision`] of the job.
    material_revision: u64,
}

impl Run {
    /// Whether `job` is the job in flight.
    fn answers(&self, job: ScoreJob) -> bool {
        self.side == job.side
            && self.generation == job.generation
            && self.tilt == job.tilt
            && self.material_revision == job.material_revision
    }
}

/// What the strip remembers between ticks, and what it decides at each one.
#[derive(Debug, Clone)]
pub struct BaselineBook {
    fed: Option<Fed>,
    /// The design generation a design was opened at: a solve of an older generation belongs
    /// to the design before it and is dropped.
    floor_generation: u64,
    next_serial: u64,
    design: Option<DesignFigures>,
    baseline: BaselineFigures,
    run: Option<Run>,
    /// The last job of each side ([`Side::index`]) that failed, without tilt and with it: a
    /// failed tilt measurement does not forget the failure of the plain scoring.
    failed: [[Option<Run>; 2]; 2],
    /// "Measure Tilt" was pressed and not every side has delivered its tilt profiles yet.
    tilt_requested: bool,
    /// Counts the tilt requests: a side whose [`Self::tilt_measured`] entry differs owes
    /// the profiles of the current request.
    tilt_serial: u64,
    /// For each side ([`Side::index`]): the tilt request whose profiles it filed, `0` when
    /// it has none.
    tilt_measured: [u64; 2],
    /// The design generation the front end last reported to [`Self::tick`].
    current_generation: u64,
    /// Since when the design has been ahead of its last solve.
    stale_since_ms: Option<u64>,
    /// Why the last "Measure Tilt" could not run, and when it was said.
    refusal: Option<(String, u64)>,
    /// The sentence of a re-scored Baseline, and when it was first shown.
    rescored: Option<(String, u64)>,
    /// Whether the last [`Self::tick`] found the strip dimmed.
    stale_view: bool,
    /// What only the front end knows of the fed material's optics ([`Self::set_library_optics`]).
    library_optics: String,
    /// The fed material as the scoring traces it, or why it cannot be resolved; `None` until
    /// the front end said ([`Self::set_material`]).
    material: Option<Result<StoneMaterial, MaterialProblem>>,
    /// Counts the changes of the traced material.
    material_revision: u64,
}

impl BaselineBook {
    /// A book with no design, no masts and no Baseline.
    #[must_use]
    pub const fn new() -> Self {
        let mut baseline = BaselineFigures::new(0, Origin::Set, 0, None);
        baseline.present = false;
        Self {
            fed: None,
            floor_generation: 0,
            next_serial: 0,
            design: None,
            baseline,
            run: None,
            failed: [[None, None], [None, None]],
            tilt_requested: false,
            tilt_serial: 0,
            tilt_measured: [0; 2],
            current_generation: 0,
            stale_since_ms: None,
            refusal: None,
            rescored: None,
            stale_view: false,
            library_optics: String::new(),
            material: None,
            material_revision: 0,
        }
    }

    /// A new Baseline was installed (`epoch`): its figures are not the old ones.
    ///
    /// A design that was just opened also drops everything about the design before it. `now_ms`
    /// is the install time, from which the strip label counts its age. `design` is the held
    /// design; the front end's store installed the snapshot itself.
    ///
    /// The answer says whether this ended the job in flight, which the front end then cancels:
    /// a job that scores the Baseline before this one, and after an open any job.
    #[must_use]
    pub fn baseline_installed(
        &mut self,
        epoch: u64,
        origin: Origin,
        awaiting: Option<u64>,
        design: &Design,
        now_ms: u64,
    ) -> bool {
        let held = design_text(design);
        let stopped = self.replace_baseline(BaselineFigures::new(epoch, origin, now_ms, awaiting));
        // Set as Baseline on the design that is open and already scored: the Baseline's figures are
        // the design's own, so the card shows them (no change) at once and not dashes while the
        // Baseline is scored again.
        if origin == Origin::Set
            && let (Some(fed), Some(figures)) = (&self.fed, &self.design)
            && figures.serial == fed.serial
            && self.is_current(&figures.under, &fed.design)
            && held == design_text(&fed.design)
        {
            self.baseline.scored = Some((figures.under.clone(), figures.metrics));
            self.baseline.scored_key.clone_from(&figures.full_key);
            self.baseline.scored_profiles = figures.tilt_profiles.clone();
            self.tilt_measured[Side::Baseline.index()] = self.tilt_measured[Side::Design.index()];
        }
        self.baseline.design_text = Some(held);
        if origin != Origin::Opened {
            return stopped;
        }
        self.floor_generation = awaiting.unwrap_or(0);
        self.failed = [[None, None], [None, None]];
        self.fed = None;
        self.design = None;
        self.tilt_requested = false;
        self.stale_since_ms = None;
        self.refusal = None;
        self.run.take().is_some() || stopped
    }

    /// Holds `baseline` instead of the one before and ends the job that scores the old one;
    /// whether there was such a job. A running tilt request asks for the new one's profiles too.
    fn replace_baseline(&mut self, baseline: BaselineFigures) -> bool {
        self.baseline = baseline;
        self.rescored = None;
        self.tilt_measured[Side::Baseline.index()] = 0;
        self.run.take_if(|run| run.side == Side::Baseline).is_some()
    }

    /// Notices the front end's Baseline store: `epoch` is its marker and `present` whether a
    /// Baseline is held at all.
    ///
    /// Another epoch is another Baseline (its figures are not the old ones), so its state
    /// starts fresh with the origin word "set". A Baseline installed through
    /// [`Self::baseline_installed`] is already known and is left as it is. The answer says, as
    /// there, whether the front end has a job to cancel.
    #[must_use]
    pub fn sync_baseline(&mut self, epoch: u64, present: bool, now_ms: u64) -> bool {
        let stopped = epoch != self.baseline.epoch
            && self.replace_baseline(BaselineFigures::new(epoch, Origin::Set, now_ms, None));
        self.baseline.present = present;
        stopped
    }

    /// The masts of a solve of `design` at `generation`, arriving at `now_ms`.
    ///
    /// A feed with fewer masts than tiers or older than the masts the book already holds is
    /// ignored. The answer says whether the masts fill an awaiting Baseline and whether a
    /// running tilt measurement of an older design has to be cancelled.
    #[must_use]
    pub fn feed(
        &mut self,
        design: &Arc<Design>,
        solved: &[SolvedTier],
        generation: u64,
        now_ms: u64,
    ) -> FeedOutcome {
        let mut outcome = FeedOutcome::default();
        if solved.len() != design.tiers.len() {
            return outcome;
        }
        if feed_is_outdated(
            self.fed.as_ref().map(|fed| fed.generation),
            self.floor_generation,
            generation,
        ) {
            return outcome;
        }
        if let Some(awaiting) = self.baseline.awaiting_generation
            && self.baseline.present
        {
            // The generation can move on between the open and its first solve without the design
            // changing (the open's own refresh); the masts of that very design still fit.
            let same_design = generation > awaiting
                && self
                    .baseline
                    .design_text
                    .as_deref()
                    .is_some_and(|held| held == design_text(design));
            if generation == awaiting || same_design {
                outcome.fill_baseline_masts = true;
            }
            if generation >= awaiting {
                self.baseline.awaiting_generation = None;
            }
        }
        self.next_serial += 1;
        // A solve answers "solve the design first".
        self.refusal = None;
        self.fed = Some(Fed {
            design: Arc::clone(design),
            solved: solved.to_vec(),
            generation,
            serial: self.next_serial,
            at_ms: now_ms,
        });
        // A tilt measurement of an older design says nothing about this one.
        if let Some(run) = &self.run
            && run.tilt
            && run.generation != generation
        {
            outcome.cancel_tilt = true;
            self.run = None;
            self.tilt_requested = false;
        }
        outcome
    }

    /// "Measure Tilt" (or "Stop"). `tilt_running` is whether a tilt job is in flight: true
    /// stops it and asks the front end to cancel that job; false asks for a tilt measurement,
    /// or drops the request when it was already on.
    #[must_use]
    pub fn toggle_tilt(&mut self, tilt_running: bool) -> bool {
        if tilt_running {
            self.tilt_requested = false;
            if self.run.as_ref().is_some_and(|run| run.tilt) {
                self.run = None;
            }
            return true;
        }
        if !self.tilt_requested {
            self.tilt_serial += 1;
        }
        self.refusal = None;
        self.tilt_requested = !self.tilt_requested;
        false
    }

    /// One tick's time rules, at `now_ms`.
    ///
    /// The stale timer follows the design's current `generation` and whether the editor's
    /// solve runs (`solving`). `generation` is also the generation the next job is scheduled
    /// for: masts of another generation are not scored.
    ///
    /// The answer is why a tilt measurement was refused at this tick, once: the card may be
    /// out of sight, so the front end says it as a message too.
    pub fn tick(&mut self, now_ms: u64, generation: u64, solving: bool) -> Option<String> {
        self.current_generation = generation;
        let behind = self
            .fed
            .as_ref()
            .is_none_or(|fed| fed.generation != generation);
        if !behind {
            self.stale_since_ms = None;
        } else if self.stale_since_ms.is_none() {
            self.stale_since_ms = Some(now_ms);
        }
        // Figures that were not scored from the masts now (an Undo, an edit, a new material) are
        // dimmed while the new ones are worked out, and not shown as current.
        let rescoring = self.fed.as_ref().is_some_and(|fed| {
            self.design.as_ref().is_some_and(|figures| {
                figures.serial != fed.serial || !self.is_current(&figures.under, &fed.design)
            })
        });
        let stale = !solving
            && self
                .stale_since_ms
                .is_some_and(|since| now_ms.saturating_sub(since) >= STALE_GRACE_MS);
        let refused = self.refuse_tilt(now_ms, stale);
        // Dimmed as soon as the figures describe another design than the one on screen (right
        // after an Undo or an edit), not only after the grace period.
        self.stale_view = stale || rescoring || (behind && self.design.is_some());
        refused
    }

    /// The next scoring job the front end should run, if any, at `now_ms`.
    ///
    /// The Baseline is scored first while its figures are missing or of another material,
    /// then the fed design once [`DEBOUNCE_MS`] has passed since its masts arrived (at once
    /// for a tilt request). `None` while a job is in flight or there is nothing to score.
    #[must_use]
    pub fn next_job(&mut self, now_ms: u64) -> Option<ScoreJob> {
        let (side, tilt) = self.offer(now_ms)?;
        let fed = self.fed.as_ref()?;
        let job = ScoreJob {
            side,
            generation: fed.generation,
            tilt,
            material_revision: self.material_revision,
        };
        self.run = Some(Run {
            side,
            tilt,
            tilt_serial: self.tilt_serial,
            serial: fed.serial,
            generation: fed.generation,
            epoch: self.baseline.epoch,
            key: fed.design.material.clone(),
            under: self.optics_of(&fed.design),
            material_revision: self.material_revision,
        });
        Some(job)
    }

    /// Files the answer of the job [`Self::next_job`] handed out as `job`.
    ///
    /// `Some(scored)` is a side that was scored (with `metrics` `None` for a design that
    /// gives no stone); `None` is a job that was stopped before it scored the side (one that
    /// failed goes to [`Self::fail_job`]). An answer of a job that is not the one in flight
    /// changes nothing, and neither does one that was scored under other optics than the
    /// design has now.
    pub fn file_parts(&mut self, job: ScoreJob, scored: Option<ScoredPart>) {
        let Some(run) = self.run.take() else {
            return;
        };
        if !run.answers(job) {
            self.run = Some(run);
            return;
        }
        // A late success or failure of an older identity is dropped; a tilt request stays.
        if !self.is_of_now(&run.under) {
            return;
        }
        let Some(scored) = scored else {
            if run.tilt {
                self.tilt_requested = false;
            }
            return;
        };
        match run.side {
            Side::Baseline => {
                if run.epoch == self.baseline.epoch {
                    let before =
                        std::mem::replace(&mut self.baseline.scored_profiles, scored.tilt_profiles);
                    self.tilt_measured[Side::Baseline.index()] =
                        if run.tilt { run.tilt_serial } else { 0 };
                    if let Some((under, metrics)) = self.baseline.scored.take()
                        && under != run.under
                    {
                        self.baseline.rescored_for = Some(present::material_label(&run.key));
                        self.baseline.replaced = Some(Replaced {
                            under,
                            metrics,
                            profiles: before,
                        });
                    }
                    self.baseline.scored = Some((run.under, scored.metrics));
                    self.baseline.scored_key = scored.key;
                }
            }
            Side::Design => {
                self.design = Some(DesignFigures {
                    serial: run.serial,
                    generation: run.generation,
                    key: run.key,
                    under: run.under,
                    full_key: scored.key,
                    metrics: scored.metrics,
                    tilt_profiles: scored.tilt_profiles,
                });
                self.tilt_measured[Side::Design.index()] =
                    if run.tilt { run.tilt_serial } else { 0 };
            }
        }
        if run.tilt && !self.tilt_outstanding() {
            self.tilt_requested = false;
        }
    }

    /// The masts the last solve produced for the design at `generation`; `None` for another
    /// generation.
    #[must_use]
    pub fn solved_masts(&self, generation: u64) -> Option<Vec<SolvedTier>> {
        self.fed
            .as_ref()
            .filter(|fed| fed.generation == generation)
            .map(|fed| fed.solved.clone())
    }

    /// What the strip shows at `now_ms`.
    ///
    /// `has_baseline` is the front end's Baseline store marker (whether a Baseline is held;
    /// the book's present flag follows it); `label` is the word the strip label uses for how
    /// the Baseline came to be ([`Origin::label`]), and the age counts from the book's install
    /// time. `tilt_window_deg` is the Tilt Average Range the tilt cells average their kept
    /// profiles over.
    #[must_use]
    pub fn view(
        &mut self,
        now_ms: u64,
        has_baseline: bool,
        label: &str,
        tilt_window_deg: u8,
    ) -> View {
        self.baseline.present = has_baseline;
        let (cells, state, readout) = self.cells_and_note(tilt_window_deg);
        let compared = cells.iter().any(|cell| !cell.delta.is_empty());
        let (note, note_names_baseline) = self.sentence_at(now_ms, compared, state);
        let label = if has_baseline {
            present::label_text(label, now_ms.saturating_sub(self.baseline.since_ms) / 1000)
        } else {
            String::new()
        };
        View {
            has_baseline,
            label,
            cells,
            status: Status {
                stale: self.stale_view,
                busy: self.run.is_some() || self.tilt_requested,
                measuring_tilt: self.tilt_requested
                    || self.run.as_ref().is_some_and(|run| run.tilt),
            },
            note,
            note_names_baseline,
            readout,
        }
    }

    /// The job the book would hand out now, without starting it: the side and whether it
    /// also measures tilt.
    fn offer(&self, now_ms: u64) -> Option<(Side, bool)> {
        if self.run.is_some() {
            return None;
        }
        let fed = self.fed.as_ref()?;
        if fed.generation != self.current_generation {
            return None;
        }
        let tilt = self.tilt_requested;
        if !tilt && now_ms.saturating_sub(fed.at_ms) < DEBOUNCE_MS {
            return None;
        }
        let current_design = self.design.as_ref().is_some_and(|figures| {
            figures.serial == fed.serial && self.is_current(&figures.under, &fed.design)
        });
        let current_baseline = !self.baseline.present
            || self
                .baseline
                .scored
                .as_ref()
                .is_some_and(|(scored_under, _)| self.is_current(scored_under, &fed.design));
        let wants_design = (!current_design || self.tilt_owed(Side::Design))
            && !self.has_failed(Side::Design, tilt);
        let wants_baseline = self.baseline.present
            && self.baseline.design_text.is_some()
            && (!current_baseline || self.tilt_owed(Side::Baseline))
            && !self.has_failed(Side::Baseline, tilt);
        if wants_baseline {
            return Some((Side::Baseline, tilt));
        }
        if wants_design {
            return Some((Side::Design, tilt));
        }
        None
    }

    /// Whether `side` still owes the tilt profiles of the current request.
    const fn tilt_owed(&self, side: Side) -> bool {
        if !self.tilt_requested || self.tilt_serial == 0 {
            return false;
        }
        if self.tilt_measured[side.index()] == self.tilt_serial {
            return false;
        }
        match side {
            Side::Baseline => self.baseline.present && self.baseline.design_text.is_some(),
            Side::Design => self.fed.is_some(),
        }
    }

    /// Whether any side still owes the tilt profiles of the current request.
    const fn tilt_outstanding(&self) -> bool {
        self.tilt_owed(Side::Baseline) || self.tilt_owed(Side::Design)
    }
}

impl Default for BaselineBook {
    fn default() -> Self {
        Self::new()
    }
}

/// The text a design is compared by. It is long; write it only where it is compared.
fn design_text(design: &Design) -> String {
    #[cfg(test)]
    TEXTS_WRITTEN.set(TEXTS_WRITTEN.get() + 1);
    format!("{design:?}")
}

#[cfg(test)]
thread_local! {
    /// How many texts this thread wrote. Each test runs on its own thread.
    pub(super) static TEXTS_WRITTEN: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// Whether a solve of `generation` is older than what the strip already holds: the last masts fed
/// (`fed_generation`) or the generation the open design started at (`floor`).
///
/// A late solve of a design that was edited, undone or replaced while it ran must not replace the
/// newer masts: the figures would be scored for a design that is gone and shown as the current
/// ones.
#[must_use]
pub const fn feed_is_outdated(fed_generation: Option<u64>, floor: u64, generation: u64) -> bool {
    if generation < floor {
        return true;
    }
    matches!(fed_generation, Some(fed) if fed > generation)
}

/// `metrics` as the strip shows it: its tilt average is the mean of `profiles` over the tilts up
/// to `window_deg` each way.
///
/// Without profiles (or without a tilt average) it is `metrics` itself. At 90 degrees the mean
/// is the all-tilts one, bit for bit.
#[must_use]
pub fn displayed_figures(
    metrics: &RowMetrics,
    profiles: Option<&[AxisProfile]>,
    window_deg: u8,
) -> RowMetrics {
    let mut shown = *metrics;
    if let (Some(profiles), Some(_)) = (profiles, shown.tilt) {
        shown.tilt = average_axis_profiles_within(profiles, f32::from(window_deg));
    }
    shown
}
