//! Single-instance claims, activation and the holder protocol.

use super::*;
use crate::{blocks::thread_start::spawn_named, test_support::TempDir};
use std::{
    sync::atomic::{AtomicUsize, Ordering},
    time::Instant,
};

const TOKEN: &str = "00112233445566778899aabbccddeeff";

/// An accept error on the single-instance port backs off, is logged once per kind (led by the
/// listener's name) and does not end the loop: the next good connection is served. Fails when
/// the loop is a bare `incoming()` again.
#[test]
fn the_instance_loop_backs_off_logs_once_per_kind_and_keeps_serving() {
    let stopped = std::sync::atomic::AtomicBool::new(false);
    crate::blocks::accept_loop::test_double::assert_loop_backs_off_logs_once_per_kind_and_keeps_serving(
        "single-instance listener",
        &|| stopped.store(true, Ordering::SeqCst),
        |source, timing, env, serve| {
            run_instance_loop(
                source,
                &|| stopped.load(Ordering::SeqCst),
                timing,
                env,
                serve,
            );
        },
    );
}

/// A listener that answers its first connection with `reply` and then goes away. Returns
/// the port.
fn fake_holder(reply: String) -> u16 {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind");
    let port = listener.local_addr().expect("addr").port();
    spawn_named("fake-instance-holder", move || {
        if let Ok((stream, _)) = listener.accept() {
            let mut line = String::new();
            let _ = BufReader::new(&stream).read_line(&mut line);
            let _ = (&stream).write_all(reply.as_bytes());
        }
    })
    .expect("thread");
    port
}

/// Takes the lock of `dir` the way another process would.
fn hold_lock(dir: &Path) -> File {
    let (file, _) = open_lock(dir).expect("lock file");
    file.try_lock().expect("the lock is free");
    file
}

#[test]
fn requests_parse_only_for_their_own_token() {
    assert_eq!(
        parse_request(&request_line(Request::Activate, TOKEN), TOKEN),
        Some(Request::Activate)
    );
    assert_eq!(
        parse_request(&request_line(Request::Present, TOKEN), TOKEN),
        Some(Request::Present)
    );
    assert_eq!(
        parse_request("PLEOCHROMA-ACTIVATE 0000000000000001\n", TOKEN),
        None
    );
    assert_eq!(parse_request("GET / HTTP/1.1\n", TOKEN), None);
    assert_eq!(parse_request("PLEOCHROMA-ACTIVATE\n", TOKEN), None);
    assert_eq!(
        parse_request(&format!("PLEOCHROMA-ACTIVATE {TOKEN} x\n"), TOKEN),
        None
    );
    assert_eq!(parse_request("", TOKEN), None);
}

#[test]
fn the_info_file_round_trips_and_refuses_anything_else() {
    assert_eq!(
        parse_info(&info_text(49_200, TOKEN)),
        Some((49_200, TOKEN.to_owned()))
    );
    assert_eq!(parse_info(""), None);
    assert_eq!(parse_info("0\n"), None);
    assert_eq!(parse_info(&format!("0\n{TOKEN}\n")), None);
    assert_eq!(parse_info("49200\nshort\n"), None);
    assert_eq!(parse_info(&format!("49200\n{TOKEN}\nextra\n")), None);
    assert_eq!(parse_info(&format!("99999\n{TOKEN}\n")), None);
}

#[test]
fn tokens_are_long_hex_and_differ() {
    let a = new_token().expect("random source");
    let b = new_token().expect("random source");
    assert_eq!(a.len(), 32);
    assert!(a.bytes().all(|byte| byte.is_ascii_hexdigit()));
    assert_ne!(a, b);
}

/// A clock the fake sleep moves forward.
struct StepClock {
    start: Instant,
    slept: std::cell::Cell<Duration>,
}

impl Clock for StepClock {
    fn now(&self) -> Instant {
        self.start + self.slept.get()
    }
}

fn step_clock() -> StepClock {
    StepClock {
        start: Instant::now(),
        slept: std::cell::Cell::new(Duration::ZERO),
    }
}

#[test]
fn a_start_waits_for_the_info_file_of_a_holder_that_is_still_publishing() {
    let clock = step_clock();
    let reads = std::cell::Cell::new(0_u32);
    let found = wait_for_holder(
        &clock,
        &|pause| clock.slept.set(clock.slept.get() + pause),
        RACE_WAIT,
        &|| {
            reads.set(reads.get() + 1);
            (reads.get() >= 3).then(|| (49_200, TOKEN.to_owned()))
        },
        &|port, token| (port == 49_200 && token == TOKEN).then_some(Holder::Running),
    );
    assert_eq!(found, Some(Holder::Running));
    assert_eq!(reads.get(), 3);
    assert_eq!(clock.slept.get(), POLL * 2);
}

