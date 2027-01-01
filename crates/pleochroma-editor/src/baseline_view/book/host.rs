//! What a front end tells the Baseline book besides masts and figures, and asks of it.

use super::{
    super::present::{self, Origin},
    BaselineBook, DEBOUNCE_MS, NOTE_HOLD_MS, STALE_GRACE_MS, ScoreJob, Side,
};
use crate::{
    material_lookup::{MaterialProblem, StoneMaterial},
    sweep::RowMetrics,
    trials::scored_key,
};
use pleochroma_cut_core::{Design, StoneRenderEffects};
use std::sync::Arc;

/// What one set of figures was scored under, apart from the design's own effects and axis.
#[derive(Debug, Clone, PartialEq)]
pub struct Optics {
    /// The selection, the schedule's index of an unnamed one and the library's part.
    text: String,
    /// The material the scoring traces; `None` while the front end has none resolved.
    material: Option<StoneMaterial>,
}

impl BaselineBook {
    /// Names what a material library knows of the optics of the design now (a custom
    /// material's row and stored default axis); a front end without a library never calls it.
    ///
    /// Another name is other optics: both sides are scored again, although the selection is
    /// unchanged. Set it before [`Self::tick`], [`Self::next_job`] and
    /// [`Self::baseline_installed`].
    pub fn set_library_optics(&mut self, optics: String) {
        self.library_optics = optics;
    }

    /// Says what the fed design's material resolves to now
    /// ([`crate::material_lookup::design_stone_material`]), before every job and filing.
    ///
    /// Another resolved value is another material, although the selection may read the same
    /// (a custom material edited under its name): the job in flight is taken back and both
    /// sides are scored again. The answer says whether a job was in flight, which the front
    /// end then cancels. A material that does not resolve leaves no figures, and the view
    /// says why for as long as that holds.
    #[must_use]
    pub fn set_material(&mut self, material: Result<StoneMaterial, MaterialProblem>) -> bool {
        let changed = self.traced() != material.as_ref().ok();
        if material.is_err() {
            self.forget_figures();
        }
        self.material = Some(material);
        if !changed {
            return false;
        }
        self.material_revision += 1;
        // A requested tilt measurement is owed again: the profiles held are of the material
        // before.
        self.tilt_measured = [0; 2];
        self.rescored = None;
        self.run.take().is_some()
    }

    /// What [`Self::set_material`] was last told.
    #[must_use]
    pub const fn material(&self) -> Option<&Result<StoneMaterial, MaterialProblem>> {
        self.material.as_ref()
    }

    /// The figures of the design as it is at `generation` and the whole comparison key they
    /// were scored under (the trial key of the design).
    ///
    /// `None` when the book has not scored that generation under the optics it has now.
    #[must_use]
    pub fn design_figures(&self, generation: u64) -> Option<(String, Option<RowMetrics>)> {
        self.design
            .as_ref()
            .filter(|figures| figures.generation == generation && self.is_of_now(&figures.under))
            .map(|figures| (figures.full_key.clone(), figures.metrics))
    }

    /// The Baseline's figures and the whole comparison key they were scored under (material,
    /// optics, the Baseline's effects and axis).
    ///
    /// The figures are `None` for a Baseline that gives no stone. `None` while the Baseline
    /// is not scored under the optics of the design now.
    #[must_use]
    pub fn baseline_figures(&self) -> Option<(String, Option<RowMetrics>)> {
        let (under, metrics) = self.baseline.scored.as_ref()?;
        self.is_of_now(under)
            .then(|| (self.baseline.scored_key.clone(), *metrics))
    }

    /// The resolved material figures are traced with, when there is one.
    fn traced(&self) -> Option<&StoneMaterial> {
        self.material
            .as_ref()
            .and_then(|material| material.as_ref().ok())
    }

    /// The text part of the optics of `design`.
    fn optics_text(&self, design: &Design) -> String {
        let mut text = scored_key(
            &design.material,
            &StoneRenderEffects::default(),
            design.meta.refractive_index,
            None,
            None,
        );
        text.push_str(&self.library_optics);
        text
    }

    /// The optics `design`, the design now, is scored under, apart from its own effects and
    /// axis.
    pub(super) fn optics_of(&self, design: &Design) -> Optics {
        Optics {
            text: self.optics_text(design),
            material: self.traced().cloned(),
        }
    }

    /// Whether `under` are the optics of `design`, the design now.
    pub(super) fn is_current(&self, under: &Optics, design: &Design) -> bool {
        under.material.as_ref() == self.traced() && under.text == self.optics_text(design)
    }

