use super::{Destination, STALL_LIMIT, WritePermit, WriteRequest, destination};
use crate::publish::{FinalTarget, stage_bytes};
use std::{
    fs,
    path::Path,
    sync::{Arc, mpsc},
    thread,
    time::{Duration, Instant},
};

const TEST_WAIT: Duration = Duration::from_secs(5);

fn directory() -> tempfile::TempDir {
    tempfile::tempdir().expect("test directory")
}

fn publish(permit: WritePermit<'_>, path: &Path, text: &str) -> Option<()> {
    let stage = stage_bytes(path, text.as_bytes()).expect("stage save");
    permit
        .publish(
            || {
                FinalTarget::observe(path.to_path_buf(), true)
                    .map_err(|error| error.to_string())?
                    .publish(stage, true)
            },
            |_| (),
        )
        .expect("publish save")
}

fn wait_for_queued(destination: &Destination, request: &WriteRequest) {
    let (queue, _) = destination
        .changed
        .wait_timeout_while(
            destination.queue.lock().expect("queue"),
            TEST_WAIT,
            |queue| !queue.waiting.contains_key(&request.order()),
        )
        .expect("wait for queue");
    let queued = queue.waiting.contains_key(&request.order());
    drop(queue);
    assert!(queued, "writer was never queued");
}

#[test]
fn the_parked_writer_runs_after_the_owner_releases() {
    let destination = Destination::default();
    let a = WriteRequest::new("one", true);
    let b = WriteRequest::new("one", true);
    let active = destination.acquire(&a).expect("admit A").expect("permit A");
    thread::scope(|scope| {
        let waiting = scope.spawn(|| destination.acquire(&b).expect("admit B"));
        wait_for_queued(&destination, &b);
        drop(active);
        assert!(waiting.join().expect("writer B").is_some());
    });
}

#[test]
fn a_revoked_writer_replaces_nothing_and_a_failed_one_is_not_published() {
    let destination = Destination::default();
    let first = WriteRequest::new("one", false);
    let permit = destination.acquire(&first).expect("admit first").expect("permit");
    assert_eq!(permit.publish(|| Ok::<_, String>(7), |seven| seven + 1), Ok(Some(8)));

    let failing = WriteRequest::new("one", false);
    let permit = destination.acquire(&failing).expect("admit next").expect("permit");
    let recorded = std::cell::Cell::new(false);
    assert_eq!(
        permit.publish(|| Err::<(), _>("no".to_owned()), |()| recorded.set(true)),
        Err("no".to_owned())
    );
    assert!(!recorded.get());
    assert_eq!(destination.queue.lock().expect("queue").published, first.order());
    let retry = WriteRequest::new("one", false);
    assert!(destination.acquire(&retry).expect("admit retry").is_some());
}

#[test]
fn a_timed_out_writer_cannot_publish_or_release_a_newer_writer() {
    for old_releases_first in [false, true] {
        let directory = directory();
        let path = directory.path().join("target.psdd");
        let destination = destination(&path);
        let start = Instant::now();
        let a = WriteRequest::new("one", true);
        let b = WriteRequest::new("one", true);
        let c = WriteRequest::new("one", true);
        let active = destination
            .acquire_at(&a, || start)
            .expect("admit A")
            .expect("permit A");
        let staged = stage_bytes(&path, b"A").expect("stage A");
        let mut a_publish = Some(|| {
            active
                .publish(
                    || {
                        FinalTarget::observe(path.clone(), true)
                            .map_err(|error| error.to_string())?
                            .publish(staged, true)
                    },
                    |_| (),
                )
                .expect("release A")
        });
        thread::scope(|scope| {
            let (finished, result) = mpsc::channel();
            let target = &destination;
            let parked = &b;
            scope.spawn(move || {
                let permit = target.acquire(parked).expect("admit B");
                finished.send(permit.is_some()).expect("report B");
            });
            wait_for_queued(&destination, &b);
            let newest = destination
                .acquire_at(&c, || start + STALL_LIMIT)
                .expect("admit C after virtual timeout")
                .expect("permit C");
            assert!(
                !result.recv_timeout(TEST_WAIT).expect("B reported"),
                "C supersedes the queued B"
            );
            if old_releases_first {
                assert_eq!(a_publish.take().expect("A still owns its stage")(), None);
            }
            assert_eq!(publish(newest, &path, "C"), Some(()));
            if let Some(old) = a_publish.take() {
                assert_eq!(old(), None);
            }
        });
        assert_eq!(fs::read_to_string(path).expect("read published file"), "C");
        assert_eq!(fs::read_dir(directory.path()).expect("read directory").count(), 1);
    }
}

