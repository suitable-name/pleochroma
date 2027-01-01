//! The protocol's round trips and the pinned wire bytes. The solve messages (optimize, retarget,
//! metrics, tilt, body color) and the pinned material and effects records are in the child
//! module `solve_and_material_wire`; the exhaustive wire-index table is in `variant_index`.

mod figure_wire;
mod solve_and_material_wire;
mod unavailable_swing;
mod variant_index;

use super::*;
use crate::{
    scene::{CameraSpec, FinishSpec, LightingSpec, MaterialSpec, planes_to_data},
    solve::{
        AngleChangeData, BlockData, MaterialSelectionData, MeasurementData, MetricsParams,
        MetricsResultData, OptimizeParams, OptimizeResultData, RetargetModeData, RetargetParams,
        RetargetResultData, RetargetRowData, RiskData, ScoredUnder, SolveOutcome, SolvedTierData,
        StrategyData, TierWarning, TiltAxisData, TiltParams, TiltResultData, TiltToWindowStateData,
    },
};
use pleochroma::{
    geometry::cuts::StandardGemCuts, observation::ObservationReason,
    optics::raytracer::LightingPreset, render_setup::Backdrop,
};

fn round_trip_to(message: &ToWorker) {
    let bytes = encode_to_worker(message).expect("encodes");
    assert_eq!(&decode_to_worker(&bytes).expect("decodes"), message);
}

fn round_trip_from(message: &FromWorker) {
    let bytes = encode_from_worker(message).expect("encodes");
    assert_eq!(&decode_from_worker(&bytes).expect("decodes"), message);
}

/// One wire pixel with every field set to a value that survives the round trip.
fn wire_pixel() -> OpticalPixelData {
    OpticalPixelData {
        hits: 4,
        classes: [1, 2, 0, 1],
        fire_sum_deg: 0.25,
        fire_qualified: 2,
        fire_rejected: 1,
        centre: RayDetailData {
            entry_facet: Some(3),
            exit_facet: Some(7),
            bounces: 5,
            reason: ExtinctionReasonData::BounceBudget,
        },
        mixed_facets: true,
        scint_swing: 0.5,
        scint_poses: 5,
        energy_brilliance: 2.0,
        energy_glare: 0.5,
    }
}

/// The wire form of a 2 x 2 image carrying `wire_pixel` in every pixel and as its total.
fn wire_image() -> OpticalImageData {
    let pixel = wire_pixel();
    OpticalImageData {
        width: 2,
        height: 2,
        samples: 4,
        fire_computed: true,
        scint_computed: true,
        energy_computed: true,
        origin: [0, 12],
        pixels: vec![pixel; 4],
        total: pixel,
    }
}

fn wire_stack() -> PatternStack {
    PatternStack {
        grid: 2,
        region: vec![1, 2, 0, 3],
        poses: vec![pleochroma::color::metrics::PatternPose {
            cells: vec![
                pleochroma::color::metrics::PatternCell {
                    state: pleochroma::color::metrics::CellState::Miss,
                    zone: [0.0; 3],
                    exit: None,
                    path: None,
                },
                pleochroma::color::metrics::PatternCell {
                    state: pleochroma::color::metrics::CellState::Lit,
                    zone: [0.0, 1.0, 0.0],
                    exit: Some([0.0, 0.5, 0.0]),
                    path: Some(0),
                },
                pleochroma::color::metrics::PatternCell {
                    state: pleochroma::color::metrics::CellState::Lost,
                    zone: [0.0; 3],
                    exit: None,
                    path: None,
                },
                pleochroma::color::metrics::PatternCell {
                    state: pleochroma::color::metrics::CellState::Miss,
                    zone: [0.0; 3],
                    exit: None,
                    path: None,
                },
            ],
        }],
    }
}

