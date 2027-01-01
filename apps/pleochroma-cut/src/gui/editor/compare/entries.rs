//! What a comparison is opened on, and the one door it is opened through.
//!
//! A caller describes the comparison as an [`Entry`]; [`try_open`] applies the waiting edits
//! the entry needs, reads the editor, builds both sides and opens the session, or answers why
//! not. No caller reads the open design itself, so a comparison never misses the last edit.

use super::{
    follow::Follow,
    host::{self, Surface},
    origins::{self, OpenRequest, VariantSide},
    wiring::{CompareDeps, open_session, tell},
};
use crate::{
    MainWindow,
    bridge::render_thread::RenderContext,
    gui::{
        editor::{
            BUSY_EDIT_TEXT, callbacks, drain_pending_edits, drain_queued_edits, state::EditorState,
        },
        messages::MessageKind,
    },
};
use pleochroma_editor::{
    ResultBasis, compare_view::origins::Reference, trials::EDITOR_BUSY_TEXT,
};
use std::sync::{Arc, Mutex};

/// What the Retarget pane reads while the settings give no proposal to compare.
pub(super) const NO_PROPOSAL_STATUS: &str = "These settings give no change to compare.";

/// The Retarget dialog has no proposal to compare: the pane is emptied and says so; the next
/// proposal goes on from the same camera.
pub(in crate::gui::editor) fn retarget_has_no_proposal() {
    host::drop_embedded(NO_PROPOSAL_STATUS);
}

/// What a comparison is opened on.
#[derive(Clone)]
pub(super) enum Entry {
    /// The held Retarget proposal, in the dialog's pane.
    Retarget,
    /// The held Optimize result against this reference, in the Optimize tab's pane.
    Optimize(Reference),
    /// The held Baseline against the open design.
    Baseline,
    /// Two designs, before and after.
    Pair(Box<[VariantSide; 2]>),
}

/// Why a comparison is opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Opening {
    /// The cutter asked for it just now.
    Asked,
    /// A worker brought the designs of an earlier click.
    Landed,
    /// The design or the Baseline moved under an open window.
    Follows,
}

/// Which waiting edits are applied before a comparison reads the design.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Settling {
    /// None: the comparison reads nothing of the open design.
    Nothing,
    /// The queued ones only; a text being typed is left alone.
    Queued,
    /// The queued ones and the typed text.
    Typed,
}

/// Why a comparison was not opened.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Refusal {
    /// The reason is on screen already.
    Told,
    /// Nothing to compare, or the editor is busy.
    Because(String),
    /// The window could not be opened.
    Failed(String),
}

impl Refusal {
    /// The reason still to be told, `None` when it is on screen already.
    pub(super) fn reason(&self) -> Option<&str> {
        match self {
            Self::Told => None,
            Self::Because(text) | Self::Failed(text) => Some(text),
        }
    }
}

impl Entry {
    /// Where the comparison is shown.
    const fn surface(&self) -> Surface {
        match self {
            Self::Retarget | Self::Optimize(_) => Surface::Embedded,
            Self::Baseline | Self::Pair(_) => Surface::Window,
        }
    }

    /// Which waiting edits to apply before an `opening` of this entry.
    pub(super) fn settling(&self, opening: Opening) -> Settling {
        // A waiting edit moves the design itself and is announced then.
        if opening == Opening::Follows {
            return Settling::Nothing;
        }
        match self {
            Self::Pair(sides) if !sides.iter().any(VariantSide::is_open) => Settling::Nothing,
            // The Retarget pane follows a form, not a click.
            Self::Retarget => Settling::Queued,
            _ if opening == Opening::Landed => Settling::Queued,
            _ => Settling::Typed,
        }
    }

    /// Both sides of the comparison, read from the editor now.
    ///
    /// # Errors
    ///
    /// The cutter-facing reason why there is nothing to compare.
    fn build(
        &self,
        ui: &MainWindow,
        st: &EditorState,
        render_ctx: &Arc<Mutex<RenderContext>>,
    ) -> Result<OpenRequest, String> {
        match self {
            Self::Retarget => origins::retarget_request(ui, st, render_ctx),
            Self::Optimize(reference) => origins::optimize_request(st, render_ctx, *reference),
            Self::Baseline => origins::snapshot_request(st, render_ctx),
            Self::Pair(sides) => Ok(origins::variants_request(st, render_ctx, sides)),
        }
    }
}

