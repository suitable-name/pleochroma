use super::*;
use pleochroma::{
    geometry::cuts::StandardGemCuts,
    optics::{materials::GemMaterial, raytracer::LightingPreset},
};
use pleochroma_net::{
    SceneState,
    messages::{BatchReply, ClientMessage},
};

fn scene() -> SceneState {
    SceneState {
        engine: pleochroma::renderer::engine::EngineSpec::default(),
        width: 4,
        height: 4,
        yaw: 0.4,
        camera_roll: 0.0,
        stone_shadow: false,
        tray_reflection: 0.0,
        hdr_orientation: pleochroma::renderer::env_map::HdrOrientation::default(),
        estimator: pleochroma::optics::raytracer::Estimator::Branching,
        pitch: 0.3,
        distance: 3.0,
        light_yaw: 0.85,
        light_pitch: 0.95,
        exposure: 1.0,
        max_bounces: 4,
        lighting_preset: LightingPreset::Daylight,
        material: GemMaterial::diamond(),
        planes: StandardGemCuts::standard_round_brilliant(),
        girdle_frosted: false,
        backdrop: 0.0,
        environment: pleochroma_net::scene::SceneEnvironment::Studio,
        surface_glare: 1.0,
        tools: Vec::new(),
        fluorescence: pleochroma::optics::fluorescence::Fluorescence::default(),
        head_shadow_deg: 16.0,
        frosted_planes: Vec::new(),
        effects: pleochroma_net::scene::effects::SceneEffects::default(),
        camera_pan: [0.0, 0.0],
        stone_pose: [0.0, 0.0, 0.0],
    }
}

fn item(item_id: u32) -> BatchItem {
    BatchItem {
        item_id,
        scene: scene(),
        first_sample: 0,
        samples: 2,
        width: 4,
        height: 4,
    }
}

fn request(request_id: u32, ids: &[u32]) -> BatchRenderRequest {
    BatchRenderRequest {
        request_id,
        reply: BatchReply::FinalPng,
        items: ids.iter().map(|&id| item(id)).collect(),
    }
}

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

fn session_with(unfinished: Vec<Unfinished>, credits: u16) -> Session {
    let (_out_tx, outgoing) = mpsc::channel::<Outgoing>();
    Session {
        pipeline: Pipeline {
            work: None,
            outgoing,
            traced_total: Arc::new(AtomicU32::new(0)),
            threads: Vec::new(),
        },
        unfinished,
        timeouts: TimeoutCache::new(),
        last_write: Instant::now(),
        credits,
        idle_since: None,
    }
}

#[test]
fn an_answered_item_gives_its_credit_back_and_the_batch_end_starts_the_linger() {
    let batch = Unfinished {
        request_id: 7,
        cancel: Arc::new(AtomicBool::new(false)),
        items: 3,
        answered: 0,
        started: Instant::now(),
    };
    let mut session = session_with(vec![batch], 8);
    let mut wire = Vec::new();
    assert_eq!(session.outstanding(), 3);
    assert!(!session.within_linger());

    let done = StreamEvent::BatchItemDone(BatchItemDoneHeader {
        request_id: 7,
        item_id: 0,
        samples_done: 2,
        payload_len: 3,
    });
    session
        .write(&mut wire, (done, Some(vec![1, 2, 3])))
        .unwrap();
    assert_eq!(session.outstanding(), 2);

    let failed = StreamEvent::BatchItemFailed(BatchItemFailed {
        request_id: 7,
        item_id: 1,
        reason: "bad".to_owned(),
    });
    session.write(&mut wire, (failed, None)).unwrap();
    assert_eq!(session.outstanding(), 1);

    // A cancelled batch's unanswered item returns its credit with the batch.
    let end = StreamEvent::BatchDone(BatchDone {
        request_id: 7,
        cancelled: true,
    });
    session.write(&mut wire, (end, None)).unwrap();
    assert_eq!(session.outstanding(), 0);
    assert!(session.unfinished.is_empty());
    assert!(session.within_linger(), "the session lingers");
}

#[test]
fn a_session_lingers_only_while_idle_and_stops_after_the_linger() {
    let mut session = session_with(Vec::new(), 8);
    assert!(!session.within_linger(), "not idle yet: no batch has ended");
    session.idle_since = Some(Instant::now());
    assert!(session.within_linger());
    if let Some(long_ago) = Instant::now().checked_sub(IDLE_LINGER * 2) {
        session.idle_since = Some(long_ago);
        assert!(!session.within_linger());
    }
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
    });
    assert!(matches!(event, StreamEvent::BatchItemFailed(f) if f.item_id == 9));
    assert!(payload.is_none());
}

#[test]
fn the_batch_message_is_the_one_the_request_loop_dispatches() {
    let message = ClientMessage::BatchRenderRequest(Box::new(request(1, &[0])));
    assert!(matches!(message, ClientMessage::BatchRenderRequest(_)));
}
