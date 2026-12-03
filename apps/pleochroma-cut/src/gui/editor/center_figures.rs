//! The live figures' "Center" card: what the viewport shows of the center's pattern.
//!
//! The figures come from a rock stack traced on demand under the grading tray (the Optical
//! Diagnostics "Look at This Design" stack, or a Paths sensing result), never per frame. [`show`]
//! puts the center's three figures into `ViewportModel`; `None` takes the card away again (a
//! design edit, or no stack yet).

use crate::{MainWindow, ViewportModel};
use pleochroma::color::metrics::RegionFigures;
use slint::ComponentHandle;

/// `ViewportModel.center_reflection_pct` while the center is not rated: the card stays hidden.
const NOT_RATED: f32 = -1.0;

/// The three figures of the card as `ViewportModel` takes them: the viewer's reflection and the
/// static area in percent, and the light mix (zone evenness times 100). All three are the "not
/// rated" values for `None`.
#[must_use]
fn card_values(center: Option<&RegionFigures>) -> [f32; 3] {
    center.map_or([NOT_RATED, 0.0, 0.0], |center| {
        [
            center.observer_pct,
            center.static_pct,
            center.zone_evenness * 100.0,
        ]
    })
}

/// Shows `center` on the live figures' "Center" card; `None` hides the card.
///
/// Call it on the UI thread only.
pub(in crate::gui) fn show(ui: &MainWindow, center: Option<&RegionFigures>) {
    let [reflection, fixed, mix] = card_values(center);
    let model = ui.global::<ViewportModel>();
    model.set_center_reflection_pct(reflection);
    model.set_center_static_pct(fixed);
    model.set_center_light_mix(mix);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rated_center_gives_its_three_figures() {
        let center = RegionFigures {
            observer_pct: 12.0,
            static_pct: 30.0,
            zone_evenness: 0.5,
            ..RegionFigures::default()
        };
        assert_eq!(card_values(Some(&center)), [12.0, 30.0, 50.0]);
    }

    #[test]
    fn no_center_hides_the_card() {
        let [reflection, fixed, mix] = card_values(None);
        assert!(reflection < 0.0, "a negative reflection hides the card");
        assert_eq!((fixed, mix), (0.0, 0.0));
    }
}
