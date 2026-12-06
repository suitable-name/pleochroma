//! `-> BATCH_RENDER_REQUEST`: several finished pictures in one request.
//!
//! One persistent connection carries many pictures, so the worker keeps working between
//! them. A batch request names up to [`MAX_BATCH_ITEMS`] pictures at once, each with
//! its own scene and sample range, and the worker answers with FINISHED, tone-mapped PNGs
//! as each is ready:
//!
//! ```text
//! -> BatchRenderRequest { request_id, reply, items: [BatchItem { item_id, scene, first_sample,
//!                                                              samples, width, height }, ..] }
//! <- BATCH_ITEM_PROGRESS { request_id, item_id, samples_done }   -- per item, as it is traced
//! <- PROGRESS            { request_id, samples_done }            -- heartbeat, at least every 2 s
//! <- BATCH_ITEM_DONE     { request_id, item_id, samples_done, payload_len } + raw PNG bytes
//!                                                                -- per item, AS EACH FINISHES
//! <- BATCH_ITEM_FAILED   { request_id, item_id, reason }         -- that item only
//! <- BATCH_DONE          { request_id, cancelled }               -- exactly once, last
//! ```
//!
//! Since protocol 47 a worker sends `BATCH_ITEM_DONE` (or `BATCH_ITEM_FAILED`) for an item
//! the moment it finishes, in completion order, which need not be the item order; it never
//! holds finished items back until the whole batch is done. `BATCH_DONE` is still the last
//! message of its request.
//!
//! # Persistent connection and admission
//!
//! A client keeps ONE connection for a whole run and sends the NEXT `BatchRenderRequest`
//! while the current one is still tracing, so the worker always has queued work. What a
//! worker accepts is set by [`Welcome::batch_credits`](super::Welcome::batch_credits): it
//! accepts up to that many OUTSTANDING ITEMS (items sent and not yet answered by
//! `BATCH_ITEM_DONE` or `BATCH_ITEM_FAILED`) across all of the connection's batches, whatever
//! the batch count. A request carries 1 to [`MAX_BATCH_ITEMS`] items and is refused with
//! `VALIDATION_FAILED` when `outstanding + items` exceeds the credits. Each answered item
//! returns one credit, so a client tops the worker up as `BATCH_ITEM_DONE` events arrive. A
//! server that grants `0` credits takes no batches.
//!
//! [`admits_items`] is that rule as one pure function; the worker calls it on every
//! request.
//!
//! # Replies
//!
//! Every item is answered exactly once, by `BATCH_ITEM_DONE` or `BATCH_ITEM_FAILED`
//! (never both), except on cancellation: a `CANCEL` carrying the batch's `request_id`
//! stops the items not yet finished, which are simply never answered, and the batch ends
//! with `BATCH_DONE { cancelled: true }`. Items answered before the cancel stay valid.
//! A cancelled batch's unanswered items return their credits with its `BATCH_DONE`.
//! A batch the worker cannot serve at all is refused with `StreamEvent::Error` (no
//! `BATCH_DONE`), like any other refused request.
//!
//! The PNG a [`BatchReply::FinalPng`] item carries is byte-identical to what the viewer's
//! own preview path writes from the same float sum: the worker divides by `samples`,
//! tone-maps with `pleochroma::renderer::tonemap::tonemap_to_rgba` at sRGB and encodes
//! with `pleochroma::render_setup::png_encode::encode_preview_png`, the one function
//! both sides call.
//!
//! Only compiled under this crate's `render` feature, like `RenderRequest`.

use crate::scene::SceneState;
use serde::{Deserialize, Serialize};

/// The most items one [`BatchRenderRequest`] may carry. The worker refuses more with
/// `VALIDATION_FAILED`; the viewer's setting is clamped to this.
pub const MAX_BATCH_ITEMS: usize = 32;

/// Whether a request of `items` items fits a connection's credits
/// ([`Welcome::batch_credits`](super::Welcome::batch_credits)) with `outstanding` items
/// unanswered across its batches.
///
/// Accepts when `items` is 1 to [`MAX_BATCH_ITEMS`] and `outstanding + items` is at most
/// `credits`; the exact limit is accepted, one more is refused. `credits == 0` admits nothing:
/// such a server takes no batches.
#[must_use]
pub fn admits_items(outstanding: u32, items: u32, credits: u16) -> bool {
    usize::try_from(items).is_ok_and(|n| (1..=MAX_BATCH_ITEMS).contains(&n))
        && outstanding.saturating_add(items) <= u32::from(credits)
}

/// What a [`BatchRenderRequest`] wants back for each item. Variant order is
/// wire-load-bearing; append only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BatchReply {
    /// A finished, tone-mapped sRGB PNG per item, as `BATCH_ITEM_DONE`'s payload frame.
    /// Previews always use this.
    FinalPng,
}

