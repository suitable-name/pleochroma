//! Everything specific to talking to a remote `pleochroma-worker`: claiming a one-time
//! enrollment token ([`enroll`]) or a pairing link ([`pair`]), the saved address list and
//! how the coordinator is verified ([`route`]), finding a moved coordinator again
//! ([`rediscover`]), owning the mutual-TLS socket and driving one render
//! request against it ([`remote_render`]), the preview-then-handoff state machine that
//! decides when a live viewport brings a remote worker in ([`handoff`]), the live
//! viewport's per-epoch remote chunk lane ([`live_lane`]), the one rule deciding
//! whether a remote worker may render a scene at all ([`guard`]), and loaded HDR maps as
//! content-addressed protocol assets ([`hdr_asset`]). Distinct from
//! [`super::render_thread`] (the local render loop) and [`super::export_thread`]'s own
//! export-specific remote dispatch.

pub mod enroll;
pub mod frame_accumulator;
pub mod guard;
#[cfg(test)]
pub mod guard_fixtures;
pub mod handoff;
pub mod hdr_asset;
pub mod live_lane;
#[cfg(test)]
pub mod lossy_peer;
pub mod pair;
pub mod rediscover;
pub mod remote_render;
pub mod route;
#[cfg(test)]
pub mod scripted_peer;

pub use guard::{
    LiveDispatch, RemoteRefusal, inclusions_refusal, live_remote_dispatch, remote_can_render,
    zoned_scene_refusal,
};

#[cfg(test)]
mod tests {
    use super::{
        enroll::claim_error_message,
        guard::RemoteRefusal,
        pair::{claim_error_words, link_error_words, read_pairing_link},
    };
    use pleochroma_net::{
        enroll::{ClaimAnyError, ClaimError},
        messages::PeerRole,
        pairing::{PairingLink, PairingLinkError},
    };
    use std::io;

    fn claim_errors() -> [ClaimError; 9] {
        let addr = || "10.0.0.5:7879".to_owned();
        let source = || io::Error::other("refused");
        [
            ClaimError::InvalidToken(pleochroma_net::token::decode("nope").unwrap_err()),
            ClaimError::InvalidAddr("refused".to_owned()),
            ClaimError::Connect {
                addr: addr(),
                source: source(),
            },
            ClaimError::Handshake {
                addr: addr(),
                source: source(),
            },
            ClaimError::CaFingerprintMismatch { addr: addr() },
            ClaimError::Protocol("refused".to_owned()),
            ClaimError::Refused,
            ClaimError::Rejected {
                reason: "refused".to_owned(),
            },
            ClaimError::UnexpectedResponse,
        ]
    }

    /// The computer this program renders on has one name in every message.
    #[test]
    fn no_message_of_the_remote_client_uses_a_second_name() {
        let mut texts = Vec::new();
        for refusal in [
            RemoteRefusal::HdrEnvironment,
            RemoteRefusal::HdrNotTransferable,
            RemoteRefusal::NoZoningSupport,
            RemoteRefusal::UnrepresentableInclusions,
            RemoteRefusal::PictureTooLarge,
        ] {
            texts.push(refusal.reason().to_owned());
            texts.push(refusal.live_note());
            texts.push(refusal.export_note());
        }
        texts.extend(
            [
                PairingLinkError::NotAPairingLink,
                PairingLinkError::TooLong,
                PairingLinkError::NeedsNewerVersion,
                PairingLinkError::MissingPart,
                PairingLinkError::RepeatedPart,
                PairingLinkError::UnknownRole,
                PairingLinkError::BadName,
                PairingLinkError::BadAddress,
                PairingLinkError::NotIpv4,
                PairingLinkError::NoAddress,
                PairingLinkError::TooManyAddresses,
                PairingLinkError::BadPort,
                PairingLinkError::MissingToken,
                PairingLinkError::BadToken,
                PairingLinkError::BadEncoding,
            ]
            .map(|error| link_error_words(error).to_owned()),
        );
        texts.extend(
            [
                ClaimAnyError::NoAddresses,
                ClaimAnyError::InvalidCode,
                ClaimAnyError::AllTimedOut,
                ClaimAnyError::Refused,
                ClaimAnyError::Unreachable,
                ClaimAnyError::WrongCoordinator,
                ClaimAnyError::CodeExpiredOrUsed,
                ClaimAnyError::Failed("refused".to_owned()),
            ]
            .iter()
            .map(claim_error_words),
        );
        texts.extend(claim_errors().iter().map(claim_error_message));
        for text in texts {
            assert!(!text.contains('`'), "{text}");
            let lower = text.to_lowercase();
            for second_name in ["worker", "the remote", "computer again"] {
                assert!(!lower.contains(second_name), "{text}");
            }
        }
    }

    #[test]
    fn the_texts_of_token_and_link_are_word_for_word() {
        let connect = claim_error_message(&ClaimError::Connect {
            addr: "studio:7879".into(),
            source: io::Error::other("refused"),
        });
        assert_eq!(
            connect,
            "Could not reach studio:7879: refused. Check the address and that the coordinator \
             is running."
        );
        assert!(
            claim_error_message(&ClaimError::CaFingerprintMismatch {
                addr: "studio:7879".into()
            })
            .contains("between you and the coordinator is impersonating it")
        );
        assert_eq!(
            claim_error_message(&ClaimError::UnexpectedResponse),
            "The coordinator gave an answer this version does not understand. It may run \
             another version of Pleochroma."
        );
        assert_eq!(
            link_error_words(PairingLinkError::BadName),
            "This pairing link has a name this app cannot use."
        );
        assert_eq!(
            link_error_words(PairingLinkError::NotAPairingLink),
            "This is not a Pleochroma pairing link. On the coordinator, choose Connect a \
             computer."
        );
        for (error, words) in [
            (
                ClaimAnyError::AllTimedOut,
                "The coordinator did not answer. Are both computers on the same network?",
            ),
            (
                ClaimAnyError::Refused,
                "The coordinator refused the connection. Is Pleochroma running there, with \
                 Connect a computer open?",
            ),
            (
                ClaimAnyError::Unreachable,
                "This computer cannot reach the coordinator. Are both on the same network?",
            ),
            (
                ClaimAnyError::WrongCoordinator,
                "A different coordinator answered than the one this code belongs to, so \
                 pairing was stopped.",
            ),
            (
                ClaimAnyError::NoAddresses,
                "The pairing link has no address to connect to. Show the code on the \
                 coordinator again.",
            ),
            (
                ClaimAnyError::InvalidCode,
                "That is not a valid pairing code. On the coordinator, choose Connect a \
                 computer.",
            ),
        ] {
            assert_eq!(claim_error_words(&error), words);
        }
        let monitor = PairingLink::new(
            PeerRole::Monitor,
            "Studio",
            vec!["10.0.0.5:7878".parse().expect("address")],
            7879,
            "GW1-AbCdEf-0123456789",
        )
        .build()
        .expect("a valid link");
        assert_eq!(
            read_pairing_link(&monitor).err().as_deref(),
            Some(
                "This code is for managing a coordinator, which this app cannot do. On the \
                 coordinator, choose Connect a computer."
            )
        );
    }
}
