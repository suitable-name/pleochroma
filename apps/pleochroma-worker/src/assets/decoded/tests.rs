//! The decode path of the registry: one hash is decoded once, a request that has ended
//! decodes nothing, and bytes that are not the hash's are never taken for its map.

use super::*;
use crate::{blocks::thread_start::spawn_named, test_support::unique_hdr};
use std::{sync::mpsc::channel, time::Duration};

fn environment_of(bytes: &[u8], width: u32, height: u32) -> HdrEnvironment {
    HdrEnvironment {
        content_hash: content_hash(bytes),
        width,
        height,
    }
}

#[test]
fn a_hash_that_is_already_decoded_is_not_decoded_a_second_time() {
    let bytes = unique_hdr(16, 8);
    let environment = environment_of(&bytes, 16, 8);
    let first = decode_and_register(&environment, &bytes).unwrap();
    // A second request for the same hash (it waited for the decode lock) gets the same map,
    // not a second copy of the same panorama.
    let second = decode_and_register(&environment, &bytes).unwrap();
    assert!(Arc::ptr_eq(&first, &second));
    assert_eq!(first.id(), second.id());
}

#[test]
fn bytes_that_are_not_the_hashs_are_never_taken_for_its_decoded_map() {
    let bytes = unique_hdr(16, 8);
    let environment = environment_of(&bytes, 16, 8);
    let _pin = decode_and_register(&environment, &bytes).unwrap();
    assert!(decode_and_register(&environment, b"not an hdr file").is_err());
    let lying = HdrEnvironment {
        width: 15,
        ..environment
    };
    assert!(
        decode_and_register(&lying, &bytes).is_err(),
        "a declared size that lies is refused although the hash is decoded"
    );
}

/// A registry hit is checked against the declared size like a fresh decode, so the
/// same request is valid or refused whatever happens to be in memory.
#[test]
fn a_decoded_map_is_checked_against_the_declared_size_like_a_fresh_one() {
    let bytes = unique_hdr(16, 8);
    let environment = environment_of(&bytes, 16, 8);
    let lying = HdrEnvironment {
        width: 15,
        ..environment
    };
    // Not decoded yet: the decode refuses the lying size.
    assert!(resolve(&lying, || Some(bytes.clone())).is_err());
    let Ok(Resolved::Ready(pinned)) = resolve(&environment, || Some(bytes.clone())) else {
        panic!("the true size resolves");
    };
    // Decoded now (and pinned): the same lie is still refused.
    let Err(note) = resolve(&lying, || panic!("a decoded map needs no bytes")) else {
        panic!("a lying size must be refused whether or not the map is in memory");
    };
    assert!(note.contains("declared"), "{note}");
    let Ok(Resolved::Ready(again)) = resolve(&environment, || panic!("no bytes needed")) else {
        panic!("the true size resolves from the registry");
    };
    assert!(Arc::ptr_eq(&pinned, &again));
}

/// No decoded map and no bytes is "missing" (the client uploads again), not a failure.
#[test]
fn an_asset_that_is_nowhere_resolves_as_missing_not_as_a_failure() {
    let bytes = unique_hdr(16, 8);
    let environment = environment_of(&bytes, 16, 8);
    assert!(matches!(
        resolve(&environment, || None),
        Ok(Resolved::Missing)
    ));
}

/// The idle release is a plain function the job requests call, so it must count its runs.
#[test]
fn releasing_idle_maps_is_a_pass_that_can_be_called_from_anywhere() {
    let before = IDLE_PASSES.load(Ordering::Relaxed);
    release_idle_maps();
    assert!(IDLE_PASSES.load(Ordering::Relaxed) > before);
}

/// A request that waited for its turn takes the map decoded meanwhile. The
/// test holds the decode lock, lets a second request reach its wait, registers the map as the
/// first decoder would, then lets go. Fails when the registry is asked before the wait or not
/// after it: the second request then decodes a map of its own.
#[test]
fn a_request_that_waited_for_its_turn_takes_the_map_decoded_meanwhile() {
    let bytes = unique_hdr(16, 8);
    let environment = environment_of(&bytes, 16, 8);
    let turn = crate::blocks::lock::lock(&DECODE_LOCK);
    let (waiting, reached) = channel();
    let asked = bytes.clone();
    let second = spawn_named("decode-second", move || {
        decode_in_turn(&environment, &asked, &AtomicBool::new(false), || {
            waiting.send(()).unwrap();
        })
    })
    .unwrap();
    reached
        .recv_timeout(Duration::from_secs(30))
        .expect("the second request reaches its wait");
    let first = Arc::new(build_map(&bytes).unwrap());
    registry().register(&environment.content_hash, &first, Instant::now());
    drop(turn);
    let second = second.join().unwrap().unwrap();
    assert!(Arc::ptr_eq(&first, &second));
}

/// The decode path asks the process budget before it builds a map. The bytes
/// are not an HDR file, so a path without the budget check answers a decode error instead.
#[test]
fn a_map_over_the_process_budget_is_refused_before_it_is_decoded() {
    let bytes = b"never decoded";
    let environment = environment_of(bytes, 65_535, 65_535);
    let Err(note) = decode_and_register(&environment, bytes) else {
        panic!("a map of this size cannot fit the budget");
    };
    assert!(note.contains("too many decoded HDR maps"), "{note}");
}

#[test]
fn a_request_that_has_ended_decodes_nothing() {
    let bytes = unique_hdr(16, 8);
    let environment = environment_of(&bytes, 16, 8);
    let abandoned = AtomicBool::new(true);
    assert!(decode_and_register_unless(&environment, &bytes, &abandoned).is_err());
    assert!(lookup(&environment.content_hash).is_none());
}
