//! The certificate part of `serve`'s start: the transport, the address watch that swaps the
//! server certificate when the LAN addresses change, and the network announcement part.

use super::{SettingsSink, access_glue::Discovery, lifecycle::Lifecycle, live_access, tls};
use crate::{cli::ServeArgs, control::events::EventHub};
use pleochroma_net::admin::status::CoordinatorEvent;
use std::{net::SocketAddr, sync::Arc};

/// What the address watch needs, held back until the viewer port is bound (the discovery
/// announcement names that port).
pub(super) struct WatchParts {
    certificate: Arc<crate::certs::SwappableCert>,
    /// The `--cert` and `--key` files (or the defaults next to `--ca`) the watch reissues.
    files: crate::certs::ServerFiles,
    /// The extra names every certificate of this run lists (from the settings, see
    /// [`crate::certs::configured_extra_names`]).
    extra_names: Vec<String>,
}

/// The server-certificate part of start-up: reissues a certificate that lacks the fixed
/// name and builds the transport. With TLS it also returns the pieces of the address watch
/// that reissues and swaps the certificate when the LAN addresses change;
/// [`start_address_watch`] starts it once the viewer port is bound.
pub(super) fn prepare_transport(
    args: &ServeArgs,
    bind_addr: SocketAddr,
    sink: SettingsSink,
) -> Result<(tls::Transport, Option<WatchParts>), String> {
    // The files the coordinator really runs with: `--cert` and `--key`, not a guess next to
    // `--ca`.
    let files = crate::certs::ServerFiles::from_args(args);
    // One source for every certificate of this run: a saved coordinator's settings (the old
    // certificate's operator names are taken into them once, before anything is reissued); a
    // headless one writes no settings and keeps the names of the certificate it finds.
    let extra_names = match (&files, sink) {
        (Some(files), SettingsSink::Saved) if !args.insecure_no_tls() => {
            crate::certs::configured_extra_names(files)
        }
        (Some(files), SettingsSink::LiveOnly) if !args.insecure_no_tls() => {
            crate::certs::operator_names_in(&files.cert)
        }
        _ => Vec::new(),
    };
    if !args.insecure_no_tls()
        && let Some(files) = &files
        && let Err(error) = crate::certs::migrate_server_certificate(
            files,
            &extra_names,
            &pleochroma_net::netinfo::lan_ipv4(),
        )
    {
        tracing::warn!(
            "pleochroma-worker serve: could not reissue the server certificate with the fixed name ({error})"
        );
    }
    let (transport, certificate) = tls::build_transport_with_cert(args, bind_addr)?;
    let watch = certificate
        .zip(files)
        .map(|(certificate, files)| WatchParts {
            certificate,
            files,
            extra_names,
        });
    Ok((transport, watch))
}

/// Starts the certificate address watch. Returns the watch and the slot the network
/// announcement lives in, empty here: the announcement starts after the viewer accept loop runs.
///
/// The slot is shared with the Announce switch ([`live_access`]), which fills and empties it
/// while the coordinator runs; the swap hook, wrapped with
/// [`crate::certs::announcing_slot_hook`], announces the new addresses of whatever the slot holds.
/// Shutdown empties the slot (the announcement ends with its goodbye). Address changes are also
/// published as events.
///
/// The discovery setting comes from [`crate::control::status::discovery_setting`], not from
/// `ServeArgs`: `ServeArgs` mirrors the command line, which has no discovery flag. It is off
/// without a loaded settings file and for a loopback `viewer` address.
fn start_address_watch(
    parts: WatchParts,
    hub: &EventHub,
) -> (crate::certs::AddressWatch, crate::certs::AnnouncerSlot) {
    // The slot starts empty: the announcement starts only once the viewer accept loop runs
    // (see `Access::start_announcement`), so nobody is told about a port nothing serves yet.
    let slot: crate::certs::AnnouncerSlot = Arc::new(std::sync::Mutex::new(None));
    let events = hub.clone();
    let base: crate::certs::SwapHook = Arc::new(move |swap| {
        if swap.certificate_replaced {
            tracing::info!(
                "pleochroma-worker serve: server certificate replaced, now listing {} address(es)",
                swap.addresses.len()
            );
        } else {
            tracing::info!(
                "pleochroma-worker serve: the address set changed to {} address(es); the server \
                 certificate already lists them and stays",
                swap.addresses.len()
            );
        }
        let addresses: Vec<String> = swap.addresses.iter().map(ToString::to_string).collect();
        if swap.certificate_replaced {
            events.publish(&CoordinatorEvent::CertificateSwapped {
                addresses: addresses.clone(),
            });
        }
        events.publish(&CoordinatorEvent::AddressesChanged { addresses });
    });
    let hook = crate::certs::announcing_slot_hook(base, Arc::clone(&slot));
    let watch = crate::certs::AddressWatch::start(crate::certs::CertificateRefresh::new(
        parts.files,
        parts.extra_names,
        parts.certificate,
        hook,
    ));
    (watch, slot)
}

/// Starts the address watch and installs the announcement part; returns whether the discovery
/// setting asks for an announcement (a loopback coordinator has nobody to announce to).
pub(super) fn start_discovery(
    parts: WatchParts,
    args: &ServeArgs,
    viewer_addr: SocketAddr,
    discovery: Discovery,
    hub: &EventHub,
    lifecycle: &Lifecycle,
) -> bool {
    let (watch, slot) = start_address_watch(parts, hub);
    lifecycle.set_watch(watch);
    let plan = discovery.plan(viewer_addr.ip().is_loopback());
    lifecycle
        .access()
        .install_announce(live_access::AnnouncePart {
            slot,
            ca: args.ca.clone(),
            port: viewer_addr.port(),
            loopback: plan.loopback,
            factory: plan.factory,
        });
    plan.wanted
}
