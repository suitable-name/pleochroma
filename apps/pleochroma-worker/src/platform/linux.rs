//! Linux: keep-awake, firewall state.
//!
//! The workspace has no D-Bus crate, so the logind inhibitor is taken the way `systemd-inhibit`
//! takes it: a child process holding a `sleep` lock (`org.freedesktop.login1.Manager.Inhibit`,
//! mode "block"), started through `setsid` so it has no terminal (see `spawn_detached`). The
//! child runs a short shell loop that ends when this process is gone (`kill -0 <pid>`) or when
//! `systemd-inhibit` is, so a crash of the worker cannot leave the lock behind for more than
//! five seconds. Without `setsid`, `systemd-inhibit` or logind, [`KeepAwake::acquire`] returns
//! `None`. The firewall state is read from `ufw` or `firewalld` where present, otherwise
//! unknown. There is no network profile on Linux: that answer is always unknown.

use super::{
    common::{
        COMMAND_TIMEOUT, ChildGuard, FirewallState, NetworkProfile, run_bounded, spawn_resident,
    },
    firewall_text::{parse_firewalld, parse_ufw_status},
};

/// Keeps the system from sleeping while it is held (the screen may still turn off). Dropping it
/// ends the inhibitor.
#[derive(Debug)]
pub struct KeepAwake {
    _child: ChildGuard,
}

impl KeepAwake {
    /// Takes a logind `sleep` inhibitor with the reason shown by `systemd-inhibit --list`.
    /// `None` when `setsid` or `systemd-inhibit` is missing or logind refuses.
    #[must_use]
    pub fn acquire(reason: &str) -> Option<Self> {
        let why = format!("--why={reason}");
        let pid = std::process::id().to_string();
        spawn_detached(
            "systemd-inhibit",
            &[
                "--what=sleep",
                "--who=Pleochroma",
                &why,
                "--mode=block",
                "sh",
                "-c",
                // Ends when the worker is gone or when the process that started this shell
                // (`systemd-inhibit`, killed by the guard's drop) is, so no loop is left behind.
                "p=$PPID; while kill -0 \"$1\" 2>/dev/null && kill -0 \"$p\" 2>/dev/null; do sleep 5; done",
                "sh",
                &pid,
            ],
        )
        .map(|child| Self { _child: child })
    }
}

/// Starts a resident helper through `setsid`: in a session of its own, without this process's
/// terminal. `None` as for `spawn_resident`.
///
/// `systemd-inhibit` starts polkit's text agent (`pkttyagent`) on the terminal it can reach,
/// even with its input on `/dev/null`. In a background job that agent stops the job's whole
/// process group (`SIGTTOU`/`SIGTTIN`), this program included. Without a terminal, nothing the
/// helper does can stop this process or prompt the user, and logind refuses what would need a
/// password. The child is never a process group leader, so `setsid` does not fork: the guard
/// holds the helper itself.
fn spawn_detached(program: &str, args: &[&str]) -> Option<ChildGuard> {
    let command: Vec<&str> = std::iter::once(program)
        .chain(args.iter().copied())
        .collect();
    spawn_resident("setsid", &command)
}

/// `ufw` (needs root to list its rules, so usually unknown for a normal user), then `firewalld`
/// (`firewall-cmd --state` and `--list-ports` work without root); neither means unknown.
///
/// Only TCP port rules are recognised; other tools (nftables, iptables) are not read.
#[must_use]
pub fn firewall_state(ports: &[u16]) -> FirewallState {
    // A command that failed (`ufw` without root, `firewall-cmd` with firewalld stopped) is not
    // read: both print what the parsers use only with a success status.
    if let Some(out) = run_bounded("ufw", &["status"], COMMAND_TIMEOUT).filter(|out| out.success) {
        let state = parse_ufw_status(&out.stdout, ports);
        if state != FirewallState::Unknown {
            return state;
        }
    }
    let state =
        run_bounded("firewall-cmd", &["--state"], COMMAND_TIMEOUT).filter(|out| out.success);
    let listed =
        run_bounded("firewall-cmd", &["--list-ports"], COMMAND_TIMEOUT).filter(|out| out.success);
    if let (Some(state), Some(listed)) = (state, listed) {
        parse_firewalld(&state.stdout, &listed.stdout, ports)
    } else {
        FirewallState::Unknown
    }
}

/// Linux has no network profile idea: always unknown.
#[must_use]
pub const fn network_profile() -> NetworkProfile {
    NetworkProfile::Unknown
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keep_awake_acquire_and_drop() {
        // `None` is fine on a machine without logind; it must not panic either way.
        let held = KeepAwake::acquire("test");
        drop(held);
    }

    /// The `state ppid pgrp session tty_nr` fields of a `/proc/<pid>/stat` text (they follow the
    /// command name, which may contain spaces).
    fn stat_fields(stat: &str) -> Vec<&str> {
        stat.rsplit_once(") ").map_or_else(Vec::new, |(_, rest)| {
            rest.split_whitespace().take(5).collect()
        })
    }

    #[test]
    fn a_detached_helper_leads_its_own_session_without_a_terminal() {
        let guard = spawn_detached("sleep", &["30"]).expect("setsid starts sleep");
        let pid = guard.0.id().to_string();
        let helper =
            std::fs::read_to_string(format!("/proc/{pid}/stat")).expect("the helper's stat");
        let own = std::fs::read_to_string("/proc/self/stat").expect("this process's stat");
        let (helper, own) = (stat_fields(&helper), stat_fields(&own));
        // `setsid` did not fork: the guard's process leads the new session, which is not ours.
        assert_eq!(helper[3], pid);
        assert_ne!(helper[3], own[3]);
        // No controlling terminal, so the helper can never stop this process through one.
        assert_eq!(helper[4], "0");
    }

    #[test]
    fn network_profile_is_unknown() {
        assert_eq!(network_profile(), NetworkProfile::Unknown);
    }
}
