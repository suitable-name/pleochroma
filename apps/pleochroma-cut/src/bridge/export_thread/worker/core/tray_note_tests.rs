//! What an export says about its tray: only a graphics card that is the reason is named.

use super::*;
use crate::bridge::render_thread::RenderContext;
use pleochroma::render_setup::TrayMirrorOff;

/// The default stone on a lit backdrop with a Tray Reflection of 4 %.
fn mirrored_scene() -> SceneSnapshot {
    let mut scene = SceneSnapshot::capture(&Mutex::new(RenderContext::default()))
        .expect("Diamond resolves");
    scene.backdrop = 0.5;
    scene.env_map = None;
    scene.set_tray_options(false, 0.04);
    scene
}

/// Every message of an 8 x 8 picture of one sample, rendered on this computer with CPU + GPU
/// chosen and no card.
fn messages_of(scene: &SceneSnapshot) -> Vec<ExportProgress> {
    let mut seen = Vec::new();
    let outcome = render_accumulation(
        RenderSetup {
            scene,
            pose: (0.3, 0.2),
            params: ExportParams {
                engine: scene.engine,
                width: 8,
                height: 8,
                samples_per_pixel: 1,
                max_bounces: scene.max_bounces,
            },
            gpu: &GpuBackend::disabled(),
            local_compute: LocalComputeTarget::CpuGpu,
        },
        ComputeTarget::LocalOnly,
        None,
        &mut AccumulationCarry::default(),
        &AtomicBool::new(false),
        |message| seen.push(message),
    );
    assert!(matches!(outcome, AccumulationOutcome::Completed(_)));
    seen
}

/// The note the context of an 8 x 8 render of `scene` starts with, or why there is no context.
fn context_note(scene: &SceneSnapshot, cancel: &AtomicBool) -> Result<Option<String>, String> {
    with_export_ctx(
        CtxBase {
            scene,
            pose: (0.3, 0.2),
            size: (8, 8),
            gpu: &GpuBackend::disabled(),
            ray_gpu: None,
            cancel,
        },
        |ctx| ctx.map(|ctx| ctx.take_cache_note().map(ProgressNote::into_text)),
    )
}

#[test]
fn the_tray_sentences_stand_in_their_order_before_a_waiting_note() {
    use super::decline_notice_tests::with_cached_ctx;

    with_cached_ctx(false, &[], |ctx, _| {
        let taken = || ctx.take_cache_note().map(ProgressNote::into_text);
        ctx.queue_cache_note("The path cache is off.");
        queue_tray_declines(
            ctx,
            &[
                GpuRouteDecline::StoneShadow,
                GpuRouteDecline::TrayReflection,
            ],
        );
        assert_eq!(
            taken().as_deref(),
            Some(
                "Stone shadow is traced on the CPU on this graphics card. Tray reflection is \
                 traced on the CPU on this graphics card. The path cache is off."
            )
        );
        queue_tray_declines(ctx, &[GpuRouteDecline::TrayReflection]);
        assert_eq!(
            taken().as_deref(),
            Some("Tray reflection is traced on the CPU on this graphics card.")
        );
        ctx.queue_cache_note("The path cache is off.");
        queue_tray_declines(ctx, &[]);
        assert_eq!(taken().as_deref(), Some("The path cache is off."));
    });
}

#[test]
fn a_backend_without_a_device_gives_no_reason_about_a_graphics_card() {
    let scene = mirrored_scene();
    with_export_ctx(
        CtxBase {
            scene: &scene,
            pose: (0.3, 0.2),
            size: (8, 8),
            gpu: &GpuBackend::disabled(),
            ray_gpu: None,
            cancel: &AtomicBool::new(false),
        },
        |ctx| {
            let ctx = ctx.expect("the context builds");
            assert!(ctx.gpu_scene.environment.tray_mirror().is_some());
            assert!(!ctx.gpu.supports_tray_mirror());
            assert_eq!(ctx.tray_declines, Vec::<GpuRouteDecline>::new());
        },
    );
}

#[test]
fn both_refusals_of_the_tray_stay_in_one_note() {
    let go = AtomicBool::new(false);

    let mut as_lit = mirrored_scene();
    as_lit.set_tray_options(true, 0.04);
    as_lit.backdrop = 0.0;
    let both = ProgressNote::new(TrayShadowOff::AsLit.message())
        .then(ProgressNote::new(TrayMirrorOff::NeedsStudioBackdrop.message()));
    assert_eq!(context_note(&as_lit, &go), Ok(Some(both.into_text())));

    let mut shadowed = mirrored_scene();
    shadowed.set_tray_options(true, 0.04);
    assert_eq!(
        context_note(&shadowed, &AtomicBool::new(true)),
        Err(TrayShadowOff::Cancelled.message().to_owned())
    );

    assert_eq!(context_note(&mirrored_scene(), &go), Ok(None));
}

#[test]
fn the_tray_note_needs_a_device_and_a_scene_the_device_would_take() {
    let shadow = Some(GpuRouteDecline::StoneShadow);
    let mirror = Some(GpuRouteDecline::TrayReflection);
    let both = vec![
        GpuRouteDecline::StoneShadow,
        GpuRouteDecline::TrayReflection,
    ];
    for (has_device, routes_otherwise, declines, told) in [
        (false, false, [shadow, mirror], Vec::new()),
        (false, true, [shadow, mirror], Vec::new()),
        (true, false, [shadow, mirror], Vec::new()),
        (true, true, [shadow, mirror], both),
        (
            true,
            true,
            [None, mirror],
            vec![GpuRouteDecline::TrayReflection],
        ),
        (true, true, [None, None], Vec::new()),
    ] {
        assert_eq!(
            told_tray_declines(has_device, routes_otherwise, declines),
            told,
            "{has_device} {routes_otherwise} {declines:?}"
        );
    }
}

#[test]
fn an_export_without_a_graphics_card_names_none() {
    let notes: Vec<String> = messages_of(&mirrored_scene())
        .into_iter()
        .filter_map(ExportProgress::into_note)
        .collect();
    assert_eq!(notes, Vec::<String>::new());
}

#[test]
fn a_picture_without_a_stone_shadow_sends_no_shadow_message() {
    let seen = messages_of(&mirrored_scene());
    let shadows = seen
        .iter()
        .filter(|message| matches!(message, ExportProgress::Shadow { .. }))
        .count();
    assert_eq!(shadows, 0);
    let Some(ExportProgress::Tracing(tick)) = seen.last() else {
        panic!("the last message is the last samples");
    };
    assert_eq!((tick.samples_done, tick.samples_total), (1, 1));
}
