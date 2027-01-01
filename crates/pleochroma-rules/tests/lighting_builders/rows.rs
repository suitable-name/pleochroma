//! The classified lighting builders of the workspace, outside the main crate.
//!
//! A row names one function and every call site of a needle in it. A change that adds, moves
//! or removes such a call changes its row.

use super::{Class, Row, Step};

/// `preset.studio(..)`.
pub(super) const STUDIO: &str = concat!(".stu", "dio(");
/// `EnvironmentSource::hdr_at(..)`.
pub(super) const HDR_AT: &str = concat!("hdr", "_at(");
/// A raw studio description, built or taken apart.
pub(super) const LITERAL: &str = concat!("EnvironmentSource::Stu", "dio {");
/// The axis of a description, written or read.
pub(super) const AXIS: &str = concat!("sky", "_axis");
/// The turn of a description for a camera.
pub(super) const TURN: &str = concat!("for_", "viewer(");
/// The turn of an assembled scene for its own camera.
pub(super) const TURN_SCENE: &str = concat!("lit_for_", "viewer(");
const ENVIRONMENT_AT: &str = concat!("environment", "_at(");
const ENVIRONMENT: &str = concat!(".environ", "ment()");
/// The worker's description fixed to the stone.
pub(super) const SOURCE: &str = concat!("environment_", "source(");
const STUDIO_ENVIRONMENT: &str = concat!("studio_", "environment(");
const LIGHTING_FOR: &str = concat!("lighting", "_for(");
const BATCH_LIGHTING: &str = concat!("batch_", "lighting(");
const FRAME_ENVIRONMENT: &str = concat!("frame_", "environment(");
const LIGHTING: &str = concat!(".light", "ing()");
/// The worker's description of a traced frame.
pub(super) const ENVIRONMENT_FOR: &str = concat!("environment", "_for(");
const CACHE_LIGHTING: &str = concat!("cache_", "lighting(");
const WITH_AXIS: &str = concat!("with_sky_", "axis(");
const VIEW_ENVIRONMENT: &str = concat!("view_", "environment(");
const OPTICAL_ENVIRONMENT: &str = concat!("optical_", "environment(");
const DIAGNOSTIC_ENVIRONMENT: &str = concat!("diagnostic_", "environment(");

/// Every call the inventory counts. A member's own helper is counted in every member, so a
/// helper that travels to another one is a site without a row.
pub(super) const NEEDLES: [&str; 20] = [
    STUDIO,
    HDR_AT,
    LITERAL,
    AXIS,
    TURN,
    TURN_SCENE,
    ENVIRONMENT_AT,
    ENVIRONMENT,
    SOURCE,
    STUDIO_ENVIRONMENT,
    LIGHTING_FOR,
    BATCH_LIGHTING,
    FRAME_ENVIRONMENT,
    LIGHTING,
    ENVIRONMENT_FOR,
    CACHE_LIGHTING,
    WITH_AXIS,
    VIEW_ENVIRONMENT,
    OPTICAL_ENVIRONMENT,
    DIAGNOSTIC_ENVIRONMENT,
];