/// The optical diagnostics messages cross the page/Worker boundary both ways, including a
/// 2 x 2 image and a pattern stack with its layer flags and center figures.
#[test]
fn optical_messages_round_trip() {
    round_trip_to(&ToWorker::OpticalTile {
        serial: 12,
        camera: [0.6, 0.35, 4.2, 0.1, -0.2, 0.3],
        projection: [48, 36],
        tile: [0, 12, 48, 12],
        samples: 4,
        want_fire: true,
        want_scintillation: true,
    });
    round_trip_to(&ToWorker::PatternStack { serial: 13 });

    let image = wire_image();
    let answer = FromWorker::OpticalTile {
        serial: 12,
        image: image.clone(),
    };
    round_trip_from(&answer);
    let bytes = encode_from_worker(&answer).expect("encodes");
    let FromWorker::OpticalTile {
        serial,
        image: decoded,
    } = decode_from_worker(&bytes).expect("decodes")
    else {
        panic!("an optical tile answer");
    };
    assert_eq!(serial, 12);
    assert_eq!(decoded, image);
    assert_eq!(decoded.pixels.len(), 4, "a 2 x 2 image");
    // The mirror and the native image convert into each other without a change.
    let native = pleochroma::color::metrics::OpticalImage::from(&image);
    assert_eq!(native.width, 2);
    assert_eq!(native.height, 2);
    assert_eq!(native.pixels[3].classes, [1, 2, 0, 1]);
    assert_eq!(
        native.pixels[3].centre.reason,
        pleochroma::color::metrics::ExtinctionReason::BounceBudget
    );
    assert_eq!(native.total.fire_sum_deg.to_bits(), 0.25_f32.to_bits());
    assert_eq!(OpticalImageData::from(&native), image);

    round_trip_from(&FromWorker::OpticalFailed {
        serial: 12,
        error: "cancelled".to_string(),
    });
    round_trip_from(&FromWorker::PatternStack {
        serial: 13,
        flags: vec![1, 2, 0, 3],
        stack: wire_stack(),
        half_extent: 1.5,
        half_cell_shift: false,
        center: pleochroma::color::metrics::RegionFigures::default(),
    });
}

#[test]
fn every_page_to_worker_message_round_trips() {
    let spec = SceneSpec {
        planes: planes_to_data(&StandardGemCuts::standard_round_brilliant()),
        finishes: FinishSpec::PerFacet(vec![true, false]),
        material: MaterialSpec {
            custom_materials: vec![pleochroma::optics::materials::GemMaterial::new_custom(
                "Garnet 1.74",
                1.74,
                0.024,
                0.0,
                [0.1, 0.0, 0.2],
            )],
            ..MaterialSpec::catalogue("Sapphire")
        },
        camera: CameraSpec {
            yaw: 0.6,
            pitch: 0.35,
            distance: 4.2,
        },
        lighting: LightingSpec::new(
            LightingPreset::LightTent,
            1.0,
            0.4,
            0.35,
            Backdrop::Grey,
            16.0,
        ),
        max_bounces: 12,
        width: 640,
        height: 480,
        hdr_id: Some(3),
    };
    for message in [
        ToWorker::Init {
            protocol_version: PROTOCOL_VERSION,
            role: WorkerRole::Render,
            worker_index: 2,
        },
        ToWorker::SetScene { scene_id: 9, spec },
        ToWorker::HdrMap {
            id: 3,
            bytes: vec![1, 2, 3, 255],
        },
        ToWorker::ClearHdr,
        ToWorker::TraceChunk {
            scene_id: 9,
            first_pixel: 1,
            stride: 4,
            sample_offset: 17,
            spp: 8,
        },
        ToWorker::Solve {
            job_id: 5,
            design_toml: "[design]".to_string(),
            request: SolveRequest::Solve,
        },
        ToWorker::Cancel { job_id: 5 },
        ToWorker::WatchCancel {
            job_id: 5,
            url: "blob:https://example.org/1-2".to_string(),
        },
        ToWorker::Picture {
            scene_id: 9,
            sample_count: 64,
            sums: vec![[1.0, 2.5, -0.0]],
            kind: PictureKind::Png {
                color_space: 1,
                denoise: true,
            },
        },
        ToWorker::GpuCompile {
            class: 1,
            kernels: vec!["ew_extend".to_string(), "ew_surface".to_string()],
            soft_ms: 5000,
            hard_ms: 20000,
        },
        ToWorker::TraceFullPass {
            scene_id: 9,
            pass_id: 3,
            sample_offset: 17,
            spp: 8,
        },
        ToWorker::OpticalTile {
            serial: 12,
            camera: [0.6, 0.35, 4.2, 0.0, 0.0, 0.0],
            projection: [48, 36],
            tile: [0, 12, 48, 12],
            samples: 4,
            want_fire: true,
            want_scintillation: false,
        },
        ToWorker::PatternStack { serial: 13 },
    ] {
        round_trip_to(&message);
    }
}

/// One of each page-bound message that is not a GPU event.
fn render_and_solve_messages() -> Vec<FromWorker> {
    let mut messages = render_messages();
    messages.extend(solve_and_view_messages());
    messages
}

