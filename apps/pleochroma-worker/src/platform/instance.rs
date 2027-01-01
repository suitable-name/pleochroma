//! One coordinator window per data folder.
//!
//! The first start locks the file `instance.lock` in the coordinator's data folder (an exclusive
//! `File::try_lock`). Holding the lock is being the instance, and the operating system drops it
//! when the process ends, so a crash leaves no stale lock behind. The lock belongs to the folder,
//! not to a name: the folder is made absolute and resolved (`canonicalize`) first, so
//! `--config coordinator.toml` from the folder, the same file by its full path, with a trailing
//! separator or through a link all lock the same file and are one instance.
//!
//! # Finding the holder
//!
//! The holder binds a loopback port the system picks (`127.0.0.1:0`) and writes the port and a
//! random token (32 hex digits from the system's random source) to `instance.port` in the same
//! folder, with the restricted access rights of a private key file, so only the folder's owner
//! can read it. A second start that does not get the lock reads that file and talks to that
//! port. No user name is hashed and no port is scanned: another local account can neither
//! take the place of the holder nor ask it to do anything, because it cannot read the token.
//!
//! # The talk
//!
//! One line each way, over `127.0.0.1` only, with short timeouts:
//! `PLEOCHROMA-ACTIVATE <token>` (bring the window forward) or `PLEOCHROMA-PRESENT <token>`
//! (only ask), answered by `PLEOCHROMA-OK <token> <pid>`, the holder's process id. A request
//! with another token is not answered, and an answer with another token is not believed.
//!
//! # Raising a covered window
//!
//! Windows refuses a request for the focus from a process that did not get the last input, and
//! the holder did not: the second start did. So an activation has two more lines. The second
//! start lets the holder's process take the foreground (`AllowSetForegroundWindow`, Windows
//! only) and says `PLEOCHROMA-GO <token>`; only then the holder brings its window forward and
//! answers `PLEOCHROMA-DONE <token>`. A start that never says go is not waited for longer than
//! one timeout.
//!
//! # A holder that is closing
//!
//! A holder that quits still has settings to write. It says so first
//! ([`InstanceHandle::announce_closing`]), then answers either request with
//! `PLEOCHROMA-CLOSING <token>` and brings nothing forward. It lets go of the lock after its
//! last write ([`InstanceHandle::release`]). A second start that gets this answer waits for
//! the lock, within a bound ([`Claim::after_closing`]), and reads the settings only as the
//! instance, so it never reads them before that write. A holder that dies frees the lock with
//! its process.

