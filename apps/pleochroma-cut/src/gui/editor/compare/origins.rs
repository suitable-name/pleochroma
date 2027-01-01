//! Gathering each origin's two sides on the UI thread, and the "is this still what
//! you compared?" check "Apply This Candidate" runs before handing over to the
//! originating feature's own Apply handler.

use super::session::SideInput;
use crate::{
    MainWindow,
    bridge::render_thread::{PhysicsColors, RenderContext},
    gui::editor::{
        callbacks::{self, RetargetCompareInputs},
        optimize_panel::with_panel,
        state::EditorState,
        view::try_build_optimize_preview_design,
    },
};
use pleochroma::optics::{
    fluorescence::Fluorescence, materials::GemMaterial, raytracer::surface::FacetingMachine,
};
use pleochroma_cut_core::{Design, OptimizeOutcome};
use pleochroma_editor::{
    ResultBasis,
    compare_view::{
        origins::{
            CURRENT_DESIGN_LABEL, NO_OPTIMIZE_RESULT, OPTIMIZE_RESULT_STALE, Reference,
            ReferenceOffer, baseline_label, optimize_candidate_label,
            pick_before,
        },
        session::{CompareOrigin, resolve_side_material},
    },
    snapshot::NO_BASELINE,
};
use std::sync::{Arc, Mutex, PoisonError};

/// What "Apply This Candidate" would commit, captured when the comparison opened -- compared
/// against Optimize's CURRENT pending result by [`guard_still_matches`] before Keep
/// hands over to Optimize's own Apply. Holds data only; nothing here can apply an edit.
/// Boxed payload: an outcome is large next to the empty `ViewOnly` variant.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum KeepGuard {
    /// Optimize's held outcome and its basis.
    Optimize {
        /// The pending outcome.
        outcome: Box<OptimizeOutcome>,
        /// The designs the search describes.
        basis: ResultBasis,
    },
    /// Any other comparison -- nothing to keep.
    ViewOnly,
}

/// The material a stored design brings along, when neither the library nor the open document
/// has it.
#[derive(Clone)]
pub(in crate::gui::editor) struct SideMaterial {
    /// The material, under the name the side's design selects.
    pub(in crate::gui::editor) gem: GemMaterial,
    /// The physics color data the viewport would trace it with.
    pub(in crate::gui::editor) physics_color: Option<Arc<Fluorescence>>,
}

/// The design of one side of a pair.
#[derive(Clone)]
pub(in crate::gui::editor) enum SideDesign {
    /// The editor's design, read when the comparison opens.
    Open,
    /// A design of its own.
    Fixed(Arc<Design>),
}

/// One side of a comparison of two designs.
#[derive(Clone)]
pub(in crate::gui::editor) struct VariantSide {
    /// The design to show.
    pub(in crate::gui::editor) design: SideDesign,
    /// The words over its picture.
    pub(in crate::gui::editor) label: String,
    /// The material the design brings; `None` when the catalogue has it.
    pub(in crate::gui::editor) material: Option<SideMaterial>,
}

impl VariantSide {
    /// The editor's design as it is when the comparison opens.
    pub(in crate::gui::editor) fn open_design() -> Self {
        Self {
            design: SideDesign::Open,
            label: CURRENT_DESIGN_LABEL.to_owned(),
            material: None,
        }
    }

    /// A fixed design whose material the catalogue has.
    pub(in crate::gui::editor) fn fixed(design: Design, label: String) -> Self {
        Self::fixed_with(design, label, None)
    }

    /// Whether this side shows the editor's design.
    pub(super) const fn is_open(&self) -> bool {
        matches!(self.design, SideDesign::Open)
    }

    /// A fixed design that brings `material` along.
    pub(in crate::gui::editor) fn fixed_with(
        design: Design,
        label: String,
        material: Option<SideMaterial>,
    ) -> Self {
        Self {
            design: SideDesign::Fixed(Arc::new(design)),
            label,
            material,
        }
    }
}

/// One side of a request: what to solve, or only the words that stand in its place.
pub(super) enum RequestSide {
    /// A side with a design.
    Present(Box<SideInput>),
    /// A side that does not exist: nothing is solved, measured or drawn for it.
    Absent {
        /// The words in its place.
        label: String,
    },
}

