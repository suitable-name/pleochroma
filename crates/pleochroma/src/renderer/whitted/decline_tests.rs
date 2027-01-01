//! Tests of the messages of `WhittedDecline`.

use super::WhittedDecline;

/// Every reason the Ray-Traced engine declines a scene has a non-empty message that
/// points the cutter to the Path-Traced engine, and its `Display` is that message.
#[test]
fn every_decline_has_a_non_empty_message_and_display() {
    for decline in [WhittedDecline::UvLamp, WhittedDecline::Fluorescence] {
        let message = decline.message();
        assert!(!message.trim().is_empty(), "{decline:?}");
        assert!(message.contains("Path-Traced"), "{decline:?}: {message}");
        assert_eq!(decline.to_string(), message);
    }
}
