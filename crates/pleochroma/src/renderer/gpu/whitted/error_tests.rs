//! Tests of the messages of `WhittedGpuError`.

use super::WhittedGpuError;

/// Every cause of a failed pass.
fn every_error(text: &str) -> [WhittedGpuError; 3] {
    [
        WhittedGpuError::Declined(text.to_owned()),
        WhittedGpuError::DeviceLost(text.to_owned()),
        WhittedGpuError::NonFinite(text.to_owned()),
    ]
}

/// Every cause has a `Display` of its own text and a non-empty pass message, also for
/// an empty reason, and the three messages differ, so a front end posting the message never
/// shows a blank line or mistakes one cause for another.
#[test]
fn every_gpu_error_has_a_non_empty_distinct_message() {
    for error in every_error("reason text") {
        assert_eq!(error.to_string(), "reason text");
        assert!(error.pass_message().contains("reason text"), "{error:?}");
    }
    let messages: Vec<String> = every_error("")
        .iter()
        .map(WhittedGpuError::pass_message)
        .collect();
    assert!(
        messages.iter().all(|m| !m.trim().is_empty()),
        "{messages:?}"
    );
    for (i, a) in messages.iter().enumerate() {
        for b in &messages[i + 1..] {
            assert_ne!(a, b, "two causes read the same");
        }
    }
}

/// What the browser worker posts. A refusal names the refusal, an invalid readback
/// names the values (the arm the new `NonFinite` variant needed), and a device loss is the raw
/// reason, as the lost-device message of the worker.
#[test]
fn the_pass_message_names_the_cause() {
    assert_eq!(
        WhittedGpuError::Declined("too many planes".into()).pass_message(),
        "Ray-Traced GPU pass refused: too many planes"
    );
    assert_eq!(
        WhittedGpuError::NonFinite("a NaN".into()).pass_message(),
        "Ray-Traced GPU pass returned invalid values: a NaN"
    );
    assert_eq!(
        WhittedGpuError::DeviceLost("queue lost".into()).pass_message(),
        "queue lost"
    );
}

/// The real producer of the invalid-values cause gives a non-empty message.
#[test]
fn a_non_finite_readback_gives_a_message() {
    let error = super::check_finite(&[0.0, f32::NAN]).expect_err("a NaN is refused");
    assert!(matches!(error, WhittedGpuError::NonFinite(_)));
    assert_ne!(error.to_string(), "");
    assert_ne!(error.pass_message(), "");
    assert!(super::check_finite(&[0.0, 1.0]).is_ok());
}
