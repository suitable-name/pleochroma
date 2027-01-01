//! What a batch may bring: admission against the ids and credits, the check of one item, and
//! the picture an item is answered with.

use super::{super::pipeline_impl::encode_picture, *};

/// Credits that fit any one batch, so a refusal in these tests is never about the credits.
const ROOM: u16 = 64;

#[test]
fn a_well_formed_batch_is_admitted() {
    assert!(check_admission(&request(1, &[0, 1, 2]), &[], 0, ROOM).is_ok());
    assert!(check_admission(&request(2, &[0]), &[1], 1, ROOM).is_ok());
}

#[test]
fn a_duplicate_batch_id_empty_oversized_or_duplicate_items_are_refused() {
    let err = check_admission(&request(1, &[0]), &[1], 0, ROOM).unwrap_err();
    assert!(err.contains("already in flight"), "{err}");
    assert!(check_admission(&request(1, &[]), &[], 0, ROOM).is_err());
    let too_many: Vec<u32> =
        (0..=u32::try_from(MAX_BATCH_ITEMS).expect("the batch cap is small")).collect();
    assert!(check_admission(&request(1, &too_many), &[], 0, ROOM).is_err());
    let at_cap: Vec<u32> =
        (0..u32::try_from(MAX_BATCH_ITEMS).expect("the batch cap is small")).collect();
    assert!(check_admission(&request(1, &at_cap), &[], 0, ROOM).is_ok());
    assert!(check_admission(&request(1, &[4, 5, 4]), &[], 0, ROOM).is_err());
}

#[test]
fn credits_admit_exactly_the_free_items_and_refuse_one_more() {
    // 10 credits, 6 items outstanding: four more fit, five do not.
    assert!(check_admission(&request(2, &[0, 1, 2, 3]), &[1], 6, 10).is_ok());
    let err = check_admission(&request(2, &[0, 1, 2, 3, 4]), &[1], 6, 10).unwrap_err();
    assert!(err.contains("credits"), "{err}");
    // Nothing outstanding: the whole grant fits at once, in one request.
    let ten: Vec<u32> = (0..10).collect();
    assert!(check_admission(&request(1, &ten), &[], 0, 10).is_ok());
    let eleven: Vec<u32> = (0..11).collect();
    assert!(check_admission(&request(1, &eleven), &[], 0, 10).is_err());
}

#[test]
fn any_number_of_batches_fits_while_the_items_fit_and_no_credits_admit_nothing() {
    // Three unfinished batches are fine while the items fit the credits.
    assert!(check_admission(&request(4, &[0]), &[1, 2, 3], 3, 10).is_ok());
    // Without credits no batch fits, however few are in flight.
    let err = check_admission(&request(4, &[0]), &[], 0, 0).unwrap_err();
    assert!(err.contains("credits"), "{err}");
}

#[test]
fn an_item_with_a_size_mismatch_zero_samples_or_an_hdr_scene_fails_alone() {
    assert!(check_item(&item(0)).is_ok());

    let mut wrong_size = item(0);
    wrong_size.width = 5;
    assert!(check_item(&wrong_size).unwrap_err().contains("must equal"));

    let mut no_samples = item(0);
    no_samples.samples = 0;
    assert!(check_item(&no_samples).is_err());

    let mut hdr = item(0);
    hdr.scene.environment =
        pleochroma_net::scene::SceneEnvironment::Hdr(pleochroma_net::scene::HdrEnvironment {
            content_hash: [1; 32],
            width: 64,
            height: 32,
        });
    assert!(check_item(&hdr).unwrap_err().contains("HDR"));
}

#[test]
fn a_picture_encodes_to_the_shared_preview_png() {
    let accum = vec![Vec3::new(0.4, 0.3, 0.2) * 4.0; 16];
    let (event, payload) = encode_picture(Picture {
        request_id: 5,
        item_id: 9,
        samples: 4,
        width: 4,
        height: 4,
        accum: accum.clone(),
        lost: {
            let mut lost = pleochroma::optics::raytracer::FrameSolveReport::default();
            lost.add_counts(3, 2);
            lost
        },
    });
    let StreamEvent::BatchItemDone(header) = event else {
        panic!("expected BatchItemDone");
    };
    let bytes = payload.expect("a finished picture carries its PNG");
    assert_eq!(header.payload_len as usize, bytes.len());
    assert_eq!(
        (header.request_id, header.item_id, header.samples_done),
        (5, 9, 4)
    );
    assert_eq!(
        header.lost,
        LostLight {
            solves: 3,
            pixels: 2
        },
        "the item's header tells what its picture lost"
    );
    assert_eq!(
        Some(bytes),
        pleochroma::render_setup::encode_preview_png(4, 4, &accum, 4)
    );
}

#[test]
fn a_picture_of_the_wrong_length_becomes_an_item_failure() {
    let (event, payload) = encode_picture(Picture {
        request_id: 5,
        item_id: 9,
        samples: 4,
        width: 4,
        height: 4,
        accum: vec![Vec3::ZERO; 3],
        lost: pleochroma::optics::raytracer::FrameSolveReport::default(),
    });
    assert!(matches!(event, StreamEvent::BatchItemFailed(f) if f.item_id == 9));
    assert!(payload.is_none());
}