use std::{
    cell::Cell,
    fmt::Write as _,
    fs::{self, File, OpenOptions, TryLockError},
    io::{BufRead, BufReader, Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
    time::Duration,
};

use crate::blocks::{
    accept_loop::{AcceptEnv, AcceptTiming, Acceptor, run_accept_loop, start_connection_thread},
    atomic_write::write_private_key_atomic,
    clock::{Clock, SystemClock},
    thread_start::{SystemThreads, ThreadStarter},
    wait_until::wait_until_free,
};

/// The file whose exclusive lock is the instance.
pub const LOCK_FILE: &str = "instance.lock";

/// The file that tells a second start where the holder listens and which token to speak.
pub const INFO_FILE: &str = "instance.port";

/// How long any one step of the talk may take.
const IO_TIMEOUT: Duration = Duration::from_millis(500);

/// How long a start waits for the holder of the lock to publish its port and answer (the holder
/// writes the file right after it locks, but answers only once its window is opening).
const RACE_WAIT: Duration = Duration::from_secs(2);

/// How often a waiting start reads the file again.
const POLL: Duration = Duration::from_millis(50);

/// The longest request line read.
const MAX_LINE: u64 = 256;

/// Random bytes in a token.
const TOKEN_BYTES: usize = 16;

/// What [`claim`] found.
#[derive(Debug)]
pub enum Claim {
    /// Nothing runs yet: this process is the instance and holds the guard.
    First(InstanceGuard),
    /// Another process already runs on this folder, and has been told (or only asked).
    Existing,
    /// The process on this folder is quitting and still holds the lock: wait for it with
    /// [`Claim::after_closing`].
    Closing(ClosingHolder),
    /// The process on this folder was quitting and still held the lock after the wait.
    StillClosing,
    /// The lock could not be used (the folder cannot be written, the file system refuses file
    /// locks) or the holder never answered: the check is skipped.
    Unavailable,
}

/// The lock of the running instance. Dropping it frees the lock.
#[derive(Debug)]
pub struct InstanceGuard {
    listener: TcpListener,
    token: String,
    lock: File,
}

/// A holder that said it is closing, and the lock it still holds.
#[derive(Debug)]
pub struct ClosingHolder {
    lock: File,
    dir: PathBuf,
    request: Request,
}

impl ClosingHolder {
    /// Waits up to `limit` for the lock. Another start that got it first is the instance then
    /// and has been told (or only asked).
    fn take_over(self, limit: Duration) -> Claim {
        let Self { lock, dir, request } = self;
        let another = Cell::new(false);
        let over = wait_until_free(&SystemClock, &std::thread::sleep, limit, &|| {
            if lock.try_lock().is_ok() {
                return true;
            }
            let runs = ask_once(&dir.join(INFO_FILE), request, IO_TIMEOUT) == Some(Holder::Running);
            another.set(runs);
            runs
        });
        if another.get() {
            Claim::Existing
        } else if over {
            become_instance(&dir, lock)
        } else {
            Claim::StillClosing
        }
    }
}

impl Claim {
    /// Waits out a holder that is closing, for at most `limit`: [`Claim::First`] once it has
    /// let go (or died), [`Claim::StillClosing`] when it has not. Every other claim is
    /// returned as it is.
    #[must_use]
    pub fn after_closing(self, limit: Duration) -> Self {
        match self {
            Self::Closing(holder) => holder.take_over(limit),
            other => other,
        }
    }
}

/// What a holder said about itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Holder {
    /// It runs.
    Running,
    /// It is quitting.
    Closing,
}

/// What a second start asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Request {
    /// Bring the window forward.
    Activate,
    /// Only report that an instance runs.
    Present,
}

/// The line a second start sends.
fn request_line(request: Request, token: &str) -> String {
    let word = match request {
        Request::Activate => "ACTIVATE",
        Request::Present => "PRESENT",
    };
    format!("PLEOCHROMA-{word} {token}\n")
}

/// What a request line asks for, or `None` when it is not one for this token.
fn parse_request(line: &str, token: &str) -> Option<Request> {
    let mut words = line.split_whitespace();
    let request = match words.next()? {
        "PLEOCHROMA-ACTIVATE" => Request::Activate,
        "PLEOCHROMA-PRESENT" => Request::Present,
        _ => return None,
    };
    (words.next() == Some(token) && words.next().is_none()).then_some(request)
}

/// The answer to a request with this token, from the holder with the process id `pid`.
fn reply_line(token: &str, pid: u32) -> String {
    format!("PLEOCHROMA-OK {token} {pid}\n")
}

/// The answer of a holder with this token that is quitting.
fn closing_line(token: &str) -> String {
    format!("PLEOCHROMA-CLOSING {token}\n")
}

/// The holder's process id in an answer for `token`, or `None` when the line is not one.
fn parse_reply(line: &str, token: &str) -> Option<u32> {
    let mut words = line.split_whitespace();
    if words.next()? != "PLEOCHROMA-OK" || words.next()? != token {
        return None;
    }
    let pid = words.next()?.parse().ok()?;
    words.next().is_none().then_some(pid)
}

/// The line with which a second start says it has allowed the holder to take the foreground.
fn go_line(token: &str) -> String {
    format!("PLEOCHROMA-GO {token}\n")
}

/// The line with which the holder says its window was brought forward.
fn done_line(token: &str) -> String {
    format!("PLEOCHROMA-DONE {token}\n")
}

/// The process a second start lets take the foreground: the holder's, for an activation only.
fn foreground_grant(request: Request, holder_pid: u32) -> Option<u32> {
    (request == Request::Activate && holder_pid != 0).then_some(holder_pid)
}

/// Lets the process `pid` take the foreground. Only a process that got the last input may, and
/// a second start has: the user just started it.
#[cfg(windows)]
fn allow_foreground(pid: u32) {
    use windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;
    // SAFETY: a plain process id in, a flag out; no pointers.
    if unsafe { AllowSetForegroundWindow(pid) } == 0 {
        // The holder may still bring its window forward; it only may not take the foreground.
        tracing::debug!(
            "the running instance (process {pid}) was not allowed to take the foreground: {}",
            std::io::Error::last_os_error()
        );
    }
}

