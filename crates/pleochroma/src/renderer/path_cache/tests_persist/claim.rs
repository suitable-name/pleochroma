//! Tests of the claim by renaming a prepared folder and of the sweep of the leftovers a
//! crashed claim or replacement leaves (a child of `tests_persist`, split off to keep that file
//! under the line limit).

use std::{
    path::Path,
    sync::{Arc, Barrier},
};

use super::{
    CacheCompression, CreateError, KeyFolder, TempDir, UNFINISHED_GRACE_SECS, fs, read_meta,
    sample_meta,
};
use crate::renderer::path_cache::persist::sweep_discarded_at;

/// The names under `root` that hold `marker`.
fn names_with(root: &Path, marker: &str) -> Vec<String> {
    fs::read_dir(root)
        .expect("lists")
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.contains(marker))
        .collect()
}

/// Leftovers of a crashed replacement (`<key>.discard.<pid>.<nanos>`) older than the
/// grace period are swept (injected clock); younger ones, other names and key folders stay.
#[test]
fn old_discard_leftovers_are_swept_and_nothing_else() {
    let root = TempDir::new("sweep");
    let (key, meta) = sample_meta(CacheCompression::Zstd);
    let folder = KeyFolder::create_at(root.path(), &key, meta, 1000).expect("creates");
    let name = |seconds: u64| format!("{key}.discard.4242.{}", u128::from(seconds) * 1_000_000_000);
    let (old, young) = (root.path().join(name(1000)), root.path().join(name(1500)));
    let foreign = root
        .path()
        .join(format!("not_a_key.discard.1.{}", 1_000_000_000_000_u64));
    for dir in [&old, &young, &foreign] {
        fs::create_dir_all(dir.join("tiles")).expect("creates");
    }
    // 1000 + 600 = 1600: the first is exactly at the limit, the second 100 s old.
    assert_eq!(
        sweep_discarded_at(root.path(), 1000 + UNFINISHED_GRACE_SECS),
        1
    );
    assert!(!old.exists());
    assert!(young.exists() && foreign.exists() && folder.dir().is_dir());
    assert_eq!(
        sweep_discarded_at(root.path(), 1500 + UNFINISHED_GRACE_SECS),
        1
    );
    assert!(!young.exists());
    assert!(
        foreign.exists(),
        "a name that is not a key is never touched"
    );
}

/// A claim that crashed before its rename leaves `<key>.claim.<pid>.<nanos>`; the sweep
/// removes it once it is as old as the grace period and leaves a fresh one, a key folder and a
/// name that is not a key alone.
#[test]
fn a_stale_claim_folder_is_swept_and_a_fresh_one_is_left() {
    let root = TempDir::new("sweep_claim");
    let (key, meta) = sample_meta(CacheCompression::Zstd);
    let folder = KeyFolder::create_at(root.path(), &key, meta, 1000).expect("creates");
    let name = |seconds: u64| format!("{key}.claim.4242.{}", u128::from(seconds) * 1_000_000_000);
    let (stale, fresh) = (root.path().join(name(1000)), root.path().join(name(1500)));
    let foreign = root
        .path()
        .join(format!("not_a_key.claim.1.{}", 1_000_000_000_000_u64));
    for dir in [&stale, &fresh, &foreign] {
        fs::create_dir_all(dir.join("tiles")).expect("creates");
    }
    assert_eq!(
        sweep_discarded_at(root.path(), 1000 + UNFINISHED_GRACE_SECS),
        1
    );
    assert!(
        !stale.exists(),
        "a claim folder as old as the grace period goes"
    );
    assert!(fresh.exists() && foreign.exists() && folder.dir().is_dir());
    assert_eq!(
        sweep_discarded_at(root.path(), 1500 + UNFINISHED_GRACE_SECS),
        1
    );
    assert!(!fresh.exists());
    assert!(
        foreign.exists(),
        "a name that is not a key is never touched"
    );
}