const FRAME: &str = "apps/pleochroma-cut/src/bridge/render_thread/worker/frame.rs";
const PASS: &str = "apps/pleochroma-cut/src/bridge/render_thread/worker/pass.rs";
const SNAPSHOT: &str = "apps/pleochroma-cut/src/bridge/export_thread/scene_snapshot.rs";
const CORE: &str = "apps/pleochroma-cut/src/bridge/export_thread/worker/core.rs";
const BATCH: &str = "apps/pleochroma-cut/src/bridge/export_thread/batch.rs";
const PREVIEW: &str = "apps/pleochroma-cut/src/bridge/preview_render.rs";
const POSE: &str = "apps/pleochroma-cut/src/bridge/preview_render/ray.rs";
const TILT: &str = "apps/pleochroma-cut/src/gui/tilt/tilt_hover_preview.rs";
const BENCH: &str = "apps/pleochroma-cut/src/bridge/render_thread/benchmark/session.rs";
const ENGINE: &str = "apps/pleochroma-cut/src/bridge/render_thread/engine.rs";
const DISPATCH: &str = "apps/pleochroma-cut/src/bridge/render_thread/gpu_backend/dispatch.rs";
const WARMUP: &str = "apps/pleochroma-cut/src/bridge/render_thread/gpu_backend/warmup.rs";
const OWNED: &str = "apps/pleochroma-cut/src/bridge/render_thread/gpu_backend/owned_frame.rs";
const TRAY_WORKER: &str = "apps/pleochroma-cut/src/bridge/render_thread/tray_shadow_worker.rs";
const METRICS: &str = "apps/pleochroma-cut/src/bridge/render_thread/metrics_worker.rs";
const FIGURES: &str = "apps/pleochroma-cut/src/bridge/render_thread/metrics_worker/figures.rs";
const OVERLAY_SNAPSHOT: &str = "apps/pleochroma-cut/src/bridge/optical_overlay/snapshot.rs";
const OVERLAY_EXPORT: &str = "apps/pleochroma-cut/src/bridge/optical_overlay/export.rs";
const OVERLAY_WORKER: &str = "apps/pleochroma-cut/src/bridge/optical_overlay/worker.rs";
const HDR_ASSET: &str = "apps/pleochroma-cut/src/bridge/remote/hdr_asset.rs";

const TRAY: &str = "apps/pleochroma-worker/src/assets/tray.rs";
const DECODED: &str = "apps/pleochroma-worker/src/assets/decoded.rs";
const TEST_SCENE: &str = "apps/pleochroma-worker/src/test_support/scene.rs";
const TEST_TRACE: &str = "apps/pleochroma-worker/src/test_support/trace.rs";
const PREPARED: &str = "apps/pleochroma-worker/src/render_core/prepared.rs";
const WHITTED: &str = "apps/pleochroma-worker/src/render_core/whitted.rs";
const CACHE: &str = "apps/pleochroma-worker/src/render_core/live_cache.rs";
const LIVE: &str = "apps/pleochroma-worker/src/render_core/live.rs";
const HYBRID: &str = "apps/pleochroma-worker/src/render_core/hybrid.rs";
const SPLIT: &str = "apps/pleochroma-worker/src/render_core/hybrid/split.rs";
const SAMPLES: &str = "apps/pleochroma-worker/src/render_core/dispatch.rs";
const STREAM: &str = "apps/pleochroma-worker/src/serve/connection/batch/stream_impl.rs";

const WEB_SCENE: &str = "crates/pleochroma-web-core/src/scene/mod.rs";
const WEB_SPEC: &str = "crates/pleochroma-web-core/src/scene/view_spec.rs";
const WEB_ACCESS: &str = "crates/pleochroma-web-core/src/scene/owned_access.rs";
const WEB_SOLVE: &str = "crates/pleochroma-web-core/src/solve/optical.rs";
const WEB_WORKER: &str = "crates/pleochroma-web-core/src/worker/optical.rs";

const PHONE: &str = "crates/pleochroma-mobile-core/src/analysis/inputs.rs";
const OBJECTIVE: &str = "crates/pleochroma-cut-core/src/optimize/objective.rs";
const BENCH_RAYS: &str = "crates/pleochroma-example-support/src/simd_bench_rays.rs";
const CLI_STONE: &str = "apps/pleochroma-cli/src/commands/metrics/stone.rs";
const CLI_REPORT: &str = "apps/pleochroma-cli/src/commands/metrics/light_report.rs";
const CLI_PRECISION: &str = "apps/pleochroma-cli/src/commands/metrics/precision.rs";

const fn step(path: &'static str, function: &'static str, expression: &'static str) -> Step {
    Step {
        path,
        function,
        expression,
    }
}

const fn picture(
    path: &'static str,
    function: &'static str,
    calls: &'static [(&'static str, usize)],
    proof: &'static [Step],
    reason: &'static str,
) -> Row {
    Row {
        path,
        function,
        calls,
        class: Class::Picture(proof),
        reason,
    }
}

const fn fixed(
    path: &'static str,
    function: &'static str,
    calls: &'static [(&'static str, usize)],
    reason: &'static str,
) -> Row {
    Row {
        path,
        function,
        calls,
        class: Class::Fixed,
        reason,
    }
}