/// Other systems raise a window without a grant from the process that was started last.
#[cfg(not(windows))]
const fn allow_foreground(_pid: u32) {}

/// The text of the info file: the port, then the token, one per line.
fn info_text(port: u16, token: &str) -> String {
    format!("{port}\n{token}\n")
}

/// The port and token of an info file, or `None` for anything else (a half-written or foreign
/// file).
fn parse_info(text: &str) -> Option<(u16, String)> {
    let mut lines = text.lines();
    let port = lines
        .next()?
        .trim()
        .parse::<u16>()
        .ok()
        .filter(|port| *port != 0)?;
    let token = lines.next()?.trim();
    let well_formed =
        token.len() == TOKEN_BYTES * 2 && token.bytes().all(|b| b.is_ascii_hexdigit());
    (well_formed && lines.next().is_none()).then(|| (port, token.to_owned()))
}

/// A fresh token from the system's random source, or `None` when it fails.
fn new_token() -> Option<String> {
    let mut bytes = [0_u8; TOKEN_BYTES];
    ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut bytes).ok()?;
    Some(bytes.iter().fold(String::new(), |mut hex, byte| {
        let _ = write!(hex, "{byte:02x}");
        hex
    }))
}

/// Asks the instance on `port`. `None` unless it answered with `token`.
///
/// For an activation the holder's process is allowed to take the foreground (`allow`, given its
/// process id) before the holder is told to go on and bring its window forward.
fn ping_within(
    port: u16,
    token: &str,
    request: Request,
    wait: Duration,
    allow: &dyn Fn(u32),
) -> Option<Holder> {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let mut stream = TcpStream::connect_timeout(&addr, wait).ok()?;
    let _ = stream.set_read_timeout(Some(wait));
    let _ = stream.set_write_timeout(Some(wait));
    if stream
        .write_all(request_line(request, token).as_bytes())
        .is_err()
    {
        return None;
    }
    let mut answer = String::new();
    BufReader::new((&stream).take(MAX_LINE))
        .read_line(&mut answer)
        .ok()?;
    if answer == closing_line(token) {
        return Some(Holder::Closing);
    }
    let pid = parse_reply(&answer, token)?;
    if request == Request::Activate {
        if let Some(holder) = foreground_grant(request, pid) {
            allow(holder);
        }
        // The holder brings its window forward after this line, and says so.
        if stream.write_all(go_line(token).as_bytes()).is_ok() {
            let mut done = String::new();
            let _ = BufReader::new((&stream).take(MAX_LINE)).read_line(&mut done);
        }
    }
    Some(Holder::Running)
}

/// Creates the data folder if needed and opens (creating it) the lock file inside the resolved
/// folder. Returns the file and the resolved folder.
fn open_lock(scope: &Path) -> std::io::Result<(File, PathBuf)> {
    fs::create_dir_all(scope)?;
    let dir = fs::canonicalize(scope)?;
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options.open(dir.join(LOCK_FILE))?;
    Ok((file, dir))
}

/// Finds a running instance on this data folder, or becomes it.
///
/// `scope` is the coordinator's data folder. With `activate` a running instance is told to
/// bring its window forward; without it (an auto-start) it is only asked, so a login never
/// pops a window up.
#[must_use]
pub fn claim(scope: &Path, activate: bool) -> Claim {
    let request = if activate {
        Request::Activate
    } else {
        Request::Present
    };
    claim_within(scope, request, RACE_WAIT)
}

