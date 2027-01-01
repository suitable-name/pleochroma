//! The pattern rating of the live session: starting, delivering and showing it.

use super::{
    PatternRunRequest, Surface, SurfaceHandle, handle, push_strip, strip_of, with_live_on,
    with_session,
};
use crate::gui::{
    background::{Lost, run_in_background},
    editor::compare::{metrics::run_pattern, render::Pixels},
};
use pleochroma_editor::compare_view::strip::{MAP_SIZE, PatternOutcome, RatedSide};
use slint::Image;

/// "Rate the Pattern": starts the rating of `surface`'s live session on a worker thread again
/// (the first rating starts by itself, [`start_shown_runs`]). Does nothing unless both sides were
/// measured and no rating is going or finished.
pub(in crate::gui::editor::compare) fn start_pattern(surface: Surface) {
    let started = with_live_on(surface, |live| {
        let id = live.id;
        let ready = live.ready.as_mut()?;
        let request = ready.metrics.begin_pattern(&ready.session)?;
        Some((id, request, strip_of(&ready.metrics)))
    });
    let Some((handle, Some((id, request, strip)))) = started else {
        return;
    };
    handle.with_model(|model| push_strip(&model, &strip));
    spawn_pattern_run(id, request);
}

/// Spawns the thread of session `id`'s rating `request`, already begun in its metrics. Its end
/// lands through [`land_pattern`], on the main window because the comparison's may close; a
/// thread that would not start lands there too.
pub(super) fn spawn_pattern_run(id: u64, request: PatternRunRequest) {
    let Some(SurfaceHandle::Embedded(ui)) = handle(Surface::Embedded) else {
        return;
    };
    let run = request.run;
    run_in_background(
        "compare-pattern",
        &ui,
        move || run_pattern(&request),
        move |_ui, answer| land_pattern(id, run, answer),
    );
}

/// A map's bytes as an image; a length that is not `MAP_SIZE` squared (never expected) gives a
/// blank map instead of a panic.
fn map_image(rgba: &[u8]) -> Image {
    let mut buffer = Pixels::new(MAP_SIZE, MAP_SIZE);
    let bytes = buffer.make_mut_bytes();
    if bytes.len() == rgba.len() {
        bytes.copy_from_slice(rgba);
    }
    crate::bridge::pixel_buffer::rgba_image(buffer)
}

/// The four maps of the rated `sides` in the palette `high_contrast` names: before static, after
/// static, before reflection, after reflection.
pub(super) fn map_images(sides: &[RatedSide; 2], high_contrast: bool) -> [Image; 4] {
    let [before, after] = sides;
    let before = before.maps.shown(high_contrast);
    let after = after.maps.shown(high_contrast);
    [
        map_image(&before.static_map.rgba),
        map_image(&after.static_map.rgba),
        map_image(&before.reflection_map.rgba),
        map_image(&after.reflection_map.rgba),
    ]
}

/// Shows the maps of `surface`'s rated session in the palette that is on; does nothing without
/// a rating.
pub(super) fn show_maps(surface: Surface) {
    let high_contrast = crate::gui::preferences::high_contrast_enabled();
    let images = with_live_on(surface, |live| {
        let sides = live.ready.as_ref()?.metrics.pattern_sides()?;
        Some(map_images(sides, high_contrast))
    });
    let Some((
        handle,
        Some(
            [
                before_static,
                after_static,
                before_reflection,
                after_reflection,
            ],
        ),
    )) = images
    else {
        return;
    };
    handle.with_model(|model| {
        model.set_pattern_before_static(before_static);
        model.set_pattern_after_static(after_static);
        model.set_pattern_before_reflection(before_reflection);
        model.set_pattern_after_reflection(after_reflection);
    });
}

/// The end of rating `run` of session `id`: shown iff it is still the running rating -- a
/// replaced session's late answer changes nothing.
pub(super) fn land_pattern(id: u64, run: u64, answer: Result<PatternOutcome, Lost>) {
    let update = with_session(id, |live| {
        let surface = live.surface;
        let ready = live.ready.as_mut()?;
        let taken = match answer {
            Ok(outcome) => ready.metrics.pattern_finished(run, outcome),
            Err(lost @ Lost::NotStarted(..)) => ready.metrics.pattern_failed_to_start(
                run,
                lost.sentence("The pattern rating could not start"),
            ),
            Err(_) => ready
                .metrics
                .pattern_finished(run, PatternOutcome::Stopped),
        };
        if !taken {
            return None;
        }
        Some((surface, strip_of(&ready.metrics)))
    });
    let Some((handle, Some((surface, strip)))) = update else {
        return;
    };
    handle.with_model(|model| push_strip(&model, &strip));
    show_maps(surface);
}
