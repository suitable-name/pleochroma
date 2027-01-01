//! The manual clear removes only the generation it judged safe: the folder is
//! replaced at each point of the removal by a hook, never by timing.

use std::{
    fs,
    path::{Path, PathBuf},
};

use super::{
    key::CacheKey,
    lru::{clear, clear_at},
    persist::{EvictStep, HEARTBEAT_SECS, KeyFolder, unix_now},
    tests_persist::{TempDir, sample_meta},
};
use crate::renderer::accel::CacheCompression;

const SENTINEL: &[u8] = b"bytes of the replacement";

fn key(n: u8) -> CacheKey {
    CacheKey::from_bytes([n; 16])
}

/// An unfinished cache stamped now, as a running writer holds it, with a sentinel tile.
fn writer(root: &Path, n: u8) -> KeyFolder {
    let key = key(n);
    let (_, mut meta) = sample_meta(CacheCompression::Zstd);
    meta.key = key.to_string();
    meta.created_unix = unix_now();
    meta.last_used_unix = unix_now();
    let folder = KeyFolder::create(root, &key, meta).expect("creates");
    fs::write(sentinel(folder.dir()), SENTINEL).expect("writes");
    folder
}

fn finished(root: &Path, n: u8) -> PathBuf {
    let mut folder = writer(root, n);
    folder.finish(10).expect("finishes");
    folder.dir().to_path_buf()
}

fn sentinel(dir: &Path) -> PathBuf {
    dir.join("tiles").join("00000.zst")
}

fn leftovers(root: &Path) -> Vec<PathBuf> {
    fs::read_dir(root)
        .expect("lists")
        .flatten()
        .filter(|entry| entry.file_name().to_string_lossy().contains(".discard."))
        .map(|entry| entry.path())
        .collect()
}

/// Moves a writer prepared under another root (another lock) onto `dir`, as a process that does
/// not honour the lock would.
fn move_in(prepared: &Path, n: u8, dir: &Path) {
    fs::rename(prepared.join(key(n).to_string()), dir).expect("moves the replacement in");
}

/// A writer that claims the key after the clear listed it keeps its folder,
/// goes on writing and is not counted; the other cache and foreign files are handled as ever.
#[test]
fn a_writer_claiming_after_the_listing_is_not_cleared() {
    let root = TempDir::new("claim");
    let retired = finished(root.path(), 1);
    let control = finished(root.path(), 2);
    fs::write(root.path().join("notes.txt"), "x").expect("writes");
    let mut replacement = None;
    let removed = clear_at(root.path(), unix_now(), &mut |at, step, _| {
        if *at == key(1) && step == EvictStep::BeforeDetach {
            fs::remove_dir_all(&retired).expect("the old one is retired");
            replacement = Some(writer(root.path(), 1));
        }
        true
    })
    .expect("clears");
    assert_eq!(removed, 1, "only the control");
    assert!(!control.exists());
    assert!(root.path().join("notes.txt").is_file());
    assert_eq!(fs::read(sentinel(&retired)).expect("stays"), SENTINEL);
    let mut replacement = replacement.expect("the hook ran");
    replacement
        .mark_used_at(unix_now() + HEARTBEAT_SECS)
        .expect("the writer still writes");
}

/// A finished folder that replaced the listed one is another generation and
/// stays. Fails when the clear judges the path and not the listed generation.
#[test]
fn a_finished_replacement_is_not_the_listed_generation() {
    let root = TempDir::new("finished");
    let retired = finished(root.path(), 1);
    let removed = clear_at(root.path(), unix_now(), &mut |_, step, _| {
        if step == EvictStep::BeforeDetach {
            fs::remove_dir_all(&retired).expect("the old one is retired");
            finished(root.path(), 1);
        }
        true
    })
    .expect("clears");
    assert_eq!(removed, 0);
    assert_eq!(fs::read(sentinel(&retired)).expect("stays"), SENTINEL);
}

