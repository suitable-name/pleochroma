//! The scan card: Choose File after a refused first file, and the File units box of a scan of a
//! saved plan.

use super::super::super::{Scenario, existing_install};
use super::super::open_planner;
use super::{CUBE_WITH_HOLE_OBJ, save_as};
use crate::support::{Ctx, SecondaryWindow, driving, effects::Credit, library_designs, reach};
use pleochroma_cut::{
    RoughPlanModel, RoughPlannerWindow, harness_routes::control::Control, harness_support,
};
use slint::{ComponentHandle, Model, platform::Key};
use std::{fs, time::Duration};
use uiprobe::AccessibleRole;

const UNIT_BOX: &str = "Unit of the Numbers in a Mesh File";

/// A cube whose sides are 0.034 units: a file in meters.
const CUBE_IN_METERS_OBJ: &str = "\
v 0 0 0
v 0.034 0 0
v 0.034 0.034 0
v 0 0.034 0
v 0 0 0.034
v 0.034 0 0.034
v 0.034 0.034 0.034
v 0 0.034 0.034
f 1 3 2
f 1 4 3
f 5 6 7
f 5 7 8
f 1 2 6
f 1 6 5
f 4 8 7
f 4 7 3
f 1 5 8
f 1 8 4
f 2 3 7
f 2 7 6
";

/// A cube of 2 mm in centimeters, inside the 10 mm cube of [`CUBE_WITH_HOLE_OBJ`].
const INCLUSION_IN_CM_OBJ: &str = "\
v 0.3 0.3 0.3
v 0.5 0.3 0.3
v 0.5 0.5 0.3
v 0.3 0.5 0.3
v 0.3 0.3 0.5
v 0.5 0.3 0.5
v 0.5 0.5 0.5
v 0.3 0.5 0.5
f 1 3 2
f 1 4 3
f 5 6 7
f 5 7 8
f 1 2 6
f 1 6 5
f 4 8 7
f 4 7 3
f 1 5 8
f 1 8 4
f 2 3 7
f 2 7 6
";

/// Expands the Scan Card's File units box and takes the next unit with Down.
fn next_unit(ctx: &Ctx<'_>, window: &RoughPlannerWindow) -> Result<Credit, String> {
    let combo = Control::named(UNIT_BOX)
        .role(AccessibleRole::Combobox)
        .in_window(SecondaryWindow::RoughPlanner)
        .inside_component("ScanCard");
    let expanded = || harness_support::open_popup(window.window()).is_some();
    if expanded() {
        return Err("a popup was already open before pressing File units".to_owned());
    }
    let press = driving::press(ctx.app, combo)?;
    let bound = Duration::from_secs(5);
    if let Err(why) = reach("File units opens its choices", bound, expanded) {
        press.failed();
        return Err(why);
    }
    driving::stroke_for(window.window(), slint::SharedString::from(Key::DownArrow), 0);
    // A re-read can remove the box while the file is being read.
    if expanded() {
        driving::stroke_for(window.window(), slint::SharedString::from(Key::Escape), 0);
        if let Err(why) = reach("Escape closes File units", bound, || !expanded()) {
            press.failed();
            return Err(why);
        }
    }
    Ok(press)
}

