//! Tests of the staged megakernel (`super`): the switch, the stage plan and the staged kernel
//! against the megakernel.

use glam::Vec3;

use super::{
    GpuStageParams, STAGE_NEVER_PARKS, STAGE_WORDS, stage_ends_requested, stage_ends_valid,
    stage_plan,
};
use crate::{
    geometry::cuts::StandardGemCuts,
    optics::{
        materials::GemMaterial,
        raytracer::{Camera, LightingPreset},
    },
    renderer::gpu::{
        frame::{
            CHUNK_BUDGET_BYTES, FLOATS_PER_TUPLE, GpuFrameScene, SortedSwitch, classify_material,
        },
        merge_tests::renderer_or_skip,
    },
};

#[test]
fn the_switch_reads_off_the_default_and_ascending_lists() {
    assert_eq!(stage_ends_requested(None), vec![5, 12]);
    assert_eq!(stage_ends_requested(Some("")), vec![5, 12]);
    assert_eq!(stage_ends_requested(Some("0")), [] as [u32; 0]);
    assert_eq!(stage_ends_requested(Some("1")), vec![5, 12]);
    assert_eq!(stage_ends_requested(Some("8,16")), vec![8, 16]);
    assert_eq!(stage_ends_requested(Some("5")), vec![5]);
    assert_eq!(stage_ends_requested(Some(" 5, 12 ")), vec![5, 12]);
    assert_eq!(stage_ends_requested(Some("2,3,4")), vec![2, 3, 4]);
    assert_eq!(stage_ends_requested(Some("8,8")), [] as [u32; 0]);
    assert_eq!(stage_ends_requested(Some("12,5")), [] as [u32; 0]);
    assert_eq!(stage_ends_requested(Some("0,5")), [] as [u32; 0]);
    assert_eq!(stage_ends_requested(Some("2,3,4,5")), [] as [u32; 0]);
    assert_eq!(stage_ends_requested(Some("true")), [] as [u32; 0]);
}

#[test]
fn only_short_positive_ascending_lists_are_valid() {
    assert!(stage_ends_valid(&[]));
    assert!(stage_ends_valid(&[8]));
    assert!(stage_ends_valid(&[1, 2, 3]));
    assert!(!stage_ends_valid(&[0]));
    assert!(!stage_ends_valid(&[5, 3]));
    assert!(!stage_ends_valid(&[5, 5]));
    assert!(!stage_ends_valid(&[1, 2, 3, 4]));
}

#[test]
fn a_plan_chains_the_regions_and_ends_with_a_stage_that_never_parks() {
    let plan = stage_plan(&[8, 16], 32, 1000, usize::MAX).expect("two ends under the cap");
    assert_eq!(plan.records, 750);
    assert!(!plan.scaled);
    let blank = GpuStageParams {
        mode: 0,
        first_bounce: 0,
        end_bounce: 0,
        in_base: 0,
        in_counter: 0,
        in_capacity: 0,
        out_base: 0,
        out_counter: 0,
        out_capacity: 0,
        pad: [0; 3],
    };
    let second_base = u32::try_from(500 * STAGE_WORDS).expect("fits");
    assert_eq!(
        plan.params,
        vec![
            GpuStageParams {
                end_bounce: 8,
                out_capacity: 500,
                ..blank
            },
            GpuStageParams {
                mode: 1,
                first_bounce: 8,
                end_bounce: 16,
                in_capacity: 500,
                out_base: second_base,
                out_counter: 1,
                out_capacity: 250,
                ..blank
            },
            GpuStageParams {
                mode: 1,
                first_bounce: 16,
                end_bounce: STAGE_NEVER_PARKS,
                in_base: second_base,
                in_counter: 1,
                in_capacity: 250,
                ..blank
            },
        ]
    );
}

