//! The look-up of the open design's stored row: asked, voided and landed.
//!
//! What the row says and what it may do are two things. The row of the open design is always
//! read to its end; whether it may still change the picture depends on what the cutter did
//! since, which is the purpose the look-up was asked for ([`LookupUse`]).

use super::{
    Handles, Lookup, MainWindow, SESSION, finish_open, generation_is_current, handles,
    library::lookup_or_why, publish_model, read_lookup,
};
use crate::gui::{background::Asked, vault_desk};

/// What the landing of a look-up does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LookupUse {
    /// It finishes the opening: the stored lighting is shown, the tab describes it, a note may
    /// come.
    Open,
    /// The cutter has chosen a lighting since: the tab describes the row, the picture stays.
    Describe,
}

/// Asks for a new look-up and marks it as waiting.
pub(super) fn ask_lookup(what: LookupUse) -> Asked {
    SESSION.with_mut(|session| {
        session.lookup_waiting = Some(what);
        session.lookups.ask()
    })
}

/// Withdraws the look-up on its way. The answer is what it was for, if one was waiting.
pub(super) fn void_lookups() -> Option<LookupUse> {
    SESSION.with_mut(|session| {
        session.lookups.withdraw();
        std::mem::take(&mut session.lookup_waiting)
    })
}

/// Whether the look-up `asked` under opening `generation` may land; if so, none waits any more.
/// A late answer that is not wanted leaves the mark alone: it may belong to a newer look-up.
pub(super) fn lookup_lands(asked: &Asked, generation: u64) -> bool {
    let wanted = generation_is_current(generation) && asked.still_wanted();
    if wanted {
        SESSION.with_mut(|session| session.lookup_waiting = None);
    }
    wanted
}

/// Reads design `uuid`'s saved lighting over the vault desk and lands it for `what`, unless it
/// was voided meanwhile.
pub(super) fn look_up(ui: &MainWindow, uuid: String, generation: u64, what: LookupUse) {
    #[cfg(feature = "ui-harness")]
    crate::harness_support::DESIGN_LOOKUPS.opened(generation);
    let asked = ask_lookup(what);
    let row = uuid.clone();
    vault_desk::read(
        ui,
        asked.clone(),
        move |vault| vault.read(|db| read_lookup(db, &row)),
        move |ui: &MainWindow, answer| {
            let lookup = lookup_or_why(answer);
            // The harness can hold this back across a save, so it asks again when it runs.
            let land = move |ui: &MainWindow| {
                let wanted = lookup_lands(&asked, generation);
                let Some(handles) = handles().filter(|_| wanted) else {
                    return false;
                };
                lookup_landed(ui, &handles, &uuid, &lookup, generation, what);
                true
            };
            #[cfg(feature = "ui-harness")]
            crate::harness_support::DESIGN_LOOKUPS.deliver(generation, ui, land);
            #[cfg(not(feature = "ui-harness"))]
            land(ui);
        },
    );
}

/// What a wanted look-up does with the row it found. A description of a row that cannot be read
/// comes without a message: the cutter opened nothing.
pub(super) fn lookup_landed(
    ui: &MainWindow,
    handles: &Handles,
    uuid: &str,
    lookup: &Lookup,
    generation: u64,
    what: LookupUse,
) {
    match what {
        LookupUse::Open => finish_open(ui, handles, Some(uuid), lookup, generation),
        LookupUse::Describe => publish_model(ui, true, lookup),
    }
}

#[cfg(test)]
mod tests;