/// One of each page-bound message of the render path.
fn render_messages() -> Vec<FromWorker> {
    vec![
        FromWorker::Loaded {
            protocol_version: PROTOCOL_VERSION,
        },
        FromWorker::Ready {
            role: WorkerRole::Solve,
            worker_index: 0,
        },
        FromWorker::ChunkResult {
            scene_id: 9,
            first_pixel: 1,
            stride: 4,
            sample_offset: 17,
            spp: 8,
            sums: vec![[0.5, -0.0, f32::MAX]],
            elapsed_ms: 187.25,
        },
        FromWorker::ChunkResultIncomplete {
            scene_id: 9,
            first_pixel: 1,
            stride: 4,
            sample_offset: 17,
            spp: 8,
            sums: vec![[0.5, -0.0, f32::MAX]],
            elapsed_ms: 187.25,
            pixels_failed: 1,
            solves_failed: 3,
        },
        FromWorker::ChunkDropped {
            scene_id: 9,
            first_pixel: 1,
            sample_offset: 17,
        },
        FromWorker::SceneError {
            scene_id: 9,
            message: "no".to_string(),
        },
        FromWorker::HdrLoaded {
            id: 3,
            width: 64,
            height: 32,
        },
        FromWorker::HdrError {
            id: 3,
            message: "bad".to_string(),
        },
        FromWorker::Picture {
            scene_id: 9,
            sample_count: 64,
            kind: PictureKind::DenoisedLive,
            bytes: vec![0, 1, 2, 255],
            elapsed_ms: 812.5,
        },
        FromWorker::PictureFailed {
            scene_id: 9,
            kind: PictureKind::DenoisedLive,
            message: "no scene".to_string(),
        },
        FromWorker::ChunkAborted {
            scene_id: 9,
            first_pixel: 1,
            sample_offset: 17,
        },
    ]
}

/// One of each page-bound message of the solve Worker and the diagnostic views.
fn solve_and_view_messages() -> Vec<FromWorker> {
    vec![
        FromWorker::Progress {
            job_id: 5,
            message: "half".to_string(),
            fraction: Some(0.5),
        },
        FromWorker::SolveResult {
            job_id: 5,
            response: Box::new(SolveResponse::Solved(SolveOutcome {
                solved: Some(vec![SolvedTierData {
                    mast: 1.25,
                    strategy: StrategyData::JointGroup,
                    detail: "vertex".to_string(),
                }]),
                error: None,
                status_text: "Closed".to_string(),
                status_is_problem: false,
                warnings: vec![TierWarning {
                    tier_index: 3,
                    text: "small".to_string(),
                }],
                planes: Vec::new(),
                too_many_planes: false,
                tier_count: 1,
            })),
            elapsed_ms: 3.5,
        },
        FromWorker::Error {
            message: "oops".to_string(),
        },
        FromWorker::OpticalTile {
            serial: 12,
            image: wire_image(),
        },
        FromWorker::OpticalFailed {
            serial: 12,
            error: "no scene".to_string(),
        },
        FromWorker::PatternStack {
            serial: 13,
            flags: vec![1, 2, 0, 3],
            stack: wire_stack(),
            half_extent: 1.5,
            half_cell_shift: false,
            center: pleochroma::color::metrics::RegionFigures::default(),
        },
    ]
}

/// One of each page-bound GPU event.
fn gpu_messages() -> Vec<FromWorker> {
    vec![
        FromWorker::GpuAdapter {
            vendor: "NVIDIA".to_string(),
            architecture: "Ada".to_string(),
            device: "RTX 4090".to_string(),
            description: "GeForce".to_string(),
            backend: "Vulkan".to_string(),
            max_storage_buffers_per_stage: 8,
            max_storage_binding: 134_217_728,
            max_buffer: 268_435_456,
        },
        FromWorker::GpuUnavailable {
            reason: "no adapter".to_string(),
        },
        FromWorker::GpuCompiled {
            kernel: "ew_extend".to_string(),
            class: 1,
            ms: 124.5,
        },
        FromWorker::GpuCompileFailed {
            kernel: "ew_surface".to_string(),
            class: 1,
            reason: "syntax error".to_string(),
            ms: 12.0,
        },
        FromWorker::FullPassResult {
            scene_id: 9,
            pass_id: 3,
            sample_offset: 17,
            spp: 8,
            sums: vec![[0.5, -0.0, f32::MAX]],
            elapsed_ms: 25.5,
        },
        FromWorker::FullPassResultIncomplete {
            scene_id: 9,
            pass_id: 3,
            sample_offset: 17,
            spp: 8,
            sums: vec![[0.5, -0.0, f32::MAX]],
            elapsed_ms: 25.5,
            pixels_failed: 1,
            solves_failed: 3,
        },
        FromWorker::GpuLost {
            reason: "device reset".to_string(),
        },
    ]
}

