//! The batch-building step of the batched mode: from the claimed pictures to the wire items
//! that are sent, with every picture that cannot be sent handed back on the spot.

use super::{
    super::{credits::whole_designs_within, dispose_unrendered},
    Run, Sendable,
};
use crate::{
    bridge::preview_render,
    gui::batch::preview::engine::{PreviewItem, ResolvedDesign, resolve_design},
};
use pleochroma_net::messages::{MAX_BATCH_ITEMS, items_fitting, lone_item_refusal};
use std::collections::HashMap;
use tracing::{info, warn};

/// What a measured item is good for.
#[derive(Debug, PartialEq, Eq)]
enum Fit {
    /// It goes into a request; its length.
    Fits(usize),
    /// It never fits a request of a batch.
    TooLarge(String),
    /// It cannot be encoded, so no other remote way carries it either.
    Unreadable(String),
}

/// Judges an item by its encoded length and the bytes a request has for its items.
fn fit_of(encoded: Result<usize, postcard::Error>, budget: usize) -> Fit {
    match encoded {
        Ok(len) => lone_item_refusal(len, budget).map_or(Fit::Fits(len), Fit::TooLarge),
        Err(error) => Fit::Unreadable(format!("the picture could not be encoded: {error}")),
    }
}

impl Run<'_, '_> {
    /// Keeps a credits request within the free credits, whole designs only; the rest goes
    /// back to the front of the pool for the next request.
    pub(super) fn trim_to_credits(&self, sendable: &mut Vec<Sendable>) {
        let Some(connection) = self.connection.as_ref() else {
            return;
        };
        let designs: Vec<i64> = sendable.iter().map(|s| s.0.entry_id).collect();
        let keep = whole_designs_within(&designs, connection.credits.room().min(MAX_BATCH_ITEMS));
        if keep < sendable.len() {
            let trimmed: Vec<PreviewItem> = sendable
                .split_off(keep)
                .into_iter()
                .map(|(item, ..)| item)
                .collect();
            self.shared.queue.return_to_shared_front(trimmed);
        }
    }

    /// A zoned picture goes only to a worker that advertised the zoning capability (otherwise
    /// it would render as its base zone). The others are not part of this batch: they go to the
    /// local pile under `Both` and to the single-picture remote path under `RemoteOnly`
    /// (`refuse_for_batch`), without touching the failure backoff: nothing is wrong with the
    /// connection.
    pub(super) fn without_unsupported_zoned(&mut self, sendable: Vec<Sendable>) -> Vec<Sendable> {
        if self
            .connection
            .as_ref()
            .is_none_or(|connection| connection.link.takes_zoning())
        {
            return sendable;
        }
        let (zoned, plain): (Vec<_>, Vec<_>) = sendable
            .into_iter()
            .partition(|(_, batch_item, ..)| batch_item.scene.material.zoning.is_some());
        for (item, ..) in zoned {
            warn!(
                entry_id = item.entry_id,
                "preview batch: worker has no zoning support; this picture is not sent in a batch"
            );
            self.refuse_for_batch(item);
        }
        plain
    }

    /// Resolves each claimed design once and builds the batch items for the pictures that can
    /// be sent; the others are disposed of on the spot.
    pub(super) fn build_sendable(&mut self, claimed: Vec<PreviewItem>) -> Vec<Sendable> {
        let ctx = self.shared.ctx;
        // One resolve per design, however many of its views were claimed.
        let mut resolved: HashMap<i64, Option<ResolvedDesign>> = HashMap::new();
        for item in &claimed {
            resolved
                .entry(item.entry_id)
                .or_insert_with(|| resolve_design(ctx, item.entry_id, self.shared.cancel));
        }

        let mut sendable: Vec<Sendable> = Vec::new();
        for item in claimed {
            let Some(Some(design)) = resolved.get(&item.entry_id) else {
                // No geometry or material: says nothing about the remote.
                dispose_unrendered(self.shared, self.ui_weak, item, self.fallback_to_local);
                continue;
            };
            let job = design.job(ctx);
            // `item_id` is the picture's index in the request, assigned below.
            match preview_render::remote_batch_item(0, &job, item.view) {
                Ok(batch_item) => {
                    match fit_of(batch_item.encoded_len(), self.io.request_budget) {
                        // The measured length travels with the item: the request cap reads it
                        // instead of serializing every item a second time.
                        Fit::Fits(item_len) => sendable.push((
                            item,
                            batch_item,
                            design.revision,
                            design.title.clone(),
                            item_len,
                        )),
                        // It can never be sent in a batch: routed like any picture the batch
                        // cannot carry (no backoff, no lost connection).
                        Fit::TooLarge(why) => {
                            warn!(entry_id = item.entry_id, %why, "preview batch: not sent in a batch");
                            self.refuse_for_batch(item);
                        }
                        Fit::Unreadable(why) => {
                            warn!(entry_id = item.entry_id, %why, "preview batch: not sent");
                            dispose_unrendered(
                                self.shared,
                                self.ui_weak,
                                item,
                                self.fallback_to_local,
                            );
                        }
                    }
                }
                Err(shortfall) => {
                    info!(
                        entry_id = item.entry_id,
                        %shortfall,
                        "preview batch: a picture was left out"
                    );
                    dispose_unrendered(self.shared, self.ui_weak, item, self.fallback_to_local);
                }
            }
        }
        sendable
    }

    /// Keeps the request under the worker's control-frame cap; the rest goes back to the
    /// front of the queue for the next request.
    pub(super) fn trim_to_request_cap(&self, sendable: &mut Vec<Sendable>) {
        let over = split_over_cap(sendable, |(.., len)| *len, self.io.request_budget);
        if !over.is_empty() {
            let trimmed: Vec<PreviewItem> = over.into_iter().map(|(item, ..)| item).collect();
            self.shared.queue.return_to_shared_front(trimmed);
        }
    }
}

/// Splits off the entries that do not fit under `cap`, judged by `len_of`, which reads the length
/// measured when the entry was built: no entry is serialized a second time to be sized.
/// The entries kept are the longest prefix that fits.
fn split_over_cap<T>(entries: &mut Vec<T>, len_of: impl Fn(&T) -> usize, cap: usize) -> Vec<T> {
    let sizes: Vec<usize> = entries.iter().map(len_of).collect();
    let keep = items_fitting(&sizes, cap).min(entries.len());
    entries.split_off(keep)
}

#[cfg(test)]
mod tests;
