//! The compare dialog's figures strip: `SessionMetrics` driven by the figures Worker.
//!
//! One job per side runs at a time under `JobKey::Compare(side)` (the figures lane replaces
//! a waiting job of the same key and stops a running one it replaced, so the strip queues
//! its jobs per side): first `MeasureTableUp`, then the tilt average
//! (`ScoreDesign { tilt: true }`) and the pattern rating (`MeasurePattern` with maps),
//! which start by themselves once both sides are measured. A side's tilt and pattern
//! answers are kept per run number; the strip text and the four pattern maps come from
//! `SessionMetrics`. A pattern job answers with the maps in both palettes; the page shows the
//! pair of the High Contrast preference (`PreferencesModel.high-contrast`) and swaps it when
//! the preference changes ([`palette_changed`]), as the desktop compare does.

use std::{collections::VecDeque, rc::Rc, time::Duration};

use pleochroma::color::metrics::{AxisProfile, total_evaluations};
use pleochroma_editor::compare_view::{
    session::TRACED_SETTLE_MS,
    strip::{
        MAP_SIZE, MapPixels, PaletteMaps, PatternOutcome, RatedSide, SessionMetrics, SideMaps,
        StripText, TiltOutcome,
    },
};
use pleochroma_web_core::{
    jobs::JobKey,
    solve::{
        MaterialSelectionData, PatternParams, ScoreParams, SideMapsData, SolveRequest,
        SolveResponse, SolvedTierData, TiltAxisData,
    },
};
use slint::{ComponentHandle, Image, ModelRc, VecModel};

use super::{TILT_WINDOW_DEG, frames, with_session};
use crate::{CompareMetricRow, CompareModel, PreferencesModel, app::Ctx, render::rgba_image};

/// The kind of figures job a side runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum JobKind {
    /// Solve the side's design when it came without masts.
    Solve,
    /// Measure the side's table-up figures.
    TableUp,
    /// Measure the side's tilt profiles for run `u64`.
    Tilt(u64),
    /// Rate the side's pattern for run `u64`, maps included.
    Pattern(u64),
}

/// One side's figures jobs: the one running and the ones waiting.
#[derive(Default)]
pub struct SideJobs {
    busy: Option<(u64, JobKind)>,
    wanted: VecDeque<(u64, JobKind)>,
    next_seq: u64,
}

impl SideJobs {
    /// Appends `kind` to the side's queue and returns its sequence number.
    fn push(&mut self, kind: JobKind) -> u64 {
        self.next_seq = self.next_seq.wrapping_add(1);
        let sequence = self.next_seq;
        self.wanted.push_back((sequence, kind));
        sequence
    }

    /// Takes the next waiting job as the busy one, unless one is already running.
    fn take_next(&mut self) -> Option<(u64, JobKind)> {
        if self.busy.is_some() {
            return None;
        }
        let next = self.wanted.pop_front()?;
        self.busy = Some(next);
        Some(next)
    }

    /// Ends job `seq`; `false` when another job is the busy one.
    fn finish(&mut self, seq: u64) -> bool {
        if self.busy.is_some_and(|(busy, _)| busy == seq) {
            self.busy = None;
            true
        } else {
            false
        }
    }

    /// Drops the waiting jobs `matches` names and clears a running one it names; `true`
    /// when the running job was cleared (so its Worker job must be cancelled and the side
    /// pumped again).
    fn clear_matching(&mut self, matches: impl Fn(JobKind) -> bool) -> bool {
        self.wanted.retain(|(_, kind)| !matches(*kind));
        if self.busy.is_some_and(|(_, kind)| matches(kind)) {
            self.busy = None;
            true
        } else {
            false
        }
    }
}

/// Appends `kind` to side `side`'s queue.
pub(super) fn push_job(side: usize, kind: JobKind) {
    with_session(|s| {
        s.sides[side].jobs.push(kind);
    });
}

