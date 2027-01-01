use super::*;
use crate::{
    gui::{answer_while_locked, background::Posted},
    harness_support::{refuse_next_thread, view_workers::ViewWorkers},
};
use pleochroma_vault::db::sqlite::CustomMaterialParams;
use std::{
    cell::RefCell,
    rc::Rc,
    sync::mpsc,
    thread,
    time::Duration,
};

/// Long enough for a loaded machine, short enough that a hang fails the test.
const WAIT: Duration = Duration::from_secs(10);

/// The answers that landed, in the order they landed.
type Log<T> = Rc<RefCell<Vec<Result<T, Lost>>>>;

fn memory() -> Arc<Mutex<Database>> {
    Arc::new(Mutex::new(
        Database::new(Some(":memory:")).expect("an in-memory library"),
    ))
}

fn desk() -> Desk {
    Desk {
        vault: Some(Vault::for_test(memory(), None)),
        ..Desk::default()
    }
}

fn reply<T: Send + 'static>(posted: &Posted, log: &Log<T>) -> Reply<T> {
    let log = Rc::clone(log);
    Reply::expect_with(posted.poster(), move |answer| log.borrow_mut().push(answer))
}

/// Waits for `count` replies, delivers them and returns what `log` got.
fn land<T>(posted: &Posted, count: usize, log: &Log<T>) -> Vec<Result<T, Lost>> {
    posted.wait_for(count);
    assert_eq!(posted.land(), count);
    log.borrow_mut().drain(..).collect()
}

fn store_material(db: &Database) {
    db.save_custom_material(&CustomMaterialParams {
        name: "Stored Later",
        refractive_index: 1.6,
        dispersion: 0.014,
        birefringence: 0.0,
        absorption_rgb: [0.0; 3],
        crystal_system: None,
        optical_character: None,
        biaxial_delta_beta_alpha: None,
        per_axis_dispersion_json: None,
        specific_gravity: None,
        color_recipe_json: None,
        dispersion_model_json: None,
        absorption_bands_json: None,
        c_axis_tilt_deg: None,
        c_axis_azimuth_deg: None,
        c_axis_second_azimuth_deg: None,
        inclusion_families_json: None,
        structure_json: None,
        gem_data_json: None,
    })
    .expect("the material saves");
}

/// A library file and the shared handle on it.
fn library_file() -> (tempfile::TempDir, String, Arc<Mutex<Database>>) {
    let folder = tempfile::tempdir().expect("a folder");
    let path = folder
        .path()
        .join("library.sqlite")
        .to_str()
        .expect("a UTF-8 path")
        .to_owned();
    let db = Database::new(Some(&path)).expect("opens");
    (folder, path, Arc::new(Mutex::new(db)))
}

/// A window that opens on a thread that had one before does no work there that may wait for a
/// worker. Fails when the first look at the library's identity counts as a write.
#[test]
fn putting_the_desk_up_is_no_blocking_work() {
    let window = thread::spawn(|| {
        window_thread::mark();
        let vault = Vault::for_test(memory(), None);
        let opening = window_thread::take_blocking();
        vault.write(|_| ());
        (opening, window_thread::take_blocking())
    });
    let (opening, writing) = window.join().expect("the window thread ends");
    assert_eq!(opening, [] as [&str; 0]);
    assert_eq!(writing, ["a library write"]);
}

/// The desk is the only holder of the identity, so no open handle outlives the window.
#[test]
fn the_library_identity_goes_with_the_window() {
    let (_folder, path, db) = library_file();
    install(&db);
    let weak = Arc::downgrade(&expected_identity().expect("a file library has one"));
    let desk_held = || {
        crate::gui::window_local::held()
            .iter()
            .any(|name| name.ends_with(" DESK"))
    };
    assert!(desk_held());

    drop(db);
    crate::gui::window_local::release_all();

    assert!(weak.upgrade().is_none());
    assert!(!desk_held());
    std::fs::remove_file(&path).expect("nothing holds the library file");
}

/// A library that cannot be identified keeps its reason until a later look finds it.
#[test]
fn an_edit_names_why_the_library_cannot_be_edited() {
    crate::gui::window_local::release_all();
    let none = expected_identity().expect_err("nothing is open");
    assert_eq!(none.to_string(), "No library is open");

    install(&memory());
    let why = expected_identity()
        .expect_err("a temporary library")
        .to_string();
    assert!(
        why.contains(
            "The library is a temporary one that is not stored in a file, so it cannot be edited"
        ),
        "{why}"
    );

    let vault = Vault::for_test(memory(), None);
    let clone = vault.clone();
    let before = vault.held();
    vault.identify_again();
    assert_eq!(vault.held(), before);

    let (_folder, _path, file) = library_file();
    let file = file.lock().unwrap_or_else(PoisonError::into_inner);
    vault.identify_from(&file);
    let expected = Ok(VaultWriter::bind(&file).expect("binds").identity());
    drop(file);
    assert_eq!(vault.held(), expected);
    assert_eq!(clone.held(), expected);
    crate::gui::window_local::release_all();
}

