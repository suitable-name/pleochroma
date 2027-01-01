//! Material-editor lists that copy coefficients and follow the selected model row.

use super::{advanced_mode, stone_tab};
use crate::support::{Ctx, HarnessApp, app::pump, driving, effects::Credit, material_editor};
use pleochroma_cut::{DispersionEditorModel, InclusionFamiliesModel, MainWindow, harness_routes::control::Control};
use pleochroma_editor::material_editor::dispersion::ModelKind;
use slint::{ComponentHandle, Model, platform::PointerEventButton};
use uiprobe::{AccessibleRole, ElementHandle};

const FAMILY_KIND: &str = "Family 1 Kind";
const COPY_FROM: &str = "Copy Coefficients from a Built-In Material";
const DISPERSION_COEFFICIENTS: &str = "MaterialDispersionCoefficients";

/// The element of the material editor labelled `label` (of `role`, when one is named), with
/// the dialog's body scrolled until it shows.
pub(in crate::scenarios) fn editor_element(
    app: &HarnessApp,
    label: &str,
    role: Option<AccessibleRole>,
) -> Option<ElementHandle> {
    for _ in 0..40 {
        let found = app
            .main_view()
            .by_label(label)
            .into_iter()
            .find(|e| role.is_none() || e.accessible_role() == role);
        if found.is_some() {
            return found;
        }
        let area = app
            .main_view()
            .root
            .query_descendants()
            .match_inherits("MaterialEditorDialog")
            .find_first()?
            .query_descendants()
            .match_inherits("ScrollView")
            .find_first()?;
        area.scroll(0.0, -200.0);
        pump(200);
    }
    None
}

/// Opens the list of the combo box `label` and presses `entry`.
pub(in crate::scenarios) fn pick_in_editor(app: &HarnessApp, label: &str, entry: &str) -> bool {
    let Some(combo) = editor_element(app, label, Some(AccessibleRole::Combobox)) else {
        return false;
    };
    pick_combo_entry(app, &combo, entry)
}

/// Picks a coefficient source through the live list. The caller verifies the copied data.
pub(in crate::scenarios) fn pick_coefficients(
    app: &HarnessApp,
    control: Control<'_>,
    entry: &str,
) -> Result<Credit, String> {
    driving::scroll_to(app, "MaterialEditorDialog", control)?;
    let view = app.main_view();
    let combos = control.find_all(&view);
    let [combo] = combos.as_slice() else {
        return Err(format!("expected one live coefficient list for {:?}", control.label()));
    };
    let credit = Credit::touched(&view.root, combo);
    if !pick_combo_entry(app, combo, entry) {
        credit.failed();
        return Err(format!("{:?} did not open an enabled {entry:?} row", control.label()));
    }
    Ok(credit)
}

fn pick_combo_entry(app: &HarnessApp, combo: &ElementHandle, entry: &str) -> bool {
    combo.invoke_accessible_expand_action();
    pump(300);
    let item = app
        .main_view()
        .by_label(entry)
        .into_iter()
        .find(|e| {
            e.accessible_role() == Some(AccessibleRole::ListItem)
                && e.accessible_enabled() != Some(false)
                && e.size().width > 0.0 && e.size().height > 0.0
        });
    item.is_some_and(|item| {
        item.mock_single_click(PointerEventButton::Left);
        pump(300);
        true
    })
}

fn combo_shows(app: &HarnessApp, label: &str) -> Option<String> {
    editor_element(app, label, Some(AccessibleRole::Combobox))
        .and_then(|combo| combo.accessible_value())
        .map(|value| value.to_string())
}

/// Reads each Sellmeier-three-term coefficient via its exact accessible field.
pub(in crate::scenarios) fn sellmeier_fields(
    app: &HarnessApp,
    prefix: &str,
    owner: &str,
) -> Result<Vec<String>, String> {
    ModelKind::Sellmeier3.labels().iter().map(|name| {
        let label = format!("{prefix} {name}");
        let field = Control::named(&label).role(AccessibleRole::TextInput).inside_component(owner);
        driving::scroll_to(app, "MaterialEditorDialog", field)?;
        driving::field_text(app, field).ok_or_else(|| format!("{label} has no readable value"))
    }).collect()
}

