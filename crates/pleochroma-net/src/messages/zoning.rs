//! The zoning wire extension (`render` feature only).
//!
//! Color zones travel BESIDE the scene, never inside it. The extension needs no protocol bump
//! of its own. A coordinator serves zoned scenes too (see the last section). Zones are sent
//! for every engine: the Ray-Traced engine renders them too.
//!
//! # Why a separate message
//!
//! [`pleochroma::optics::materials::GemMaterial::zoning`] is `serde(skip)`: a zoned material
//! serialises exactly like an unzoned one (its `absorption` is the base zone's tensor), so
//! `SceneState`, `BatchItem` and every pinned byte of a default build are untouched. The
//! zones follow in a [`ZoningPayload`] (`ClientMessage::ZoningPayload`, enum index 9; the
//! variants after it, up to index 13, were appended later), written immediately BEFORE the
//! request it belongs to; the receiving worker keeps it
//! by `request_id` and re-attaches the zones to the decoded scene
//! (`ZoningPayload::attach_to_scene` / `attach_to_batch`). The request is a render, a batch, or
//! an analysis of the stone (tilt curves, RI range, pattern score): an analysis of a zoned
//! material measures the zones too, so its request carries them like a render. A payload whose
//! request never claims it is dropped when the request ends.
//!
//! # The capability bit, and the proof a default build never sees it
//!
//! postcard is not self-describing and `Hello`/`Welcome` have no flags field, so the bit is a
//! TRAILING marker ([`ZONING_TAIL`], three bytes) after the encoded struct:
//!
//! 1. A zoning viewer writes `HELLO` + marker ([`write_hello_message`]).
//! 2. A worker's `read_hello` decodes with `postcard::from_bytes`, which ignores trailing
//!    bytes (postcard 1.1.3, `de::from_bytes` returns after the value without checking the
//!    remainder), so a DEFAULT worker pairs with a zoning viewer like any other and replies
//!    with a plain `WELCOME`.
//! 3. A zoning worker replies with `WELCOME` + marker ONLY when it saw the marker in the
//!    `HELLO` ([`write_welcome_message`]). A default viewer never sends the marker, so it never
//!    receives one: its handshake (which rejects any trailing byte after `WELCOME`) is
//!    unaffected.
//! 4. A zoning viewer strips the marker with [`split_welcome_tail`] and then decodes as usual:
//!    no marker means "no zoning support" (a default worker), the marker means "supported", any
//!    other trailing byte is refused.
//!
//! So the only bytes that differ between builds are the marker, and it appears only between two
//! zoning builds, or on a `HELLO` that a default worker provably ignores.
//!
//! # Through a coordinator
//!
//! A coordinator answers a zoning viewer with the marker too. It keeps the payload the viewer
//! sends ahead of a `RenderRequest` or `FinalImageRequest`, re-attaches the zones to the scene
//! (its own lane traces that scene as held), and writes a payload keyed by each chunk's own
//! `request_id` ahead of every `RenderRequest` it gives a joined worker. Its joined workers run
//! the same protocol version and release, so every one of them reads it.

use super::{Hello, NetError, Welcome};
use crate::{framing, scene::SceneState};
use pleochroma::optics::{
    materials::AbsorptionUnit,
    zoning::{ZonedAbsorption, ZoningError},
};
use serde::{Deserialize, Serialize};
use std::io::Write;

/// The capability marker appended after a `HELLO` / `WELCOME` by a zoning build.
///
/// It is `"ZN"` and a marker version. See the module doc comment.
pub const ZONING_TAIL: [u8; 3] = [0x5A, 0x4E, 0x01];

/// The most materials one [`ZoningPayload`] carries (one per batch item, so
/// [`super::MAX_BATCH_ITEMS`]).
pub const MAX_ZONED_ENTRIES: usize = super::MAX_BATCH_ITEMS;

/// The most absorption bands one band set of one zone may carry.
///
/// A band set is the ordinary, the extraordinary or the third direction. The cap is the one
/// the worker puts on a material's own bands. Every band is evaluated
/// for every path segment, so a count a peer chooses is a CPU cost it chooses.
pub const MAX_ZONE_BANDS: usize = 8;

