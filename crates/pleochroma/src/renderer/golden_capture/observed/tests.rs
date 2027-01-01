//! A capture that observed another dispatch than it asked for is refused.

use super::*;

fn chunk(path: &str, estimator: &str, class: u32) -> ObservedChunk {
    ObservedChunk {
        path: path.to_owned(),
        estimator: estimator.to_owned(),
        class,
    }
}

fn pass(tuples: u64, estimator: Option<&str>, class: u32, kernel_mask: u32) -> EventPass {
    EventPass {
        tuples,
        estimator: estimator.map(str::to_owned),
        class,
        kernel_mask,
    }
}

/// Two devices whose adapter label reads the same are told apart by their
/// identity. Fails when the check compares labels: the second case is then accepted.
#[test]
fn a_second_device_with_the_same_label_is_refused() {
    #[derive(PartialEq)]
    struct Device(u32);
    let label = "Radeon 780M (Vulkan)";
    assert_eq!(refuse_foreign_device(&Device(1), &Device(1), label), Ok(()));
    let reason = refuse_foreign_device(&Device(2), &Device(1), label).expect_err("another device");
    assert!(reason.contains(label), "{reason}");
}

/// The event pipeline is audited by its execution record: tuple count,
/// estimator, material class and the executed kernel set, each against what the scene expects.
#[test]
fn the_event_pass_must_match_the_expected_tuples_estimator_class_and_kernels() {
    let expected = pass(64, Some("collect"), 3, 0b1011);
    assert_eq!(
        refuse_unexpected_event_pass(&expected, &pass(64, Some("collect"), 3, 0b1011)),
        Ok(())
    );
    for observed in [
        pass(0, Some("collect"), 3, 0b1011),
        pass(63, Some("collect"), 3, 0b1011),
        pass(64, Some("branching"), 3, 0b1011),
        pass(64, None, 3, 0b1011),
        pass(64, Some("collect"), 4, 0b1011),
        pass(64, Some("collect"), 3, 0b1111),
        pass(64, Some("collect"), 3, 0b0011),
    ] {
        assert!(
            refuse_unexpected_event_pass(&expected, &observed).is_err(),
            "{observed:?}"
        );
    }
}

/// A class the staged path does not run is expected to run the
/// megakernel; a class it does run is expected to run staged.
#[test]
fn a_class_the_staged_path_does_not_run_is_expected_on_the_megakernel() {
    assert_eq!(expected_chunk_path("staged", true), Ok("staged"));
    assert_eq!(expected_chunk_path("staged", false), Ok("megakernel"));
    assert_eq!(expected_chunk_path("megakernel", true), Ok("megakernel"));
    assert!(expected_chunk_path("event", true).is_err());
    let on_megakernel = [chunk("megakernel", "branching", 9)];
    assert_eq!(
        refuse_unexpected_dispatch("staged", false, "branching", 9, &on_megakernel),
        Ok(())
    );
    assert!(refuse_unexpected_dispatch("staged", true, "branching", 9, &on_megakernel).is_err());
}

/// The observed chunks must be the requested path, estimator and class; a forced fallback to
/// another path, a wrong estimator or class, an empty observation and an unobservable pipeline
/// are each refused.
#[test]
fn only_the_requested_dispatch_is_accepted() {
    let plain = [
        chunk("megakernel", "branching", 1),
        chunk("megakernel", "branching", 1),
    ];
    assert_eq!(
        refuse_unexpected_dispatch("megakernel", true, "branching", 1, &plain),
        Ok(())
    );
    assert_eq!(
        refuse_unexpected_dispatch(
            "staged",
            true,
            "collect",
            1,
            &[chunk("staged", "collect", 1)]
        ),
        Ok(())
    );
    for (pipeline, estimator, chunks) in [
        (
            "megakernel",
            "branching",
            vec![chunk("sorted", "branching", 1)],
        ),
        (
            "staged",
            "branching",
            vec![chunk("megakernel", "branching", 1)],
        ),
        (
            "megakernel",
            "branching",
            vec![
                chunk("megakernel", "branching", 1),
                chunk("legacy_wavefront", "branching", 1),
            ],
        ),
        (
            "megakernel",
            "branching",
            vec![chunk("megakernel", "collect", 1)],
        ),
        (
            "megakernel",
            "branching",
            vec![chunk("megakernel", "branching", 2)],
        ),
        ("megakernel", "branching", Vec::new()),
        (
            "event",
            "branching",
            vec![chunk("megakernel", "branching", 1)],
        ),
    ] {
        assert!(
            refuse_unexpected_dispatch(pipeline, true, estimator, 1, &chunks).is_err(),
            "{pipeline} {chunks:?}"
        );
    }
}
