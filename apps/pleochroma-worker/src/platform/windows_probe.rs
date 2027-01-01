//! The Windows probe: the one PowerShell script, its input, and the reading of its output.
//!
//! The script is a constant. What changes from run to run, the path of this program and the
//! coordinator's ports, travels as data in two environment variables and is read there as
//! `$env:...`; it is never part of the script text, so no character of a path (a typographic
//! quote of a profile folder such as `O’Brien`, a `$`, a backtick) can end a string of the
//! script. The output is three or four kinds of lines, parsed by [`parse_windows_probe`] and
//! decided by [`windows_decide`]. Everything here is pure, so the tests run on every platform.

use super::common::{FirewallState, NetworkProfile, port_spec_covers};

/// The variable that carries the path of this program.
pub const EXE_ENV: &str = "PLEOCHROMA_EXE";

/// The variable that carries the wanted TCP ports, separated by commas.
pub const PORTS_ENV: &str = "PLEOCHROMA_PORTS";

/// The script. Lines: `NET|category`, `FWP|profile|enabled`, `RULE|direction|action|enabled|profile`
/// (rules that name this program) and `PORT|direction|action|enabled|profile|ports` (rules whose
/// local TCP ports include one of the wanted ports).
pub const SCRIPT: &str = concat!(
    "$ErrorActionPreference='SilentlyContinue'; ",
    "$exe=$env:PLEOCHROMA_EXE; ",
    "$ports=@($env:PLEOCHROMA_PORTS -split ',' | Where-Object { $_ } | ForEach-Object { [int]$_ }); ",
    "function Covers($spec) { foreach ($item in ($spec -split ',')) { ",
    "$range=$item.Trim() -split '-'; ",
    "if ($range.Count -eq 1 -and $range[0] -match '^\\d+$') { $lo=[int]$range[0]; $hi=$lo } ",
    "elseif ($range.Count -eq 2 -and $range[0] -match '^\\d+$' -and $range[1] -match '^\\d+$') ",
    "{ $lo=[int]$range[0]; $hi=[int]$range[1] } else { continue }; ",
    "foreach ($p in $ports) { if ($p -ge $lo -and $p -le $hi) { return $true } } }; return $false }; ",
    "Get-NetConnectionProfile | ForEach-Object { 'NET|' + $_.NetworkCategory }; ",
    "Get-NetFirewallProfile | ForEach-Object { 'FWP|' + $_.Name + '|' + $_.Enabled }; ",
    "Get-NetFirewallApplicationFilter -Program $exe | Get-NetFirewallRule | ForEach-Object { ",
    "'RULE|' + $_.Direction + '|' + $_.Action + '|' + $_.Enabled + '|' + $_.Profile }; ",
    "Get-NetFirewallPortFilter -Protocol TCP | ForEach-Object { $spec=($_.LocalPort -join ','); ",
    "if ($spec -and (Covers $spec)) { $_ | Get-NetFirewallRule | ForEach-Object { ",
    "'PORT|' + $_.Direction + '|' + $_.Action + '|' + $_.Enabled + '|' + $_.Profile + '|' + $spec } } }"
);

/// The environment of one run: the path of this program and the ports, as data.
pub fn environment(exe: &str, ports: &[u16]) -> [(&'static str, String); 2] {
    let ports = ports
        .iter()
        .map(u16::to_string)
        .collect::<Vec<_>>()
        .join(",");
    [(EXE_ENV, exe.to_owned()), (PORTS_ENV, ports)]
}

/// One inbound or outbound firewall rule that applies to this program or to its ports.
#[derive(Debug, PartialEq, Eq)]
pub struct WinRule {
    /// The rule allows (otherwise it blocks).
    pub allow: bool,
    /// The rule is switched on.
    pub enabled: bool,
    /// The rule is inbound.
    pub inbound: bool,
    /// Lowercase profile names: `domain`, `private`, `public`, or `any`.
    pub profiles: Vec<String>,
}

/// A rule found through its port filter, with the local ports the filter names.
#[derive(Debug, PartialEq, Eq)]
pub struct WinPortRule {
    /// The rule.
    pub rule: WinRule,
    /// The local TCP ports of the filter: a number, a range (`7878-7881`) or a comma list.
    pub ports: String,
}

/// What the Windows script printed, split into its kinds of lines.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct WinProbe {
    /// Lowercase names of the active network categories: `domain`, `private`, `public`.
    pub categories: Vec<String>,
    /// Firewall profiles: lowercase name and whether the profile's firewall is on.
    pub profiles: Vec<(String, bool)>,
    /// Rules naming this program.
    pub rules: Vec<WinRule>,
    /// Rules naming one of the wanted ports.
    pub port_rules: Vec<WinPortRule>,
}

