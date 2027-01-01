//! The mechanism of the estimator dispatch: which buffers it reads back, and which pipeline class
//! it compiles.

use crate::{
    optics::{
        raytracer::{
            BACKDROP_GREY, EnvironmentSource, LightingPreset,
            environment::environment_white_balance, illuminant_temperature_k,
        },
        tables::OpticsTables,
    },
    renderer::{
        buffers::{GpuGemMaterial, GpuTransportParams, transport_env_mode},
        gpu::{
            frame,
            test_support::{able_or_skip, context_or_skip},
            tool_check::image_check_tools,
        },
    },
};

use super::{
    DispatchKey, MaterialForDispatch, SceneBuffersForDispatch, TransportDispatch,
    TransportPipelines, all_polished_finishes, camera_params_for, dispatch_class,
    dispatch_transport, dispatch_transport_for_class, dispatch_transport_repeated,
    image_comparison_concave::{concave_comparison_params, concave_environment},
    image_comparison_specialisation::{
        SpecialisationImages, compare_dispatch_images, environment_frame_params,
    },
    image_comparison_tables::{SAMPLES, SIDE, TableArm, run_image_comparison_optics_tables},
    round_brilliant_planes, test_camera, tier3_material,
};

fn params(pixels: u32) -> GpuTransportParams {
    let wb = environment_white_balance(LightingPreset::Daylight.studio(1.0, 0.0, 0.0));
    GpuTransportParams::new(
        pixels,
        10,
        0,
        transport_env_mode::STUDIO_RIG,
        0.0,
        crate::renderer::buffers::StudioLight::new(
            illuminant_temperature_k(LightingPreset::Daylight),
            1.0,
            1.0,
            0.0,
            0.0,
        ),
        wb.to_array(),
    )
}

/// A dispatch whose params clear the debug bit reads back only the `xyz` buffer (3 floats a
/// tuple), and one that keeps the bit reads the four per-channel buffers too (8 values a tuple).
/// Counted by the lengths of the returned vectors: a read of an unused buffer would fill them.
#[test]
fn a_dispatch_reads_the_debug_buffers_only_when_asked() {
    let Some(ctx) = context_or_skip("a_dispatch_reads_the_debug_buffers_only_when_asked") else {
        return;
    };
    let (width, height, samples) = (4u32, 4u32, 2u32);
    let tuples = (width * height * samples) as usize;
    let planes = round_brilliant_planes();
    let material = GpuGemMaterial::encode(&tier3_material());
    let finishes = all_polished_finishes(planes.len());
    let camera = camera_params_for(&test_camera(), width, height, samples);
    let mut pipelines = TransportPipelines::new(&ctx);
    let mut run = |params: &GpuTransportParams| {
        dispatch_transport(
            &mut pipelines,
            &camera,
            params,
            &material,
            &planes,
            &finishes,
            tuples,
        )
        .expect("the debug-buffer dispatch ran")
    };

    let quiet = run(&params(width * height).with_debug_buffers_disabled());
    assert_eq!(quiet.xyz.len(), tuples * 3);
    assert!(quiet.radiance.is_empty() && quiet.lambdas.is_empty());
    assert!(quiet.path_pdf.is_empty() && quiet.compat.is_empty());

    let loud = run(&params(width * height));
    assert_eq!(loud.xyz.len(), tuples * 3);
    for len in [
        loud.radiance.len(),
        loud.lambdas.len(),
        loud.path_pdf.len(),
        loud.compat.len(),
    ] {
        assert_eq!(len, tuples * 8);
    }
}

