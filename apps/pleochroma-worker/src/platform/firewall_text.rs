//! The firewall texts of macOS and Linux, as pure parsers.
//!
//! `socketfilterfw` on macOS, `ufw status` and `firewall-cmd` on Linux. Each parser is compiled
//! for the operating system that calls it and for the tests, so the tests of every parser run on
//! every platform and nothing is compiled that no build uses.

#[cfg(any(target_os = "linux", test))]
use super::common::{FirewallState, port_spec_covers};

// ---------------------------------------------------------------------------------------------
// macOS: `socketfilterfw` output.
// ---------------------------------------------------------------------------------------------

/// The application firewall state from `socketfilterfw --getglobalstate`: `Some(false)` when it
/// is off, `Some(true)` when on, `None` when the text is not recognized. A "block all" state
/// (2) counts as on; see [`macos_block_all`].
#[cfg(any(target_os = "macos", test))]
pub fn parse_macos_global_state(text: &str) -> Option<bool> {
    let lower = text.to_ascii_lowercase();
    if lower.contains("disabled") || lower.contains("state = 0") {
        Some(false)
    } else if lower.contains("enabled")
        || lower.contains("state = 1")
        || lower.contains("state = 2")
    {
        Some(true)
    } else {
        None
    }
}

/// The firewall is in "block all incoming connections" mode (`State = 2`).
#[cfg(any(target_os = "macos", test))]
pub fn macos_block_all(text: &str) -> bool {
    text.to_ascii_lowercase().contains("state = 2")
}

/// The answer of `socketfilterfw --getappblocked <path>`: `Some(true)` blocked, `Some(false)`
/// allowed, `None` when the program has no entry or the text is not recognized.
#[cfg(any(target_os = "macos", test))]
pub fn parse_macos_app_blocked(text: &str) -> Option<bool> {
    let lower = text.to_ascii_lowercase();
    if lower.contains("not part of the firewall") {
        None
    } else if lower.contains("is not blocked") || lower.contains("permitted") {
        Some(false)
    } else if lower.contains("blocked") {
        Some(true)
    } else {
        None
    }
}

// ---------------------------------------------------------------------------------------------
// Linux: `ufw status` and `firewall-cmd`.
// ---------------------------------------------------------------------------------------------

/// Whether a `ufw status` row opens its port field to the world: the action word after the
/// port field (`ALLOW`, `ALLOW IN`, `LIMIT`, `LIMIT IN`) allows. A `(v6)` mark after the port
/// field is skipped.
#[cfg(any(target_os = "linux", test))]
fn ufw_row_allows(line: &str) -> bool {
    line.split_whitespace()
        .skip(1)
        .find(|word| !word.starts_with('('))
        .is_some_and(|action| action == "allow" || action == "limit")
}

/// `ufw status` text against the wanted TCP ports. Inactive is open; active is open when every
/// port is covered by an allowing row (a single port, `7878:7881`, a comma list, with or without
/// `/tcp`; `ALLOW` and `LIMIT` rows both let a connection in), otherwise blocked; anything else
/// (the "you need to be root" error) is unknown.
#[cfg(any(target_os = "linux", test))]
pub fn parse_ufw_status(text: &str, ports: &[u16]) -> FirewallState {
    let lower = text.to_ascii_lowercase();
    if lower.contains("status: inactive") {
        return FirewallState::Open;
    }
    if !lower.contains("status: active") {
        return FirewallState::Unknown;
    }
    let allowed = |port: u16| {
        lower.lines().any(|line| {
            line.split_whitespace()
                .next()
                .is_some_and(|spec| port_spec_covers(spec, port, true))
                && ufw_row_allows(line)
        })
    };
    if ports.iter().all(|&p| allowed(p)) {
        FirewallState::Open
    } else {
        FirewallState::Blocked
    }
}

