//! The typed numbers go into the state before anything uses them: before every action of the
//! window, before a change that comes from another window, and on Enter.

use super::{Host, Rc, recompute_masks, refuse_while_busy, set_error, view_model};

#[cfg(test)]
mod tests;

/// Takes the typed numbers into the state.
///
/// A new edge band starts the job that makes the masks with it.
///
/// # Errors
///
/// The sentence of the first text that is refused; the ones that could be taken are in the
/// state, and the refused text stays in its field.
pub fn settle_typed(host: &Rc<Host>) -> Result<(), String> {
    let typed = view_model::typed_texts(host);
    let report = host.state.borrow_mut().settle_typed(&typed);
    if report.changed {
        view_model::push_inputs_with(host, report.refused.is_none());
    }
    if let Some(edge) = report.edge_band {
        recompute_masks(host, edge);
    }
    report.refused.map_or(Ok(()), Err)
}

/// [`settle_typed`] for an action: says a refusal in the window's error line and answers
/// `false`.
pub(super) fn settled(host: &Rc<Host>) -> bool {
    match settle_typed(host) {
        Ok(()) => true,
        Err(sentence) => {
            set_error(host, &sentence);
            false
        }
    }
}

/// [`settled`], and no step runs, also not the one a new edge band has just started. For an
/// action that starts one, or that paints on what a step works on.
pub(super) fn ready_to_start(host: &Rc<Host>) -> bool {
    !refuse_while_busy(host) && settled(host) && !refuse_while_busy(host)
}

/// Enter in a number field, or the field was left.
pub(super) fn typed_committed(host: &Rc<Host>) {
    match settle_typed(host) {
        Ok(()) => set_error(host, ""),
        Err(sentence) => set_error(host, &sentence),
    }
}
