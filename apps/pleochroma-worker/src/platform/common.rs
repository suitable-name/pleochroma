//! Shared types and helpers of the platform layer.
//!
//! The firewall and network-profile answers, the bounded command runner, the plain-words warning
//! texts and the reading of a port specification. The parsers for the output of the commands the
//! three operating systems are asked live in `firewall_text.rs` (macOS, Linux) and
//! `windows_probe.rs` (Windows).
//!
//! Everything here is read-only.

use std::{
    io::Read,
    process::{Command, ExitStatus, Stdio},
    sync::mpsc,
    time::{Duration, Instant},
};

use crate::blocks::thread_start::{SystemThreads, ThreadStarter};

/// How long any helper program may run before it is killed and its answer becomes "unknown".
pub const COMMAND_TIMEOUT: Duration = Duration::from_secs(3);

/// Whether the operating system's firewall lets other devices reach this program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FirewallState {
    /// An allow rule applies, or the firewall is off.
    Open,
    /// A block rule applies, or there is no allow rule.
    Blocked,
    /// It could not be read (no rights, timeout, tool missing, unsupported system).
    Unknown,
}

/// How the operating system classes the network this computer is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NetworkProfile {
    /// A private, home, work or domain network: other devices may connect.
    Private,
    /// A public network: the system hides this computer from other devices.
    Public,
    /// It could not be read, or the system has no such idea.
    Unknown,
}

/// The finished output of a helper program.
#[cfg(any(target_os = "macos", target_os = "linux", test))]
#[derive(Debug)]
pub(crate) struct CmdOutput {
    /// The exit status was success. A caller trusts `stdout` only when this is set.
    pub success: bool,
    /// Standard output, lossily decoded.
    pub stdout: String,
}

/// Runs a program as [`run_bounded_with`] does, with no environment variables of its own.
#[cfg(any(target_os = "macos", target_os = "linux", test))]
pub(crate) fn run_bounded(program: &str, args: &[&str], timeout: Duration) -> Option<CmdOutput> {
    let (status, stdout) = run_bounded_with(&SystemThreads, program, args, &[], timeout)?;
    Some(CmdOutput {
        success: status.success(),
        stdout,
    })
}

/// Runs a program as [`run_bounded_with`] does, with environment variables for it, and returns
/// its standard output.
///
/// The exit status is left out on purpose: the program is PowerShell, whose status tells only
/// how the last command of the script ended. The script goes on after a query that fails, so the
/// answers of the other queries are good whatever the status is.
#[cfg(windows)]
pub(crate) fn run_bounded_env(
    program: &str,
    args: &[&str],
    env: &[(&str, String)],
    timeout: Duration,
) -> Option<String> {
    run_bounded_with(&SystemThreads, program, args, env, timeout).map(|(_, stdout)| stdout)
}

/// Runs a program with no window and no input, and returns its exit status and its standard
/// output, lossily decoded.
///
/// It waits at most `timeout`, for the program and for its output both. A program that cannot
/// start, runs too long or leaves its output pipe open (a grandchild holds it) yields `None` (a
/// timed-out program is killed). The values of `env` reach the program as data, so nothing in
/// them is read as part of an argument. `starter` starts the thread that reads the output.
fn run_bounded_with(
    starter: &impl ThreadStarter,
    program: &str,
    args: &[&str],
    env: &[(&str, String)],
    timeout: Duration,
) -> Option<(ExitStatus, String)> {
    let mut cmd = Command::new(program);
    cmd.args(args)
        .envs(env.iter().map(|(name, value)| (name, value)))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW: no console flashes up from the windowed coordinator.
        cmd.creation_flags(0x0800_0000);
    }
    let mut child = cmd.spawn().ok()?;
    let output = start_reader(starter, &mut child)?;
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(20));
            }
            _ => {
                // The reader thread is left to finish on its own: a grandchild may still hold
                // the pipe open.
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    };
    // The program is gone, but a grandchild may still hold the pipe open: the reader then never
    // ends. Wait for it only for what is left of the timeout, as on the path above.
    let bytes = output
        .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        .ok()?;
    Some((status, String::from_utf8_lossy(&bytes).into_owned()))
}