/// Starts the next waiting job of side `side` on the figures Worker.
pub(super) fn pump(ctx: &Ctx, side: usize) {
    let Some((session_id, seq, kind)) = with_session(|s| {
        let (seq, kind) = s.sides[side].jobs.take_next()?;
        Some((s.id, seq, kind))
    })
    .flatten() else {
        return;
    };
    let prepared = with_session(|s| {
        if s.id != session_id {
            return None;
        }
        let custom = Rc::clone(&s.materials);
        let state = &s.sides[side];
        let design = Rc::clone(&state.design);
        let material = MaterialSelectionData::from(&design.material);
        let solved = state
            .solved
            .as_ref()
            .map(|masts| masts.iter().map(SolvedTierData::from).collect::<Vec<_>>());
        let request = match kind {
            JobKind::Solve => SolveRequest::Solve,
            JobKind::TableUp => SolveRequest::MeasureTableUp {
                params: ScoreParams {
                    material,
                    solved,
                    tilt: false,
                },
                custom_materials: custom.to_vec(),
            },
            JobKind::Tilt(_) => SolveRequest::ScoreDesign {
                params: ScoreParams {
                    material,
                    solved,
                    tilt: true,
                },
                custom_materials: custom.to_vec(),
            },
            JobKind::Pattern(_) => SolveRequest::MeasurePattern {
                params: PatternParams {
                    baseline: None,
                    material,
                    maps: true,
                },
                custom_materials: custom.to_vec(),
            },
        };
        Some((design, request))
    })
    .flatten();
    let Some((design, request)) = prepared else {
        return;
    };
    let key = JobKey::Compare(u8::try_from(side).unwrap_or(0));
    crate::figures::submit(
        ctx,
        key,
        &design,
        request,
        Box::new(move |ctx: &Ctx, response: SolveResponse| {
            on_answer(ctx, session_id, side, seq, kind, response);
        }),
    );
}

/// One figures job's answer: filed with the side it belongs to, then the next job starts.
fn on_answer(
    ctx: &Ctx,
    session_id: u64,
    side: usize,
    seq: u64,
    kind: JobKind,
    response: SolveResponse,
) {
    let accepted = with_session(|s| {
        if s.id != session_id {
            return false;
        }
        s.sides[side].jobs.finish(seq)
    })
    .unwrap_or(false);
    if !accepted {
        return;
    }
    match kind {
        JobKind::Solve => handle_solve(ctx, session_id, side, response),
        JobKind::TableUp => handle_table_up(ctx, session_id, side, response),
        JobKind::Tilt(run) => handle_tilt(ctx, session_id, side, run, response),
        JobKind::Pattern(run) => handle_pattern(ctx, session_id, side, run, response),
    }
    pump(ctx, side);
}

/// Files a side's solve answer and, once both sides are settled, builds the session.
fn handle_solve(ctx: &Ctx, session_id: u64, side: usize, response: SolveResponse) {
    // Every answer settles the side, a failed one with its reason: a side left unsettled
    // would keep the dialog waiting for ever.
    let solved = crate::figures::solved_tiers(response);
    with_session(|s| {
        if s.id != session_id {
            return;
        }
        match solved {
            Ok(masts) if masts.len() == s.sides[side].design.tiers.len() => {
                super::settle_side(s, side, Some(masts), None);
            }
            Ok(_) => {
                let message = "The solved depths do not fit the design.".to_owned();
                super::settle_side(s, side, None, Some(message));
            }
            Err(message) => super::settle_side(s, side, None, Some(message)),
        }
    });
    super::maybe_ready(ctx);
}

/// The word a failure sentence names side `side` with.
const fn side_name(side: usize) -> &'static str {
    if side == 0 { "Before" } else { "After" }
}

/// Files a side's table-up figures; once both sides are done the strip is built and its
/// tilt and pattern runs start.
fn handle_table_up(ctx: &Ctx, session_id: u64, side: usize, response: SolveResponse) {
    let (figures, refusal) = match response {
        SolveResponse::TableUpMeasured(Some(data)) => (Some(data.to_figures()), None),
        SolveResponse::TableUpMeasured(None) => (None, None),
        SolveResponse::AnalysisFailed { message, .. } => {
            (None, Some(format!("{}: {message}", side_name(side))))
        }
        _ => (
            None,
            Some(format!(
                "{}: the figures could not be measured.",
                side_name(side)
            )),
        ),
    };
    let stored = with_session(|s| {
        if s.id != session_id {
            return false;
        }
        let state = &mut s.sides[side];
        state.figures = figures;
        state.material_refusal = refusal;
        state.table_done = true;
        true
    })
    .unwrap_or(false);
    if stored {
        maybe_finish_table_up(ctx, session_id);
    }
}

