//! What the desktop's traced compare pictures need on top of the shared session
//! (`pleochroma_editor::compare_view::session`): the scene effects, the drawn material and the
//! physics color data of each side, and the Ray-Traced notes in the status line. Everything the
//! window decides (origins, pose, frame order, settling, sample counts) is in the editor crate.

use crate::bridge::{
    render_effects::{drawn_material, stone_scene_effects},
    render_thread::ray_approximation_note,
};
use pleochroma::optics::{
    fluorescence::Fluorescence, materials::GemMaterial, raytracer::surface::FacetingMachine,
};
use pleochroma_cut_core::Design;
use pleochroma_editor::{
    compare_view::{
        ray_notes::ray_note_parts,
        session::{self as shared, Renderer, TracedProgress},
    },
    material_lookup::StoneMaterial,
};
use pleochroma_net::scene::effects::SceneEffects;
use std::{
    ops::{Deref, DerefMut},
    sync::Arc,
};

/// The shared session over the desktop's sides.
pub(super) type CompareSession = shared::CompareSession<CompareSide>;

/// One side's inputs, gathered on the UI thread before the solve moves off it.
pub(super) struct SideInput {
    /// The physics color data of this side's material, `None` when it has none.
    pub(super) physics_color: Option<Arc<Fluorescence>>,
    /// The faceting machine the design's surface finish is traced with.
    pub(super) machine: FacetingMachine,
    /// The design to show on this side.
    pub(super) design: Design,
    /// The header/caption label, e.g. "Current design".
    pub(super) label: String,
    /// The material of the side, see `resolve_side_material` in the editor crate.
    pub(super) material: Result<StoneMaterial, String>,
}

/// One solved side: the shared stone and what the desktop's traced picture is drawn with.
pub(super) struct CompareSide {
    /// The solved stone, material and label.
    pub(super) shared: shared::CompareSide,
    /// The physics color data of this side's material, `None` when it has none.
    pub(super) physics_color: Option<Arc<Fluorescence>>,
    /// The design's render effects on this stone, as the main render takes them.
    pub(super) effects: SceneEffects,
    /// The material as the traced pictures draw it (haze and rounded edges of the design),
    /// `None` without one.
    pub(super) picture: Option<GemMaterial>,
}

impl Deref for CompareSide {
    type Target = shared::CompareSide;

    fn deref(&self) -> &Self::Target {
        &self.shared
    }
}

impl DerefMut for CompareSide {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.shared
    }
}

impl AsRef<shared::CompareSide> for CompareSide {
    fn as_ref(&self) -> &shared::CompareSide {
        &self.shared
    }
}

impl CompareSide {
    /// [`Self::build_until`] with nothing to cancel it.
    #[cfg(test)]
    #[must_use]
    pub(super) fn build(input: SideInput) -> Self {
        Self::build_until(input, &|| false).expect("a build that is never cancelled finishes")
    }

    /// Builds the shared side (`None` once `cancelled` says so) and derives the effects and
    /// the drawn material from it. Runs off the UI thread: a solve can take seconds.
    #[must_use]
    pub(super) fn build_until(input: SideInput, cancelled: &dyn Fn() -> bool) -> Option<Self> {
        let SideInput {
            physics_color,
            machine,
            design,
            label,
            material,
        } = input;
        let shared = shared::CompareSide::build_until(
            shared::SideInput {
                design: design.clone(),
                label,
                material,
            },
            cancelled,
        )?;
        let drawn = shared.solved.as_ref().zip(shared.material.as_ref().ok());
        let effects = drawn.map_or_else(SceneEffects::default, |(solved, material)| {
            stone_scene_effects(
                &design,
                Some(solved),
                &shared.stone.planes,
                material,
                &machine,
            )
        });
        let picture =
            drawn.map(|(_, material)| drawn_material(material.clone(), &design.render_effects));
        Some(Self {
            shared,
            physics_color,
            effects,
            picture,
        })
    }
}

/// Builds the sides that are there and the shared session around them. `None` once
/// `cancelled` says so: a session a newer proposal replaced does not solve its second side.
#[must_use]
pub(super) fn build_session_until(
    before: Option<SideInput>,
    after: Option<SideInput>,
    origin: shared::CompareOrigin,
    pose: pleochroma_solid::preview::CameraPose,
    cancelled: &dyn Fn() -> bool,
) -> Option<CompareSession> {
    let before = match before {
        Some(input) => Some(CompareSide::build_until(input, cancelled)?),
        None => None,
    };
    let after = match after {
        Some(input) => Some(CompareSide::build_until(input, cancelled)?),
        None => None,
    };
    Some(CompareSession::assemble(before, after, origin, pose))
}

/// [`build_session_until`] with nothing to cancel it.
#[cfg(test)]
#[must_use]
pub(super) fn build_session(
    before: SideInput,
    after: SideInput,
    origin: shared::CompareOrigin,
    pose: pleochroma_solid::preview::CameraPose,
) -> CompareSession {
    build_session_until(Some(before), Some(after), origin, pose, &|| false)
        .expect("a build that is never cancelled finishes")
}

/// The shared status line, plus for the Ray-Traced view what it leaves out of each side.
#[must_use]
pub(super) fn status_text(
    session: Option<&CompareSession>,
    renderer: Renderer,
    traced: TracedProgress,
    traced_spp: u32,
) -> String {
    let mut status = shared::status_text(session, renderer, traced, traced_spp);
    if let Some(session) = session
        && renderer == Renderer::Ray
    {
        for note in ray_notes(session) {
            status.push_str("  ·  ");
            status.push_str(&note);
        }
    }
    status
}

/// What the Ray-Traced view leaves out of each side, in the live view's own notice; one
/// sentence when both sides say the same.
fn ray_notes(session: &CompareSession) -> Vec<String> {
    let note = |side: Option<&CompareSide>| {
        let side = side?;
        ray_approximation_note(side.picture.as_ref()?, &side.effects)
    };
    ray_note_parts([note(session.before.as_ref()), note(session.after.as_ref())])
}