#[test]
fn ends_at_or_over_the_cap_drop_out_and_small_budgets_scale_or_decline() {
    assert!(stage_plan(&[8, 16], 8, 1000, usize::MAX).is_none());
    assert!(stage_plan(&[], 32, 1000, usize::MAX).is_none());
    assert!(stage_plan(&[8], 32, 0, usize::MAX).is_none());
    assert!(stage_plan(&[8], 32, 1000, 0).is_none());
    let one = stage_plan(&[8, 16], 12, 1000, usize::MAX).expect("the end 8 is under 12");
    assert_eq!(one.params.len(), 2);
    assert_eq!(one.records, 500);
    // Small chunks keep a floor per region.
    let small = stage_plan(&[8, 16], 32, 100, usize::MAX).expect("plan");
    assert_eq!(small.records, 128);
    // 750 wanted, 300 allowed: every region divided by 3.
    let scaled = stage_plan(&[8, 16], 32, 1000, 300).expect("plan");
    assert!(scaled.scaled);
    assert_eq!(scaled.params[0].out_capacity, 166);
    assert_eq!(scaled.params[1].out_capacity, 83);
    assert_eq!(scaled.records, 249);
    // A plan made for a budget fits it, also just under the scaling threshold.
    for tuples in [900, 1000, 1001, 4000] {
        let plan = stage_plan(&[8, 16], 32, tuples, 700).expect("plan");
        assert!(plan.records <= 700, "{tuples}: {}", plan.records);
    }
    assert!(stage_plan(&[8, 16], 32, 1000, 1).is_none());
}

/// The staged kernel against the megakernel on one scene, every stage end set in turn.
///
/// Panics with the numbers. A staged run repeated must be bitwise equal (a ray resumed and
/// a ray left in its thread run the same code on exactly stored state), and it must equal
/// the megakernel up to compiler rounding between two kernels: at most one pixel in twenty
/// beyond 1e-3 relative, totals within 1 %.
fn staged_twin(material_name: &str, test_name: &str) {
    let Some(mut renderer) = renderer_or_skip(test_name) else {
        return;
    };
    // The staged kernel against the megakernel whatever `PLEOCHROMA_SORTED` says: the sorted
    // wavefront would take every chunk ahead of both.
    renderer.set_sorted(SortedSwitch::Off);
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let (width, height, spp) = (32u32, 32u32, 3u32);
    let num_pixels = (width * height) as usize;
    let material = GemMaterial::by_name(material_name).expect("a built-in material");
    let scene = GpuFrameScene {
        camera: &camera,
        width,
        height,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 12,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
    };
    let class = classify_material(&material);
    // A device that cannot run the staged kernel would compare the megakernel with itself:
    // that is a skip, or a failure where the machine must have a capable GPU.
    renderer.set_stage_ends(Some(vec![3]));
    if !crate::renderer::gpu::test_support::able_or_skip(
        test_name,
        renderer.staged_class(class),
        "cannot run the staged kernel",
    ) {
        return;
    }
    let mut render = |ends: Vec<u32>| {
        renderer.set_stage_ends(Some(ends));
        let mut accum = vec![Vec3::ZERO; num_pixels];
        renderer
            .accumulate_via_pipeline(&scene, class, 0, spp, &mut accum, None)
            .expect("the scene is GPU-supported under the studio rig");
        accum
    };
    let plain = render(Vec::new());
    let plain_total: f32 = plain.iter().map(|p| p.y).sum();
    assert!(
        plain_total > 0.0,
        "{material_name}: a black megakernel image"
    );
    // With [1, 2, 3] a ray is handed on three times, and a region that fills up leaves
    // rays in their threads, so both ways to the end of a path are compared.
    for ends in [vec![3], vec![2, 5], vec![1, 2, 3]] {
        let staged = render(ends.clone());
        let again = render(ends.clone());
        let bitwise = staged
            .iter()
            .zip(&again)
            .filter(|(a, b)| {
                a.to_array()
                    .iter()
                    .zip(b.to_array().iter())
                    .any(|(x, y)| x.to_bits() != y.to_bits())
            })
            .count();
        assert_eq!(
            bitwise, 0,
            "{material_name}, ends {ends:?}: two staged runs differ in {bitwise} pixels"
        );
        let beyond = staged
            .iter()
            .zip(&plain)
            .filter(|(a, b)| {
                a.to_array()
                    .iter()
                    .zip(b.to_array().iter())
                    .any(|(x, y)| (x - y).abs() > 1e-3f32.mul_add(x.abs().max(y.abs()), 1e-6))
            })
            .count();
        let total: f32 = staged.iter().map(|p| p.y).sum();
        assert!(
            beyond * 20 <= num_pixels && (total - plain_total).abs() <= 0.01 * plain_total,
            "{material_name}, ends {ends:?}: {beyond} of {num_pixels} pixels beyond rounding, \
             totals {total} vs {plain_total}"
        );
    }
    // Without the staged pipeline the comparisons above set the megakernel against itself.
    assert!(
        renderer.staged.pipelines.contains_key(&class),
        "{material_name}: the staged kernel never ran"
    );
}