/// The turns the pictures end in, each in the function that returns the turned description.
const LIVE_TURN: Step = step(
    FRAME,
    "frame_environment",
    ".with_tray_mirror(f.tray.mirror).for_viewer(camera.forward) }",
);
const EXPORT_TURN: Step = step(
    SNAPSHOT,
    "lighting_for",
    "self.environment_at(cam_yaw).for_viewer(camera.forward) }",
);
const BATCH_TURN: Step = step(
    BATCH,
    "batch_lighting",
    "scene.lighting_for(camera, scene.yaw) }",
);
const PREVIEW_TURN: Step = step(
    PREVIEW,
    "lighting",
    "self.scene.lighting_for(&self.camera, self.scene.yaw) }",
);
const POSE_TURN: Step = step(
    POSE,
    "frame_scene",
    "environment: scene.lighting_for(camera, scene.yaw)",
);
const WORKER_TURN: Step = step(
    TRAY,
    "environment_for",
    "environment_source(scene, hdr_map).with_tray_shadow(tray.shadow)\
     .with_tray_mirror(tray.mirror).for_viewer(camera.forward) }",
);
const CACHE_TURN: Step = step(
    CACHE,
    "cache_lighting",
    "environment_for(scene, hdr_map, TrayRef::default(), camera) }",
);

const DESKTOP_PICTURES: &[Row] = &[
    picture(
        FRAME,
        "frame_environment",
        &[(STUDIO, 1), (HDR_AT, 1), (TURN, 1)],
        &[LIVE_TURN],
        "the live view's frame",
    ),
    picture(
        PASS,
        "trace",
        &[(FRAME_ENVIRONMENT, 1)],
        &[
            step(
                PASS,
                "trace",
                "let environment = frame_environment(f, &camera);",
            ),
            LIVE_TURN,
        ],
        "hands the frame's camera to the live view's builder",
    ),
    picture(
        PASS,
        "record_optical_pass",
        &[(LITERAL, 1), (AXIS, 2)],
        &[
            step(
                PASS,
                "record_optical_pass",
                "let environment = p.backend.environment; \
                 let (studio, light_angles) = match environment { \
                 EnvironmentSource::Studio { preset, backdrop, exposure, light_yaw, light_pitch, .. } \
                 => { (Some((preset, backdrop, exposure)), [light_yaw, light_pitch]) }",
            ),
            step(
                PASS,
                "record_optical_pass",
                "light_angles, studio, axes: \
                 [environment.sky_axis().to_array(), p.ray.environment.sky_axis().to_array()]",
            ),
            step(
                PASS,
                "record_optical_pass",
                "if ctx.scene_generation() != p.inp.scene_generation { return; }",
            ),
            step(PASS, "trace", "let environment = frame_environment(f, &camera);"),
            step(PASS, "trace", "distance: inp.distance, camera: &camera, planes: frame_planes"),
            step(PASS, "trace", "environment, scene_generation: inp.scene_generation, }"),
            step(PASS, "trace", "size: (pv.width, pv.height), camera: &camera, planes: frame_planes"),
            step(PASS, "trace", "material: frame_material, environment, spp: claimed.samples()"),
            step(PASS, "trace", "st, backend: &backend_frame, ray: &ray_view, }"),
            step(FRAME, "backend_frame", "camera: parts.camera, planes: parts.planes"),
            step(FRAME, "backend_frame", "environment: parts.environment, spp: parts.spp"),
            LIVE_TURN,
        ],
        "reads the studio settings and both camera-turned axes used by the completed Ray-Traced pass",
    ),
    picture(
        SNAPSHOT,
        "lighting_for",
        &[(ENVIRONMENT_AT, 1), (TURN, 1)],
        &[EXPORT_TURN],
        "export and render jobs",
    ),
    picture(
        CORE,
        "with_export_ctx_taps",
        &[(LIGHTING_FOR, 1)],
        &[
            step(
                CORE,
                "with_export_ctx_taps",
                "let environment = scene.lighting_for(&camera, cam_yaw);",
            ),
            EXPORT_TURN,
        ],
        "an export frame under its own camera",
    ),
    picture(
        BATCH,
        "batch_lighting",
        &[(LIGHTING_FOR, 1)],
        &[BATCH_TURN, EXPORT_TURN],
        "the CPU batch's description",
    ),
    picture(
        BATCH,
        "render_batch_with_threads",
        &[(BATCH_LIGHTING, 1)],
        &[
            // The last argument of the tracing call: the second bracket closes that call.
            step(
                BATCH,
                "render_batch_with_threads",
                "batch_lighting(scene, camera))",
            ),
            BATCH_TURN,
            EXPORT_TURN,
        ],
        "the CPU batch submits the turned description",
    ),
    picture(
        PREVIEW,
        "lighting",
        &[(LIGHTING_FOR, 1)],
        &[PREVIEW_TURN, EXPORT_TURN],
        "a library preview's picture",
    ),
    picture(
        PREVIEW,
        "with_gpu_scene",
        &[(LIGHTING, 1)],
        &[
            step(
                PREVIEW,
                "with_gpu_scene",
                "let environment = self.lighting();",
            ),
            step(PREVIEW, "with_gpu_scene", "environment, estimator: None"),
            PREVIEW_TURN,
            EXPORT_TURN,
        ],
        "the preview's GPU scene",
    ),
    picture(
        POSE,
        "frame_scene",
        &[(LIGHTING_FOR, 1)],
        &[POSE_TURN, EXPORT_TURN],
        "the pose preview's scene",
    ),
    picture(
        BENCH,
        "frame",
        &[(STUDIO, 1), (TURN, 1)],
        &[
            step(
                BENCH,
                "frame",
                ".with_head_shadow(self.defaults.head_shadow_deg)\
                 .for_viewer(camera.forward); BackendFrame {",
            ),
            step(BENCH, "frame", "environment, spp: samples.0"),
        ],
        "the render bench's frame",
    ),
];

