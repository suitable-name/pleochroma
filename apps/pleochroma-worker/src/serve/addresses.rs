//! Address checks and the transport summary of `serve`'s start-up.

use super::tls;
use crate::cli::ServeArgs;
use std::net::SocketAddr;

/// The viewer address, then `--enroll-bind`, `--worker-bind` and `--worker-enroll-bind` where
/// given.
pub(super) type ListenerAddrs = (SocketAddr, [Option<SocketAddr>; 3]);

/// [`checked_addr`] for every listener address `args` states, so that a bad one ends the start
/// before any listener opens.
pub(super) fn checked_listener_addrs(args: &ServeArgs) -> Result<ListenerAddrs, String> {
    let check = |addr: Option<&str>, flag: &str| {
        addr.map(|addr| checked_addr(addr, flag, args.allow_remote))
            .transpose()
    };
    Ok((
        checked_addr(&args.bind, "--bind", args.allow_remote)?,
        [
            check(args.enroll_bind(), "--enroll-bind")?,
            check(args.worker_bind(), "--worker-bind")?,
            check(args.worker_enroll_bind(), "--worker-enroll-bind")?,
        ],
    ))
}

/// Parses `addr` for `flag` and refuses a non-loopback address without `--allow-remote`.
pub(super) fn checked_addr(
    addr: &str,
    flag: &str,
    allow_remote: bool,
) -> Result<SocketAddr, String> {
    let parsed: SocketAddr = addr
        .parse()
        .map_err(|e| format!("invalid {flag} address {addr:?}: {e}"))?;
    if !parsed.ip().is_loopback() && !allow_remote {
        return Err(format!(
            "refusing to bind non-loopback address {parsed} ({flag}) without --allow-remote -- exposing this \
             server beyond localhost must be explicit (see --help)"
        ));
    }
    Ok(parsed)
}

/// `explicit` if given, else `base`'s host with the port `offset` higher (port `0` --
/// an ephemeral port -- stays `0`), then [`checked_addr`].
pub(super) fn derived_addr(
    explicit: Option<&str>,
    base: SocketAddr,
    offset: u16,
    flag: &str,
    allow_remote: bool,
) -> Result<SocketAddr, String> {
    let addr = if let Some(explicit) = explicit {
        explicit.to_string()
    } else {
        let port = if base.port() == 0 {
            0
        } else {
            base.port().checked_add(offset).ok_or_else(|| {
                format!(
                    "{flag}: port {} + {offset} overflows; pass {flag} explicitly",
                    base.port()
                )
            })?
        };
        SocketAddr::new(base.ip(), port).to_string()
    };
    checked_addr(&addr, flag, allow_remote)
}

/// The transport half of the startup log line.
pub(super) fn transport_summary(transport: &tls::Transport) -> &'static str {
    match transport {
        tls::Transport::Tls { auth, .. } if !auth.trusts_any() => "mutual TLS, allowlist enforced",
        tls::Transport::Tls { .. } => "mutual TLS, ANY CA-signed client of the right role trusted",
        tls::Transport::Insecure => "PLAINTEXT, no TLS",
    }
}

#[cfg(test)]
mod tests {
    use super::{checked_listener_addrs, derived_addr};
    use crate::{
        cli::{self, Command, ServeArgs, WORKER_PORT_OFFSET},
        serve,
    };
    use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener};

    const FLAGS: [&str; 4] = [
        "--bind",
        "--enroll-bind",
        "--worker-bind",
        "--worker-enroll-bind",
    ];

    fn line(words: &[&str]) -> Vec<String> {
        words.iter().map(ToString::to_string).collect()
    }

    fn serve_args(words: &[&str]) -> ServeArgs {
        match cli::parse(&line(words)) {
            Ok(Command::Serve(args)) => *args,
            other => panic!("not a serve line: {words:?}: {other:?}"),
        }
    }

    /// Each listener flag takes an IPv4 or bracketed IPv6 address with a port, and the
    /// address reaches the listener it names.
    #[test]
    fn every_listener_flag_takes_an_ip_address_and_a_port() {
        let expected = [
            (
                "127.0.0.1:7878",
                SocketAddr::from((Ipv4Addr::LOCALHOST, 7878)),
            ),
            ("[::1]:7878", SocketAddr::from((Ipv6Addr::LOCALHOST, 7878))),
        ];
        for (text, parsed) in expected {
            for (at, flag) in FLAGS.into_iter().enumerate() {
                let args = serve_args(&["serve", flag, text]);
                let (bind, others) = checked_listener_addrs(&args).expect(flag);
                let all = [Some(bind), others[0], others[1], others[2]];
                assert_eq!(all[at], Some(parsed), "{flag} {text}");
                for (other, found) in all.iter().enumerate().skip(1) {
                    assert_eq!(found.is_some(), other == at, "{flag} {text}: {all:?}");
                }
            }
        }
    }

    /// A host name is refused by the start itself, naming the flag and the value,
    /// before the viewer port is bound (it is taken here, so a later check would fail on it).
    #[test]
    fn a_host_name_is_refused_for_every_listener_before_one_opens() {
        let taken = TcpListener::bind("127.0.0.1:0").expect("a loopback port");
        let bind = taken.local_addr().expect("a bound address").to_string();
        for flag in FLAGS {
            let mut words = vec!["serve", "--no-library"];
            if flag != "--bind" {
                words.extend(["--bind", bind.as_str()]);
            }
            words.extend([flag, "localhost:7878"]);
            let Err(error) = serve::start_headless(&serve_args(&words)) else {
                panic!("{flag} localhost:7878 started");
            };
            let named = format!("invalid {flag} address \"localhost:7878\"");
            assert!(error.starts_with(&named), "{flag}: {error}");
        }
    }

    /// A derived listener address sits its offset above the base, an ephemeral port
    /// stays ephemeral, and a non-loopback address needs `--allow-remote`.
    #[test]
    fn derived_listener_addresses_keep_the_offset_and_the_remote_rule() {
        let base = SocketAddr::from((Ipv4Addr::LOCALHOST, 7878));
        let worker = derived_addr(None, base, WORKER_PORT_OFFSET, "--worker-bind", false);
        assert_eq!(worker, Ok(SocketAddr::from((Ipv4Addr::LOCALHOST, 7880))));
        let ephemeral = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
        let derived = derived_addr(None, ephemeral, 1, "--enroll-bind", false);
        assert_eq!(derived, Ok(ephemeral));
        let args = serve_args(&["serve", "--worker-bind", "0.0.0.0:7880"]);
        let error = checked_listener_addrs(&args).expect_err("not loopback");
        assert!(error.contains("--worker-bind"), "{error}");
        assert!(error.contains("--allow-remote"), "{error}");
    }

    /// Addresses a command dials may name a host.
    #[test]
    fn an_outgoing_address_may_name_a_host() {
        let claim = line(&[
            "cert",
            "claim",
            "--token",
            "t",
            "--addr",
            "coordinator.example:7879",
            "--out",
            "certs",
        ]);
        assert!(matches!(cli::parse(&claim), Ok(Command::CertClaim(_))));
        #[cfg(feature = "worker")]
        assert!(matches!(
            cli::parse(&line(&["join", "coordinator.example:7880"])),
            Ok(Command::Join(_))
        ));
    }
}
