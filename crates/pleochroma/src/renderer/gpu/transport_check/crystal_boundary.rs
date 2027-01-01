//! Actual WGSL boundary function against the independent CPU test oracles.

use crate::{
    optics::{
        polarization::StokesVector,
        raytracer::refraction::{
            boundary::{BoundaryCrystal, BoundaryIncident, solve_crystal_boundary},
            boundary_tests::{
                INPUTS, fixture, limit_fixtures,
                sweep::{
                    POLARIZATIONS, SUM_TOLERANCE, SweepCase, named_cases, shares, sweep_cases,
                },
            },
        },
    },
    renderer::gpu::{compute, merge_tests::renderer_or_skip},
};

use super::{InCheck, SHADER_SRC, SelfCheck};

const ENTRY: &str = "crystal_boundary_oracle_main";
const PROBE: &str = include_str!("../../shaders/transport_functions/crystal_boundary_probe.wgsl");

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Case {
    k_inside: [f32; 4],
    s_second: [f32; 4],
    n_ordinary: [f32; 4],
    normal: [f32; 4],
    a0: [f32; 4],
    a1: [f32; 4],
    a2: [f32; 4],
    stokes: [f32; 4],
}

fn probe_case(q: BoundaryIncident, c: BoundaryCrystal, stokes: StokesVector) -> Case {
    let flag = |state: bool| if state { 1.0 } else { 0.0 };
    Case {
        k_inside: q.direction.extend(flag(q.inside)).to_array(),
        s_second: q.s_axis.extend(flag(q.second_mode)).to_array(),
        n_ordinary: c.indices.extend(flag(c.ordinary_extraordinary)).to_array(),
        normal: q.normal.extend(0.0).to_array(),
        a0: c.axes.x_axis.extend(0.0).to_array(),
        a1: c.axes.y_axis.extend(0.0).to_array(),
        a2: c.axes.z_axis.extend(0.0).to_array(),
        stokes: stokes.to_vec4().to_array(),
    }
}

/// The WGSL boundary function on every case: `[air.i, first.i, second.i, air.u]` and
/// `[solved, air open, first open, second open]`.
fn run_probe(cases: &[Case]) -> SelfCheck<Vec<[f32; 8]>> {
    let renderer =
        renderer_or_skip(ENTRY).expect("a native GPU adapter is required for the boundary probe");
    let ctx = renderer.context();
    let input = compute::upload(
        &ctx.device,
        "crystal boundary inputs",
        cases,
        wgpu::BufferUsages::STORAGE,
    );
    let output = compute::upload(
        &ctx.device,
        "crystal boundary results",
        &vec![f32::NAN; cases.len() * 8],
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    );
    let shader = format!("{SHADER_SRC}\n{PROBE}");
    let pipeline = compute::create_compute_pipeline(&ctx.device, ENTRY, &shader, ENTRY);
    let bindings = compute::bind_buffers(
        &ctx.device,
        ENTRY,
        &pipeline,
        &[(90, &input), (91, &output)],
    );
    let groups = u32::try_from(cases.len()).expect("case count").div_ceil(64);
    compute::dispatch_and_wait(
        &ctx.device,
        &ctx.queue,
        &pipeline,
        &bindings,
        (groups, 1, 1),
    )
    .in_check(ENTRY)?;
    let gpu: Vec<f32> = ctx.checked_readback(&output, cases.len() * 8, ENTRY)?;
    assert_eq!(gpu.len(), cases.len() * 8);
    Ok(gpu.as_chunks::<8>().0.to_vec())
}

#[test]
fn wgsl_crystal_boundary_matches_independent_flux_oracles() -> SelfCheck<()> {
    let fixtures: Vec<_> = (0..6)
        .flat_map(|i| INPUTS.map(|input| (i, fixture(i, input))))
        .chain(
            limit_fixtures()
                .into_iter()
                .enumerate()
                .map(|(i, f)| (i + 6, f)),
        )
        .collect();
    let cases: Vec<_> = fixtures
        .iter()
        .map(|(_, f)| probe_case(f.incident, f.crystal, f.stokes))
        .collect();
    let gpu = run_probe(&cases)?;
    for ((id, f), values) in fixtures.iter().zip(&gpu) {
        assert!(
            values.iter().all(|v| v.is_finite()),
            "case {id}, {values:?}"
        );
        assert_eq!(
            values[4], 1.0,
            "field solve failed for case {id}, {values:?}"
        );
        for (slot, &oracle) in f
            .expected
            .iter()
            .enumerate()
            .take(if *id < 2 { 4 } else { 3 })
        {
            assert!(
                (f64::from(values[slot]) - oracle).abs() <= 2e-4,
                "case {id}, slot {slot}, actual {values:?}, expected {oracle}"
            );
        }
        assert!(
            (values[..3].iter().sum::<f32>() - 1.0).abs() <= 2e-4,
            "case {id}, {values:?}"
        );
        if *id == 5 {
            assert_eq!(
                values[5..7],
                [0.0; 2],
                "evanescent air and fast crystal modes"
            );
        }
    }
    Ok(())
}