const DESKTOP_FIXED: &[Row] = &[
    fixed(
        FRAME,
        "tray_mirror",
        &[(STUDIO, 1), (HDR_AT, 1)],
        "asks the tray scope; a tray belongs to a light fixed to the stone",
    ),
    fixed(
        SNAPSHOT,
        "environment_at",
        &[(STUDIO, 1), (HDR_AT, 1)],
        "the frozen light fixed to the stone, which `lighting_for` turns",
    ),
    fixed(
        ENGINE,
        "ray_prep_key",
        &[(AXIS, 1)],
        "reads the axis into the preparation's key",
    ),
    fixed(
        ENGINE,
        "ray_prep_key_for",
        &[(AXIS, 4)],
        "the axis bits of the preparation's key",
    ),
    fixed(
        DISPATCH,
        "hash_workload_view",
        &[(LITERAL, 1), (AXIS, 1)],
        "a hash of the path costs, which leaves the axis out",
    ),
    fixed(
        WARMUP,
        "of",
        &[(LITERAL, 1)],
        "asks whether the frame's light is a map; reads nothing of a studio light",
    ),
    fixed(
        OWNED,
        "new",
        &[(STUDIO, 1), (LITERAL, 2), (AXIS, 2)],
        "copies the frame's description, axis included; an unread placeholder for a map",
    ),
    fixed(
        OWNED,
        "as_frame",
        &[(HDR_AT, 1)],
        "hands the copied description out",
    ),
    fixed(
        TRAY_WORKER,
        "build",
        &[(STUDIO, 1)],
        "the Stone Shadow map, of a light fixed to the stone",
    ),
    fixed(
        METRICS,
        "environment",
        &[(STUDIO, 1)],
        "figures of the view card",
    ),
    fixed(
        FIGURES,
        "evaluate",
        &[(ENVIRONMENT, 1)],
        "figures of the view card",
    ),
    fixed(
        OVERLAY_SNAPSHOT,
        "environment",
        &[(STUDIO, 1)],
        "the optical image, which takes the axis from its own camera",
    ),
    fixed(
        OVERLAY_EXPORT,
        "diagnostic_environment",
        &[(STUDIO, 1)],
        "the classes of the optical image",
    ),
    fixed(
        OVERLAY_EXPORT,
        "apply_planned",
        &[(DIAGNOSTIC_ENVIRONMENT, 1)],
        "the classes drawn over an exported picture",
    ),
    fixed(
        TILT,
        "overlay_diagnostics",
        &[(DIAGNOSTIC_ENVIRONMENT, 1)],
        "the classes drawn over the hover preview",
    ),
    fixed(
        OVERLAY_WORKER,
        "trace_passes",
        &[(ENVIRONMENT, 1)],
        "the live optical image",
    ),
    fixed(
        HDR_ASSET,
        "scene_environment",
        &[(ENVIRONMENT, 1)],
        "the name of the map a remote request carries, not a light",
    ),
];

