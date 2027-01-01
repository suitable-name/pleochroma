//! Tests of the process-wide settings store: save-then-live changes, locking while the file is
//! written, the hook summary, concurrent updates, restores and the test guards.

use super::*;
use crate::test_support::TempDir;
use std::path::Path;

fn store_in(name: &str) -> (Store, TempDir) {
    let dir = TempDir::new(&format!("store-{name}"));
    let path = dir.path().join("coordinator.toml");
    (
        Store {
            path,
            data_dir: dir.path().to_path_buf(),
            settings: CoordinatorSettings::default(),
        },
        dir,
    )
}

#[test]
fn a_change_saves_first_and_reports_the_groups() {
    let (store, _dir) = store_in("commit");
    let path = store.path.clone();
    let cell = Mutex::new(Some(store));
    let writer = Mutex::new(());
    let (live, summary) = change_in(&cell, &writer, |live| {
        live.with_patch(&SettingsPatch {
            job_retention_days: Some(30),
            ..SettingsPatch::default()
        })
    })
    .expect("saved")
    .expect("changed");
    assert_eq!(summary, "storage");
    assert_eq!(live.job_retention_days, 30);
    assert_eq!(
        crate::blocks::lock::lock(&cell)
            .as_ref()
            .expect("store")
            .settings,
        live
    );
    assert_eq!(
        CoordinatorSettings::load(&path).settings.job_retention_days,
        30
    );
}

#[test]
fn a_failed_save_leaves_the_live_settings_alone() {
    let (store, _dir) = store_in("failed");
    // A folder where the file should be: the rename cannot succeed.
    std::fs::create_dir_all(&store.path).expect("blocker");
    let cell = Mutex::new(Some(store));
    let writer = Mutex::new(());
    let failed = change_in(&cell, &writer, |live| {
        let mut next = live.clone();
        next.security.discovery = false;
        Ok(next)
    });
    assert!(failed.is_err());
    assert!(
        crate::blocks::lock::lock(&cell)
            .as_ref()
            .expect("store")
            .settings
            .security
            .discovery
    );
}

/// The store is not locked while the file is written, so a reader of the
/// settings never waits for the disk; the new settings are live only after the file is.
#[test]
fn the_store_is_not_locked_while_the_settings_file_is_written() {
    let (store, _dir) = store_in("save-unlocked");
    let cell = Mutex::new(Some(store));
    let writer = Mutex::new(());
    let mut saw_free_store = false;
    let made = change_saving(
        &cell,
        &writer,
        |live| {
            let mut next = live.clone();
            next.security.discovery = false;
            Ok(next)
        },
        |_| {},
        |_, _| {
            saw_free_store = cell.try_lock().is_ok();
            // Not live before the file is written.
            assert!(
                crate::blocks::lock::lock(&cell)
                    .as_ref()
                    .expect("store")
                    .settings
                    .security
                    .discovery
            );
            Ok(())
        },
    );
    assert!(made.expect("saved").is_some());
    assert!(
        saw_free_store,
        "a reader gets the store while the file is written"
    );
    assert!(
        !crate::blocks::lock::lock(&cell)
            .as_ref()
            .expect("store")
            .settings
            .security
            .discovery
    );
}

/// A reload reads the file outside the store's lock, too.
#[test]
fn a_reload_reads_the_file_outside_the_store_lock() {
    let (store, _dir) = store_in("reload-unlocked");
    let cell = Mutex::new(Some(store));
    let writer = Mutex::new(());
    let mut saw_free_store = false;
    let (outcome, summary) = reload_in(&cell, &writer, |path| {
        saw_free_store = cell.try_lock().is_ok();
        let mut file = CoordinatorSettings::load(path);
        file.settings.job_retention_days = 30;
        file
    })
    .expect("reloaded");
    assert!(saw_free_store);
    assert_eq!(outcome.settings.job_retention_days, 30);
    assert_eq!(summary, "storage");
    assert_eq!(
        crate::blocks::lock::lock(&cell)
            .as_ref()
            .expect("store")
            .settings
            .job_retention_days,
        30
    );
}

