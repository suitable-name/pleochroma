//! The handshake messages: `-> HELLO` / `<- WELCOME`.
//!
//! [`Welcome`] is where a worker honestly advertises what it can actually do --
//! [`Welcome::render`] is `Some` iff this build has active render capacity, `None` for
//! a library-only worker. A client must check this BEFORE ever sending a
//! `RenderRequest`: on a library-only build, that message type doesn't even exist, so
//! sending one anyway fails to decode rather than being gracefully refused.
//! [`Welcome::library`] is the mirror-image signal for the library protocol, kept
//! explicit (rather than assumed always-true) so a future build that can disable it
//! doesn't need a breaking `Welcome` change. [`Welcome::tilt_curves`] follows the same
//! pattern for `TILT_CURVES` -- checked before ever sending a `TiltCurvesRequest`.
//!
//! # `build_hash` vs `source_hash`
//!
//! Both [`Hello`] and [`Welcome`] carry two independent `pleochroma` identity fields --
//! see `crate::handshake`'s module doc comment. [`crate::handshake::verify_compatible`]
//! refuses on `build_hash`; `source_hash` never refuses a pairing, but a difference between two
//! known values is logged and reported by [`crate::handshake::source_hashes_differ`].
//!
//! # Roles
//!
//! [`Hello::role`] says who is dialing: a [`PeerRole::Viewer`] (the GUI, or a coordinator
//! acting as a viewer toward nobody) wants to send requests; a [`PeerRole::Worker`] is a
//! render node dialing OUT to a coordinator (`pleochroma-worker join`) and, after the
//! handshake, answers the coordinator's requests instead of sending its own. A worker
//! Hello carries its [`RenderCapability`] in [`Hello::capability`]; a coordinator that
//! accepts it replies with [`Welcome::registration`] set. A server that does not accept
//! joining workers refuses a worker Hello with an `ErrorMsg` in place of `WELCOME`.
//! [`PeerRole::Monitor`] and [`PeerRole::Admin`] (protocol 45) are remote administration
//! clients; like a viewer they carry no capability.
//!
//! # The first three fields are the version-probe prefix
//!
//! `protocol_version`, `build_hash`, `source_hash` are, and must stay, the first three
//! fields of both [`Hello`] and [`Welcome`], in that order: they are exactly a v12/v13
//! `HELLO`, so a peer can always decode that prefix (see
//! [`crate::handshake::read_hello`]) and report a clear version mismatch instead of a
//! postcard decode error, whichever side is older.

use super::encoding::PayloadEncoding;
use serde::{Deserialize, Serialize};

/// Who sent a [`Hello`] -- see the module doc comment's "Roles" section. Variant order
/// is wire-load-bearing; append only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PeerRole {
    /// A viewer (the GUI): sends requests, reads replies.
    Viewer,
    /// A render worker joining a coordinator: dials out, then serves the coordinator's
    /// requests on the same connection.
    Worker,
    /// A read-only remote administration client (wire byte 2): may read the coordinator's
    /// status and change nothing.
    Monitor,
    /// A remote administration client (wire byte 3): may read the status and change
    /// the coordinator's settings.
    Admin,
}

/// `-> HELLO`: a client's opening message, identifying its protocol version and
/// `pleochroma` build, its role, and which payload encodings it can decode.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hello {
    /// This peer's [`super::PROTOCOL_VERSION`]. Must stay the first field (module doc).
    pub protocol_version: u16,
    /// A hash of `pleochroma`'s crate VERSION -- see [`crate::handshake::local_build_hash`].
    pub build_hash: [u8; 8],
    /// A content hash of `pleochroma`'s actual source tree -- see
    /// [`crate::handshake::local_source_hash`]. `crate::handshake::UNKNOWN_BUILD_HASH`
    /// when this side has no `pleochroma` build to report (a library-only build) or
    /// its source hash could not be established.
    pub source_hash: [u8; 8],
    /// Who is dialing -- see the module doc comment's "Roles" section.
    pub role: PeerRole,
    /// `Some` iff [`Self::role`] is [`PeerRole::Worker`]: what the joining worker can
    /// render. A server rejects a Hello whose role and capability disagree
    /// ([`Self::role_is_consistent`]).
    pub capability: Option<RenderCapability>,
    /// The payload encodings this peer can DECODE, in its own order of preference
    /// (informational; the server's preference decides). `Raw` is always implicitly
    /// accepted. See `super::encoding`'s module doc comment.
    pub accept_encodings: Vec<PayloadEncoding>,
    /// The batch credits the sender grants: what a joined worker's batch session admits.
    ///
    /// Viewers, monitors and admins send 0. A coordinator reads it only from a Worker HELLO
    /// and ignores it otherwise. A trailing field (protocol 48): the zoning marker still
    /// follows the whole struct.
    pub batch_credits: u16,
    /// `render` builds only: whether this peer speaks the zoning extension. NOT part of the
    /// postcard layout (`serde(skip)`): it travels as a trailing marker that
    /// [`super::write_hello_message`] appends after the encoded struct and
    /// [`super::hello_from_bytes`] strips again -- see `super::zoning`'s module doc comment
    /// for why a peer without it ignores it. Always `false` out of [`Self::viewer`].
    #[cfg(feature = "render")]
    #[serde(skip)]
    pub zoning: bool,
}