/// The combo boxes of the material editor follow their rows after a pick.
pub(super) fn a_follow_combo_shows_the_model_after_a_refusal_and_a_new_list(ctx: &mut Ctx<'_>) {
    let Some(ui) = stone_tab(ctx) else {
        return;
    };
    advanced_mode(&ui);
    if !ctx.expect(
        material_editor::open_on(&ui, ""),
        "material-editor-opens",
        "the Material Editor did not open on a new custom material",
    ) {
        return;
    }
    let families = ui.global::<InclusionFamiliesModel>();
    families.invoke_add_family();
    pump(300);

    let picked = pick_in_editor(ctx.app, FAMILY_KIND, "Plates");
    let after_pick = combo_shows(ctx.app, FAMILY_KIND);
    let rows = families.get_rows();
    if let Some(mut row) = rows.row_data(0) {
        row.kind = 0;
        rows.set_row_data(0, row);
    }
    pump(300);
    let after_reset = combo_shows(ctx.app, FAMILY_KIND);
    ctx.expect(
        picked
            && after_pick.as_deref() == Some("Plates")
            && after_reset.as_deref() == Some("Needles"),
        "family-kind-follows-the-row",
        format!("picked {picked}, then {after_pick:?}, after the reset {after_reset:?}"),
    );

    check_dispersion_copy(ctx, &ui);
    ctx.check_health("combo boxes of the material editor");
}

fn check_dispersion_copy(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let switched = editor_element(ctx.app, "Coefficients", None).is_some_and(|switch| {
        switch.invoke_accessible_default_action();
        pump(300);
        true
    });
    let kind = pick_in_editor(ctx.app, "Dispersion Model", "Sellmeier, 3 Terms");
    let dispersion = ui.global::<DispersionEditorModel>();
    let options = dispersion.invoke_copy_options(1);
    let (Some(prompt), Some(name)) = (options.row_data(0), options.row_data(2)) else {
        ctx.expect(false, "copy-entries", "Copy From has no third entry");
        return;
    };
    let fields = |app: &HarnessApp| sellmeier_fields(app, "Coefficient", DISPERSION_COEFFICIENTS);
    let before = fields(ctx.app);
    let copy = Control::named(COPY_FROM)
        .role(AccessibleRole::Combobox)
        .inside_component(DISPERSION_COEFFICIENTS);
    let credit = match pick_coefficients(ctx.app, copy, name.as_str()) {
        Ok(credit) => credit,
        Err(why) => {
            ctx.expect(false, "copy-from-opens", why);
            return;
        }
    };
    let shown = combo_shows(ctx.app, COPY_FROM);
    let prompt_restored = switched && kind && shown.as_deref() == Some(prompt.as_str());
    ctx.expect(
        prompt_restored,
        "copy-from-shows-its-first-entry",
        format!("switched {switched}, model {kind}, the box reads {shown:?}"),
    );
    let copied = fields(ctx.app);
    let wanted: Vec<String> = (0..6)
        .map(|index| dispersion.invoke_coefficient(1, name.clone(), index).to_string())
        .collect();
    let changed = before.as_ref().is_ok_and(|values| values != &wanted)
        && copied.as_ref().is_ok_and(|values| values == &wanted);
    ctx.expect(
        changed,
        "copied-coefficients",
        format!("{name}: the fields read {copied:?}, expected {wanted:?}; before {before:?}"),
    );
    credit.judge(prompt_restored && changed);
    match pick_coefficients(ctx.app, copy, prompt.as_str()) {
        Ok(credit) => {
            let unchanged = changed && fields(ctx.app) == copied;
            credit.judge(unchanged);
            ctx.expect(
                unchanged,
                "first-entry-copies-nothing",
                "picking the first entry of Copy From changed a coefficient field",
            );
        }
        Err(why) => {
            ctx.expect(false, "first-entry-copies-nothing", why);
        }
    }
}