#[test]
fn every_worker_to_page_message_round_trips() {
    for message in render_and_solve_messages()
        .into_iter()
        .chain(gpu_messages())
    {
        round_trip_from(&message);
    }
}

/// Space-separated upper-case hex, the form the pinned bytes below are written in.
fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// The bytes of one page-to-Worker message of each kind, pinned.
///
/// postcard writes an enum as its variant index, integers as LEB128 varints, floats as
/// little-endian IEEE-754, a string or `Vec` as a varint length and then its items, and a
/// fixed array without a length. A Worker script cached from another build reads the same
/// bytes differently, which is what [`PROTOCOL_VERSION`] guards: any change here is a
/// protocol change, so it must bump that constant and update these bytes.
#[test]
fn wire_format_is_pinned_to_worker() {
    assert_eq!(
        PROTOCOL_VERSION, 35,
        "the bytes below were pinned for version 35"
    );

    // TraceChunk = variant 4; scene id 300 = varint AC 02.
    let trace = ToWorker::TraceChunk {
        scene_id: 300,
        first_pixel: 1,
        stride: 4,
        sample_offset: 17,
        spp: 8,
    };
    assert_eq!(
        hex(&encode_to_worker(&trace).expect("encodes")),
        "04 AC 02 01 04 11 08"
    );
    // WatchCancel = variant 8; "blob:x" is 6 bytes.
    let watch = ToWorker::WatchCancel {
        job_id: 5,
        url: "blob:x".to_string(),
    };
    assert_eq!(
        hex(&encode_to_worker(&watch).expect("encodes")),
        "08 05 06 62 6C 6F 62 3A 78"
    );
    // Init = variant 0, then version 35 (0x23), role Render = 0, worker index 2.
    let init = ToWorker::Init {
        protocol_version: PROTOCOL_VERSION,
        role: WorkerRole::Render,
        worker_index: 2,
    };
    assert_eq!(
        hex(&encode_to_worker(&init).expect("encodes")),
        "00 23 00 02"
    );
    // Init with role Gpu = 2, worker index 0.
    let init_gpu = ToWorker::Init {
        protocol_version: PROTOCOL_VERSION,
        role: WorkerRole::Gpu,
        worker_index: 0,
    };
    assert_eq!(
        hex(&encode_to_worker(&init_gpu).expect("encodes")),
        "00 23 02 00"
    );
    // GpuCompile = variant 9.
    let gpu_compile = ToWorker::GpuCompile {
        class: 1,
        kernels: vec!["a".to_string()],
        soft_ms: 10,
        hard_ms: 20,
    };
    assert_eq!(
        hex(&encode_to_worker(&gpu_compile).expect("encodes")),
        "09 01 01 01 61 0A 14"
    );
    // TraceFullPass = variant 10.
    let trace_full = ToWorker::TraceFullPass {
        scene_id: 9,
        pass_id: 2,
        sample_offset: 17,
        spp: 8,
    };
    assert_eq!(
        hex(&encode_to_worker(&trace_full).expect("encodes")),
        "0A 09 02 11 08"
    );
    // OpticalTile = variant 14; serial 12 (0C); camera [0.5, 0.25, 2.0, 0, 0, 0] as little-endian
    // f32s; projection [2, 1]; tile [0, 0, 2, 1]; samples 1; neither optional channel.
    let optical_tile = ToWorker::OpticalTile {
        serial: 12,
        camera: [0.5, 0.25, 2.0, 0.0, 0.0, 0.0],
        projection: [2, 1],
        tile: [0, 0, 2, 1],
        samples: 1,
        want_fire: false,
        want_scintillation: false,
    };
    assert_eq!(
        hex(&encode_to_worker(&optical_tile).expect("encodes")),
        "0E 0C 00 00 00 3F 00 00 80 3E 00 00 00 40 00 00 00 00 00 00 00 00 00 00 00 00 \
         02 01 00 00 02 01 01 00 00"
    );
    // PatternStack = variant 15; serial 13 (0D).
    let pattern_stack = ToWorker::PatternStack { serial: 13 };
    assert_eq!(
        hex(&encode_to_worker(&pattern_stack).expect("encodes")),
        "0F 0D"
    );
}

