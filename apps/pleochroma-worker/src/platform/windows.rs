//! Windows: keep-awake, firewall and network-profile state.
//!
//! The sleep request is one `SetThreadExecutionState` call (through `windows-sys`)
//! and the read-only firewall and profile state comes from one bounded PowerShell run
//! (`Get-NetConnectionProfile`, `Get-NetFirewallProfile`, `Get-NetFirewallApplicationFilter` and
//! `Get-NetFirewallPortFilter`).
//! Nothing here changes a setting; PowerShell and its `NetSecurity` module need no administrator
//! for these reads, and any failure or timeout reads as "unknown".

use std::{
    sync::{Mutex, mpsc},
    thread::JoinHandle,
    time::{Duration, Instant},
};

use super::{
    common::{COMMAND_TIMEOUT, FirewallState, NetworkProfile, run_bounded_env},
    windows_probe::{SCRIPT, environment, parse_windows_probe, windows_decide},
};

use windows_sys::Win32::System::Power::{
    ES_CONTINUOUS, ES_SYSTEM_REQUIRED, SetThreadExecutionState,
};

/// Keeps Windows from sleeping while it is held; the display may still turn off. Dropping it
/// lets the system sleep again.
///
/// `SetThreadExecutionState` is per thread and `ES_CONTINUOUS` lasts until that thread clears it
/// or ends, so a dedicated thread holds the request and ends on drop.
#[derive(Debug)]
pub struct KeepAwake {
    release: Option<mpsc::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl KeepAwake {
    /// Asks Windows not to sleep. `None` when the request is refused or the thread cannot start.
    /// The reason is not shown anywhere on Windows; it is kept for the other systems' sake.
    #[must_use]
    pub fn acquire(_reason: &str) -> Option<Self> {
        let (release, wait) = mpsc::channel::<()>();
        let (ready_tx, ready_rx) = mpsc::channel::<bool>();
        let thread = crate::blocks::thread_start::spawn_named("keep-awake", move || {
            // SAFETY: a plain flags-in, flags-out call with no pointers.
            let previous = unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED) };
            let _ = ready_tx.send(previous != 0);
            if previous != 0 {
                // Blocks until the sender is dropped or used.
                let _ = wait.recv();
                // SAFETY: as above; clears the request.
                unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
            }
        })
        .ok()?;
        if ready_rx
            .recv_timeout(Duration::from_secs(2))
            .unwrap_or(false)
        {
            Some(Self {
                release: Some(release),
                thread: Some(thread),
            })
        } else {
            drop(release);
            let _ = thread.join();
            None
        }
    }
}

impl Drop for KeepAwake {
    fn drop(&mut self) {
        drop(self.release.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// How long one reading stays valid, so asking for the firewall and the profile back to back
/// runs PowerShell once.
const CACHE_LIFETIME: Duration = Duration::from_secs(10);

/// One reading: when it was made, for which ports, and the two answers.
type Reading = (Instant, Vec<u16>, FirewallState, NetworkProfile);

static CACHE: Mutex<Option<Reading>> = Mutex::new(None);

/// The reading for `ports`: the cached one while it is fresh (and made for the same ports, or
/// `ports` is empty because only the profile is wanted), otherwise one PowerShell run. The path
/// of this program and the ports go to the script as environment variables, never as text of
/// the script (see `windows_probe`).
fn probe(ports: &[u16]) -> (FirewallState, NetworkProfile) {
    if let Ok(cache) = CACHE.lock()
        && let Some((at, cached_ports, firewall, profile)) = cache.as_ref()
        && at.elapsed() < CACHE_LIFETIME
        && (ports.is_empty() || cached_ports == ports)
    {
        return (*firewall, *profile);
    }
    let answer = std::env::current_exe()
        .ok()
        .and_then(|path| {
            let text = path.to_string_lossy().into_owned();
            let text = text.strip_prefix(r"\\?\").unwrap_or(&text).to_owned();
            run_bounded_env(
                "powershell.exe",
                &[
                    "-NoProfile",
                    "-NonInteractive",
                    "-ExecutionPolicy",
                    "Bypass",
                    "-Command",
                    SCRIPT,
                ],
                &environment(&text, ports),
                COMMAND_TIMEOUT,
            )
        })
        .map_or((FirewallState::Unknown, NetworkProfile::Unknown), |out| {
            windows_decide(&parse_windows_probe(&out.stdout), ports)
        });
    if let Ok(mut cache) = CACHE.lock() {
        *cache = Some((Instant::now(), ports.to_vec(), answer.0, answer.1));
    }
    answer
}

/// Whether the Windows firewall lets other devices reach this program: an enabled inbound allow
/// rule for the program, or allow rules (a port rule such as `-LocalPort 7878-7881` too) that
/// together open every one of `ports`, on the active network profile means open.
///
/// May take up to 3 s; call it off the interface thread.
#[must_use]
pub fn firewall_state(ports: &[u16]) -> FirewallState {
    probe(ports).0
}

/// The active network's profile; a Public network hides this computer from other devices. May
/// take up to 3 s; call it off the interface thread.
#[must_use]
pub fn network_profile() -> NetworkProfile {
    probe(&[]).1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keep_awake_acquire_and_drop() {
        let held = KeepAwake::acquire("test");
        drop(held);
    }
}
