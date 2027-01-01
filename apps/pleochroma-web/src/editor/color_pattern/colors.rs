//! The Color Pattern dialog's color solves on the figures Worker: the port of the desktop
//! solver hand-off in `apps/pleochroma-cut/src/gui/color_pattern/actions.rs`.
//!
//! Unsolved colors go out as `SolveRequest::PatternColors` under `JobKey::PatternColors`, the
//! figures lane's key: a newer request replaces an older one and `SolveError::Superseded` is
//! ignored. The answer carries the pattern with every unsolved color's band rows filled in; the
//! solved colors are handed to `PatternSession::take_solved` and the still-missing ones are
//! requested again. A picker color is solved through the same request with a small uniform
//! pattern of its own, so its bands land in the session's solve cache the same way.

use pleochroma_cut_core::material::pattern::{
    ColorPattern, ColorRef, ColorSlot, PatternAxis, TemplateId, ZoneColor, template,
};
use pleochroma_editor::color_pattern::colors::Solved;
use pleochroma_web_core::{
    host::Job,
    jobs::JobKey,
    solve::{SolveRequest, SolveResponse},
    solve_error::SolveError,
};

use crate::app::{
    Ctx,
    push::{MessageKind, show_message},
};

use super::{picker, push, stage, with_context, with_open};

/// Fills every color the cache knows into the pattern and requests the missing ones.
pub(super) fn ensure(ctx: &Ctx) {
    let job = with_open(|open| {
        let missing = with_context(
            open,
            pleochroma_editor::color_pattern::session::PatternSession::ensure_solved,
        );
        if missing.is_empty() {
            None
        } else {
            Some((open.id, open.session.pattern().clone(), open.path_mm))
        }
    })
    .flatten();
    let Some((id, pattern, path_mm)) = job else {
        return;
    };
    if !submit(ctx, id, pattern.clone(), path_mm) {
        delivered(ctx, id, &pattern, Err(NOT_STARTED));
    }
}

/// Said when a color solve could not be given to a Worker.
const NOT_STARTED: &str = "The color solve could not be started. Pick the color again.";

/// Said when the solve ran and a color has no solution.
const NO_SOLUTION: &str = "A color could not be worked out. Pick it again.";

/// Requests the picked color `lch` of the picker through a uniform pattern of its own.
pub(super) fn submit_picker(ctx: &Ctx, id: u64, lch: [f64; 3], path_mm: f64) {
    let mut pattern = template(TemplateId::Uniform, PatternAxis::TABLE_NORMAL);
    let at = ColorRef {
        zone: 0,
        slot: ColorSlot::Single,
    };
    if pattern.set_color(at, ZoneColor::unsolved(lch)) && !submit(ctx, id, pattern.clone(), path_mm)
    {
        delivered(ctx, id, &pattern, Err(NOT_STARTED));
    }
}

/// Submits `pattern`'s unsolved colors as `JobKey::PatternColors`; `false` when the Worker pool
/// is unavailable or the job was refused.
fn submit(ctx: &Ctx, id: u64, pattern: ColorPattern, path_mm: f64) -> bool {
    let Ok(pool) = crate::workers::pool() else {
        return false;
    };
    let sent = pattern.clone();
    let Ok(future) = pool.submit_job(Job {
        key: JobKey::PatternColors,
        design_toml: String::new(),
        request: SolveRequest::PatternColors { pattern, path_mm },
        progress: None,
    }) else {
        return false;
    };
    // Closing the dialog cancels the lane only for work it put there itself.
    let _ = with_open(|open| open.requested_colors = true);
    let ctx = ctx.clone();
    crate::platform::spawn_local(async move {
        let answer = match future.await {
            Ok(SolveResponse::PatternColors(Some(solved))) => Ok(solved),
            // A newer job of the same key answers instead.
            Err(SolveError::Superseded) => return,
            Ok(SolveResponse::PatternColors(None)) => Err(NO_SOLUTION.to_owned()),
            // The job itself failed: the colors are not at fault, so the reason is said.
            Err(error) => Err(format!("The color solve failed: {error}")),
            Ok(other) => Err(format!("The color solve failed: it answered {other:?}")),
        };
        delivered(&ctx, id, &sent, answer.as_ref().map_err(String::as_str));
    });
    true
}

/// A solve for dialog `id` arrived: remembers the solved colors, requests what is still missing,
/// tells the picker and redraws when the pattern got a color or the solve failed.
fn delivered(ctx: &Ctx, id: u64, sent: &ColorPattern, solved: Result<&ColorPattern, &str>) {
    let current = with_open(|open| open.id);
    if current != Some(id) {
        return;
    }
    let failed = solved.is_err();
    let pairs: Solved = solved.map_or_else(|_| Vec::new(), |solved| solved_pairs(sent, solved));
    let filled = with_open(|open| {
        with_context(open, |session, pctx| {
            session.take_solved(pairs, failed, pctx)
        })
    })
    .unwrap_or(false);
    match solved {
        Err(why) => show_message(ctx, MessageKind::Error, why),
        Ok(_) => ensure(ctx),
    }
    picker::after_solve(ctx, failed);
    push::present(ctx);
    if filled || failed {
        stage::refresh(ctx);
    }
}

/// The colors `sent` asked for with the band rows `solved` gives them.
fn solved_pairs(sent: &ColorPattern, solved: &ColorPattern) -> Solved {
    sent.unsolved_colors()
        .into_iter()
        .filter_map(|at| {
            let lch = sent.color(at)?.lch;
            let color = solved.color(at)?;
            (color.is_solved() && !color.bands.is_empty()).then(|| (lch, color.bands.clone()))
        })
        .collect()
}
