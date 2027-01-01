//! The angle labels under the tilt chart.

use pleochroma_web::{TiltModel, harness::Browser};
use slint::ComponentHandle;

use crate::{
    designs::{center_points, open},
    screens::{PHONE, WIDE},
};

/// The seven labels as a screen reader hears them, from left to right.
const TICKS: [&str; 7] = [
    "-90\u{b0} (edge-on)",
    "-60\u{b0}",
    "-30\u{b0}",
    "0\u{b0} (table-up)",
    "30\u{b0}",
    "60\u{b0}",
    "90\u{b0} (edge-on)",
];

/// Fails when a label runs into the next one or is not where its angle is: a narrow chart has
/// no room for the words, and equal cells are not centred on the ticks.
#[test]
fn the_angle_labels_stand_apart_and_evenly_at_every_width() {
    Browser::new().page(|page| {
        open(page, &center_points(41.0));
        page.wait_ms(600);
        page.workers().finish_solves();
        page.ui().global::<TiltModel>().invoke_toggle_dialog();
        page.wait_ms(300);
        page.workers().finish_solves();
        for size in [PHONE, (780, 900), WIDE] {
            page.resize(size.0, size.1);
            page.wait_ms(400);
            // The chart lies below the dialog's controls, out of view in a small window.
            page.scroll_into_view(TICKS[3]);
            let row = page.rects_of(TICKS[3])[0].1;
            let spans: Vec<(f32, f32)> = TICKS
                .into_iter()
                .map(|tick| {
                    let (x, _, width, _) = page
                        .rects_of(tick)
                        .into_iter()
                        .find(|rect| (rect.1 - row).abs() < 1.0)
                        .unwrap_or_else(|| panic!("no {tick:?} under the chart at {size:?}"));
                    (x, x + width)
                })
                .collect();
            assert!(
                spans.windows(2).all(|pair| pair[0].1 + 2.0 <= pair[1].0),
                "{size:?}: {spans:?}"
            );
            let middle = |at: usize| f32::midpoint(spans[at].0, spans[at].1);
            let half = f32::midpoint(spans[0].0, spans[6].1);
            assert!((middle(3) - half).abs() < 1.0, "{size:?}: {spans:?}");
        }
    });
}