impl Hello {
    /// A viewer `HELLO` carrying just a build identity, accepting this build's
    /// [`PayloadEncoding::default_accept_list`].
    #[must_use]
    pub fn viewer(protocol_version: u16, build_hash: [u8; 8], source_hash: [u8; 8]) -> Self {
        Self {
            protocol_version,
            build_hash,
            source_hash,
            role: PeerRole::Viewer,
            capability: None,
            accept_encodings: PayloadEncoding::default_accept_list(),
            batch_credits: 0,
            #[cfg(feature = "render")]
            zoning: false,
        }
    }

    /// Whether [`Self::role`] and [`Self::capability`] agree: a worker must report its
    /// capability, every other role must not report one.
    #[must_use]
    pub const fn role_is_consistent(&self) -> bool {
        matches!(
            (self.role, &self.capability),
            (PeerRole::Viewer | PeerRole::Monitor | PeerRole::Admin, None)
                | (PeerRole::Worker, Some(_))
        )
    }
}

/// Which compute backend a worker is rendering on, reported in [`RenderCapability`].
/// Variant order is wire-load-bearing; append only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Backend {
    /// The CPU tracer on `threads` threads.
    Cpu {
        /// Worker threads the CPU tracer uses.
        threads: u32,
    },
    /// The GPU megakernel on the named adapter.
    Gpu {
        /// The adapter's human-readable label.
        adapter: String,
    },
    /// A coordinator fanning requests out over joined workers. To a viewer it
    /// looks like one fast worker; these counts are for its "served by" line.
    Coordinator {
        /// Joined workers currently registered.
        workers: u32,
        /// Total CPU tracer threads across the coordinator's own lane and its workers.
        threads: u32,
        /// Total GPU adapters across the coordinator's own lane and its workers.
        gpus: u32,
    },
}

/// The render half of [`Welcome`], present only when this worker has active render capacity.
///
/// The worker must also have been built with it -- see [`Welcome::render`]. Also what a
/// joining worker reports in [`Hello::capability`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RenderCapability {
    /// Which engine serves requests.
    pub backend: Backend,
    /// The largest `width * height` this worker is willing to render in one `RENDER`
    /// request.
    pub max_pixels: u32,
    /// This worker's cadence FLOOR, in milliseconds -- the fastest `StreamConfig::cadence_ms`
    /// it can usefully attempt. Purely advisory: a client may request a smaller
    /// `cadence_ms` anyway (rate-limited naturally by delta coalescing under
    /// backpressure), but a viewer UI can use this to grey out unreachable values.
    pub min_cadence_ms: u32,
    /// Whether this server renders scenes lit by an HDR panorama
    /// (`SceneEnvironment::Hdr`), fetching the map's bytes with `NEED_ASSET` when it lacks
    /// them. A viewer sends an HDR scene only to a server advertising `true`; anything
    /// else keeps HDR scenes local.
    pub hdr: bool,
}

/// What a coordinator hands a joining worker in [`Welcome::registration`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkerRegistration {
    /// The coordinator-assigned id for this worker connection, unique per coordinator
    /// process lifetime; for logs and diagnostics.
    pub worker_id: u32,
}

