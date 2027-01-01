//! The worker restart button and the progress line under the picture.

use super::{LIVE, forget_scene, request_sync};
use crate::{
    RenderModel,
    app::{
        Ctx,
        push::{MessageKind, show_message},
    },
    render::{live_ray, now_ms},
};
use pleochroma_web_core::{
    display::{format_rate, samples_per_second},
    host::WorkerPool,
};
use slint::ComponentHandle;

/// "Restart Render Workers".
pub(super) fn restart_workers(ctx: &Ctx) {
    let Some(pool) = crate::workers::existing() else {
        return;
    };
    match pool.render().restart_workers() {
        Ok(()) => {
            if let Some(ui) = ctx.ui.upgrade() {
                ui.global::<RenderModel>().set_workers_failed(false);
            }
            show_message(ctx, MessageKind::Info, "Render workers restarted.");
            forget_scene();
            request_sync(ctx);
        }
        Err(error) => show_message(
            ctx,
            MessageKind::Error,
            &format!("Could not restart the render workers: {error}"),
        ),
    }
}

/// `samples/target spp · spp/s · N workers`, plus the settle state.
pub(super) fn show_progress_text(ctx: &Ctx, pool: &WorkerPool) {
    let render = pool.render();
    let samples = render.accumulator().borrow().sample_count();
    let now = now_ms();
    let (target, started, anchor, key, denoise) = LIVE.with(|live| {
        let mut live = live.borrow_mut();
        let target = live.target_spp;
        let s = &mut live.shown;
        // The first report with samples starts the rate window, so the Workers' start-up
        // does not count against the throughput.
        if s.rate_anchor.is_none() && samples > 0 {
            s.rate_anchor = Some((now, samples));
        }
        (
            target,
            s.started_ms,
            s.rate_anchor,
            (s.scene_id, samples),
            (
                s.denoise_requested,
                s.denoised,
                s.denoise_failed,
                s.denoise_ms,
            ),
        )
    });
    let (requested, denoised, failed, denoise_ms) = denoise;
    let rate = samples_per_second(samples, started, anchor, now);
    let mut text = if live_ray::engine(ctx).is_ray() {
        live_ray::progress(samples, target)
    } else {
        format!(
            "{samples}/{target} spp \u{b7} {} spp/s \u{b7} {} workers",
            format_rate(rate),
            render.worker_count()
        )
    };
    text.push_str(&render.accumulator().borrow().progress_suffix());
    if denoised == Some(key) {
        text.push_str(&denoise_ms.map_or_else(
            || " \u{b7} denoised".to_string(),
            |ms| format!(" \u{b7} denoised ({:.1} s)", ms / 1000.0),
        ));
    } else if requested == Some(key) {
        text.push_str(" \u{b7} denoising...");
    } else if failed == Some(key) {
        text.push_str(" \u{b7} denoise failed");
    }
    if let Some(ui) = ctx.ui.upgrade() {
        ui.global::<RenderModel>().set_progress_text(text.into());
    }
}
