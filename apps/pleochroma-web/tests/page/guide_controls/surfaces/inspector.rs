//! The tier table and the inspector once they hold something: the meet forms, Quick Add, the
//! concave form, a ladder with a relation, unadopted meets, a surface finish, search results,
//! trials, variants, the comparisons, Tune, a sweep, Retarget's search and Edit as Text.

use pleochroma::geometry::stone_metrics::ExternalProportions;
use pleochroma_cut_core::{
    design::{ConcaveTier, ConcaveTool, ToolMotion},
    native::{DesignExtras, design_to_string},
};
use pleochroma_web::{
    AppModel, BaselineCompareModel, BaselineModel, CompareModel, DeepSolveModel, DeepSolveRow,
    InspectorModel, OptimizeModel, RawTextModel, RetargetModel, SweepModel, TierTableModel,
    TrialsModel, VariantsModel, harness::Page,
};
use slint::{ComponentHandle, Model, ModelRc, VecModel};

use super::{
    Group, Surface,
    data::{dismiss, press, press_starting, run_jobs, shows},
    group, nothing, prepare, show_tab, surface, unfolded,
};
use crate::{
    compare::{compare_variants, open_snapshot, snapshot_compare, two_variants},
    designs::{center_points, center_points_design, file_text, open},
    parked::rig,
    raw_text::{compare_with, crown_at_36, draft, open_text},
    relations::{fill_ladder, generate, select},
    retarget_dialog::{ask_optimize_quartz, ask_shift_quartz},
    surface_finish::{GRADE_LIST, load_crown, pick},
    sweep::{click_map, two_tier_form},
    trials::{click_row, open_trials, run_optimize},
};

/// The meet form of a pavilion tier with Meets on `kind`.
fn meet_form(page: &Page, kind: i32) {
    page.ui().global::<TierTableModel>().invoke_select_tier(1);
    show_tab(page, 0);
    // The form is filled from the selected tier by a poll, which would put its own Meets back.
    page.wait_ms(300);
    page.ui()
        .global::<InspectorModel>()
        .set_tier_constraint_kind(kind);
    page.settle();
}

/// Leaves the form by selecting another tier, which saves nothing.
fn leave_form(page: &Page) {
    page.ui().global::<TierTableModel>().invoke_select_tier(2);
}

const FORMS: &[Surface] = &[
    unfolded(
        "Tier tab: named meet",
        |page| {
            meet_form(page, 1);
            shows(page, "Facet Names");
        },
        leave_form,
    ),
    surface(
        "Tier tab: scale meet",
        |page| meet_form(page, 2),
        leave_form,
    ),
    unfolded(
        "Tier table: quick add",
        |page| {
            press(page, "Quick Add");
            shows(page, "Culet");
        },
        |page| dismiss(page, "Quick Add"),
    ),
    // Last: the concave form stays until a tier is picked.
    unfolded(
        "Tier tab: concave form",
        |page| {
            press(page, "+ Add Concave Tier");
            shows(page, "Add Concave Tier");
        },
        leave_form,
    ),
];

/// A linked ladder `Step1..Step3`, its generator still open.
fn ladder(page: &Page) {
    fill_ladder(page);
    // Only a linked ladder gives its rungs relations, which the Tier tab's note shows.
    page.click_control("Keep Linked");
    generate(page);
}

const LADDER: &[Surface] = &[
    surface("Ladder generator", nothing, nothing),
    unfolded(
        "Tier with a relation",
        |page| {
            select(page, "Step2");
            show_tab(page, 0);
            shows(page, "Remove Relation");
        },
        nothing,
    ),
];

/// A design whose file stated meets that are not adopted yet.
fn unadopted(page: &Page) {
    page.click("Advanced Interface");
    open(page, &file_text(&rig()));
    // The fourth row states a meet; with the lesson's pill at the window's foot a small window
    // shows three.
    page.resize(1600, 2400);
    shows(page, "Adopt All");
}

