//! The narrow browser Tier form reads the shared critical-angle verdict.

use pleochroma_web::{InspectorModel, harness::{Browser, Page}};
use slint::ComponentHandle;

use crate::designs::{center_points, open};

slint::slint! {
    #[edition = "1.19"]
    export component VerdictMeasure inherits Window {
        in property <string> verdict;
        out property <length> wanted: sample.preferred-width;
        sample := Text {
            text: root.verdict;
            font-size: 10px;
        }
    }
}

const BAR: &str = "TierFormTab::critical-angle";
const FORM_SPACING: f32 = 8.0;
const PIXEL_TOLERANCE: f32 = 0.5;

/// The facing edges of the angle field and the girdle preset in a fresh tier form.
fn angle_and_preset_edges(page: &Page) -> (f32, f32) {
    let (_, angle_y, _, angle_height) = page.rect_of_id("TierFormTab::angle-frame");
    let (_, preset_y, _, _) = page.rect_of_id("TierFormTab::girdle-preset");
    (angle_y + angle_height, preset_y)
}

#[test]
fn the_browser_reads_the_whole_critical_angle_verdict() {
    Browser::new().page(|page| {
        page.resize(384, 920);
        open(page, &center_points(41.0));
        // At this width the Design panel must be opened before it mounts the Tier form.
        page.click_control("Design");
        assert!(page.has("Close the Design Panel"));
        page.show_inspector_tab(0);
        page.workers().finish_solves();
        assert_eq!(page.ui().window().size().width, 384);
        assert!(page.has_id("TierFormTab::meets-label"));
        let model = page.ui().global::<InspectorModel>();
        let measure = VerdictMeasure::new().expect("the text measurer builds");
        let cases = [
            (0, "+3.00\u{b0}", "Safe",
                "This angle is at least 2\u{b0} past the critical angle, so the facet reflects the light back."),
            (1, "+1.25\u{b0}", "Marginal: under 2\u{b0} to spare",
                "This angle is less than 2\u{b0} past the critical angle. That leaves little room for an edit, for cutting tolerance or for another material."),
            (2, "\u{2212}1.20\u{b0}", "Windows: light leaks out",
                "This angle is below the critical angle. Light leaks out through the facet instead of reflecting back to your eye."),
        ];
        for (level, margin, verdict, detail) in cases {
            for estimate in [false, true] {
                model.set_angle_margin_text(margin.into());
                model.set_angle_margin_level(level);
                model.set_angle_margin_is_estimate(estimate);
                page.settle();
                let suffix = if estimate {
                    " For a crown facet this is an estimate: it follows one ray through this facet and the main pavilion facet."
                } else {
                    ""
                };
                let spoken = format!("Margin over the critical angle {margin}. {verdict}. {detail}{suffix}");
                let label = page.labels().into_iter()
                    .find(|label| label.starts_with("Margin over the critical angle "))
                    .unwrap_or_else(|| panic!("no spoken margin at level {level}"));
                assert_eq!(label, spoken);
                assert!(!label.contains("--"));
                let (bar_x, bar_y, bar_width, bar_height) = page.rect_of_id(BAR);
                assert!(
                    bar_height >= 24.0 && bar_x >= 24.0 && bar_x + bar_width <= 384.5,
                    "{level} {estimate}: bar ({bar_x}, {bar_y}, {bar_width}, {bar_height})"
                );
                let (text_x, _, text_width, _) = page.rect_of_id("CriticalAngleBar::verdict-text");
                measure.set_verdict(verdict.into());
                let wanted = measure.get_wanted();
                assert!(
                    text_width + PIXEL_TOLERANCE >= wanted && text_x >= bar_x
                        && text_x + text_width <= bar_x + bar_width + PIXEL_TOLERANCE,
                    "{level} {estimate}: text at {text_x} with width {text_width}, wants {wanted}"
                );

                let (angle_bottom, preset_top) = angle_and_preset_edges(page);
                let above = bar_y - angle_bottom;
                let below = preset_top - (bar_y + bar_height);
                assert!(
                    (above - FORM_SPACING).abs() <= PIXEL_TOLERANCE
                        && (below - FORM_SPACING).abs() <= PIXEL_TOLERANCE,
                    "{level} {estimate}: angle bottom {angle_bottom}, bar top {bar_y}, height {bar_height}, preset top {preset_top}"
                );

                model.set_angle_margin_level(-1);
                page.settle();
                assert!(!page.has_id(BAR));
                assert!(!page.labels().iter().any(|label| label.starts_with("Margin over the critical angle ")),
                    "the hidden bar has no accessible label");
                let (angle_bottom, preset_top) = angle_and_preset_edges(page);
                let gap = preset_top - angle_bottom;
                assert!(
                    (gap - FORM_SPACING).abs() <= PIXEL_TOLERANCE,
                    "{level} {estimate}: hidden bar leaves a gap of {gap} px (angle bottom {angle_bottom}, preset top {preset_top})"
                );
            }
        }
    });
}