/// A staged frame cut into many small chunks equals the same frame in few, bit for bit.
///
/// The chunk size sets how many survivors a region holds, so the two runs park different rays:
/// a ray resumed from its record and a ray left in its thread must end on the same bits. A run
/// repeated with one chunking parks the same rays twice and cannot show that.
#[test]
fn a_staged_frame_in_many_chunks_equals_the_frame_in_few() {
    let name = "a_staged_frame_in_many_chunks_equals_the_frame_in_few";
    let Some(mut renderer) = renderer_or_skip(name) else {
        return;
    };
    renderer.set_sorted(SortedSwitch::Off);
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let (width, height, spp) = (64u32, 64u32, 2u32);
    let num_pixels = (width * height) as usize;
    let material = GemMaterial::by_name("Zircon").expect("a built-in material");
    let scene = GpuFrameScene {
        camera: &camera,
        width,
        height,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 12,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
    };
    let class = classify_material(&material);
    renderer.set_stage_ends(Some(vec![2, 5]));
    if !crate::renderer::gpu::test_support::able_or_skip(
        name,
        renderer.staged_class(class),
        "cannot run the staged kernel",
    ) {
        return;
    }
    let mut render = |budget_bytes: usize| {
        renderer.set_chunk_budget_bytes(budget_bytes);
        let before = renderer.chunks_dispatched();
        let mut accum = vec![Vec3::ZERO; num_pixels];
        renderer
            .accumulate_via_pipeline(&scene, class, 0, spp, &mut accum, None)
            .expect("the scene is GPU-supported under the studio rig");
        (accum, renderer.chunks_dispatched() - before)
    };
    let (whole, whole_chunks) = render(CHUNK_BUDGET_BYTES);
    // 700 tuples a chunk is 350 pixels at 2 spp: a dozen chunks, the last one short, with the
    // boundaries inside rows.
    let (pieces, piece_chunks) = render(700 * FLOATS_PER_TUPLE * size_of::<f32>());
    assert!(
        piece_chunks > whole_chunks,
        "the small budget made {piece_chunks} chunks, the default {whole_chunks}"
    );
    assert!(
        whole.iter().any(|pixel| pixel.y > 0.0),
        "a black staged frame"
    );
    let differing = whole
        .iter()
        .zip(&pieces)
        .filter(|(a, b)| {
            a.to_array()
                .iter()
                .zip(b.to_array().iter())
                .any(|(x, y)| x.to_bits() != y.to_bits())
        })
        .count();
    assert_eq!(
        differing, 0,
        "{differing} of {num_pixels} pixels changed with the chunking"
    );
    assert!(
        renderer.staged.pipelines.contains_key(&class),
        "the staged kernel never ran"
    );
}

/// A survivor region that fills up counts more parking attempts than it holds, and the rays that
/// did not fit finish in their own threads: the frame still equals the megakernel's.
///
/// Most rays of a Diamond frame are still alive after the first bounce, so the single stage end 1
/// parks more than the `tuples / 2` records of region 0. The counter counts attempts, not
/// records stored.
#[test]
fn an_overflowing_survivor_region_is_counted_and_the_frame_still_matches() {
    let name = "an_overflowing_survivor_region_is_counted_and_the_frame_still_matches";
    let Some(mut renderer) = renderer_or_skip(name) else {
        return;
    };
    renderer.set_sorted(SortedSwitch::Off);
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let (width, height, spp) = (32u32, 32u32, 2u32);
    let num_pixels = (width * height) as usize;
    let tuples = num_pixels * spp as usize;
    let material = GemMaterial::by_name("Diamond").expect("a built-in material");
    let scene = GpuFrameScene {
        camera: &camera,
        width,
        height,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 12,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
    };
    let class = classify_material(&material);
    renderer.set_stage_ends(Some(vec![1]));
    if !crate::renderer::gpu::test_support::able_or_skip(
        name,
        renderer.staged_class(class),
        "cannot run the staged kernel",
    ) {
        return;
    }
    let mut render = |ends: Vec<u32>| {
        renderer.set_stage_ends(Some(ends));
        let before = renderer.chunks_dispatched();
        let mut accum = vec![Vec3::ZERO; num_pixels];
        renderer
            .accumulate_via_pipeline(&scene, class, 0, spp, &mut accum, None)
            .expect("the scene is GPU-supported under the studio rig");
        (accum, renderer.chunks_dispatched() - before)
    };
    let (plain, _) = render(Vec::new());
    let (staged, chunks) = render(vec![1]);
    assert_eq!(chunks, 1, "the frame must be one chunk for the counters");
    let capacity = stage_plan(&[1], 12, tuples, usize::MAX)
        .expect("the end 1 is under the cap")
        .params[0]
        .out_capacity as usize;
    let counters = renderer.staged_counters();
    assert!(
        counters[0] as usize > capacity,
        "region 0 holds {capacity} records but only {} parking attempts were counted",
        counters[0]
    );

    let plain_total: f32 = plain.iter().map(|p| p.y).sum();
    let total: f32 = staged.iter().map(|p| p.y).sum();
    let beyond = staged
        .iter()
        .zip(&plain)
        .filter(|(a, b)| {
            a.to_array()
                .iter()
                .zip(b.to_array().iter())
                .any(|(x, y)| (x - y).abs() > 1e-3f32.mul_add(x.abs().max(y.abs()), 1e-6))
        })
        .count();
    assert!(
        plain_total > 0.0
            && beyond * 20 <= num_pixels
            && (total - plain_total).abs() <= 0.01 * plain_total,
        "{beyond} of {num_pixels} pixels beyond rounding, totals {total} vs {plain_total}"
    );
}

