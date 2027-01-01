//! Wire protocol for `pleochroma-worker`.
//!
//! It covers the read-only design-library sync protocol every build speaks, and
//! (optionally) offloading `pleochroma` spectral ray-sample computation to it as a
//! remote render worker.
//!
//! Types, codec, and framing, plus a few small pieces that touch the machine:
//! [`enroll::claim`] and `enroll::claim_any` open outbound `TcpStream`s to a worker's
//! enrollment listener (`claim_any` one per address, each on its own thread where the system
//! gives one); the key writer
//! behind [`tls::write_private_key_pem`] starts `whoami` and `icacls` on Windows; and, with
//! the `pairing` feature, `discovery` runs an mDNS responder and browser and `netinfo`
//! binds a UDP socket to find the default route. The crate runs no server and accepts no
//! connections. Everything else operates on an in-memory buffer, a `[u8]` slice, or a
//! generic `Read`/`Write`, so it is testable with `std::io::Cursor`.
//! `apps/pleochroma-worker` wires these to a real `TcpStream`/TLS connection.
//!
//! # The `render` feature
//!
//! Off by default. [`scene`] and `messages::RenderRequest`/`ClientMessage::RenderRequest`
//! need `pleochroma`'s resolved scene/material types; everything else ([`library`],
//! [`tls`], [`enroll`], [`token`], [`framing`], [`handshake`]) is always available,
//! `pleochroma`-free.
//!
//! # The `pairing` feature
//!
//! Off by default. Adds `pairing` (the `pleochroma://pair` link), `netinfo` (the machine's
//! LAN IPv4 addresses, default route first), `discovery` (mDNS announce and browse) and
//! `tls::client_config_fixed_name`, which verifies a coordinator against
//! [`tls::COORDINATOR_TLS_NAME`] whatever address was dialed. Every dialer in the apps
//! uses it.
//!
//! # The `compression` feature
//!
//! On by default. Adds the compressed payload encodings (`zstd`, `lz4_flex`) and the PNG
//! display codec (`png`). Without it the crate still speaks the full protocol but only
//! offers, accepts and decodes `PayloadEncoding::Raw` and raw RGBA8 display frames.
//!
//! # Why sample-index partitioning
//!
//! Samples are additive and order-independent, so a remote node's contribution is just
//! more terms in the viewer's `Vec<Vec3>` sum -- no per-tile stitching needed. Work
//! splits by SAMPLE INDEX rather than screen-space tile, since a gem only occupies part
//! of the frame and background pixels are nearly free to trace (tile partitioning would
//! load-balance badly). Relies on RNG seeds deriving from `hash_u32(pixel_index,
//! sample_number)` with decorrelated per-bounce streams. Additivity against
//! `trace_spectral_ray` itself is verified in `apps/pleochroma-worker`'s
//! `render_core` (its tests).
//!
//! # Modules
//!
//! - [`library`]: read-only design-library sync protocol, always available.
//! - [`scene`] (`render` feature): [`scene::SceneState`], everything a worker needs to
//!   trace a frame's samples, fully resolved.
//! - [`radiance`]: per-pixel `Vec<Vec3>` radiance-buffer codec, raw POD bytes via
//!   `bytemuck` (hot path, no serialization framework), plus the lossless payload
//!   encodings (byte shuffle + zstd/LZ4) with bounded decoding.
//! - [`display`]: the 8-bit picture payloads (`DISPLAY_FRAME`, `FINAL_IMAGE`), raw RGBA8
//!   or PNG.
//! - [`messages`]: `HELLO`/`WELCOME` and the tagged `ClientMessage`/`StreamEvent`
//!   families, with `postcard` encode/decode.
//! - [`framing`]: length-prefixed message framing over any `Read`/`Write`.
//! - [`deadline`]: a transport whose reads and writes share one absolute deadline.
//! - [`socket_watch`]: the watcher thread that wakes the owner of a socket when data arrived.
//! - [`handshake`]: build-compatibility check refusing to pair a viewer and worker
//!   running different `pleochroma` physics.
//! - [`tls`]: mutual-TLS config (private CA, TLS 1.3 only) plus the client-certificate
//!   fingerprint allowlist standing in for revocation -- "may this peer talk to me",
//!   separate from [`handshake`]'s "same physics" check. Backs both protocols.
//! - [`client`]: viewer-side protocol driver -- `HELLO`/`WELCOME`, a handshake-only test
//!   connection, `RenderRequest`/`CANCEL` framing, and the epoch-gated accumulator that
//!   sums `FRAME` deltas while keeping `PREVIEW` display-only.
//! - [`token`]: compact `GW1-...` codec for one-time worker-enrollment tokens.
//! - [`enroll`]: enrollment wire messages and claiming client -- verifies a worker's
//!   enrollment listener against the CA fingerprint a token commits to, then redeems it
//!   for a certificate bundle. Shared by `pleochroma-worker`'s `cert claim` and
//!   `pleochroma-cut`'s token-redeem UI.
//! - [`admin`]: the coordinator's status, events, settings patch and permissions, shared
//!   by its window and remote administration, plus the admin protocol messages.
//! - `pairing` (`pairing` feature): the `pleochroma://pair` link.
//! - `netinfo` (`pairing` feature): the machine's LAN IPv4 addresses.
//! - `discovery` (`pairing` feature): coordinator discovery over mDNS.
//! - [`hex`]: lower-case hex encoding and strict fixed-size decoding.

/// The coordinator's status, events, settings patch and permissions, shared by its window
/// and remote administration.
pub mod admin;
/// All-or-nothing file writes (temporary file, sync, rename, directory sync).
pub mod atomic_write;
/// Viewer-side protocol driver.
pub mod client;
pub mod deadline;
/// Coordinator discovery on the LAN over mDNS (`pairing` feature).
#[cfg(feature = "pairing")]
pub mod discovery;
/// The 8-bit picture payloads (`DISPLAY_FRAME`, `FINAL_IMAGE`).
pub mod display;
/// Enrollment wire messages and the claiming client.
pub mod enroll;
/// Length-prefixed message framing over `Read`/`Write`.
pub mod framing;
/// Build-compatibility check between viewer and worker.
pub mod handshake;
/// Lower-case hex encoding and strict fixed-size hex decoding.
pub mod hex;
/// Read-only design-library sync protocol, always available.
pub mod library;
pub mod messages;
/// The machine's LAN IPv4 addresses, default route first (`pairing` feature).
#[cfg(feature = "pairing")]
pub mod netinfo;
/// The `pleochroma://pair` pairing link (`pairing` feature).
#[cfg(feature = "pairing")]
pub mod pairing;
/// Per-pixel radiance-buffer codec and lossless payload encodings.
pub mod radiance;
/// Scene types a worker needs to trace a frame (`render` feature only).
#[cfg(feature = "render")]
pub mod scene;
pub mod socket_watch;
#[cfg(test)]
mod test_dir;
/// Mutual-TLS config and the client-certificate fingerprint allowlist.
pub mod tls;
pub mod token;

#[cfg(feature = "render")]
pub use scene::SceneState;