/// Runs `sweep` through the WGSL function, both incident polarizations each, and compares with
/// the `f64` solve: solved, every sum one, and the air share and the total crystal share. Two
/// crystal waves that nearly coincide may split their light differently, so only their sum is
/// compared.
fn assert_probe_conserves(sweep: &[SweepCase]) -> SelfCheck<()> {
    let cases: Vec<_> = sweep
        .iter()
        .flat_map(|c| POLARIZATIONS.map(|input| probe_case(c.incident, c.crystal, input)))
        .collect();
    let gpu = run_probe(&cases)?;
    for (i, case) in sweep.iter().enumerate() {
        let solved = solve_crystal_boundary(case.incident, case.crystal)
            .unwrap_or_else(|| panic!("the CPU solve failed: {}", case.describe()));
        // A share next to a critical angle or an optic axis changes by the square root of an
        // input rounding.
        let close = if case.near_edge { 3e-2 } else { 5e-3 };
        for (side, input) in POLARIZATIONS.into_iter().enumerate() {
            let values = gpu[2 * i + side];
            let got = [values[0], values[1], values[2]].map(f64::from);
            let exact = shares(&solved, input);
            let what = format!("gpu {values:?} cpu {exact:?}: {}", case.describe());
            assert_eq!(values[4], 1.0, "not solved, {what}");
            assert!(
                got.iter()
                    .all(|share| (-1e-6..=1.0 + SUM_TOLERANCE).contains(share)),
                "{what}"
            );
            assert!(
                (got.iter().sum::<f64>() - 1.0).abs() <= SUM_TOLERANCE,
                "{what}"
            );
            assert!((got[0] - exact[0]).abs() <= close, "air share, {what}");
            assert!(
                (got[1] + got[2] - exact[1] - exact[2]).abs() <= close,
                "crystal share, {what}"
            );
        }
    }
    Ok(())
}

/// Rules A and B on the GPU. Fails where the shader gives up at a tangency or
/// next to an optic axis, or returns a sum away from one.
#[test]
fn wgsl_crystal_boundary_conserves_energy_over_the_sweep() -> SelfCheck<()> {
    assert_probe_conserves(&sweep_cases())
}

/// The near-axis, tangent and grazing cases of the probe, on the GPU.
#[test]
fn wgsl_crystal_boundary_keeps_the_light_of_the_probed_cases() -> SelfCheck<()> {
    assert_probe_conserves(&named_cases())
}

/// Rule C on the GPU: a wave without incident flux is reflected into itself
/// with all of its light. Fails on a shader that drops it.
#[test]
fn wgsl_crystal_boundary_reflects_a_wave_without_incident_flux() -> SelfCheck<()> {
    let entry = limit_fixtures()[4];
    let mut incident = entry.incident;
    incident.direction = glam::Vec3::new(0.6, 0.0, -0.8);
    let crystal = fixture(4, INPUTS[0]).crystal;
    let inner = |second: bool| {
        let mut inner = incident;
        inner.inside = true;
        inner.second_mode = second;
        inner
    };
    let mut cases: Vec<_> = INPUTS
        .iter()
        .map(|&input| probe_case(incident, crystal, input))
        .collect();
    cases.push(probe_case(inner(false), crystal, INPUTS[0]));
    cases.push(probe_case(inner(true), crystal, INPUTS[0]));
    let gpu = run_probe(&cases)?;
    for (input, values) in INPUTS.iter().zip(&gpu) {
        assert_eq!(values[4..], [1.0, 1.0, 0.0, 0.0], "{input:?} {values:?}");
        assert!((values[0] - input.i).abs() <= 1e-6, "{input:?} {values:?}");
        assert!((values[3] - input.u).abs() <= 1e-6, "{input:?} {values:?}");
    }
    let [first, second] = [gpu[INPUTS.len()], gpu[INPUTS.len() + 1]];
    assert_eq!(first[4..], [1.0, 0.0, 1.0, 0.0], "{first:?}");
    assert_eq!(second[4..], [1.0, 0.0, 0.0, 1.0], "{second:?}");
    assert!((first[1] - 1.0).abs() <= 1e-6, "{first:?}");
    assert!((second[2] - 1.0).abs() <= 1e-6, "{second:?}");
    Ok(())
}

#[test]
fn event_wavefront_dispatches_weak_crystal_for_both_estimators() {
    use crate::{
        geometry::cuts::StandardGemCuts,
        optics::{
            materials::GemMaterial,
            raytracer::{Camera, Estimator, LightingPreset},
        },
        renderer::{
            frame_scene::FrameScene,
            gpu::{event_wavefront::EventWavefrontRenderer, frame},
        },
    };
    use glam::Vec3;

    const NAME: &str = "event_wavefront_dispatches_weak_crystal_for_both_estimators";
    let host =
        renderer_or_skip(NAME).expect("a native GPU adapter is required for event wavefront");
    let mut renderer = EventWavefrontRenderer::new_diagnostic(host.context().clone());
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::new_custom("weak crystal dispatch", 1.65, 0.0, 3e-5, [0.0; 3]);
    let scene = FrameScene {
        camera: &camera,
        width: 8,
        height: 8,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 4,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
    };
    let mut images = [[Vec3::ZERO; 64]; 2];
    for (estimator, xyz) in [Estimator::Branching, Estimator::ExitCollection]
        .into_iter()
        .zip(&mut images)
    {
        renderer.set_estimator(Some(estimator));
        let result = pollster::block_on(renderer.accumulate_observed(&scene, &[], 0, 2, xyz))
            .expect("event wavefront actually synchronized a crystal dispatch");
        assert_eq!(result.estimator, Some(estimator));
        assert_eq!(result.tuples, 128);
        assert_eq!(result.pipeline_class, frame::classify_material(&material));
        assert!(xyz.iter().all(|v| v.is_finite()));
        assert!(xyz.iter().any(|v| v.y > 0.0));
    }
    assert_ne!(
        images[0], images[1],
        "the two estimators produce distinct finite samples"
    );
}
