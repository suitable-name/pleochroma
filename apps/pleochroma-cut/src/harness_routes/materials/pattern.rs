//! The Color Pattern window: of a material (from the Material Editor) and of the stone (from
//! the Stone tab).

use super::editor;
use crate::harness_routes::lists::pick_entry;
use crate::{
    ColorPatternModel, ColorPatternWindow, GuideModel,
    harness_routes::{
        control::Control,
        operator::{Operator, Pause},
        stone::panel::{self, STONE},
        table::Step,
    },
    harness_support::{self, SecondaryWindow, verdicts},
};
use pleochroma_cut_core::material::pattern::{ColorPattern, PatternColor};
use pleochroma_editor::guide::viewing_events::PATTERN_SAVED;
use slint::{ComponentHandle, Model};
use std::time::Duration;
use uiprobe::AccessibleRole;

/// The pattern window.
const WINDOW: SecondaryWindow = SecondaryWindow::ColorPattern;

/// The lesson whose pattern belongs to a material.
const MATERIAL_LESSON: &str = "viewing-color-pattern";

/// How long the zone colors may take to solve.
const SOLVE_TIMEOUT: Duration = Duration::from_secs(60);

/// The height of a closed layer card: the head of an open one.
const CARD_HEAD: f32 = 48.0;

/// The zones the zone lesson colors, each with its variant.
const ZONES: [(&str, &str); 2] = [("Core", "Rubellite"), ("Rim", "Verdelite")];
const RUBELLITE_KEY: &str = "tourmaline.rubellite";
const VERDELITE_KEY: &str = "tourmaline.verdelite";

/// The control `label` of the pattern window.
const fn in_window(label: &str) -> Control<'_> {
    Control::named(label).in_window(WINDOW)
}

/// The pattern window, which an earlier press opened.
fn window() -> Result<ColorPatternWindow, String> {
    harness_support::color_pattern_window()
        .ok_or_else(|| "the Color Pattern window is not open".to_owned())
}

/// Opens the pattern window: Add Pattern... of the material, or Color Pattern... of the stone.
pub(super) fn opened(op: &mut dyn Operator, step: Step<'_>) -> Result<(), String> {
    if step.lesson == MATERIAL_LESSON {
        editor::open(op)?;
        editor::press_in_body(
            op,
            Control::named("Add Pattern...").role(AccessibleRole::Button),
        )?;
    } else {
        panel::show_tab(op, STONE)?;
        panel::press_in_panel(
            op,
            Control::named("Color Pattern...")
                .role(AccessibleRole::Button)
                .inside_component(panel::PANEL),
        )?;
    }
    op.wait_for("the Color Pattern window did not open", &mut || {
        harness_support::color_pattern_window().is_some()
    })?;
    op.attach(WINDOW)?;
    op.pause(Pause::Result)
}

/// Waits until the window's colors are solved and its picture is no longer being made.
fn settled(op: &mut dyn Operator, model: &ColorPatternModel<'_>) -> Result<(), String> {
    if op.wait(SOLVE_TIMEOUT, &mut || {
        !model.get_solving_colors() && model.get_render_state() != 2
    }) {
        Ok(())
    } else {
        Err("the pattern's colors did not finish solving".to_owned())
    }
}

/// Picks the Watermelon tile of the Start From gallery, which closes the gallery.
pub(super) fn template_picked(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    let window = window()?;
    let model = window.global::<ColorPatternModel>();
    op.press(in_window("Start From..."))?;
    op.wait_for("Start From did not open the gallery", &mut || {
        model.get_gallery_open()
    })?;
    op.pause(Pause::Menu)?;
    op.press(in_window("Watermelon").role(AccessibleRole::Button))?;
    op.wait_for("the Watermelon tile did not close the gallery", &mut || {
        !model.get_gallery_open()
    })?;
    settled(op, &model)?;
    op.pause(Pause::Result)
}

/// Presses the button that stores the pattern and closes the window.
fn store(op: &mut dyn Operator, label: &str) -> Result<(), String> {
    op.press(in_window(label).role(AccessibleRole::Button))?;
    op.wait_for("the Color Pattern window did not close", &mut || {
        harness_support::color_pattern_window().is_none()
    })?;
    op.credit("ColorPatternModel.save");
    op.detach();
    op.pause(Pause::Result)
}

