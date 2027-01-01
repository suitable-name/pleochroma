//! The shared host sequence on the view card, open and folded, and its copied text.
//!
//! The results are delivered to one receiver of the card, the one the render thread uses, so
//! a result older than the newest taken is dropped there.

use super::{
    Scenario, existing_install,
    live_figures_caption::{
        axis_bars, bars, description, expect_copy, expect_dark_card, expect_folded, expect_label,
        expect_no_light, expect_no_light_copy, expect_unmeasured_card, hand_result, library_view,
        set_card_folded, unfold,
    },
};
use crate::support::{Ctx, app::pump};
use pleochroma::{
    color::metrics::{AsetAreaShares, GemOpticalMetrics},
    observation::{ObservationReason, ObservationStatus},
};
use pleochroma_cut::{
    MainWindow, ViewportModel,
    gui::{HarnessResult, HarnessViewReceiver},
};
use pleochroma_editor::host_readings::{DESIGN_MATERIAL, HOST_READINGS, HostAnswer, HostReading};
use slint::ComponentHandle;

/// What the card shows of one answer, written by hand.
#[derive(Clone, Copy)]
enum Card {
    Figures {
        /// The open rows, as a screen reader hears them.
        rows: [&'static str; 6],
        folded: [&'static str; 3],
        caption: &'static str,
        copy: &'static str,
    },
    NoLight,
    Failure,
}

const CARDS: [Card; 5] = [
    Card::Figures {
        rows: [
            "Brilliance 0 %",
            "Fire 1.5 %",
            "Scintillation 40 %",
            "Windowing 5 %",
            "Extinction 29 %",
            "Contrast 27",
        ],
        folded: ["Bril 0", "Wind 5", "Ext 29"],
        caption: "Under the grading tray, head shadow 16\u{b0}",
        copy: "Optical Metrics:\n\
            \u{2022} Scored under the grading tray, head shadow 16\u{b0}\n\
            \u{2022} Brilliance: 0.0%\n\
            \u{2022} Fire: 1.5%\n\
            \u{2022} Scintillation: 40.0%\n\
            \u{2022} Windowing: 5.0%\n\
            \u{2022} Extinction: 29.0%\n\
            \u{2022} Contrast: 27.0\n\
            \u{2022} Zones (ASET-style): Red 44.0% \u{b7} Green 19.0% \u{b7} Blue 16.0% \u{b7} \
            Dark 21.0% (Leak 9.0%, Lost 12.0%)",
    },
    Card::Figures {
        rows: [
            "Brilliance 0 %",
            "Fire, not measured",
            "Scintillation, not measured",
            "Windowing 5 %",
            "Extinction 29 %",
            "Contrast 27",
        ],
        folded: ["Bril 0", "Wind 5", "Ext 29"],
        caption: "Under the grading tray, head shadow 17\u{b0}",
        copy: "Optical Metrics:\n\
            \u{2022} Scored under the grading tray, head shadow 17\u{b0}\n\
            \u{2022} Brilliance: 0.0%\n\
            \u{2022} Windowing: 5.0%\n\
            \u{2022} Extinction: 29.0%\n\
            \u{2022} Contrast: 27.0\n\
            \u{2022} Zones (ASET-style): Red 44.0% \u{b7} Green 19.0% \u{b7} Blue 16.0% \u{b7} \
            Dark 21.0% (Leak 9.0%, Lost 12.0%)",
    },
    Card::NoLight,
    Card::Failure,
    Card::Figures {
        rows: [
            "Brilliance 62 %",
            "Fire 2.5 %",
            "Scintillation 35 %",
            "Windowing 6 %",
            "Extinction 18 %",
            "Contrast 41",
        ],
        folded: ["Bril 62", "Wind 6", "Ext 18"],
        caption: "Under the grading tray, head shadow 22\u{b0}, shown as Ruby",
        copy: "Optical Metrics:\n\
            \u{2022} Scored under the grading tray, head shadow 22\u{b0}, shown as Ruby\n\
            \u{2022} Brilliance: 62.0%\n\
            \u{2022} Fire: 2.5%\n\
            \u{2022} Scintillation: 35.0%\n\
            \u{2022} Windowing: 6.0%\n\
            \u{2022} Extinction: 18.0%\n\
            \u{2022} Contrast: 41.0\n\
            \u{2022} Zones (ASET-style): Red 50.0% \u{b7} Green 20.0% \u{b7} Blue 10.0% \u{b7} \
            Dark 20.0% (Leak 8.0%, Lost 12.0%)",
    },
];

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![Scenario {
        name: "host_readings_keep_zero_absence_and_identity",
        seed: existing_install,
        run: keep_zero_absence_and_identity,
    }]
}

/// The figures of `reading` as the worker gives them.
const fn metrics_of(reading: &HostReading) -> GemOpticalMetrics {
    let (figures, fire) = match reading.answer {
        HostAnswer::Figures => (true, true),
        HostAnswer::FiguresWithoutFire => (true, false),
        HostAnswer::NoReferenceLight | HostAnswer::Failure => (false, false),
    };
    let status = match reading.answer {
        HostAnswer::Figures => ObservationStatus::Measured,
        HostAnswer::FiguresWithoutFire => {
            ObservationStatus::Estimated(ObservationReason::PartialCoverage)
        }
        HostAnswer::NoReferenceLight => {
            ObservationStatus::Unavailable(ObservationReason::MissingReference)
        }
        HostAnswer::Failure => ObservationStatus::Unavailable(ObservationReason::NoGeometry),
    };
    let [red_pct, green_pct, blue_pct, leak_pct, lost_pct] = reading.zones_pct;
    let aset = if figures {
        Some(AsetAreaShares {
            red_pct,
            green_pct,
            blue_pct,
            leak_pct,
            lost_pct,
            contrast: reading.contrast,
        })
    } else {
        None
    };
    GemOpticalMetrics {
        brilliance_pct: reading.brilliance_pct,
        fire_index: reading.fire_pct,
        scintillation_pct: reading.scintillation_pct,
        windowing_pct: reading.windowing_pct,
        extinction_pct: reading.extinction_pct,
        aset,
        status: Some(status),
        measured: figures,
        fire_and_scintillation_measured: fire,
        fire_measured: fire,
        ..hand_result()
    }
}

fn deliver(ui: &MainWindow, receiver: &HarnessViewReceiver, reading: &HostReading) {
    receiver.deliver(
        ui,
        &HarnessResult {
            request: reading.request,
            metrics: metrics_of(reading),
            head_deg: reading.head_deg,
            material: Some(reading.material),
            own_material: Some(DESIGN_MATERIAL),
        },
    );
    pump(200);
}

/// The open and folded card, its title, its caption and its copy, against `card`; no row of
/// another card's figures stays.
fn check(ctx: &mut Ctx<'_>, ui: &MainWindow, card: Card, axis: usize) {
    // The sentence of a view without light belongs to that view alone.
    let dark = matches!(card, Card::NoLight);
    expect_no_light(ctx, dark, "no-light");
    expect_label(ctx, "FACE-UP", true, "card-title");
    let own_rows: &[&str] = match &card {
        Card::Figures { rows, .. } => rows,
        Card::NoLight | Card::Failure => &[],
    };
    for other in CARDS {
        let Card::Figures { rows, .. } = other else {
            continue;
        };
        for row in rows {
            // A failure has no figures, and every one of its rows says so.
            let absent = matches!(card, Card::Failure) && row.ends_with(", not measured");
            if !own_rows.contains(&row) && !absent {
                expect_label(ctx, row, false, "row-of-another-result");
            }
        }
    }
    let viewport = ui.global::<ViewportModel>();
    let caption = viewport.get_figures_caption();
    match card {
        Card::Figures {
            rows,
            folded,
            caption: line,
            copy,
        } => {
            for row in rows {
                expect_label(ctx, row, true, "figure-row");
            }
            expect_label(ctx, "ZONES (ASET-STYLE)", true, "zones");
            ctx.expect(caption == line, "caption", format!("{caption:?}"));
            expect_copy(ctx, ui, "figures-copy", copy);
            expect_folded(ctx, folded);
        }
        Card::NoLight => {
            ctx.expect(caption.is_empty(), "caption", format!("{caption:?}"));
            expect_dark_card(ctx, "open");
            expect_no_light_copy(ctx, ui);
            if set_card_folded(ctx, true) {
                expect_dark_card(ctx, "folded");
                unfold(ctx);
            }
        }
        Card::Failure => {
            expect_unmeasured_card(ctx, ui, axis);
            expect_copy(ctx, ui, "failure-copy", "");
            expect_folded(
                ctx,
                [
                    "Bril, not measured",
                    "Wind, not measured",
                    "Ext, not measured",
                ],
            );
        }
    }
}

/// Fails when a measured zero is drawn or copied as missing, an absent figure as a
/// number or with a bar, the recovery keeps an earlier caption, or an older result delivered
/// after a newer one changes the card (without the request check of `newest_only`).
fn keep_zero_absence_and_identity(ctx: &mut Ctx<'_>) {
    let Some(ui) = library_view(ctx) else {
        return;
    };
    let axis = axis_bars(&ui);
    let receiver = HarnessViewReceiver::default();
    let mut executed = Vec::new();
    let mut drawn = Vec::new();
    for (reading, card) in HOST_READINGS.iter().zip(CARDS) {
        deliver(&ui, &receiver, reading);
        check(ctx, &ui, card, axis);
        drawn.push(bars(ctx));
        if executed.is_empty() {
            let flagged = description(ctx, "Extinction 29 %");
            ctx.expect(
                flagged.as_deref() == Some("outside the usual range"),
                "measured-flag",
                format!("{flagged:?}"),
            );
        }
        executed.push(reading.request);
    }
    ctx.expect(
        executed == [11, 12, 13, 14, 15],
        "host-cases",
        format!("requests {executed:?}"),
    );
    // All figures, then without Fire and Scintillation (two bars less), then the sentence
    // in place of every row, then the failure (no figure bar), then all again.
    let all = drawn.first().copied().unwrap_or_default();
    let wanted = [all, all.saturating_sub(2), 0, axis, all];
    ctx.expect(
        all >= 6 + axis && drawn[..] == wanted,
        "figure-bars",
        format!("{drawn:?} bars, wanted {wanted:?}"),
    );

    // The first result and the failure arrive again, after the recovery.
    for late in [&HOST_READINGS[0], &HOST_READINGS[3]] {
        deliver(&ui, &receiver, late);
        check(ctx, &ui, CARDS[4], axis);
    }
    ctx.check_health("view card after the host sequence");
}
