//! The surface words the frames of the live loop itself carry: what
//! `LiveLoop::trace` hands to a claimed pass, read from the loop, not from a frame the test
//! builds.

use super::{
    state::PassRecord,
    test_support::{Stepped, context, start},
};
use crate::{bridge::render_thread::RenderContext, settings::model::LocalComputeTarget};
use glam::Vec3;
use pleochroma::{
    optics::raytracer::{DEFAULT_POSE, FacetFinish, LightingPreset, surface::FacetSurface},
    renderer::engine::{EngineSpec, RayOptions, RenderEngine},
};
use pleochroma_net::scene::effects::SceneEffects;
use std::sync::{Arc, Mutex};

/// The pixels of the 8 x 8 picture of [`context`].
const PIXELS: usize = 64;

/// What a loop holds after one or more iterations.
struct Report {
    samples: u32,
    sum: Vec<Vec3>,
    passes: Vec<PassRecord>,
    /// The light paths of the instant lighting are built.
    built: bool,
    /// The light-path build refused the stone.
    refused: bool,
}

/// A driver that reports, and takes, what its loop holds after each iteration.
fn looping(ctx: &Arc<Mutex<RenderContext>>) -> Stepped<Report> {
    start(
        ctx,
        |_| {},
        |live| Report {
            samples: live.accum.accum_samples,
            sum: live.accum.accum_buffer.clone(),
            passes: std::mem::take(&mut live.tracer.passes),
            built: live.tracer.reshade_view.is_built(),
            refused: live.tracer.reshade_view.is_refused(),
        },
    )
}

/// Iterates until the full-size picture holds its one sample and, with `cached`, the
/// light-path build has answered. The passes are those of all the iterations.
fn settle(driven: &Stepped<Report>, cached: bool) -> Report {
    let mut passes = Vec::new();
    driven.settle(|mut report: Report| {
        passes.append(&mut report.passes);
        let answered = !cached || report.built || report.refused;
        if report.sum.len() == PIXELS && report.samples == 1 && answered {
            report.passes = std::mem::take(&mut passes);
            Some(report)
        } else {
            None
        }
    })
}

/// The word the design asks for.
fn ground() -> FacetSurface {
    FacetSurface::ground(0.3, 1.0)
}

/// A one-sample 8 x 8 view of `engine` with instant lighting on and no frosted girdle, so the
/// only frosted facets are those a ground word makes.
fn view(engine: RenderEngine) -> Arc<Mutex<RenderContext>> {
    let ctx = context(DEFAULT_POSE.distance, LocalComputeTarget::Cpu);
    {
        let mut held = RenderContext::lock(&ctx);
        held.engine = EngineSpec {
            engine,
            ray: RayOptions {
                aa_taps: 1,
                fire: true,
            },
        };
        held.target_samples = 1;
        held.options.instant_lighting = true;
        held.switches.girdle_frosted = false;
    }
    ctx
}

/// Gives every facet of the design the ground word, or takes all words away, as an edit does.
/// Returns the number of words the design then asks for.
fn set_ground(ctx: &Arc<Mutex<RenderContext>>, on: bool) -> usize {
    let mut held = RenderContext::lock(ctx);
    let count = if on { held.active_planes.len() } else { 0 };
    held.scene_effects = SceneEffects {
        facet_surfaces: vec![ground().packed(); count],
        ..SceneEffects::default()
    };
    held.dirty = true;
    count
}

/// Whether `words` are `count` times the ground word.
fn are_ground(words: &[FacetSurface], count: usize) -> bool {
    words.len() == count && words.iter().all(|word| word.packed() == ground().packed())
}