/// One zoned material of a [`ZoningPayload`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ZonedMaterialEntry {
    /// `None`: the material of the request's single scene (`RenderRequest`,
    /// `FinalImageRequest`). `Some(id)`: the material of `BatchItem::item_id == id` in a
    /// `BatchRenderRequest`.
    pub item_id: Option<u32>,
    /// The zones to install on that scene's material (`GemMaterial::zoning`).
    pub zoning: ZonedAbsorption,
}

/// `-> ZONING_PAYLOAD`: the zones of the request that follows, keyed by its `request_id`.
///
/// Sent only to a peer that advertised the zoning capability. It carries no reply of its own.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ZoningPayload {
    /// The `request_id` of the `RenderRequest` / `FinalImageRequest` /
    /// `BatchRenderRequest` this payload belongs to.
    pub request_id: u32,
    /// The zoned materials, in a fixed order (single scene first, then batch items by
    /// ascending id).
    pub materials: Vec<ZonedMaterialEntry>,
}

/// Why a [`ZoningPayload`] cannot be applied.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ZoningPayloadError {
    /// The payload names more than [`MAX_ZONED_ENTRIES`] materials.
    TooManyEntries {
        /// How many it named.
        count: usize,
    },
    /// The payload has no entries.
    Empty,
    /// The same target appears twice.
    DuplicateTarget {
        /// The repeated target (`None` = the single scene).
        item_id: Option<u32>,
    },
    /// A single-scene payload (no `item_id`) was applied to a batch, or a batch payload to a
    /// single scene.
    WrongShape,
    /// An entry names a batch item the request does not have.
    UnknownItem {
        /// The missing item id.
        item_id: u32,
    },
    /// The zones fail [`ZonedAbsorption::validate`].
    Invalid {
        /// The target whose zones are invalid.
        item_id: Option<u32>,
        /// The validation failure.
        error: ZoningError,
    },
    /// The scene's material is not `PerMm`; zone lengths are millimetres.
    MaterialNotPerMm {
        /// The offending target.
        item_id: Option<u32>,
    },
    /// The scene has fluorescent emitters; they are not supported on a zoned material.
    FluorescentScene {
        /// The offending target.
        item_id: Option<u32>,
    },
    /// A zone of the payload carries more than [`MAX_ZONE_BANDS`] absorption bands in one
    /// band set.
    TooManyBands {
        /// The offending target.
        item_id: Option<u32>,
        /// The most bands any one set of any zone carries.
        count: usize,
    },
    /// The scene's plain `absorption` is not the payload's base zone, which it is documented
    /// to equal (a viewer builds the material with `GemMaterial::with_zoning`).
    BaseMismatch {
        /// The offending target.
        item_id: Option<u32>,
    },
}

impl std::fmt::Display for ZoningPayloadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        fn target(item_id: Option<u32>) -> String {
            item_id.map_or_else(|| "the scene".to_string(), |id| format!("batch item {id}"))
        }
        match self {
            Self::TooManyEntries { count } => write!(
                f,
                "zoning payload names {count} materials (at most {MAX_ZONED_ENTRIES})"
            ),
            Self::Empty => write!(f, "zoning payload names no materials"),
            Self::DuplicateTarget { item_id } => {
                write!(f, "zoning payload names {} twice", target(*item_id))
            }
            Self::WrongShape => write!(
                f,
                "zoning payload shape does not match the request (single scene versus batch)"
            ),
            Self::UnknownItem { item_id } => {
                write!(
                    f,
                    "zoning payload names batch item {item_id}, which the request lacks"
                )
            }
            Self::Invalid { item_id, error } => {
                write!(f, "zones for {} are invalid: {error}", target(*item_id))
            }
            Self::MaterialNotPerMm { item_id } => write!(
                f,
                "the material of {} is not per-millimeter, so it cannot carry zones",
                target(*item_id)
            ),
            Self::FluorescentScene { item_id } => write!(
                f,
                "{} has glowing emitters, which zoned materials do not support",
                target(*item_id)
            ),
            Self::TooManyBands { item_id, count } => write!(
                f,
                "zones for {} carry {count} absorption bands in one set (at most {MAX_ZONE_BANDS})",
                target(*item_id)
            ),
            Self::BaseMismatch { item_id } => write!(
                f,
                "the absorption of {} is not the base zone of its zones",
                target(*item_id)
            ),
        }
    }
}

impl std::error::Error for ZoningPayloadError {}