#[test]
fn a_start_gives_up_when_the_info_file_never_appears_within_the_wait() {
    let clock = step_clock();
    let found = wait_for_holder(
        &clock,
        &|pause| clock.slept.set(clock.slept.get() + pause),
        RACE_WAIT,
        &|| None,
        &|_, _| Some(Holder::Running),
    );
    assert_eq!(found, None);
    assert!(clock.slept.get() >= RACE_WAIT);
}

#[test]
fn a_second_claim_finds_the_first_and_activates_it() {
    let folder = TempDir::new("instance-activate");
    let Claim::First(guard) = claim(folder.path(), true) else {
        panic!("the first claim on an empty folder is the instance");
    };
    let count = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&count);
    guard.listen(move || {
        seen.fetch_add(1, Ordering::SeqCst);
    });
    assert!(matches!(claim(folder.path(), true), Claim::Existing));
    assert_eq!(count.load(Ordering::SeqCst), 1);
    // An auto-start only asks: the window is not brought forward.
    assert!(matches!(claim(folder.path(), false), Claim::Existing));
    assert_eq!(count.load(Ordering::SeqCst), 1);
}

#[test]
fn the_instance_scope_is_the_folder_however_it_is_spelled() {
    let folder = TempDir::new("instance-spelling");
    let sub = folder.create_dir("sub");
    let Claim::First(guard) = claim(folder.path(), true) else {
        panic!("the first claim on an empty folder is the instance");
    };
    guard.listen(|| {});
    let with_dots = sub.join("..");
    let trailing = PathBuf::from(format!(
        "{}{}",
        folder.path().display(),
        std::path::MAIN_SEPARATOR
    ));
    assert!(matches!(claim(&with_dots, false), Claim::Existing));
    assert!(matches!(claim(&trailing, false), Claim::Existing));
}

/// Being the instance is holding an exclusive lock on a file in the data folder, which
/// the system frees when its holder ends; the files are the owner's alone. Fails when the check
/// moves to a name or a port.
#[test]
fn the_instance_is_a_lock_on_a_file_of_the_data_folder_that_dies_with_its_holder() {
    let folder = TempDir::new("instance-lock-file");
    let first = claim(folder.path(), true);
    assert!(matches!(first, Claim::First(_)));
    let probe = OpenOptions::new()
        .write(true)
        .open(folder.join(LOCK_FILE))
        .expect("the lock file is in the data folder");
    assert!(matches!(probe.try_lock(), Err(TryLockError::WouldBlock)));
    #[cfg(unix)]
    for name in [LOCK_FILE, INFO_FILE] {
        use std::os::unix::fs::PermissionsExt;
        let meta = fs::metadata(folder.join(name)).expect("metadata");
        assert_eq!(meta.permissions().mode() & 0o077, 0, "{name}");
    }
    drop(first);
    assert!(probe.try_lock().is_ok());
}

/// A link to the data folder is the same folder. Fails when the folder is no longer
/// resolved before it is locked.
#[cfg(unix)]
#[test]
fn a_link_or_another_spelling_of_the_folder_is_the_same_instance() {
    let folder = TempDir::new("instance-link");
    let real = folder.create_dir("data");
    let link = folder.join("link");
    std::os::unix::fs::symlink(&real, &link).expect("link");
    let Claim::First(guard) = claim(&real, true) else {
        panic!("the first claim on an empty folder is the instance");
    };
    guard.listen(|| {});
    assert!(matches!(claim(&link, false), Claim::Existing));
    assert!(matches!(claim(&real.join("."), false), Claim::Existing));
}

#[test]
fn different_folders_are_different_instances() {
    let a = TempDir::new("instance-a");
    let b = TempDir::new("instance-b");
    let first = claim(a.path(), true);
    let second = claim(b.path(), true);
    assert!(matches!(first, Claim::First(_)));
    assert!(matches!(second, Claim::First(_)));
}

#[test]
fn the_lock_is_free_again_when_the_holder_ends() {
    let folder = TempDir::new("instance-release");
    let first = claim(folder.path(), true);
    assert!(matches!(first, Claim::First(_)));
    drop(first);
    assert!(matches!(claim(folder.path(), true), Claim::First(_)));
}

#[test]
fn a_stranger_on_a_port_cannot_stand_in_for_the_holder() {
    // A foreign program answers like the holder with a token of its own. The lock is free,
    // so the start becomes the instance instead of leaving.
    let folder = TempDir::new("instance-stranger-free");
    let port = fake_holder(reply_line(TOKEN, 4242));
    fs::write(folder.join(INFO_FILE), info_text(port, TOKEN)).expect("write");
    assert!(matches!(claim(folder.path(), true), Claim::First(_)));
}

