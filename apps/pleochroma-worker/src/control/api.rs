//! The coordinator's control API: pairing codes, removing and renaming devices, and the event
//! stream, as methods on [`ServeCore`](crate::serve::ServeCore) (and so on a `ServeHandle`).
//!
//! [`ControlState`] holds everything those methods share: the two enrollment registries (one
//! per listener, so a code only claims where it was issued), the allowlist files, the
//! [`ConnectionTable`](super::table::ConnectionTable) of live connections and the
//! [`EventHub`](super::events::EventHub). `serve` builds it with [`ControlState::with_table`] from
//! [`ControlParts`] and keeps it in `ServeCore::control`. The methods of the API sit on
//! [`ServeCore`](crate::serve::ServeCore), which a `ServeHandle` derefs to and the remote
//! administration sessions (`crate::admin`) hold directly.
//!
//! The parts live in sibling modules and are re-exported here, so the paths stay the same:
//!
//! - [`super::state`]: [`ControlParts`], [`ControlState`] and the event thread;
//! - [`super::pairing`]: pairing codes and the link addresses;
//! - [`super::devices`]: the listed devices, removing and renaming one;
//! - [`super::actions`]: the commands on `ServeCore` (jobs, disconnects, live settings).

pub use super::{
    devices::ListedDevice,
    pairing::{PairingEndpoint, link_addresses},
    state::{ControlParts, ControlState},
};
