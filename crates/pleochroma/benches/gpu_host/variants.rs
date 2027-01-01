//! The transport-unit repeats and the variants the plain frame cases leave out
//! (tray mirror, Bragg opal, Ray-Traced GPU frame) of `gpu_host`.

use divan::{Bencher, black_box};
use pleochroma::{
    geometry::StandardGemCuts,
    optics::{
        GemMaterial,
        fluorescence::Fluorescence,
        inclusions::bragg::StructureSpec,
        raytracer::{Camera, Estimator, LightingPreset},
    },
    renderer::{
        engine::RayOptions, frame_scene::FrameScene, gpu_backend::whitted::WhittedGpuBackend,
        whitted::WhittedPrep,
    },
};

use super::{
    Engine, FrameCase, HIGH_BOUNCES, carve_tools, diamond,
    measurement::{Workload, bench_gpu, completed_gpu_pass, measure_setup},
    run_frames, topaz,
};

/// The plain megakernel on a biaxial stone (Topaz).
///
/// Index setup. Inside a biaxial stone both hero wave directions are equal, so
/// the index setup solves the biaxial wave indices once there and twice outside the stone.
/// `index_setup_isotropic_megakernel` is the control: it runs none of this setup.
#[divan::bench(sample_size = 1, sample_count = 10)]
fn index_setup_biaxial_megakernel(bencher: Bencher) {
    run_frames(
        bencher,
        "index_setup_biaxial_megakernel",
        &FrameCase::new(topaz(), Engine::Megakernel),
    );
}

/// The plain megakernel on an isotropic stone (Diamond): the reference for the biaxial cases.
///
/// The control of `index_setup_biaxial_megakernel`: it runs none of the biaxial
/// index setup.
#[divan::bench(sample_size = 1, sample_count = 10)]
fn index_setup_isotropic_megakernel(bencher: Bencher) {
    run_frames(
        bencher,
        "index_setup_isotropic_megakernel",
        &FrameCase::new(diamond(), Engine::Megakernel),
    );
}

/// The staged megakernel on a biaxial stone (Topaz): rays parked at bounces 5 and 12 resume.
///
/// Index setup after a parked bounce. A resumed ray takes the index setup of the
/// bounce it parked at from the front half of the gated loop (`park.idx`), so the back half
/// makes no setup call. Against `index_setup_biaxial_megakernel` the difference is the
/// park and resume.
#[divan::bench(sample_size = 1, sample_count = 10)]
fn index_setup_parked_biaxial_staged(bencher: Bencher) {
    run_frames(
        bencher,
        "index_setup_parked_biaxial_staged",
        &FrameCase::new(topaz(), Engine::Staged),
    );
}

/// The staged megakernel on an isotropic stone (Diamond): the reference for the parked cases.
///
/// The index setup is cheap for an isotropic stone, so a parked bounce costs it
/// less here than in the biaxial staged case.
#[divan::bench(sample_size = 1, sample_count = 10)]
fn index_setup_parked_isotropic_staged(bencher: Bencher) {
    run_frames(
        bencher,
        "index_setup_parked_isotropic_staged",
        &FrameCase::new(diamond(), Engine::Staged),
    );
}

/// The plain megakernel on a stone carved with eight tools.
///
/// Carve intervals. The sort-free carve runs at most n + 1 scans and every scan
/// visits all n tools (`intersect_ray_tools`). A tool the ray cannot reach is skipped by
/// `ct_ray_may_hit`; any other tool computes its interval over up to six convex pieces from its
/// five buffer reads (`CT_RECORD_VECS`). Against `carve_no_tools_megakernel` the difference
/// is the carve.
#[divan::bench(sample_size = 1, sample_count = 10)]
fn carve_tools_megakernel(bencher: Bencher) {
    run_frames(
        bencher,
        "carve_tools_megakernel",
        &FrameCase {
            tools: carve_tools(),
            ..FrameCase::new(diamond(), Engine::Megakernel)
        },
    );
}

/// The plain megakernel on the same stone without tools: the reference for the carve case.
///
/// The control of `carve_tools_megakernel`: it never enters the carve.
#[divan::bench(sample_size = 1, sample_count = 10)]
fn carve_no_tools_megakernel(bencher: Bencher) {
    run_frames(
        bencher,
        "carve_no_tools_megakernel",
        &FrameCase::new(diamond(), Engine::Megakernel),
    );
}

/// The megakernel under the ring rig with exit collection (what the applications run).
///
/// Rig geometry. The key and fill directions are computed once per ray, and the
/// megakernel builds the ring geometry (`studio_rig_geometry`, every ring light direction through
/// `studio_rig_ring_dir`) once per escape; each channel then replays the radiance chain
/// (`studio_rig_radiance`). `studio_iso_hemisphere_megakernel` is the reference rig.
#[divan::bench(sample_size = 1, sample_count = 10)]
fn studio_ring_collect_megakernel(bencher: Bencher) {
    run_frames(
        bencher,
        "studio_ring_collect_megakernel",
        &FrameCase::new(diamond(), Engine::Megakernel),
    );
}