/// Checks that `zoning` may be installed on `scene`'s material.
///
/// The zones validate and carry at most [`MAX_ZONE_BANDS`] bands per set, the material is
/// per-millimetre (zone lengths are millimetres), the scene is not fluorescent, and the
/// material's own `absorption` is the base zone's tensor.
///
/// Installing is then just `scene.material.zoning = Some(zoning.clone())`: the material's
/// `absorption` / `absorption_unit` are left as they arrived. The viewer built the material with
/// `GemMaterial::with_zoning`, so they already hold the base zone (the only thing that crosses
/// the wire), and the sizing step has already run on the viewer's side.
fn check(
    scene: &SceneState,
    zoning: &ZonedAbsorption,
    item_id: Option<u32>,
) -> Result<(), ZoningPayloadError> {
    zoning
        .validate()
        .map_err(|error| ZoningPayloadError::Invalid { item_id, error })?;
    let most_bands = std::iter::once(&zoning.base)
        .chain(zoning.zones.iter().map(|zone| &zone.absorption))
        .map(|zone| {
            let tensor = &zone.tensor;
            tensor
                .o_ray
                .len()
                .max(tensor.e_ray.len())
                .max(tensor.beta_ray.as_ref().map_or(0, Vec::len))
        })
        .max()
        .unwrap_or(0);
    if most_bands > MAX_ZONE_BANDS {
        return Err(ZoningPayloadError::TooManyBands {
            item_id,
            count: most_bands,
        });
    }
    if scene.material.absorption_unit != AbsorptionUnit::PerMm {
        return Err(ZoningPayloadError::MaterialNotPerMm { item_id });
    }
    if !scene.fluorescence.is_empty() {
        return Err(ZoningPayloadError::FluorescentScene { item_id });
    }
    if scene.material.absorption != zoning.base.tensor {
        return Err(ZoningPayloadError::BaseMismatch { item_id });
    }
    Ok(())
}

impl ZoningPayload {
    /// The payload for a single-scene request, or `None` when the scene's material has no
    /// zones (nothing to send).
    #[must_use]
    pub fn for_scene(request_id: u32, scene: &SceneState) -> Option<Self> {
        scene.material.zoning.as_ref().map(|zoning| Self {
            request_id,
            materials: vec![ZonedMaterialEntry {
                item_id: None,
                zoning: zoning.clone(),
            }],
        })
    }

    /// The payload for a batch, one entry per zoned item in item order, or `None` when no
    /// item is zoned.
    #[must_use]
    pub fn for_batch(request_id: u32, items: &[super::BatchItem]) -> Option<Self> {
        let mut materials: Vec<ZonedMaterialEntry> = items
            .iter()
            .filter_map(|item| {
                item.scene
                    .material
                    .zoning
                    .as_ref()
                    .map(|zoning| ZonedMaterialEntry {
                        item_id: Some(item.item_id),
                        zoning: zoning.clone(),
                    })
            })
            .collect();
        if materials.is_empty() {
            return None;
        }
        materials.sort_by_key(|entry| entry.item_id);
        Some(Self {
            request_id,
            materials,
        })
    }

    /// Checks the payload's own shape (count, duplicates), without looking at any scene.
    ///
    /// # Errors
    ///
    /// [`ZoningPayloadError::Empty`], [`ZoningPayloadError::TooManyEntries`] or
    /// [`ZoningPayloadError::DuplicateTarget`].
    pub fn check_shape(&self) -> Result<(), ZoningPayloadError> {
        if self.materials.is_empty() {
            return Err(ZoningPayloadError::Empty);
        }
        if self.materials.len() > MAX_ZONED_ENTRIES {
            return Err(ZoningPayloadError::TooManyEntries {
                count: self.materials.len(),
            });
        }
        for (index, entry) in self.materials.iter().enumerate() {
            if self.materials[..index]
                .iter()
                .any(|earlier| earlier.item_id == entry.item_id)
            {
                return Err(ZoningPayloadError::DuplicateTarget {
                    item_id: entry.item_id,
                });
            }
        }
        Ok(())
    }