const UNADOPTED: &[Surface] = &[
    surface("Dock: unadopted meets", nothing, nothing),
    unfolded(
        "Dock: unadopted rows selected",
        |page| {
            let table = page.ui().global::<TierTableModel>();
            table.invoke_select_tier(1);
            table.invoke_select_range(2);
            page.settle();
            shows(page, "Adopt Sel.");
        },
        |page| page.ui().global::<TierTableModel>().invoke_clear_multi(),
    ),
    // The dock is narrower than the table: the Adopt column lies off its right edge. Simple
    // parks the column.
    unfolded(
        "Dock: the Adopt column",
        |page| {
            scroll_table(page, -TABLE_WIDTH);
            shows(page, "Adopt");
        },
        |page| scroll_table(page, TABLE_WIDTH),
    ),
];

/// More than the tier table is wide.
const TABLE_WIDTH: f32 = 10_000.0;

/// Turns the wheel sideways over the tier table's rows.
fn scroll_table(page: &Page, by: f32) {
    let (x, y, width, height) = page.rect_of_id("TierTable::scroll");
    page.scroll(x + width / 2.0, y + height / 2.0, by, 0.0);
}

/// A change of the design taken back, so that Redo has work.
fn undone(page: &Page) {
    prepare(page);
    page.ui()
        .global::<TierTableModel>()
        .invoke_duplicate_tier(0);
    page.settle();
    page.ui().global::<AppModel>().invoke_undo();
    run_jobs(page);
    assert_eq!(page.control_enabled("Redo"), Some(true));
}

const UNDONE: &[Surface] = &[surface("Dock: an undone change", nothing, nothing)];

/// A design with one saved concave tier.
fn concave(page: &Page) {
    prepare(page);
    let mut design = center_points_design(41.0);
    design.concave_tiers.push(ConcaveTier {
        name: "Dimple".to_owned(),
        angle_deg: 45.0,
        indices: vec![0.0],
        instructions: String::new(),
        tool: ConcaveTool::Sphere,
        tool_azimuth_deg: 0.0,
        displacement: [0.0; 3],
        diameter_ratio: 0.4,
        tool_angle_deg: None,
        motion: ToolMotion::Plunge,
    });
    design.ensure_concave_tier_ids();
    open(page, &file_text(&design));
    run_jobs(page);
}

/// The concave form on the saved concave tier.
fn saved_concave_form(page: &Page) {
    let table = page.ui().global::<TierTableModel>();
    let row = table
        .get_rows()
        .iter()
        .find(|row| row.is_concave)
        .expect("the concave tier has a row");
    table.invoke_select_tier(row.index);
    show_tab(page, 0);
    // The form is filled from the selected tier by a poll.
    page.wait_ms(300);
    shows(page, "Save Concave Tier");
}

const CONCAVE: &[Surface] = &[surface(
    "Tier tab: saved concave tier",
    saved_concave_form,
    nothing,
)];

/// A design that Deep Solve runs for: printed proportions and a tier that follows a meet.
fn printed(page: &Page) {
    prepare(page);
    let figures = ExternalProportions {
        lw: Some(1.0),
        ..ExternalProportions::default()
    };
    let text = design_to_string(&rig(), Some(&figures), &DesignExtras::default())
        .expect("the design saves");
    open(page, &text);
    // The Deep Solve section stands under the search, out of view in a small window.
    page.resize(1600, 2400);
    show_tab(page, 2);
    run_jobs(page);
    assert_eq!(page.control_enabled("Deep Solve"), Some(true));
}

const PRINTED: &[Surface] = &[
    surface(
        "Optimize tab: printed proportions",
        |page| show_tab(page, 2),
        nothing,
    ),
    surface(
        "Command Palette: a design with printed proportions",
        |page| {
            page.press("Ctrl+K");
            page.type_text("Deep Solve");
            page.settle();
        },
        |page| page.press("Escape"),
    ),
];

/// A search result on an edited design, whose comparison can apply it.
fn kept_compare(page: &Page) {
    prepare(page);
    open(page, &file_text(&center_points_design(36.0)));
    run_optimize(page);
}

const KEPT_COMPARE: &[Surface] = &[surface(
    "Optimize: compare of a search result",
    |page| {
        page.ui().global::<CompareModel>().invoke_open_optimize();
        run_jobs(page);
        run_jobs(page);
        shows(page, "Apply This Candidate");
    },
    |page| page.ui().global::<CompareModel>().invoke_close(),
)];

