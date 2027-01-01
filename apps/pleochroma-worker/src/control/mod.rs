//! The coordinator's control layer: one way to stop its listeners, its status, and the
//! backend trait the coordinator window drives (locally, or remotely over the admin protocol).

mod actions;
pub mod api;
pub mod audit;
pub mod backend;
mod devices;
pub mod events;
#[cfg(feature = "worker")]
pub mod jobs;
pub mod library_count;
pub mod live_lane;
mod pairing;
#[cfg(test)]
mod pump_tests;
#[cfg(feature = "worker")]
pub mod renders;
pub mod settings_view;
pub mod shutdown;
mod state;
pub mod status;
#[cfg(test)]
mod status_facts_tests;
#[cfg(test)]
mod surface_tests;
pub mod table;
