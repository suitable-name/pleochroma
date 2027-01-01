//! The Center line of the figures card: three figures of the middle of the face, rated on demand
//! under the grading tray, with the name of the stone they were measured on. The card shows them
//! only for that stone.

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

/// Shows `center`, measured on `stone`, on the live figures' "Center" card; `None` hides the
/// card.
///
/// Call it on the UI thread only.
pub fn show(ui: &MainWindow, center: Option<(&RegionFigures, &str)>) {
    let [reflection, fixed, mix] = card_values(center.map(|(figures, _)| figures));
    let model = ui.global::<ViewportModel>();
    model.set_center_stone(center.map_or_default(|(_, stone)| stone.into()));
    model.set_center_reflection_pct(reflection);
    model.set_center_static_pct(fixed);
    model.set_center_light_mix(mix);
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_cut_ui_units::on_ui_thread;

    fn center() -> RegionFigures {
        RegionFigures {
            observer_pct: 12.0,
            static_pct: 30.0,
            zone_evenness: 0.5,
            ..RegionFigures::default()
        }
    }

    #[test]
    fn a_rated_center_gives_its_three_figures() {
        assert_eq!(card_values(Some(&center())), [12.0, 30.0, 50.0]);
    }

    #[test]
    fn no_center_hides_the_card() {
        let [reflection, fixed, mix] = card_values(None);
        assert!(reflection < 0.0, "a negative reflection hides the card");
        assert_eq!((fixed, mix), (0.0, 0.0));
    }

    #[test]
    fn the_card_shows_the_center_of_its_stone_and_hides_again() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window builds");
            let read = || {
                let model = ui.global::<ViewportModel>();
                (
                    model.get_center_stone().to_string(),
                    [
                        model.get_center_reflection_pct(),
                        model.get_center_static_pct(),
                        model.get_center_light_mix(),
                    ],
                )
            };
            show(&ui, Some((&center(), "aa:bb:Diamond")));
            assert_eq!(read(), ("aa:bb:Diamond".to_owned(), [12.0, 30.0, 50.0]));
            show(&ui, None);
            assert_eq!(read(), (String::new(), [-1.0, 0.0, 0.0]));
        });
    }
}