/// The bytes of an incomplete full pass, pinned: the plain result's, then the two counts.
#[test]
fn an_incomplete_full_pass_is_pinned() {
    // FullPassResultIncomplete = variant 23 (17); 1 pixel, 3 solves.
    let incomplete = FromWorker::FullPassResultIncomplete {
        scene_id: 9,
        pass_id: 2,
        sample_offset: 17,
        spp: 8,
        sums: vec![[0.5, 1.0, 2.0]],
        elapsed_ms: 1.0,
        pixels_failed: 1,
        solves_failed: 3,
    };
    assert_eq!(
        hex(&encode_from_worker(&incomplete).expect("encodes")),
        "17 09 02 11 08 01 00 00 00 3F 00 00 80 3F 00 00 00 40 00 00 00 00 00 00 F0 3F 01 03"
    );
}

/// The bytes of one Worker-to-page message of each kind, pinned (see
/// [`wire_format_is_pinned_to_worker`]).
#[test]
fn wire_format_is_pinned_from_worker() {
    assert_eq!(
        PROTOCOL_VERSION, 35,
        "the bytes below were pinned for version 35"
    );

    // ChunkResult = variant 2; one [0.5, 1.0, 2.0] sum; 187.25 ms = 0x4067680000000000.
    let result = FromWorker::ChunkResult {
        scene_id: 9,
        first_pixel: 1,
        stride: 4,
        sample_offset: 17,
        spp: 8,
        sums: vec![[0.5, 1.0, 2.0]],
        elapsed_ms: 187.25,
    };
    assert_eq!(
        hex(&encode_from_worker(&result).expect("encodes")),
        "02 09 01 04 11 08 01 00 00 00 3F 00 00 80 3F 00 00 00 40 00 00 00 00 00 68 67 40"
    );
    // ChunkAborted = variant 12.
    let aborted = FromWorker::ChunkAborted {
        scene_id: 9,
        first_pixel: 1,
        sample_offset: 17,
    };
    assert_eq!(
        hex(&encode_from_worker(&aborted).expect("encodes")),
        "0C 09 01 11"
    );
    // GpuAdapter = variant 13.
    let gpu_adapter = FromWorker::GpuAdapter {
        vendor: "v".to_string(),
        architecture: "a".to_string(),
        device: "d".to_string(),
        description: String::new(),
        backend: "b".to_string(),
        max_storage_buffers_per_stage: 8,
        max_storage_binding: 16,
        max_buffer: 32,
    };
    assert_eq!(
        hex(&encode_from_worker(&gpu_adapter).expect("encodes")),
        "0D 01 76 01 61 01 64 00 01 62 08 10 20"
    );
    // GpuUnavailable = variant 14.
    let gpu_unavail = FromWorker::GpuUnavailable {
        reason: "no".to_string(),
    };
    assert_eq!(
        hex(&encode_from_worker(&gpu_unavail).expect("encodes")),
        "0E 02 6E 6F"
    );
    // GpuCompiled = variant 15.
    let gpu_compiled = FromWorker::GpuCompiled {
        kernel: "k".to_string(),
        class: 1,
        ms: 1.0,
    };
    assert_eq!(
        hex(&encode_from_worker(&gpu_compiled).expect("encodes")),
        "0F 01 6B 01 00 00 00 00 00 00 F0 3F"
    );
    // GpuCompileFailed = variant 16.
    let gpu_failed = FromWorker::GpuCompileFailed {
        kernel: "k".to_string(),
        class: 1,
        reason: "fail".to_string(),
        ms: 1.0,
    };
    assert_eq!(
        hex(&encode_from_worker(&gpu_failed).expect("encodes")),
        "10 01 6B 01 04 66 61 69 6C 00 00 00 00 00 00 F0 3F"
    );
    // FullPassResult = variant 17.
    let full_pass_result = FromWorker::FullPassResult {
        scene_id: 9,
        pass_id: 2,
        sample_offset: 17,
        spp: 8,
        sums: vec![[0.5, 1.0, 2.0]],
        elapsed_ms: 1.0,
    };
    assert_eq!(
        hex(&encode_from_worker(&full_pass_result).expect("encodes")),
        "11 09 02 11 08 01 00 00 00 3F 00 00 80 3F 00 00 00 40 00 00 00 00 00 00 F0 3F"
    );
    // GpuLost = variant 18.
    let gpu_lost = FromWorker::GpuLost {
        reason: "lost".to_string(),
    };
    assert_eq!(
        hex(&encode_from_worker(&gpu_lost).expect("encodes")),
        "12 04 6C 6F 73 74"
    );
    // OpticalFailed = variant 20; serial 12 (0C); "no" is 2 bytes.
    let optical_failed = FromWorker::OpticalFailed {
        serial: 12,
        error: "no".to_string(),
    };
    assert_eq!(
        hex(&encode_from_worker(&optical_failed).expect("encodes")),
        "14 0C 02 6E 6F"
    );
    // Loaded = variant 0, then the version 35 (0x23): the one Worker-to-page message that
    // carries the version, so a bump changes this byte too.
    let loaded = FromWorker::Loaded {
        protocol_version: PROTOCOL_VERSION,
    };
    assert_eq!(hex(&encode_from_worker(&loaded).expect("encodes")), "00 23");
}