/// `firewall-cmd --state` and `--list-ports` against the wanted TCP ports. Not running is
/// unknown (some other firewall may be in charge); running is open when every port is listed
/// (a single port or a range such as `7878-7881/tcp`), otherwise blocked. A service that opens
/// the port without listing it reads as blocked.
#[cfg(any(target_os = "linux", test))]
pub fn parse_firewalld(state: &str, list_ports: &str, ports: &[u16]) -> FirewallState {
    if state.trim() != "running" {
        return FirewallState::Unknown;
    }
    let listed = |port: u16| {
        list_ports
            .split_whitespace()
            .any(|spec| port_spec_covers(spec, port, false))
    };
    if ports.iter().all(|&p| listed(p)) {
        FirewallState::Open
    } else {
        FirewallState::Blocked
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_global_state() {
        assert_eq!(
            parse_macos_global_state("Firewall is disabled. (State = 0)"),
            Some(false)
        );
        assert_eq!(
            parse_macos_global_state("Firewall is enabled. (State = 1)"),
            Some(true)
        );
        assert!(macos_block_all("Firewall is enabled. (State = 2)"));
        assert_eq!(parse_macos_global_state("garbage"), None);
    }

    #[test]
    fn macos_app_blocked() {
        assert_eq!(
            parse_macos_app_blocked("The application is not part of the firewall"),
            None
        );
        assert_eq!(
            parse_macos_app_blocked(
                "Application at path ( /x ) is not blocked from accepting incoming connections"
            ),
            Some(false)
        );
        assert_eq!(
            parse_macos_app_blocked("Incoming connections to this application are blocked"),
            Some(true)
        );
    }

    const UFW_HEAD: &str = "Status: active\n\nTo                         Action      From\n\
                            --                         ------      ----\n";
    const PORTS: [u16; 4] = [7878, 7879, 7880, 7881];

    fn ufw(rows: &str) -> String {
        format!("{UFW_HEAD}{rows}")
    }

    #[test]
    fn ufw_rows() {
        let active = ufw("7878/tcp                   ALLOW       Anywhere\n\
                          7879                       ALLOW       Anywhere\n\
                          7878/tcp (v6)              ALLOW       Anywhere (v6)\n");
        assert_eq!(
            parse_ufw_status(&active, &[7878, 7879]),
            FirewallState::Open
        );
        assert_eq!(
            parse_ufw_status(&active, &[7878, 7880]),
            FirewallState::Blocked
        );
        assert_eq!(
            parse_ufw_status("Status: inactive\n", &[7878]),
            FirewallState::Open
        );
        assert_eq!(
            parse_ufw_status("ERROR: You need to be root to run this script", &[7878]),
            FirewallState::Unknown
        );
    }

    #[test]
    fn ufw_port_range_rows_open_every_port_they_cover() {
        let range = ufw("7878:7881/tcp               ALLOW       Anywhere\n");
        assert_eq!(parse_ufw_status(&range, &PORTS), FirewallState::Open);
        let udp = ufw("7878:7881/udp               ALLOW       Anywhere\n");
        assert_eq!(parse_ufw_status(&udp, &PORTS), FirewallState::Blocked);
        let short = ufw("7878:7880/tcp               ALLOW       Anywhere\n");
        assert_eq!(parse_ufw_status(&short, &PORTS), FirewallState::Blocked);
        let split = ufw("7878:7879/tcp               ALLOW       Anywhere\n\
                         7880,7881/tcp              ALLOW       Anywhere\n");
        assert_eq!(parse_ufw_status(&split, &PORTS), FirewallState::Open);
        let bare = ufw("7878:7881                   ALLOW       Anywhere\n");
        assert_eq!(parse_ufw_status(&bare, &PORTS), FirewallState::Open);
    }

    /// An administrator opens the four consecutive ports as one range, written `a:b` for
    /// `ufw` and `a-b` for `firewalld`; both count as open.
    #[test]
    fn a_port_range_counts_as_open_for_ufw_and_for_firewalld() {
        let range = ufw("7878:7881/tcp               ALLOW       Anywhere\n");
        assert_eq!(parse_ufw_status(&range, &PORTS), FirewallState::Open);
        assert_eq!(
            parse_firewalld("running\n", "7878-7881/tcp\n", &PORTS),
            FirewallState::Open
        );
    }

    #[test]
    fn ufw_limit_and_in_rows_allow_and_deny_rows_do_not() {
        let limit = ufw("7878:7881/tcp               LIMIT       Anywhere\n");
        assert_eq!(parse_ufw_status(&limit, &PORTS), FirewallState::Open);
        let allow_in = ufw("7878:7881/tcp               ALLOW IN    Anywhere\n");
        assert_eq!(parse_ufw_status(&allow_in, &PORTS), FirewallState::Open);
        let v6 = ufw("7878:7881/tcp (v6)          LIMIT       Anywhere (v6)\n");
        assert_eq!(parse_ufw_status(&v6, &PORTS), FirewallState::Open);
        let deny = ufw("7878:7881/tcp               DENY        Anywhere\n");
        assert_eq!(parse_ufw_status(&deny, &PORTS), FirewallState::Blocked);
    }

    #[test]
    fn firewalld_ports() {
        assert_eq!(
            parse_firewalld("running\n", "7878/tcp 7879/tcp\n", &[7878, 7879]),
            FirewallState::Open
        );
        assert_eq!(
            parse_firewalld("running\n", "22/tcp\n", &[7878]),
            FirewallState::Blocked
        );
        assert_eq!(
            parse_firewalld("not running\n", "", &[7878]),
            FirewallState::Unknown
        );
    }

    #[test]
    fn firewalld_port_ranges_open_every_port_they_cover() {
        assert_eq!(
            parse_firewalld("running\n", "22/tcp 7878-7881/tcp\n", &PORTS),
            FirewallState::Open
        );
        assert_eq!(
            parse_firewalld("running\n", "7878-7881/udp\n", &PORTS),
            FirewallState::Blocked
        );
        assert_eq!(
            parse_firewalld("running\n", "7878-7880/tcp\n", &PORTS),
            FirewallState::Blocked
        );
        assert_eq!(
            parse_firewalld("running\n", "7878-7879/tcp 7880-7881/tcp\n", &PORTS),
            FirewallState::Open
        );
    }
}