/// The hook gets the summary of its own change, not a process-wide "last"
/// one, so two changes in a row announce what each one touched.
#[test]
fn each_announcement_carries_its_own_summary() {
    let seen: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let record = Arc::clone(&seen);
    let hook: ChangeHook = Arc::new(move |_, summary| {
        crate::blocks::lock::lock(&record).push(summary.to_owned());
    });
    let settings = CoordinatorSettings::default();
    call_hook(Some(&hook), &settings, "performance");
    call_hook(Some(&hook), &settings, "storage");
    call_hook(None, &settings, "ignored");
    assert_eq!(
        *crate::blocks::lock::lock(&seen),
        ["performance", "storage"]
    );
}

/// Two threads change the settings at the same time, many times each: every change lands
/// and none fails with a "settings changed" error.
#[test]
fn concurrent_updates_both_land() {
    const STEPS: u32 = 25;
    let (store, dir) = store_in("concurrent");
    let file = dir.path().join("coordinator.toml");
    let cell = Mutex::new(Some(store));
    let writer = Mutex::new(());
    let bump = |read: fn(&CoordinatorSettings) -> u32, write: fn(&mut CoordinatorSettings, u32)| {
        for _ in 0..STEPS {
            let made = change_in(&cell, &writer, |live| {
                let mut next = live.clone();
                // Read the live value inside the change: a lost update shows as a
                // smaller total at the end.
                write(&mut next, read(live) + 1);
                next.validate()?;
                Ok(next)
            });
            assert!(made.expect("no change may fail").is_some());
        }
    };
    std::thread::scope(|scope| {
        scope.spawn(|| {
            bump(|s| s.job_retention_days, |s, v| s.job_retention_days = v);
        });
        scope.spawn(|| {
            bump(|s| s.max_per_address, |s, v| s.max_per_address = v);
        });
    });
    let live = crate::blocks::lock::lock(&cell)
        .as_ref()
        .expect("store")
        .settings
        .clone();
    let defaults = CoordinatorSettings::default();
    assert_eq!(live.job_retention_days, defaults.job_retention_days + STEPS);
    assert_eq!(live.max_per_address, defaults.max_per_address + STEPS);
    // The file holds the last change too.
    let saved = CoordinatorSettings::load(&file).settings;
    assert_eq!(saved, live);
}

#[test]
fn storage_overrides_sit_under_the_data_folder() {
    let (mut store, _dir) = store_in("storage");
    store.data_dir = PathBuf::from("/data");
    let o = store.storage_overrides();
    assert_eq!(o.job_dir, Path::new("/data").join("jobs"));
    assert_eq!(o.cache_dir, Path::new("/data").join("asset-cache"));
    assert_eq!(o.job_retention_hours, 7 * 24);
    assert_eq!(o.cache_mib, 2048);
    store.settings.data_folder = Some(PathBuf::from("/chosen"));
    assert_eq!(
        store.storage_overrides().job_dir,
        Path::new("/chosen").join("jobs")
    );
}

/// What a change applies to the running program is applied while the writer lock is
/// still held, from the settings as saved. A change made at the same time waits for it, so
/// the live values cannot end up in another order than the file.
#[test]
fn a_change_reaches_the_program_under_the_writer_lock_from_the_saved_settings() {
    let (store, dir) = store_in("then-under-lock");
    let file = dir.path().join("coordinator.toml");
    let cell = Mutex::new(Some(store));
    let writer = Mutex::new(());
    let mut seen = None;
    let made = change_then(
        &cell,
        &writer,
        |live| {
            let mut next = live.clone();
            next.whole_image_seconds = 10;
            Ok(next)
        },
        |saved| {
            assert!(
                writer.try_lock().is_err(),
                "the program is changed while the writer lock is held"
            );
            assert_eq!(CoordinatorSettings::load(&file).settings, *saved);
            seen = Some(saved.whole_image_seconds);
        },
    );
    assert!(made.expect("saved").is_some());
    assert_eq!(seen, Some(10));
    assert!(writer.try_lock().is_ok(), "the lock is released afterwards");
}

/// Two changes of one value, one after the other: the program ends on the value the
/// file ends on (the last one saved), not on the first one.
#[test]
fn the_program_follows_the_file_when_two_changes_follow_each_other() {
    let (store, dir) = store_in("then-order");
    let file = dir.path().join("coordinator.toml");
    let cell = Mutex::new(Some(store));
    let writer = Mutex::new(());
    let mut program = 0;
    for seconds in [10, 20] {
        change_then(
            &cell,
            &writer,
            |live| {
                let mut next = live.clone();
                next.whole_image_seconds = seconds;
                Ok(next)
            },
            |saved| program = saved.whole_image_seconds,
        )
        .expect("saved");
    }
    assert_eq!(program, 20);
    assert_eq!(
        CoordinatorSettings::load(&file)
            .settings
            .whole_image_seconds,
        20
    );
}

