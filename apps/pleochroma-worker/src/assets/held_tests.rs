//! `ensure_held` shares the bytes a live holder already has in memory.

use super::{
    tests::{Scripted, environment_of},
    *,
};
use crate::test_support::{TempDir, unique_hdr};
use std::{sync::Arc, time::Duration};

/// A second request for a map one job still holds takes the holder's bytes: the same `Arc`, no
/// read of the cache and nothing asked of the client. The cache file is deleted between the two
/// calls and the wait for the client is zero, so a second call that went to the cache would end
/// `Failed` instead of `Ready`. Fails if `hold` stops asking `pinned_bytes`.
#[test]
fn a_second_holder_of_the_same_map_shares_the_bytes_of_the_first() {
    let dir = TempDir::new("assets-held-shared");
    let cache = Arc::new(AssetCache::open(dir.path(), 1 << 24).unwrap());
    cache.set_asset_wait(Duration::ZERO);
    let bytes = unique_hdr(16, 8);
    let env = environment_of(&bytes, 16, 8);
    cache.put(&env.content_hash, &bytes).unwrap();
    let timeouts = crate::serve::ConnectionTimeouts::default();
    let pending = || Pending {
        request_id: 5,
        cadence_ms: 100,
        hdr: &env,
    };

    let mut stream = Scripted::default();
    let Fetched::Ready(first) =
        ensure_held(&mut stream, &cache, pending(), false, &timeouts).unwrap()
    else {
        panic!("the cached map is held");
    };
    std::fs::remove_file(cache.path_for(&env.content_hash)).unwrap();

    let mut stream = Scripted::default();
    let Fetched::Ready(second) =
        ensure_held(&mut stream, &cache, pending(), false, &timeouts).unwrap()
    else {
        panic!("the bytes the first holder keeps are shared");
    };
    assert!(
        Arc::ptr_eq(first.bytes(), second.bytes()),
        "the second holder has the first one's bytes, not a copy"
    );
    assert!(stream.out.is_empty(), "nothing was asked of the client");

    // Once nobody holds them the bytes are gone: the next request asks again.
    drop((first, second));
    assert!(cache.pinned_bytes(&env.content_hash).is_none());
}