    /// Installs the zones on a single-scene request's `scene` (after validating them).
    ///
    /// # Errors
    ///
    /// Any [`ZoningPayloadError`]; `scene` is left untouched on error.
    pub fn attach_to_scene(&self, scene: &mut SceneState) -> Result<(), ZoningPayloadError> {
        self.check_shape()?;
        let [entry] = self.materials.as_slice() else {
            return Err(ZoningPayloadError::WrongShape);
        };
        if entry.item_id.is_some() {
            return Err(ZoningPayloadError::WrongShape);
        }
        check(scene, &entry.zoning, None)?;
        scene.material.zoning = Some(entry.zoning.clone());
        Ok(())
    }

    /// Installs the zones on the named items of a batch (after validating every entry).
    ///
    /// # Errors
    ///
    /// Any [`ZoningPayloadError`]; `items` is left untouched on error.
    pub fn attach_to_batch(
        &self,
        items: &mut [super::BatchItem],
    ) -> Result<(), ZoningPayloadError> {
        self.check_shape()?;
        // Validate everything first so a failure leaves the batch as it was.
        let mut targets: Vec<(usize, &ZonedAbsorption)> = Vec::with_capacity(self.materials.len());
        for entry in &self.materials {
            let Some(item_id) = entry.item_id else {
                return Err(ZoningPayloadError::WrongShape);
            };
            let Some(index) = items.iter().position(|item| item.item_id == item_id) else {
                return Err(ZoningPayloadError::UnknownItem { item_id });
            };
            check(&items[index].scene, &entry.zoning, Some(item_id))?;
            targets.push((index, &entry.zoning));
        }
        for (index, zoning) in targets {
            items[index].scene.material.zoning = Some(zoning.clone());
        }
        Ok(())
    }
}

/// Writes `payload` as a `ClientMessage::ZoningPayload` frame.
///
/// Only send it to a peer that advertised the zoning capability ([`Welcome::zoning`]).
///
/// # Errors
///
/// [`NetError`] if encoding or writing fails, and [`NetError::Framing`] with `FrameTooLarge`
/// (before anything is written) if the encoding is over the control-frame bound every reader
/// applies.
pub fn write_zoning_payload<W: Write>(
    writer: &mut W,
    payload: &ZoningPayload,
) -> Result<(), NetError> {
    // The encoding of `ClientMessage::ZoningPayload(Box::new(payload))` is the variant index
    // and then the payload; writing it so does not clone the payload to box it (the test
    // `the_payload_is_written_as_the_tagged_variant` pins the equality).
    let body = postcard::to_allocvec(payload)?;
    let mut bytes = Vec::with_capacity(body.len() + 1);
    bytes.push(ZONING_PAYLOAD_VARIANT_INDEX);
    bytes.extend_from_slice(&body);
    super::codec::write_control_frame(writer, &bytes)
}

/// The `postcard` index of `ClientMessage::ZoningPayload`.
const ZONING_PAYLOAD_VARIANT_INDEX: u8 = 9;

/// Writes `hello` as one frame, appending [`ZONING_TAIL`] when `hello.zoning` is set.
///
/// With `hello.zoning == false` the frame is byte-identical to
/// [`super::write_message`]'s.
///
/// # Errors
///
/// [`NetError`] if encoding or writing fails.
pub fn write_hello_message<W: Write>(writer: &mut W, hello: &Hello) -> Result<(), NetError> {
    let mut bytes = postcard::to_allocvec(hello)?;
    if hello.zoning {
        bytes.extend_from_slice(&ZONING_TAIL);
    }
    framing::write_frame(writer, &bytes)?;
    Ok(())
}

/// Writes `welcome` as one frame, appending [`ZONING_TAIL`] when `welcome.zoning` is set.
///
/// A worker must set `welcome.zoning` only if the `HELLO` it answers carried the marker
/// (`Hello::zoning`) -- see the module doc comment.
///
/// # Errors
///
/// [`NetError`] if encoding or writing fails.
pub fn write_welcome_message<W: Write>(writer: &mut W, welcome: &Welcome) -> Result<(), NetError> {
    let mut bytes = postcard::to_allocvec(welcome)?;
    if welcome.zoning {
        bytes.extend_from_slice(&ZONING_TAIL);
    }
    framing::write_frame(writer, &bytes)?;
    Ok(())
}