/// Settles the edits, builds `entry` from the editor and opens it.
///
/// # Errors
///
/// Why nothing was opened; both surfaces are as they were.
pub(super) fn try_open(deps: &CompareDeps, entry: Entry, opening: Opening) -> Result<(), Refusal> {
    let Some(ui) = deps.ui.upgrade() else {
        return Err(Refusal::Told);
    };
    match entry.settling(opening) {
        Settling::Queued if !drain_queued_edits(&ui) => {
            return Err(Refusal::Because(BUSY_EDIT_TEXT.to_owned()));
        }
        Settling::Typed if !drain_pending_edits(&ui) => return Err(Refusal::Told),
        Settling::Nothing | Settling::Queued | Settling::Typed => {}
    }
    let surface = entry.surface();
    let (request, follow) = {
        let Ok(st) = deps.state.try_borrow() else {
            return Err(Refusal::Because(EDITOR_BUSY_TEXT.to_owned()));
        };
        let request = entry.build(&ui, &st, &deps.render_ctx);
        let basis = ResultBasis::of(&st.session);
        let follow = (surface == Surface::Window).then(|| Follow {
            entry,
            basis,
            baseline: callbacks::baseline_marker().0,
        });
        (request, follow)
    };
    let request = request.map_err(Refusal::Because)?;
    open_session(deps, surface, request, follow, opening).map_err(Refusal::Failed)
}

/// [`try_open`] for a click or a refresh: a refusal is told and leaves nothing old on screen.
pub(super) fn open(deps: &CompareDeps, entry: Entry) {
    open_as(deps, entry, Opening::Asked);
}

/// [`open`] for the answer of a worker.
pub(super) fn open_landed(deps: &CompareDeps, entry: Entry) {
    open_as(deps, entry, Opening::Landed);
}

fn open_as(deps: &CompareDeps, entry: Entry, opening: Opening) {
    if let Err(refusal) = try_open(deps, entry.clone(), opening)
        && let Some(ui) = deps.ui.upgrade()
    {
        refused(&ui, &entry, refusal);
    }
    drop(entry);
}

/// Tells why `entry` was not opened, where the cutter can see it.
///
/// Retarget: the pane stays, so its status line says why. Optimize: the pane is gone, so a
/// message says it. Window comparisons: nothing opens and nothing closes; a message says why.
pub(super) fn refused(ui: &MainWindow, entry: &Entry, refusal: Refusal) {
    if let Some((text, kind)) = settle_pane(entry, refusal) {
        tell(ui, &text, kind);
    }
}

/// Updates the pane of a refused `entry` and gives what is left for a message to say.
fn settle_pane(entry: &Entry, refusal: Refusal) -> Option<(String, MessageKind)> {
    match (entry, refusal) {
        (_, Refusal::Failed(text)) => Some((text, MessageKind::Error)),
        (Entry::Retarget, Refusal::Because(text)) => {
            host::drop_embedded(&text);
            None
        }
        (Entry::Retarget, Refusal::Told) => {
            host::drop_embedded("");
            None
        }
        (Entry::Optimize(_), reason) => {
            host::drop_embedded("");
            // It stays until dismissed: the comparison that was asked for is gone.
            match reason {
                Refusal::Because(text) => Some((text, MessageKind::Warning)),
                Refusal::Told | Refusal::Failed(_) => None,
            }
        }
        (Entry::Baseline | Entry::Pair(_), Refusal::Because(text)) => {
            Some((text, MessageKind::Info))
        }
        (Entry::Baseline | Entry::Pair(_), Refusal::Told) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{Entry, Opening, Settling};
    use crate::gui::editor::compare::{host::Surface, origins::VariantSide};
    use pleochroma_cut_core::{Design, PreformSpec};
    use pleochroma_editor::compare_view::origins::Reference;

    #[test]
    fn every_entry_has_its_own_place_and_settles_what_it_reads() {
        let fixed = || {
            VariantSide::fixed(
                Design::fresh(PreformSpec::block(2.0, 1.0, 2.0), 96, 4, 1.62),
                "Trial 3".to_owned(),
            )
        };
        let pair = |first, second| Entry::Pair(Box::new([first, second]));
        let embedded = Surface::Embedded;
        let window = Surface::Window;
        let (nothing, queued, typed) = (Settling::Nothing, Settling::Queued, Settling::Typed);
        let rows = [
            ("retarget", Entry::Retarget, embedded, queued, queued),
            (
                "optimize current",
                Entry::Optimize(Reference::Current),
                embedded,
                typed,
                queued,
            ),
            (
                "optimize original",
                Entry::Optimize(Reference::Original),
                embedded,
                typed,
                queued,
            ),
            ("baseline", Entry::Baseline, window, typed, queued),
            (
                "open first",
                pair(VariantSide::open_design(), fixed()),
                window,
                typed,
                queued,
            ),
            (
                "open second",
                pair(fixed(), VariantSide::open_design()),
                window,
                typed,
                queued,
            ),
            ("two fixed", pair(fixed(), fixed()), window, nothing, nothing),
        ];
        for (name, entry, surface, asked, landed) in rows {
            assert_eq!(entry.surface(), surface, "{name}");
            assert_eq!(entry.settling(Opening::Asked), asked, "{name}");
            assert_eq!(entry.settling(Opening::Landed), landed, "{name}");
        }
        assert!(VariantSide::open_design().is_open());
        assert_eq!(VariantSide::open_design().label, "Current Design");
        assert!(!fixed().is_open());
    }
}