/// One picture of a [`BatchRenderRequest`]: its scene and the sample range to trace.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BatchItem {
    /// Client-chosen id, unique within its batch, echoed on this item's replies.
    pub item_id: u32,
    /// The fully resolved scene to trace (studio-lit: an HDR environment is refused with
    /// `BATCH_ITEM_FAILED`).
    pub scene: SceneState,
    /// First absolute sample index.
    pub first_sample: u32,
    /// Number of samples; the tone-mapping divisor.
    pub samples: u32,
    /// Output width in pixels; must equal `scene.width`.
    pub width: u32,
    /// Output height in pixels; must equal `scene.height`.
    pub height: u32,
}

impl BatchItem {
    /// Whether the output size matches the scene, the only size a worker accepts.
    #[must_use]
    pub const fn output_matches_scene(&self) -> bool {
        self.width == self.scene.width && self.height == self.scene.height
    }
}

/// `-> BATCH_RENDER_REQUEST`: trace every item and reply with its picture -- see the
/// module doc comment for the reply sequence.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BatchRenderRequest {
    /// Client-chosen epoch id of the BATCH, echoed on every reply. Unique among the
    /// batches in flight on a connection.
    pub request_id: u32,
    /// What each item's reply carries.
    pub reply: BatchReply,
    /// The pictures, answered individually; at most [`MAX_BATCH_ITEMS`].
    pub items: Vec<BatchItem>,
}

#[cfg(test)]
mod tests {
    use super::{
        super::codec::{read_message, write_message},
        *,
    };

    fn scene(width: u32, height: u32) -> SceneState {
        crate::messages::test_scene::scene(width, height)
    }

    fn request(items: u32) -> BatchRenderRequest {
        BatchRenderRequest {
            request_id: 7,
            reply: BatchReply::FinalPng,
            items: (0..items)
                .map(|i| BatchItem {
                    item_id: i,
                    scene: scene(8 + i, 6),
                    first_sample: 64 * i,
                    samples: 16,
                    width: 8 + i,
                    height: 6,
                })
                .collect(),
        }
    }

    #[test]
    fn a_batch_request_round_trips_with_several_items() {
        let request = request(10);
        let mut buf = Vec::new();
        write_message(&mut buf, &request).unwrap();
        let decoded: BatchRenderRequest = read_message(&mut std::io::Cursor::new(buf)).unwrap();
        assert_eq!(decoded, request);
        assert!(decoded.items.iter().all(BatchItem::output_matches_scene));
    }

    #[test]
    fn a_full_batch_of_thirty_two_items_fits_one_control_frame() {
        let mut buf = Vec::new();
        let items = u32::try_from(MAX_BATCH_ITEMS).expect("the batch cap is small");
        write_message(&mut buf, &request(items)).unwrap();
        // The frame is `LEN_PREFIX_BYTES` of length followed by the payload; the payload
        // is what `MAX_CONTROL_FRAME_LEN` bounds.
        let payload = buf.len() - crate::framing::LEN_PREFIX_BYTES;
        assert!(
            payload < crate::framing::MAX_CONTROL_FRAME_LEN as usize,
            "32 round-brilliant items must stay under the control-frame cap, got {payload}"
        );
    }

    #[test]
    fn a_size_other_than_the_scenes_is_flagged() {
        let mut item = request(1).items.remove(0);
        item.width += 1;
        assert!(!item.output_matches_scene());
    }

    #[test]
    fn credits_admit_exactly_the_limit_and_refuse_one_more() {
        // 12 credits, 4 outstanding: 8 more items fit exactly, 9 do not.
        assert!(admits_items(4, 8, 12));
        assert!(!admits_items(4, 9, 12));
        // Empty and oversize requests are refused whatever the credits.
        assert!(!admits_items(0, 0, 12));
        assert!(!admits_items(0, 33, u16::MAX));
        assert!(admits_items(0, 32, 32));
        assert!(!admits_items(1, 32, 32));
        assert!(admits_items(0, 1, 1));
        assert!(!admits_items(1, 1, 1));
        // A saturated outstanding count never wraps into an accepting value.
        assert!(!admits_items(u32::MAX, 1, u16::MAX));
    }

    #[test]
    fn zero_credits_admit_no_batch() {
        assert!(!admits_items(0, 1, 0));
        let cap = u32::try_from(MAX_BATCH_ITEMS).expect("the batch cap is small");
        assert!(!admits_items(0, cap, 0));
    }

    #[test]
    fn the_reply_mode_discriminant_is_pinned() {
        assert_eq!(postcard::to_allocvec(&BatchReply::FinalPng).unwrap(), [0]);
    }
}