#[test]
fn the_publish_lock_is_per_destination_and_unwind_cleans_the_stage() {
    let directory = directory();
    let path = directory.path().join("a.psdd");
    let other_path = directory.path().join("b.psdd");
    let first = destination(&path);
    let other = destination(&other_path);
    let a = WriteRequest::new("document A", true);
    let b = WriteRequest::new("document B", true);
    let follow_up = WriteRequest::new("document A", true);
    let (publishing, entered) = mpsc::channel();
    let (release, proceed) = mpsc::channel();
    thread::scope(|scope| {
        let writer = scope.spawn(|| {
            let active = first.acquire(&a).expect("admit A").expect("permit A");
            let stage = stage_bytes(&path, b"A").expect("stage A");
            let _ = active.publish(
                move || -> Result<(), String> {
                    publishing.send(()).expect("signal active publication");
                    let _stage = stage;
                    proceed
                        .recv_timeout(TEST_WAIT)
                        .expect("release publication");
                    panic!("controlled writer failure");
                },
                |()| (),
            );
        });
        entered
            .recv_timeout(TEST_WAIT)
            .expect("A entered publication");
        assert!(
            first.queue.try_lock().is_err(),
            "another writer cannot revoke A now"
        );
        let independent = other.acquire(&b).expect("admit B").expect("permit B");
        assert_eq!(publish(independent, &other_path, "B"), Some(()));
        release.send(()).expect("release A");
        assert!(writer.join().is_err());
    });
    let next = first
        .acquire(&follow_up)
        .expect("admit retry")
        .expect("permit retry");
    assert_eq!(publish(next, &path, "retry"), Some(()));
    assert_eq!(fs::read_to_string(&path).expect("read retry"), "retry");
    assert_eq!(fs::read_dir(directory.path()).expect("read directory").count(), 2);
}

#[test]
fn a_late_preparation_from_an_old_window_cannot_overwrite_the_new_window() {
    let directory = directory();
    let path = directory.path().join("shared.psdd");
    let alias = directory.path().join(".").join("shared.psdd");
    let old = WriteRequest::new("old window", true);
    let new = WriteRequest::new("new window", true);
    let shared = destination(&path);
    let equivalent = destination(&alias);
    assert!(Arc::ptr_eq(&shared, &equivalent));
    let permit = equivalent
        .acquire(&new)
        .expect("admit new")
        .expect("new permit");
    assert_eq!(publish(permit, &alias, "new window"), Some(()));
    drop(shared);
    drop(equivalent);
    let after_replacement = destination(&path);
    assert!(
        after_replacement
            .acquire(&old)
            .expect("check old")
            .is_none()
    );
    assert_eq!(
        fs::read_to_string(path).expect("read saved file"),
        "new window"
    );
}

#[cfg(unix)]
#[test]
fn directory_symlinks_share_the_real_destination_gate() {
    let directory = directory();
    let real_parent = directory.path().join("real");
    fs::create_dir(&real_parent).expect("real parent");
    let alias = directory.path().join("alias");
    std::os::unix::fs::symlink(&real_parent, &alias).expect("symlink");
    let direct = destination(&real_parent.join("design.psdd"));
    let indirect = destination(&alias.join("design.psdd"));
    assert!(Arc::ptr_eq(&direct, &indirect));
}

