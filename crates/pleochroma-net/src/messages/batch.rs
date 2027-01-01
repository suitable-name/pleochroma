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
//! <- PROGRESS            { request_id, samples_done, rows_done } -- heartbeat, at least every 2 s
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
//! # Who serves batches
//!
//! A plain worker serves a batch on its own pipeline. Since protocol 48 a coordinator serves
//! batches too: it forwards the items to its joined workers' batch sessions and to its own
//! lane, and passes each finished PNG through unchanged, so a viewer sees the same protocol
//! whichever one it talks to. A joined worker reports the credits its session admits in
//! `Hello::batch_credits`; the coordinator's own [`Welcome::batch_credits`](super::Welcome)
//! covers all of its machines.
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

use crate::{framing::MAX_CONTROL_FRAME_LEN, scene::SceneState};
use serde::{Deserialize, Serialize};

/// The most items one [`BatchRenderRequest`] may carry. The worker refuses more with
/// `VALIDATION_FAILED`; the viewer's setting is clamped to this.
pub const MAX_BATCH_ITEMS: usize = 32;

/// The largest encoded [`BatchRenderRequest`] a client builds.
///
/// The length is that of the whole `ClientMessage::BatchRenderRequest`, the bytes that are
/// sent.
///
/// It is seven eighths of the control
/// frame ([`MAX_CONTROL_FRAME_LEN`], 1 MiB) every server reads a request under, so the frame
/// has room for the envelope around the request.
///
/// One entry of a plain round brilliant is about 2 KiB, so 32 of them fit easily; a scene
/// may carry up to [`crate::scene::MAX_PLANES`] planes of 16 bytes each (64 KiB), and a few such
/// entries do not fit. A client checks [`check_batch_fits`] before it sends and splits the batch.
pub const MAX_BATCH_REQUEST_BYTES: usize = (MAX_CONTROL_FRAME_LEN as usize / 8) * 7;

/// The most bytes a `ClientMessage::BatchRenderRequest` takes beside its items.
///
/// The tag of the message takes 1 byte (its index is under 128), the request id up to 5 (a
/// `u32` as varint), the reply kind 1 and the list length 1 ([`MAX_BATCH_ITEMS`] is under 128):
/// 8 bytes.
pub const MAX_BATCH_ENVELOPE_BYTES: usize = 8;

/// The bytes the items of one request may take together: a request within this budget is
/// within [`MAX_BATCH_REQUEST_BYTES`].
pub const BATCH_ITEMS_BUDGET: usize = MAX_BATCH_REQUEST_BYTES - MAX_BATCH_ENVELOPE_BYTES;

/// How many leading items of `sizes` (each item's encoded size in bytes) fit one request of at
/// most `budget` bytes. Pure, for the dispatcher's trim.
///
/// An item that alone exceeds `budget` is never kept: forcing it into a request would only cost
/// the connection. The builder refuses such an item first ([`lone_item_refusal`]), so for every
/// item it passes this returns at least one.
#[must_use]
pub fn items_fitting(sizes: &[usize], budget: usize) -> usize {
    let mut total = 0_usize;
    let mut kept = 0;
    for &size in sizes {
        if total.saturating_add(size) > budget {
            break;
        }
        total += size;
        kept += 1;
    }
    kept
}

/// Why a batch item whose encoding is `item_len` bytes cannot be sent at all, even alone in its
/// request: a sentence with the size and `budget`; `None` when it fits.
///
/// The batch builder asks it for every item before the request is built.
#[must_use]
pub fn lone_item_refusal(item_len: usize, budget: usize) -> Option<String> {
    (item_len > budget).then(|| {
        format!(
            "one picture encodes to {item_len} bytes, over the {budget} bytes a request has for \
             its pictures"
        )
    })
}

