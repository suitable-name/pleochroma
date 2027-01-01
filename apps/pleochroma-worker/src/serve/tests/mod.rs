//! Tests for `serve`, split by topic; every topic is a file.
//!
//! - [`handshake`]: `HELLO`/`WELCOME` and validation.
//! - [`certificate_slots`] covers the per-certificate viewer limit and the slots
//!   reserved for administration over mutual TLS.
//! - [`credit_grants`] checks how a viewer holds a share of batch credits from
//!   `WELCOME` until disconnect and how the next viewer regains that capacity.
//! - [`render_roundtrip`]: real-socket `RenderRequest`, CPU/GPU parity, the hybrid split.
//! - [`streaming`]: delta tiling, the `FinalOnly` single `FRAME`, `PREVIEW` isolation.
//! - [`cancellation`]: `CANCEL`, the write-timeout bound, pipelining.
//! - [`tilt_curves`]: `TILT_CURVES` and the connection staying usable afterwards.
//! - `analysis`, [`ri_range`], [`pattern_score`], [`analysis_zoning`]: the analysis requests
//!   and the scaffolding they share.
//! - [`encodings_and_refusals`]: payload-encoding negotiation, compressed streams, `PING`/`PONG`,
//!   the requests a plain worker refuses.
//! - [`hdr_assets`]: an HDR scene's map fetched once by `NEED_ASSET`/`ASSET`.
//! - [`lazy_library`]: a connection opens the library database on its first library request,
//!   never for anything else.
//! - [`batch`]: batched preview requests (shared PNG bytes, per-item failure, `CANCEL`, two
//!   batches on one connection).
//! - [`estimator`]: a collect scene served with exit collection.
//! - `lost_light`: a reply whose pictures lost light to failed boundary solves says so.
//! - [`zoning`]: zoned scenes over the wire.
//! - [`enroll_hold`]: a real enrollment accept thread held inside its serve step at a shutdown.
//! - [`lifecycle`]: starting in the background, shutting down, running without a library.
//! - [`listener_rows`]: the viewer port's connection cap, a certificate swapped into a running
//!   listener, a shutdown while a render streams, and `--no-library`.
//! - `removed_checks`: assertions and tests that were removed because they proved nothing stay
//!   removed.
//! - [`connection_faults`]: a `HELLO` of another protocol version, an oversized prefix, an
//!   undecodable frame and a frame cut short, each pinned to the error it ends with.
//! - [`oversize_frame`]: an over-size control frame from a viewer is answered with an error
//!   naming the limit, and the connection is dropped.
//! - [`pre_hello`], [`pre_auth_setting`], [`live_access`], [`standing_write_timeout`]: the
//!   phase before `HELLO`, the pre-authentication cap setting, the live access switches and the
//!   write bound that stands between requests.
//! - [`timeouts`]: the handshake, `HELLO`, idle and write bounds of the accept path, each with a
//!   peer that stalls, over real sockets with 200 ms bounds.
//! - [`mtls`] (real mutual-TLS handshakes over loopback sockets) and [`transport_args`] (what
//!   `start` builds from its arguments).
//! - [`worker_port_refused`]: a worker port whose accept thread the system refuses is an error
//!   naming the thread, and the port bound for it is closed again.
//! - `live_pass` (adaptive live passes; `adaptive-sampling` builds), `live_pass_off` (the refusal
//!   of a live pass without that feature) and [`earlier_protocol_refusal`] (a peer of the previous
//!   protocol version is refused by version).
//!
//! [`fixtures`] holds the library builders, the socket client and the `Read + Write` test doubles
//! shared across them; the scenes, temp folders and servers come from `crate::test_support`.

mod analysis;
mod analysis_zoning;
mod batch;
mod cancellation;
mod certificate_slots;
mod connection_faults;
mod credit_grants;
mod earlier_protocol_refusal;
mod encodings_and_refusals;
mod enroll_hold;
mod estimator;
pub mod fixtures;
mod handshake;
mod hdr_assets;
mod lazy_library;
mod lifecycle;
mod listener_rows;
mod live_access;
#[cfg(feature = "adaptive-sampling")]
mod live_pass;
#[cfg(not(feature = "adaptive-sampling"))]
mod live_pass_off;
mod lost_light;
mod oversize_frame;
mod pattern_score;
mod pre_auth_setting;
mod pre_hello;
mod removed_checks;
mod render_roundtrip;
mod ri_range;
mod standing_write_timeout;
mod streaming;
mod tilt_curves;
mod timeouts;
mod transport_args;
mod zoning;

// Imported here for `mtls`, which reaches them through `super::{..}`.
use fixtures::{final_only, read_stream_until_done, test_db, tiny_scene};

// Each test builds a real throwaway private CA and issues real certificates via
// `crate::pki`, then drives a real TLS handshake over a real loopback `TcpStream` --
// nothing is mocked at the `rustls` layer, to catch what a mock would paper over (a
// missing SAN, a wrong trust anchor, an allowlist that isn't actually consulted).
mod mtls;
mod worker_port_refused;
