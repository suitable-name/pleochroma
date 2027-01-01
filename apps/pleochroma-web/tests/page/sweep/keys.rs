//! The keys of the sweep's chart while the pointer rests on it.

use pleochroma_web::{SweepModel, harness::Browser};
use slint::{ComponentHandle, Model};

use super::{pavilion_form, run_one};

/// Fails when a key moves the selection and the sentence under the chart still describes the
/// angle under the resting pointer.
#[test]
fn the_browser_chart_follows_the_keys_too() {
    Browser::new().page(|page| {
        page.resize(1600, 1000);
        pavilion_form(page);
        run_one(page);
        // The second of the five samples.
        let (left, top, width, height) = page.rect_of_id("SweepChart::plot");
        page.click_at((
            (width - 2.0).mul_add(0.25, left + 1.0),
            height.mul_add(0.5, top),
        ));
        page.wait_ms(100);
        page.press("Right");
        page.wait_ms(100);
        let model = page.ui().global::<SweepModel>();
        let selected = usize::try_from(model.get_selected_row()).expect("a selected row");
        assert_eq!(selected, 2);
        let angle = model.get_rows().row_data(selected).expect("a row").angle;
        let readout = model.get_readout_text();
        assert!(
            readout.starts_with("Selected: ") && readout.contains(angle.as_str()),
            "{readout} should name {angle}"
        );
    });
}