#[test]
fn an_answer_with_another_token_is_not_believed() {
    let folder = TempDir::new("instance-stranger-held");
    let _holder = hold_lock(folder.path());
    let port = fake_holder(reply_line("ffffffffffffffffffffffffffffffff", 4242));
    fs::write(folder.join(INFO_FILE), info_text(port, TOKEN)).expect("write");
    let found = claim_within(folder.path(), Request::Activate, Duration::from_millis(200));
    assert!(matches!(found, Claim::Unavailable));
}

#[test]
fn a_holder_that_never_answers_is_not_taken_for_a_missing_one() {
    let folder = TempDir::new("instance-silent");
    let _holder = hold_lock(folder.path());
    let found = claim_within(folder.path(), Request::Present, Duration::from_millis(150));
    assert!(matches!(found, Claim::Unavailable));
}

/// A start that finds the lock held by a process that answers no more (it is
/// quitting) waits, and becomes the instance once that process has let go. Fails when the
/// lock is not tried again after the wait.
#[test]
fn a_start_takes_over_when_the_quitting_holder_lets_go_while_it_waits() {
    let folder = TempDir::new("instance-takeover");
    let holder = hold_lock(folder.path());
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    fs::write(folder.join(INFO_FILE), info_text(port, TOKEN)).expect("write");
    let quitting = crate::blocks::thread_start::spawn_named("quitting-holder", move || {
        // Lets go of the lock first and only then closes the connection, unanswered.
        let asked = listener.accept();
        drop(holder);
        drop(listener);
        drop(asked);
    })
    .expect("the holder thread starts");

    let found = claim_within(folder.path(), Request::Activate, Duration::from_millis(300));

    assert!(
        matches!(found, Claim::First(_)),
        "the freed lock was not taken: {found:?}"
    );
    quitting.join().expect("the holder thread ends");
}

/// After Quit began, the old instance answered "running" while it
/// shut down, and a second start exited with status 0 and opened nothing. Releasing the
/// instance stops the answers and frees the lock at once.
#[test]
fn a_released_instance_frees_the_lock_and_answers_no_more() {
    let folder = TempDir::new("instance-quit");
    let Claim::First(guard) = claim(folder.path(), true) else {
        panic!("the first claim on an empty folder is the instance");
    };
    let count = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&count);
    let handle = guard.listen(move || {
        seen.fetch_add(1, Ordering::SeqCst);
    });
    assert!(matches!(claim(folder.path(), false), Claim::Existing));

    handle.release();

    // The lock is free: a start now becomes the instance, and nothing was activated.
    assert!(matches!(claim(folder.path(), true), Claim::First(_)));
    assert_eq!(count.load(Ordering::SeqCst), 0);
}

/// A listener thread the system refuses leaves no lock behind that nobody answers for: the
/// lock is free at once, the next start becomes the instance (it is not told "Unavailable"
/// after a wait), and releasing the handle of the refused listener returns.
#[test]
fn a_refused_listener_thread_frees_the_lock_for_the_next_start() {
    use crate::blocks::thread_start::RefusingThreads;
    let folder = TempDir::new("instance-refused");
    let Claim::First(guard) = claim(folder.path(), true) else {
        panic!("the first claim on an empty folder is the instance");
    };
    let count = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&count);
    let handle = guard.listen_with(&RefusingThreads::always(), move || {
        seen.fetch_add(1, Ordering::SeqCst);
    });
    let next = claim_within(folder.path(), Request::Activate, Duration::ZERO);
    assert!(
        matches!(next, Claim::First(_)),
        "the lock of the refused listener is free: {next:?}"
    );
    drop(next);
    handle.release();
    assert_eq!(count.load(Ordering::SeqCst), 0, "nothing was activated");
}

#[test]
fn a_request_without_the_token_does_not_activate() {
    let folder = TempDir::new("instance-token");
    let Claim::First(guard) = claim(folder.path(), true) else {
        panic!("the first claim on an empty folder is the instance");
    };
    let count = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&count);
    guard.listen(move || {
        seen.fetch_add(1, Ordering::SeqCst);
    });
    let text = fs::read_to_string(folder.join(INFO_FILE)).expect("info file");
    let (port, token) = parse_info(&text).expect("well formed");
    let guessed = "00000000000000000000000000000000";
    assert_ne!(guessed, token);
    let no_grant = |_: u32| {};
    let ask = |token: &str| ping_within(port, token, Request::Activate, IO_TIMEOUT, &no_grant);
    assert_eq!(ask(guessed), None);
    assert_eq!(count.load(Ordering::SeqCst), 0);
    assert_eq!(ask(&token), Some(Holder::Running));
    assert_eq!(count.load(Ordering::SeqCst), 1);
}