/// Builds `SessionMetrics` from the two sides' measured figures once both answered.
fn maybe_finish_table_up(ctx: &Ctx, session_id: u64) {
    let strip = with_session(|s| {
        if s.id != session_id || s.strip_started {
            return None;
        }
        if !(s.sides[0].table_done && s.sides[1].table_done) {
            return None;
        }
        s.strip_started = true;
        let mut refusal = None;
        for index in 0..2 {
            if refusal.is_some() {
                break;
            }
            refusal = s.sides[index].material_refusal.clone().or_else(|| {
                s.shared_side(index)
                    .and_then(|side| side.material.as_ref().err().cloned())
            });
        }
        let metrics =
            SessionMetrics::from_measured(s.sides[0].figures, s.sides[1].figures, refusal);
        let strip = metrics.strip(TILT_WINDOW_DEG);
        s.metrics = Some(metrics);
        Some(strip)
    })
    .flatten();
    let Some(strip) = strip else {
        return;
    };
    push_strip(ctx, &strip);
    start_shown_runs(ctx, session_id);
}

/// Starts the tilt average and the pattern rating that run by themselves with the strip.
fn start_shown_runs(ctx: &Ctx, session_id: u64) {
    let started = with_session(|s| {
        if s.id != session_id {
            return None;
        }
        let metrics = s.metrics.as_mut()?;
        let tilt = metrics.begin_tilt_remote();
        let pattern = metrics.begin_pattern_remote();
        let strip = metrics.strip(TILT_WINDOW_DEG);
        Some((tilt, pattern, strip))
    })
    .flatten();
    let Some((tilt, pattern, strip)) = started else {
        return;
    };
    if tilt.is_none() && pattern.is_none() {
        return;
    }
    push_strip(ctx, &strip);
    if let Some(run) = tilt {
        for side in 0..2 {
            push_job(side, JobKind::Tilt(run));
        }
    }
    if let Some(run) = pattern {
        for side in 0..2 {
            push_job(side, JobKind::Pattern(run));
        }
    }
    for side in 0..2 {
        pump(ctx, side);
    }
}

/// "Tilt Average": starts the tilt run again after a Cancel or a failure.
pub(super) fn start_tilt(ctx: &Ctx) {
    let started = with_session(|s| {
        let metrics = s.metrics.as_mut()?;
        let run = metrics.begin_tilt_remote()?;
        let strip = metrics.strip(TILT_WINDOW_DEG);
        Some((run, strip))
    })
    .flatten();
    let Some((run, strip)) = started else {
        return;
    };
    push_strip(ctx, &strip);
    for side in 0..2 {
        push_job(side, JobKind::Tilt(run));
        pump(ctx, side);
    }
}

/// "Cancel Tilt Average": stops the running tilt run and its figures jobs.
pub(super) fn cancel_tilt(ctx: &Ctx) {
    let strip = with_session(|s| {
        let metrics = s.metrics.as_mut()?;
        let cancelled = metrics.cancel_tilt();
        cancelled.then(|| metrics.strip(TILT_WINDOW_DEG))
    })
    .flatten();
    let Some(strip) = strip else {
        return;
    };
    push_strip(ctx, &strip);
    cancel_jobs_matching(ctx, |kind| matches!(kind, JobKind::Tilt(_)));
    for side in 0..2 {
        pump(ctx, side);
    }
}

/// "Rate the Pattern": starts the rating again after a failure.
pub(super) fn start_pattern(ctx: &Ctx) {
    let started = with_session(|s| {
        let metrics = s.metrics.as_mut()?;
        let run = metrics.begin_pattern_remote()?;
        let strip = metrics.strip(TILT_WINDOW_DEG);
        Some((run, strip))
    })
    .flatten();
    let Some((run, strip)) = started else {
        return;
    };
    push_strip(ctx, &strip);
    for side in 0..2 {
        push_job(side, JobKind::Pattern(run));
        pump(ctx, side);
    }
}

/// Drops the waiting jobs `matches` names and stops a running one, then restarts the side's
/// next job.
fn cancel_jobs_matching(ctx: &Ctx, matches: impl Fn(JobKind) -> bool + Copy) {
    let mut clear = [false, false];
    with_session(|s| {
        for (index, side) in s.sides.iter_mut().enumerate() {
            clear[index] = side.jobs.clear_matching(matches);
        }
    });
    for (index, &cleared) in clear.iter().enumerate() {
        if cleared {
            crate::figures::cancel(JobKey::Compare(u8::try_from(index).unwrap_or(0)));
            pump(ctx, index);
        }
    }
}

