//! Cone and gloss width use the same keyboard grid at the initial value and both limits.

use super::{AccessibleRole, InclusionFamiliesModel, two_families};
use pleochroma_cut_ui_units::{find, on_ui_thread, pump};
use slint::{ComponentHandle, Model};

#[test]
fn family_width_round_trips_at_the_default_and_both_limits() {
    on_ui_thread(|| {
        let ui = two_families();
        let families = ui.global::<InclusionFamiliesModel>();
        let rows = families.get_rows();
        let edited = rows.clone();
        families.on_edit_family(move |index, field, value| {
            assert_eq!(field, 6);
            let index = usize::try_from(index).expect("a family index");
            let mut row = edited.row_data(index).expect("the edited family");
            row.cone = value;
            edited.set_row_data(index, row);
        });
        ui.set_mounted(true);
        pump(0);

        for (index, label) in ["Family 1 Cone Width", "Family 2 Gloss Width"]
            .into_iter().enumerate()
        {
            for (start, outside, changed) in
                [(0.150, None, "0.155"), (0.005, Some(false), "0.01"), (0.8, Some(true), "0.795")]
            {
                let mut row = rows.row_data(index).expect("the family");
                row.cone = start;
                rows.set_row_data(index, row);
                pump(0);

                let value = || find(&ui, AccessibleRole::Slider, label).accessible_value();
                let initial = value().expect("the width is read aloud");
                let step = |increase| {
                    let slider = find(&ui, AccessibleRole::Slider, label);
                    if increase {
                        slider.invoke_accessible_increment_action();
                    } else {
                        slider.invoke_accessible_decrement_action();
                    }
                    pump(0);
                };
                if let Some(outward) = outside {
                    step(outward);
                    assert_eq!(value(), Some(initial.clone()), "{label} at the limit");
                }
                let increment = !outside.unwrap_or(false);
                step(increment);
                assert_eq!(value().as_deref(), Some(changed), "{label} after a step");
                step(!increment);
                assert_eq!(value(), Some(initial), "{label} after reversing the step");
            }
        }
    });
}
