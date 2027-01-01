//! Why a render has no path cache, and what a render keeps of the decision.

use super::{
    super::{RenderTaps, scene_snapshot::SceneSnapshot},
    Chosen, Decision, Persist, decide,
};
use pleochroma::{
    optics::raytracer::{surface::SurfaceScene, transport::PreparedMaterial},
    renderer::{frame_scene::FrameScene, path_cache::placement::ONE_SHOT_NOTE},
    simd::PlanesSoA32,
};

/// Why a render shades from no path cache.
pub(in crate::bridge::export_thread) enum CacheOff {
    /// The render did not ask for one.
    NotAsked,
    /// It asked for one it does not keep.
    NotKept,
    /// The stone, the memory or the size rules it out; the text says why.
    Refused(String),
}

impl CacheOff {
    /// The progress note that says why, when the render asked for a cache.
    #[must_use]
    pub(in crate::bridge::export_thread) fn note(&self) -> Option<String> {
        match self {
            Self::NotAsked => None,
            Self::NotKept => Some(ONE_SHOT_NOTE.to_owned()),
            Self::Refused(text) => Some(text.clone()),
        }
    }
}

/// What a render keeps of the decision.
pub(in crate::bridge::export_thread) struct Choice<'a> {
    /// The cache the render shades from, if it has one.
    pub(in crate::bridge::export_thread) chosen: Option<Box<Chosen<'a>>>,
    /// The one progress note: the size line, or why there is no cache.
    pub(in crate::bridge::export_thread) note: Option<String>,
    /// The folder to fill, for a render that keeps its cache and found none.
    pub(in crate::bridge::export_thread) persist: Option<Persist>,
    /// The render asked for a cache it does not keep ([`CacheOff::NotKept`]).
    pub(in crate::bridge::export_thread) not_kept: bool,
}

/// [`decide`] for a render that may not have asked for a path cache (`asked` is `None` then).
pub(in crate::bridge::export_thread) fn choose<'a>(
    asked: Option<(&RenderTaps, &'a PlanesSoA32)>,
    frame_scene: &'a FrameScene<'a>,
    snapshot: &'a SceneSnapshot,
    surface: SurfaceScene<'a>,
    shared_memory: bool,
    prepared: &PreparedMaterial<'a>,
) -> Choice<'a> {
    let decision = asked.map(|(taps, soa)| {
        decide(
            frame_scene,
            soa,
            snapshot,
            surface,
            taps,
            shared_memory,
            prepared,
        )
    });
    let mut choice = Choice {
        chosen: None,
        note: None,
        persist: None,
        not_kept: false,
    };
    match decision {
        Some(Decision::On(mut chosen)) => {
            choice.note = Some(chosen.note.clone());
            choice.persist = chosen.persist.take();
            choice.chosen = Some(chosen);
        }
        Some(Decision::Off(off)) => {
            choice.note = off.note();
            choice.not_kept = matches!(off, CacheOff::NotKept);
        }
        None => {}
    }
    choice
}