/// A refused change and a change that cannot be saved do not reach the program.
#[test]
fn a_change_that_is_not_saved_does_not_reach_the_program() {
    let (store, dir) = store_in("then-refused");
    // A folder where the file should be: the save cannot succeed.
    std::fs::create_dir_all(dir.path().join("coordinator.toml")).expect("blocker");
    let cell = Mutex::new(Some(store));
    let writer = Mutex::new(());
    let mut reached = false;
    let refused = change_then(&cell, &writer, |_| Err("no".to_owned()), |_| reached = true);
    assert!(refused.is_err());
    let failed = change_then(
        &cell,
        &writer,
        |live| {
            let mut next = live.clone();
            next.security.discovery = false;
            Ok(next)
        },
        |_| reached = true,
    );
    assert!(failed.is_err());
    assert!(!reached);
}

/// A restore is one change under the writer lock: it saves, swaps the live settings
/// and reports what changed; nothing else can write the file in between.
#[test]
fn a_restore_saves_and_swaps_under_the_writer_lock() {
    let (store, dir) = store_in("replace");
    let file = dir.path().join("coordinator.toml");
    let cell = Mutex::new(Some(store));
    let writer = Mutex::new(());
    let restored = CoordinatorSettings {
        name: "Restored".to_owned(),
        job_retention_days: 30,
        ..CoordinatorSettings::default()
    };
    let mut locked = false;
    let made = replace_in(&cell, &writer, restored.clone(), |_| {
        locked = writer.try_lock().is_err();
    })
    .expect("replaced")
    .expect("something changed");
    assert!(locked, "the restore runs under the writer lock");
    assert_eq!(made.0, restored);
    assert_eq!(made.1, "general, storage");
    assert_eq!(
        crate::blocks::lock::lock(&cell)
            .as_ref()
            .expect("store")
            .settings,
        restored
    );
    assert_eq!(CoordinatorSettings::load(&file).settings, restored);
    // Restoring what is live is no change.
    assert!(
        replace_in(&cell, &writer, restored, |_| {})
            .expect("replaced")
            .is_none()
    );
}

/// Settings that are not valid are refused whole; the file and the live settings stay.
#[test]
fn a_restore_of_invalid_settings_changes_nothing() {
    let (store, dir) = store_in("replace-invalid");
    let file = dir.path().join("coordinator.toml");
    let cell = Mutex::new(Some(store));
    let writer = Mutex::new(());
    let invalid = CoordinatorSettings {
        port: 1,
        ..CoordinatorSettings::default()
    };
    assert!(replace_in(&cell, &writer, invalid, |_| {}).is_err());
    assert!(!file.exists());
    assert_eq!(
        crate::blocks::lock::lock(&cell)
            .as_ref()
            .expect("store")
            .settings,
        CoordinatorSettings::default()
    );
}

/// The wizard's settings are written under the writer lock and are live when the call returns,
/// the data folder an earlier choice made is kept, and a failed write or invalid settings leave
/// the live settings alone.
#[test]
fn the_wizard_settings_are_written_and_made_live_in_one_step() {
    let dir = TempDir::new("store-wizard");
    let file = dir.path().join("coordinator.toml");
    let cell = Mutex::new(None);
    let writer = Mutex::new(());
    let chosen = CoordinatorSettings {
        name: "Wizard".to_owned(),
        ..CoordinatorSettings::default()
    };
    let mut locked = false;
    create_in(&cell, &writer, file.clone(), chosen.clone(), |settings| {
        locked = writer.try_lock().is_err();
        settings.save(&file)
    })
    .expect("created");
    assert!(locked, "the write runs under the writer lock");
    let guard = crate::blocks::lock::lock(&cell);
    let store = guard.as_ref().expect("the settings are live");
    assert_eq!(store.settings, chosen);
    assert_eq!(store.path, file);
    drop(guard);
    assert_eq!(CoordinatorSettings::load(&file).settings, chosen);

    let other = CoordinatorSettings {
        name: "Other".to_owned(),
        ..CoordinatorSettings::default()
    };
    let failed = create_in(&cell, &writer, file.clone(), other, |_| {
        Err("disk full".to_owned())
    });
    assert_eq!(failed, Err("disk full".to_owned()));
    let invalid = CoordinatorSettings {
        port: 1,
        ..CoordinatorSettings::default()
    };
    let mut written = false;
    assert!(
        create_in(&cell, &writer, file, invalid, |_| {
            written = true;
            Ok(())
        })
        .is_err()
    );
    assert!(
        !written,
        "nothing is written for settings that are not valid"
    );
    assert_eq!(
        crate::blocks::lock::lock(&cell)
            .as_ref()
            .expect("store")
            .settings,
        chosen
    );
}

