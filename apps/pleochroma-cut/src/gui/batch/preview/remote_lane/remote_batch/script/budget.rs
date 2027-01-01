//! The room the items of one scripted request have.

use crate::{
    bridge::preview_render::{self, PreviewView},
    gui::batch::preview::engine::{BatchContext, resolve_design},
};
use pleochroma_net::messages::BATCH_ITEMS_BUDGET;
use std::sync::atomic::AtomicBool;

/// The bytes a request has for its items: room for `room_for` items of the design `id`, one byte
/// for `Some(0)`, the real budget for `None`.
pub(super) fn request_budget(ctx: &BatchContext<'_>, id: i64, room_for: Option<usize>) -> usize {
    match room_for {
        None => BATCH_ITEMS_BUDGET,
        Some(0) => 1,
        Some(items) => items * item_len(ctx, id),
    }
}

/// The length of the longer of the two items of the design `id`.
fn item_len(ctx: &BatchContext<'_>, id: i64) -> usize {
    let cancel = AtomicBool::new(false);
    let design = resolve_design(ctx, id, &cancel).expect("the design resolves");
    let job = design.job(ctx);
    [PreviewView::Front, PreviewView::Top]
        .into_iter()
        .map(|view| {
            preview_render::remote_batch_item(0, &job, view)
                .expect("the picture is sendable")
                .encoded_len()
                .expect("the item encodes")
        })
        .max()
        .expect("two views")
}
