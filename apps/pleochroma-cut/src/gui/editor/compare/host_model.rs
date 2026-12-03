/// Empties `handle`'s surface: no session, no images, no optical figures, `status` on the
/// status line.
pub(super) fn reset_surface(handle: &SurfaceHandle, status: &str) {
    handle.with_model(|model| {
        model.set_is_open(false);
        model.set_embedded_open(false);
        model.set_optimizer_inline_open(false);
        model.set_after_waiting(false);
        model.set_before_unavailable(false);
        model.set_can_keep(false);
        model.set_show_keep_discard(false);
        model.set_before_image(Image::default());
        model.set_after_image(Image::default());
        model.set_overlay_image(Image::default());
        model.set_status(status.into());
        clear_strip(&model);
    });
}

/// Pushes `strip` into the metrics strip's properties of `model`.
fn push_strip(model: &CompareModel<'_>, strip: &StripText) {
    let rows: Vec<CompareMetricRow> = strip
        .rows
        .iter()
        .map(|row| CompareMetricRow {
            label: row.label.into(),
            before: row.before.as_str().into(),
            after: row.after.as_str().into(),
            change: row.change.as_str().into(),
            verdict: row.tone.word().into(),
            tone: row.tone.code(),
        })
        .collect();
    model.set_metric_rows(ModelRc::new(VecModel::from(rows)));
    let zones = strip.zones.as_ref();
    model.set_has_aset(zones.is_some());
    model.set_aset_before(ModelRc::new(VecModel::from(
        zones.map_or_else(Vec::new, |zones| zones.before.to_vec()),
    )));
    model.set_aset_after(ModelRc::new(VecModel::from(
        zones.map_or_else(Vec::new, |zones| zones.after.to_vec()),
    )));
    model.set_aset_change(zones.map_or("", |zones| zones.change.as_str()).into());
    model.set_metric_summary(strip.summary.as_str().into());
    model.set_metric_note(strip.note.as_str().into());
    model.set_tilt_available(strip.tilt_available);
    model.set_tilt_running(strip.tilt_running);
    model.set_tilt_done(strip.tilt_done);
    model.set_tilt_progress(strip.tilt_progress);
    model.set_pattern_state(strip.pattern_state);
    model.set_pattern_first_row(strip.pattern_first_row);
    model.set_pattern_row_count(strip.pattern_row_count);
    model.set_pattern_missing(strip.pattern_missing.as_str().into());
    model.set_pattern_sentence(strip.pattern_sentence.as_str().into());
}

/// Empties the metrics strip of `model`, the four pattern maps and the map pair's segment too.
pub(super) fn clear_strip(model: &CompareModel<'_>) {
    push_strip(model, &StripText::default());
    model.set_pattern_before_static(Image::default());
    model.set_pattern_after_static(Image::default());
    model.set_pattern_before_reflection(Image::default());
    model.set_pattern_after_reflection(Image::default());
    model.set_pattern_layer(0);
}
