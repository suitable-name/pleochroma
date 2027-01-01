//! Tests of the size bound on a written zoning payload.

use super::*;
use crate::{framing, messages::NetError};
use pleochroma::optics::{absorption::AbsorptionBand, zoning::ZoneAbsorption};

/// a payload whose encoding is over the control-frame bound is refused by the writer
/// before any byte goes out (every reader would drop the connection with `FrameTooLarge`),
/// and a payload at a normal size is written and read back.
#[test]
fn an_oversized_zoning_payload_is_refused_before_anything_is_written() {
    let band = AbsorptionBand::new(550.0, 20.0, 0.1);
    let mut zoning = zoned();
    zoning.zones[0].absorption =
        ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(vec![band; 200_000]));
    let payload = ZoningPayload {
        request_id: 1,
        materials: vec![ZonedMaterialEntry {
            item_id: None,
            zoning,
        }],
    };
    let mut wire = Vec::new();
    let err = write_zoning_payload(&mut wire, &payload).unwrap_err();
    assert!(
        matches!(
            err,
            NetError::Framing(framing::FramingError::FrameTooLarge { max, .. })
                if max == framing::MAX_CONTROL_FRAME_LEN
        ),
        "{err:?}"
    );
    assert!(wire.is_empty(), "nothing is written before the refusal");

    let small = ZoningPayload::for_scene(1, &scene(Some(zoned()))).unwrap();
    write_zoning_payload(&mut wire, &small).unwrap();
    let back: ClientMessage = read_message(&mut wire.as_slice()).unwrap();
    assert_eq!(back, ClientMessage::ZoningPayload(Box::new(small)));
}
