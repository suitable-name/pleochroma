/// "Rate the Pattern": starts the rating of `surface`'s live session on a worker thread again
/// (the first rating starts by itself, [`start_shown_runs`]). Does nothing unless both sides were
/// measured and no rating is going or finished.
pub(super) fn start_pattern(surface: Surface) {
    // The palette of the maps, read on the UI thread.
    let high_contrast = crate::gui::preferences::high_contrast_enabled();
    let started = with_live_on(surface, |live| {
        let id = live.id;
        let ready = live.ready.as_mut()?;
        let request = ready.metrics.begin_pattern(&ready.session, high_contrast)?;
        Some((id, request, ready.metrics.strip()))
    });
    let Some((handle, Some((id, request, strip)))) = started else {
        return;
    };
    handle.with_model(|model| push_strip(&model, &strip));
    spawn_pattern_run(id, request);
}

/// Spawns the thread of session `id`'s rating `request`, already begun in its metrics; a thread
/// that would not start becomes a visible failure in the strip.
fn spawn_pattern_run(id: u64, request: PatternRunRequest) {
    let run = request.run;
    if let Err(reason) = metrics::spawn_pattern(id, request, post_pattern) {
        warn!("{reason}");
        let failed = with_live(|live| {
            let ready = live.ready.as_mut().filter(|_| live.id == id)?;
            ready
                .metrics
                .pattern_failed_to_start(run, reason)
                .then(|| ready.metrics.strip())
        });
        if let Some((handle, Some(strip))) = failed {
            handle.with_model(|model| push_strip(&model, &strip));
        }
    }
}

/// Hands a pattern thread's report to the UI thread -- the `post` every pattern thread is
/// spawned with. Fails silently only once the event loop has already quit.
fn post_pattern(report: PatternReport) {
    let _ = slint::invoke_from_event_loop(move || deliver_pattern(report));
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

/// What a finished rating changes on screen: the strip and the four maps (before static, after
/// static, before reflection, after reflection).
struct PatternUpdate {
    strip: StripText,
    maps: Option<[Image; 4]>,
}

/// Shows a pattern report iff it belongs to the live session's running rating -- a replaced
/// session's late report changes nothing.
fn deliver_pattern(report: PatternReport) {
    let PatternReport {
        session_id,
        run,
        outcome,
    } = report;
    let update = with_live(|live| {
        if live.id != session_id {
            return None;
        }
        let ready = live.ready.as_mut()?;
        if !ready.metrics.pattern_finished(run, outcome) {
            return None;
        }
        let maps = ready.metrics.pattern_sides().map(|sides| {
            [
                map_image(&sides[0].maps.static_map.rgba),
                map_image(&sides[1].maps.static_map.rgba),
                map_image(&sides[0].maps.reflection_map.rgba),
                map_image(&sides[1].maps.reflection_map.rgba),
            ]
        });
        Some(PatternUpdate {
            strip: ready.metrics.strip(),
            maps,
        })
    });
    let Some((handle, Some(update))) = update else {
        return;
    };
    handle.with_model(|model| {
        push_strip(&model, &update.strip);
        if let Some([before_static, after_static, before_reflection, after_reflection]) =
            update.maps
        {
            model.set_pattern_before_static(before_static);
            model.set_pattern_after_static(after_static);
            model.set_pattern_before_reflection(before_reflection);
            model.set_pattern_after_reflection(after_reflection);
        }
    });
}