/// Saves the Watermelon to the material, then closes the Material Editor: the next step looks
/// at the stone.
pub(super) fn watermelon_saved(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    op.press(in_window("Slice"))?;
    op.pause(Pause::Result)?;
    store(op, "Save to Material")?;
    editor::close_with(op, "Cancel")
}

/// Selects the layer called `name` with a press on the head of its card (a card's label reads
/// "kind: name"; the selected card holds controls of its own below the head).
fn select_zone(op: &mut dyn Operator, name: &str) -> Result<(), String> {
    let suffix = format!(": {name}");
    let cards = Control::component("PatternLayerCard").in_window(WINDOW);
    let card = op
        .find(cards)
        .into_iter()
        .find(|card| card.label.ends_with(&suffix))
        .ok_or_else(|| format!("the pattern has no layer {name:?}"))?;
    if card.checked == Some(true) {
        return Ok(());
    }
    let head = card.rect.h.min(CARD_HEAD);
    op.click_at(
        Some(WINDOW),
        (card.rect.center().0, card.rect.y + head / 2.0),
    )?;
    op.pause(Pause::Menu)?;
    let selected = op
        .find(cards)
        .into_iter()
        .any(|card| card.label.ends_with(&suffix) && card.checked == Some(true));
    if selected {
        Ok(())
    } else {
        Err(format!("the press on layer {name:?} did not select it"))
    }
}

fn selected_zone(model: &ColorPatternModel<'_>, name: &str) -> Option<i32> {
    let index = usize::try_from(model.get_selected_row()).ok()?;
    let row = model.get_zone_rows().row_data(index)?;
    (row.selected && row.name == name).then_some(row.id)
}

fn variant_shown(
    model: &ColorPatternModel<'_>, zone: &str, id: i32, entry: &str, caption: &str,
) -> bool {
    let picked = usize::try_from(model.get_variant_index())
        .ok()
        .and_then(|index| model.get_variant_labels().row_data(index));
    selected_zone(model, zone) == Some(id)
        && picked.is_some_and(|label| label == entry)
        && model.get_variant_caption() == caption
}

/// Gives the layer `zone` the color of the variant `variant` with the From variant list.
fn zone_takes(op: &mut dyn Operator, zone: &str, variant: &str) -> Result<(), String> {
    select_zone(op, zone)?;
    let window = window()?;
    let model = window.global::<ColorPatternModel>();
    let id = selected_zone(&model, zone)
        .ok_or_else(|| format!("the Color Pattern model did not select {zone:?}"))?;
    let labels: Vec<String> = model
        .get_variant_labels()
        .iter()
        .map(|label| label.to_string())
        .collect();
    let wanted = verdicts::variant_index(&labels, variant)?;
    let entry = usize::try_from(wanted)
        .ok()
        .and_then(|at| labels.get(at))
        .ok_or_else(|| format!("the From variant list has no entry {wanted}"))?;
    let caption = format!("From {variant}");
    let mut holds_variant = || {
        harness_support::color_pattern_window()
            .is_some_and(|active| std::ptr::eq(active.window(), window.window()))
            && variant_shown(&model, zone, id, entry, &caption)
    };
    if !holds_variant() {
        pick_entry(
            op,
            in_window("From variant").role(AccessibleRole::Combobox),
            entry,
        )?;
        op.wait_for(&format!("layer {zone:?} did not confirm {entry:?}"), &mut holds_variant)?;
    }
    settled(op, &model)?;
    op.pause(Pause::Result)?;
    if !holds_variant() {
        return Err(format!("layer {zone:?} lost {entry:?} after its colors settled"));
    }
    Ok(())
}

fn saved_variant_pair(pattern: &ColorPattern) -> bool {
    let [core] = pattern.zones.as_slice() else {
        return false;
    };
    core.name == "Core" && pattern.base.name == "Rim"
        && matches!(&core.color, PatternColor::Variant { key, .. } if key == RUBELLITE_KEY)
        && matches!(&pattern.base.color, PatternColor::Variant { key, .. } if key == VERDELITE_KEY)
}