fn is_true(text: &str) -> bool {
    matches!(text.trim().to_ascii_lowercase().as_str(), "true" | "1")
}

/// A profile or category word (or its numeric flag) as a lowercase name list.
fn profile_names(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for part in text.split(',') {
        let word = part.trim().to_ascii_lowercase();
        if word.is_empty() {
            continue;
        }
        if let Ok(flags) = word.parse::<u32>() {
            // `NetSecurity.Profile` flags: Domain 1, Private 2, Public 4; 0 and "all bits" mean any.
            if flags == 0 || flags >= 7 {
                out.push("any".to_owned());
            } else {
                for (bit, name) in [(1, "domain"), (2, "private"), (4, "public")] {
                    if flags & bit != 0 {
                        out.push(name.to_owned());
                    }
                }
            }
            continue;
        }
        out.push(match word.as_str() {
            "domainauthenticated" => "domain".to_owned(),
            "all" => "any".to_owned(),
            _ => word,
        });
    }
    out
}

/// A `NetworkCategory` value: the enum name, or its number (Public 0, Private 1, Domain 2).
fn category_name(text: &str) -> Option<String> {
    let word = text.trim().to_ascii_lowercase();
    match word.as_str() {
        "public" | "0" => Some("public".to_owned()),
        "private" | "1" => Some("private".to_owned()),
        "domainauthenticated" | "domain" | "2" => Some("domain".to_owned()),
        _ => None,
    }
}

/// One rule from its four text fields.
fn win_rule(direction: &str, action: &str, enabled: &str, profile: &str) -> WinRule {
    let direction = direction.trim().to_ascii_lowercase();
    let action = action.trim().to_ascii_lowercase();
    WinRule {
        allow: action == "allow" || action == "2",
        enabled: is_true(enabled),
        inbound: direction == "inbound" || direction == "1",
        profiles: profile_names(profile),
    }
}

/// Parses the lines `NET|category`, `FWP|profile|enabled`, `RULE|direction|action|enabled|profile`
/// and `PORT|direction|action|enabled|profile|ports`. Unknown lines (errors, banners) are skipped.
pub fn parse_windows_probe(text: &str) -> WinProbe {
    let mut probe = WinProbe::default();
    for line in text.lines() {
        let parts: Vec<&str> = line.trim().split('|').collect();
        match parts.as_slice() {
            ["NET", category] => {
                if let Some(name) = category_name(category) {
                    probe.categories.push(name);
                }
            }
            ["FWP", name, enabled] => {
                probe
                    .profiles
                    .push((name.trim().to_ascii_lowercase(), is_true(enabled)));
            }
            ["RULE", direction, action, enabled, profile] => {
                probe
                    .rules
                    .push(win_rule(direction, action, enabled, profile));
            }
            ["PORT", direction, action, enabled, profile, port_list] => {
                probe.port_rules.push(WinPortRule {
                    rule: win_rule(direction, action, enabled, profile),
                    ports: port_list.trim().to_owned(),
                });
            }
            _ => {}
        }
    }
    probe
}

/// Whether the rules together open every one of `ports`.
fn ports_all_covered(rules: &[&WinPortRule], ports: &[u16]) -> bool {
    !ports.is_empty()
        && ports
            .iter()
            .all(|&port| rules.iter().any(|r| port_spec_covers(&r.ports, port, true)))
}