/// Two exclusive guards of the process-wide store cannot overlap: the second waits until the
/// first is dropped. Fails when `init_for_test` or `empty_for_test` stops taking the test lock
/// exclusively (the second guard then arrives while the first is held and the order below is
/// not kept). The order is shown by a channel, not by time. `absent_for_test` guards share the
/// lock with each other but not with an exclusive one (see the next test).
#[test]
fn two_store_guards_for_tests_never_overlap() {
    use crate::blocks::thread_start::spawn_named;
    use std::sync::mpsc;

    let first = empty_for_test();
    let order = Arc::new(Mutex::new(Vec::<&'static str>::new()));
    let (about_to_claim_tx, about_to_claim_rx) = mpsc::channel::<()>();
    let second_order = Arc::clone(&order);
    let second = spawn_named("store-guard-second", move || {
        about_to_claim_tx.send(()).expect("the main thread listens");
        let guard = empty_for_test();
        crate::blocks::lock::lock(&second_order).push("second claimed");
        drop(guard);
    })
    .expect("the second thread starts");

    about_to_claim_rx
        .recv()
        .expect("the second thread is on its way to the lock");
    crate::blocks::lock::lock(&order).push("first released");
    drop(first);
    second.join().expect("the second thread ends");

    assert_eq!(
        *crate::blocks::lock::lock(&order),
        ["first released", "second claimed"]
    );
}

/// Shared "no store" guards coexist, and an exclusive guard waits for all of them. Both
/// halves are shown without time: the second shared guard is taken while the first is held
/// (it would block forever on a mutex), and the exclusive claimant signals before it blocks,
/// then runs only after both are dropped.
#[test]
fn absent_guards_share_the_store_and_an_exclusive_guard_waits_for_them() {
    use crate::blocks::thread_start::spawn_named;
    use std::sync::mpsc;

    let first = absent_for_test();
    let second = absent_for_test();
    let order = Arc::new(Mutex::new(Vec::<&'static str>::new()));
    let (about_to_claim_tx, about_to_claim_rx) = mpsc::channel::<()>();
    let claimant_order = Arc::clone(&order);
    let claimant = spawn_named("store-guard-exclusive", move || {
        about_to_claim_tx.send(()).expect("the main thread listens");
        let guard = empty_for_test();
        crate::blocks::lock::lock(&claimant_order).push("exclusive claimed");
        drop(guard);
    })
    .expect("the claimant thread starts");

    about_to_claim_rx
        .recv()
        .expect("the claimant is on its way");
    crate::blocks::lock::lock(&order).push("shared released");
    drop(first);
    drop(second);
    claimant.join().expect("the claimant ends");

    assert_eq!(
        *crate::blocks::lock::lock(&order),
        ["shared released", "exclusive claimed"]
    );
}

/// A guard that was dropped by a panicking test does not lock the store for the others: the
/// next claim recovers from the poisoned lock, and the store is empty again.
#[test]
fn a_store_guard_dropped_by_a_panic_does_not_block_the_next_test() {
    use crate::blocks::thread_start::spawn_named;

    let panicking = spawn_named("store-guard-panics", || {
        let dir = TempDir::new("store-guard-panic");
        let _store = init_for_test(dir.join("coordinator.toml"));
        panic!("a test body fails while it holds the store");
    })
    .expect("the thread starts");
    assert!(panicking.join().is_err(), "the body did panic");

    let _next = empty_for_test();
    assert!(
        settings_file().is_none(),
        "the panicked test's store is gone"
    );
}