fn stored_variant_pair() -> bool {
    crate::gui::harness_design().is_some_and(|design| {
        design.material.name.as_deref().is_some_and(|name| name.eq_ignore_ascii_case("Tourmaline"))
            && design.material.color_pattern_override.as_ref().is_some_and(saved_variant_pair)
    })
}

/// Gives Core and Rim their variants, then Done. The guide waits for the saved pattern and for
/// the colored zones, so this is the route of both; the second finds the window closed.
pub(super) fn zones_from_variants(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    if harness_support::color_pattern_window().is_none() {
        let ui = op.ui();
        let guide = ui.global::<GuideModel>();
        return op.wait_for(
            "the window is closed and the design does not hold Rubellite in Core and Verdelite in Rim",
            &mut || guide.get_step_done() && stored_variant_pair(),
        );
    }
    for (zone, variant) in ZONES {
        zone_takes(op, zone, variant)?;
    }
    let before = harness_support::tutorial_event_count(PATTERN_SAVED);
    store(op, "Done")?;
    op.wait_for("Done did not store the Core Rubellite and Rim Verdelite in the design", &mut || {
        harness_support::tutorial_event_count(PATTERN_SAVED) == before + 1
            && stored_variant_pair()
    })
}

#[cfg(test)]
mod tests {
    use super::{
        ColorPatternModel, ColorPatternWindow, PatternColor, RUBELLITE_KEY, VERDELITE_KEY,
        saved_variant_pair, variant_shown,
    };
    use crate::harness_support::seed_pattern_variant_readback_fixture;
    use pleochroma::optics::materials::variants::built_in_variants;
    use pleochroma_cut_core::material::pattern::{PatternAxis, TemplateId, template};
    use pleochroma_cut_ui_units::on_ui_thread;
    use slint::ComponentHandle;

    #[test]
    fn variant_readback_follows_the_selected_layer_and_current_menu_entry() {
        on_ui_thread(|| {
            let window = ColorPatternWindow::new().expect("the Color Pattern window");
            let model = window.global::<ColorPatternModel>();
            let entry = "Verdelite (Estimated)";
            let caption = "From Verdelite";
            let original = ["Rubellite", entry];
            let reordered = [entry, "Rubellite"];
            let shown = || variant_shown(&model, "Rim", 0, entry, caption);

            seed_pattern_variant_readback_fixture(&model, 1, original, 2, "");
            assert!(!shown(), "the index alone is insufficient");
            seed_pattern_variant_readback_fixture(&model, 1, original, 2, caption);
            assert!(shown());
            assert!(!variant_shown(&model, "Rim", 21, entry, caption));
            seed_pattern_variant_readback_fixture(&model, 0, original, 2, caption);
            assert!(!shown(), "the other layer is selected");
            seed_pattern_variant_readback_fixture(&model, 1, original, 2, caption);
            assert!(shown());

            seed_pattern_variant_readback_fixture(&model, 1, reordered, 2, caption);
            assert!(!shown(), "the old index now names a different variant");
            seed_pattern_variant_readback_fixture(&model, 1, reordered, 1, caption);
            assert!(shown());
        });
    }

    #[test]
    fn the_saved_pair_requires_the_two_variant_keys_on_their_own_layers() {
        let variants = built_in_variants("Tourmaline");
        let variant = |key| {
            let item = variants.iter().find(|item| item.key == key).expect("a built-in variant");
            PatternColor::from_variant(item)
        };
        let mut pattern = template(TemplateId::Watermelon, PatternAxis::TABLE_NORMAL);
        assert!(!saved_variant_pair(&pattern));
        pattern.zones[0].color = variant(RUBELLITE_KEY);
        assert!(!saved_variant_pair(&pattern), "a correct Core alone is insufficient");
        pattern.base.color = variant(VERDELITE_KEY);
        assert!(saved_variant_pair(&pattern));

        let mut swapped = pattern.clone();
        std::mem::swap(&mut swapped.zones[0].color, &mut swapped.base.color);
        assert!(!saved_variant_pair(&swapped));

        let PatternColor::Variant { key, .. } = &mut pattern.base.color else {
            panic!("Rim was assigned a variant");
        };
        *key = "user.verdelite".to_owned();
        assert!(!saved_variant_pair(&pattern), "the label can stay while the key changes");
    }
}
