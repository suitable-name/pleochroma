//! The limits above which the HUD flags Windowing and Extinction
//! arrive in the running page, and the HUD says in words which of the two is outside the usual
//! range.

use pleochroma_editor::figure_limits::{EXTINCTION_FLAG_PCT, WINDOWING_FLAG_PCT};
use pleochroma_web::{
    MetricsModel,
    harness::{Browser, Page},
};
use slint::ComponentHandle;

use crate::designs::{center_points, open};

/// The words a flagged figure carries as its description.
const FLAG_WORDS: &str = "outside the usual range";

/// Each limit just below, on and just above, on the model the HUD reads. Fails when a limit is
/// not pushed to the page (then 0 is the limit), when the two are exchanged, or when a flag
/// turns inclusive.
fn model_limits(page: &Page) {
    let metrics = page.ui().global::<MetricsModel>();
    let pushed = metrics.get_windowing_flag_pct();
    assert_eq!(pushed.to_bits(), WINDOWING_FLAG_PCT.to_bits());
    let pushed = metrics.get_extinction_flag_pct();
    assert_eq!(pushed.to_bits(), EXTINCTION_FLAG_PCT.to_bits());
    for (value, flagged) in [
        (10.0_f32.next_down(), false),
        (10.0, false),
        (10.0_f32.next_up(), true),
    ] {
        metrics.set_windowing_pct(value);
        assert_eq!(
            metrics.get_windowing_flagged(),
            flagged,
            "windowing {value}"
        );
    }
    for (value, flagged) in [
        (9.0_f32.next_down(), false),
        (9.0, false),
        (9.0_f32.next_up(), true),
    ] {
        metrics.set_extinction_pct(value);
        assert_eq!(
            metrics.get_extinction_flagged(),
            flagged,
            "extinction {value}"
        );
    }
}

/// Checks the four independent combinations of the two flags on the HUD.
fn hud_words(page: &Page) {
    for (windowing, extinction, flagged) in [
        (11_u8, 9_u8, [true, false]),
        (10, 10, [false, true]),
        (10, 9, [false, false]),
        (11, 10, [true, true]),
    ] {
        let metrics = page.ui().global::<MetricsModel>();
        metrics.set_windowing_pct(f32::from(windowing));
        metrics.set_extinction_pct(f32::from(extinction));
        page.wait_ms(50);
        let labels = [
            format!("Windowing: {windowing}%"),
            format!("Extinction: {extinction}%"),
        ];
        for (label, wanted) in labels.iter().zip(flagged) {
            let words = if wanted { FLAG_WORDS } else { "" };
            assert_eq!(page.description_of(label), words, "{label}");
        }
    }
}

/// The wide and the narrow HUD both say which figure is flagged. Fails when a figure shows its
/// flag by color alone, or reads the other figure's verdict.
#[test]
fn the_flag_limits_reach_the_card() {
    let mut browser = Browser::new();
    browser.page(|page| {
        open(page, &center_points(41.0));
        page.wait_ms(600);
        page.workers().finish_solves();
        page.click("Render");
        page.resize(1600, 1000);
        page.wait_ms(600);
        page.workers().finish_solves();
        assert!(page.ui().global::<MetricsModel>().get_has_metrics());

        model_limits(page);
        hud_words(page);
        // One row in the wide HUD.
        let first_row = page.top_of("Brilliance:");
        assert!((page.top_of("Windowing:") - first_row).abs() < 1.0);

        page.resize(390, 844);
        page.wait_ms(600);
        page.workers().finish_solves();
        hud_words(page);
        // The narrow HUD puts Windowing on a later row.
        assert!(page.top_of("Windowing:") > page.top_of("Brilliance:") + 1.0);
    });
}