/// The crown in a Commercial polish.
fn finished_crown(page: &Page) {
    page.click("Advanced Interface");
    open(page, &file_text(&center_points_design(41.0)));
    load_crown(page);
    pick(page, GRADE_LIST, "Commercial");
    shows(page, "Show Surface Finish");
}

const FINISH: &[Surface] = &[surface("Tier tab: surface finish", load_crown, nothing)];

/// A finished search with its Deep Solve table.
fn searched(page: &Page) {
    prepare(page);
    run_optimize(page);
    show_tab(page, 2);
    shows(page, "Apply Optimize Result");
    // Deep Solve runs only for a design with printed proportions and lists a tier only where
    // it moved a mast, so its table gets one row here: the Pin button is what is read.
    let row = DeepSolveRow {
        tier_index: 1,
        tier_number: "#2".into(),
        name: "P1".into(),
        before: "0.6561".into(),
        after: "0.6600".into(),
        delta: "+0.0039".into(),
    };
    let model = page.ui().global::<DeepSolveModel>();
    // The table stands under the verdict line, so it needs one, and the tab is taller with
    // it than the window: what is out of view is not among the page's elements.
    model.set_status("Deep Solve: one tier moved.".into());
    model.set_rows(ModelRc::new(VecModel::from(vec![row])));
    page.resize(1600, 2400);
    run_jobs(page);
    shows(page, "Pin");
}

const SEARCHED: &[Surface] = &[surface(
    "Optimize tab: result",
    |page| show_tab(page, 2),
    nothing,
)];

fn show_history(page: &Page, view: i32) {
    show_tab(page, 4);
    page.ui().global::<InspectorModel>().set_history_view(view);
    page.settle();
}

/// Two kept trials.
fn trials(page: &Page) {
    open_trials(page, &center_points(41.0));
    let trials = page.ui().global::<TrialsModel>();
    trials.invoke_keep_trial();
    trials.invoke_keep_trial();
    page.settle();
    shows(page, "Trial 1,");
}

const TRIALS: &[Surface] = &[
    surface("Trials with rows", |page| show_history(page, 2), nothing),
    unfolded(
        "Trials: chosen row",
        |page| {
            show_history(page, 2);
            // A click on the chosen row puts the design back and folds its buttons away.
            if !page.has("Compare to Current") {
                click_row(page, 1);
            }
            page.settle();
            shows(page, "Compare to Current");
        },
        nothing,
    ),
];

/// Two saved variants chosen for comparison.
fn variants(page: &Page) {
    two_variants(page);
    // Both variants' rows, with their buttons, stand below one another.
    page.resize(1600, 2400);
    shows(page, "Compare Pictures");
}

const VARIANTS: &[Surface] = &[
    surface("Variants page", |page| show_history(page, 1), nothing),
    unfolded(
        "Variants: name form",
        |page| {
            show_history(page, 1);
            page.ui().global::<VariantsModel>().invoke_begin_save(-1);
            page.settle();
            shows(page, "Variant Name");
        },
        |page| page.ui().global::<VariantsModel>().invoke_cancel_form(),
    ),
    unfolded(
        "Variants: row menu",
        |page| {
            show_history(page, 1);
            press_starting(page, "More for ");
            shows(page, "Rename");
        },
        |page| page.press("Escape"),
    ),
    unfolded(
        "Variants: compare pictures",
        |page| {
            show_history(page, 1);
            compare_variants(page);
            run_jobs(page);
        },
        |page| page.ui().global::<CompareModel>().invoke_close(),
    ),
];

/// A design with a Baseline and one changed angle.
fn baseline(page: &Page) {
    prepare(page);
    snapshot_compare(page);
    shows(page, "Baseline");
}

const BASELINE: &[Surface] = &[
    unfolded(
        "Variants: baseline comparison",
        |page| {
            page.ui().global::<BaselineModel>().invoke_compare();
            run_jobs(page);
            shows(page, "Compare Visually...");
        },
        |page| {
            page.ui()
                .global::<BaselineCompareModel>()
                .set_compare_open(false);
        },
    ),
    unfolded(
        "Variants: baseline pictures",
        |page| {
            open_snapshot(page);
            run_jobs(page);
        },
        |page| page.ui().global::<CompareModel>().invoke_close(),
    ),
];

