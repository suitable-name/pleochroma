//! Editing queued render jobs: the edit dialog, copies to other materials, and their wiring.

pub(in crate::gui) mod copy;
mod curve_state;
#[cfg(test)]
mod fixtures;
mod footer;
mod hdr_locate;
mod hdr_ticket;
pub(in crate::gui) mod load;
pub(in crate::gui) mod material;
pub(in crate::gui) mod naming;
mod output;
pub(in crate::gui) mod save;
mod save_gates;
mod seed;
#[cfg(test)]
mod tests_copy;
#[cfg(test)]
mod tests_custom_counts;
#[cfg(test)]
mod tests_footer;
#[cfg(test)]
mod tests_hdr_ticket;
#[cfg(test)]
mod tests_kept;
#[cfg(test)]
pub(super) mod tests_material;
#[cfg(test)]
pub(super) mod tests_save;
pub(in crate::gui) mod video_curves;
mod wiring;

pub(in crate::gui) use wiring::setup;
