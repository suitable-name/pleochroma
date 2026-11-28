//! The coordinator's administration types.
//!
//! Its status, events, log lines, settings patch and permissions. The coordinator window
//! reads them locally; remote administration sends them over the wire.
//!
//! - [`status`]: the serde types (status snapshot, events, log lines, settings patch);
//! - [`permissions`]: who may send which request, with [`permissions::AccessRole`] and
//!   [`permissions::Capabilities`];
//! - [`protocol`]: the request and push messages of remote administration;
//! - [`validate`]: the limits on the values of a request, one owner for the coordinator and
//!   its remote administrators.

pub mod permissions;
pub mod protocol;
pub mod status;
pub mod validate;