/// Starts the thread that reads the standard output of `child`; the bytes arrive on the
/// returned channel when the pipe closes. The thread is never joined, so a pipe that stays open
/// cannot hold the caller. When the system refuses the thread nothing could read the output, so
/// the program is killed and reaped and `None` comes back.
fn start_reader(
    starter: &impl ThreadStarter,
    child: &mut std::process::Child,
) -> Option<mpsc::Receiver<Vec<u8>>> {
    let mut pipe = child.stdout.take()?;
    let (sender, receiver) = mpsc::channel();
    let spawned = starter.start("command-output", move || {
        let mut bytes = Vec::new();
        let _ = pipe.read_to_end(&mut bytes);
        // The caller may have given up; nobody is left to read the bytes then.
        let _ = sender.send(bytes);
    });
    if spawned.is_ok() {
        Some(receiver)
    } else {
        let _ = child.kill();
        let _ = child.wait();
        None
    }
}

/// A helper process that is killed and reaped when this value is dropped. The macOS and Linux
/// sleep blockers are such processes.
#[cfg(any(target_os = "macos", target_os = "linux"))]
#[derive(Debug)]
pub(crate) struct ChildGuard(pub std::process::Child);

#[cfg(any(target_os = "macos", target_os = "linux"))]
impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Starts a helper that must keep running, with no window and no input or output. `None` if it
/// cannot start or has already exited after a short grace period (the tool refused to work).
#[cfg(any(target_os = "macos", target_os = "linux"))]
pub(crate) fn spawn_resident(program: &str, args: &[&str]) -> Option<ChildGuard> {
    let child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut guard = ChildGuard(child);
    std::thread::sleep(Duration::from_millis(150));
    match guard.0.try_wait() {
        Ok(None) => Some(guard),
        _ => None,
    }
}

/// Whether a port specification of a firewall tool covers `port`.
///
/// The specification is `7878`, a range `7878:7881` (`ufw`) or `7878-7881` (`firewalld`,
/// Windows) or a comma list of those, optionally followed by `/tcp`. Another protocol never
/// covers; no protocol covers only when `bare_ok` (`ufw` and Windows port filters name none).
#[cfg(any(windows, target_os = "linux", test))]
pub(crate) fn port_spec_covers(spec: &str, port: u16, bare_ok: bool) -> bool {
    let (ports, protocol) = match spec.split_once('/') {
        Some((ports, protocol)) => (ports, Some(protocol)),
        None => (spec, None),
    };
    match protocol {
        Some("tcp") => {}
        None if bare_ok => {}
        _ => return false,
    }
    ports.split(',').any(|item| {
        let item = item.trim();
        let (low, high) = item.split_once([':', '-']).unwrap_or((item, item));
        matches!(
            (low.parse::<u16>(), high.parse::<u16>()),
            (Ok(low), Ok(high)) if low <= port && port <= high
        )
    })
}

/// The warnings the Overview shows for a firewall and profile reading, in plain words and in the
/// wording of this operating system.
///
/// Empty when nothing is wrong or nothing is known; use [`firewall_unknown_text`] for the unknown
/// case. `ports` are the TCP ports to name where the fix is a port rule (Linux).
#[must_use]
pub fn network_warnings(
    firewall: FirewallState,
    profile: NetworkProfile,
    ports: &[u16],
) -> Vec<String> {
    network_warnings_on(std::env::consts::OS, firewall, profile, ports)
}