/// At the first instant the key folder exists it already holds `meta.json` (the claimer's
/// own) and `tiles`, so no reader or cleaner can meet an empty claimed folder; the prepared
/// folder is gone after the rename.
#[test]
fn a_key_folder_holds_its_meta_and_tiles_at_the_first_instant_it_exists() {
    let root = TempDir::new("first_instant");
    let (key, meta) = sample_meta(CacheCompression::Zstd);
    let mut seen = None;
    let folder = KeyFolder::create_at_observed(
        root.path(),
        &key,
        meta.clone(),
        1000,
        &mut |_, _| true,
        &mut |dir| seen = Some((read_meta(dir), dir.join("tiles").is_dir())),
    )
    .expect("claims");
    let (found, has_tiles) = seen.expect("the hook ran right after the rename");
    assert_eq!(found, Some(meta), "meta.json is the claimer's");
    assert!(has_tiles, "the tiles folder is there");
    assert!(folder.dir().is_dir());
    assert!(
        names_with(root.path(), ".claim.").is_empty(),
        "the prepared folder was renamed"
    );
}

/// A folder put back onto a key that was claimed a moment ago (the
/// replacer of a stale folder, late) cannot take the claim over: the rename fails because the
/// claimed folder is not empty, the moved folder stays as it is, and the claimer keeps its
/// `meta.json` and `tiles`. Fails when a failed restore deletes the moved folder.
#[cfg(unix)]
#[test]
fn a_folder_put_back_onto_a_fresh_claim_is_kept_and_the_claim_is_intact() {
    let root = TempDir::new("put_back");
    let (key, meta) = sample_meta(CacheCompression::Zstd);
    let moved = root.path().join("moved");
    fs::create_dir_all(moved.join("tiles")).expect("creates");
    fs::write(moved.join("meta.json"), "another writer").expect("writes");
    let folder = KeyFolder::create_at_observed(
        root.path(),
        &key,
        meta.clone(),
        1000,
        &mut |_, _| true,
        &mut |dir| super::put_back(&moved, dir),
    )
    .expect("claims");
    assert_eq!(
        fs::read(moved.join("meta.json")).expect("the moved folder stays"),
        b"another writer"
    );
    assert_eq!(
        read_meta(folder.dir()),
        Some(meta),
        "the claimer's meta.json stays"
    );
    assert!(
        folder.dir().join("tiles").is_dir(),
        "the claimer's tiles stay"
    );
}

/// Of two threads that claim one key at the same moment exactly one gets the claim, the
/// other gets `InUse`, and no prepared `.claim.` folder remains; a later caller on the finished
/// folder gets `Exists` and leaves none either.
#[test]
fn two_claims_of_one_key_give_one_winner_one_in_use_and_no_claim_folder() {
    let root = TempDir::new("two_claims");
    let (key, meta) = sample_meta(CacheCompression::Zstd);
    let barrier = Arc::new(Barrier::new(2));
    let outcomes: Vec<Result<KeyFolder, CreateError>> = std::thread::scope(|scope| {
        // Both threads start before the first join: the barrier waits for both.
        let mut handles = Vec::new();
        for _ in 0..2 {
            let barrier = Arc::clone(&barrier);
            let meta = meta.clone();
            let (root, key) = (root.path(), &key);
            handles.push(scope.spawn(move || {
                barrier.wait();
                KeyFolder::create_at(root, key, meta, 1000)
            }));
        }
        handles
            .into_iter()
            .map(|handle| handle.join().expect("no panic"))
            .collect()
    });
    assert_eq!(
        outcomes.iter().filter(|outcome| outcome.is_ok()).count(),
        1,
        "{outcomes:?}"
    );
    assert_eq!(
        outcomes
            .iter()
            .filter_map(|outcome| outcome.as_ref().err())
            .filter(|error| error.is_in_use())
            .count(),
        1,
        "{outcomes:?}"
    );
    assert!(
        names_with(root.path(), ".claim.").is_empty(),
        "no prepared folder is left"
    );
    assert_eq!(
        read_meta(&KeyFolder::folder_path(root.path(), &key)),
        Some(meta.clone())
    );

    let mut winner = outcomes
        .into_iter()
        .find_map(Result::ok)
        .expect("one winner");
    winner.finish(10).expect("finishes");
    let exists = KeyFolder::create_at(root.path(), &key, meta, 1_000_000_000_000);
    assert!(exists.as_ref().err().is_some_and(CreateError::is_exists));
    assert!(
        names_with(root.path(), ".claim.").is_empty(),
        "a refused claim cleans up"
    );
}