/// [`claim`] with the time a start waits for the holder as a parameter.
fn claim_within(scope: &Path, request: Request, wait: Duration) -> Claim {
    let (lock, dir) = match open_lock(scope) {
        Ok(opened) => opened,
        Err(e) => {
            tracing::warn!(
                "single-instance check skipped, the lock file in {} cannot be opened: {e}",
                scope.display()
            );
            return Claim::Unavailable;
        }
    };
    match lock.try_lock() {
        Ok(()) => become_instance(&dir, lock),
        Err(TryLockError::WouldBlock) => match ask_holder(&dir.join(INFO_FILE), request, wait) {
            Some(Holder::Running) => Claim::Existing,
            Some(Holder::Closing) => Claim::Closing(ClosingHolder { lock, dir, request }),
            // The holder never answered: it may have been quitting and has let go meanwhile.
            None if lock.try_lock().is_ok() => become_instance(&dir, lock),
            None => Claim::Unavailable,
        },
        Err(TryLockError::Error(e)) => {
            tracing::warn!("single-instance check skipped, the lock cannot be taken: {e}");
            Claim::Unavailable
        }
    }
}

/// Publishes the port and token of the process that just got the lock.
fn become_instance(dir: &Path, lock: File) -> Claim {
    let info = dir.join(INFO_FILE);
    let published = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .map_err(|e| format!("no loopback port: {e}"))
        .and_then(|listener| {
            let port = listener
                .local_addr()
                .map_err(|e| format!("no loopback port: {e}"))?
                .port();
            let token = new_token().ok_or("no random token")?;
            // A file of an earlier holder that crashed must not be read as this one's.
            let _ = fs::remove_file(&info);
            write_private_key_atomic(&info, &info_text(port, &token))?;
            Ok((listener, token))
        });
    match published {
        Ok((listener, token)) => Claim::First(InstanceGuard {
            listener,
            token,
            lock,
        }),
        Err(e) => {
            tracing::warn!("single-instance check skipped: {e}");
            Claim::Unavailable
        }
    }
}

/// The port and token the holder published in `info`.
fn read_info(info: &Path) -> Option<(u16, String)> {
    fs::read_to_string(info)
        .ok()
        .and_then(|text| parse_info(&text))
}

/// One question to the holder that `info` names.
fn ask_once(info: &Path, request: Request, wait: Duration) -> Option<Holder> {
    let (port, token) = read_info(info)?;
    ping_within(port, &token, request, wait, &allow_foreground)
}

/// Talks to the holder of the lock, reading its info file until `wait` has passed.
fn ask_holder(info: &Path, request: Request, wait: Duration) -> Option<Holder> {
    wait_for_holder(
        &SystemClock,
        &std::thread::sleep,
        wait,
        &|| read_info(info),
        &|port, token| ping_within(port, token, request, wait, &allow_foreground),
    )
}

/// The wait of [`ask_holder`] with its outside world as parameters: the `clock`, the `sleep`
/// between two reads, the `read` of the info file and the `ping` of the published port.
fn wait_for_holder(
    clock: &dyn Clock,
    sleep: &dyn Fn(Duration),
    wait: Duration,
    read: &dyn Fn() -> Option<(u16, String)>,
    ping: &dyn Fn(u16, &str) -> Option<Holder>,
) -> Option<Holder> {
    let deadline = clock.now() + wait;
    loop {
        if let Some((port, token)) = read()
            && let Some(holder) = ping(port, &token)
        {
            return Some(holder);
        }
        if clock.now() >= deadline {
            return None;
        }
        sleep(POLL);
    }
}

/// The running listener of the instance. The program calls [`Self::release`] when it quits.
#[derive(Debug)]
pub struct InstanceHandle {
    /// Raised by [`Self::release`]; the accept loop reads it after every accept.
    stop: Arc<AtomicBool>,
    /// Raised by [`Self::announce_closing`]; every answer after it says so.
    closing: Arc<AtomicBool>,
    /// Where the listener waits, so [`Self::release`] can wake it.
    addr: Option<SocketAddr>,
    /// The listener's thread, which holds the lock.
    thread: Option<JoinHandle<()>>,
}

impl InstanceHandle {
    /// Says from now on that this instance is closing. Call it as soon as the program starts to
    /// quit: a second start then waits for the lock instead of leaving, because this window is
    /// going away.
    pub fn announce_closing(&self) {
        self.closing.store(true, Ordering::SeqCst);
    }

