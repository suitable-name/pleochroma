//! Run callback regressions in a native child process so a retained turn cannot hang libtest.

use std::{
    io::{BufRead, BufReader, Write},
    process::{Child, Command, ExitStatus, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

const MODE: &str = "PLEOCHROMA_INTERNAL_CALLBACK_PROBE";
const MARKER: &str = "PLEOCHROMA_CALLBACK_PROGRESS ";
const POLL: Duration = Duration::from_millis(10);
/// How long a killed child may take to end: its graphics driver first waits for the work the card
/// still holds, and other tests may keep the card busy. It only ends a hang.
const KILLED: Duration = Duration::from_secs(60);

pub fn mode() -> Option<String> {
    std::env::var(MODE).ok()
}

/// A deliberate panic inside a supervised child with a short window made the child
/// symbolise a full backtrace when the owner's runs set `RUST_BACKTRACE`, which outlasted the
/// 2 s window and failed the test. A child calls this before the deliberate panic: the panic whose
/// message is exactly `message` prints nothing, every other panic goes to the previous hook, so a
/// real failure still shows its backtrace. The hook is process-wide, which is fine in a child that
/// exists only for one probe.
#[cfg(feature = "gpu")]
pub fn silence_panic(message: &'static str) {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let payload = info.payload();
        let text = payload
            .downcast_ref::<&str>()
            .copied()
            .or_else(|| payload.downcast_ref::<String>().map(String::as_str));
        if text != Some(message) {
            previous(info);
        }
    }));
}

pub fn report(event: &str) {
    println!("{MARKER}{event}");
    std::io::stdout().flush().expect("flush probe progress");
}

#[derive(Debug)]
pub struct Observation {
    pub status: ExitStatus,
    pub timed_out: bool,
    pub events: Vec<String>,
}

struct ChildGuard(Child);

impl ChildGuard {
    fn kill_and_reap(&mut self) -> ExitStatus {
        if let Some(status) = self.0.try_wait().expect("poll child") {
            return status;
        }
        self.0.kill().expect("kill callback probe");
        let deadline = Instant::now() + KILLED;
        loop {
            if let Some(status) = self.0.try_wait().expect("poll killed child") {
                return status;
            }
            assert!(
                Instant::now() < deadline,
                "killed callback probe did not exit"
            );
            thread::sleep(POLL);
        }
    }
}

impl Drop for ChildGuard {
    fn drop(&mut self) {
        if matches!(self.0.try_wait(), Ok(None)) && self.0.kill().is_ok() {
            let deadline = Instant::now() + KILLED;
            while Instant::now() < deadline && matches!(self.0.try_wait(), Ok(None)) {
                thread::sleep(POLL);
            }
        }
    }
}

pub fn supervise(test: &str, mode: &str, startup: Duration, progress: Duration) -> Observation {
    let (_, test) = test.split_once("::").expect("crate-qualified probe name");
    let mut child = ChildGuard(
        Command::new(std::env::current_exe().expect("test executable"))
            .args([
                "--exact",
                test,
                "--ignored",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(MODE, mode)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
            .expect("start isolated callback probe"),
    );
    let stdout = child.0.stdout.take().expect("pipe callback stdout");
    let (send, receive) = mpsc::channel();
    let reader = thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if let Some((_, event)) = line.split_once(MARKER) {
                if send.send(event.to_owned()).is_err() {
                    break;
                }
            } else {
                eprintln!("{line}");
            }
        }
    });

    let mut events = Vec::new();
    let mut deadline = Instant::now() + startup;
    let absolute = deadline + progress * 4;
    let (status, timed_out) = loop {
        if let Some(status) = child.0.try_wait().expect("poll callback probe") {
            break (status, false);
        }
        let remaining = deadline
            .min(absolute)
            .saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break (child.kill_and_reap(), true);
        }
        match receive.recv_timeout(remaining.min(POLL)) {
            Ok(event) => {
                events.push(event);
                deadline = Instant::now() + progress;
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => thread::sleep(POLL),
            Err(mpsc::RecvTimeoutError::Timeout) => (),
        }
    };
    let reader_deadline = Instant::now() + Duration::from_secs(2);
    while !reader.is_finished() {
        assert!(
            Instant::now() < reader_deadline,
            "callback output did not close"
        );
        thread::sleep(POLL);
    }
    reader.join().expect("read callback progress");
    events.extend(receive.try_iter());
    Observation {
        status,
        timed_out,
        events,
    }
}
