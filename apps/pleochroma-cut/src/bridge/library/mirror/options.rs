//! Cut's side of the mirror-sync types: the shared crate's options, progress, outcome, handle
//! and transport trait, re-exported at their original paths, plus the pieces that need
//! Cut's own settings and connection types.
//!
//! The types themselves live in `pleochroma_library_mirror::options`; see that crate's doc
//! comment for the design. What stays here is [`mirror_source_id`] (the tag of a coordinator's
//! certificate authority as its `source_id`) and the [`LibraryTransport`] of [`LibrarySession`],
//! the one connection a sync holds, which reconnects once per request if it drops.

use crate::{
    bridge::{
        library::client::{LibraryClientError, LibrarySession, connection_lost},
        remote::rediscover::saved_authority,
    },
    settings::WorkerSettings,
};
use pleochroma_library_mirror::Failure;
pub use pleochroma_library_mirror::{
    LibraryTransport, MirrorHandle, MirrorOptions, MirrorOutcome, MirrorProgress,
};
use pleochroma_net::library::{LibraryRequest, LibraryResponse};

/// How a sync ended and which local entries it wrote, new and updated ones, in the order of the
/// writes.
#[derive(Debug, Clone)]
pub struct MirrorEnd {
    /// How the sync ended.
    pub outcome: MirrorOutcome,
    /// The local entries the sync wrote.
    pub written: Vec<i64>,
}

/// The `source_id` a mirror sync attributes every design to: the tag of the coordinator's
/// certificate authority, as on the phone. It reads a file, so call it on a worker.
///
/// # Errors
///
/// The sentence of [`saved_authority`].
pub fn mirror_source_id(worker: &WorkerSettings) -> Result<String, String> {
    let authority = saved_authority(&worker.cert_dir)?;
    Ok(pleochroma_library_mirror::source_id(&format!(
        "ca-{}",
        pleochroma_net::discovery::txt::ca_tag(&authority)
    )))
}

impl LibraryTransport for LibrarySession {
    type Error = LibraryClientError;

    fn request(&self, req: &LibraryRequest) -> Result<LibraryResponse, LibraryClientError> {
        // Resolves to `LibrarySession`'s own inherent `request` (inherent methods take
        // priority over a trait method of the same name) -- see that type's doc comment.
        self.request(req)
    }

    fn failure(error: &LibraryClientError) -> Failure {
        match error {
            LibraryClientError::Connect(_)
            | LibraryClientError::NoLibraryCapacity
            | LibraryClientError::Cancelled => Failure::Unreachable,
            LibraryClientError::Client(error) if connection_lost(error) => Failure::Dropped,
            LibraryClientError::Client(_) | LibraryClientError::WorkerError(_) => Failure::Request,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bridge::remote::remote_render::RemoteError;
    use pleochroma_net::{
        client::ClientError, framing::FramingError, messages::NetError,
        tls::test_pki::loopback_mtls,
    };
    use std::io::{self, ErrorKind};

    #[test]
    fn a_library_session_is_the_transport_of_a_sync() {
        const fn transport<T: LibraryTransport<Error = LibraryClientError>>() {}
        transport::<LibrarySession>();
    }

    #[test]
    fn the_source_id_names_the_certificate_authority_and_not_the_address() {
        let first = tempfile::tempdir().unwrap();
        let second = tempfile::tempdir().unwrap();
        let empty = tempfile::tempdir().unwrap();
        let _first_server = loopback_mtls(first.path());
        let _second_server = loopback_mtls(second.path());
        let id = |dir: &std::path::Path, address: &str| {
            mirror_source_id(&WorkerSettings {
                address: address.to_string(),
                cert_dir: dir.to_str().unwrap().to_string(),
                ..WorkerSettings::default()
            })
        };

        let at_first = id(first.path(), "10.0.0.5:9443").unwrap();
        assert_eq!(id(first.path(), "10.0.0.6:9443").unwrap(), at_first);
        let tag = at_first
            .strip_prefix("remote-library:ca-")
            .expect("keyed by the authority");
        assert_eq!(tag.len(), 16, "{tag}");
        assert!(
            tag.chars()
                .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c)),
            "{tag}"
        );
        assert_ne!(id(second.path(), "10.0.0.5:9443").unwrap(), at_first);
        assert_eq!(
            id(empty.path(), "10.0.0.5:9443"),
            Err("The saved certificate authority could not be read.".to_string())
        );
    }

    #[test]
    fn a_session_says_what_its_error_means() {
        let io = |kind: ErrorKind| {
            LibraryClientError::Client(ClientError::Net(NetError::Framing(FramingError::Io(
                io::Error::from(kind),
            ))))
        };
        let framing = |error: FramingError| {
            LibraryClientError::Client(ClientError::Net(NetError::Framing(error)))
        };
        let rows = [
            (
                LibraryClientError::Connect(RemoteError::Io(io::Error::from(
                    ErrorKind::ConnectionRefused,
                ))),
                Failure::Unreachable,
            ),
            (LibraryClientError::NoLibraryCapacity, Failure::Unreachable),
            (LibraryClientError::Cancelled, Failure::Unreachable),
            (framing(FramingError::TruncatedFrame), Failure::Dropped),
            (io(ErrorKind::ConnectionReset), Failure::Dropped),
            (
                framing(FramingError::FrameTooLarge { len: 9, max: 8 }),
                Failure::Request,
            ),
            (
                LibraryClientError::Client(ClientError::Net(NetError::LimitExceeded(
                    "x".to_string(),
                ))),
                Failure::Request,
            ),
            (
                LibraryClientError::WorkerError("x".to_string()),
                Failure::Request,
            ),
        ];
        for (error, expected) in rows {
            assert_eq!(
                <LibrarySession as LibraryTransport>::failure(&error),
                expected,
                "{error:?}"
            );
        }
    }
}
