//! The refusal and the notes the viewport shows: which accelerator is off and why, the
//! combined note line, and the UI pushes that only fire when the text changed.

use super::{
    super::{
        context::FrameInputs, engine::approximation_note, frame_helpers::ProgressAfterStop,
        tray_shadow_worker::Refusal,
    },
    frame::Frame,
    state::{LiveLoop, Reports},
};
use crate::bridge::solve_note::with_solve_note;
use pleochroma::{
    optics::{
        materials::GemMaterial,
        raytracer::{Estimator, default_estimator, environment::tray_shadow::TrayShadowOff},
    },
    renderer::path_cache::EXIT_COLLECTION_NOTE,
};
use std::borrow::Cow;

/// What the refusal line says after repeated failures of the display cycle.
pub(super) const DISPLAY_REFUSAL: &str = "The picture could not be drawn because of an internal \
    error. Change the view or the design to try again.";

/// How many display cycles in a row lose their picture before it is told and no longer sent
/// again.
pub(super) const DISPLAY_FAILURES_TOLD: u32 = 3;

/// The effects of a frame that decline the accelerators.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct DecliningEffects {
    /// Whether the stone shadow is eligible this frame.
    pub(super) shadow_eligible: bool,
    /// Whether the tray reflection plane is on this frame.
    pub(super) tray_mirror: bool,
}

/// What decides which accelerator note a frame shows.
pub(super) struct AcceleratorQuery {
    /// The saved "path cache in the viewport" switch.
    pub(super) path_cache: bool,
    /// Whether the view is Ray-Traced.
    pub(super) engine: ViewEngine,
    /// The process default estimator.
    pub(super) estimator: Estimator,
    /// The effects that decline the accelerators.
    pub(super) effects: DecliningEffects,
}

/// Which image engine draws the view.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ViewEngine {
    /// The Path-Traced view.
    PathTraced,
    /// The Ray-Traced view.
    RayTraced,
}

impl ViewEngine {
    /// The engine of a view that is Ray-Traced or not.
    pub(super) const fn from_ray(ray_traced: bool) -> Self {
        if ray_traced {
            Self::RayTraced
        } else {
            Self::PathTraced
        }
    }
}

/// The note that says why a requested accelerator is off, if one is. The later rules win over
/// the earlier ones, except the tray reflection's path cache note, which only fills a gap.
pub(super) fn accelerator_refusal(query: &AcceleratorQuery) -> Option<&'static str> {
    let ray_traced = query.engine == ViewEngine::RayTraced;
    let shadow_eligible = query.effects.shadow_eligible;
    let tray_mirror = query.effects.tray_mirror;
    let refusal = if query.path_cache && !ray_traced && query.estimator == Estimator::ExitCollection
    {
        Some(EXIT_COLLECTION_NOTE)
    } else if shadow_eligible && query.path_cache {
        Some("Path cache off: the stone shadow needs exit positions the cache does not keep.")
    } else {
        None
    };
    // The tray reflection declines the accelerators the same way; the shadow's note, when both
    // are on, already names the accelerator.
    if refusal.is_none() && tray_mirror && query.path_cache {
        Some("Path cache off: the tray reflection needs paths the cache does not keep.")
    } else {
        refusal
    }
}

/// The one note line: with both effects refused, both reasons show (the shadow's first); the
/// joined text is built only then. Otherwise the first reason there is. The approximation
/// notice leads the line when there is one.
pub(super) fn combined_note(
    approximation: Option<&str>,
    shadow: Option<&'static str>,
    mirror: Option<&'static str>,
    accelerator: Option<&'static str>,
) -> Option<Cow<'static, str>> {
    let refusal = shadow
        .zip(mirror)
        .map(|(shadow, mirror)| Cow::Owned(format!("{shadow} {mirror}")))
        .or_else(|| shadow.or(mirror).or(accelerator).map(Cow::Borrowed));
    match (approximation, refusal) {
        (Some(approximation), Some(refusal)) => {
            Some(Cow::Owned(format!("{approximation} {refusal}")))
        }
        (Some(approximation), None) => Some(Cow::Owned(approximation.to_owned())),
        (None, refusal) => refusal,
    }
}

/// What the approximation note was computed for: the scene generation and whether the view is
/// Ray-Traced.
const fn approximation_key(inp: &FrameInputs) -> (u64, bool) {
    (inp.scene_generation, inp.engine.is_ray())
}

impl Reports {
    /// Whether the approximation note has to be recomputed for this frame.
    pub(super) fn approximation_due(&self, inp: &FrameInputs) -> bool {
        self.approx_key != Some(approximation_key(inp))
    }