/// [`network_warnings`] in the wording of the system `os` (as [`std::env::consts::OS`] names it).
fn network_warnings_on(
    os: &str,
    firewall: FirewallState,
    profile: NetworkProfile,
    ports: &[u16],
) -> Vec<String> {
    let mut out = Vec::new();
    if profile == NetworkProfile::Public {
        out.push(if os == "windows" {
            "This network is set to Public, so Windows hides this computer from other devices. \
             Set it to Private in Settings, Network & internet."
                .to_owned()
        } else {
            "This network is set to Public, so other devices may not reach this computer. \
             Switch the connection to a private or home network."
                .to_owned()
        });
    }
    if firewall == FirewallState::Blocked {
        out.push(if os == "windows" {
            "Windows Firewall may block other devices. Allow pleochroma-worker on private \
             networks in Windows Security, Firewall & network protection, Allow an app through \
             firewall."
                .to_owned()
        } else if os == "macos" {
            "The macOS firewall may block other devices. Allow pleochroma-worker in System \
             Settings, Network, Firewall, Options."
                .to_owned()
        } else {
            let list = ports
                .iter()
                .map(u16::to_string)
                .collect::<Vec<_>>()
                .join(", ");
            if list.is_empty() {
                "The firewall may block other devices. Allow pleochroma-worker through it."
                    .to_owned()
            } else {
                format!("The firewall may block other devices. Allow TCP ports {list} through it.")
            }
        });
    }
    out
}