    /// Stops answering second starts and frees the lock, and returns when that has happened.
    ///
    /// Call it once the last settings write of the quit is done, before the (long) shutdown of
    /// the coordinator: a start that waited for it becomes the instance and reads those
    /// settings.
    pub fn release(self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(addr) = self.addr {
            // The accept loop is blocked in `accept`: a connection wakes it, and it sees the flag.
            let _ = TcpStream::connect_timeout(&addr, IO_TIMEOUT);
        }
        if let Some(thread) = self.thread
            && thread.join().is_err()
        {
            tracing::warn!("the single-instance listener ended with a panic");
        }
    }
}

impl InstanceGuard {
    /// Starts answering second starts on a thread of its own.
    ///
    /// `on_activate` runs (on a connection thread) for every request to bring the window
    /// forward, after the second start has allowed this process to take the foreground and
    /// before the last answer is sent; it must hand the work to the window's thread. The
    /// thread, and with it the lock, lasts as long as the process, or until
    /// [`InstanceHandle::release`].
    pub fn listen(self, on_activate: impl Fn() + Send + 'static) -> InstanceHandle {
        self.listen_with(&SystemThreads, on_activate)
    }

    /// [`Self::listen`] with the step that starts the listener thread given. A refused start
    /// frees the lock at once (the thread that would hold it never ran), so the next start
    /// becomes the instance instead of finding a lock nobody answers for.
    pub fn listen_with(
        self,
        starter: &impl ThreadStarter,
        on_activate: impl Fn() + Send + 'static,
    ) -> InstanceHandle {
        let Self {
            listener,
            token,
            lock,
        } = self;
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        let closing = Arc::new(AtomicBool::new(false));
        let announced = Arc::clone(&closing);
        let addr = listener.local_addr().ok();
        let on_activate = Mutex::new(on_activate);
        let handler: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            (*crate::blocks::lock::lock(&on_activate))();
        });
        let token: Arc<str> = Arc::from(token);
        let spawned = starter.start("instance-listener", move || {
            let _lock = lock;
            run_instance_loop(
                &listener,
                &|| stopped.load(Ordering::SeqCst),
                &AcceptTiming::default(),
                &AcceptEnv::system(),
                |stream| {
                    let token = Arc::clone(&token);
                    let handler = Arc::clone(&handler);
                    let closing = Arc::clone(&announced);
                    start_connection_thread(
                        &SystemThreads,
                        "instance-connection",
                        &"a local start",
                        move || answer(&stream, &token, &closing, handler.as_ref()),
                    );
                },
            );
        });
        let thread = match spawned {
            Ok(thread) => Some(thread),
            Err(e) => {
                tracing::warn!("could not start the single-instance listener: {e}");
                None
            }
        };
        InstanceHandle {
            stop,
            closing,
            addr,
            thread,
        }
    }
}

/// The single-instance listener's accept loop with its stop signal, timing, environment and
/// serve step as parameters (the program passes the system environment; a test passes a failing
/// accept source, a clock and a sleeper of its own).
fn run_instance_loop<A: Acceptor<Conn = TcpStream>>(
    listener: &A,
    stop: &dyn Fn() -> bool,
    timing: &AcceptTiming,
    env: &AcceptEnv<'_>,
    serve: impl FnMut(TcpStream),
) {
    run_accept_loop(
        "single-instance listener",
        listener,
        stop,
        timing,
        env,
        serve,
    );
}

/// Reads one request from `stream` and answers it.
fn answer(stream: &TcpStream, token: &str, closing: &AtomicBool, on_activate: &dyn Fn()) {
    let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
    let _ = stream.set_write_timeout(Some(IO_TIMEOUT));
    let mut line = String::new();
    if BufReader::new(stream.take(MAX_LINE))
        .read_line(&mut line)
        .is_err()
    {
        return;
    }
    let Some(request) = parse_request(&line, token) else {
        return;
    };
    let mut writer = stream;
    if closing.load(Ordering::SeqCst) {
        let _ = writer.write_all(closing_line(token).as_bytes());
        return;
    }
    let _ = writer.write_all(reply_line(token, std::process::id()).as_bytes());
    if request == Request::Activate {
        // The second start allows this process to take the foreground, then says go. One that
        // never does is not waited for longer than the read timeout.
        let mut go = String::new();
        let _ = BufReader::new(stream.take(MAX_LINE)).read_line(&mut go);
        on_activate();
        let _ = writer.write_all(done_line(token).as_bytes());
    }
}

#[cfg(test)]
mod tests;