/// Every pass of `report` carried `count` ground words to the engine and to the instant
/// lighting, and none was re-lit. With no words, no facet is frosted.
fn assert_ray_passes(report: &Report, count: usize) {
    assert!(!report.passes.is_empty(), "the loop traced");
    for pass in &report.passes {
        assert!(are_ground(&pass.frame_words, count), "engine frame words");
        assert!(
            are_ground(&pass.view_words, count),
            "instant-lighting words"
        );
        assert!(
            pass.surface_words
                .iter()
                .copied()
                .all(FacetSurface::is_ideal),
            "the Ray-Traced engine ignores polish"
        );
        let frosted = pass
            .finishes
            .iter()
            .filter(|&&finish| finish == FacetFinish::Frosted)
            .count();
        assert_eq!(frosted, count, "frosted facets of the engine frame");
        assert!(!pass.relit);
    }
}

/// Changes the lighting alone and returns the first pass the loop re-lit.
fn relight(ctx: &Arc<Mutex<RenderContext>>, driven: &Stepped<Report>) -> (PassRecord, Vec<Vec3>) {
    {
        let mut held = RenderContext::lock(ctx);
        held.lighting_preset = if held.lighting_preset == LightingPreset::Daylight {
            LightingPreset::LightTent
        } else {
            LightingPreset::Daylight
        };
        held.dirty = true;
    }
    for _ in 0..16 {
        let report = driven.run();
        if let Some(pass) = report.passes.into_iter().find(|pass| pass.relit) {
            return (pass, report.sum);
        }
    }
    panic!("the lighting change was not re-lit");
}

/// The passes of one live loop carry the ground words while the design
/// asks for them and none after they are removed, and the instant lighting follows: it refuses
/// the frosted stone and builds and re-lights the polished one. Passing an empty slice for the
/// frame's or the view's words in `LiveLoop::trace`, or keeping the previous frame's words,
/// fails here.
#[test]
fn a_ground_word_reaches_the_ray_traced_frame_the_live_loop_builds() {
    let ctx = view(RenderEngine::RayTraced);
    let count = set_ground(&ctx, true);
    assert!(count > 0, "the default design has facets");
    let driven = looping(&ctx);
    let frosted = settle(&driven, true);
    assert_ray_passes(&frosted, count);
    assert!(
        frosted.refused && !frosted.built,
        "a frosted stone is refused"
    );

    assert_eq!(set_ground(&ctx, false), 0);
    let polished = settle(&driven, true);
    assert_ray_passes(&polished, 0);
    assert!(
        polished.built && !polished.refused,
        "the light paths are built"
    );
    assert_ne!(polished.sum, frosted.sum, "the words change the picture");

    // A loop that never saw a word draws the same picture.
    let clean_ctx = view(RenderEngine::RayTraced);
    let clean = settle(&looping(&clean_ctx), true);
    assert_ray_passes(&clean, 0);
    assert_eq!(polished.sum, clean.sum);

    let (pass, relit) = relight(&ctx, &driven);
    assert_eq!(pass.view_words.len(), 0, "re-lit without words");
    assert_ne!(relit, polished.sum, "the new lighting shows");

    // Back on: a new pose, so nothing is re-lit from the polished stone's paths.
    set_ground(&ctx, true);
    let again = settle(&driven, true);
    assert_ray_passes(&again, count);
    assert!(again.refused && !again.built);
}

/// The Path-Traced frames of the live loop trace the ground words in
/// their surface scene and carry them as requested words; removing them clears both.
#[test]
fn a_ground_word_reaches_the_path_traced_frame_of_the_live_loop() {
    let ctx = view(RenderEngine::PathTraced);
    let count = set_ground(&ctx, true);
    let driven = looping(&ctx);
    let ground_report = settle(&driven, false);
    assert!(!ground_report.passes.is_empty(), "the loop traced");
    for pass in &ground_report.passes {
        assert!(are_ground(&pass.frame_words, count));
        assert!(are_ground(&pass.surface_words, count));
    }
    set_ground(&ctx, false);
    let cleared = settle(&driven, false);
    assert!(!cleared.passes.is_empty(), "the loop traced again");
    for pass in &cleared.passes {
        assert_eq!(pass.frame_words.len(), 0);
        assert!(
            pass.surface_words
                .iter()
                .copied()
                .all(FacetSurface::is_ideal)
        );
    }
}