/// The second look is made only when nothing is held, and then it does not wait.
#[test]
fn a_held_identity_is_never_replaced() {
    let (_folder_a, path_a, a) = library_file();
    let (_folder_b, _path_b, b) = library_file();
    let of = |db: &Database| VaultWriter::bind(db).expect("binds").identity();
    let vault = Vault::for_test(Arc::clone(&a), Some(path_a));

    vault.identify_from(&b.lock().unwrap_or_else(PoisonError::into_inner));
    let guard = a.lock().unwrap_or_else(PoisonError::into_inner);
    vault.identify_again();

    let held = vault.held().expect("an identity");
    assert_eq!(held, of(&guard));
    drop(guard);
    assert_ne!(held, of(&b.lock().unwrap_or_else(PoisonError::into_inner)));
}

/// Pins: a read has a connection of its own; a write waits and survives a poisoned lock.
#[test]
fn reads_do_not_wait_for_a_held_library() {
    let (_folder, path, db) = library_file();
    store_material(&db.lock().unwrap_or_else(PoisonError::into_inner));
    let vault = Vault::for_test(Arc::clone(&db), Some(path));
    let stored = |db: &Database| {
        db.get_custom_material("Stored Later")
            .expect("reads")
            .is_some()
    };
    assert_eq!(answer_while_locked(&db, || vault.read(stored)), Some(true));

    let shared = memory();
    store_material(&shared.lock().unwrap_or_else(PoisonError::into_inner));
    let vault = Vault::for_test(Arc::clone(&shared), None);
    assert!(vault.read(stored));

    let poisoner = Arc::clone(&shared);
    let outcome = thread::spawn(move || {
        let _guard = poisoner.lock().expect("the first lock");
        panic!("poison the library lock");
    })
    .join();
    assert!(outcome.is_err());
    assert!(vault.write(|db| db.materials_revision().is_ok()));
}

/// Pins: the order of the writes.
fn writes_keep_their_order(desk: &Desk) {
    let posted = Posted::default();
    let log: Log<()> = Log::default();
    let order = Arc::new(Mutex::new(Vec::new()));
    let (open, gate) = mpsc::channel::<()>();
    desk.write(
        move |_| {
            let _ = gate.recv_timeout(WAIT);
        },
        reply(&posted, &log),
    );
    for number in 1..=3 {
        let order = Arc::clone(&order);
        desk.write(
            move |_| {
                order
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(number);
            },
            reply(&posted, &log),
        );
    }
    open.send(()).expect("the gate waits");
    assert_eq!(land(&posted, 4, &log).len(), 4);
    assert_eq!(
        *order.lock().unwrap_or_else(PoisonError::into_inner),
        [1, 2, 3]
    );
}

/// Pins: a read that is not wanted any more is skipped, the newest one runs.
fn a_stale_read_is_skipped(desk: &Desk) {
    let posted = Posted::default();
    let log: Log<Option<u8>> = Log::default();
    let (open, gate) = mpsc::channel::<()>();
    desk.read(
        Asked::always(),
        move |_| {
            let _ = gate.recv_timeout(WAIT);
            0
        },
        reply(&posted, &log),
    );
    let question = crate::gui::background::Question::default();
    let (ran, runs) = mpsc::channel();
    let first = question.ask();
    let sink = ran.clone();
    desk.read(
        first,
        move |_| {
            let _ = sink.send("a");
            1
        },
        reply(&posted, &log),
    );
    let second = question.ask();
    desk.read(
        second,
        move |_| {
            let _ = ran.send("b");
            2
        },
        reply(&posted, &log),
    );
    open.send(()).expect("the gate waits");
    assert_eq!(
        land(&posted, 3, &log),
        [Ok(Some(0)), Ok(None), Ok(Some(2))]
    );
    assert_eq!(runs.try_iter().collect::<Vec<_>>(), ["b"]);
}

/// Pins: a panic is the answer of its own write; without a library every job is answered.
fn a_panic_and_a_missing_library_are_answered(desk: &Desk) {
    let posted = Posted::default();
    let log: Log<u8> = Log::default();
    desk.write(|_| panic!("the write breaks"), reply(&posted, &log));
    desk.write(|_| 5, reply(&posted, &log));
    assert_eq!(land(&posted, 2, &log), [Err(Lost::Panicked), Ok(5)]);

    let none = Desk::default();
    none.write(|_| 1, reply(&posted, &log));
    assert_eq!(land(&posted, 1, &log), [Err(Lost::Closed)]);
    let reads: Log<Option<u8>> = Log::default();
    none.read(Asked::always(), |_| 1, reply(&posted, &reads));
    assert_eq!(land(&posted, 1, &reads), [Err(Lost::Closed)]);
}

/// Pins: which answers of a read reach the one who asked.
fn only_a_wanted_answer_is_passed_on() {
    let question = crate::gui::background::Question::default();
    let asked = question.ask();
    assert_eq!(wanted_answer(&asked, Ok(Some(1))), Some(Ok(1)));
    assert_eq!(wanted_answer::<u8>(&asked, Ok(None)), None);
    assert_eq!(
        wanted_answer::<u8>(&asked, Err(Lost::Closed)),
        Some(Err(Lost::Closed))
    );
    question.withdraw();
    assert_eq!(wanted_answer(&asked, Ok(Some(1))), None);
    assert_eq!(wanted_answer::<u8>(&asked, Ok(None)), None);
    assert_eq!(wanted_answer::<u8>(&asked, Err(Lost::Closed)), None);
}

