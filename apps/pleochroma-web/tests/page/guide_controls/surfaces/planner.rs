//! The Rough Planner: its four steps, a finished plan with its menus and rows, saved plans, the
//! question before unsaved layouts are replaced, the other shapes of the rough, a scan, a
//! weighed rough with a cut taken back, an orientation rule of its own and the stones of a
//! long rough.

use pleochroma_web::{RoughPlanModel, harness::Page};
use slint::{ComponentHandle, Model};

use super::{
    Group, Surface,
    data::{dismiss, press, press_starting, shows},
    group, prepare, surface, unfolded,
};
use crate::{
    designs::center_points,
    planner_rough::{box_obj, load_scan},
    planner_setup::{block, finish, import, open_planner, planner, press_plan, save_as},
};

/// The link that unfolds the stone rows of the shown result.
const STONES: &str = "Stones and the Crystal Axis";
/// The link that opens and closes the orientation rule of the axis card.
const RULE: &str = "Change the Orientation Rule";
/// The same link while the rule is open.
const RULE_DONE: &str = "Done with the Orientation Rule";
/// The link of the stone rows while they are unfolded.
const HIDE_STONES: &str = "Hide Stones and the Crystal Axis";

fn open(page: &Page) {
    page.ui().global::<RoughPlanModel>().invoke_open_planner();
}

fn close(page: &Page) {
    page.ui().global::<RoughPlanModel>().set_open(false);
}

/// Opens the planner with its step `step` unfolded.
fn open_step(page: &Page, step: i32) {
    open(page);
    planner(page).set_open_step(step);
    page.settle();
}

/// Sets the material of the rough, which decides whether it has a crystal axis.
fn pick_material(page: &Page, name: &str) {
    let model = planner(page);
    let at = model
        .get_materials()
        .iter()
        .position(|material| material == name)
        .unwrap_or_else(|| panic!("the planner offers {name}"));
    model.set_material_index(i32::try_from(at).expect("a short list"));
    model.invoke_base_field_committed();
    finish(page);
}

/// A 20 mm sapphire block with a known crystal axis and one library design.
fn rough(page: &Page) {
    rough_of(page, "20");
}

/// [`rough`] with a block `length` mm long.
fn rough_of(page: &Page, length: &str) {
    prepare(page);
    // Tall enough for the results column with its name row and footer: what is pushed out of
    // view is not among the page's elements. A lesson's interface moves the column a little, so
    // there is room to spare below the first stone row's buttons.
    page.resize(1600, 3000);
    import(page, "guide.psdd", &center_points(41.0));
    open_planner(page);
    pick_material(page, "Sapphire");
    planner(page).invoke_axis_make_set();
    planner(page).set_max_stones(2);
    block(page, length);
}

/// A rough with a weighed carat and one cut added and taken back, nothing planned.
fn worked(page: &Page) {
    rough(page);
    let model = planner(page);
    model.set_weighed_ct("8.9".into());
    model.invoke_base_field_committed();
    finish(page);
    model.invoke_add_cut(2);
    finish(page);
    model.invoke_undo_shape();
    finish(page);
    close(page);
}

const WORKED: &[Surface] = &[
    surface("Planner: a weighed rough", |page| open_step(page, 0), close),
    surface(
        "Planner: shape cuts of a rough",
        |page| open_step(page, 2),
        close,
    ),
];

/// The plan's orientation rule set by hand, so that its own fields show.
fn own_rule(page: &Page) {
    rough(page);
    open_step(page, 1);
    press(page, RULE);
    planner(page).invoke_rule_edit(-1, 0, "2".into());
    finish(page);
    shows(page, "Required");
    close(page);
}

const OWN_RULE: &[Surface] = &[surface(
    "Planner: an orientation rule of its own",
    |page| open_step(page, 1),
    close,
)];

/// A rough long enough for two stones side by side: such a layout offers each stone's poses,
/// which a single fitted stone does not.
fn two_stones(page: &Page) {
    rough_of(page, "40");
    press_plan(page);
    finish(page);
    close(page);
}

const POSED: &[Surface] = &[unfolded(
    "Planner: the poses of two stones",
    |page| {
        open(page);
        if !page.has("Lock") && !page.has("Unlock") {
            press(page, STONES);
        }
        shows(page, "Pose");
    },
    close,
)];

/// A finished plan, saved once as "Guide".
fn planned(page: &Page) {
    rough(page);
    press_plan(page);
    finish(page);
    shows(page, "All figures");
    let _ = save_as(page, "Guide");
    close(page);
}

/// A finished plan that nothing has saved.
fn unsaved(page: &Page) {
    rough(page);
    press_plan(page);
    finish(page);
    page.click("Plan");
    shows(page, "Replace");
    page.press("Escape");
    close(page);
}

/// An empty planner on a sapphire.
fn shapes(page: &Page) {
    prepare(page);
    open_planner(page);
    pick_material(page, "Sapphire");
    close(page);
}

/// The planner holding a scanned box.
fn scanned(page: &Page) {
    prepare(page);
    open_planner(page);
    load_scan(page, "box.obj", box_obj(20.0, false));
    shows(page, "Scan Menu");
    close(page);
}