/// A refused first file keeps the card: Choose File... is there (its picker is cancelled), and
/// the unit m in File units reads that file, which becomes the rough.
pub(super) fn scan_card_choose_file(
    ctx: &mut Ctx<'_>,
    window: &RoughPlannerWindow,
    model: &RoughPlanModel<'_>,
) {
    let path = ctx.scratch_file("meters.obj");
    if fs::write(&path, CUBE_IN_METERS_OBJ).is_err() {
        ctx.expect(false, "scan-file", "the scratch OBJ could not be written");
        return;
    }
    // The scan card sits in the Rough step: a closed step builds no controls.
    model.set_open_step(0);
    harness_support::queue_picker_path(&path);
    model.invoke_import_obj();
    let refused = ctx.wait_for("the file is refused", Duration::from_secs(30), || {
        !model.get_mesh_busy()
            && model.get_scan_verdict() < 0
            && model.get_scan_can_reread()
            && model.get_scan_refusal_file() == "meters.obj"
            && !model.get_scan_refusal_text().is_empty()
    });
    if !refused {
        return;
    }
    harness_support::queue_picker_cancel();
    let button = Control::named("Choose File...").in_window(SecondaryWindow::RoughPlanner);
    let press = match driving::press(ctx.app, button) {
        Ok(press) => press,
        Err(why) => {
            ctx.expect(false, "scan-choose-file", why);
            return;
        }
    };
    if !ctx.wait_for("the picker is asked", Duration::from_secs(2), || {
        harness_support::pending_picker_answers() == 0
    }) {
        press.failed();
        return;
    }
    press.verified();
    // From centimeters the box takes meters.
    model.set_mesh_unit_index(1);
    let units = match next_unit(ctx, window) {
        Ok(press) => press,
        Err(why) => {
            ctx.expect(false, "scan-unit-box", why);
            return;
        }
    };
    let read = ctx.wait_for("the same file is read in meters", Duration::from_secs(30), || {
        !model.get_mesh_busy()
            && model.get_scan_verdict() >= 0
            && model.get_mesh_unit_index() == 2
            && model.get_scan_file() == "meters.obj"
    });
    let measured = ctx.expect(
        read && model.get_scan_size_text().starts_with("34.0")
            && model.get_scan_refusal_text().is_empty(),
        "scan-unit-rereads",
        format!("the scan size reads {:?}", model.get_scan_size_text()),
    );
    units.judge(measured);
    if read && let Err(why) = scan_menu_replaces_and_rereads(ctx, model) {
        ctx.expect(false, "scan-replace-and-reread", why);
    }
    model.set_mesh_unit_index(0);
}

fn scan_menu_choice(ctx: &Ctx<'_>, choice: &str) -> Result<crate::support::effects::Credit, String> {
    let scope = SecondaryWindow::RoughPlanner;
    let menu = Control::named("Scan Menu").in_window(scope).inside_component("ScanCard");
    let opened = driving::press(ctx.app, menu)?;
    let entry = Control::named(choice).in_window(scope);
    let shown = crate::support::reach("the Scan Menu shows its action", Duration::from_secs(5), || {
        Ctx::secondary_view(scope).is_some_and(|view| !entry.find_all(&view).is_empty())
    });
    opened.judge(shown.is_ok());
    shown?;
    driving::press(ctx.app, entry)
}

fn scan_menu_replaces_and_rereads(
    ctx: &Ctx<'_>,
    model: &RoughPlanModel<'_>,
) -> Result<(), String> {
    let file = ctx.scratch_file("scan-replacement.obj");
    fs::write(&file, CUBE_IN_METERS_OBJ.replace("0.034", "0.025"))
        .map_err(|why| why.to_string())?;
    harness_support::queue_picker_path(&file);
    let replaced = scan_menu_choice(ctx, "Replace Scan...")?;
    let size_is = |start: &str| {
        model.get_scan_file().as_str() == "scan-replacement.obj"
            && model.get_scan_size_text().starts_with(start)
            && !model.get_mesh_busy() && model.get_scan_verdict() >= 0
            && harness_support::pending_picker_answers() == 0
    };
    let bound = Duration::from_secs(30);
    let landed = crate::support::reach("the replacement is a 25 mm scan", bound, || size_is("25.0"));
    replaced.judge(landed.is_ok());
    landed?;

    fs::write(&file, CUBE_IN_METERS_OBJ.replace("0.034", "0.042"))
        .map_err(|why| why.to_string())?;
    let reread = scan_menu_choice(ctx, "Re-read")?;
    let landed = crate::support::reach("Re-read uses the revised bytes of the same file", bound, || size_is("42.0"));
    reread.judge(landed.is_ok());
    landed
}

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![Scenario {
        name: "an_inclusion_of_a_saved_scan_is_read_in_the_chosen_unit",
        seed: existing_install,
        run: an_inclusion_of_a_saved_scan_is_read_in_the_chosen_unit,
    }]
}