/// Turns a Windows probe into the two answers.
///
/// Network profile: Private if any active connection is Private or on a domain (a VPN adapter
/// left on Public does not raise a warning), Public if only Public ones are active, otherwise
/// unknown. Firewall: off for every active profile means open; an enabled inbound block rule
/// for an active profile, naming this program or one of the `ports`, means blocked (Windows lets
/// a block win); an enabled inbound allow rule for this program, or allow rules that together
/// open every one of the `ports`, means open; with a network but no such rule, blocked
/// (Windows' inbound default); without any reading, unknown.
pub fn windows_decide(probe: &WinProbe, ports: &[u16]) -> (FirewallState, NetworkProfile) {
    let has = |name: &str| probe.categories.iter().any(|c| c == name);
    let profile = if has("private") || has("domain") {
        NetworkProfile::Private
    } else if has("public") {
        NetworkProfile::Public
    } else {
        NetworkProfile::Unknown
    };
    if probe.categories.is_empty()
        && probe.profiles.is_empty()
        && probe.rules.is_empty()
        && probe.port_rules.is_empty()
    {
        return (FirewallState::Unknown, profile);
    }
    let active = |names: &[String]| {
        probe.categories.is_empty()
            || names
                .iter()
                .any(|n| n == "any" || probe.categories.contains(n))
    };
    let active_profiles: Vec<&(String, bool)> = probe
        .profiles
        .iter()
        .filter(|(name, _)| active(std::slice::from_ref(name)))
        .collect();
    if !active_profiles.is_empty() && !active_profiles.iter().any(|(_, on)| *on) {
        return (FirewallState::Open, profile);
    }
    let applies = |r: &WinRule| r.enabled && r.inbound && active(&r.profiles);
    let applying: Vec<&WinRule> = probe.rules.iter().filter(|r| applies(r)).collect();
    let (port_allow, port_block): (Vec<&WinPortRule>, Vec<&WinPortRule>) = probe
        .port_rules
        .iter()
        .filter(|p| applies(&p.rule))
        .partition(|p| p.rule.allow);
    let state = if applying.iter().any(|r| !r.allow) || !port_block.is_empty() {
        FirewallState::Blocked
    } else if applying.iter().any(|r| r.allow) || ports_all_covered(&port_allow, ports) {
        FirewallState::Open
    } else if probe.categories.is_empty() {
        FirewallState::Unknown
    } else {
        FirewallState::Blocked
    };
    (state, profile)
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIN_PRIVATE_ALLOWED: &str = "NET|Private\r\n\
        FWP|Domain|True\r\nFWP|Private|True\r\nFWP|Public|True\r\n\
        RULE|Inbound|Allow|True|Private, Public\r\n";

    const PORTS: [u16; 4] = [7878, 7879, 7880, 7881];

    fn decide(text: &str) -> (FirewallState, NetworkProfile) {
        windows_decide(&parse_windows_probe(text), &PORTS)
    }

    #[test]
    fn windows_private_with_allow_rule_is_open() {
        let probe = parse_windows_probe(WIN_PRIVATE_ALLOWED);
        assert_eq!(probe.categories, ["private"]);
        assert_eq!(probe.rules.len(), 1);
        assert_eq!(
            windows_decide(&probe, &PORTS),
            (FirewallState::Open, NetworkProfile::Private)
        );
    }

    #[test]
    fn windows_public_with_rule_only_for_private_is_blocked() {
        let text = "NET|Public\nFWP|Private|True\nFWP|Public|True\n\
                    RULE|Inbound|Allow|True|Private\n";
        assert_eq!(
            decide(text),
            (FirewallState::Blocked, NetworkProfile::Public)
        );
    }

    #[test]
    fn windows_block_rule_beats_allow_rule() {
        let text = "NET|Private\nRULE|Inbound|Allow|True|Any\nRULE|Inbound|Block|True|Private\n";
        assert_eq!(decide(text).0, FirewallState::Blocked);
    }

    #[test]
    fn windows_disabled_rule_and_outbound_rule_do_not_count() {
        let text = "NET|Private\nRULE|Inbound|Allow|False|Any\nRULE|Outbound|Allow|True|Any\n";
        assert_eq!(decide(text).0, FirewallState::Blocked);
    }

    #[test]
    fn windows_firewall_off_is_open() {
        let text = "NET|Public\nFWP|Domain|False\nFWP|Private|False\nFWP|Public|False\n";
        assert_eq!(decide(text), (FirewallState::Open, NetworkProfile::Public));
    }

    #[test]
    fn windows_domain_counts_as_private_and_vpn_public_does_not_warn() {
        let text = "NET|DomainAuthenticated\nNET|Public\nRULE|Inbound|Allow|True|Domain\n";
        assert_eq!(decide(text), (FirewallState::Open, NetworkProfile::Private));
    }

    #[test]
    fn windows_numeric_values_and_noise_lines() {
        let text = "WARNING: something\nNET|1\nFWP|Private|True\nRULE|1|2|1|0\nERROR|x\n";
        let probe = parse_windows_probe(text);
        assert_eq!(probe.categories, ["private"]);
        assert_eq!(probe.rules[0].profiles, ["any"]);
        assert_eq!(
            windows_decide(&probe, &PORTS),
            (FirewallState::Open, NetworkProfile::Private)
        );
    }

    #[test]
    fn windows_empty_output_is_unknown() {
        assert_eq!(
            decide(""),
            (FirewallState::Unknown, NetworkProfile::Unknown)
        );
    }

    #[test]
    fn windows_network_without_any_rule_is_blocked() {
        assert_eq!(
            decide("NET|Private\nFWP|Private|True\n"),
            (FirewallState::Blocked, NetworkProfile::Private)
        );
    }

    #[test]
    fn a_port_range_allow_rule_opens_the_ports_without_a_program_rule() {
        let text = "NET|Private\nFWP|Private|True\n\
                    PORT|Inbound|Allow|True|Private|7878-7881\n";
        assert_eq!(decide(text), (FirewallState::Open, NetworkProfile::Private));
    }

    #[test]
    fn port_rules_that_leave_a_port_out_do_not_open_the_firewall() {
        let text = "NET|Private\nFWP|Private|True\n\
                    PORT|Inbound|Allow|True|Private|7878-7880\n";
        assert_eq!(decide(text).0, FirewallState::Blocked);
        let joined = "NET|Private\nFWP|Private|True\n\
                      PORT|Inbound|Allow|True|Private|7878,7879\n\
                      PORT|Inbound|Allow|True|Private|7880-7881\n";
        assert_eq!(decide(joined).0, FirewallState::Open);
    }

    #[test]
    fn a_port_block_rule_beats_a_port_allow_rule() {
        let text = "NET|Private\nFWP|Private|True\n\
                    PORT|Inbound|Allow|True|Private|7878-7881\n\
                    PORT|Inbound|Block|True|Private|7880\n";
        assert_eq!(decide(text).0, FirewallState::Blocked);
    }

    #[test]
    fn a_port_rule_of_another_profile_or_direction_does_not_count() {
        let text = "NET|Public\nFWP|Public|True\n\
                    PORT|Inbound|Allow|True|Private|7878-7881\n\
                    PORT|Outbound|Allow|True|Any|7878-7881\n";
        assert_eq!(decide(text).0, FirewallState::Blocked);
    }

    #[test]
    fn no_wanted_ports_means_no_port_rule_can_open_the_firewall() {
        let probe = parse_windows_probe(
            "NET|Private\nFWP|Private|True\nPORT|Inbound|Allow|True|Private|Any\n",
        );
        assert_eq!(windows_decide(&probe, &[]).0, FirewallState::Blocked);
    }

    #[test]
    fn the_program_path_travels_as_data_never_as_script_text() {
        let exe = "C:\\Users\\O\u{2019}Brien\\it's $x `y`\\pleochroma-worker.exe";
        let env = environment(exe, &[7878, 7879]);
        assert_eq!(env[0], (EXE_ENV, exe.to_owned()));
        assert_eq!(env[1], (PORTS_ENV, "7878,7879".to_owned()));
        assert!(!SCRIPT.contains("Brien"));
        assert!(!SCRIPT.contains("pleochroma-worker.exe"));
        assert!(SCRIPT.contains("$env:PLEOCHROMA_EXE"));
        assert!(SCRIPT.contains("$env:PLEOCHROMA_PORTS"));
        // The names the script reads are the names the program sets.
        assert_eq!(format!("$env:{EXE_ENV}"), "$env:PLEOCHROMA_EXE");
        assert_eq!(format!("$env:{PORTS_ENV}"), "$env:PLEOCHROMA_PORTS");
    }

    #[test]
    fn the_script_reads_program_and_port_rules() {
        for line in ["NET|", "FWP|", "RULE|", "PORT|"] {
            assert!(SCRIPT.contains(line), "the script prints {line} lines");
        }
        assert!(SCRIPT.contains("Get-NetFirewallPortFilter -Protocol TCP"));
    }
}