/// Pins: the order of writes, the skipped read, the panic and the missing library.
#[test]
fn writes_run_in_order_and_a_stale_read_is_skipped() {
    let desk = desk();
    writes_keep_their_order(&desk);
    a_stale_read_is_skipped(&desk);
    a_panic_and_a_missing_library_are_answered(&desk);
    only_a_wanted_answer_is_passed_on();
}

/// Pins: a refused thread reaches the caller, and the desk goes on with the next job.
#[test]
fn a_refused_desk_thread_answers_and_the_next_job_runs() {
    let desk = desk();
    let posted = Posted::default();
    let refused = || Lost::NotStarted("refused by the UI harness".to_owned());

    let reads: Log<Option<u8>> = Log::default();
    let fault = refuse_next_thread("vault-read");
    desk.read(Asked::always(), |_| 1, reply(&posted, &reads));
    assert!(fault.reached());
    assert_eq!(land(&posted, 1, &reads), [Err(refused())]);
    desk.read(Asked::always(), |_| 1, reply(&posted, &reads));
    assert_eq!(land(&posted, 1, &reads), [Ok(Some(1))]);

    let writes: Log<u8> = Log::default();
    let fault = refuse_next_thread("vault-write");
    desk.write(|_| 1, reply(&posted, &writes));
    assert!(fault.reached());
    assert_eq!(land(&posted, 1, &writes), [Err(refused())]);
    desk.write(|_| 1, reply(&posted, &writes));
    assert_eq!(land(&posted, 1, &writes), [Ok(1)]);
}

#[test]
fn closing_the_desk_joins_its_running_read_and_write_and_closes_queued_jobs() {
    let owner = ViewWorkers::begin();
    let (_folder, path, db) = library_file();
    let desk = Desk {
        vault: Some(Vault::for_test(Arc::clone(&db), Some(path))),
        ..Desk::default()
    };
    let read_posted = Posted::default();
    let write_posted = Posted::default();
    let reads: Log<Option<bool>> = Log::default();
    let writes: Log<()> = Log::default();
    let (reading, wait_for_read) = mpsc::channel();
    let (writing, wait_for_write) = mpsc::channel();
    let (release_read, read_gate) = mpsc::channel();
    let (release_write, write_gate) = mpsc::channel();

    desk.read(
        Asked::always(),
        move |vault| {
            reading.send(()).expect("the owner observes the read");
            read_gate.recv_timeout(WAIT).expect("the owner releases the read");
            vault.read(|db| db.get_custom_material("Stored Later").expect("the read succeeded").is_none())
        },
        reply(&read_posted, &reads),
    );
    desk.write(
        move |vault| {
            writing.send(()).expect("the owner observes the write");
            write_gate.recv_timeout(WAIT).expect("the owner releases the write");
            vault.write(store_material);
        },
        reply(&write_posted, &writes),
    );
    wait_for_read.recv_timeout(WAIT).expect("the read is active");
    wait_for_write.recv_timeout(WAIT).expect("the write is active");
    assert_eq!(owner.pending(), ["vault-read", "vault-write"]);
    desk.read(Asked::always(), |_| panic!("queued read ran"), reply(&read_posted, &reads));
    desk.write(|_| panic!("queued write ran"), reply(&write_posted, &writes));

    drop(desk);
    owner.end();
    assert_eq!(land(&read_posted, 1, &reads), [Err(Lost::Closed)]);
    assert_eq!(land(&write_posted, 1, &writes), [Err(Lost::Closed)]);
    assert_eq!(owner.pending(), ["vault-read", "vault-write"]);
    let next = ViewWorkers::begin();
    release_read.send(()).expect("the read is held");
    assert_eq!(land(&read_posted, 1, &reads), [Ok(Some(true))]);
    release_write.send(()).expect("the write is held");
    assert_eq!(land(&write_posted, 1, &writes), [Ok(())]);
    assert!(owner.drained_within(WAIT), "the old desk joined both of its workers");
    assert_eq!(owner.take_panicked(), [] as [&str; 0]);
    assert_eq!(next.started(), [] as [&str; 0]);
    next.end();

    let stored = db.lock().unwrap_or_else(PoisonError::into_inner)
        .get_custom_material("Stored Later").expect("the saved material reads");
    assert!(stored.is_some(), "the running write completed during close");
}

/// Pins: the revision moves when another connection stores a material, and only the shared
/// handle can tell.
#[test]
fn a_revision_is_asked_on_the_shared_handle() {
    let (_folder, path, db) = library_file();
    let vault = Vault::for_test(db, Some(path.clone()));
    let ask = || vault.write(|db| db.materials_revision().expect("a revision"));
    let before = ask();
    assert_eq!(ask(), before);
    store_material(&Database::new(Some(&path)).expect("a second connection"));
    assert_ne!(ask(), before);
}
