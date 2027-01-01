//! Which errors of a joined worker can succeed on a retry and which cannot.
//!
//! A worker answers a chunk with an `ERROR { code }` when it refuses or fails it. Some of those
//! are decided by the worker or the moment (it is busy, its GPU refused the map, it was
//! stalled): another attempt, or another worker, can succeed, so the chunk goes back to the pool
//! and its failure schedule. Some are decided by the job itself and give the same answer on every
//! worker and every attempt (the scene fails validation, the tracer panics on it): retrying them
//! only burns time and hides the real message. [`fault_of`] sorts every code into one of the two;
//! a final one fails the job at once with our own sentence that names the code (see
//! `pleochroma_dispatch::WorkerLane::fatal`); the worker's own message goes to the coordinator's
//! log only, never to the viewer.
//!
//! The table [`CODES`] names every constant of `pleochroma_net::messages::error_codes`; a test
//! reads that module's source and fails for a code the table lacks, so a new code is sorted
//! here before the round that adds it is green. A code the table does not know (a newer worker)
//! is retryable: the lane never fails a job on a text it cannot judge.
//!
//! | code | sorted | why |
//! |---|---|---|
//! | `VALIDATION_FAILED` | final | the same request fails the same way everywhere |
//! | `TRACE_PANIC` | final | a pathological scene panics every tracer |
//! | every other | retry | transport, busy, a worker's own refusal or loss |

use pleochroma_net::messages::{ErrorMsg, error_codes as codes};

/// What a worker's error means for the chunk it answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Fault {
    /// Another attempt (or another worker) can succeed.
    Retry,
    /// The job itself is the cause: every worker and every attempt answers the same.
    Final,
}

/// Every error code and how it is sorted.
const CODES: &[(&str, u32, Fault)] = &[
    // The handshake refused the worker's HELLO: never an answer to a chunk.
    ("BUILD_MISMATCH", codes::BUILD_MISMATCH, Fault::Retry),
    ("VALIDATION_FAILED", codes::VALIDATION_FAILED, Fault::Final),
    ("TRACE_PANIC", codes::TRACE_PANIC, Fault::Final),
    // The worker is at its connection cap: busy.
    (
        "CONNECTION_LIMIT_REACHED",
        codes::CONNECTION_LIMIT_REACHED,
        Fault::Retry,
    ),
    // This worker does not take the request in this form; another may.
    (
        "UNSUPPORTED_REQUEST",
        codes::UNSUPPORTED_REQUEST,
        Fault::Retry,
    ),
    // A nested coordinator lost its lanes: a worker lost.
    ("ALL_WORKERS_LOST", codes::ALL_WORKERS_LOST, Fault::Retry),
    ("ROLE_REFUSED", codes::ROLE_REFUSED, Fault::Retry),
    // This worker could not get the map; the lane excludes it, another may.
    ("ASSET_FAILED", codes::ASSET_FAILED, Fault::Retry),
    // The library codes belong to library requests, not to a chunk.
    ("LIBRARY_FAILED", codes::LIBRARY_FAILED, Fault::Retry),
    (
        "LIBRARY_REQUEST_INVALID",
        codes::LIBRARY_REQUEST_INVALID,
        Fault::Retry,
    ),
    // The worker's own tracer stalled: a fault of that worker.
    ("PRODUCER_STALLED", codes::PRODUCER_STALLED, Fault::Retry),
    // The job codes belong to durable jobs, not to a chunk.
    ("JOB_UNKNOWN", codes::JOB_UNKNOWN, Fault::Retry),
    ("JOB_LIMIT", codes::JOB_LIMIT, Fault::Retry),
    ("JOB_STATE", codes::JOB_STATE, Fault::Retry),
    ("PERMISSION_DENIED", codes::PERMISSION_DENIED, Fault::Retry),
    // Busy: capacity returns, or another request ends.
    (
        "NO_RENDER_CAPACITY",
        codes::NO_RENDER_CAPACITY,
        Fault::Retry,
    ),
    ("REQUEST_IN_FLIGHT", codes::REQUEST_IN_FLIGHT, Fault::Retry),
    ("JOB_STORE_FAILED", codes::JOB_STORE_FAILED, Fault::Retry),
];

/// How `code` is sorted; a code this build does not know is retryable.
pub(super) fn fault_of(code: u32) -> Fault {
    CODES
        .iter()
        .find(|(_, known, _)| *known == code)
        .map_or(Fault::Retry, |(_, _, fault)| *fault)
}

