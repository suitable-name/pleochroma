//! The Ray-Traced notice at the desktop's own front end: the view switch of
//! the window and the live loop, read where the loop pushes the note line to the UI.

use super::{
    pass::CAMERA_REFUSAL,
    state::LiveLoop,
    test_support::{RecordingUi, Shown, Stepped, context, live_loop, start},
};
use crate::{
    bridge::{
        render_thread::{
            RenderContext, context::snapshot_frame_inputs, display_thread::DisplayHandle,
        },
        solve_note::SOLVE_NOTE,
    },
    gui::render::render_visibility::apply_view,
    settings::model::{Backdrop, LocalComputeTarget},
};
use pleochroma::{
    optics::{
        inclusions::spec::InclusionSpec,
        raytracer::{
            DEFAULT_POSE, FieldSolveFailures, LightingPreset, environment::tray_shadow::TrayShadowOff,
        },
    },
    renderer::{engine::RenderEngine, env_map::EnvironmentMap},
};
use pleochroma_net::scene::effects::SceneEffects;
use std::{
    sync::{Arc, Mutex, mpsc::channel},
    time::Instant,
};

/// The view modes of the window: Path-Traced and Ray-Traced.
const PATH_VIEW: i32 = 1;
const RAY_VIEW: i32 = 4;

/// What Ray-Traced leaves out of a silky sapphire.
const NOTICE: &str =
    "Ray-Traced leaves out inclusions and double refraction. Path-Traced shows them.";

/// The note pushes up to the finished picture of the view: a note is pushed once, not on
/// every pass.
fn noted(ctx: &Arc<Mutex<RenderContext>>, driven: &Stepped<(u32, usize)>) -> Vec<String> {
    let target = RenderContext::lock(ctx).engine.target_samples(1);
    driven.settle(|report| (report == (target, 64)).then_some(()));
    driven.notes()
}

/// Picks the material of the view, with or without silk, as an edit does.
fn pick(ctx: &Arc<Mutex<RenderContext>>, material: &str, silk: bool) {
    let mut held = RenderContext::lock(ctx);
    held.material_name = material.to_owned();
    held.scene_effects = SceneEffects {
        inclusions: silk.then(|| InclusionSpec {
            preset: "Fine Silk".to_owned(),
            density: 0.35,
            turn_deg: None,
            sheen: None,
            color: None,
        }),
        ..SceneEffects::default()
    };
    held.dirty = true;
}

/// Switches the window's view, through the code the window's view switch runs.
fn switch(ctx: &Arc<Mutex<RenderContext>>, view_mode: i32) {
    apply_view(&mut RenderContext::lock(ctx), view_mode, true);
}

/// The note line of the live view says once what Ray-Traced leaves out
/// of a silky sapphire, drops it on the switch to Path-Traced and for a clear stone, and keeps
/// the unrelated note (the stone shadow under an HDR map) throughout. Removing the loop's
/// `approximation_note` call or the view switch's engine change fails here, and so does a note
/// that survives the switch.
#[test]
fn the_view_switch_shows_and_clears_the_ray_traced_notice() {
    let ctx = context(DEFAULT_POSE.distance, LocalComputeTarget::Cpu);
    {
        let mut held = RenderContext::lock(&ctx);
        held.target_samples = 1;
        held.switches.stone_shadow = true;
        held.env_map = Some(Arc::new(EnvironmentMap::uniform(4, 2, [0.7, 0.5, 0.3])));
    }
    let other = TrayShadowOff::Hdr.message();
    let with_notice = format!("{NOTICE} {other}");
    pick(&ctx, "Sapphire", true);
    switch(&ctx, RAY_VIEW);
    let driven = start(
        &ctx,
        |_| {},
        |live| (live.accum.accum_samples, live.accum.accum_buffer.len()),
    );
    assert_eq!(noted(&ctx, &driven), std::slice::from_ref(&with_notice));

    switch(&ctx, PATH_VIEW);
    assert_eq!(noted(&ctx, &driven), [other.to_owned()], "no stale notice");

    switch(&ctx, RAY_VIEW);
    assert_eq!(noted(&ctx, &driven), [with_notice]);

    pick(&ctx, "Spinel", false);
    assert_eq!(noted(&ctx, &driven), [other.to_owned()], "a clear stone");
}

/// A frame without a material takes the note of the stone before it away, once.
#[test]
fn the_note_of_the_last_stone_goes_with_its_material() {
    let ctx = context(DEFAULT_POSE.distance, LocalComputeTarget::Cpu);
    pick(&ctx, "Sapphire", true);
    switch(&ctx, RAY_VIEW);
    let (pushes, shown) = channel();
    let mut live = live_loop(&ctx, RecordingUi(pushes));
    let notes = || -> Vec<String> {
        shown
            .try_iter()
            .filter_map(|push| match push {
                Shown::Note(note) => Some(note),
                _ => None,
            })
            .collect()
    };

    let f = live.frame(snapshot_frame_inputs(&ctx), Instant::now());
    let material = live.scene.material(&f.inp);
    live.publish_notes(&f, material.as_deref());
    assert_eq!(live.reports.approx_note.as_deref(), Some(NOTICE));
    assert_eq!(notes(), [NOTICE]);

    pick(&ctx, "Spinel", false);
    let g = live.frame(snapshot_frame_inputs(&ctx), Instant::now());
    live.publish_notes(&g, None);
    assert_eq!(live.reports.approx_note, None);
    assert_eq!(live.reports.approx_key, Some((g.inp.scene_generation, true)));
    assert_eq!(notes(), [""]);

    live.publish_notes(&g, None);
    assert_eq!(notes(), [] as [String; 0]);
}

