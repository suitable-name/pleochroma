//! Where the extra names of the server certificate come from.
//!
//! One source: the settings' `extra_cert_names` (VPN names, DNS names, and the names of
//! `cert issue-server --host`/`--ip` when a settings file is given). The certificate is built
//! from those names plus the addresses the computer has now, so a name removed from the
//! settings is gone from the next certificate.
//!
//! Two bridges keep an operator's names from being lost on the way in:
//!
//! - [`configured_extra_names`] takes the operator's names out of the certificate that is on
//!   disk into the settings, once, at the first start that builds the certificate from the
//!   settings (the settings' `cert_names_imported` says it was done). A server certificate
//!   lists, besides the operator's names, the LAN addresses of every network the computer has
//!   been in; those are not imported ([`operator_names_in`]).
//! - [`remember_issued_names`] stores the names of `cert issue-server` in the settings file
//!   named by `--config`.
//!
//! A coordinator that runs without a settings file (a headless `serve` with no `--config`) has
//! nowhere else to keep names than the certificate itself, so there [`configured_extra_names`]
//! reads them from it each time.

use super::ServerFiles;
use crate::pki;
use pleochroma_net::tls;
use std::{net::IpAddr, path::Path};

/// Whether `ip` is an address a computer has by itself on a network.
///
/// That is a loopback, a private or a link-local address, so one that [`super::certificate_names`]
/// lists as long as the computer has it and that is not the operator's own name.
const fn is_local_network_address(ip: &IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            v4.is_loopback() || v4.is_private() || v4.is_link_local() || v4.is_unspecified()
        }
        IpAddr::V6(v6) => {
            let first = v6.segments()[0];
            v6.is_loopback()
                || v6.is_unspecified()
                || (first & 0xfe00) == 0xfc00
                || (first & 0xffc0) == 0xfe80
        }
    }
}

/// The names of the certificate at `cert_path` that are the operator's own.
///
/// Those are its DNS names except the fixed name and `localhost`, and its addresses except the
/// ones on a local network (those are the computer's own addresses, listed again for as long as
/// it has them). Empty when the certificate is missing or unreadable.
#[must_use]
pub fn operator_names_in(cert_path: &Path) -> Vec<String> {
    let Ok(chain) = tls::load_certs(cert_path) else {
        return Vec::new();
    };
    let Some((hosts, ips)) = chain
        .first()
        .and_then(|leaf| pki::role::subject_alt_names(leaf.as_ref()).ok())
    else {
        return Vec::new();
    };
    let (hosts, ips) = operator_names(&hosts, &ips);
    hosts
        .into_iter()
        .chain(ips.iter().map(ToString::to_string))
        .collect()
}

/// The operator's own names among a certificate's `hosts` and `ips` (see [`operator_names_in`]).
fn operator_names(hosts: &[String], ips: &[IpAddr]) -> (Vec<String>, Vec<IpAddr>) {
    let hosts = hosts
        .iter()
        .filter(|host| {
            !host.eq_ignore_ascii_case(tls::COORDINATOR_TLS_NAME)
                && !host.eq_ignore_ascii_case("localhost")
        })
        .cloned()
        .collect();
    let ips = ips
        .iter()
        .filter(|ip| !is_local_network_address(ip))
        .copied()
        .collect();
    (hosts, ips)
}

/// Whether the DER certificate lists exactly the operator's names `extra_names` asks for: every
/// extra name (and the fixed ones), and no operator name that `extra_names` does not hold. The
/// addresses of local networks are left out of the comparison: a certificate keeps the address
/// of a network the computer has left until the next reissue, which is harmless. A certificate
/// that cannot be parsed does not match.
pub(super) fn lists_the_extra_names(der: &[u8], extra_names: &[String]) -> bool {
    let Ok((hosts, ips)) = pki::role::subject_alt_names(der) else {
        return false;
    };
    let (want_hosts, want_ips) = super::certificate_names(&[], extra_names);
    let all_wanted_listed = want_hosts
        .iter()
        .all(|want| hosts.iter().any(|host| host.eq_ignore_ascii_case(want)))
        && want_ips.iter().all(|want| ips.contains(want));
    let (own_hosts, own_ips) = operator_names(&hosts, &ips);
    all_wanted_listed
        && own_hosts.iter().all(|host| {
            want_hosts
                .iter()
                .any(|want| want.eq_ignore_ascii_case(host))
        })
        && own_ips.iter().all(|ip| want_ips.contains(ip))
}

/// The extra names the server certificate of this start lists.
///
/// With a settings file loaded: the settings' names, after the old certificate's operator names
/// were imported once. Without one: the operator names of the certificate in `files` (see the
/// module docs).
#[must_use]
pub fn configured_extra_names(files: &ServerFiles) -> Vec<String> {
    if crate::settings::settings_file().is_none() {
        return operator_names_in(&files.cert);
    }
    import_once(&files.cert);
    crate::settings::with_current(|settings| settings.extra_cert_names.clone())
}

/// Takes the operator names of the certificate at `cert_path` into the settings, unless that was
/// done before. A failure is logged and leaves the settings as they were (the next start tries
/// again).
fn import_once(cert_path: &Path) {
    if crate::settings::with_current(|settings| settings.sharing.cert_names_imported) {
        return;
    }
    let found = operator_names_in(cert_path);
    let mut left_out = 0;
    let saved = crate::settings::update(|settings| {
        left_out = settings.add_cert_names(&found);
        settings.sharing.cert_names_imported = true;
    });
    match saved {
        Ok(()) if left_out == 0 => {}
        Ok(()) => tracing::warn!(
            "pleochroma-worker: {left_out} name(s) of the old server certificate could not be taken into the settings (not valid, or over the limit of extra names); add them in Settings to keep them"
        ),
        Err(error) => tracing::warn!(
            "pleochroma-worker: could not take the names of the server certificate into the settings ({error}); they are dropped at the next reissue unless added in Settings"
        ),
    }
}

/// Stores the names `cert issue-server` was given (`hosts` and `ips`) in the settings file at
/// `config`, so the certificate built later from the settings lists them too.
///
/// # Errors
///
/// A message in plain words when the settings cannot be saved, or when some of the names are not
/// valid or do not fit under the limit of extra names (the others are saved).
pub fn remember_issued_names(
    config: &Path,
    hosts: &[String],
    ips: &[IpAddr],
) -> Result<(), String> {
    if let Some(notice) = crate::settings::init(config.to_path_buf()).notice {
        tracing::warn!("{notice}");
    }
    let names: Vec<String> = hosts
        .iter()
        .cloned()
        .chain(ips.iter().map(ToString::to_string))
        .collect();
    let mut left_out = 0;
    crate::settings::update(|settings| left_out = settings.add_cert_names(&names))?;
    if left_out == 0 {
        Ok(())
    } else {
        Err(format!(
            "{left_out} of the names could not be saved in {}: they are not valid, or the settings already hold the most extra names a certificate may carry. The certificate lists them now, but a later reissue drops them.",
            config.display()
        ))
    }
}