/// `<- WELCOME`: a worker's reply to `HELLO`, identifying itself and honestly
/// advertising what it can actually do -- see the module doc comment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Welcome {
    /// See [`Hello::protocol_version`]. Must stay the first field (module doc).
    pub protocol_version: u16,
    /// See [`Hello::build_hash`].
    pub build_hash: [u8; 8],
    /// See [`Hello::source_hash`].
    pub source_hash: [u8; 8],
    /// `Some` iff this worker can accept a `RenderRequest` right now -- check this
    /// before ever sending one. See the module doc comment.
    pub render: Option<RenderCapability>,
    /// Whether this worker serves the read-only design-library protocol
    /// (`super::super::library`). Always `true` in current builds; it is a field so that a
    /// build can turn the protocol off without a breaking `Welcome` change.
    pub library: bool,
    /// `true` iff this worker can accept a `TiltCurvesRequest` right now -- check this
    /// before ever sending one, exactly as [`Self::render`] gates `RenderRequest`.
    ///
    /// Equal to `render.is_some()` while both share the same feature gate. It is kept as
    /// its own field, mirroring [`Self::library`], so that a worker which decouples
    /// `TILT_CURVES` from render capacity needs no breaking `Welcome` change.
    pub tilt_curves: bool,
    /// `Some` only in a coordinator's reply to a [`PeerRole::Worker`] Hello; `None` for
    /// every viewer.
    pub registration: Option<WorkerRegistration>,
    /// The payload encoding this server negotiated for the connection
    /// (`super::encoding::negotiate`): its default, not a cap. Each FRAME/PREVIEW header
    /// names its own encoding, which may be `Raw` for an incompressible payload, and a
    /// sender that adapts to the link speed (`super::adaptive`) may use any encoding the
    /// receiver announced in its `HELLO`. The side that sent the `HELLO` gets no accept list
    /// back, so a frame it sends uses `Raw` or this encoding's family (see
    /// `super::adaptive::encodings_after_welcome`).
    pub payload_encoding: PayloadEncoding,
    /// Batch credits (protocol 47); a trailing field.
    ///
    /// The worker accepts up to that many outstanding items across all of the connection's
    /// batches, whatever the batch count (see `super::batch`). A server that serves no batches
    /// advertises `0`. Since protocol 48 a coordinator's grant covers all its machines: its
    /// joined workers and its own lane.
    pub batch_credits: u16,
    /// `render` builds only: whether this worker accepts [`super::ZoningPayload`] messages.
    /// NOT part of the postcard layout (`serde(skip)`): it travels as a trailing marker
    /// ([`super::write_welcome_message`], [`super::split_welcome_tail`]) that a worker
    /// appends ONLY in reply to a `HELLO` that carried the marker itself, so a peer without
    /// the extension never receives a byte it does not already expect. A coordinator
    /// advertises it as well and forwards the zones to the worker that renders the request.
    #[cfg(feature = "render")]
    #[serde(skip)]
    pub zoning: bool,
}