/// A frame the staged engine takes compiles no plain megakernel for its class, and a frame
/// no other engine takes compiles it (the fallback arm), so the first frame of a class pays for
/// one megakernel-size pipeline, not two.
#[test]
fn a_frame_compiles_only_the_engine_that_runs_it() {
    let name = "a_frame_compiles_only_the_engine_that_runs_it";
    let Some(mut renderer) = renderer_or_skip(name) else {
        return;
    };
    renderer.set_sorted(SortedSwitch::Off);
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let (width, height, spp) = (16u32, 16u32, 2u32);
    let num_pixels = (width * height) as usize;
    let material = GemMaterial::by_name("Diamond").expect("a built-in material");
    let scene = GpuFrameScene {
        camera: &camera,
        width,
        height,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 8,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
    };
    let class = classify_material(&material);
    renderer.set_stage_ends(Some(vec![3]));
    if !crate::renderer::gpu::test_support::able_or_skip(
        name,
        renderer.staged_class(class),
        "cannot run the staged kernel",
    ) {
        return;
    }
    let mut accum = vec![Vec3::ZERO; num_pixels];
    renderer
        .accumulate_via_pipeline(&scene, class, 0, spp, &mut accum, None)
        .expect("the scene is GPU-supported under the studio rig");
    assert!(
        renderer.staged.pipelines.contains_key(&class),
        "the staged kernel never ran"
    );
    assert!(
        renderer.pipelines_specialised.is_empty(),
        "the staged frame also compiled the plain megakernel"
    );
    // With no stage ends nothing takes the chunk but the plain megakernel, which is then built.
    renderer.set_stage_ends(Some(Vec::new()));
    renderer
        .accumulate_via_pipeline(&scene, class, 0, spp, &mut accum, None)
        .expect("the plain megakernel renders");
    assert!(
        !renderer.pipelines_specialised.is_empty(),
        "the fallback chunk did not build the plain megakernel"
    );
}