impl RequestSide {
    /// The header and caption label.
    pub(super) fn label(&self) -> &str {
        match self {
            Self::Present(input) => &input.label,
            Self::Absent { label } => label,
        }
    }

    /// Whether there is no design for this side.
    pub(super) const fn is_absent(&self) -> bool {
        matches!(self, Self::Absent { .. })
    }

    /// What to solve, `None` for an absent side.
    pub(super) fn into_input(self) -> Option<SideInput> {
        match self {
            Self::Present(input) => Some(*input),
            Self::Absent { .. } => None,
        }
    }
}

/// `design` resolved against `sources`, or only its words when there is none.
pub(super) fn request_side(
    design: Option<Design>,
    label: String,
    sources: &SideSources,
) -> RequestSide {
    match design {
        Some(design) => RequestSide::Present(Box::new(side(design, label, sources))),
        None => RequestSide::Absent { label },
    }
}

/// Everything `super::wiring::open_session` needs to open a session.
pub(super) struct OpenRequest {
    /// The "Compare against" picker (hidden for every origin but Optimize).
    pub(super) reference: ReferenceOffer,
    /// Which feature asked.
    pub(super) origin: CompareOrigin,
    /// What Keep would commit.
    pub(super) guard: KeepGuard,
    /// The "before" side.
    pub(super) before: RequestSide,
    /// The "after" side.
    pub(super) after: RequestSide,
}

/// What the live viewport resolves a side's material and finish against.
pub(super) struct SideSources {
    /// The custom catalogue.
    pub(super) custom: Arc<Vec<GemMaterial>>,
    /// The catalogue's physics color data.
    pub(super) physics_colors: PhysicsColors,
    /// The user's faceting machine.
    pub(super) machine: FacetingMachine,
}

/// The catalogue, its physics color data and the user's machine as the viewport holds them.
/// Shares the lists; nothing is copied under the lock.
pub(super) fn side_sources(render_ctx: &Arc<Mutex<RenderContext>>) -> SideSources {
    let ctx = render_ctx.lock().unwrap_or_else(PoisonError::into_inner);
    SideSources {
        custom: Arc::clone(&ctx.custom_materials),
        physics_colors: ctx.physics_colors(),
        machine: ctx.faceting_machine,
    }
}

/// One side's inputs, its traced material resolved against `sources`. The physics color data is
/// the one the viewport would trace that material with.
pub(super) fn side(design: Design, label: String, sources: &SideSources) -> SideInput {
    let material = resolve_side_material(&design, &sources.custom);
    let physics_color = material
        .as_ref()
        .ok()
        .and_then(|material| sources.physics_colors.of(material.name()));
    SideInput {
        physics_color,
        machine: sources.machine,
        design,
        label,
        material,
    }
}

/// [`side`] for a variants side: a design that brings a material is resolved against that
/// material alone, one without against the catalogue.
fn pair_side(
    design: Design,
    label: String,
    material: Option<SideMaterial>,
    sources: &SideSources,
) -> SideInput {
    let Some(own) = material else {
        return side(design, label, sources);
    };
    let material = resolve_side_material(&design, std::slice::from_ref(&own.gem));
    SideInput {
        physics_color: own.physics_color,
        machine: sources.machine,
        design,
        label,
        material,
    }
}

/// Retarget: before = the live design, after = the held proposal's candidate in
/// the dialog's target material.
///
/// # Errors
///
/// [`callbacks::retarget_compare_inputs`]'s cutter-facing reason.
pub(super) fn retarget_request(
    ui: &MainWindow,
    st: &EditorState,
    render_ctx: &Arc<Mutex<RenderContext>>,
) -> Result<OpenRequest, String> {
    let inputs: RetargetCompareInputs = callbacks::retarget_compare_inputs(ui, st, render_ctx)?;
    let sources = side_sources(render_ctx);
    Ok(OpenRequest {
        reference: ReferenceOffer::default(),
        origin: CompareOrigin::Retarget,
        guard: KeepGuard::ViewOnly,
        before: request_side(inputs.before, inputs.before_label, &sources),
        after: request_side(inputs.candidate, inputs.after_label, &sources),
    })
}