const WORKER_ROWS: &[Row] = &[
    picture(
        TRAY,
        "environment_for",
        &[(SOURCE, 1), (TURN, 1)],
        &[WORKER_TURN],
        "a traced frame's light",
    ),
    fixed(
        TRAY,
        "mirror_for_scene",
        &[(SOURCE, 1)],
        "the Tray Reflection, of a light fixed to the stone",
    ),
    fixed(
        TRAY,
        "shadow_for_scene",
        &[(SOURCE, 1)],
        "the Stone Shadow, of a light fixed to the stone",
    ),
    fixed(
        DECODED,
        "environment_source",
        &[(STUDIO, 1), (HDR_AT, 1)],
        "the description fixed to the stone, which `environment_for` turns",
    ),
    fixed(
        TEST_SCENE,
        "with_sky_axis",
        &[(LITERAL, 1), (AXIS, 2)],
        "test support that ships in the crate: writes a reference's axis",
    ),
    picture(
        TEST_TRACE,
        "trace_samples",
        &[(ENVIRONMENT_FOR, 1)],
        &[
            step(
                TEST_TRACE,
                "trace_samples",
                "environment_for(scene, hdr_map.as_deref(), tray.view(), &camera)",
            ),
            WORKER_TURN,
        ],
        "whole-frame tracing of test support",
    ),
    picture(
        PREPARED,
        "with_cpu_kit",
        &[(ENVIRONMENT_FOR, 1)],
        &[
            step(
                PREPARED,
                "with_cpu_kit",
                "environment_for(scene, hdr_map.as_deref(), tray, &camera)",
            ),
            WORKER_TURN,
        ],
        "a prepared CPU trace",
    ),
    picture(
        WHITTED,
        "prepared",
        &[(ENVIRONMENT_FOR, 1)],
        &[
            step(
                WHITTED,
                "prepared",
                "environment_for(scene, hdr.as_deref(), tray, &camera)",
            ),
            WORKER_TURN,
        ],
        "a Ray-Traced preparation",
    ),
    picture(
        WHITTED,
        "trace_unzeroed",
        &[(ENVIRONMENT_FOR, 1)],
        &[
            step(
                WHITTED,
                "trace_unzeroed",
                "environment_for(scene, hdr.as_deref(), TrayRef { shadow: \
                 prep.shadow.as_ref(), mirror: prep.mirror, }, &prep.camera,)",
            ),
            WORKER_TURN,
        ],
        "a Ray-Traced frame",
    ),
    picture(
        CACHE,
        "cache_lighting",
        &[(ENVIRONMENT_FOR, 1)],
        &[CACHE_TURN, WORKER_TURN],
        "the path cache's light",
    ),
    picture(
        CACHE,
        "trace_live_pass_cached_on",
        &[(CACHE_LIGHTING, 1)],
        &[
            step(
                CACHE,
                "trace_live_pass_cached_on",
                "cache_lighting(scene, hdr_map.as_deref(), &camera)",
            ),
            CACHE_TURN,
            WORKER_TURN,
        ],
        "a cached live pass",
    ),
    picture(
        CACHE,
        "trace",
        &[(CACHE_LIGHTING, 1)],
        &[
            step(
                CACHE,
                "trace",
                "cache_lighting(scene, hdr_map.as_deref(), &camera)",
            ),
            CACHE_TURN,
            WORKER_TURN,
        ],
        "the cached pass's GPU scene",
    ),
    picture(
        LIVE,
        "trace_live_pass_cpu_with",
        &[(ENVIRONMENT_FOR, 1)],
        &[
            step(
                LIVE,
                "trace_live_pass_cpu_with",
                "environment_for(scene, hdr_map.as_deref(), tray, &camera)",
            ),
            WORKER_TURN,
        ],
        "a live pass on the CPU",
    ),
    picture(
        LIVE,
        "trace_live_pass_on",
        &[(ENVIRONMENT_FOR, 1)],
        &[
            step(
                LIVE,
                "trace_live_pass_on",
                "environment_for(scene, hdr_map.as_deref(), tray, &camera)",
            ),
            WORKER_TURN,
        ],
        "a live pass on the card",
    ),
    picture(
        HYBRID,
        "calibrate_with",
        &[(ENVIRONMENT_FOR, 1)],
        &[
            step(
                HYBRID,
                "calibrate_with",
                "environment_for(scene, hdr_map.as_deref(), tray, &camera)",
            ),
            WORKER_TURN,
        ],
        "the split's probe traces the frame's light",
    ),
    picture(
        SPLIT,
        "hybrid_trace_into",
        &[(ENVIRONMENT_FOR, 1)],
        &[
            step(
                SPLIT,
                "hybrid_trace_into",
                "environment_for(scene, hdr_map.as_deref(), tray, &camera)",
            ),
            WORKER_TURN,
        ],
        "a split sub-batch",
    ),
    picture(
        SAMPLES,
        "trace_samples_with_gpu_prepared",
        &[(ENVIRONMENT_FOR, 1)],
        &[
            step(
                SAMPLES,
                "trace_samples_with_gpu_prepared",
                "environment_for(scene, hdr_map.as_deref(), tray, &camera)",
            ),
            WORKER_TURN,
        ],
        "a whole-frame request",
    ),
    picture(
        STREAM,
        "gpu_picture",
        &[(ENVIRONMENT_FOR, 1)],
        &[
            step(
                STREAM,
                "gpu_picture",
                "environment_for(scene, None, job.tray.view(), camera)",
            ),
            WORKER_TURN,
        ],
        "a batch item on the card's stream",
    ),
];

