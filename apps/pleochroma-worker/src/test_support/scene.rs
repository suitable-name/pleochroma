//! Scene and HDR-map fixtures.

use glam::Vec3;
use pleochroma::{
    geometry::cuts::StandardGemCuts,
    optics::{
        materials::GemMaterial,
        raytracer::{EnvironmentSource, LightingPreset},
    },
};
use pleochroma_net::{
    SceneState,
    messages::content_hash,
    scene::{HdrEnvironment, SceneEnvironment},
};
use std::sync::atomic::{AtomicU64, Ordering};

/// The "Fine Silk" inclusion at `density`, with no turn, sheen or color of its own.
#[must_use]
pub fn fine_silk(density: f32) -> pleochroma::optics::inclusions::spec::InclusionSpec {
    pleochroma::optics::inclusions::spec::InclusionSpec {
        preset: "Fine Silk".to_owned(),
        density,
        turn_deg: None,
        sheen: None,
        color: None,
    }
}

/// A 4x4 diamond scene on the studio environment: cheap enough to trace a few samples.
#[must_use]
pub fn tiny_scene() -> SceneState {
    scene_in(SceneEnvironment::Studio, 4, 4)
}

/// [`tiny_scene`] at `width x height`.
#[must_use]
pub fn scene(width: u32, height: u32) -> SceneState {
    scene_in(SceneEnvironment::Studio, width, height)
}

/// [`scene`] cut from zircon, a birefringent stone.
///
/// Every boundary it meets is solved as fields, so an injected solve failure takes light from
/// every pixel that shows the stone. A diamond is isotropic and solves none.
///
/// # Panics
///
/// When zircon is not a built-in material.
#[must_use]
pub fn zircon_scene(width: u32, height: u32) -> SceneState {
    SceneState {
        material: GemMaterial::by_name("Zircon").expect("built-in material"),
        ..scene(width, height)
    }
}

/// [`tiny_scene`] at 16 x 16 with `estimator`: a frame with enough stone pixels for two
/// estimators to differ.
#[must_use]
pub fn scene_with(estimator: pleochroma::optics::raytracer::Estimator) -> SceneState {
    SceneState {
        width: 16,
        height: 16,
        estimator,
        ..tiny_scene()
    }
}

/// A bicolor stone: the base absorbs red, a half space (+X side) absorbs blue, both strong enough
/// that the picture differs plainly from the unzoned stone.
#[must_use]
pub fn zoned_material() -> GemMaterial {
    use pleochroma::optics::{
        absorption::{AbsorptionBand, AbsorptionTensor},
        zoning::{Zone, ZoneAbsorption, ZoneShape, ZonedAbsorption},
    };
    let band = |center: f32| {
        ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(vec![AbsorptionBand::new(
            center, 60.0, 1.0,
        )]))
    };
    let mut zoned = ZonedAbsorption::new(band(640.0));
    zoned.zones.push(Zone {
        shape: ZoneShape::HalfSpace {
            normal: glam::DVec3::X,
            offset: 0.0,
        },
        absorption: band(450.0),
    });
    GemMaterial::diamond().with_zoning(zoned)
}

/// A scene with enough per-sample work for tests that need more than one emission.
///
/// A several-dozen-sample request takes long enough for
/// `run_stream`'s emitter to get multiple chances to poll and emit before the tracer finishes
/// (unlike [`tiny_scene`], which can finish before the emitter's first loop turn): 24 x 24 with
/// six bounces. For tests that need to observe more than one emission.
#[must_use]
pub fn heavier_scene() -> SceneState {
    SceneState {
        max_bounces: 6,
        ..scene(24, 24)
    }
}