/// Decodes a `HELLO` frame body, setting [`Hello::zoning`] iff the bytes after the struct are
/// exactly [`ZONING_TAIL`].
///
/// Any other trailing bytes are ignored, as a default build ignores all of them.
///
/// # Errors
///
/// [`postcard::Error`] if the struct does not decode.
pub fn hello_from_bytes(bytes: &[u8]) -> Result<Hello, postcard::Error> {
    let (mut hello, rest) = postcard::take_from_bytes::<Hello>(bytes)?;
    hello.zoning = rest == ZONING_TAIL;
    Ok(hello)
}

/// Splits the capability marker off a `WELCOME` reply frame.
///
/// When `raw` decodes as a [`Welcome`] followed by exactly [`ZONING_TAIL`], returns the frame
/// without the marker and `true`; otherwise returns `raw` unchanged and `false`. The client
/// handshake then runs its usual "decode, remainder must be empty" check on the result, so
/// every OTHER trailing byte is still refused, and sets [`Welcome::zoning`] from the flag.
#[must_use]
pub fn split_welcome_tail(mut raw: Vec<u8>) -> (Vec<u8>, bool) {
    let has_tail = matches!(
        postcard::take_from_bytes::<Welcome>(&raw),
        Ok((_, rest)) if rest == ZONING_TAIL
    );
    if has_tail {
        raw.truncate(raw.len() - ZONING_TAIL.len());
    }
    (raw, has_tail)
}

#[cfg(test)]
mod tests {
    use super::{
        super::{
            BatchItem, ClientMessage, PROTOCOL_VERSION, PayloadEncoding, read_message,
            write_message,
        },
        *,
    };
    use pleochroma::optics::{
        absorption::AbsorptionTensor,
        zoning::{Zone, ZoneAbsorption, ZoneShape},
    };