    /// Pushes the trace refusal when it differs from the last one pushed. Compared as `&str`
    /// so an unchanged refusal (or an unchanged healthy `None`) costs one comparison, not a
    /// clone, on every iteration.
    pub(super) fn refusal(&mut self, refusal: Option<&str>) {
        if refusal != self.last_trace_refusal.as_deref() {
            self.last_trace_refusal = refusal.map(str::to_owned);
            let text: slint::SharedString = self.last_trace_refusal.as_deref().unwrap_or("").into();
            self.ui.trace_refusal(text);
        }
    }

    /// [`DISPLAY_REFUSAL`] while the display cycle keeps losing its picture.
    pub(super) fn display_refusal(&self) -> Option<&'static str> {
        (self.display_failures >= DISPLAY_FAILURES_TOLD).then_some(DISPLAY_REFUSAL)
    }

    /// Ends the trace the UI was told of, once: a second call without a new announce or
    /// display cycle pushes nothing.
    pub(super) fn trace_stopped(&mut self, progress: ProgressAfterStop) {
        if std::mem::take(&mut self.trace_running) {
            self.ui.trace_stopped(progress);
        }
    }

    /// Pushes the non-blocking trace note when it differs from the last one pushed.
    pub(super) fn note(&mut self, note: Option<&str>) {
        if note != self.last_trace_note.as_deref() {
            self.last_trace_note = note.map(str::to_owned);
            let text: slint::SharedString = self.last_trace_note.as_deref().unwrap_or("").into();
            self.ui.trace_note(text);
        }
    }

    /// Pushes the text of the graphics-status banner whenever it changed;
    /// `ViewportGpu::status_message` says where it comes from.
    pub(super) fn gpu_status(&mut self, status: Option<&str>) {
        if status != self.last_gpu_status.as_deref() {
            self.last_gpu_status = status.map(str::to_string);
            let text: slint::SharedString = self.last_gpu_status.as_deref().unwrap_or("").into();
            self.ui.gpu_status(text);
        }
    }
}

impl LiveLoop {
    /// Why there is no picture of this scene, in this order: the design's material or lighting,
    /// a display thread the system refused, what stopped the last pass (the camera, the engine),
    /// repeated failures of the display cycle. A panic of an iteration is told on the same line
    /// by `supervise::step`, until the next frame calls this again.
    pub(super) fn publish_refusal(&mut self, inp: &FrameInputs) {
        let display_refusal = self.reports.display_refusal();
        self.reports.refusal(
            inp.material_unresolved
                .as_deref()
                .or_else(|| self.display.unstarted())
                .or_else(|| self.tracer.retreat.refusal(inp.scene_generation))
                .or(display_refusal),
        );
    }