/// The note for a firewall that could not be read, so the screen says so instead of staying
/// silent.
#[must_use]
pub const fn firewall_unknown_text() -> &'static str {
    "The firewall could not be read. If a phone cannot connect, check that pleochroma-worker is \
     allowed on private networks."
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn port_specs_cover_single_ports_ranges_and_lists_of_tcp_only() {
        assert!(port_spec_covers("7878", 7878, true));
        assert!(!port_spec_covers("7878", 7878, false));
        assert!(port_spec_covers("7878/tcp", 7878, false));
        assert!(!port_spec_covers("7878/udp", 7878, true));
        assert!(port_spec_covers("7878:7881/tcp", 7881, false));
        assert!(port_spec_covers("7878-7881/tcp", 7879, false));
        assert!(!port_spec_covers("7878-7881/tcp", 7882, false));
        assert!(!port_spec_covers("7878-7881/tcp", 7877, false));
        assert!(port_spec_covers("22,7878-7881", 7880, true));
        assert!(!port_spec_covers("Any", 7878, true));
        assert!(!port_spec_covers("78x8", 7878, true));
        assert!(!port_spec_covers("", 7878, true));
    }

    #[test]
    fn warnings_are_plain_and_quiet_when_fine() {
        assert_eq!(
            network_warnings(FirewallState::Open, NetworkProfile::Private, &[7878]),
            [] as [String; 0]
        );
        assert_eq!(
            network_warnings(FirewallState::Unknown, NetworkProfile::Unknown, &[7878]),
            [] as [String; 0]
        );
        // Each system names its own place to change the setting.
        for (os, profile_words, firewall_words) in [
            ("windows", "Network & internet", "Windows Firewall"),
            ("macos", "private or home network", "The macOS firewall"),
            ("linux", "private or home network", "TCP ports 7878, 7879"),
        ] {
            let both = network_warnings_on(
                os,
                FirewallState::Blocked,
                NetworkProfile::Public,
                &[7878, 7879],
            );
            assert_eq!(both.len(), 2, "{os}");
            assert!(both[0].contains(profile_words), "{os}: {}", both[0]);
            assert!(both[1].contains(firewall_words), "{os}: {}", both[1]);
        }
        let no_port = network_warnings_on(
            "linux",
            FirewallState::Blocked,
            NetworkProfile::Private,
            &[],
        );
        assert_eq!(no_port.len(), 1);
        assert!(no_port[0].contains("Allow pleochroma-worker"));
    }

    /// The parsers and text builders of the other systems are compiled for the tests on
    /// every system, so each system's test run holds them. Fails when one is gated on its own
    /// system alone.
    #[test]
    fn the_parsers_of_every_system_are_compiled_for_the_tests() {
        let module: Vec<&str> = include_str!("mod.rs").lines().collect();
        for name in ["mod firewall_text;", "mod run_key;", "mod windows_probe;"] {
            let at = module.iter().position(|line| *line == name).expect(name);
            assert!(module[at - 1].ends_with(", test))]"), "{name}");
        }
        let parsers = include_str!("firewall_text.rs");
        for gate in parsers.lines().filter(|line| line.starts_with("#[cfg(")) {
            assert!(gate.contains("test"), "{gate}");
        }
    }

    /// A program that runs for half a minute unless it is killed, with a piped output.
    fn long_running_child() -> std::process::Child {
        let (program, args): (&str, &[&str]) = if cfg!(windows) {
            ("ping", &["-n", "30", "127.0.0.1"])
        } else {
            ("sleep", &["30"])
        };
        Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("the test program starts")
    }

    #[test]
    fn a_refused_reader_thread_kills_and_reaps_the_program() {
        use crate::blocks::thread_start::RefusingThreads;
        let mut child = long_running_child();
        assert!(start_reader(&RefusingThreads::always(), &mut child).is_none());
        // `wait` inside the call reaped it: a second try finds the finished status.
        let status = child
            .try_wait()
            .expect("status")
            .expect("the program is gone");
        assert!(!status.success());
    }

    #[test]
    fn a_started_reader_thread_leaves_the_program_running() {
        let mut child = long_running_child();
        let reader = start_reader(&SystemThreads, &mut child);
        assert!(reader.is_some());
        assert!(child.try_wait().expect("status").is_none());
        let _ = child.kill();
        let _ = child.wait();
    }

    #[test]
    fn run_bounded_missing_program_is_none() {
        assert!(
            run_bounded(
                "pleochroma-no-such-program-xyz",
                &[],
                Duration::from_millis(200)
            )
            .is_none()
        );
    }

    /// A program line that prints `hi` and leaves a grandchild behind that keeps the output
    /// pipe open for a few seconds after the program itself has exited.
    fn program_with_a_lingering_grandchild() -> (&'static str, &'static [&'static str]) {
        if cfg!(windows) {
            ("cmd", &["/C", "echo hi & start /B ping -n 6 127.0.0.1"])
        } else {
            ("sh", &["-c", "sleep 5 & echo hi"])
        }
    }

    #[test]
    fn run_bounded_waits_for_the_output_no_longer_than_the_timeout() {
        let (program, args) = program_with_a_lingering_grandchild();
        // The program exits at once; the grandchild holds the pipe. Without a limit on the
        // reader the call returned `Some` only after the grandchild ended.
        assert!(run_bounded(program, args, Duration::from_millis(300)).is_none());
    }

    #[test]
    fn run_bounded_returns_the_output_of_a_finished_program() {
        let (program, args): (&str, &[&str]) = if cfg!(windows) {
            ("cmd", &["/C", "echo hi"])
        } else {
            ("sh", &["-c", "echo hi"])
        };
        let out = run_bounded(program, args, COMMAND_TIMEOUT).expect("the program runs");
        assert!(out.success);
        assert_eq!(out.stdout.trim(), "hi");
    }

    #[test]
    fn run_bounded_with_passes_the_environment_as_data() {
        let value = "it's $x `y`".to_owned();
        let (program, args): (&str, &[&str]) = if cfg!(windows) {
            ("cmd", &["/C", "echo %PLEOCHROMA_PROBE_VALUE%"])
        } else {
            ("sh", &["-c", "printf '%s' \"$PLEOCHROMA_PROBE_VALUE\""])
        };
        let env = [("PLEOCHROMA_PROBE_VALUE", value.clone())];
        let (status, stdout) =
            run_bounded_with(&SystemThreads, program, args, &env, COMMAND_TIMEOUT)
                .expect("the program runs");
        assert!(status.success());
        assert_eq!(stdout.trim(), value);
    }
}