#[test]
fn answers_carry_the_holder_pid_for_their_own_token_only() {
    assert_eq!(parse_reply(&reply_line(TOKEN, 4242), TOKEN), Some(4242));
    assert_eq!(parse_reply(&reply_line("1234", 4242), TOKEN), None);
    assert_eq!(
        parse_reply(&format!("PLEOCHROMA-OK {TOKEN}\n"), TOKEN),
        None
    );
    assert_eq!(
        parse_reply(&format!("PLEOCHROMA-OK {TOKEN} abc\n"), TOKEN),
        None
    );
    assert_eq!(
        parse_reply(&format!("PLEOCHROMA-OK {TOKEN} 7 x\n"), TOKEN),
        None
    );
    assert_eq!(parse_reply("", TOKEN), None);
}

#[test]
fn only_an_activation_allows_the_holder_to_take_the_foreground() {
    assert_eq!(foreground_grant(Request::Activate, 4242), Some(4242));
    assert_eq!(foreground_grant(Request::Present, 4242), None);
    assert_eq!(foreground_grant(Request::Activate, 0), None);
}

/// A covered window is raised only when the second start allowed the holder to take the
/// foreground first: the grant names the holder's process, is made once, and comes before the
/// holder brings its window forward.
#[test]
fn an_activation_allows_the_holder_before_it_raises_its_window() {
    let folder = TempDir::new("instance-foreground");
    let Claim::First(guard) = claim(folder.path(), true) else {
        panic!("the first claim on an empty folder is the instance");
    };
    let count = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&count);
    let _handle = guard.listen(move || {
        seen.fetch_add(1, Ordering::SeqCst);
    });
    let text = fs::read_to_string(folder.join(INFO_FILE)).expect("info file");
    let (port, token) = parse_info(&text).expect("well formed");
    let grants = std::cell::RefCell::new(Vec::new());
    let allow = |pid: u32| {
        grants
            .borrow_mut()
            .push((pid, count.load(Ordering::SeqCst)));
    };
    let ask = |request| ping_within(port, &token, request, IO_TIMEOUT, &allow);
    assert_eq!(ask(Request::Activate), Some(Holder::Running));
    assert_eq!(*grants.borrow(), [(std::process::id(), 0)]);
    assert_eq!(count.load(Ordering::SeqCst), 1);
    // Only asking allows nobody and raises nothing.
    assert_eq!(ask(Request::Present), Some(Holder::Running));
    assert_eq!(grants.borrow().len(), 1);
    assert_eq!(count.load(Ordering::SeqCst), 1);
}

/// A holder that announced it is closing says so to either kind of start and brings nothing
/// forward. Fails when a closing holder still answers that it runs (the second start would
/// leave and no window would be left) or raises its window.
#[test]
fn a_closing_holder_says_so_and_raises_nothing() {
    let folder = TempDir::new("instance-closing");
    let Claim::First(guard) = claim(folder.path(), true) else {
        panic!("the first claim on an empty folder is the instance");
    };
    let count = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&count);
    let handle = guard.listen(move || {
        seen.fetch_add(1, Ordering::SeqCst);
    });
    handle.announce_closing();
    for activate in [true, false] {
        let found = claim(folder.path(), activate);
        assert!(matches!(found, Claim::Closing(_)), "{found:?}");
    }
    assert_eq!(count.load(Ordering::SeqCst), 0);
    handle.release();
}

/// The wait for a closing holder ends with the instance once it lets go. Fails when the
/// waiting start gives up although the lock became free.
#[test]
fn a_start_takes_over_once_the_closing_holder_lets_go() {
    let folder = TempDir::new("instance-closing-over");
    let Claim::First(guard) = claim(folder.path(), true) else {
        panic!("the first claim on an empty folder is the instance");
    };
    let handle = guard.listen(|| {});
    handle.announce_closing();
    let found = claim(folder.path(), true);
    let holder = spawn_named("closing-holder", move || {
        std::thread::sleep(Duration::from_millis(300));
        handle.release();
    })
    .expect("the holder thread starts");

    let taken = found.after_closing(Duration::from_secs(30));

    assert!(matches!(taken, Claim::First(_)), "{taken:?}");
    holder.join().expect("the holder thread ends");
}

/// A holder that stays closing is waited for up to the bound and no longer, and the start is
/// told so. Fails when the wait has no bound, or the start takes a lock it does not have.
#[test]
fn a_holder_that_never_lets_go_ends_the_wait_at_the_bound() {
    let folder = TempDir::new("instance-closing-stuck");
    let Claim::First(guard) = claim(folder.path(), true) else {
        panic!("the first claim on an empty folder is the instance");
    };
    let handle = guard.listen(|| {});
    handle.announce_closing();
    let limit = Duration::from_millis(300);
    let began = Instant::now();

    let taken = claim(folder.path(), true).after_closing(limit);

    assert!(matches!(taken, Claim::StillClosing), "{taken:?}");
    assert!(began.elapsed() >= limit);
    handle.release();
}
