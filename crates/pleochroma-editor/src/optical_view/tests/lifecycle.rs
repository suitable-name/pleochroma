use super::super::lifecycle::{Displayed, may_publish, record_displayed};

#[test]
fn reordered_completions_and_a_b_a_poses_cannot_revive_old_frames() {
    let a = Displayed {
        generation: 1,
        width: 640,
        height: 480,
    };
    let b = Displayed { generation: 2, ..a };
    let a_again = Displayed { generation: 3, ..a };
    assert!(!may_publish(2, 1, b, Some(b), 2, true));
    assert!(!may_publish(3, 1, a, Some(a_again), 3, true));
    assert!(!may_publish(3, 3, a_again, Some(b), 3, true));
    assert!(may_publish(3, 3, a_again, Some(a_again), 3, true));
}

#[test]
fn off_hidden_or_resized_frames_reject_even_matching_data() {
    let a = Displayed {
        generation: 8,
        width: 96,
        height: 96,
    };
    assert!(!may_publish(4, 4, a, Some(a), 8, false));
    assert!(!may_publish(4, 4, a, None, 8, true));
    assert!(!may_publish(
        4,
        4,
        a,
        Some(Displayed { width: 320, ..a }),
        8,
        true
    ));
}

#[test]
fn a_result_for_a_smaller_preview_frame_is_not_published_on_the_full_frame() {
    let preview = Displayed {
        generation: 6,
        width: 320,
        height: 240,
    };
    let full = Displayed {
        width: 1280,
        height: 960,
        ..preview
    };
    assert!(may_publish(5, 5, preview, Some(preview), 6, true));
    assert!(!may_publish(5, 5, preview, Some(full), 6, true));
    // A result requested for an earlier generation of the same optical input (an
    // exposure change) is still publishable on the current frame of the same size.
    let before_exposure = Displayed {
        generation: 5,
        ..preview
    };
    assert!(may_publish(5, 5, before_exposure, Some(preview), 6, true));
}

/// A beauty frame from an older scene generation is shown and its stamp recorded, but
/// it hides the overlay and blocks publication until a current-generation frame arrives.
#[test]
fn a_stale_beauty_frame_is_shown_but_blocks_publication() {
    let mut shown = None;
    let current_generation = 5;
    let stale = Displayed {
        generation: 4,
        width: 640,
        height: 480,
    };
    assert!(
        record_displayed(&mut shown, stale),
        "the stale frame is recorded and clears the previous overlay"
    );
    assert_eq!(shown, Some(stale));
    // Even a result whose request, size and serial all match is refused while the
    // frame on screen is older than the scene.
    assert!(!may_publish(1, 1, stale, shown, current_generation, true));
    // The frame of the current generation arrives: the stamp moves, the overlay is
    // cleared once more, and publication is allowed again.
    let fresh = Displayed {
        generation: current_generation,
        ..stale
    };
    assert!(record_displayed(&mut shown, fresh));
    assert!(may_publish(1, 1, fresh, shown, current_generation, true));
    // The same frame shown twice does not clear the overlay again.
    assert!(!record_displayed(&mut shown, fresh));
}

/// A new beauty frame hides the map shown for the previous generation, and a pass answered for
/// the old frame cannot be published against the old generation: the displayed stamp and the
/// current scene generation must agree.
#[test]
fn the_publish_rules_hide_a_map_on_a_new_frame() {
    let old = Displayed {
        generation: 10,
        width: 960,
        height: 720,
    };
    let new = Displayed {
        generation: 11,
        ..old
    };
    let mut displayed = None;
    assert!(record_displayed(&mut displayed, old));
    assert!(may_publish(4, 4, old, displayed, old.generation, true));
    // The new picture appears: its stamp differs, so the map of the old frame is hidden.
    assert!(record_displayed(&mut displayed, new));
    assert_eq!(displayed, Some(new));
    // A pass of the old generation is refused against the old generation; its stamp carries
    // over to the new frame of the same size only (the controller reuses the optical input when
    // it did not change), while the serials still decide.
    assert!(!may_publish(4, 4, old, displayed, old.generation, true));
    assert!(may_publish(4, 4, old, displayed, new.generation, true));
    // The same picture shown twice hides nothing, and a stale serial is still dropped.
    assert!(!record_displayed(&mut displayed, new));
    assert!(!may_publish(4, 5, new, displayed, new.generation, true));
}