/// A `width x height` diamond scene lit by `environment`.
#[must_use]
pub fn scene_in(environment: SceneEnvironment, width: u32, height: u32) -> SceneState {
    SceneState {
        engine: pleochroma::renderer::engine::EngineSpec::default(),
        width,
        height,
        yaw: 0.4,
        camera_roll: 0.0,
        stone_shadow: false,
        tray_reflection: 0.0,
        hdr_orientation: pleochroma::renderer::env_map::HdrOrientation::default(),
        estimator: pleochroma::optics::raytracer::Estimator::Branching,
        pitch: 0.3,
        distance: 3.0,
        light_yaw: 0.85,
        light_pitch: 0.95,
        exposure: 1.0,
        max_bounces: 4,
        lighting_preset: LightingPreset::Daylight,
        material: GemMaterial::diamond(),
        planes: StandardGemCuts::standard_round_brilliant(),
        girdle_frosted: false,
        backdrop: 0.0,
        environment,
        surface_glare: 1.0,
        tools: Vec::new(),
        fluorescence: pleochroma::optics::fluorescence::Fluorescence::default(),
        head_shadow_deg: 16.0,
        frosted_planes: Vec::new(),
        effects: pleochroma_net::scene::effects::SceneEffects::default(),
        camera_pan: [0.0, 0.0],
        stone_pose: [0.0, 0.0, 0.0],
    }
}

/// A 16 x 16 diamond scene under `preset`, seen at a tilt far from table up.
///
/// Under a lighting that stays with the viewer its picture differs plainly from the one with the
/// zenith over the table.
#[must_use]
pub fn tilted_scene(preset: LightingPreset) -> SceneState {
    SceneState {
        yaw: 0.6,
        pitch: 0.9,
        distance: 4.2,
        max_bounces: 6,
        lighting_preset: preset,
        ..scene(16, 16)
    }
}

/// The unit direction from the stone to the eye of the orbit camera at `yaw` and `pitch`,
/// written from the orbit's definition and not read from a camera.
#[must_use]
pub fn to_the_eye(yaw: f32, pitch: f32) -> Vec3 {
    Vec3::new(
        pitch.cos() * yaw.sin(),
        pitch.sin(),
        pitch.cos() * yaw.cos(),
    )
}

/// `environment` with `axis` written into its sky axis; an HDR map stays as it is.
#[must_use]
pub const fn with_sky_axis(
    mut environment: EnvironmentSource<'_>,
    axis: Vec3,
) -> EnvironmentSource<'_> {
    if let EnvironmentSource::Studio {
        ref mut sky_axis, ..
    } = environment
    {
        *sky_axis = axis;
    }
    environment
}

/// A `width x height` diamond scene lit by the `map_width x map_height` map `bytes`.
#[must_use]
pub fn hdr_scene(
    bytes: &[u8],
    (map_width, map_height): (u32, u32),
    (width, height): (u32, u32),
) -> SceneState {
    scene_in(
        SceneEnvironment::Hdr(HdrEnvironment {
            content_hash: content_hash(bytes),
            width: map_width,
            height: map_height,
        }),
        width,
        height,
    )
}

/// Calls made so far; the decoded-map registry is process-wide, so every call needs bytes of its own.
static NEXT_HDR: AtomicU64 = AtomicU64::new(0);

/// How many leading texels carry the call number.
const TAG_TEXELS: usize = 4;

/// The base of the call number in those texels: its digits `1..=250` are exact in RGBE's 8-bit
/// mantissa, so no two calls encode to the same bytes.
const TAG_BASE: u64 = 250;

/// A synthetic Radiance `.hdr` file whose bytes no earlier call in this process produced.
///
/// Up to 250^4 calls: the call number is written in base 250 into the first four texels, so
/// it never wraps within any test run.
///
/// # Panics
///
/// When the map has fewer than four texels.
#[must_use]
pub fn unique_hdr(width: u32, height: u32) -> Vec<u8> {
    let texels = width as usize * height as usize;
    assert!(
        texels >= TAG_TEXELS,
        "a unique HDR map needs at least {TAG_TEXELS} texels"
    );
    let mut number = NEXT_HDR.fetch_add(1, Ordering::Relaxed);
    let pixels: Vec<image::Rgb<f32>> = (0..texels)
        .map(|i| {
            let t = i as f32 / texels as f32;
            let first = if i < TAG_TEXELS {
                let digit = u8::try_from(number % TAG_BASE + 1).expect("a digit fits a byte");
                number /= TAG_BASE;
                f32::from(digit)
            } else {
                t.mul_add(5.0, 0.2)
            };
            image::Rgb([first, 0.5, (t * 13.0).cos().abs()])
        })
        .collect();
    let mut out = Vec::new();
    image::codecs::hdr::HdrEncoder::new(&mut out)
        .encode(&pixels, width as usize, height as usize)
        .expect("an in-memory HDR encode cannot fail");
    out
}
