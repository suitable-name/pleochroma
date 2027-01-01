//! The fluorescence vertex (`PathState::fluorescence_vertex`): the eigenmode of the path beyond
//! it is drawn fresh in a birefringent stone, and the weight and every other draw are untouched.
//! Driven on a `PathState` directly, since its fields are private to the bounce loop.

use super::{
    super::super::{TraceScene, TraceSwitches},
    *,
};
use crate::{
    geometry::{cuts::StandardGemCuts, plane::GpuFacetPlane},
    optics::{
        absorption::AbsorptionBand,
        fluorescence::{EmissionBand, Fluorescence, FluorescentEmitter},
        materials::GemMaterial,
        raytracer::{
            camera::Ray,
            environment::LightingPreset,
            estimator::Estimator,
            intersect::build_plane_soa,
            refraction::DirectionMatch,
            sampling::{FLUORESCENCE_EMITTER_STREAM, FLUORESCENCE_EXCITATION_STREAM},
            surface::SurfaceScene,
        },
    },
};

/// Seeds per share estimate: 4 sigma of a fair coin at this count is 0.044.
const SEEDS: u32 = 2048;

/// One blue-excited, orange-emitting emitter.
fn emitters() -> Fluorescence {
    Fluorescence::new(vec![FluorescentEmitter {
        excitation: vec![AbsorptionBand::new(450.0, 40.0, 0.5)],
        emission: vec![EmissionBand::new(620.0, 20.0, 1.0)],
        quantum_yield: 0.8,
    }])
}

/// The planes and the emitters a probe traces.
struct Fixture {
    planes: Vec<GpuFacetPlane>,
    plane_soa: crate::simd::PlanesSoA32,
    emitting: Fluorescence,
}

impl Fixture {
    fn new() -> Self {
        let planes = StandardGemCuts::standard_round_brilliant();
        let plane_soa = build_plane_soa(&planes);
        Self {
            planes,
            plane_soa,
            emitting: emitters(),
        }
    }

    fn scene<'a>(&'a self, material: &'a GemMaterial) -> TraceScene<'a> {
        TraceScene {
            planes: &self.planes,
            tools: crate::geometry::tool::PreparedTools::none(),
            plane_soa: &self.plane_soa,
            facet_finishes: &[],
            ideal_surface: true,
            material,
            fluorescence: &self.emitting,
            max_bounces: 4,
            environment: LightingPreset::RingLights.studio(1.0, 0.0, 0.85),
            surface_glare: 1.0,
            surface: SurfaceScene::IDEAL,
            zone_kernels: None,
            tables: None,
            studio_lights: None,
        }
    }
}

/// What a path looks like right after its fluorescence vertex.
struct After {
    extraordinary: bool,
    direction: [u32; 3],
    lambda: u32,
    intensity: Vec<u32>,
    expected_intensity: Vec<u32>,
}

