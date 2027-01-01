//! A Remote Only picture is asked for again: the attempts, the pauses and their sentences.

use super::{
    super::super::dispatch::{REMOTE_ONLY_ATTEMPTS, remote_retry_backoff},
    *,
};

/// A request that lost its connection.
fn cut_off() -> FinalPictureOutcome {
    FinalPictureOutcome::Failed("cut off".to_owned())
}

/// What one run of [`picture_with_retries`] did.
struct Scripted {
    outcome: FinalPictureOutcome,
    requests: usize,
    /// The pauses in seconds.
    pauses: Vec<u64>,
    sentences: Vec<String>,
}

/// [`picture_with_retries`] with request number `n` ending in `outcomes[n]` and pause number
/// `n` answering `waits[n]`.
fn scripted(outcomes: Vec<FinalPictureOutcome>, waits: Vec<bool>) -> Scripted {
    let mut outcomes = outcomes.into_iter();
    let mut waits = waits.into_iter();
    let (mut requests, mut pauses, mut sentences) = (0, Vec::new(), Vec::new());
    let outcome = picture_with_retries(
        || {
            requests += 1;
            outcomes.next().expect("a scripted request")
        },
        |sentence| sentences.push(sentence),
        |pause| {
            pauses.push(pause.as_secs());
            waits.next().expect("a scripted pause")
        },
    );
    Scripted {
        outcome,
        requests,
        pauses,
        sentences,
    }
}

const AT_ONCE: &str = "The coordinator failed (cut off). The picture is asked for again.";

#[test]
fn a_remote_only_picture_is_asked_for_again_until_it_comes() {
    let first = scripted(vec![came()], vec![]);
    assert_eq!((first.outcome, first.requests), (came(), 1));
    assert!(first.pauses.is_empty() && first.sentences.is_empty());

    let second = scripted(vec![cut_off(), came()], vec![]);
    assert_eq!((second.outcome, second.requests), (came(), 2));
    assert_eq!(second.pauses, [] as [u64; 0]);
    assert_eq!(second.sentences, [AT_ONCE]);

    let fourth = scripted(
        vec![cut_off(), cut_off(), cut_off(), came()],
        vec![true, true],
    );
    assert_eq!((fourth.outcome, fourth.requests), (came(), 4));
    assert_eq!(fourth.pauses, [15, 30]);
    assert_eq!(
        fourth.sentences,
        [
            AT_ONCE,
            "The coordinator failed 2 times in a row (cut off). Trying again in 15 seconds.",
            "The coordinator failed 3 times in a row (cut off). Trying again in 30 seconds.",
        ]
    );
}

#[test]
fn a_remote_only_picture_gives_up_after_five_failures() {
    let run = scripted(vec![cut_off(); 5], vec![true; 3]);
    assert_eq!(run.requests, 5);
    assert_eq!(REMOTE_ONLY_ATTEMPTS, 5);
    assert_eq!(run.pauses, [15, 30, 60]);
    assert_eq!(run.sentences.len(), 4);
    let reason = "the coordinator failed 5 times in a row (cut off)";
    assert_eq!(
        run.outcome,
        FinalPictureOutcome::Failed(reason.to_owned())
    );
    assert_eq!(
        final_picture_follow_up(run.outcome, ComputeTarget::RemoteOnly),
        FinalPictureFollowUp::Fail(format!("The final picture failed: {reason}"))
    );
}

#[test]
fn only_a_failure_is_worth_another_request() {
    for outcome in [
        FinalPictureOutcome::Refused("no".into()),
        FinalPictureOutcome::Unsupported("no".into()),
        FinalPictureOutcome::Cancelled,
    ] {
        let run = scripted(vec![outcome.clone()], vec![]);
        assert_eq!((run.outcome, run.requests), (outcome, 1));
        assert_eq!(run.sentences, [] as [String; 0]);
    }

    let stopped = scripted(vec![cut_off(), cut_off()], vec![false]);
    assert_eq!(stopped.outcome, FinalPictureOutcome::Cancelled);
    assert_eq!(stopped.requests, 2);
    assert_eq!(stopped.pauses, [15]);

    assert!(!cancellable_pause(
        &AtomicBool::new(true),
        Duration::from_secs(120)
    ));
    assert!(cancellable_pause(&AtomicBool::new(false), Duration::ZERO));
}

#[test]
fn the_document_names_the_attempts_of_a_final_picture() {
    let document = pleochroma_rules::flat(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/docs/remote-rendering.md"
    )));
    let [first, second, third] =
        [2, 3, 4].map(|failures| remote_retry_backoff(failures).as_secs());
    let sentence = format!(
        "the picture is asked for again, up to {REMOTE_ONLY_ATTEMPTS} times in a row with \
         pauses of {first}, {second} and {third} seconds, before the image fails"
    );
    assert!(document.contains(&sentence), "{sentence}");
}