/// An out-of-memory error recorded on the chunk that grew the staged buffers declines the
/// frame and retires that engine for the renderer; the next frame runs on the plain megakernel
/// instead of declining again, and the renderer is not poisoned. The same error on a chunk that
/// grew nothing declines the frame and keeps the engine. The error enters at the chunk boundary
/// (`test_oom_at_chunk`), so the growth mark, the reset of `begin_chunk` and the settling in
/// `accumulate_turn` are what decide.
#[test]
fn an_out_of_memory_chunk_retires_the_staged_engine_that_grew_and_only_then() {
    use super::super::{GpuFrameError, failure::GrowingEngine};

    let name = "an_out_of_memory_chunk_retires_the_staged_engine_that_grew_and_only_then";
    let Some(mut renderer) = renderer_or_skip(name) else {
        return;
    };
    let Some(mut probe) = renderer_or_skip(name) else {
        return;
    };
    renderer.set_sorted(SortedSwitch::Off);
    probe.set_sorted(SortedSwitch::Off);
    probe.set_chunk_budget_bytes(100 * FLOATS_PER_TUPLE * size_of::<f32>());
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::by_name("Diamond").expect("a built-in material");
    let scene = GpuFrameScene {
        camera: &camera,
        width: 16,
        height: 16,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 8,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
    };
    let class = classify_material(&material);
    renderer.set_stage_ends(Some(vec![3]));
    if !crate::renderer::gpu::test_support::able_or_skip(
        name,
        renderer.staged_class(class),
        "cannot run the staged kernel",
    ) {
        return;
    }
    probe.set_stage_ends(Some(vec![3]));
    let mut accum = vec![Vec3::ZERO; 256];
    renderer.test_oom_at_chunk = Some(0);
    assert!(
        matches!(
            renderer.accumulate_via_pipeline(&scene, class, 0, 2, &mut accum, None),
            Err(GpuFrameError::Declined(_))
        ),
        "an out-of-memory chunk must decline the frame, not lose the device"
    );
    assert!(
        !renderer.engine_memory.allows(GrowingEngine::Staged),
        "the staged engine is retired"
    );
    assert!(!renderer.poisoned, "a declined frame does not poison");
    assert!(
        accum.iter().all(|pixel| *pixel == Vec3::ZERO),
        "a declined frame leaves accum as it was"
    );
    renderer
        .accumulate_via_pipeline(&scene, class, 0, 2, &mut accum, None)
        .expect("the plain megakernel renders after the retirement");
    // An out-of-memory decline keeps the compiled pipelines (see
    // `a_declined_turn_forgets_its_pipelines_but_an_out_of_memory_decline_does_not`), so the
    // engine shows it did not run by its survivor buffer: retired, it is freed and never grown
    // again.
    assert!(
        renderer.staged.rays.is_none() && renderer.staged.rays_records == 0,
        "the retired staged engine ran again"
    );
    assert!(
        !renderer.pipelines_specialised.is_empty(),
        "the fallback chunk did not build the plain megakernel"
    );
    a_chunk_that_grew_nothing_keeps_the_staged_engine(&mut probe, &scene, class);
}

/// A chunk that grew nothing leaves the engine in use: `probe` renders until the survivor buffer
/// stops growing, then the second chunk of a frame fails.
fn a_chunk_that_grew_nothing_keeps_the_staged_engine(
    probe: &mut super::super::GpuFrameRenderer,
    scene: &GpuFrameScene<'_>,
    class: u32,
) {
    use super::super::{GpuFrameError, failure::GrowingEngine};

    let mut settled = None;
    for _ in 0..8 {
        let mut accum = vec![Vec3::ZERO; 256];
        probe
            .accumulate_via_pipeline(scene, class, 0, 2, &mut accum, None)
            .expect("the multi-chunk frame renders");
        let now = probe.staged.rays_records;
        if Some(now) == settled {
            break;
        }
        settled = Some(now);
    }
    assert!(
        settled.is_some_and(|records| records > 0),
        "the staged buffers were never made"
    );
    assert_eq!(
        Some(probe.staged.rays_records),
        settled,
        "the survivor buffer kept growing"
    );
    probe.test_oom_at_chunk = Some(1);
    let mut accum = vec![Vec3::ZERO; 256];
    assert!(
        matches!(
            probe.accumulate_via_pipeline(scene, class, 0, 2, &mut accum, None),
            Err(GpuFrameError::Declined(_))
        ),
        "an out-of-memory chunk must decline the frame, not lose the device"
    );
    assert!(
        probe.test_oom_at_chunk.is_none(),
        "the frame must have a second chunk, where the seam fires"
    );
    assert!(
        probe.engine_memory.allows(GrowingEngine::Staged),
        "a chunk that grew nothing must not retire the engine"
    );
    assert!(!probe.poisoned);
}

#[test]
fn the_staged_kernel_agrees_with_the_megakernel_on_a_uniaxial_stone() {
    staged_twin(
        "Zircon",
        "the_staged_kernel_agrees_with_the_megakernel_on_a_uniaxial_stone",
    );
}

#[test]
fn the_staged_kernel_agrees_with_the_megakernel_on_an_isotropic_stone() {
    staged_twin(
        "Diamond",
        "the_staged_kernel_agrees_with_the_megakernel_on_an_isotropic_stone",
    );
}