/// The longest worker message the coordinator's log keeps.
const LOGGED_MESSAGE_CHARS: usize = 300;

/// A worker's message as the log may hold it: control characters removed (a peer's text must not
/// move the cursor or forge a line) and cut to [`LOGGED_MESSAGE_CHARS`].
fn loggable(message: &str) -> String {
    message
        .chars()
        .filter(|c| !c.is_control())
        .take(LOGGED_MESSAGE_CHARS)
        .collect()
}

/// The name of a sorted code (`VALIDATION_FAILED`), or its number for one this build lacks.
fn code_name(code: u32) -> String {
    CODES
        .iter()
        .find(|(_, known, _)| *known == code)
        .map_or_else(|| code.to_string(), |(name, _, _)| (*name).to_owned())
}

/// The text that fails the job when `error` is a final fault of worker `worker_id`: our own
/// sentence with the code's name. The worker's message is a peer's text, so it is logged on the
/// coordinator ([`loggable`]) and never forwarded to the viewer.
pub(super) fn fatal_of(worker_id: u32, error: &ErrorMsg) -> Option<String> {
    if fault_of(error.code) != Fault::Final {
        return None;
    }
    let name = code_name(error.code);
    tracing::warn!(
        "coordinator: joined worker #{worker_id} refused the job ({name}): {}",
        loggable(&error.message)
    );
    Some(format!(
        "joined worker #{worker_id} refused the job ({name})"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The log keeps a worker's message without control characters and cut to length.
    #[test]
    fn a_logged_worker_message_has_no_control_characters_and_is_cut() {
        assert_eq!(loggable("a\u{1b}[31mb\r\nc\u{0}"), "a[31mbc");
        let long = "x".repeat(LOGGED_MESSAGE_CHARS + 50);
        assert_eq!(loggable(&long).chars().count(), LOGGED_MESSAGE_CHARS);
    }

    /// Every code `error_codes` declares is sorted in [`CODES`] under its own value, and the
    /// table names nothing the module does not declare.
    #[test]
    fn every_wire_error_code_is_sorted() {
        let source =
            include_str!("../../../../../crates/pleochroma-net/src/messages/error_codes.rs");
        let declared: Vec<(&str, u32)> = source
            .lines()
            .filter_map(|line| {
                let rest = line.strip_prefix("pub const ")?;
                let (name, value) = rest.split_once(": u32 = ")?;
                Some((name, value.strip_suffix(';')?.parse().ok()?))
            })
            .collect();
        assert!(declared.len() >= 18, "found only {} codes", declared.len());
        for (name, value) in &declared {
            assert!(
                CODES.iter().any(|(n, v, _)| n == name && v == value),
                "{name} = {value} is not sorted into retryable or final: add it to CODES"
            );
        }
        for (name, value, _) in CODES {
            assert!(
                declared.iter().any(|(n, v)| n == name && v == value),
                "CODES names {name} = {value}, which error_codes does not declare"
            );
        }
    }

    /// An error the job itself decides is final and names its code in our own sentence, never
    /// with the worker's message; a busy, lost or refusing worker, and a code nobody knows, is
    /// retried.
    #[test]
    fn only_errors_the_job_decides_are_final() {
        let error = |code| ErrorMsg {
            code,
            message: "the scene has no facets MARKER-FROM-THE-WORKER".to_string(),
            request_id: Some(1),
        };
        for (code, name) in [
            (codes::VALIDATION_FAILED, "VALIDATION_FAILED"),
            (codes::TRACE_PANIC, "TRACE_PANIC"),
        ] {
            let text = fatal_of(3, &error(code)).expect("a final fault");
            assert_eq!(text, format!("joined worker #3 refused the job ({name})"));
            assert!(
                !text.contains("MARKER") && !text.contains("facets"),
                "{text}"
            );
        }
        for code in [
            codes::NO_RENDER_CAPACITY,
            codes::REQUEST_IN_FLIGHT,
            codes::ALL_WORKERS_LOST,
            codes::PRODUCER_STALLED,
            codes::ASSET_FAILED,
            codes::UNSUPPORTED_REQUEST,
            9_999,
        ] {
            assert_eq!(fault_of(code), Fault::Retry, "code {code}");
            assert_eq!(fatal_of(3, &error(code)), None, "code {code}");
        }
    }
}