fn toggle_stars(page: &Page) {
    let model = planner(page);
    model.invoke_toggle_keep(0);
    model.invoke_toggle_keep(1);
    page.settle();
}

/// The footer's button counts the stars: with one it has another name than with two.
fn toggle_one_star(page: &Page) {
    planner(page).invoke_toggle_keep(0);
    page.settle();
}

const PLANNED: &[Surface] = &[
    surface("Planner: results", open, close),
    surface("Planner: rough step", |page| open_step(page, 0), close),
    surface(
        "Planner: crystal axis step",
        |page| open_step(page, 1),
        close,
    ),
    unfolded(
        "Planner: orientation rule",
        |page| {
            open_step(page, 1);
            press(page, RULE);
        },
        |page| {
            dismiss(page, RULE_DONE);
            close(page);
        },
    ),
    unfolded(
        "Planner: find the axis menu",
        |page| {
            open_step(page, 1);
            press(page, "Find the Axis");
        },
        |page| {
            page.press("Escape");
            close(page);
        },
    ),
    surface("Planner: shape cuts", |page| open_step(page, 2), close),
    surface("Planner: plan settings", |page| open_step(page, 3), close),
    unfolded(
        "Planner: all figures",
        |page| {
            open(page);
            press(page, "All figures");
        },
        |page| {
            dismiss(page, "Hide figures");
            close(page);
        },
    ),
    unfolded(
        "Planner: stone rows",
        |page| {
            open(page);
            // The link toggles, and the rows stay unfolded when the planner closes with
            // the link out of view: press it only while they are folded.
            if !page.has("Lock") && !page.has("Unlock") {
                press(page, STONES);
            }
        },
        |page| {
            dismiss(page, HIDE_STONES);
            close(page);
        },
    ),
    unfolded(
        "Planner: design menu",
        |page| {
            open(page);
            press_starting(page, "Menu of ");
        },
        |page| {
            page.press("Escape");
            close(page);
        },
    ),
    unfolded(
        "Planner: one starred layout",
        |page| {
            open(page);
            toggle_one_star(page);
            shows(page, "Save 1 Starred Layout");
        },
        |page| {
            toggle_one_star(page);
            close(page);
        },
    ),
    unfolded(
        "Planner: starred layouts",
        |page| {
            open(page);
            toggle_stars(page);
            shows(page, "Save 2 Starred Layouts");
        },
        |page| {
            toggle_stars(page);
            close(page);
        },
    ),
    unfolded(
        "Planner: save name row",
        |page| {
            open(page);
            // Ctrl+S's way in.
            planner(page).invoke_begin_save(false);
            page.settle();
            shows(page, "Plan Name");
        },
        |page| {
            page.press("Escape");
            close(page);
        },
    ),
    surface(
        "Planner: saved plans",
        |page| {
            open(page);
            planner(page).set_results_tab(1);
            page.settle();
        },
        |page| {
            planner(page).set_results_tab(0);
            close(page);
        },
    ),
    unfolded(
        "Planner: saved plan menu",
        |page| {
            open(page);
            planner(page).set_results_tab(1);
            page.settle();
            press(page, "Menu of Guide");
        },
        |page| {
            page.press("Escape");
            planner(page).set_results_tab(0);
            close(page);
        },
    ),
];

const UNSAVED: &[Surface] = &[unfolded(
    "Planner: replace question",
    |page| {
        open(page);
        page.click("Plan");
    },
    |page| {
        page.press("Escape");
        close(page);
    },
)];

const SHAPES: &[Surface] = &[
    unfolded(
        "Planner: sphere inclusion",
        |page| {
            open_step(page, 0);
            planner(page).set_inclusion_kind_index(1);
            page.settle();
            // The size fields are part of the add form, which its button opens.
            if !page.has("Position X (mm)") {
                press(page, "Add an Inclusion");
            }
            shows(page, "Diameter (mm)");
        },
        |page| {
            planner(page).set_inclusion_kind_index(0);
            close(page);
        },
    ),
    unfolded(
        "Planner: cylinder",
        |page| {
            open_step(page, 0);
            press(page, "Cylinder");
            shows(page, "Length (mm)");
        },
        |page| {
            dismiss(page, "Block");
            close(page);
        },
    ),
];

const SCANNED: &[Surface] = &[
    surface("Planner: scan", |page| open_step(page, 0), close),
    unfolded(
        "Planner: scan menu",
        |page| {
            open_step(page, 0);
            press(page, "Scan Menu");
        },
        |page| {
            page.press("Escape");
            close(page);
        },
    ),
];

pub(super) const GROUPS: &[Group] = &[
    group(planned, true, PLANNED),
    group(unsaved, true, UNSAVED),
    group(shapes, true, SHAPES),
    group(scanned, true, SCANNED),
    group(worked, true, WORKED),
    group(own_rule, true, OWN_RULE),
    group(two_stones, true, POSED),
    // The empty planner: its tiles and the first step before anything is planned.
    group(prepare, true, &[surface("Planner: empty", open, close)]),
];