/// A dispatch that does not write the debug buffers reserves
/// none of their room (147 MB at 48 x 48 x 500 tuples before); one that does reserves 8 values a
/// tuple for each of the four.
#[test]
fn the_debug_vectors_reserve_room_only_when_the_kernel_writes_them() {
    let tuples = 48 * 48 * 500;
    let off = TransportDispatch::with_capacity(tuples, false).expect("the xyz room is reserved");
    assert!(off.xyz.capacity() >= tuples * 3);
    assert_eq!(off.radiance.capacity(), 0);
    assert_eq!(off.lambdas.capacity(), 0);
    assert_eq!(off.path_pdf.capacity(), 0);
    assert_eq!(off.compat.capacity(), 0);
    let on = TransportDispatch::with_capacity(tuples, true).expect("the debug room is reserved");
    assert!(on.radiance.capacity() >= tuples * 8);
    assert!(on.lambdas.capacity() >= tuples * 8);
    assert!(on.path_pdf.capacity() >= tuples * 8);
    assert!(on.compat.capacity() >= tuples * 8);
}

/// The class a dispatch compiles is the kind bits, the material's feature bits, the tray
/// bits of the scene and the optics-table bit exactly when the dispatch asks for the tables.
#[test]
fn the_dispatch_class_is_kind_features_tray_and_table_bits_only() {
    let material = GpuGemMaterial::encode(&tier3_material());
    let plain = SceneBuffersForDispatch {
        planes: &[],
        facet_finishes: &[],
        hdr_env: None,
        tray_shadow: None,
        tray_mirror: None,
    };
    let generic = MaterialForDispatch {
        encoded: &material,
        class: frame::material_class::GENERIC,
    };
    let base = dispatch_class(generic, &plain, OpticsTables::Off);
    assert_eq!(
        base,
        (frame::material_class::GENERIC & frame::material_class::KIND_MASK)
            | frame::material_class::feature_bits(&material)
    );
    assert_eq!(base & frame::material_class::OPTICS_TABLES, 0);
    assert_eq!(
        dispatch_class(generic, &plain, OpticsTables::On),
        base | frame::material_class::OPTICS_TABLES
    );
    let isotropic = MaterialForDispatch {
        class: 1,
        ..generic
    };
    assert_eq!(
        dispatch_class(isotropic, &plain, OpticsTables::Off) & frame::material_class::KIND_MASK,
        1
    );
}

/// The parameters a production chunk of `environment` with `tool_count` tools carries: 64 pixels
/// from pixel 0 at sample 500, ten bounces, built by `build_chunk_params`.
fn production_params(environment: EnvironmentSource<'_>, tool_count: u32) -> GpuTransportParams {
    let camera = crate::optics::raytracer::Camera::new(0.35, 0.28, 5.0, 18.0)
        .expect("a fixed pose is a valid camera");
    let planes = round_brilliant_planes();
    let material = tier3_material();
    let scene = frame::GpuFrameScene {
        camera: &camera,
        width: 8,
        height: 8,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 10,
        environment,
    };
    let white_balance = environment_white_balance(environment);
    let (env_mode, temp_k, spot_mult, exposure, light_yaw, light_pitch, use_d65, model, backdrop) =
        frame::environment_params(environment);
    let state = frame::ChunkFrameState {
        scene,
        packed_len: planes.len(),
        tool_count,
        pipeline_class: 1,
        sample_offset: 500,
        spp: 1,
        env_mode,
        temp_k,
        spot_mult,
        exposure,
        light_yaw,
        light_pitch,
        white_balance,
        use_d65,
        studio_model: model,
        backdrop,
        estimator: crate::optics::raytracer::Estimator::Branching,
        ideal_surface: false,
    };
    frame::build_chunk_params(&state, 0, 64)
}

/// The whole uniform of a comparison builder is the production chunk's.
fn assert_same_uniform(check: &GpuTransportParams, production: &GpuTransportParams, case: &str) {
    assert_eq!(
        bytemuck::bytes_of(check),
        bytemuck::bytes_of(production),
        "{case}: a Tier 3 comparison must carry every field a production chunk carries"
    );
}

