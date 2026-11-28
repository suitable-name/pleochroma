//! The coordinator's observable state, as plain serde types.
//!
//! Everything a coordinator window (or a remote administrator) shows or does is expressed
//! here, so one set of types serves the in-process GUI and the remote administration
//! protocol (`admin`, protocol 45). This module has no GUI, worker or socket dependency.
//!
//! The types live in four files, each with its own tests, and are all re-exported here, so a
//! path such as `admin::status::CoordinatorStatus` is the one name for each:
//!
//! - `ids`: the ids, the time and fingerprint helpers and [`IssuedToken`];
//! - `snapshot`: [`CoordinatorStatus`] and the types it holds;
//! - `events`: [`LogLevel`], [`LogLine`] and [`CoordinatorEvent`];
//! - `settings`: [`SettingsPatch`].
//!
//! [`AccessRole`] and [`Capabilities`] are defined in [`super::permissions`] beside the
//! permission table and re-exported here.
//!
//! # Conventions
//!
//! - **Time** is unix seconds as `u64` ([`UnixSeconds`]), UTC. A value of `0` is never
//!   used as "unknown"; unknown is `None`. [`IssuedToken::expires_at`] is in this unit too.
//! - **Fingerprints** are carried as 64-character lowercase hex strings (the SHA-256 of the
//!   certificate, the same text as [`crate::tls::fingerprint_to_hex`]); the short form is
//!   the first [`FINGERPRINT_SHORT_LEN`] characters ([`fingerprint_short`]). Convert to the
//!   raw [`crate::tls::Fingerprint`] with [`crate::tls::fingerprint_from_hex`].
//! - **Secrets** never appear here. A pending pairing code is listed by id, role, name and
//!   expiry only; [`IssuedToken`] is the one type that holds a token, and its `Debug`
//!   redacts it.
//! - Events carry no time stamp; the receiver stamps them on arrival.
//! - **The wire form is positional.** Every type is sent as `postcard`, which has no field
//!   names: adding, removing or reordering a field or a variant changes the wire and comes
//!   with a new [`crate::messages::PROTOCOL_VERSION`]. `#[serde(default)]` is not used,
//!   because it would only help a self-describing format.
//! - **Size.** A [`CoordinatorStatus`] has no bound of its own; every control reader refuses a
//!   frame over [`crate::framing::MAX_CONTROL_FRAME_LEN`], so a sender writes a status with
//!   [`crate::messages::write_control_message`], which refuses to send what no reader would
//!   accept.

mod events;
mod ids;
mod settings;
mod snapshot;

pub use super::permissions::{AccessRole, Capabilities};
pub use events::{CoordinatorEvent, EventKind, LogLevel, LogLine};
pub use ids::{
    FINGERPRINT_SHORT_LEN, IssuedToken, JobId, TokenId, UnixSeconds, WorkerId, fingerprint_short,
};
pub use settings::{NetworkCompression, SettingsPatch};
pub use snapshot::{
    ActiveRender, CapacitySummary, CoordinatorState, CoordinatorStatus, DeviceStatus, JobState,
    JobStatus, JobsSummary, LibraryStatus, ListenAddresses, OwnRenderStatus, PendingToken,
    RenderComputerStatus, RenderHardware, RenderKind, RenderMode, ShaderCacheState,
    ShaderCacheStatus,
};
