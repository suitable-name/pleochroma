//! The verdict reasons popup during the reading steps of the verdict lessons.

use super::{Film, Snap};
use crate::{debug_log, pacing, support::app::pump, targets::Spot};
use pleochroma_cut::{
    EditorModel, GuideModel, KeyboardHolder, VerdictModel, harness_kit::said, harness_support,
};
use slint::ComponentHandle;
use uiprobe::AccessibleRole;

/// How long the verdict of a finished solve may take to reach the badge, real time.
const VERDICT_SETTLE: std::time::Duration = std::time::Duration::from_secs(10);

impl Film<'_> {
    /// Waits, before the cursor goes to the verdict badge, until the verdict describes the design
    /// on screen: no solve is running, the badge is there and it is not marked out of date.
    ///
    /// The app works the verdict out on a worker thread, a moment after the solve lands and again
    /// after the solid preview's own frame of that solve; until then the badge is hidden (a
    /// design's first verdict) or dimmed. The director's holds run on mock time, so without this
    /// wait it can reach the badge before that thread has had any real time. In a video the wait
    /// is a cut.
    ///
    /// Nothing fails here: a badge that is still missing is the caller's finding when it looks
    /// the badge up, and a design left "Not solved" keeps its dimmed badge.
    pub(crate) fn settle_verdict(&self) {
        let editor = self.ui.global::<EditorModel>();
        let verdict = self.ui.global::<VerdictModel>();
        let settled = pacing::wait_real(VERDICT_SETTLE, || {
            !editor.get_solve_running() && verdict.get_level() >= 0 && !verdict.get_stale()
        });
        debug_log::debug_check_with(
            "verdict before the badge (solve running, level, out of date)",
            &"(false, 0 or more, false)",
            &(
                editor.get_solve_running(),
                verdict.get_level(),
                verdict.get_stale(),
            ),
            settled,
        );
    }

    /// Whether the `VerdictPopover`'s own reading heading is visible. The Slint model has no
    /// popover-open property, so this checks the visible popover subtree through accessibility.
    pub(super) fn verdict_reading_popup_open(&self) -> bool {
        let view = self.view();
        view.root
            .query_descendants()
            .match_inherits("VerdictPopover")
            .find_first()
            .is_some_and(|popup| {
                popup
                    .query_descendants()
                    .match_accessible_role(AccessibleRole::Text)
                    .find_all()
                    .iter()
                    .any(|element| {
                        element
                            .accessible_label()
                            .is_some_and(|label| label == "Overall Verdict")
                            && Spot::of(element).usable(view.size)
                    })
            })
    }

    /// A lesson that leaves a popup open in a step to read (the verdict reasons) is listed here.
    /// Escape closes it after the reading hold and before `GuidePanel` Next can receive the press,
    /// and the wait ends when no popup holds the keyboard: a `PopupWindow`'s subtree may not
    /// appear in the main window's descendant query.
    pub(super) fn close_reading_popup(&mut self, step: &Snap) -> Result<(), String> {
        let reading_open_reasons = matches!(
            (step.id.as_str(), step.title.as_str()),
            (
                "solving-verdict",
                "Read the reasons" | "Where the limits come from"
            ) | ("solving-verdict-fixes", "The other three Fix buttons")
        );
        if !reading_open_reasons {
            return Ok(());
        }
        self.rec
            .press_keys(self.ui.window(), "Escape")
            .map_err(|error| {
                format!(
                    "{} step {}: Escape verdict popup: {error}",
                    step.id,
                    step.index + 1
                )
            })?;
        pump(30);
        // The popup closes with its own animation; poll for it instead of trusting one pump.
        let window = self.ui.window();
        if !pacing::wait_real(std::time::Duration::from_secs(3), || {
            harness_support::keyboard_holder(window) != KeyboardHolder::Popup
        }) {
            return Err(format!(
                "{} step {} {:?}: Escape did not close the visible verdict reasons",
                step.id,
                step.index + 1,
                step.title
            ));
        }
        self.hold(pacing::AFTER_NEXT_HOLD)
    }

    /// What the guide and the popup show, for the failure message of a step that did not move.
    pub(super) fn guide_state_line(&self) -> String {
        let guide = self.ui.global::<GuideModel>();
        let now = super::snap(self.ui);
        format!(
            "open={}, index={}/{}, done={}, manual={}, title={:?}, waiting={:?}, verdict_popup_open={}, toast={}",
            now.open,
            now.index,
            now.total,
            now.done,
            now.manual,
            now.title,
            guide.get_current().waiting,
            self.verdict_reading_popup_open(),
            said::toast(self.ui)
                .map_or_else(String::new, |toast| toast.safe(&self.cfg.private_words))
        )
    }
}