/// The studio builder carries a backdrop and a surface-glare scale. Fails
/// when the comparison's builder drops either (the uniform then differs from the chunk's).
#[test]
fn tier3_params_are_the_frame_builders() {
    let studio = LightingPreset::Daylight.studio(1.0, 0.4, 0.35);
    let environment = studio.with_backdrop(0.4).with_surface_glare(0.6);
    let check = environment_frame_params(environment, 64, 10, 500);
    assert_eq!(check.env_mode, transport_env_mode::STUDIO_RIG);
    assert_eq!(check.backdrop.to_bits(), 0.4f32.to_bits());
    assert_eq!(check.surface_glare.to_bits(), 0.6f32.to_bits());
    assert_eq!(check.tool_count(), 0);
    assert_same_uniform(&check, &production_params(environment, 0), "studio");
    let defaults = environment_frame_params(studio, 64, 10, 500);
    assert_ne!(
        bytemuck::bytes_of(&defaults),
        bytemuck::bytes_of(&check),
        "the fixture's backdrop and glare are not the defaults"
    );
}

/// The light tent with a 30 degree head shadow. The cone's cosines are
/// cos 32 and cos 28 degrees. Fails when the comparison path zeroes the head shadow.
#[test]
fn tier3_tent_params_carry_the_head_shadow() {
    let tent = LightingPreset::LightTent.studio(1.0, 0.4, 0.35);
    let environment = tent.with_backdrop(BACKDROP_GREY).with_head_shadow(30.0);
    let check = environment_frame_params(environment, 64, 10, 500);
    assert!((check.head_shadow_outer_cos - 0.848_048_1).abs() < 1e-6);
    assert!((check.head_shadow_inner_cos - 0.882_947_6).abs() < 1e-6);
    let production = production_params(environment, 0);
    assert_same_uniform(&check, &production, "light tent");
    let zeroed = environment_frame_params(environment.with_head_shadow(0.0), 64, 10, 500);
    assert_ne!(
        bytemuck::bytes_of(&zeroed),
        bytemuck::bytes_of(&production),
        "a comparison without the head shadow is detected"
    );
}

/// The concave comparison's builder with one tool. Fails when the
/// comparison path zeroes the tool count.
#[test]
fn tier3_concave_params_carry_the_tool_count() {
    let environment = concave_environment(LightingPreset::Daylight, 1.0, 0.4, 0.35);
    let tools = &image_check_tools()[..1];
    let count = u32::try_from(tools.len()).expect("one tool");
    let check = concave_comparison_params(environment, count, 64, 10, 500);
    assert_eq!(check.tool_count(), 1);
    assert_eq!(check.backdrop.to_bits(), BACKDROP_GREY.to_bits());
    let production = production_params(environment, 1);
    assert_same_uniform(&check, &production, "concave");
    let zeroed = concave_comparison_params(environment, 0, 64, 10, 500);
    assert_ne!(
        bytemuck::bytes_of(&zeroed),
        bytemuck::bytes_of(&production),
        "a comparison without the tool is detected"
    );
}

/// Every submitted piece of `arm` ran `expected`.
fn assert_submitted(arm: &TableArm, expected: DispatchKey, case: &str) {
    assert!(!arm.submitted.is_empty(), "{case}: nothing was submitted");
    for key in &arm.submitted {
        assert_eq!(*key, expected, "{case}");
    }
}