/// Optimize: before = the live design (or, when picked and held, the original kept by the
/// last Retarget Apply), after = `try_build_optimize_preview_design` of the held outcome --
/// the same candidate the Optimize tab's own Preview shows.
///
/// # Errors
///
/// When no outcome is held, or the design moved on since the search ran (Apply
/// would refuse it for the same reason).
pub(super) fn optimize_request(
    st: &EditorState,
    render_ctx: &Arc<Mutex<RenderContext>>,
    reference: Reference,
) -> Result<OpenRequest, String> {
    let pending = st
        .pending_optimize
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    let (outcome, basis) = pending.ok_or_else(|| NO_OPTIMIZE_RESULT.to_string())?;
    if !basis.describes(&st.current_design_id()) {
        return Err(OPTIMIZE_RESULT_STALE.to_string());
    }
    let candidate = try_build_optimize_preview_design(&st.design, &outcome)?;
    let sources = side_sources(render_ctx);
    let (before_design, before_label, offer) =
        pick_before(&st.design, callbacks::original_for_compare(), reference);
    // A free run judges each candidate's look; the caption says how this one fared.
    let look = with_panel(|panel| {
        panel
            .run
            .as_ref()
            .and_then(|run| run.look_label_for(&outcome))
    });
    let after_label = optimize_candidate_label(look.as_deref());
    Ok(OpenRequest {
        reference: offer,
        origin: CompareOrigin::Optimize,
        guard: KeepGuard::Optimize {
            outcome: Box::new(outcome),
            basis,
        },
        before: RequestSide::Present(Box::new(side(before_design, before_label, &sources))),
        after: RequestSide::Present(Box::new(side(candidate, after_label, &sources))),
    })
}

/// Baseline: before = the held Baseline, after = the live design. View only.
///
/// # Errors
///
/// When no Baseline is held this session.
pub(super) fn snapshot_request(
    st: &EditorState,
    render_ctx: &Arc<Mutex<RenderContext>>,
) -> Result<OpenRequest, String> {
    let (snapshot, label) =
        callbacks::snapshot_for_compare().ok_or_else(|| NO_BASELINE.to_string())?;
    let sources = side_sources(render_ctx);
    Ok(OpenRequest {
        reference: ReferenceOffer::default(),
        origin: CompareOrigin::Snapshot,
        guard: KeepGuard::ViewOnly,
        before: RequestSide::Present(Box::new(side(snapshot, baseline_label(&label), &sources))),
        after: RequestSide::Present(Box::new(side(
            st.design.clone(),
            CURRENT_DESIGN_LABEL.to_string(),
            &sources,
        ))),
    })
}

/// Variants: the first of `sides` before, the second after; an open side is the design of
/// `st`. View only.
pub(super) fn variants_request(
    st: &EditorState,
    render_ctx: &Arc<Mutex<RenderContext>>,
    sides: &[VariantSide; 2],
) -> OpenRequest {
    let sources = side_sources(render_ctx);
    let input = |part: &VariantSide| {
        let design = match &part.design {
            SideDesign::Open => st.design.clone(),
            SideDesign::Fixed(design) => Design::clone(design),
        };
        RequestSide::Present(Box::new(pair_side(
            design,
            part.label.clone(),
            part.material.clone(),
            &sources,
        )))
    };
    let [first, second] = sides;
    OpenRequest {
        reference: ReferenceOffer::default(),
        origin: CompareOrigin::Variants,
        guard: KeepGuard::ViewOnly,
        before: input(first),
        after: input(second),
    }
}

/// Whether Optimize's Apply would still commit exactly what was compared -- `false` once
/// the outcome was rebuilt, consumed, dropped or went stale while the comparison was open
/// (and always for a view-only one).
#[must_use]
pub(super) fn guard_still_matches(guard: &KeepGuard, st: &EditorState) -> bool {
    match guard {
        KeepGuard::Optimize {
            outcome,
            basis,
        } => {
            let pending = st
                .pending_optimize
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone();
            let now = st.current_design_id();
            basis.describes(&now)
                && pending
                    .as_ref()
                    .is_some_and(|(held, pending_basis)| **outcome == *held && pending_basis.describes(&now))
        }
        KeepGuard::ViewOnly => false,
    }
}