    fn zoned() -> ZonedAbsorption {
        let mut zoned =
            ZonedAbsorption::new(ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(vec![])));
        zoned.zones.push(Zone {
            shape: ZoneShape::HalfSpace {
                normal: glam::DVec3::X,
                offset: 0.5,
            },
            absorption: ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(vec![])),
        });
        zoned
    }

    fn scene(zoning: Option<ZonedAbsorption>) -> SceneState {
        let mut scene = crate::messages::test_scene::scene(8, 8);
        if let Some(zoning) = zoning {
            scene.material = scene.material.with_zoning(zoning);
        }
        scene
    }

    fn item(item_id: u32, zoning: Option<ZonedAbsorption>) -> BatchItem {
        BatchItem {
            item_id,
            scene: scene(zoning),
            first_sample: 0,
            samples: 4,
            width: 8,
            height: 8,
        }
    }

    /// The scene a zoned material sends over the wire is byte-identical to the same
    /// material's scene without the zones field: `zoning` is `serde(skip)`.
    #[test]
    fn a_zoned_scene_serialises_like_its_unzoned_twin() {
        let zoned_scene = scene(Some(zoned()));
        let mut stripped = zoned_scene.clone();
        stripped.material.zoning = None;
        assert_eq!(
            postcard::to_allocvec(&zoned_scene).unwrap(),
            postcard::to_allocvec(&stripped).unwrap()
        );
    }

    /// Postcard always writes `follows_axis` (it cannot omit a field), and both values survive.
    #[test]
    fn the_follows_axis_flag_travels_with_the_zones() {
        let plain = zoned();
        let mut follows = zoned();
        follows.follows_axis = true;
        let plain_bytes = postcard::to_allocvec(&plain).unwrap();
        let follows_bytes = postcard::to_allocvec(&follows).unwrap();
        assert_eq!(plain_bytes.len(), follows_bytes.len(), "a fixed-width byte");
        assert_eq!(
            postcard::from_bytes::<ZonedAbsorption>(&plain_bytes).unwrap(),
            plain
        );
        assert_eq!(
            postcard::from_bytes::<ZonedAbsorption>(&follows_bytes).unwrap(),
            follows
        );
    }

    #[test]
    fn zoning_payload_round_trips_for_a_scene_and_for_a_batch() {
        let single = ZoningPayload::for_scene(5, &scene(Some(zoned()))).unwrap();
        let mut buf = Vec::new();
        write_zoning_payload(&mut buf, &single).unwrap();
        let decoded: ClientMessage = read_message(&mut std::io::Cursor::new(buf)).unwrap();
        assert_eq!(decoded, ClientMessage::ZoningPayload(Box::new(single)));

        let items = vec![
            item(3, Some(zoned())),
            item(1, None),
            item(2, Some(zoned())),
        ];
        let batch = ZoningPayload::for_batch(9, &items).unwrap();
        assert_eq!(
            batch
                .materials
                .iter()
                .map(|m| m.item_id)
                .collect::<Vec<_>>(),
            vec![Some(2), Some(3)],
            "zoned items only, ascending"
        );
        let mut buf = Vec::new();
        write_message(
            &mut buf,
            &ClientMessage::ZoningPayload(Box::new(batch.clone())),
        )
        .unwrap();
        let decoded: ClientMessage = read_message(&mut std::io::Cursor::new(buf)).unwrap();
        assert_eq!(decoded, ClientMessage::ZoningPayload(Box::new(batch)));

        assert!(ZoningPayload::for_scene(1, &scene(None)).is_none());
        assert!(ZoningPayload::for_batch(1, &[item(1, None)]).is_none());
    }

    /// zones are sent for every engine; a Ray-Traced zoned scene or batch item
    /// gets its payload like a Path-Traced one.
    #[test]
    fn a_ray_traced_zoned_scene_and_batch_item_get_their_payload() {
        use pleochroma::renderer::engine::{EngineSpec, RayOptions, RenderEngine};
        let ray = EngineSpec {
            engine: RenderEngine::RayTraced,
            ray: RayOptions {
                aa_taps: 4,
                fire: false,
            },
        };
        let mut zoned_scene = scene(Some(zoned()));
        zoned_scene.engine = ray;
        let single = ZoningPayload::for_scene(3, &zoned_scene).expect("a payload");
        assert_eq!(single.materials.len(), 1);
        let mut zoned_item = item(5, Some(zoned()));
        zoned_item.scene.engine = ray;
        let batch = ZoningPayload::for_batch(4, &[zoned_item]).expect("a payload");
        assert_eq!(batch.materials[0].item_id, Some(5));
    }

    /// `write_zoning_payload` serializes from the borrow, without boxing a clone, and
    /// writes the bytes the tagged variant encodes to.
    #[test]
    fn the_payload_is_written_as_the_tagged_variant() {
        let payload = ZoningPayload::for_scene(5, &scene(Some(zoned()))).unwrap();
        let mut direct = Vec::new();
        write_zoning_payload(&mut direct, &payload).unwrap();
        let mut tagged = Vec::new();
        write_message(
            &mut tagged,
            &ClientMessage::ZoningPayload(Box::new(payload)),
        )
        .unwrap();
        assert_eq!(direct, tagged);
    }

    /// Appended at the END of `ClientMessage`: every older variant keeps its index.
    #[test]
    fn the_variant_is_appended_at_index_nine_and_older_indices_do_not_move() {
        let payload = ZoningPayload::for_scene(1, &scene(Some(zoned()))).unwrap();
        let tagged =
            postcard::to_allocvec(&ClientMessage::ZoningPayload(Box::new(payload))).unwrap();
        assert_eq!(tagged[0], 9);
        assert_eq!(
            postcard::to_allocvec(&ClientMessage::Cancel(super::super::Cancel {
                request_id: 1
            }))
            .unwrap()[0],
            0
        );
        assert_eq!(
            postcard::to_allocvec(&ClientMessage::Ping { nonce: 1 }).unwrap()[0],
            4
        );
        assert_eq!(
            PROTOCOL_VERSION, 53,
            "zoning itself needs no protocol bump; the pinned value moves with the other changes, and 53 appended the match count of a library search"
        );
    }

    #[test]
    fn attach_to_scene_installs_the_zones_and_a_stripped_wire_scene_renders_the_same() {
        let local = scene(Some(zoned()));
        // What the worker receives: the scene as decoded (zones skipped) ...
        let bytes = postcard::to_allocvec(&local).unwrap();
        let mut received: SceneState = postcard::from_bytes(&bytes).unwrap();
        assert!(received.material.zoning.is_none());
        // ... plus the payload.
        let payload = ZoningPayload::for_scene(4, &local).unwrap();
        payload.attach_to_scene(&mut received).unwrap();
        assert_eq!(received.material, local.material);
        assert_eq!(received, local);
    }

    #[test]
    fn attach_to_batch_installs_only_the_named_items() {
        let items_local = vec![
            item(1, Some(zoned())),
            item(2, None),
            item(3, Some(zoned())),
        ];
        let payload = ZoningPayload::for_batch(2, &items_local).unwrap();
        let mut received: Vec<BatchItem> = items_local
            .iter()
            .map(|i| {
                let mut stripped = i.clone();
                stripped.scene.material.zoning = None;
                stripped
            })
            .collect();
        payload.attach_to_batch(&mut received).unwrap();
        assert_eq!(received, items_local);
    }

    #[test]
    fn a_bad_payload_is_refused_and_leaves_the_scene_untouched() {
        let mut target = scene(None);
        // Not per-mm.
        target.material.absorption_unit = AbsorptionUnit::ModelUnit;
        let payload = ZoningPayload::for_scene(1, &scene(Some(zoned()))).unwrap();
        assert_eq!(
            payload.attach_to_scene(&mut target),
            Err(ZoningPayloadError::MaterialNotPerMm { item_id: None })
        );
        assert!(target.material.zoning.is_none());

        // Invalid zones: five zones.
        let mut too_many = zoned();
        for _ in 0..5 {
            let zone = too_many.zones[0].clone();
            too_many.zones.push(zone);
        }
        let mut target = scene(Some(zoned()));
        target.material.zoning = None;
        let bad = ZoningPayload {
            request_id: 1,
            materials: vec![ZonedMaterialEntry {
                item_id: None,
                zoning: too_many,
            }],
        };
        assert!(matches!(
            bad.attach_to_scene(&mut target),
            Err(ZoningPayloadError::Invalid { item_id: None, .. })
        ));
        assert!(target.material.zoning.is_none());

        // Wrong shape and unknown item.
        let batch_payload = ZoningPayload::for_batch(1, &[item(7, Some(zoned()))]).unwrap();
        assert_eq!(
            batch_payload.attach_to_scene(&mut scene(None)),
            Err(ZoningPayloadError::WrongShape)
        );
        let mut items = vec![item(1, None)];
        assert_eq!(
            batch_payload.attach_to_batch(&mut items),
            Err(ZoningPayloadError::UnknownItem { item_id: 7 })
        );
        assert_eq!(
            ZoningPayload {
                request_id: 1,
                materials: Vec::new()
            }
            .check_shape(),
            Err(ZoningPayloadError::Empty)
        );
    }

    /// a payload may not choose how many bands every path segment evaluates, and the scene's
    /// own absorption must be the base zone it is documented to equal.
    #[test]
    fn band_counts_are_capped_and_the_base_zone_must_match_the_material() {
        use pleochroma::optics::absorption::AbsorptionBand;

        let band = AbsorptionBand::new(550.0, 20.0, 0.1);
        let crowded = |count: usize| {
            let mut zoning = zoned();
            zoning.zones[0].absorption =
                ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(vec![band; count]));
            zoning
        };

        let mut target = scene(None);
        target.material.absorption_unit = AbsorptionUnit::PerMm;
        let payload = ZoningPayload {
            request_id: 1,
            materials: vec![ZonedMaterialEntry {
                item_id: None,
                zoning: crowded(MAX_ZONE_BANDS + 1),
            }],
        };
        assert_eq!(
            payload.attach_to_scene(&mut target),
            Err(ZoningPayloadError::TooManyBands {
                item_id: None,
                count: MAX_ZONE_BANDS + 1
            })
        );
        assert!(target.material.zoning.is_none());

        // At the cap, with a material built from the zones, the payload attaches.
        let ok = crowded(MAX_ZONE_BANDS);
        let mut built = scene(Some(ok.clone()));
        built.material.zoning = None;
        let payload = ZoningPayload {
            request_id: 1,
            materials: vec![ZonedMaterialEntry {
                item_id: None,
                zoning: ok,
            }],
        };
        payload.attach_to_scene(&mut built).unwrap();

        // The material's absorption is not the payload's base zone.
        let mut other = scene(Some(zoned()));
        other.material.zoning = None;
        other.material.absorption =
            AbsorptionTensor::isotropic(vec![AbsorptionBand::new(600.0, 30.0, 0.5)]);
        assert_eq!(
            ZoningPayload::for_scene(1, &scene(Some(zoned())))
                .unwrap()
                .attach_to_scene(&mut other),
            Err(ZoningPayloadError::BaseMismatch { item_id: None })
        );
    }

    mod handshake_tests;
    mod softness_tests;
    mod wire_bounds_tests;
}
