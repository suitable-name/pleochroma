//! The HDR state transitions of a render-job view as pure decisions.
//!
//! The callbacks of the view ([`super::load`] when a load lands, [`super::session`] around a manual
//! HDR choice) know only whether the map was read, and apply the state these functions return, so
//! every transition has one definition a table test pins.

use super::session::HdrState;

/// The state after the job's own map arrived, `loaded` when it was read.
pub(super) const fn landed(loaded: bool) -> HdrState {
    if loaded {
        HdrState::Verified
    } else {
        HdrState::Unresolved
    }
}

/// The state after the cutter picked a map (`loaded_map`) or removed it.
pub(super) const fn after_choice(loaded_map: bool) -> HdrState {
    if loaded_map {
        HdrState::Replaced
    } else {
        HdrState::Removed
    }
}

/// The state a choice falls back to when its load does not land: a pending check is unresolved.
pub(super) const fn choice_previous(current: HdrState) -> HdrState {
    match current {
        HdrState::Pending => HdrState::Unresolved,
        other => other,
    }
}

/// The end of a choice: the picked map on success, else the state it fell back to.
pub(super) const fn choice_end(previous: HdrState, success: bool) -> HdrState {
    if success {
        HdrState::Replaced
    } else {
        previous
    }
}