/// The megakernel under the ring rig with the branching estimator.
///
/// Rig geometry. As `studio_ring_collect_megakernel`, with the environment
/// sampled where a path escapes rather than at the exit leaves.
#[divan::bench(sample_size = 1, sample_count = 10)]
fn studio_ring_branching_megakernel(bencher: Bencher) {
    run_frames(
        bencher,
        "studio_ring_branching_megakernel",
        &FrameCase {
            estimator: Estimator::Branching,
            ..FrameCase::new(diamond(), Engine::Megakernel)
        },
    );
}

/// The megakernel under the light tent rig.
///
/// Rig geometry. `light_tent_geometry` builds the card directions (ring slots 4,
/// 8 and 12 through `studio_rig_ring_dir`) once per escape, like the ring rig;
/// `studio_iso_hemisphere_megakernel` is the reference rig.
#[divan::bench(sample_size = 1, sample_count = 10)]
fn studio_light_tent_megakernel(bencher: Bencher) {
    run_frames(
        bencher,
        "studio_light_tent_megakernel",
        &FrameCase {
            preset: LightingPreset::LightTent,
            ..FrameCase::new(diamond(), Engine::Megakernel)
        },
    );
}

/// The megakernel under the iso hemisphere rig: a reference rig of another lighting model.
///
/// The control of the ring and light tent cases: it does not run the ring or card
/// sampler.
#[divan::bench(sample_size = 1, sample_count = 10)]
fn studio_iso_hemisphere_megakernel(bencher: Bencher) {
    run_frames(
        bencher,
        "studio_iso_hemisphere_megakernel",
        &FrameCase {
            preset: LightingPreset::IsoHemisphere,
            ..FrameCase::new(diamond(), Engine::Megakernel)
        },
    );
}

/// The megakernel under the ring rig with a lit backdrop and the glossy tray mirror.
///
/// The tray classes are left out of the other cases: this one compiles the tray variant of the
/// megakernel, whose floor bounce and backdrop terms the plain frames never run.
#[divan::bench(sample_size = 1, sample_count = 10)]
fn lk_tray_mirror_megakernel(bencher: Bencher) {
    run_frames(
        bencher,
        "lk_tray_mirror_megakernel",
        &FrameCase {
            tray: true,
            ..FrameCase::new(diamond(), Engine::Megakernel)
        },
    );
}

/// The Precious Opal (White) built-in with its default play-of-color structure: Bragg domains
/// inside the stone.
fn bragg_opal() -> GemMaterial {
    const OPAL_NAME: &str = "Precious Opal (White)";
    let opal =
        GemMaterial::by_name(OPAL_NAME).expect("Precious Opal (White) is a built-in material");
    let spec = StructureSpec::default_for(OPAL_NAME)
        .expect("Precious Opal (White) has a default structure");
    opal.with_structure_spec(&spec)
}

/// The plain megakernel on an opal with its default Bragg structure.
///
/// The structure adds the delta-tracking walk and the domain lookup to every interior segment, a
/// cost the Diamond and Sapphire cases never pay.
#[divan::bench(sample_size = 1, sample_count = 10)]
fn lk_bragg_opal_megakernel(bencher: Bencher) {
    run_frames(
        bencher,
        "lk_bragg_opal_megakernel",
        &FrameCase::new(bragg_opal(), Engine::Megakernel),
    );
}

/// The Ray-Traced (Whitted) GPU renderer on a 320x240 frame of Diamond with four taps.
///
/// The scene is prepared and uploaded once; the timed call dispatches the four taps over every
/// pixel and reads the sums back. Every iteration traces the same tap indices.
#[divan::bench(sample_size = 1, sample_count = 10)]
fn lk_whitted_gpu_frame(bencher: Bencher) {
    let case = "lk_whitted_gpu_frame";
    let (backend, decline) = measure_setup(
        case,
        "device and renderer setup",
        WhittedGpuBackend::acquire_with_diagnostics,
    );
    if let Some(reason) = decline {
        println!("{case}: skipped, no usable Ray-Traced GPU backend ({reason})");
        return;
    }
    let (width, height, taps) = (320u32, 240u32, 4u32);
    let camera = Camera::new(0.60, 0.45, 2.4, 42.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = diamond();
    let scene = FrameScene {
        camera: &camera,
        width,
        height,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: HIGH_BOUNCES,
        environment: LightingPreset::RingLights.studio(1.0, 0.85, 0.95),
    };
    let options = RayOptions {
        aa_taps: 4,
        fire: true,
    };
    let Ok(prep) = WhittedPrep::new(&scene, Fluorescence::none(), options) else {
        println!("{case}: skipped, the Ray-Traced renderer declines the scene");
        return;
    };
    let Ok(prepared) = measure_setup(case, "scene preparation and upload", || {
        backend.prepare_cancellable(&scene, &[], &prep, &|| false)
    }) else {
        println!("{case}: skipped, the Ray-Traced upload was declined");
        return;
    };
    println!("{case}: {:?}", backend.adapter_label());
    let workload = Workload {
        engine: "Ray-Traced GPU",
        width,
        height,
        spp: taps,
        calls: 1,
    };
    bench_gpu(bencher, case, workload, false, |_offset, frame| {
        let (outcome, tuples) = backend.try_accumulate_prepared_observed(
            black_box(&prepared),
            0,
            taps,
            &mut frame.sums,
            &|| false,
        );
        completed_gpu_pass(outcome, "Ray-Traced GPU", tuples)
    });
}