/// A replacement that lands between the judgement and the move is caught by
/// the recheck of the moved folder and put back. Fails when the clear removes the public folder
/// after its check, or does not check the moved folder.
#[test]
fn a_replacement_before_the_move_is_put_back() {
    let root = TempDir::new("move");
    let other = TempDir::new("move_other");
    let dir = finished(root.path(), 1);
    let _replacement = writer(other.path(), 1);
    let mut detached = 0;
    let removed = clear_at(root.path(), unix_now(), &mut |_, step, _| {
        if step == EvictStep::BeforeRename {
            fs::remove_dir_all(&dir).expect("the old one is retired");
            move_in(other.path(), 1, &dir);
        }
        detached += usize::from(step == EvictStep::Detached);
        true
    })
    .expect("clears");
    assert_eq!((detached, removed), (1, 0));
    assert_eq!(fs::read(sentinel(&dir)).expect("stays"), SENTINEL);
    assert_eq!(leftovers(root.path()), [] as [PathBuf; 0]);
}

/// A writer that claims the key after the folder was moved aside is untouched
/// while the listed generation is removed.
#[test]
fn a_replacement_after_the_move_is_untouched() {
    let root = TempDir::new("after");
    let other = TempDir::new("after_other");
    let dir = finished(root.path(), 1);
    let _replacement = writer(other.path(), 1);
    let removed = clear_at(root.path(), unix_now(), &mut |_, step, _| {
        if step == EvictStep::Detached {
            move_in(other.path(), 1, &dir);
        }
        true
    })
    .expect("clears");
    assert_eq!(removed, 1);
    assert_eq!(fs::read(sentinel(&dir)).expect("stays"), SENTINEL);
    assert_eq!(leftovers(root.path()), [] as [PathBuf; 0]);
}

/// When the moved folder turns out to be a replacement and the path is taken
/// again, neither is deleted. Fails when a failed restore deletes the moved folder.
#[test]
fn a_failed_restore_deletes_neither_generation() {
    let root = TempDir::new("restore");
    let first = TempDir::new("restore_first");
    let second = TempDir::new("restore_second");
    let dir = finished(root.path(), 1);
    let _a = writer(first.path(), 1);
    let _b = writer(second.path(), 1);
    let removed = clear_at(root.path(), unix_now(), &mut |_, step, _| {
        if step == EvictStep::BeforeRename {
            fs::remove_dir_all(&dir).expect("the old one is retired");
            move_in(first.path(), 1, &dir);
        }
        if step == EvictStep::Detached {
            move_in(second.path(), 1, &dir);
        }
        true
    })
    .expect("clears");
    assert_eq!(removed, 0);
    assert_eq!(
        fs::read(sentinel(&dir)).expect("the newest stays"),
        SENTINEL
    );
    let left = leftovers(root.path());
    assert_eq!(left.len(), 1, "{left:?}");
    assert_eq!(fs::read(sentinel(&left[0])).expect("retained"), SENTINEL);
}

/// A folder that cannot be deleted does not stop the others, and is the error
/// when nothing was deleted.
#[test]
fn a_failed_deletion_is_reported_as_before() {
    for others in [1, 0] {
        let root = TempDir::new("io");
        finished(root.path(), 1);
        if others == 1 {
            finished(root.path(), 2);
        }
        let outcome = clear_at(root.path(), unix_now(), &mut |at, step, path| {
            if *at == key(1) && step == EvictStep::Judged {
                // A plain file where the folder was: removing it as a folder fails.
                fs::remove_dir_all(path).expect("removes");
                fs::write(path, b"x").expect("writes");
            }
            true
        });
        if others == 1 {
            assert_eq!(outcome.expect("one folder went"), 1);
        } else {
            assert!(outcome.is_err(), "{outcome:?}");
        }
    }
}

/// The manual clear keeps a folder it cannot read, and says so when there was
/// nothing else to delete.
#[test]
fn clear_keeps_a_folder_it_cannot_read() {
    let root = TempDir::new("clear");
    let dir = finished(root.path(), 1);
    fs::remove_file(dir.join("meta.json")).expect("removes");
    fs::create_dir(dir.join("meta.json")).expect("a directory in place of the file");
    assert!(clear(root.path()).is_err());
    finished(root.path(), 2);
    assert_eq!(clear(root.path()).expect("the readable one goes"), 1);
    assert_eq!(fs::read(sentinel(&dir)).expect("stays"), SENTINEL);
}