/// `LightingSpec` pinned: preset index and backdrop index as zigzag varints, then the
/// three `f32`s, `head_shadow_deg` (16.0 = `00 00 80 41`), `surface_glare` (the default 1.0 =
/// `00 00 80 3F`), `hdr_yaw_deg` (the default 0.0 = `00 00 00 00`) and `hdr_follows_camera`
/// (off = `00`). The first preset of
/// the combo (the light tent) is index 0.
#[test]
fn lighting_spec_wire_format_is_pinned() {
    let spec = LightingSpec::new(
        LightingPreset::LightTent,
        1.0,
        0.5,
        0.25,
        Backdrop::Grey,
        16.0,
    );
    assert_eq!(
        hex(&postcard::to_allocvec(&spec).expect("encodes")),
        "00 00 00 80 3F 00 00 00 3F 00 00 80 3E 02 00 00 80 41 00 00 80 3F 00 00 00 00 00"
    );
    // A dialled-in 0.5 (`00 00 00 3F`) replaces only the glare field.
    assert_eq!(
        hex(&postcard::to_allocvec(&spec.with_surface_glare(0.5)).expect("encodes")),
        "00 00 00 80 3F 00 00 00 3F 00 00 80 3E 02 00 00 80 41 00 00 00 3F 00 00 00 00 00"
    );
}

/// A turned `LightingSpec` pinned and round-tripped: 90 degrees is `00 00 B4 42`, following the
/// camera is the final `01`, and the decoded spec equals the one written.
#[test]
fn a_turned_lighting_spec_round_trips_and_is_pinned() {
    let spec = LightingSpec::new(
        LightingPreset::LightTent,
        1.0,
        0.5,
        0.25,
        Backdrop::Grey,
        16.0,
    )
    .with_hdr_turn(90.0, true);
    let bytes = postcard::to_allocvec(&spec).expect("encodes");
    assert_eq!(
        hex(&bytes),
        "00 00 00 80 3F 00 00 00 3F 00 00 80 3E 02 00 00 80 41 00 00 80 3F 00 00 B4 42 01"
    );
    let back: LightingSpec = postcard::from_bytes(&bytes).expect("decodes");
    assert_eq!(back, spec);
    assert_eq!(back.hdr_yaw_deg.to_bits(), 90.0_f32.to_bits());
    assert!(back.hdr_follows_camera);
}

/// A self-describing format reads a missing `crown_follows_pavilion` as `true`, the default:
/// the crown follows the pavilion. The postcard wire has no defaults, so the field is a
/// [`PROTOCOL_VERSION`] change instead.
#[test]
fn a_retarget_message_without_the_crown_follow_field_reads_it_as_true() {
    let params = RetargetParams {
        target: MaterialSelectionData::default(),
        crown_fraction: 0.25,
        scale_crown_by_ratio: false,
        crown_follows_pavilion: false,
        mode: RetargetModeData::Shift,
        optimize: OptimizeParams::default(),
    };
    let mut json = serde_json::to_value(&params).expect("serialises");
    let object = json.as_object_mut().expect("a struct is an object");
    assert_eq!(
        object.remove("crown_follows_pavilion"),
        Some(serde_json::Value::Bool(false))
    );
    let old: RetargetParams = serde_json::from_value(json).expect("an old message still reads");
    assert!(old.crown_follows_pavilion);
    assert!((old.crown_fraction - 0.25).abs() < 1e-12);
}
