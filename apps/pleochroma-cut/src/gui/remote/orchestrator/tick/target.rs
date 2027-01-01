//! A new sample target: a full-data epoch goes on to it; a finished picture stays on screen
//! until the picture with the new target replaces it.

use super::{poll::SETTLE_DEBOUNCE, state::lock, ui::Tick};
use crate::bridge::{
    remote::handoff::{HandoffEvent, HandoffState},
    render_thread::RenderContext,
};
use std::{
    sync::{Arc, Weak},
    time::Instant,
};

/// Hands the sample target to the live lane.
///
/// A final-picture lane cannot take a new target on its request. Its picture is replaced once
/// the target has rested for [`SETTLE_DEBOUNCE`] and `remote_allowed` lets the coordinator be
/// asked.
pub(super) fn sync_target(tick: Tick<'_>, remote_allowed: bool, now: Instant) {
    let target = {
        let ctx = RenderContext::lock(tick.render_ctx);
        ctx.engine.target_samples(ctx.target_samples)
    };
    let answer = lock(tick.state).live_lane.as_mut().map(|lane| {
        let finished = lane.is_finished();
        let replace = lane.set_target_samples(target);
        (replace, finished && lane.is_idle())
    });
    let Some((replace, woke)) = answer else {
        return;
    };
    if woke {
        // The finished lane has work again, so the machine must know: a drag then cancels
        // its chunk. Nothing to carry out.
        let _actions = lock(tick.state)
            .handoff
            .handle(HandoffEvent::RemoteResumed);
    }
    if !replace {
        // Also a target the cutter went back from has to rest anew.
        lock(tick.state).target_seen = (target, now);
    } else if remote_allowed && has_rested(&mut lock(tick.state).target_seen, target, now) {
        replace_final_picture(tick);
    }
}

/// Whether `target` has been the one asked for since [`SETTLE_DEBOUNCE`] before `now`; another
/// one than `seen` is noted.
fn has_rested(seen: &mut (u32, Instant), target: u32, now: Instant) -> bool {
    if seen.0 != target {
        *seen = (target, now);
        return false;
    }
    now.saturating_duration_since(seen.1) >= SETTLE_DEBOUNCE
}

/// Lets go of the final-picture lane so that a request with the new target can start. The
/// context keeps the epoch and its picture until that request's epoch replaces them.
fn replace_final_picture(tick: Tick<'_>) {
    let mut s = lock(tick.state);
    if let Some(handle) = s.remote_handle.take() {
        handle.cancel();
    }
    let kept = s
        .live_lane
        .as_ref()
        .map_or_else(Weak::new, |lane| Arc::downgrade(lane.epoch()));
    s.kept_picture = kept;
    s.drop_lane();
    if matches!(
        s.handoff.state(),
        HandoffState::Settling | HandoffState::RemoteRendering
    ) {
        s.handoff.handle(HandoffEvent::RemoteFailed);
    }
}

/// Releases a kept picture that nothing is going to replace, and forgets the mark.
pub(super) fn let_picture_go(tick: Tick<'_>) {
    let shown = RenderContext::lock(tick.render_ctx).live_epoch.clone();
    let kept = {
        let mut s = lock(tick.state);
        let kept = s.keeps(shown.as_ref());
        s.kept_picture = Weak::new();
        kept
    };
    if kept {
        RenderContext::lock(tick.render_ctx).release_remote();
    }
}

#[cfg(test)]
mod tests;