/// Each optics-table choice runs its own class and binding and agrees with
/// the CPU reference traced with the same choice, on X, Y and Z; a bias both GPU arms share
/// passes the GPU-against-GPU rule and fails both CPU comparisons. Fails when the table dispatch
/// runs the closed-form class, binds no table words, returns no result on a capable device, or
/// when either arm is biased.
#[test]
fn each_optics_table_choice_matches_its_own_cpu_reference() {
    let name = "each_optics_table_choice_matches_its_own_cpu_reference";
    let Some(ctx) = context_or_skip(name) else {
        return;
    };
    let can_bind = frame::tables_supported_by(&ctx.device);
    if !able_or_skip(name, can_bind, "cannot bind the optics table buffer") {
        return;
    }
    let comparison = run_image_comparison_optics_tables(&ctx)
        .expect("the optics-table comparison ran")
        .expect("a device that binds the table buffer runs the table variant");

    let off_class = comparison.off.submitted.first().expect("a dispatch").class;
    assert_eq!(
        off_class & frame::material_class::KIND_MASK,
        frame::material_class::UNIAXIAL
    );
    assert_eq!(off_class & frame::material_class::OPTICS_TABLES, 0);
    let off_key = DispatchKey {
        class: off_class,
        table_words: false,
    };
    assert_submitted(&comparison.off, off_key, "tables off");
    let on_key = DispatchKey {
        class: off_class | frame::material_class::OPTICS_TABLES,
        table_words: true,
    };
    assert_submitted(&comparison.on, on_key, "tables on");

    let arms = [("off", &comparison.off), ("on", &comparison.on)];
    for (choice, arm) in arms {
        for result in arm.verdicts(&arm.gpu_xyz) {
            assert!(result.passed(), "tables {choice}: {result:?}");
        }
    }

    let biased = |arm: &TableArm| -> Vec<f32> { arm.gpu_xyz.iter().map(|v| v * 1.25).collect() };
    let shared = SpecialisationImages {
        width: SIDE,
        height: SIDE,
        samples_per_pixel: SAMPLES,
        generic_xyz: biased(&comparison.off),
        specialised_xyz: biased(&comparison.on),
    };
    assert!(
        compare_dispatch_images(&shared, 1).passed(),
        "control: the two biased GPU images still agree with each other"
    );
    for (choice, arm) in arms {
        let [_, luminance, _] = arm.verdicts(&biased(arm));
        assert!(!luminance.passed(), "tables {choice}: {luminance:?}");
    }
}

/// A check compiles each pipeline class once. Three generic dispatches of one material
/// compile one pipeline, a dispatch of another class a second, repeated runs none more; the
/// first and third generic dispatch return the same bits.
#[test]
fn a_check_compiles_each_class_once() {
    let Some(ctx) = context_or_skip("a_check_compiles_each_class_once") else {
        return;
    };
    let (width, height, samples) = (4u32, 4u32, 2u32);
    let tuples = (width * height * samples) as usize;
    let planes = round_brilliant_planes();
    let material = GpuGemMaterial::encode(&tier3_material());
    let finishes = all_polished_finishes(planes.len());
    let camera = camera_params_for(&test_camera(), width, height, samples);
    let params = params(width * height).with_debug_buffers_disabled();
    let mut pipelines = TransportPipelines::new(&ctx);
    assert_eq!(pipelines.compiles(), 0);

    let generic = |pipelines: &mut TransportPipelines<'_>| {
        dispatch_transport(
            pipelines, &camera, &params, &material, &planes, &finishes, tuples,
        )
        .expect("a generic dispatch ran")
    };
    let first = generic(&mut pipelines);
    let _second = generic(&mut pipelines);
    let third = generic(&mut pipelines);
    assert_eq!(
        pipelines.compiles(),
        1,
        "three generic dispatches, one pipeline"
    );

    let _isotropic = dispatch_transport_for_class(
        &mut pipelines,
        &camera,
        &params,
        MaterialForDispatch {
            encoded: &material,
            class: frame::material_class::ISOTROPIC,
        },
        SceneBuffersForDispatch {
            planes: &planes,
            facet_finishes: &finishes,
            hdr_env: None,
            tray_shadow: None,
            tray_mirror: None,
        },
        tuples,
    )
    .expect("the isotropic-class dispatch ran");
    assert_eq!(pipelines.compiles(), 2, "a new class compiles one more");

    let _repeats = dispatch_transport_repeated::<2>(
        &mut pipelines,
        &camera,
        &params,
        &material,
        &planes,
        &finishes,
        tuples,
    )
    .expect("the repeated generic dispatches ran");
    assert_eq!(
        pipelines.compiles(),
        2,
        "repeated runs reuse the generic pipeline"
    );

    assert!(
        first
            .xyz
            .iter()
            .zip(&third.xyz)
            .all(|(a, b)| a.to_bits() == b.to_bits()),
        "the reused pipeline gives the same bits"
    );
    assert_eq!(first.xyz.len(), tuples * 3);
}