/// Reopens the saved scan after restart and waits for its scan report.
fn open_saved_scan(ctx: &mut Ctx<'_>) -> Option<RoughPlannerWindow> {
    let window = open_planner(ctx)?;
    let model = window.global::<RoughPlanModel>();
    ctx.wait_for("the saved plans are listed", Duration::from_secs(15), || {
        model.get_saved_plans().row_count() > 0
    });
    let Some(row) = model
        .get_saved_plans()
        .iter()
        .find(|row| row.name.as_str() == "Scan")
    else {
        ctx.expect(false, "saved-scan", "the saved plan of the scan is not listed");
        return None;
    };
    model.invoke_open_saved(row.id);
    let loaded = ctx.wait_for("the plan is opened", Duration::from_secs(30), || {
        !model.get_loaded_banner().is_empty() && model.get_scan_verdict() >= 0
    });
    loaded.then_some(window)
}

/// A scan of a saved plan has no file: the unit box only sets the unit, and an inclusion file in
/// centimeters is read in it.
fn an_inclusion_of_a_saved_scan_is_read_in_the_chosen_unit(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_with_library(&library_designs()) {
        return;
    }
    let Some(window) = open_planner(ctx) else {
        return;
    };
    let model = window.global::<RoughPlanModel>();
    let rough = ctx.scratch_file("saved_cube.obj");
    let inclusion = ctx.scratch_file("inclusion_cm.obj");
    if fs::write(&rough, CUBE_WITH_HOLE_OBJ).is_err()
        || fs::write(&inclusion, INCLUSION_IN_CM_OBJ).is_err()
    {
        ctx.expect(false, "scan-file", "a scratch OBJ could not be written");
        return;
    }
    harness_support::queue_picker_path(&rough);
    model.invoke_import_obj();
    if !ctx.wait_for("the scan is read", Duration::from_secs(30), || {
        !model.get_mesh_busy() && model.get_scan_verdict() >= 0
    }) {
        return;
    }
    model.set_use_filter(false);
    model.set_max_designs(1);
    model.invoke_plan();
    if !ctx.wait_for("the scan is planned", Duration::from_secs(180), || {
        !model.get_running() && model.get_results().row_count() > 0
    }) {
        return;
    }
    if !save_as(ctx, &model, "Scan") || !ctx.restart("after saving the scan", || Ok(())) {
        return;
    }
    let Some(window) = open_saved_scan(ctx) else {
        return;
    };
    let model = window.global::<RoughPlanModel>();
    model.set_open_step(0);
    model.set_mesh_unit_index(0);
    crate::support::app::pump(300);
    let scan = || {
        (
            model.get_loaded_banner(),
            model.get_scan_file(),
            model.get_scan_size_text(),
            model.get_scan_stats(),
            model.get_scan_verdict(),
        )
    };
    let saved_scan = scan();
    if !ctx.expect(
        model.get_base_kind() == 3 && !model.get_scan_can_reread() && !saved_scan.2.is_empty(),
        "saved-scan",
        "the loaded plan does not have a measured scan without its source file",
    ) {
        return;
    }
    let units = match next_unit(ctx, &window) {
        Ok(press) => press,
        Err(why) => {
            ctx.expect(false, "scan-unit-box", why);
            return;
        }
    };
    if !ctx.expect(
        model.get_mesh_unit_index() == 1 && !model.get_mesh_busy()
            && !model.get_scan_can_reread() && scan() == saved_scan,
        "scan-unit-box",
        "choosing centimeters did not leave the saved rough scan intact",
    ) {
        units.failed();
        return;
    }
    harness_support::queue_picker_path(&inclusion);
    model.set_inclusion_kind_index(0);
    // Without a margin the row gives the file's own size, which tells the unit it was read in.
    model.set_inclusion_margin("0".into());
    model.invoke_add_inclusion();
    let added = ctx.wait_for("the inclusion is listed", Duration::from_secs(30), || {
        !model.get_mesh_busy()
            && harness_support::pending_picker_answers() == 0
            && model.get_inclusion_rows().row_count() == 1
    });
    let row = model
        .get_inclusion_rows()
        .row_data(0)
        .unwrap_or_default();
    let measured = ctx.expect(
        added && model.get_error_text().is_empty() && row.contains("2.0 x 2.0 x 2.0 mm")
            && scan() == saved_scan,
        "inclusion-unit",
        format!("row {row:?}, error {:?}", model.get_error_text()),
    );
    units.judge(measured);
    ctx.check_health("planner inclusion of a saved scan");
}
