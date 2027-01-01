//! One tier's off-gear findings. An invalid position prevents snapping that whole tier.

use super::{FixAction, Level, Reason, ReasonKind, reason};
use crate::view_model::row_format::format_index_value;

#[derive(Default)]
pub(super) struct OffGear {
    count: usize,
    invalid: usize,
    tooth: f64,
}

impl OffGear {
    pub(super) const fn record(&mut self, requested: f64, achievable: f64) {
        self.count += 1;
        if !requested.is_finite() || !achievable.is_finite() {
            self.invalid += 1;
        } else {
            self.tooth = achievable;
        }
    }

    pub(super) fn reason(&self, label: &str, tier: usize) -> Reason {
        let text = if self.invalid == 1 {
            format!("{label}: an index position is not a number. Type it again in the tier form.")
        } else if self.invalid > 1 {
            format!(
                "{label}: {} index positions are not a number. Type them again in the tier form.",
                self.invalid
            )
        } else if self.count == 1 {
            let tooth = format_index_value(self.tooth);
            format!(
                "{label}: an index position sits between gear teeth (the nearest tooth is {tooth})."
            )
        } else {
            format!(
                "{label}: {} index positions sit between gear teeth.",
                self.count
            )
        };
        let mut found = reason(ReasonKind::OffGear, Level::Check, text);
        found.tier = Some(tier);
        if self.invalid == 0 {
            found.fix = Some(FixAction::SnapToTeeth { tier });
        }
        found
    }
}
