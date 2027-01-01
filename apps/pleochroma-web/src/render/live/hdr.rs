//! The live view's HDR map: uploading it to the Workers or dropping it as the settings
//! ask, and telling the user what it cost.
//!
//! The map goes to the render Workers and to the analysis Worker (the metrics HUD is
//! scored under the map the viewport is lit with), through one call,
//! `pleochroma_web_core::host::WorkerPool::set_hdr`, which counts every Worker's decoded
//! copy against the memory budget.

use super::{LIVE, lease};
use crate::app::{
    Ctx,
    push::{MessageKind, show_message},
};
use pleochroma_web_core::{host::WorkerPool, render_lease::Borrower};

/// The HDR upload the pool holds, by identity (the buffer's address and length: an
/// upload is replaced, never edited in place).
type HdrIdentity = (usize, usize);

/// What the live view has done with the uploaded map.
#[derive(Default)]
pub(super) struct HdrState {
    /// The upload the Workers hold.
    sent: Option<HdrIdentity>,
    /// The upload the Workers refused (it is not offered again).
    refused: Option<HdrIdentity>,
    /// The id the newest upload was given (`SceneSpec::hdr_id`, `MetricsParams::hdr_id`).
    id: u64,
    /// Whether the Workers hold a queued still's own map ([`borrow`]) in place of the live
    /// view's.
    borrowed: bool,
    /// The upload a design's lighting brought back: the lighting has its own message, so the
    /// upload of this one is not announced.
    quiet: Option<HdrIdentity>,
}

/// The identity of no upload of the page: it never equals the loaded map's, so the next sync
/// after a borrow puts the live view's map back or drops the borrowed one.
const BORROWED: HdrIdentity = (0, 0);

/// Uploads `bytes` without a success message when the view takes them: they come with a
/// design's lighting, whose own message would be replaced at once. A warning is still shown.
pub(in crate::render) fn announce_nothing(bytes: &[u8]) {
    let identity = (bytes.as_ptr() as usize, bytes.len());
    LIVE.with(|live| live.borrow_mut().hdr.quiet = Some(identity));
}

/// Gives the Workers the map in `bytes` for a queued still, under a new id.
///
/// # Errors
///
/// The Workers' refusal; they then keep the map they had.
pub(in crate::render) fn borrow(pool: &WorkerPool, bytes: Vec<u8>) -> Result<u64, String> {
    let id = LIVE.with(|live| live.borrow().hdr.id) + 1;
    LIVE.with(|live| live.borrow_mut().hdr.id = id);
    pool.set_hdr(id, bytes)?;
    LIVE.with(|live| {
        let mut live = live.borrow_mut();
        live.hdr.sent = Some(BORROWED);
        live.hdr.borrowed = true;
    });
    Ok(id)
}

/// The HDR map id the live scene uses, uploading or dropping the map as the state
/// asks. Upload results are reported as messages.
pub(super) fn sync_hdr(ctx: &Ctx, pool: &WorkerPool) -> Option<u64> {
    let wanted: Option<HdrIdentity> = {
        let app = ctx.state.borrow();
        app.hdr
            .as_ref()
            .filter(|_| app.settings.light.use_hdr)
            .map(|h| (h.bytes.as_ptr() as usize, h.bytes.len()))
    };
    let (sent, refused, id, borrowed) = LIVE.with(|live| {
        let live = live.borrow();
        (
            live.hdr.sent,
            live.hdr.refused,
            live.hdr.id,
            live.hdr.borrowed,
        )
    });
    // While a queued still renders under its own map, the Workers are left alone.
    if borrowed && lease::holder() == Some(Borrower::RenderJob) {
        return wanted.map(|_| id);
    }
    let Some(identity) = wanted else {
        if sent.is_some() {
            LIVE.with(|live| {
                let mut live = live.borrow_mut();
                live.hdr.sent = None;
                live.hdr.borrowed = false;
            });
            if let Err(error) = pool.clear_hdr() {
                show_message(ctx, MessageKind::Error, &format!("Render workers: {error}"));
            }
        }
        return None;
    };
    if sent == Some(identity) {
        return Some(id);
    }
    if refused == Some(identity) {
        return None;
    }
    upload_hdr(ctx, pool, identity, id + 1)
}

/// Sends the uploaded map to the Workers under `id`; the new id when they took it.
fn upload_hdr(ctx: &Ctx, pool: &WorkerPool, identity: HdrIdentity, id: u64) -> Option<u64> {
    let upload = {
        let app = ctx.state.borrow();
        app.hdr.as_ref().map(|h| (h.name.clone(), h.bytes.clone()))
    };
    let (name, bytes) = upload?;
    let before = pool.render().worker_count();
    LIVE.with(|live| live.borrow_mut().hdr.id = id);
    match pool.set_hdr(id, bytes) {
        Ok(admission) => {
            // Putting the live map back after a queued still says nothing new.
            let (restored, quiet) = LIVE.with(|live| {
                let mut live = live.borrow_mut();
                live.hdr.sent = Some(identity);
                live.hdr.refused = None;
                let quiet = live.hdr.quiet.take() == Some(identity);
                (std::mem::take(&mut live.hdr.borrowed), quiet)
            });
            let notice = admission.notice(&name, before);
            if notice.is_warning {
                show_message(ctx, MessageKind::Warning, &notice.text);
            } else if !restored && !quiet {
                show_message(ctx, MessageKind::Success, &notice.text);
            }
            Some(id)
        }
        Err(refusal) => {
            LIVE.with(|live| live.borrow_mut().hdr.refused = Some(identity));
            show_message(
                ctx,
                MessageKind::Error,
                &format!("{name} cannot light the render: {refusal}"),
            );
            None
        }
    }
}
