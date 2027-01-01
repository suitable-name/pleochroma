//! Load Job View: a queued job's look in the Design place's picture, and Update Job from This View.

mod capture;
mod hdr_state;
pub(in crate::gui) mod load;
pub(in crate::gui) mod session;
mod stone_effects;
pub(in crate::gui) mod update;

pub(in crate::gui) use load::setup;

#[cfg(test)]
mod tests_hdr;
#[cfg(test)]
mod tests_landing;
#[cfg(test)]
mod tests_rig;
#[cfg(test)]
mod tests_store;
#[cfg(test)]
mod tests_update;
#[cfg(test)]
mod tests_view;
#[cfg(test)]
pub(in crate::gui::render_jobs) mod tests_window;