    /// Whether `under` are the optics of the design fed last; true before any feed, when there
    /// is nothing to differ from.
    pub(super) fn is_of_now(&self, under: &Optics) -> bool {
        self.fed
            .as_ref()
            .is_none_or(|fed| self.is_current(under, &fed.design))
    }

    /// Drops every figure and profile: they are of a material that is gone.
    fn forget_figures(&mut self) {
        self.design = None;
        self.baseline.scored = None;
        self.baseline.replaced = None;
        self.baseline.scored_profiles = None;
        self.baseline.scored_key.clear();
        self.baseline.rescored_for = None;
    }

    /// The design whose solve was fed last.
    #[must_use]
    pub fn fed_design(&self) -> Option<&Arc<Design>> {
        self.fed.as_ref().map(|fed| &fed.design)
    }

    /// The held Baseline's epoch, as the book knows it.
    #[must_use]
    pub const fn baseline_epoch(&self) -> u64 {
        self.baseline.epoch
    }

    /// How the held Baseline came to be.
    #[must_use]
    pub const fn origin(&self) -> Origin {
        self.baseline.origin
    }

    /// The scoring of `job` died: the same question is not asked again. A new solve, another
    /// material or Baseline, or a new press of "Measure Tilt" is another question. A tilt
    /// request ends, and its sentence stays for [`NOTE_HOLD_MS`] from `now_ms`.
    ///
    /// An answer of a job that is not the one in flight changes nothing, and neither does one
    /// that was scored under other optics than the design has now.
    pub fn fail_job(&mut self, job: ScoreJob, now_ms: u64) {
        let Some(run) = self.run.take_if(|run| run.answers(job)) else {
            return;
        };
        if !self.is_of_now(&run.under) {
            return;
        }
        if run.tilt {
            self.tilt_requested = false;
            self.refusal = Some((present::TILT_NOT_MEASURED.to_owned(), now_ms));
        }
        let (side, tilt) = (run.side.index(), usize::from(run.tilt));
        self.failed[side][tilt] = Some(run);
    }

    /// Whether the last job of `side` that failed asked what would be asked now.
    pub(super) fn has_failed(&self, side: Side, tilt: bool) -> bool {
        let failed = &self.failed[side.index()][usize::from(tilt)];
        let (Some(run), Some(fed)) = (failed, &self.fed) else {
            return false;
        };
        (!tilt || run.tilt_serial == self.tilt_serial)
            && self.is_current(&run.under, &fed.design)
            && match side {
                Side::Design => run.serial == fed.serial,
                Side::Baseline => run.epoch == self.baseline.epoch,
            }
    }

    /// The next moment after `now_ms` at which time alone changes the next job, the view or
    /// its sentence; `None` when only an event can.
    #[must_use]
    pub fn next_due_ms(&self, now_ms: u64) -> Option<u64> {
        let debounce = self
            .fed
            .as_ref()
            .map(|fed| fed.at_ms.saturating_add(DEBOUNCE_MS));
        let stale = self
            .stale_since_ms
            .map(|since| since.saturating_add(STALE_GRACE_MS));
        let held_until = |said: &Option<(String, u64)>| {
            said.as_ref()
                .map(|(_, at)| at.saturating_add(NOTE_HOLD_MS))
        };
        let age = self.baseline.present.then(|| {
            let seconds = now_ms.saturating_sub(self.baseline.since_ms) / 1000;
            self.baseline
                .since_ms
                .saturating_add(present::next_age_step(seconds).saturating_mul(1000))
        });
        [
            debounce,
            stale,
            held_until(&self.refusal),
            held_until(&self.rescored),
            age,
        ]
        .into_iter()
        .flatten()
        .filter(|&due| due > now_ms)
        .min()
    }

    /// The number of the feed the book holds; `0` before the first one.
    #[must_use]
    pub fn fed_serial(&self) -> u64 {
        self.fed.as_ref().map_or(0, |fed| fed.serial)
    }

    /// Takes back a job the front end could not start: it is offered again, and a tilt
    /// request stays.
    pub fn abandon_job(&mut self, job: ScoreJob) {
        if self.run.as_ref().is_some_and(|run| run.answers(job)) {
            self.run = None;
        }
    }
}

/// The design the Baseline side of a scoring job scores: the held design with the material and
/// the schedule's refractive index of the design now.
///
/// Both sides are read under the optics of the design now, so a delta never comes from two
/// materials; the held design keeps its own effects, axis and geometry.
#[must_use]
pub fn baseline_subject(held: &Design, now: &Design) -> Design {
    let mut design = held.clone();
    design.material = now.material.clone();
    design.meta.refractive_index = now.meta.refractive_index;
    design
}
