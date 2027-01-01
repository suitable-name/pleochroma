//! The picker in the wired window: its result row and its sliders.

use super::{element, open_picker, sliced_window};
use crate::support::{Ctx, SecondaryWindow, app::{pump, wait_until}};
use pleochroma_cut::{ColorPatternModel, ColorPatternWindow, harness_support};
use slint::ComponentHandle;
use std::time::Duration;
use uiprobe::AccessibleRole;

/// Opens the pattern window and the picker on the first tile of its top layer.
fn window_with_picker(ctx: &mut Ctx<'_>) -> Option<ColorPatternWindow> {
    let window = sliced_window(ctx)?;
    let opened = open_picker(&window.global::<ColorPatternModel>());
    ctx.expect(opened, "pattern-picker-open", "the picker did not open")
        .then_some(window)
}

/// The real sentences in the real font: each stands inside its box.
pub(super) fn result_fits_its_box(ctx: &mut Ctx<'_>) {
    let Some(window) = window_with_picker(ctx) else {
        return;
    };
    let model = window.global::<ColorPatternModel>();
    for (lch, outside) in [([50.0, 150.0, 40.0], true), ([50.0, 10.0, 40.0], false)] {
        model.invoke_picker_lch_changed(lch[0], lch[1], lch[2]);
        pump(500);
        wait_until(Duration::from_secs(60), || !model.get_picker_solving());
        pump(300);
        let sentence = model.get_picker_result_text();
        // The box comes before the text inside it.
        let found: Vec<_> = Ctx::secondary_view(SecondaryWindow::ColorPattern)
            .map_or_default(|view| view.by_label(&sentence))
            .into_iter()
            .filter(|e| e.accessible_role() == Some(AccessibleRole::Text))
            .map(|e| (e.absolute_position().y, e.size().height))
            .collect();
        let fits = match (found.first(), found.last()) {
            (Some(&(top, height)), Some(&(text_top, text_height))) => {
                let inside = text_top - top >= 7.9
                    && (top + height) - (text_top + text_height) >= 7.9;
                inside && (outside || (height - 60.0).abs() < 0.5)
            }
            _ => false,
        };
        ctx.expect(
            fits && sentence.contains("Outside sRGB") == outside,
            "pattern-picker-result-fits",
            format!("{sentence:?}: box and text {found:?}"),
        );
    }
    model.invoke_picker_cancelled();
    pump(300);
    ctx.check_health("the result of the color picker");
}

/// While the solver is held, the row says so in its sentence and nowhere else.
pub(super) fn says_once_that_it_works(ctx: &mut Ctx<'_>) {
    let Some(window) = window_with_picker(ctx) else {
        return;
    };
    let model = window.global::<ColorPatternModel>();
    let hold = harness_support::COLOR_SOLVES.block();
    model.invoke_picker_lch_changed(45.0, 55.0, 20.0);
    pump(400);
    wait_until(Duration::from_secs(10), || hold.waiting() == 1);
    let extra = element("Solving...", AccessibleRole::Text).is_some();
    ctx.expect(
        model.get_picker_solving()
            && model
                .get_picker_result_text()
                .starts_with("Working out the color in the stone.")
            && !extra,
        "pattern-picker-working-once",
        format!(
            "solving {}, extra line {extra}, sentence {:?}",
            model.get_picker_solving(),
            model.get_picker_result_text()
        ),
    );
    hold.release();
    wait_until(Duration::from_secs(60), || !model.get_picker_solving());
    model.invoke_picker_cancelled();
    pump(300);
    ctx.check_health("a held solve in the color picker");
}

/// The sliders of the plane and the hue strip move the color of the wired window.
pub(super) fn worked_through_its_sliders(ctx: &mut Ctx<'_>) {
    let Some(window) = window_with_picker(ctx) else {
        return;
    };
    let model = window.global::<ColorPatternModel>();
    model.invoke_picker_lch_changed(45.0, 40.0, 20.0);
    pump(500);
    for label in ["Chroma", "Lightness", "Hue in Degrees"] {
        let found = element(label, AccessibleRole::Slider);
        let there = found.is_some();
        if let Some(slider) = found {
            slider.invoke_accessible_increment_action();
        }
        pump(300);
        ctx.expect(there, "pattern-picker-slider", format!("no slider {label}"));
    }
    let lch = [
        model.get_picker_l(),
        model.get_picker_c(),
        model.get_picker_h(),
    ];
    ctx.expect(
        lch.iter()
            .zip([47.0, 42.0, 25.0])
            .all(|(found, wanted)| (found - wanted).abs() < 1e-3),
        "pattern-picker-slider-moves",
        format!("lightness, chroma and hue are {lch:?}"),
    );
    model.invoke_picker_cancelled();
    pump(300);
    ctx.check_health("the sliders of the color picker");
}
