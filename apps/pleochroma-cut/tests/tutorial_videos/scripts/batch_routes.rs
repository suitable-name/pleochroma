//! The filmed route of the Multi-Select lesson's batch Offset step: the cursor moves to the deg
//! box in the bar above the tier table, types the number and clicks Offset. The bar changes every
//! ticked tier in one step, so the tiers are never edited one by one, and no row is clicked first.

use crate::{director::Film, support::app::pump, targets};
use pleochroma_cut::{EditorModel, harness_routes::cutting};
use slint::{ComponentHandle, Model};
use std::time::Duration;

/// The accessible label of the deg box of the bar (`TierTableToolbar`, `reader_label`).
const OFFSET_BOX: &str = "Offset in Degrees";
/// The accessible label of the Offset button of the bar (`CompactButton.text`).
const OFFSET_BUTTON: &str = "Offset";

/// How often the table is looked at again after the click, a tenth of a second apart.
const SETTLE_TRIES: usize = 12;

impl Film<'_> {
    /// Films the step "Offset them together": types `degrees` in the deg box, clicks Offset and
    /// requires every ticked tier to show another angle.
    ///
    /// The bar acts on the ticked group by itself (the cursor need not be on one of its rows), so
    /// the route is only the two on-screen actions of the lesson.
    pub(super) fn offset_ticked_tiers(
        &mut self,
        tiers: [&str; 2],
        degrees: f64,
    ) -> Result<(), String> {
        cutting::require_ticked_pair(self.ui, tiers)?;
        if !degrees.is_finite() || degrees == 0.0 {
            return Err(format!("invalid offset in degrees: {degrees}"));
        }
        let before = self.all_rows(|row| row.angle_deg.to_string());
        let field = targets::text_input(&self.view(), OFFSET_BOX)
            .ok_or_else(|| format!("the {OFFSET_BOX:?} box of the bar is not visible"))?;
        self.click_and_type(&field, &degrees.to_string())?;
        cutting::require_ticked_pair(self.ui, tiers)?;
        let button = self.scoped_button("EditorTierTable", OFFSET_BUTTON)?;
        self.click_and_invoke(&button)?;
        pump(80);
        for _ in 0..SETTLE_TRIES {
            // Each ticked angle moved by the typed offset and no other row changed, not merely
            // "another angle".
            let after: Vec<String> = self
                .all_rows(|row| row.angle_deg.to_string())
                .into_iter()
                .map(|(_, angle)| angle)
                .collect();
            if crate::settle_rules::offset_applied(&before, &after, degrees) {
                return self.rec.hold(Duration::from_millis(150));
            }
            self.rec.hold(Duration::from_millis(100))?;
        }
        Err(format!(
            "clicking {OFFSET_BUTTON:?} with {degrees:?} typed did not change the angle of every ticked tier"
        ))
    }

    /// Films the step "Delete them together": the shared route clicks Delete in the bar above the
    /// tier table, and every ticked tier has to be gone.
    ///
    /// Like Offset, the bar acts on the ticked group by itself, so no row is clicked first and
    /// the tiers are never removed one by one.
    pub(super) fn delete_ticked_tiers(&mut self, tiers: [&str; 2]) -> Result<(), String> {
        cutting::require_ticked_pair(self.ui, tiers)?;
        let ticked = tiers.len();
        let editor = self.ui.global::<EditorModel>();
        let before = editor.get_tiers().row_count();
        let names = self.all_rows(|row| row.name.to_string());
        cutting::delete_ticked_pair(self, tiers)?;
        pump(80);
        for _ in 0..SETTLE_TRIES {
            // Exactly the unticked tiers are left, in their order.
            let left: Vec<String> = self
                .all_rows(|row| row.name.to_string())
                .into_iter()
                .map(|(_, name)| name)
                .collect();
            if editor.get_tiers().row_count() + ticked == before
                && crate::settle_rules::survivors_are_unticked(&names, &left)
            {
                return self.rec.hold(Duration::from_millis(150));
            }
            self.rec.hold(Duration::from_millis(100))?;
        }
        Err(format!(
            "Delete did not leave exactly the unticked tiers after removing the {ticked} ticked ones"
        ))
    }

    /// Every row of the tier table as `(ticked, what read)`.
    fn all_rows(
        &self,
        read: impl Fn(&pleochroma_cut::EditorTierItem) -> String,
    ) -> Vec<(bool, String)> {
        self.ui
            .global::<EditorModel>()
            .get_tiers()
            .iter()
            .map(|row| (row.multi_selected, read(&row)))
            .collect()
    }
}