/// What one case sets in the scene before its loop is built.
type Setting = fn(&mut RenderContext);

/// What one case changes in the loop, given the scene generation of its frame.
type Change = fn(&mut LiveLoop, u64);

/// The last refusal and the last note that one frame of a new loop publishes, "" without a
/// push.
fn published(setting: Setting, change: Change) -> (String, String) {
    let ctx = context(DEFAULT_POSE.distance, LocalComputeTarget::Cpu);
    setting(&mut RenderContext::lock(&ctx));
    let (pushes, shown) = channel();
    let mut live = live_loop(&ctx, RecordingUi(pushes));
    let frame = live.frame(snapshot_frame_inputs(&ctx), Instant::now());
    change(&mut live, frame.inp.scene_generation);
    live.publish_notes(&frame, None);
    let (mut refusal, mut note) = (String::new(), String::new());
    for push in shown.try_iter() {
        match push {
            Shown::Refusal(text) => refusal = text,
            Shown::Note(text) => note = text,
            _ => {}
        }
    }
    (refusal, note)
}

/// A scene lit by an HDR map.
fn hdr(held: &mut RenderContext) {
    held.env_map = Some(Arc::new(EnvironmentMap::uniform(4, 2, [0.7, 0.5, 0.3])));
}

fn unknown_material(held: &mut RenderContext) {
    held.material_unresolved = Some("Unknown material.".to_owned());
}

fn refused_display(live: &mut LiveLoop, _: u64) {
    live.display = DisplayHandle::refused(&std::io::Error::other("no more threads"));
}

fn stopped_pass(live: &mut LiveLoop, generation: u64) {
    live.tracer.retreat.refuse(generation, CAMERA_REFUSAL);
}

fn refused_display_and_stopped_pass(live: &mut LiveLoop, generation: u64) {
    refused_display(live, generation);
    stopped_pass(live, generation);
}

/// Every source named at `publish_notes` reaches the note line. What Ray-Traced leaves out is
/// covered by the view switch test above.
#[test]
fn each_reason_reaches_its_line() {
    let note = |setting: Setting, change: Change| published(setting, change).1;
    let unchanged: Change = |_, _| {};

    assert_eq!(note(|_| {}, unchanged), "", "nothing set");
    let shadow: Setting = |held| {
        held.switches.stone_shadow = true;
        hdr(held);
    };
    assert_eq!(note(shadow, unchanged), TrayShadowOff::Hdr.message());
    let reflection: Setting = |held| {
        hdr(held);
        held.tray_reflection = 0.5;
    };
    assert_eq!(
        note(reflection, unchanged),
        "Tray reflection needs a studio light with a backdrop."
    );
    let cache: Setting = |held| {
        held.engine.engine = RenderEngine::RayTraced;
        held.lighting_preset = LightingPreset::LightTent;
        held.backdrop = Backdrop::White;
        held.tray_reflection = 0.5;
        held.options.path_cache_viewport = true;
    };
    assert_eq!(
        note(cache, unchanged),
        "Path cache off: the tray reflection needs paths the cache does not keep."
    );
    let lost: Change = |live, _| {
        let mut failures = FieldSolveFailures::NONE;
        failures.record(0);
        live.accum.solve_report.record(0, failures);
    };
    assert_eq!(note(|_| {}, lost), format!("{SOLVE_NOTE}."));

    each_refusal_reaches_its_line_in_order();
}

/// Every source named at `publish_refusal` reaches the refusal line, in the order named there.
fn each_refusal_reaches_its_line_in_order() {
    let refusal = |setting: Setting, change: Change| published(setting, change).0;
    let unchanged: Change = |_, _| {};

    assert_eq!(refusal(|_| {}, unchanged), "", "nothing set");
    assert_eq!(refusal(unknown_material, unchanged), "Unknown material.");
    let display = refusal(|_| {}, refused_display);
    assert!(
        display.contains("The live view cannot be drawn") && display.contains("no more threads"),
        "{display}"
    );
    assert_eq!(refusal(|_| {}, stopped_pass), CAMERA_REFUSAL);
    let other_scene: Change = |live, generation| stopped_pass(live, generation + 1);
    assert_eq!(refusal(|_| {}, other_scene), "", "a pass of another scene");
    assert_eq!(
        refusal(unknown_material, refused_display_and_stopped_pass),
        "Unknown material."
    );
    assert_eq!(refusal(|_| {}, refused_display_and_stopped_pass), display);
}