const SHARED_ROWS: &[Row] = &[
    picture(
        WEB_SCENE,
        "build",
        &[(STUDIO_ENVIRONMENT, 1), (TURN, 1)],
        &[step(
            WEB_SCENE,
            "build",
            "OwnedEnvironment::Studio(spec.lighting.studio_environment()\
             .for_viewer(camera.forward),)",
        )],
        "the web and phone scene, turned as it is built",
    ),
    fixed(
        WEB_SPEC,
        "studio_environment",
        &[(STUDIO, 1)],
        "the settings' light over the table, which `OwnedScene::build` turns",
    ),
    fixed(
        WEB_ACCESS,
        "frame_scene",
        &[(HDR_AT, 1)],
        "hands the stored description out",
    ),
    fixed(
        WEB_ACCESS,
        "optical_environment",
        &[(STUDIO, 1)],
        "builds the optical image's description",
    ),
    fixed(
        WEB_WORKER,
        "optical_tile",
        &[(OPTICAL_ENVIRONMENT, 1)],
        "an optical tile, which takes the axis from its own camera",
    ),
    fixed(
        WEB_SOLVE,
        "job_environment",
        &[(STUDIO, 1)],
        "figures of a metrics or tilt job",
    ),
    fixed(PHONE, "new", &[(STUDIO, 1)], "a key of figures"),
    fixed(
        OBJECTIVE,
        "trace_tone_pose",
        &[(STUDIO, 1)],
        "the optimizer's table-up tone",
    ),
    fixed(
        BENCH_RAYS,
        "tracer_checksum",
        &[(STUDIO, 1)],
        "the fixed ray set of `simd_bench`",
    ),
    fixed(
        CLI_STONE,
        "view_environment",
        &[(STUDIO, 1)],
        "the command line's figures under `--lighting`",
    ),
    fixed(
        CLI_REPORT,
        "measure",
        &[(VIEW_ENVIRONMENT, 1)],
        "figures of the light report",
    ),
    fixed(
        CLI_PRECISION,
        "lights",
        &[(VIEW_ENVIRONMENT, 1)],
        "figures of the precision comparison",
    ),
];

/// The whole inventory.
pub(super) fn all() -> Vec<Row> {
    [DESKTOP_PICTURES, DESKTOP_FIXED, WORKER_ROWS, SHARED_ROWS].concat()
}