#[cfg(unix)]
#[test]
fn a_link_and_its_file_share_one_queue() {
    use std::os::unix::fs::symlink;
    let directory = directory();
    let real_parent = directory.path().join("real");
    let link_parent = directory.path().join("links");
    fs::create_dir(&real_parent).expect("real parent");
    fs::create_dir(&link_parent).expect("link parent");

    let real = real_parent.join("real.psdd");
    let link = link_parent.join("link.psdd");
    fs::write(&real, b"design").expect("real file");
    symlink(&real, &link).expect("link");
    let direct = destination(&real);
    assert!(Arc::ptr_eq(&direct, &destination(&link)));

    let later = real_parent.join("later.psdd");
    let dangling = link_parent.join("dangling.psdd");
    symlink(&later, &dangling).expect("dangling link");
    let before = destination(&dangling);
    assert!(Arc::ptr_eq(&before, &destination(&later)));
    fs::write(&later, b"design").expect("the file is made");
    assert!(Arc::ptr_eq(&before, &destination(&dangling)));

    let x = link_parent.join("x.psdd");
    let y = link_parent.join("y.psdd");
    symlink(&y, &x).expect("circle");
    symlink(&x, &y).expect("circle");
    let circle = destination(&x);
    assert!(Arc::ptr_eq(&circle, &destination(&x)));
}

/// `Ring.psdd` and `ring.psdd` as one file, on a drive with and without letter case.
#[cfg(unix)]
fn linked_spellings(folder: &Path) -> (std::path::PathBuf, std::path::PathBuf) {
    let upper = folder.join("Ring.psdd");
    let lower = folder.join("ring.psdd");
    fs::write(&upper, b"design").expect("design file");
    if let Err(error) = fs::hard_link(&upper, &lower) {
        // The drive ignores letter case, so the second name is there already.
        assert_eq!(
            error.kind(),
            std::io::ErrorKind::AlreadyExists,
            "link the second spelling: {error}"
        );
    }
    (upper, lower)
}

#[cfg(unix)]
#[test]
fn two_spellings_of_one_file_share_the_queue() {
    let directory = directory();
    let (upper, lower) = linked_spellings(directory.path());
    let first = destination(&upper);
    let second = destination(&lower);
    let third = destination(&upper);
    assert!(Arc::ptr_eq(&first, &second));
    assert!(Arc::ptr_eq(&first, &third));
}

#[cfg(unix)]
fn assert_own_queues(first: &Path, second: &Path) {
    let held = destination(first);
    assert!(
        !Arc::ptr_eq(&held, &destination(second)),
        "{} and {} share a queue",
        first.display(),
        second.display()
    );
}

#[cfg(unix)]
#[test]
fn different_files_keep_their_own_queue() {
    let both = directory();
    let upper = both.path().join("Ring.psdd");
    let lower = both.path().join("ring.psdd");
    fs::write(&upper, b"upper").expect("first file");
    fs::write(&lower, b"lower").expect("second file");
    if fs::read(&upper).expect("read first file") == b"upper" {
        assert_own_queues(&upper, &lower);
    } else {
        eprintln!("row left out: the drive ignores letter case, the two names are one file");
    }

    let neither = directory();
    assert_own_queues(
        &neither.path().join("Ring.psdd"),
        &neither.path().join("ring.psdd"),
    );

    let one = directory();
    let upper = one.path().join("Ring.psdd");
    let lower = one.path().join("ring.psdd");
    fs::write(&upper, b"design").expect("the only file");
    if fs::symlink_metadata(&lower).is_err() {
        assert_own_queues(&upper, &lower);
    } else {
        eprintln!("row left out: the drive ignores letter case, the other name exists too");
    }

    let folders = directory();
    let left = folders.path().join("left");
    let right = folders.path().join("right");
    fs::create_dir(&left).expect("first folder");
    fs::create_dir(&right).expect("second folder");
    fs::write(left.join("Ring.psdd"), b"design").expect("file");
    fs::hard_link(left.join("Ring.psdd"), right.join("Ring.psdd")).expect("link across folders");
    assert_own_queues(&left.join("Ring.psdd"), &right.join("Ring.psdd"));

    let names = directory();
    let ring = names.path().join("Ring.psdd");
    let rings = names.path().join("Rings.psdd");
    fs::write(&ring, b"design").expect("file");
    fs::hard_link(&ring, &rings).expect("link under another name");
    assert_own_queues(&ring, &rings);
}