/// Takes the fluorescence vertex of the path of `seed`, which arrives in mode `previous`.
/// `None` when the emitter sampler ends the path instead (no vertex).
fn vertex_after(
    fixture: &Fixture,
    material: &GemMaterial,
    seed: u32,
    previous: bool,
) -> Option<After> {
    let ray = Ray {
        origin: Vec3::new(0.0, 2.5, 0.0),
        dir: Vec3::NEG_Y,
    };
    let switches = TraceSwitches {
        internal_mode_coupling: true,
        exit_splitting: false,
        nee: false,
        direction_match: DirectionMatch::default(),
        estimator: Estimator::Branching,
    };
    let mut split_radiance = [0.0f32; NUM_CHANNELS];
    let mut state = PathState::new(
        fixture.scene(material),
        ray,
        seed,
        0.37,
        switches,
        &mut split_radiance,
    );
    state.is_extraordinary = previous;
    let rate = state.fluorescence_rate;
    assert!(
        rate > 0.0,
        "test premise: the emitters fire at the camera wavelength"
    );
    let segment_t = 0.5;
    let mut absorbed = state.stokes;
    if !material.scatters() {
        apply_absorption_solved(
            &state.mat_ctx,
            &state.wavelength_cache,
            (state.current_k, previous, None),
            segment_t,
            &mut absorbed,
        );
    }
    let vertex = sample_vertex(
        &fixture.emitting,
        state.camera_lambdas[0],
        unit_draw(seed, 0, FLUORESCENCE_EMITTER_STREAM),
        unit_draw(seed, 0, FLUORESCENCE_EXCITATION_STREAM),
    )?;
    let sampling_rate = rate;
    let weight = (rate / sampling_rate) * (sampling_rate * segment_t).exp() * vertex.energy_ratio;
    let mut termination: Option<&mut (u32, PathTermination)> = None;
    let flow = state.fluorescence_vertex(0, segment_t, segment_t, sampling_rate, &mut termination);
    assert!(
        !matches!(flow, Flow::Stop),
        "a vertex that was sampled continues"
    );
    Some(After {
        extraordinary: state.is_extraordinary,
        direction: state.current_ray.dir.to_array().map(f32::to_bits),
        lambda: state.lambdas[0].to_bits(),
        intensity: state
            .stokes
            .iter()
            .map(|s| s.intensity().to_bits())
            .collect(),
        expected_intensity: absorbed
            .iter()
            .map(|s| {
                StokesVector::unpolarized(s.intensity() * weight)
                    .intensity()
                    .to_bits()
            })
            .collect(),
    })
}

/// The share of paths in the extraordinary mode after the vertex, over [`SEEDS`] seeds that all
/// arrive in mode `previous`.
fn extraordinary_share(fixture: &Fixture, material: &GemMaterial, previous: bool) -> f64 {
    let mut taken = 0u32;
    let mut extraordinary = 0u32;
    for seed in 0..SEEDS {
        if let Some(after) = vertex_after(fixture, material, seed, previous) {
            taken += 1;
            extraordinary += u32::from(after.extraordinary);
        }
    }
    assert!(taken > SEEDS / 2, "test premise: most seeds take a vertex");
    f64::from(extraordinary) / f64::from(taken)
}

/// Fresh eigenmode at the fluorescence vertex. In a
/// birefringent stone the mode beyond the vertex is the extraordinary one in half of the paths,
/// whatever mode the path had before it, and the vertex weight does not depend on the draw.
#[test]
fn the_mode_beyond_a_fluorescence_vertex_is_drawn_fresh_in_a_birefringent_stone() {
    let fixture = Fixture::new();
    let zircon = GemMaterial::by_name("Zircon").expect("Zircon must be a built-in material");
    for previous in [false, true] {
        let share = extraordinary_share(&fixture, &zircon, previous);
        assert!(
            (share - 0.5).abs() < 0.04,
            "previous mode {previous}: extraordinary share {share}"
        );
    }
    for seed in 0..16 {
        for previous in [false, true] {
            if let Some(after) = vertex_after(&fixture, &zircon, seed, previous) {
                assert_eq!(
                    after.intensity, after.expected_intensity,
                    "seed {seed}, previous {previous}: the mode draw must not scale the path"
                );
            }
        }
    }
}

/// An isotropic stone keeps its mode across the vertex
/// and draws nothing for it; the vertex is deterministic and its weight is the same.
#[test]
fn an_isotropic_stone_keeps_its_mode_across_a_fluorescence_vertex() {
    let fixture = Fixture::new();
    let diamond = GemMaterial::diamond();
    let mut checked = 0;
    for seed in 0..64 {
        for previous in [false, true] {
            let Some(after) = vertex_after(&fixture, &diamond, seed, previous) else {
                continue;
            };
            checked += 1;
            assert_eq!(after.extraordinary, previous, "seed {seed}");
            assert_eq!(after.intensity, after.expected_intensity, "seed {seed}");
            let again = vertex_after(&fixture, &diamond, seed, previous)
                .expect("the same seed takes the same vertex");
            assert_eq!(after.direction, again.direction, "seed {seed}");
            assert_eq!(after.lambda, again.lambda, "seed {seed}");
        }
    }
    assert!(checked > 0, "test premise: some seed takes a vertex");
}
