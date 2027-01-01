//! A folder that cannot be read is never treated as empty or replaced; a
//! child of `tests_persist`.

use std::{io, path::Path};

use super::{
    CacheCompression, CreateError, KeyFolder, RebuildReason, TempDir, UNFINISHED_GRACE_SECS, fs,
    read_meta, sample_meta, siblings, unix_now,
};
use crate::renderer::path_cache::{
    key::CacheKey,
    persist::{EvictStep, sweep_discarded_at},
};

const SENTINEL: &[u8] = b"tile bytes of the generation that must survive";

/// An unfinished folder stamped at Unix second 1000 with one sentinel tile.
fn stale_folder(root: &Path) -> (CacheKey, KeyFolder) {
    let (key, meta) = sample_meta(CacheCompression::Zstd);
    let folder = KeyFolder::create_at(root, &key, meta, 1000).expect("creates");
    fs::write(folder.dir().join("tiles").join("00000.zst"), SENTINEL).expect("writes");
    (key, folder)
}

/// Puts a directory where `meta.json` belongs, so reading it fails with another error than "not
/// found".
fn make_unreadable(dir: &Path) {
    let meta = dir.join("meta.json");
    fs::remove_file(&meta).expect("removes");
    fs::create_dir(&meta).expect("a directory in place of the file");
}

fn modified_unix(dir: &Path) -> u64 {
    fs::metadata(dir)
        .expect("metadata")
        .modified()
        .expect("modified")
        .duration_since(std::time::UNIX_EPOCH)
        .expect("after the epoch")
        .as_secs()
}

fn assert_kept(dir: &Path) {
    assert_eq!(
        fs::read(dir.join("tiles").join("00000.zst")).expect("the tile stays"),
        SENTINEL
    );
    assert!(dir.join("meta.json").is_dir(), "the folder is as it was");
}

/// `open` followed by `create` past the grace period leaves an unreadable
/// generation in place and reports an I/O failure. Fails when the claim's judge folds
/// "unreadable" into "no metadata": the folder is then stale and replaced.
#[test]
fn open_then_create_cannot_erase_an_unreadable_generation() {
    let root = TempDir::new("create");
    let (key, folder) = stale_folder(root.path());
    make_unreadable(folder.dir());
    let later = modified_unix(folder.dir()) + UNFINISHED_GRACE_SECS + 1;
    assert_eq!(
        KeyFolder::open_at(root.path(), &key, later).err(),
        Some(RebuildReason::Unreadable)
    );
    let (_, meta) = sample_meta(CacheCompression::Zstd);
    let refused = KeyFolder::create_at(root.path(), &key, meta, later);
    assert!(
        matches!(refused, Err(CreateError::Io(_))),
        "an I/O failure, not a claim: {refused:?}"
    );
    assert_kept(folder.dir());
    assert_eq!(siblings(root.path(), &key), Vec::<String>::new());
}

/// Metadata that becomes unreadable only for the recheck after the folder was
/// moved aside keeps the folder too. Fails when the recheck folds "unreadable" into "no
/// metadata": the moved folder is then deleted and the claim succeeds.
#[test]
fn a_read_failure_on_the_recheck_puts_the_folder_back() {
    let root = TempDir::new("recheck");
    let (key, folder) = stale_folder(root.path());
    let (_, meta) = sample_meta(CacheCompression::Zstd);
    let later = unix_now() + UNFINISHED_GRACE_SECS + 100;
    let mut faults = 0;
    let refused = KeyFolder::create_at_observed(
        root.path(),
        &key,
        meta,
        later,
        &mut |step, path| {
            if step == EvictStep::Detached {
                make_unreadable(path);
                faults += 1;
            }
            true
        },
        &mut |_| {},
    );
    assert_eq!(faults, 1, "the fault was injected after the move");
    assert!(matches!(refused, Err(CreateError::Io(_))), "{refused:?}");
    assert_kept(folder.dir());
    assert_eq!(siblings(root.path(), &key), Vec::<String>::new());
}

/// Control: a stale folder whose metadata is malformed or missing is still
/// replaced, and inside the grace period it is in use.
#[test]
fn stale_malformed_and_missing_metadata_are_still_replaced() {
    for damage in ["malformed", "missing"] {
        let root = TempDir::new("control");
        let (key, folder) = stale_folder(root.path());
        let meta_path = folder.dir().join("meta.json");
        if damage == "malformed" {
            fs::write(&meta_path, "{ cut off").expect("writes");
        } else {
            fs::remove_file(&meta_path).expect("removes");
        }
        let modified = modified_unix(folder.dir());
        let (_, meta) = sample_meta(CacheCompression::Zstd);
        let inside = KeyFolder::create_at(root.path(), &key, meta.clone(), modified);
        assert!(
            inside.as_ref().err().is_some_and(CreateError::is_in_use),
            "{damage}: {inside:?}"
        );
        let later = modified_unix(folder.dir()) + UNFINISHED_GRACE_SECS + 1;
        KeyFolder::create_at(root.path(), &key, meta.clone(), later).expect("replaces");
        assert!(!folder.dir().join("tiles").join("00000.zst").exists());
        assert_eq!(read_meta(folder.dir()), Some(meta), "{damage}");
    }
}

/// The sweep keeps an old leftover it cannot read and takes a readable one.
/// Fails when the sweep deletes by name alone.
#[test]
fn the_sweep_keeps_a_leftover_it_cannot_read() {
    let root = TempDir::new("sweep");
    let (key, folder) = stale_folder(root.path());
    let unreadable = root.path().join(format!("{key}.discard.1.1000000000"));
    fs::rename(folder.dir(), &unreadable).expect("moves");
    make_unreadable(&unreadable);
    let readable = root.path().join(format!("{key}.discard.2.1000000000"));
    fs::create_dir_all(&readable).expect("creates");
    let removed = sweep_discarded_at(root.path(), 1 + UNFINISHED_GRACE_SECS);
    assert_eq!(removed, 1);
    assert!(!readable.exists());
    assert_kept(&unreadable);
    // The premise: reading fails with another kind than "not found".
    let error = fs::read_to_string(unreadable.join("meta.json")).expect_err("a directory");
    assert_ne!(error.kind(), io::ErrorKind::NotFound);
}