impl Welcome {
    /// A `WELCOME` carrying this build's [`super::PROTOCOL_VERSION`].
    ///
    /// Every literal outside this crate goes through here so the `render`-only `zoning` field
    /// is set (to `false`) in whichever feature combination the crate was built with; a
    /// caller that advertises zoning overwrites it afterwards, and a worker that grants batch
    /// credits sets [`Self::batch_credits`] the same way (it starts at `0`).
    #[must_use]
    pub const fn new(
        build_hash: [u8; 8],
        source_hash: [u8; 8],
        render: Option<RenderCapability>,
        library: bool,
        tilt_curves: bool,
        registration: Option<WorkerRegistration>,
        payload_encoding: PayloadEncoding,
    ) -> Self {
        Self {
            protocol_version: super::PROTOCOL_VERSION,
            build_hash,
            source_hash,
            render,
            library,
            tilt_curves,
            registration,
            payload_encoding,
            batch_credits: 0,
            #[cfg(feature = "render")]
            zoning: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        super::{
            PROTOCOL_VERSION,
            codec::{read_message, write_message},
        },
        *,
    };

    fn round_trip<T>(msg: &T) -> T
    where
        T: Serialize + serde::de::DeserializeOwned,
    {
        let mut buf = Vec::new();
        write_message(&mut buf, msg).unwrap();
        let mut cursor = std::io::Cursor::new(buf);
        read_message(&mut cursor).unwrap()
    }

    fn cpu_capability() -> RenderCapability {
        RenderCapability {
            backend: Backend::Cpu { threads: 16 },
            max_pixels: 8_294_400,
            min_cadence_ms: 100,
            hdr: true,
        }
    }

    #[test]
    fn hello_round_trips_for_both_roles() {
        let viewer = Hello::viewer(PROTOCOL_VERSION, [1, 2, 3, 4, 5, 6, 7, 8], [8; 8]);
        assert_eq!(round_trip(&viewer), viewer);
        assert!(viewer.role_is_consistent());

        let worker = Hello {
            role: PeerRole::Worker,
            capability: Some(cpu_capability()),
            accept_encodings: vec![PayloadEncoding::ShuffleLz4, PayloadEncoding::Raw],
            batch_credits: 12,
            ..viewer
        };
        assert_eq!(round_trip(&worker), worker);
        assert!(worker.role_is_consistent());
    }

    #[test]
    fn role_and_capability_must_agree() {
        let mut hello = Hello::viewer(PROTOCOL_VERSION, [1; 8], [2; 8]);
        hello.capability = Some(cpu_capability());
        assert!(
            !hello.role_is_consistent(),
            "a viewer reporting a capability"
        );
        hello.role = PeerRole::Worker;
        hello.capability = None;
        assert!(!hello.role_is_consistent(), "a worker without a capability");
    }

    #[test]
    fn welcome_round_trips_every_backend_variant_and_registration() {
        for backend in [
            Backend::Cpu { threads: 16 },
            Backend::Gpu {
                adapter: "RTX 4090".to_string(),
            },
            Backend::Coordinator {
                workers: 3,
                threads: 48,
                gpus: 2,
            },
        ] {
            for (registration, hdr) in [
                (None, false),
                (Some(WorkerRegistration { worker_id: 42 }), true),
            ] {
                let welcome = Welcome {
                    protocol_version: PROTOCOL_VERSION,
                    build_hash: [9; 8],
                    source_hash: [10; 8],
                    render: Some(RenderCapability {
                        backend: backend.clone(),
                        max_pixels: 8_294_400,
                        min_cadence_ms: 100,
                        hdr,
                    }),
                    library: true,
                    tilt_curves: true,
                    registration,
                    payload_encoding: PayloadEncoding::DEFAULT_ZSTD,
                    batch_credits: 12,
                    #[cfg(feature = "render")]
                    zoning: false,
                };
                assert_eq!(round_trip(&welcome), welcome);
            }
        }
    }

    #[test]
    fn welcome_round_trips_a_library_only_worker_with_no_render_capability() {
        let welcome = Welcome {
            protocol_version: PROTOCOL_VERSION,
            build_hash: [9; 8],
            source_hash: [10; 8],
            render: None,
            library: true,
            tilt_curves: false,
            registration: None,
            payload_encoding: PayloadEncoding::Raw,
            batch_credits: 0,
            #[cfg(feature = "render")]
            zoning: false,
        };
        let decoded = round_trip(&welcome);
        assert_eq!(welcome, decoded);
        assert!(decoded.render.is_none());
        assert!(decoded.library);
        assert!(!decoded.tilt_curves);
    }

    /// The exact postcard bytes of a `HELLO` and a `WELCOME`, written by hand from the
    /// layout (varint `u16`, raw `[u8; 8]`, enum index, `Option` tag, `Vec` length). Runs in
    /// every build: the zoning capability marker is a trailing extension written only by
    /// the zoning-aware writers, so the plain `write_message` bytes -- which is what a
    /// peer without the extension sends and expects -- never change, with or without the
    /// `render` feature.
    #[test]
    fn hello_and_welcome_bytes_are_the_pre_zoning_layout() {
        let mut hello = Hello::viewer(PROTOCOL_VERSION, [1, 2, 3, 4, 5, 6, 7, 8], [8; 8]);
        hello.accept_encodings = vec![PayloadEncoding::Raw];
        // The first byte is `PROTOCOL_VERSION` as a varint (53 = 0x35, one byte below 128).
        let mut expected_hello = vec![0x35, 1, 2, 3, 4, 5, 6, 7, 8];
        expected_hello.extend_from_slice(&[8; 8]);
        // role Viewer, capability None, one accepted encoding (Raw), then the trailing
        // `batch_credits` (varint 0).
        expected_hello.extend_from_slice(&[0x00, 0x00, 0x01, 0x00, 0x00]);
        assert_eq!(PROTOCOL_VERSION, 53, "the hand-written bytes assume v53");
        assert_eq!(postcard::to_allocvec(&hello).unwrap(), expected_hello);

        let welcome = Welcome {
            protocol_version: PROTOCOL_VERSION,
            build_hash: [9; 8],
            source_hash: [10; 8],
            render: None,
            library: true,
            tilt_curves: false,
            registration: None,
            payload_encoding: PayloadEncoding::Raw,
            batch_credits: 0,
            #[cfg(feature = "render")]
            zoning: false,
        };
        let mut expected_welcome = vec![0x35];
        expected_welcome.extend_from_slice(&[9; 8]);
        expected_welcome.extend_from_slice(&[10; 8]);
        // render None, library true, tilt_curves false, registration None, encoding Raw,
        // then the trailing `batch_credits` (varint 0).
        expected_welcome.extend_from_slice(&[0x00, 0x01, 0x00, 0x00, 0x00, 0x00]);
        assert_eq!(postcard::to_allocvec(&welcome).unwrap(), expected_welcome);
    }

    /// `batch_credits` is the last postcard field: a nonzero value is a trailing varint, and
    /// both `0` (no batches) and a granted value survive a round trip.
    #[test]
    fn welcome_v47_round_trips_batch_credits_zero_and_nonzero() {
        for credits in [0_u16, 1, 12, 127, 128, u16::MAX] {
            let welcome = Welcome::new(
                [9; 8],
                [10; 8],
                Some(cpu_capability()),
                true,
                true,
                None,
                PayloadEncoding::Raw,
            );
            let welcome = Welcome {
                batch_credits: credits,
                ..welcome
            };
            assert_eq!(welcome.protocol_version, PROTOCOL_VERSION);
            assert_eq!(round_trip(&welcome).batch_credits, credits);
            assert_eq!(round_trip(&welcome), welcome);
            let bytes = postcard::to_allocvec(&welcome).unwrap();
            let tail = postcard::to_allocvec(&credits).unwrap();
            assert!(bytes.ends_with(&tail), "credits {credits} trail the layout");
        }
    }

    /// A worker `HELLO` keeps its `batch_credits` and the zoning marker through the
    /// zoning-aware writer and `hello_from_bytes`: the marker follows the whole struct.
    #[cfg(feature = "render")]
    #[test]
    fn a_worker_hello_round_trips_batch_credits_with_the_zoning_marker() {
        for credits in [0_u16, 1, 12, 127, 128, u16::MAX] {
            let mut hello = Hello::viewer(PROTOCOL_VERSION, [3; 8], [4; 8]);
            hello.role = PeerRole::Worker;
            hello.capability = Some(cpu_capability());
            hello.batch_credits = credits;
            hello.zoning = true;
            let mut framed = Vec::new();
            crate::messages::write_hello_message(&mut framed, &hello).unwrap();
            let body = &framed[4..];
            let decoded = crate::messages::hello_from_bytes(body).unwrap();
            assert_eq!(decoded.batch_credits, credits);
            assert!(decoded.zoning, "credits {credits}");
            assert_eq!(decoded, hello);
        }
    }

    #[test]
    fn a_viewer_hello_grants_no_batch_credits() {
        let viewer = Hello::viewer(PROTOCOL_VERSION, [1; 8], [2; 8]);
        assert_eq!(viewer.batch_credits, 0);
    }

    /// Pins the `Backend`/`PeerRole` discriminants: variants are only appended, so the
    /// earlier ones (`Cpu`, `Gpu`, ...) keep their index.
    #[test]
    fn appended_enum_variants_keep_the_older_discriminants() {
        assert_eq!(
            postcard::to_allocvec(&Backend::Cpu { threads: 1 }).unwrap()[0],
            0
        );
        assert_eq!(
            postcard::to_allocvec(&Backend::Gpu {
                adapter: String::new()
            })
            .unwrap()[0],
            1
        );
        let coordinator = Backend::Coordinator {
            workers: 1,
            threads: 1,
            gpus: 0,
        };
        assert_eq!(postcard::to_allocvec(&coordinator).unwrap()[0], 2);
        assert_eq!(postcard::to_allocvec(&PeerRole::Viewer).unwrap(), [0]);
        assert_eq!(postcard::to_allocvec(&PeerRole::Worker).unwrap(), [1]);
        assert_eq!(postcard::to_allocvec(&PeerRole::Monitor).unwrap(), [2]);
        assert_eq!(postcard::to_allocvec(&PeerRole::Admin).unwrap(), [3]);
    }

    #[test]
    fn hello_round_trips_for_monitor_and_admin() {
        for role in [
            PeerRole::Viewer,
            PeerRole::Worker,
            PeerRole::Monitor,
            PeerRole::Admin,
        ] {
            let mut hello = Hello::viewer(PROTOCOL_VERSION, [3; 8], [4; 8]);
            hello.role = role;
            if role == PeerRole::Worker {
                hello.capability = Some(cpu_capability());
            }
            assert!(hello.role_is_consistent(), "{role:?}");
            assert_eq!(round_trip(&hello), hello, "{role:?}");
        }
        let mut admin = Hello::viewer(PROTOCOL_VERSION, [3; 8], [4; 8]);
        admin.role = PeerRole::Admin;
        admin.capability = Some(cpu_capability());
        assert!(
            !admin.role_is_consistent(),
            "an admin reporting a capability"
        );
    }
}
