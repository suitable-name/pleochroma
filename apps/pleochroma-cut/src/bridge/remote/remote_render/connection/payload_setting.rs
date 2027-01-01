//! The desktop's `payload_encoding` setting as the connection layer reads it, and the
//! per-connection [`PeerLink`] a contribution upload is sent through.
//!
//! The setting is applied once at startup (`gui::startup_settings`); the one-shot
//! connections of an export read it when they upload their share, so it needs no
//! plumbing through every request type.

use super::super::types::host_from_address;
use pleochroma_net::messages::{
    PayloadEncoding,
    adaptive::{AdaptiveEncoderPolicy, PayloadChoice, PeerLink, encodings_after_welcome},
};
use std::{
    net::IpAddr,
    sync::{Mutex, PoisonError},
};

/// The setting before the startup has applied the stored one.
const DEFAULT_CHOICE: PayloadChoice = PayloadChoice::Auto;

static CHOICE: Mutex<PayloadChoice> = Mutex::new(DEFAULT_CHOICE);

/// Applies the `payload_encoding` setting: how the viewer compresses the uploads it sends
/// a coordinator (`auto` follows the measured link speed).
pub fn set_payload_choice(choice: PayloadChoice) {
    *CHOICE.lock().unwrap_or_else(PoisonError::into_inner) = choice;
}

/// The current `payload_encoding` setting.
#[must_use]
pub fn payload_choice() -> PayloadChoice {
    *CHOICE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether `address` (`host:port`) names this machine.
fn is_loopback_address(address: &str) -> bool {
    let host = host_from_address(address);
    host.eq_ignore_ascii_case("localhost")
        || host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

/// How uploads to `address` are encoded under `choice`. The encodings it may pick are the
/// ones the coordinator's `WELCOME` allows (`negotiated` is its `payload_encoding`): that
/// encoding and `Raw`.
fn policy_for(
    address: &str,
    negotiated: PayloadEncoding,
    choice: PayloadChoice,
) -> AdaptiveEncoderPolicy {
    choice.policy(
        &encodings_after_welcome(negotiated),
        is_loopback_address(address),
    )
}

/// The link for one connection to the coordinator at `address`: keyed by that address (so
/// the next connection starts from this one's measured speed), following the current
/// setting.
#[must_use]
pub fn open_link(address: &str, negotiated: PayloadEncoding) -> PeerLink {
    PeerLink::new(address, policy_for(address, negotiated, payload_choice()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loopback_addresses_are_recognised_in_every_spelling() {
        for address in [
            "127.0.0.1:7878",
            "localhost:7878",
            "[::1]:7878",
            "LOCALHOST:1",
            "127.0.0.1",
            "localhost",
        ] {
            assert!(is_loopback_address(address), "{address}");
        }
        for address in [
            "10.0.0.5:7878",
            "coordinator.lan:7878",
            "[fe80::1]:7878",
            "localhost.example:7878",
            "",
        ] {
            assert!(!is_loopback_address(address), "{address}");
        }
    }

    #[test]
    fn the_setting_round_trips_and_defaults_to_auto() {
        assert_eq!(DEFAULT_CHOICE, PayloadChoice::Auto);
        let before = payload_choice();
        let fixed = PayloadChoice::Fixed(PayloadEncoding::ShuffleLz4);
        set_payload_choice(fixed);
        let read = payload_choice();
        set_payload_choice(before);
        assert_eq!(read, fixed);
    }

    #[test]
    fn an_upload_follows_the_choice_it_is_given_and_the_default_is_automatic() {
        assert_eq!(DEFAULT_CHOICE, PayloadChoice::Auto);
        assert_eq!(
            DEFAULT_CHOICE,
            crate::settings::model::AppSettings::default().payload_encoding
        );
        let fixed = PayloadChoice::Fixed(PayloadEncoding::ShuffleLz4);
        let policy = |address, choice| policy_for(address, PayloadEncoding::ShuffleLz4, choice);
        let remote = policy("10.0.0.5:7878", PayloadChoice::Auto);
        assert!(remote.is_adaptive());
        assert!(!remote.is_loopback());
        assert!(!policy("10.0.0.5:7878", fixed).is_adaptive());
        let local = policy("127.0.0.1:7878", PayloadChoice::Auto);
        assert!(local.is_adaptive());
        assert!(local.is_loopback());
    }
}