fn tuned(page: &Page) {
    prepare(page);
    show_tune(page);
    run_jobs(page);
}

fn show_tune(page: &Page) {
    show_tab(page, 2);
    page.ui().global::<OptimizeModel>().invoke_view_picked(1);
    page.settle();
}

const TUNE: &[Surface] = &[surface("Tune with a result", show_tune, nothing)];

/// A finished sweep of one tier, its dialog open.
fn swept(page: &Page) {
    prepare(page);
    crate::sweep::open_dialog(page);
    page.click("Run Sweep");
    run_jobs(page);
    shows(page, "Copy CSV");
    page.ui().global::<SweepModel>().set_dialog_open(false);
}

/// A finished sweep of two tiers, its dialog closed again.
fn swept_two(page: &Page) {
    prepare(page);
    // The whole heat map is in view: a click on it chooses the pair.
    page.resize(1600, 1000);
    two_tier_form(page);
    page.click_control("Run");
    run_jobs(page);
    click_map(page, 0.05, 0.05);
    assert_eq!(page.control_enabled("Use These Angles"), Some(true));
    page.ui().global::<SweepModel>().set_dialog_open(false);
}

fn open_sweep(page: &Page) {
    page.ui().global::<SweepModel>().set_dialog_open(true);
}

fn close_sweep(page: &Page) {
    page.ui().global::<SweepModel>().set_dialog_open(false);
}

const SWEPT: &[Surface] = &[surface("Angle Sweep with a sweep", open_sweep, close_sweep)];

const SWEPT_TWO: &[Surface] = &[surface("Angle Sweep: two tiers", open_sweep, close_sweep)];

const DIALOGS: &[Surface] = &[
    unfolded(
        "Retarget while it searches",
        |page| {
            ask_optimize_quartz(page);
            // No Worker job is answered, so the search is still running.
            page.wait_ms(400);
            shows(page, "Cancel Search");
        },
        |page| page.ui().global::<RetargetModel>().invoke_close(),
    ),
    unfolded(
        "Retarget with a proposal",
        |page| {
            ask_shift_quartz(page);
            run_jobs(page);
            shows(page, "Apply");
        },
        |page| page.ui().global::<RetargetModel>().invoke_close(),
    ),
    unfolded(
        "Edit as Text: a changed text",
        |page| {
            open_text(page);
            let text = page.ui().global::<RawTextModel>().get_text();
            draft(page, &crown_at_36(&text, "C1").0);
            assert_eq!(page.control_enabled("Apply"), Some(true));
        },
        |page| page.ui().global::<RawTextModel>().invoke_close(),
    ),
    unfolded(
        "Edit as Text: choosing what to compare",
        |page| {
            open_text(page);
            press(page, "Compare With...");
            shows(page, "Saved File on Disk");
        },
        |page| page.ui().global::<RawTextModel>().invoke_close(),
    ),
    unfolded(
        "Edit as Text: comparison",
        |page| {
            open_text(page);
            compare_with(page, "Saved File on Disk");
            shows(page, "Back to the Text");
        },
        |page| {
            page.ui().global::<RawTextModel>().set_compare_open(false);
            page.ui().global::<RawTextModel>().invoke_close();
        },
    ),
];

pub(super) const GROUPS: &[Group] = &[
    group(prepare, false, FORMS),
    group(ladder, false, LADDER),
    group(unadopted, false, UNADOPTED),
    group(undone, false, UNDONE),
    group(concave, false, CONCAVE),
    group(printed, false, PRINTED),
    group(kept_compare, true, KEPT_COMPARE),
    group(finished_crown, false, FINISH),
    group(searched, false, SEARCHED),
    group(trials, false, TRIALS),
    group(variants, false, VARIANTS),
    group(baseline, false, BASELINE),
    group(tuned, false, TUNE),
    group(swept, true, SWEPT),
    group(swept_two, true, SWEPT_TWO),
    group(prepare, true, DIALOGS),
];
