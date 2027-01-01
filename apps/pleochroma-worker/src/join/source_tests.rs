//! That the join's run paths use the pieces its behaviour tests drive, and that its docs say
//! what the code does.

use super::{
    BACKOFF_MIN, Backoff,
    handle::{FinishGuard, Shared},
};
use crate::test_support::source::prose;
use std::{
    sync::{Arc, atomic::Ordering},
    time::Duration,
};

/// The code of `source` up to its inline test module.
fn production(source: &str) -> &str {
    source.split("\nmod tests {").next().unwrap_or(source)
}

/// A slot grows the delay after a short session, and its loop counts a
/// session through `after_session` instead of resetting outright.
#[test]
fn a_slot_run_keeps_the_delay_growing_after_a_short_session() {
    let mut backoff = Backoff::new();
    let _ = backoff.next_delay();
    let grown = backoff.next;
    backoff.after_session(Duration::from_millis(300));
    assert!(grown > BACKOFF_MIN && backoff.next == grown);
    let code = production(include_str!("mod.rs"));
    assert!(code.contains("backoff.after_session(attempt_started.elapsed());"));
    assert!(!code.contains("backoff.reset()"));
}

/// The token claim of the start-up goes to every enrolment address at once.
#[test]
fn the_token_claim_tries_every_address() {
    let code = production(include_str!("mod.rs"));
    assert!(code.contains("claim_at_any(token, &enroll_addrs)?"));
    assert!(code.contains("pleochroma_net::enroll::claim_any(token, &sockets)"));
}

/// A panic finishes the join, and both ways into a join hold the guard.
#[test]
fn every_join_path_holds_the_finish_guard() {
    let shared = Arc::new(Shared::new(1));
    let for_thread = Arc::clone(&shared);
    let ended = crate::blocks::thread_start::spawn_named("test-join-supervisor", move || {
        let _finished = FinishGuard::new(for_thread);
        std::panic::resume_unwind(Box::new("supervisor failed"));
    })
    .expect("the system starts the thread")
    .join();
    assert!(ended.is_err() && shared.finished.load(Ordering::Relaxed));
    let code = production(include_str!("mod.rs"));
    assert_eq!(code.matches("FinishGuard::new(Arc::clone(").count(), 2);
}

/// The supervisor's slot threads are named after their slot.
#[test]
fn the_slot_threads_are_named_after_their_slot() {
    let code = production(include_str!("mod.rs"));
    assert!(code.contains("spawn_named(&format!(\"join-slot-{index}\"), move ||"));
}

/// The status docs name the longest-joined slot and say that slot threads may
/// outlive a finished join.
#[test]
fn the_status_docs_describe_the_slot_chosen_and_the_stop() {
    let doc = prose(production(include_str!("handle.rs")));
    assert!(doc.contains("address of the longest-joined slot"));
    assert!(doc.contains("slot threads may still be running"));
}