/// Whether a batch request whose encoding is `encoded_len` bytes (`items` entries) fits one
/// control frame.
///
/// `encoded_len` is the length of the whole `ClientMessage::BatchRenderRequest`.
///
/// # Errors
///
/// A sentence with the numbers: the size, the limit and how many entries the request has.
pub fn check_batch_fits(encoded_len: usize, items: usize) -> Result<(), String> {
    if encoded_len > MAX_BATCH_REQUEST_BYTES {
        return Err(format!(
            "a batch of {items} item(s) encodes to {encoded_len} bytes, over the \
             {MAX_BATCH_REQUEST_BYTES}-byte limit of one request ({MAX_CONTROL_FRAME_LEN} bytes \
             per control message); send fewer items per batch"
        ));
    }
    Ok(())
}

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

    /// The bytes this item takes in a request.
    ///
    /// An item is measured with the id it has; every id under 128 takes the same one byte, so
    /// it may be measured with id 0.
    ///
    /// # Errors
    ///
    /// When the item cannot be encoded.
    pub fn encoded_len(&self) -> Result<usize, postcard::Error> {
        postcard::to_allocvec(self).map(|bytes| bytes.len())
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

    /// The encoded size of a request of `count` items, each with a scene of `planes` planes.
    fn encoded_len(count: u32, planes: usize) -> usize {
        let mut request = request(count);
        for item in &mut request.items {
            let first = item.scene.planes[0];
            item.scene.planes = vec![first; planes];
        }
        postcard::to_allocvec(&request).unwrap().len()
    }

    /// the arithmetic. One entry of a 2000-plane scene is about 32 KiB, so only about 28
    /// of the 32 allowed entries fit the limit. The request at the limit is accepted and the
    /// one with one more entry is refused with the numbers.
    #[test]
    fn a_batch_is_accepted_at_the_limit_and_refused_one_entry_over() {
        let planes = 2000;
        let max_items = u32::try_from(MAX_BATCH_ITEMS).unwrap();
        let fitting = (1..=max_items)
            .take_while(|count| encoded_len(*count, planes) <= MAX_BATCH_REQUEST_BYTES)
            .last()
            .expect("one entry fits");
        assert!(fitting < max_items, "the sample must outgrow the limit");

        let at = encoded_len(fitting, planes);
        assert_eq!(check_batch_fits(at, fitting as usize), Ok(()));
        assert_eq!(check_batch_fits(MAX_BATCH_REQUEST_BYTES, 1), Ok(()));

        let over = encoded_len(fitting + 1, planes);
        let message = check_batch_fits(over, fitting as usize + 1).unwrap_err();
        assert!(message.contains(&over.to_string()), "{message}");
        assert!(
            message.contains(&MAX_BATCH_REQUEST_BYTES.to_string()),
            "{message}"
        );
        assert!(
            check_batch_fits(MAX_BATCH_REQUEST_BYTES + 1, 1)
                .unwrap_err()
                .contains("fewer items")
        );
    }

    #[test]
    fn a_request_filled_to_the_budget_passes_the_check_of_the_whole_request() {
        let item = |planes: usize| {
            let mut item = request(1).items.remove(0);
            let first = item.scene.planes[0];
            item.scene.planes = vec![first; planes];
            item
        };
        let len = |planes: usize| item(planes).encoded_len().unwrap();
        let full = len(2000);
        let mut plane_counts = Vec::new();
        let mut sum = 0;
        while sum + 2 * full <= BATCH_ITEMS_BUDGET {
            plane_counts.push(2000);
            sum += full;
        }
        let mut last = 2000;
        while sum + len(last + 1) <= BATCH_ITEMS_BUDGET {
            last += 1;
        }
        plane_counts.push(last);
        sum += len(last);
        assert!(BATCH_ITEMS_BUDGET - sum < 16, "one plane more does not fit");

        let items: Vec<BatchItem> = (0_u32..)
            .zip(plane_counts)
            .map(|(item_id, planes)| BatchItem {
                item_id,
                ..item(planes)
            })
            .collect();
        let count = items.len();
        let message = crate::messages::ClientMessage::BatchRenderRequest(Box::new(
            BatchRenderRequest {
                request_id: u32::MAX,
                reply: BatchReply::FinalPng,
                items,
            },
        ));
        let encoded = postcard::to_allocvec(&message).unwrap().len();
        assert!(encoded <= MAX_BATCH_REQUEST_BYTES, "{encoded}");
        assert_eq!(check_batch_fits(encoded, count), Ok(()));
        assert_eq!(
            items_fitting(&[MAX_BATCH_REQUEST_BYTES], BATCH_ITEMS_BUDGET),
            0
        );
    }

    #[test]
    fn the_envelope_is_never_larger_than_its_constant() {
        for (items, request_id, expected) in [
            (1, 1, 4),
            (1, u32::MAX, 8),
            (32, 1, 4),
            (32, u32::MAX, 8),
        ] {
            let mut request = request(items);
            request.request_id = request_id;
            let of_items: usize = request
                .items
                .iter()
                .map(|item| item.encoded_len().unwrap())
                .sum();
            let message = crate::messages::ClientMessage::BatchRenderRequest(Box::new(request));
            let whole = postcard::to_allocvec(&message).unwrap().len();
            assert_eq!(whole - of_items, expected, "{items} {request_id}");
        }
        assert_eq!(MAX_BATCH_ENVELOPE_BYTES, 8);
        assert_eq!(BATCH_ITEMS_BUDGET + 8, MAX_BATCH_REQUEST_BYTES);
    }

    #[test]
    fn items_fitting_stops_at_the_budget_and_never_keeps_an_item_that_alone_exceeds_it() {
        assert_eq!(items_fitting(&[], 100), 0);
        assert_eq!(items_fitting(&[500], 100), 0);
        assert_eq!(items_fitting(&[100], 100), 1);
        assert_eq!(items_fitting(&[40, 40, 40], 100), 2);
        assert_eq!(items_fitting(&[40, 40, 40], 120), 3);
        assert_eq!(items_fitting(&[40, 500, 40], 100), 1);
    }

    /// The request limit sits inside the control frame every server reads.
    #[test]
    fn the_batch_request_limit_is_below_the_control_frame() {
        assert!(MAX_BATCH_REQUEST_BYTES < MAX_CONTROL_FRAME_LEN as usize);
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