/// Files a side's tilt answer: progress, or the finished run when both sides' profiles
/// are in.
fn handle_tilt(ctx: &Ctx, session_id: u64, side: usize, run: u64, response: SolveResponse) {
    match response {
        SolveResponse::DesignScored(scored) => {
            let profiles = scored.profiles.and_then(|axes| {
                let profiles: Option<Vec<AxisProfile>> =
                    axes.iter().map(TiltAxisData::to_profile).collect();
                profiles.filter(|profiles| profiles.len() == 4)
            });
            let Some(profiles) = profiles else {
                fail_tilt(ctx, session_id, run, &TiltOutcome::Stopped);
                return;
            };
            let strip = with_session(|s| {
                if s.id != session_id {
                    return None;
                }
                s.sides[side].profiles = Some(profiles);
                let metrics = s.metrics.as_mut()?;
                let _ = metrics.tilt_progress(run, (side + 1) * total_evaluations());
                if s.sides[0].profiles.is_some() && s.sides[1].profiles.is_some() {
                    let before = s.sides[0].profiles.clone()?;
                    let after = s.sides[1].profiles.clone()?;
                    let finished =
                        metrics.tilt_finished(run, &TiltOutcome::Profiles { before, after });
                    finished.then(|| metrics.strip(TILT_WINDOW_DEG))
                } else {
                    Some(metrics.strip(TILT_WINDOW_DEG))
                }
            })
            .flatten();
            if let Some(strip) = strip {
                push_strip(ctx, &strip);
            }
        }
        SolveResponse::AnalysisFailed { message, .. } => {
            fail_tilt(ctx, session_id, run, &TiltOutcome::Failed(message));
        }
        _ => fail_tilt(ctx, session_id, run, &TiltOutcome::Stopped),
    }
}

/// Ends the tilt run `run` with `outcome` and stops the other side's job of that run.
fn fail_tilt(ctx: &Ctx, session_id: u64, run: u64, outcome: &TiltOutcome) {
    let strip = with_session(|s| {
        if s.id != session_id {
            return None;
        }
        let metrics = s.metrics.as_mut()?;
        let finished = metrics.tilt_finished(run, outcome);
        finished.then(|| metrics.strip(TILT_WINDOW_DEG))
    })
    .flatten();
    let Some(strip) = strip else {
        return;
    };
    push_strip(ctx, &strip);
    cancel_jobs_matching(ctx, |kind| matches!(kind, JobKind::Tilt(r) if r == run));
}

/// Files a side's pattern rating; once both are rated the strip and the four maps show.
fn handle_pattern(ctx: &Ctx, session_id: u64, side: usize, run: u64, response: SolveResponse) {
    match response {
        SolveResponse::PatternMeasured(Some(data)) => {
            let figures = data.trial.to_editor();
            let Some(maps) = data.maps else {
                fail_pattern(ctx, session_id, run, None);
                return;
            };
            let painted = |data: SideMapsData| SideMaps {
                static_map: MapPixels {
                    rgba: data.static_map,
                },
                reflection_map: MapPixels {
                    rgba: data.reflection_map,
                },
            };
            let rated = RatedSide {
                figures,
                maps: PaletteMaps {
                    standard: painted(maps.standard),
                    high_contrast: painted(maps.high_contrast),
                },
            };
            let strip = with_session(|s| {
                if s.id != session_id {
                    return None;
                }
                s.sides[side].rated = Some(rated);
                let metrics = s.metrics.as_mut()?;
                if s.sides[0].rated.is_some() && s.sides[1].rated.is_some() {
                    let before = s.sides[0].rated.clone()?;
                    let after = s.sides[1].rated.clone()?;
                    let outcome = PatternOutcome::Rated(Box::new([before, after]));
                    let finished = metrics.pattern_finished(run, outcome);
                    finished.then(|| metrics.strip(TILT_WINDOW_DEG))
                } else {
                    None
                }
            })
            .flatten();
            if let Some(strip) = strip {
                push_strip(ctx, &strip);
                push_pattern_maps(ctx, session_id);
            }
        }
        SolveResponse::AnalysisFailed { message, .. } => {
            fail_pattern(ctx, session_id, run, Some(message));
        }
        _ => fail_pattern(ctx, session_id, run, None),
    }
}

