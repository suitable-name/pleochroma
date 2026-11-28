//! Pins of the job enums: the postcard index of every phase, request and response, and
//! the phase labels.

use super::*;

/// Variant order is the wire format: the indices of the phase, request and response
/// enums do not move.
#[test]
fn job_enums_keep_their_variant_indices() {
    let phases = [
        JobPhase::Queued,
        JobPhase::Running,
        JobPhase::Done,
        JobPhase::Failed,
        JobPhase::Cancelled,
    ];
    for (index, phase) in phases.iter().enumerate() {
        assert_eq!(
            postcard::to_allocvec(phase).unwrap(),
            [u8::try_from(index).unwrap()]
        );
    }
    let first = |request: &JobRequest| postcard::to_allocvec(request).unwrap()[0];
    assert_eq!(first(&JobRequest::Submit(Box::new(submit()))), 0);
    assert_eq!(
        first(&JobRequest::PutAsset(AssetHeader {
            content_hash: [0; 32],
            len: 0
        })),
        1
    );
    assert_eq!(first(&JobRequest::Status { job_id: [0; 16] }), 2);
    assert_eq!(first(&JobRequest::Fetch { job_id: [0; 16] }), 3);
    assert_eq!(first(&JobRequest::Cancel { job_id: [0; 16] }), 4);
    assert_eq!(first(&JobRequest::Delete { job_id: [0; 16] }), 5);
    assert_eq!(first(&JobRequest::List), 6);

    let reply = |response: &JobResponse| postcard::to_allocvec(response).unwrap()[0];
    let queued = info(JobPhase::Queued);
    assert_eq!(reply(&JobResponse::Accepted(Box::new(queued.clone()))), 0);
    assert_eq!(
        reply(&JobResponse::NeedAsset {
            content_hash: [0; 32]
        }),
        1
    );
    assert_eq!(
        reply(&JobResponse::AssetStored {
            content_hash: [0; 32]
        }),
        2
    );
    assert_eq!(reply(&JobResponse::Info(Box::new(queued.clone()))), 3);
    assert_eq!(
        reply(&JobResponse::Result(Box::new(queued.clone()))),
        JOB_RESULT_INDEX
    );
    assert_eq!(reply(&JobResponse::List(vec![queued])), 5);
    assert_eq!(reply(&JobResponse::Deleted { job_id: [0; 16] }), 6);
    assert_eq!(
        reply(&JobResponse::Error(ErrorMsg {
            code: 1,
            message: String::new(),
            request_id: None
        })),
        7
    );
}

#[test]
fn phases_know_when_they_are_over() {
    use JobPhase::{Cancelled, Done, Failed, Queued, Running};
    assert!(!Queued.is_terminal() && !Running.is_terminal());
    assert!(Done.is_terminal() && Failed.is_terminal() && Cancelled.is_terminal());
    for phase in [Queued, Running, Done, Failed, Cancelled] {
        assert!(phase.label().starts_with(|c: char| c.is_ascii_uppercase()));
    }
}
