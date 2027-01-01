//! Stone Shadow resolution for a native render, at the quality the caller requests.

use super::tray_mirror::{TrayScopeOff, tray_scope};
use crate::{
    geometry::tool::StoneGeometry,
    optics::{
        materials::GemMaterial,
        raytracer::{
            EnvironmentSource,
            environment::tray_shadow::{
                TrayShadowInput, TrayShadowMap, TrayShadowOff, TrayShadowQuality,
                shared_tray_shadow_with_threads,
            },
        },
    },
};
use std::{
    num::NonZeroUsize,
    sync::{Arc, atomic::AtomicBool},
    thread,
};

/// What the render supplies about its scene and the quality of the Stone Shadow it asks for.
#[derive(Clone, Copy)]
pub struct StoneShadowRequest<'a> {
    /// `false` resolves to `Ok(None)` without any work.
    pub enabled: bool,
    /// The lighting the map is built for.
    pub environment: EnvironmentSource<'a>,
    /// The stone's planes and tools.
    pub geom: StoneGeometry<'a>,
    /// The stone's material.
    pub material: &'a GemMaterial,
    /// The bounce limit of the render.
    pub max_bounces: u32,
    /// The quality of the map.
    pub quality: TrayShadowQuality,
}

/// Builds or reuses the Stone Shadow map for this stone; `Ok(None)` when `enabled` is false.
///
/// The render holds the returned map until its last ray has sampled it.
/// The build uses every available core; [`stone_shadow_for_with_threads`] caps that.
///
/// # Errors
/// Returns the lighting or geometry restriction, or cancellation during preparation.
pub fn stone_shadow_for(
    request: StoneShadowRequest<'_>,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f32),
) -> Result<Option<Arc<TrayShadowMap>>, TrayShadowOff> {
    let threads = thread::available_parallelism().unwrap_or(NonZeroUsize::MIN);
    stone_shadow_for_with_threads(request, cancel, progress, threads)
}

/// [`stone_shadow_for`] with a cap on the precompute's worker threads, for a caller that shares
/// the machine with a render. The thread count never changes the map's bits and is not part of
/// its cache key.
///
/// # Errors
/// Returns the lighting or geometry restriction, or cancellation during preparation.
pub fn stone_shadow_for_with_threads(
    request: StoneShadowRequest<'_>,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f32),
    threads: NonZeroUsize,
) -> Result<Option<Arc<TrayShadowMap>>, TrayShadowOff> {
    let StoneShadowRequest {
        enabled,
        environment,
        geom,
        material,
        max_bounces,
        quality,
    } = request;
    if !enabled {
        return Ok(None);
    }
    tray_scope(environment).map_err(|off| match off {
        TrayScopeOff::Hdr => TrayShadowOff::Hdr,
        TrayScopeOff::StaysWithViewer => TrayShadowOff::StaysWithViewer,
        TrayScopeOff::UvLamp => TrayShadowOff::UvLamp,
        TrayScopeOff::NoBackdrop => TrayShadowOff::AsLit,
    })?;
    let EnvironmentSource::Studio {
        preset,
        light_yaw,
        light_pitch,
        ..
    } = environment
    else {
        return Err(TrayShadowOff::Hdr);
    };
    let input = TrayShadowInput {
        geom,
        material,
        preset,
        yaw: light_yaw,
        pitch: light_pitch,
        max_bounces,
    };
    shared_tray_shadow_with_threads(&input, quality, cancel, progress, threads).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{geometry::cuts::StandardGemCuts, optics::raytracer::LightingPreset};

    /// The answer for a shadow requested under `preset` over a backdrop of radiance `backdrop`.
    fn resolve(
        preset: LightingPreset,
        backdrop: f32,
        enabled: bool,
    ) -> Result<Option<Arc<TrayShadowMap>>, TrayShadowOff> {
        let planes = StandardGemCuts::standard_round_brilliant();
        let material = GemMaterial::diamond();
        stone_shadow_for(
            StoneShadowRequest {
                enabled,
                environment: preset.studio(1.0, 0.3, 0.9).with_backdrop(backdrop),
                geom: StoneGeometry::planes_only(&planes),
                material: &material,
                max_bounces: 8,
                quality: TrayShadowQuality::Preview,
            },
            &AtomicBool::new(false),
            &mut |_| {},
        )
    }

    /// The refusal names the light that stays with the viewer, and its sentence is the
    /// shared one of the Lighting tab. Fails if the Grading tray is given a shadow.
    #[test]
    fn a_stone_shadow_under_the_grading_tray_is_refused_with_its_reason() {
        for preset in [LightingPreset::IsoHemisphere, LightingPreset::Aset] {
            assert_eq!(
                resolve(preset, 0.23, true),
                Err(TrayShadowOff::StaysWithViewer),
                "{preset:?}"
            );
            assert_eq!(resolve(preset, 0.23, false), Ok(None), "{preset:?}: off");
        }
        assert_eq!(
            TrayShadowOff::StaysWithViewer.message(),
            "Stone shadow needs a studio light with a backdrop."
        );
        assert_eq!(
            resolve(LightingPreset::UvLamp395, 0.23, true),
            Err(TrayShadowOff::UvLamp)
        );
        // A supported light without paper is refused for the missing paper.
        assert_eq!(
            resolve(LightingPreset::LightTent, 0.0, true),
            Err(TrayShadowOff::AsLit)
        );
    }
}