    /// The note of a valid picture: what Ray-Traced leaves out, then the refusals of Stone Shadow
    /// and Tray Reflection or, without one, of the path cache, then light lost to failed solves.
    ///
    /// The refusal is pushed with it. Both go out on every pass, not only on the suspended one,
    /// so the banner clears on the very frame tracing resumes. A refusal dims the picture; the
    /// note leaves it valid and has its own line.
    pub(super) fn publish_notes(&mut self, f: &Frame, material: Option<&GemMaterial>) {
        let inp = &f.inp;
        // Without a material there is nothing to leave out: the note of the last stone goes.
        if self.reports.approximation_due(inp) {
            self.reports.approx_note = material.and_then(|material| {
                approximation_note(inp.engine, material, inp.scene_effects.as_ref())
            });
            self.reports.approx_key = Some(approximation_key(inp));
        }
        let shadow_refusal = if !inp.switches.stone_shadow {
            None
        } else if inp.env_map.is_some() {
            Some(TrayShadowOff::Hdr.message())
        } else {
            self.scene.shadow_worker.refusal.map(Refusal::message)
        };
        let accelerator = accelerator_refusal(&AcceleratorQuery {
            path_cache: inp.options.path_cache_viewport,
            engine: ViewEngine::from_ray(inp.engine.is_ray()),
            estimator: default_estimator(),
            effects: DecliningEffects {
                shadow_eligible: f.shadow.eligible,
                tray_mirror: f.tray.mirror.is_some(),
            },
        });
        self.publish_refusal(inp);
        let note = combined_note(
            self.reports.approx_note.as_deref(),
            shadow_refusal,
            f.tray.refusal,
            accelerator,
        );
        // What the picture on screen lost: the running sum's passes, the adaptive run's, or
        // the remote computer's part of the image. One sentence says it for all of them.
        let remote_lost = f.remote.active
            && f.remote
                .epoch
                .as_ref()
                .or(inp.live_epoch.as_ref())
                .is_some_and(|epoch| epoch.remote_lost_light());
        let lost = remote_lost
            || !self.accum.solve_report.is_clean()
            || self.tracer.adaptive_view.has_solve_failures();
        let note = with_solve_note(note, lost);
        self.reports.note(note.as_deref());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bridge::solve_note::SOLVE_NOTE;

    /// A Path-Traced view with every switch off and the branching estimator.
    fn query() -> AcceleratorQuery {
        AcceleratorQuery {
            path_cache: false,
            engine: ViewEngine::PathTraced,
            estimator: Estimator::Branching,
            effects: DecliningEffects::default(),
        }
    }

    /// The path cache is off under exit collection in the Path-Traced view.
    #[test]
    fn exit_collection_declines_the_path_cache_of_the_path_traced_view() {
        let mut query = query();
        query.path_cache = true;
        query.estimator = Estimator::ExitCollection;
        assert_eq!(accelerator_refusal(&query), Some(EXIT_COLLECTION_NOTE));
        query.engine = ViewEngine::RayTraced;
        assert_eq!(
            accelerator_refusal(&query),
            None,
            "the Ray-Traced view keeps it"
        );
    }

    /// The stone shadow needs exit positions the cache does not keep.
    #[test]
    fn the_stone_shadow_declines_the_path_cache() {
        let mut query = query();
        query.path_cache = true;
        query.engine = ViewEngine::RayTraced;
        query.effects.shadow_eligible = true;
        assert_eq!(
            accelerator_refusal(&query),
            Some("Path cache off: the stone shadow needs exit positions the cache does not keep.")
        );
    }

    /// The tray reflection's note only fills a gap: another reason that already names the cache
    /// stays.
    #[test]
    fn the_tray_reflection_note_only_fills_a_gap() {
        let mut query = query();
        query.path_cache = true;
        query.engine = ViewEngine::RayTraced;
        query.effects.tray_mirror = true;
        assert_eq!(
            accelerator_refusal(&query),
            Some("Path cache off: the tray reflection needs paths the cache does not keep.")
        );
        query.engine = ViewEngine::PathTraced;
        query.estimator = Estimator::ExitCollection;
        assert_eq!(accelerator_refusal(&query), Some(EXIT_COLLECTION_NOTE));
    }

    /// With the cache switched off nothing is declined.
    #[test]
    fn no_note_when_the_path_cache_is_off() {
        let mut query = query();
        query.estimator = Estimator::ExitCollection;
        query.effects.shadow_eligible = true;
        query.effects.tray_mirror = true;
        assert_eq!(accelerator_refusal(&query), None);
    }

    /// Both refused effects show both reasons, the shadow's first, and the accelerator note
    /// stays out of it.
    #[test]
    fn both_refusals_are_joined_shadow_first() {
        let note = combined_note(None, Some("shadow."), Some("mirror."), Some("cache."));
        assert_eq!(note.as_deref(), Some("shadow. mirror."));
        assert!(matches!(note, Some(Cow::Owned(_))), "joined only then");
    }

    /// A single reason is borrowed, in the order shadow, mirror, accelerator.
    #[test]
    fn a_single_reason_keeps_the_priority_order() {
        assert_eq!(
            combined_note(None, Some("shadow."), None, Some("cache.")).as_deref(),
            Some("shadow.")
        );
        assert_eq!(
            combined_note(None, None, Some("mirror."), Some("cache.")).as_deref(),
            Some("mirror.")
        );
        assert_eq!(
            combined_note(None, None, None, Some("cache.")).as_deref(),
            Some("cache.")
        );
        assert_eq!(combined_note(None, None, None, None), None);
    }

    /// Fails if the note line does not say that the picture lost light.
    #[test]
    fn a_picture_that_lost_light_says_so_on_the_note_line() {
        assert_eq!(with_solve_note(None, false), None);
        assert_eq!(
            with_solve_note(Some(Cow::Borrowed("cache.")), false).as_deref(),
            Some("cache.")
        );
        assert_eq!(
            with_solve_note(None, true).as_deref(),
            Some(format!("{SOLVE_NOTE}.").as_str())
        );
        assert_eq!(
            with_solve_note(Some(Cow::Borrowed("cache.")), true).as_deref(),
            Some(format!("cache. {SOLVE_NOTE}.").as_str())
        );
    }

    /// The approximation notice leads the line, before any refusal, and stands alone
    /// when there is none.
    #[test]
    fn the_approximation_note_leads_the_line() {
        let notice = Some("Ray-Traced leaves out scattering. Path-Traced shows it.");
        assert_eq!(
            combined_note(notice, Some("shadow."), Some("mirror."), None).as_deref(),
            Some("Ray-Traced leaves out scattering. Path-Traced shows it. shadow. mirror.")
        );
        assert_eq!(
            combined_note(notice, None, None, Some("cache.")).as_deref(),
            Some("Ray-Traced leaves out scattering. Path-Traced shows it. cache.")
        );
        assert_eq!(combined_note(notice, None, None, None).as_deref(), notice);
    }
}
