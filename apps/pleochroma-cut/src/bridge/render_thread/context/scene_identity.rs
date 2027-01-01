//! [`SceneIdentity`]: a content-derived scene generation counter for `RenderContext`.
//!
//! Every backend contributing to one live image must render the IDENTICAL scene.
//! A settle's remote epoch is dispatched from a
//! scene captured on the UI thread, while the render thread reads the scene again on
//! its next frame; a scene change landing in between must never be merged into that
//! epoch. `RenderContext::scene_generation` turns "the scene the render thread / the
//! dispatch is looking at right now" into a number: it bumps whenever any
//! scene-defining field differs from the last time it was asked, so two readers that
//! get the same generation saw the same scene. The live epoch carries the generation
//! it was dispatched for; the render loop only claims from and merges with an epoch
//! whose generation matches the scene it is about to trace.
//!
//! No call site has to remember to bump anything: the key ([`key`]) compares the values the
//! picture is made of, in four groups (stone, material, view and light), so every writer of
//! a scene field is covered automatically. The same holds for cancel and wake: at the end of an
//! edit the context guard asks the key.

use super::RenderContext;
use key::{Moved, SceneKey};
use pleochroma::{geometry::plane::GpuFacetPlane, optics::materials::GemMaterial};
use pleochroma_net::scene::effects::SceneEffects;
use std::sync::Arc;

/// The last scene key `RenderContext::scene_generation` saw and its generation number
/// -- see the module doc comment. `Default` starts at generation 0 with no key, so the
/// very first query always bumps to 1.
#[derive(Default)]
pub struct SceneIdentity {
    key: Option<SceneKey>,
    generation: u64,
    /// Bumps with `generation` except when only the lighting changed.
    pose_generation: u64,
    /// Bumps when the stone or the material changed: unchanged by the camera, the size, the
    /// engine and the light.
    material_generation: u64,
    /// The plane arrangement each of the latest scene generations was made with, by `Arc`
    /// identity. A frame carries its scene generation from submission, so what it shows
    /// is looked up here, never read from the live `active_planes` at delivery.
    scene_planes: Vec<(u64, Arc<Vec<GpuFacetPlane>>)>,
    /// The arrangement of the path-traced frame on screen ([`RenderContext::note_traced_scene`]).
    traced: Option<Arc<Vec<GpuFacetPlane>>>,
    /// The newest scene generation a path-traced frame was shown for, from either source
    /// ([`RenderContext::admit_traced_scene`]).
    traced_generation: u64,
    /// The arrangement of the solid-preview frame on screen ([`RenderContext::note_solid_planes`]).
    solid: Option<Arc<Vec<GpuFacetPlane>>>,
    /// [`RenderContext::frame_material`] as built for one material generation. Everything it
    /// reads is in the stone and material groups of the key.
    tinted: Option<(u64, Option<Arc<GemMaterial>>)>,
    /// How many times the frame's material was built (a test seam for the reuse rule).
    #[cfg(test)]
    tint_builds: u32,
    /// The shared immutable snapshot of the context's effects record for frame snapshots.
    effects_snapshot: Option<Arc<SceneEffects>>,
}

/// How many scene generations [`SceneIdentity::scene_planes`] remembers. A frame older than this
/// many scene changes is shown as an unknown arrangement.
const SCENE_PLANES_KEPT: usize = 64;

impl RenderContext {
    /// The generation of the current scene's POSE: the geometry, material, camera, size and
    /// engine, but not the lighting. A lighting change bumps [`Self::scene_generation`] and
    /// leaves this alone. Valid as of the last [`Self::scene_generation`] call, which the
    /// render loop makes every frame.
    #[must_use]
    pub const fn pose_generation(&self) -> u64 {
        self.scene_identity.pose_generation
    }

    /// The generation of the stone and the material: unchanged by the camera, the size, the
    /// engine and the light. Valid as of the last [`Self::scene_generation`] call.
    #[must_use]
    pub const fn material_generation(&self) -> u64 {
        self.scene_identity.material_generation
    }

    /// The generation of the last [`Self::scene_generation`] call, without asking again.
    pub(super) const fn last_generation(&self) -> u64 {
        self.scene_identity.generation
    }

    /// Whether the scene differs from the one of generation `seen`: another generation was
    /// given out, or a stored key no longer matches the context. Both are needed, since an
    /// edit followed by a question has already renewed the key. Without a stored key nothing
    /// was traced yet, so only another generation counts.
    pub(super) fn scene_moved_since(&self, seen: u64) -> bool {
        self.scene_identity.generation != seen
            || self
                .scene_identity
                .key
                .as_ref()
                .is_some_and(|key| !key.matches(self))
    }

    /// The current scene's generation: unchanged while every scene-defining field is
    /// unchanged since the previous call, bumped otherwise. Called under the context
    /// lock by the render loop (every frame, via `snapshot_frame_inputs`), by the
    /// remote dispatch (stamped into the live epoch) and by the orchestrator's poll
    /// tick (scene-stability debounce for re-dispatch).
    pub fn scene_generation(&mut self) -> u64 {
        self.discard_stale_view_color_pattern();
        // Only the groups that differ are taken over, so a camera step copies no material and
        // no effects record.
        let (key, moved) = self.scene_identity.key.take().map_or_else(
            || (SceneKey::of(self), Moved::Material),
            |mut key| {
                let moved = key.follow(self);
                (key, moved)
            },
        );
        self.scene_identity.key = Some(key);
        if moved >= Moved::View {
            self.scene_identity.pose_generation += 1;
        }
        if moved == Moved::Material {
            self.scene_identity.material_generation += 1;
        }
        if moved > Moved::Nothing {
            self.scene_identity.generation += 1;
            let generation = self.scene_identity.generation;
            let planes = Arc::clone(&self.active_planes);
            let kept = &mut self.scene_identity.scene_planes;
            kept.push((generation, planes));
            if kept.len() > SCENE_PLANES_KEPT {
                kept.remove(0);
            }
        }
        self.scene_identity.generation
    }
}

mod effects_snapshot;
mod key;
mod tint;
mod traced;

#[cfg(test)]
mod switch_tests;
#[cfg(test)]
mod tint_cache_tests;

#[cfg(test)]
mod traced_tests;

#[cfg(test)]
mod tests;