#[cfg(unix)]
#[test]
fn an_older_save_under_another_spelling_is_dropped() {
    let directory = directory();
    let (upper, lower) = linked_spellings(directory.path());
    let a = WriteRequest::new("one", true);
    let b = WriteRequest::new("one", true);
    let newer = destination(&lower);
    let permit = newer.acquire(&b).expect("admit B").expect("permit B");
    // Nothing is written: a replacement would part the two linked names, which a drive that
    // ignores letter case cannot do.
    assert_eq!(
        permit.publish(|| Ok::<_, String>(()), |()| ()),
        Ok(Some(()))
    );
    drop(newer);
    let older = destination(&upper);
    assert!(older.acquire(&a).expect("check A").is_none());
}

#[cfg(not(windows))]
#[test]
fn the_registry_is_free_while_the_drive_is_asked() {
    use super::destination_with;
    use std::cell::RefCell;

    let directory = directory();
    let held = destination(&directory.path().join("Ring.psdd"));
    let kept = Arc::downgrade(&held);
    let held = RefCell::new(Some(held));
    let joined = destination_with(&directory.path().join("ring.psdd"), |_, _| {
        drop(held.borrow_mut().take());
        let (done, finished) = mpsc::channel();
        // Not scoped: a held registry must fail the test, not hang it.
        thread::spawn(move || {
            // Makes and drops a request, which locks the registry and prunes idle queues.
            drop(WriteRequest::new("x", true));
            done.send(()).expect("report");
        });
        finished
            .recv_timeout(TEST_WAIT)
            .expect("the registry is free while the drive is asked");
        true
    });
    assert!(
        kept.upgrade()
            .is_some_and(|kept| Arc::ptr_eq(&kept, &joined))
    );
}

#[test]
fn windows_keys_preserve_distinct_names_without_expanding_case() {
    let key = |name: &str| super::windows_key_units(name.encode_utf16());
    assert_eq!(key("Äsc.psdd"), key("äSC.PSDD"));
    assert_ne!(key("Straße.psdd"), key("STRASSE.psdd"));
    // An unpaired surrogate stays the unit it is.
    for unpaired in [0xD800, 0xD801] {
        assert_eq!(super::windows_key_units([unpaired]), [unpaired]);
    }
}

#[test]
fn requests_from_another_epoch_or_with_a_continuation_do_not_coalesce() {
    let destination = Destination::default();
    let active = WriteRequest::new("same", true);
    let another_epoch = WriteRequest::new("different", true);
    let continuation = WriteRequest::new("same", false);
    let newer = WriteRequest::new("same", true);
    let current = destination
        .acquire(&active)
        .expect("admit active")
        .expect("active permit");
    {
        let mut queue = destination.queue.lock().expect("queue");
        for request in [&another_epoch, &continuation, &newer] {
            assert!(queue.enqueue(request).expect("enqueue"));
        }
        let orders: Vec<_> = queue.waiting.keys().copied().collect();
        assert_eq!(
            orders,
            [another_epoch.order(), continuation.order(), newer.order()]
        );
        queue.waiting.clear();
    }
    drop(current);
}