/// Ends the pattern rating `run` without maps, with the Worker's sentence when it gave one.
fn fail_pattern(ctx: &Ctx, session_id: u64, run: u64, reason: Option<String>) {
    let strip = with_session(|s| {
        if s.id != session_id {
            return None;
        }
        let metrics = s.metrics.as_mut()?;
        let accepted = match reason {
            Some(reason) => metrics.pattern_failed_to_start(run, reason),
            None => metrics.pattern_finished(run, PatternOutcome::Stopped),
        };
        accepted.then(|| metrics.strip(TILT_WINDOW_DEG))
    })
    .flatten();
    let Some(strip) = strip else {
        return;
    };
    push_strip(ctx, &strip);
    cancel_jobs_matching(ctx, |kind| matches!(kind, JobKind::Pattern(r) if r == run));
}

/// The High Contrast preference changed: the open comparison shows the maps of the other
/// palette and draws its pictures again. Does nothing without an open comparison.
pub fn palette_changed(ctx: &Ctx) {
    let open = with_session(|s| {
        // A planned stone would be redrawn in the old palette.
        for side in &mut s.sides {
            side.pipeline_planned = false;
        }
        s.id
    });
    let Some(session_id) = open else {
        return;
    };
    push_pattern_maps(ctx, session_id);
    frames::request_frames(ctx, Duration::from_millis(TRACED_SETTLE_MS));
}

/// Shows the four pattern maps of the rated sides, in the palette of the High Contrast
/// preference: before static, after static, before reflection, after reflection.
fn push_pattern_maps(ctx: &Ctx, session_id: u64) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let high_contrast = ui.global::<PreferencesModel>().get_high_contrast();
    let images = with_session(|s| {
        if s.id != session_id {
            return None;
        }
        let metrics = s.metrics.as_ref()?;
        let [before, after] = metrics.pattern_sides()?;
        let before = before.maps.shown(high_contrast);
        let after = after.maps.shown(high_contrast);
        Some([
            rgba_image(MAP_SIZE, MAP_SIZE, &before.static_map.rgba),
            rgba_image(MAP_SIZE, MAP_SIZE, &after.static_map.rgba),
            rgba_image(MAP_SIZE, MAP_SIZE, &before.reflection_map.rgba),
            rgba_image(MAP_SIZE, MAP_SIZE, &after.reflection_map.rgba),
        ])
    })
    .flatten();
    let Some(
        [
            before_static,
            after_static,
            before_reflection,
            after_reflection,
        ],
    ) = images
    else {
        return;
    };
    let model = ui.global::<CompareModel>();
    model.set_pattern_before_static(before_static);
    model.set_pattern_after_static(after_static);
    model.set_pattern_before_reflection(before_reflection);
    model.set_pattern_after_reflection(after_reflection);
}

/// Pushes the strip's text into `model`.
fn push_strip_values(model: &CompareModel<'_>, strip: &StripText) {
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
    model.set_pattern_missing_hint(strip.pattern_missing_hint.as_str().into());
    model.set_pattern_sentence(strip.pattern_sentence.as_str().into());
}

/// Pushes `strip` into the window's `CompareModel`.
fn push_strip(ctx: &Ctx, strip: &StripText) {
    if let Some(ui) = ctx.ui.upgrade() {
        push_strip_values(&ui.global::<CompareModel>(), strip);
    }
}

/// Empties the strip and the four pattern maps of `model`.
pub(super) fn clear_model(model: &CompareModel<'_>) {
    push_strip_values(model, &StripText::default());
    model.set_pattern_before_static(Image::default());
    model.set_pattern_after_static(Image::default());
    model.set_pattern_before_reflection(Image::default());
    model.set_pattern_after_reflection(Image::default());
    model.set_pattern_layer(0);
}

/// Measures the two sides' table-up figures; a side that failed to solve cannot be
/// measured, so it is marked done at once with no figures.
pub(super) fn begin_measurements(ctx: &Ctx) {
    let Some((session_id, to_start)) = with_session(|s| {
        let mut to_start = [false, false];
        for (index, side) in s.sides.iter_mut().enumerate() {
            if side.table_done {
                continue;
            }
            if side.settled && side.solved.is_none() {
                side.table_done = true;
                side.figures = None;
            } else {
                to_start[index] = true;
            }
        }
        Some((s.id, to_start))
    })
    .flatten() else {
        return;
    };
    for (side, start) in to_start.into_iter().enumerate() {
        if start {
            push_job(side, JobKind::TableUp);
            pump(ctx, side);
        }
    }
    maybe_finish_table_up(ctx, session_id);
}
