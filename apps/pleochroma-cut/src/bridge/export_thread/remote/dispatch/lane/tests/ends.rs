//! How a lane ends: which ends are fatal beside a local lane, what comes back to the local
//! lane, and the number of attempts the manual names.

use super::*;
use pleochroma_rules::{Fact, Rel, check_facts, flat, values_after};

#[test]
fn with_a_local_lane_only_a_panic_is_fatal() {
    let case = Case {
        budget: 32,
        fallback: true,
        rate: 1.0,
        coordinator: false,
    };
    let failed: fn() -> BatchEnd = || BatchEnd::Failed("cut off".to_owned());
    let ends: [(&str, Reply); 6] = [
        ("failed with nothing", Reply::Judged(failed, 0)),
        ("failed after 4 samples", Reply::Judged(failed, 4)),
        ("failed after all samples", Reply::Judged(failed, u32::MAX)),
        ("aborted", Reply::Judged(|| BatchEnd::RemoteAborted, 0)),
        (
            "refused",
            Reply::Judged(|| BatchEnd::Refused("too old".to_owned()), 0),
        ),
        (
            "backend changed",
            Reply::Judged(
                || BatchEnd::BackendChanged(Box::new(plain_capability())),
                0,
            ),
        ),
    ];
    for (name, reply) in ends {
        let ran = scripted(case, |_| reply, true);
        assert!(!ran.asked.is_empty(), "{name}");
        assert_eq!(ran.outcome.fatal, None, "{name}");
    }
    assert!(outcome_of_join(Err(Box::new("x"))).fatal.is_some());
}

#[test]
fn a_returned_range_larger_than_a_claim_comes_back_whole() {
    let case = Case {
        budget: 220,
        fallback: true,
        rate: 10.0,
        coordinator: false,
    };
    let ran = scripted(
        case,
        |number| {
            if number == 0 {
                Reply::Failed(4)
            } else {
                Reply::Done
            }
        },
        true,
    );
    assert_eq!(ran.asked.first(), Some(&(0, 110)));
    assert_eq!(ran.left, [(4, 64), (68, 42)]);
}

/// The number of attempts the chapters name is the one the lane makes.
#[test]
fn the_manual_names_the_number_of_attempts() {
    macro_rules! chapter {
        ($name:literal) => {
            (
                $name,
                flat(include_str!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/docs/manual/",
                    $name
                ))),
            )
        };
    }
    let rows = [
        (
            chapter!("09-rendering-and-export.md"),
            "sends the lost part again, up to ",
        ),
        (
            chapter!("10-remote-worker-setup.md"),
            "sends the lost part again, up to ",
        ),
        (
            chapter!("12-troubleshooting-and-limitations.md"),
            "selected and the coordinator failed ",
        ),
        (chapter!("23-render-jobs.md"), "is missing, or fails "),
    ];
    let facts = rows.map(|((file, text), prefix)| Fact {
        row: "the attempts of a Remote Only lane",
        file,
        stated: values_after(&text, prefix),
        rel: Rel::Equal,
        code: vec![REMOTE_ONLY_ATTEMPTS.to_string()],
    });
    check_facts(&facts);
}
