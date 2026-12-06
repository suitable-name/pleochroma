use super::{needs_write, read_blob, shard_key, write_atomic, write_if_changed};
use std::{
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

fn scratch_dir() -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let path = std::env::temp_dir().join(format!(
        "pleochroma-cache-test-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&path).expect("test directory");
    path
}

#[test]
fn shard_identity_includes_shader_entry_and_exact_overrides() {
    let base = shard_key("shader", "main", &[("B", 2.0), ("A", 1.0)]);
    assert_eq!(base, shard_key("shader", "main", &[("A", 1.0), ("B", 2.0)]));
    assert_ne!(
        base,
        shard_key("changed", "main", &[("B", 2.0), ("A", 1.0)])
    );
    assert_ne!(
        base,
        shard_key("shader", "other", &[("B", 2.0), ("A", 1.0)])
    );
    assert_ne!(base, shard_key("shader", "main", &[("B", 3.0), ("A", 1.0)]));
    assert_ne!(shard_key("ab", "c", &[]), shard_key("a", "bc", &[]));
    assert_ne!(
        shard_key("s", "m", &[("A", 0.0)]),
        shard_key("s", "m", &[("A", -0.0)])
    );
}

#[test]
fn a_shard_key_has_a_known_answer() {
    assert_eq!(
        shard_key("shader", "main", &[("A", 1.0)]),
        "9e57ab5453827b9da47b12b1dee96c56",
        "changing this invalidates every stored cache: bump the `wgpu30-v2` folder / version \
         prefix on purpose"
    );
}

#[test]
fn a_blob_is_read_within_its_bounds_only() {
    let dir = scratch_dir();
    let path = dir.join("blob.bin");
    std::fs::write(&path, b"").unwrap();
    assert!(read_blob(&path, 8).is_err(), "an empty file is a miss");
    std::fs::write(&path, [7u8; 8]).unwrap();
    assert_eq!(read_blob(&path, 8).unwrap(), vec![7u8; 8]);
    std::fs::write(&path, [7u8; 9]).unwrap();
    assert!(read_blob(&path, 8).is_err(), "an oversized file is a miss");
    assert!(read_blob(&dir.join("missing.bin"), 8).is_err());
    std::fs::remove_file(path).unwrap();
    std::fs::remove_dir(dir).unwrap();
}

#[test]
fn independent_variants_and_simultaneous_same_variant_writes_keep_complete_blobs() {
    let dir = scratch_dir();
    let path = dir.join("path-material.bin");
    let ray = dir.join("ray.bin");
    write_atomic(&path, b"original").expect("first write");
    write_atomic(&ray, b"ray pipeline").expect("different variant");
    let barrier = std::sync::Barrier::new(8);
    std::thread::scope(|scope| {
        for value in 0u8..8 {
            let (path, barrier) = (&path, &barrier);
            scope.spawn(move || {
                barrier.wait();
                write_atomic(path, &vec![value; 4096]).expect("concurrent atomic replacement");
            });
        }
    });
    let bytes = std::fs::read(&path).expect("complete cache");
    assert_eq!(bytes.len(), 4096);
    assert!(bytes.iter().all(|value| *value == bytes[0]));
    assert_eq!(std::fs::read(&ray).unwrap(), b"ray pipeline");
    assert_eq!(
        std::fs::read_dir(&dir).unwrap().count(),
        2,
        "no temporary files retained"
    );
    std::fs::remove_file(path).unwrap();
    std::fs::remove_file(ray).unwrap();
    std::fs::remove_dir(dir).unwrap();
}

#[test]
fn failed_replacement_cleans_up_temporary_file() {
    let dir = scratch_dir();
    let destination = dir.join("directory-not-file.bin");
    std::fs::create_dir(&destination).unwrap();
    assert!(write_atomic(&destination, b"cache").is_err());
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
    std::fs::remove_dir(destination).unwrap();
    std::fs::remove_dir(dir).unwrap();
}

#[test]
fn a_write_sweeps_only_the_stale_temporary_files() {
    let dir = scratch_dir();
    let stale = dir.join("shard.1.2.3.tmp");
    let young = dir.join("shard.4.5.6.tmp");
    for path in [&stale, &young] {
        std::fs::write(path, b"partial").unwrap();
    }
    let two_days = std::time::Duration::from_hours(48);
    std::fs::File::options()
        .write(true)
        .open(&stale)
        .unwrap()
        .set_modified(std::time::SystemTime::now() - two_days)
        .unwrap();
    let path = dir.join("shard.bin");
    write_atomic(&path, b"driver data").unwrap();
    assert!(!stale.exists(), "a day-old temporary file is removed");
    assert!(
        young.exists(),
        "a recent temporary file may be a live writer's"
    );
    assert_eq!(std::fs::read(&path).unwrap(), b"driver data");
    std::fs::remove_file(young).unwrap();
    std::fs::remove_file(path).unwrap();
    std::fs::remove_dir(dir).unwrap();
}

#[test]
fn an_unchanged_blob_is_not_rewritten() {
    let dir = scratch_dir();
    let path = dir.join("shard.bin");
    write_atomic(&path, b"driver data").unwrap();
    let modified = std::fs::metadata(&path).unwrap().modified().unwrap();
    assert!(!needs_write(Some(b"driver data"), b"driver data"));
    let written = write_if_changed(&path, Some(b"driver data"), b"driver data").unwrap();
    assert!(!written);
    assert_eq!(std::fs::read(&path).unwrap(), b"driver data");
    assert_eq!(
        std::fs::metadata(&path).unwrap().modified().unwrap(),
        modified
    );
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
    std::fs::remove_file(path).unwrap();
    std::fs::remove_dir(dir).unwrap();
}

#[test]
fn a_changed_or_new_blob_is_written() {
    let dir = scratch_dir();
    let path = dir.join("shard.bin");
    assert!(write_if_changed(&path, None, b"first").unwrap());
    assert_eq!(std::fs::read(&path).unwrap(), b"first");
    assert!(write_if_changed(&path, Some(b"first"), b"second, longer").unwrap());
    assert_eq!(std::fs::read(&path).unwrap(), b"second, longer");
    assert!(write_if_changed(&path, Some(b"second, longer"), b"second, other").unwrap());
    assert_eq!(std::fs::read(&path).unwrap(), b"second, other");
    std::fs::remove_file(path).unwrap();
    std::fs::remove_dir(dir).unwrap();
}
