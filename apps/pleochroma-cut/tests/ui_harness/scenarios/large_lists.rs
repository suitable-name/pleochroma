//! Scenarios: the tier table and the render queue with a thousand rows.
//!
//! [`Watched`] records model traffic. The delegate probe records the repeater's actual instances
//! and the Solid sink records delivered rasters.

mod delegate_probe;
mod delegate_work;
mod material;

use super::{
    Scenario,
    editor::{Card, show_edit_tab, template_design},
    existing_install,
};
use crate::support::{Ctx, ElementHandle, HarnessApp, app::pump, driving};
use pleochroma_cut::{
    CommandModel, EditorModel, MainWindow, ParametersModel, RenderJobRow, RenderJobsModel,
    SolidPreviewModel, TierTableEntry, TierTableRowKind, TypedDrafts, VerdictModel, harness_support,
};
use slint::{
    ComponentHandle, LogicalPosition, Model, ModelRc, ModelTracker, SharedString, VecModel,
    platform::{Key, PointerEventButton, WindowEvent},
};
use std::{
    cell::{Cell, RefCell},
    collections::BTreeSet,
    rc::Rc,
    time::Duration,
};
use uiprobe::AccessibleRole;

/// The rows of each list.
const ROWS: usize = 1000;
/// The height of one tier row and of one job card with its gap.
const TIER_PITCH: f32 = 52.0;
const JOB_PITCH: f32 = 138.0;
const VIEW_WAIT: Duration = Duration::from_secs(60);

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "large_tier_table_builds_the_rows_in_view_and_keeps_an_edit_with_its_tier",
            seed: existing_install,
            run: large_tier_table,
        },
        Scenario {
            name: "rename_key_in_the_wired_table",
            seed: existing_install,
            run: f2_in_the_wired_table,
        },
        Scenario {
            name: "tier_table_writes_only_changed_rows_and_is_quiet_when_idle",
            seed: existing_install,
            run: material::tier_table_writes,
        },
        Scenario {
            name: "large_render_queue_builds_only_the_cards_in_view",
            seed: existing_install,
            run: large_render_queue,
        },
        Scenario {
            name: "large_tier_table_remounts_nothing_and_redraws_once_per_change",
            seed: existing_install,
            run: delegate_work::revisits_and_changes,
        },
    ]
}

/// A model that records the rows read and written.
struct Watched<T> {
    rows: ModelRc<T>,
    /// The rows read, one entry for every read.
    reads: RefCell<Vec<usize>>,
    /// Each write, and whether it left the row's content as it was.
    writes: RefCell<Vec<(usize, bool)>>,
}

impl<T: Clone + PartialEq + 'static> Model for Watched<T> {
    type Data = T;

    fn row_count(&self) -> usize {
        self.rows.row_count()
    }

    fn row_data(&self, row: usize) -> Option<T> {
        self.reads.borrow_mut().push(row);
        self.rows.row_data(row)
    }

    fn set_row_data(&self, row: usize, data: T) {
        let unchanged = self.rows.row_data(row).is_some_and(|old| old == data);
        self.writes.borrow_mut().push((row, unchanged));
        self.rows.set_row_data(row, data);
    }

    fn model_tracker(&self) -> &dyn ModelTracker {
        self.rows.model_tracker()
    }
}

impl<T: Clone + PartialEq + 'static> Watched<T> {
    fn new(rows: ModelRc<T>) -> Rc<Self> {
        Rc::new(Self {
            rows,
            reads: RefCell::default(),
            writes: RefCell::default(),
        })
    }

    fn forget(&self) {
        self.reads.borrow_mut().clear();
        self.writes.borrow_mut().clear();
    }

    /// How many different rows were read, and how many writes there were.
    fn traffic(&self) -> (usize, usize) {
        let rows: BTreeSet<usize> = self.reads.borrow().iter().copied().collect();
        (rows.len(), self.writes.borrow().len())
    }
}

/// How many rows of `pitch` a list of this window can show at most, plus its edges.
fn most_rows(ui: &MainWindow, pitch: f32) -> usize {
    let window = ui.window();
    let height = window.size().to_logical(window.scale_factor()).height;
    4 + (0..=u16::MAX)
        .take_while(|&rows| f32::from(rows) * pitch < height)
        .count()
}

/// Counts the solid viewport's resize redraws from now on.
fn count_viewport_redraws(ui: &MainWindow) -> Rc<Cell<u32>> {
    let redraws: Rc<Cell<u32>> = Rc::default();
    let seen = Rc::clone(&redraws);
    ui.global::<SolidPreviewModel>()
        .on_viewport_resized(move || seen.set(seen.get() + 1));
    redraws
}

fn wheel(ui: &MainWindow, at: LogicalPosition, delta_y: f32) {
    send_wheel(ui, at, delta_y);
    pump(400);
}

fn send_wheel(ui: &MainWindow, at: LogicalPosition, delta_y: f32) {
    let window = ui.window();
    window.dispatch_event(WindowEvent::PointerMoved { position: at });
    window.dispatch_event(WindowEvent::PointerScrolled {
        position: at,
        delta_x: 0.0,
        delta_y,
    });
}

/// The tier list's own element.
fn tier_list(app: &HarnessApp) -> Option<ElementHandle> {
    app.main_view()
        .by_label("Tiers")
        .into_iter()
        .find(|element| element.accessible_role() == Some(AccessibleRole::List))
}

/// The open inline angle editor of the tier list (the inspector has fields of the same name).
fn cell_editor(app: &HarnessApp) -> Option<ElementHandle> {
    let list = tier_list(app)?;
    let (at, size) = (list.absolute_position(), list.size());
    app.main_view()
        .by_label("Angle in Degrees")
        .into_iter()
        .find(|field| {
            let place = field.absolute_position();
            place.x >= at.x - 0.5
                && place.x < at.x + size.width
                && place.y >= at.y - 0.5
                && place.y < at.y + size.height
        })
}

fn editor_text(app: &HarnessApp) -> Option<String> {
    cell_editor(app)
        .and_then(|field| field.accessible_value())
        .map(|value| value.to_string())
}

/// The number (from 1) of the tier whose row holds the open editor.
fn editor_row_number(app: &HarnessApp) -> Option<usize> {
    let field = cell_editor(app)?;
    let middle = field.absolute_position().y + field.size().height / 2.0;
    app.main_view().elements().into_iter().find_map(|row| {
        if row.accessible_role() != Some(AccessibleRole::ListItem) {
            return None;
        }
        let top = row.absolute_position().y;
        if middle < top || middle >= top + row.size().height {
            return None;
        }
        let label = row.accessible_label()?;
        label.strip_prefix("Tier ")?.split(',').next()?.parse().ok()
    })
}

/// A thousand distinct flat tiers, without block headings, copied from the design's first row.
fn thousand_tiers(ui: &MainWindow) -> Option<Rc<Watched<TierTableEntry>>> {
    let table = install_thousand_tiers(ui)?;
    pump(600);
    Some(table)
}

fn install_thousand_tiers(ui: &MainWindow) -> Option<Rc<Watched<TierTableEntry>>> {
    let editor = ui.global::<EditorModel>();
    let first = editor.get_tiers().row_data(0)?;
    let mut tiers = Vec::with_capacity(ROWS);
    let mut entries = Vec::with_capacity(ROWS);
    let mut identities: Vec<SharedString> = Vec::with_capacity(ROWS);
    for (hundredths, (number, index)) in (1000_u32..).zip((0..ROWS).zip(0_i32..)) {
        let angle = format!("{}.{:02}", hundredths / 100, hundredths % 100);
        let mut tier = first.clone();
        tier.index = index;
        tier.table_row = index;
        tier.kind = 0;
        tier.name = format!("Stone {number}").into();
        tier.angle_deg = angle.as_str().into();
        tier.angle_full = angle.as_str().into();
        tier.relation_text = SharedString::default();
        tiers.push(tier);
        entries.push(TierTableEntry {
            kind: TierTableRowKind::Tier,
            tier: index,
            ..TierTableEntry::default()
        });
        identities.push(format!("harness:flat:{number}").into());
    }
    let table = Watched::new(ModelRc::new(VecModel::from(entries)));
    editor.set_tier_form_identities(ModelRc::new(VecModel::from(identities)));
    editor.set_tiers(ModelRc::new(VecModel::from(tiers)));
    editor.set_table_rows(ModelRc::from(Rc::clone(&table)));
    Some(table)
}

/// Waits for the displayed verdict of the current nonempty design, independent of its raster.
fn wait_for_current_verdict(ctx: &mut Ctx<'_>, ui: &MainWindow, what: &str) -> bool {
    let Some(revision) = harness_support::design_revision() else {
        return ctx.expect(false, "large-list-verdict", "no design revision to check");
    };
    let editor = ui.global::<EditorModel>();
    let verdict = ui.global::<VerdictModel>();
    ctx.wait_for(what, VIEW_WAIT, || {
        harness_support::design_revision() == Some(revision)
            && !editor.get_solve_running()
            && !verdict.get_stale()
            && verdict.get_level() >= 0
    })
}

/// A design from a template with the tier table open and its first solve and verdict done.
fn template_table(ctx: &mut Ctx<'_>) -> Option<MainWindow> {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return None;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    editor.set_tier_table_collapsed(false);
    // The picture of the solve pushes the rows once more; a table set up here must come after it.
    if !ctx.wait_for(
        "the new design's first picture lands",
        VIEW_WAIT,
        || {
            !editor.get_solve_running()
                && harness_support::design_revision().is_some_and(|(_, generation)| {
                    harness_support::preview_job_generation() == generation
                })
        },
    ) {
        return None;
    }
    wait_for_current_verdict(ctx, &ui, "the current template verdict lands").then_some(ui)
}

/// Opens the editor of the third tier, whose angle reads 10.02, and types 12.34 over it.
fn type_into_third_tier(ctx: &mut Ctx<'_>) -> bool {
    let ui = ctx.app.ui().clone_strong();
    let cell = ctx
        .app
        .main_view()
        .by_label("Angle 10.02 degrees")
        .into_iter()
        .find(|element| element.accessible_role() == Some(AccessibleRole::Button));
    let Some(cell) = cell else {
        ctx.expect(
            false,
            "large-edit-cell",
            "the third tier's angle cell is not shown",
        );
        return false;
    };
    cell.invoke_accessible_default_action();
    pump(250);
    for key in ["1", "2", ".", "3", "4"] {
        driving::stroke(ui.window(), key);
    }
    ctx.expect(
        editor_text(ctx.app).as_deref() == Some("12.34") && editor_row_number(ctx.app) == Some(3),
        "large-edit-typed",
        format!(
            "typed 12.34 into tier 3: {:?} in tier {:?}",
            editor_text(ctx.app),
            editor_row_number(ctx.app)
        ),
    )
}

/// A point of the tier list beside the angle column (the wheel over an open editor nudges it).
fn beside_the_angles(app: &HarnessApp) -> Option<LogicalPosition> {
    let list = tier_list(app)?;
    Some(LogicalPosition::new(
        list.size().width.mul_add(0.7, list.absolute_position().x),
        list.size().height.mul_add(0.5, list.absolute_position().y),
    ))
}

/// Scrolls the edited row out and back; the edit must return to its tier with its text and
/// the keyboard.
fn edit_survives_scrolling(ctx: &mut Ctx<'_>, table: &Watched<TierTableEntry>) {
    let ui = ctx.app.ui().clone_strong();
    let commits: Rc<RefCell<Vec<(String, String)>>> = Rc::default();
    let seen = Rc::clone(&commits);
    ui.global::<EditorModel>()
        .on_commit_tier_angle(move |identity, text| {
            seen.borrow_mut()
                .push((identity.to_string(), text.to_string()));
            SharedString::default()
        });
    if !type_into_third_tier(ctx) {
        return;
    }
    // The field's own Paste menu takes the keyboard for a moment: the edit goes on.
    if let Some(field) = cell_editor(ctx.app) {
        field.mock_single_click(PointerEventButton::Right);
        pump(300);
        driving::stroke(ui.window(), Key::Escape);
        pump(300);
    }
    ctx.expect(
        editor_text(ctx.app).as_deref() == Some("12.34") && commits.borrow().is_empty(),
        "large-edit-paste-menu",
        format!(
            "after the field's menu: editor {:?}, commits {:?}",
            editor_text(ctx.app),
            commits.borrow()
        ),
    );
    let Some(at) = beside_the_angles(ctx.app) else {
        return;
    };
    table.forget();
    wheel(&ui, at, -20_000.0);
    ctx.expect(
        cell_editor(ctx.app).is_none() && commits.borrow().is_empty(),
        "large-edit-scrolled-away",
        format!(
            "away from tier 3: editor {:?}, commits {:?}",
            editor_text(ctx.app),
            commits.borrow()
        ),
    );
    let kept = ui.global::<TypedDrafts>().get_kept_open();
    ctx.expect(
        kept.as_str() == "tier-angle:harness:flat:2",
        "large-edit-kept",
        format!("the draft kept while its row is away is {kept:?}"),
    );
    let (built, _) = table.traffic();
    ctx.expect(
        built > 0 && built <= most_rows(&ui, TIER_PITCH),
        "large-paging-rows",
        format!("paging to another place built {built} rows of {ROWS}"),
    );
    // Further up than the way down: the list stops at its top.
    wheel(&ui, at, 60_000.0);
    ctx.expect(
        editor_text(ctx.app).as_deref() == Some("12.34") && editor_row_number(ctx.app) == Some(3),
        "large-edit-returns",
        format!(
            "back at tier 3: {:?} in tier {:?}",
            editor_text(ctx.app),
            editor_row_number(ctx.app)
        ),
    );
    driving::stroke(ui.window(), "5");
    driving::stroke(ui.window(), Key::Return);
    pump(200);
    ctx.expect(
        *commits.borrow() == [("harness:flat:2".to_owned(), "12.345".to_owned())]
            && cell_editor(ctx.app).is_none(),
        "large-edit-commits",
        format!(
            "one more digit and Enter committed {:?}, expected the third tier with 12.345",
            commits.borrow()
        ),
    );
}

/// F2 on a tier whose row is scrolled away brings the row back and opens its editor.
fn f2_opens_a_row_out_of_view(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    // Enter left the keyboard with the list.
    driving::stroke(ui.window(), Key::Home);
    pump(300);
    // Choosing a tier lets the app push the design's own few rows: the long table comes back.
    let rows = ui.global::<EditorModel>().get_tiers().row_count();
    if rows != ROWS && thousand_tiers(&ui).is_none() {
        ctx.expect(false, "large-tiers", "the design has no tier to copy");
        return;
    }
    let Some(at) = beside_the_angles(ctx.app) else {
        return;
    };
    wheel(&ui, at, -20_000.0);
    driving::stroke(ui.window(), Key::F2);
    pump(300);
    ctx.expect(
        editor_row_number(ctx.app) == Some(1) && editor_text(ctx.app).as_deref() == Some("10.00"),
        "large-f2-reveals",
        format!(
            "F2 with tier 1 scrolled away: {:?} in tier {:?}",
            editor_text(ctx.app),
            editor_row_number(ctx.app)
        ),
    );
    driving::stroke(ui.window(), Key::Escape);
}

/// Gives the tier list the keyboard by a click on the step number of the second tier.
fn click_second_step(ctx: &mut Ctx<'_>) -> bool {
    let step = ctx.app.main_view().by_label("Step 2").into_iter().next();
    let found = step.is_some();
    if let Some(step) = step {
        step.mock_single_click(PointerEventButton::Left);
        pump(600);
    }
    ctx.expect(found, "f2-step", "the second tier's step number is not shown")
}

/// F2 works again after the Tiers tab was left: the first press opens the editor.
fn f2_in_the_wired_table(ctx: &mut Ctx<'_>) {
    let Some(ui) = template_table(ctx) else {
        return;
    };
    if !click_second_step(ctx) {
        return;
    }
    driving::stroke(ui.window(), Key::F2);
    pump(300);
    ctx.expect(
        cell_editor(ctx.app).is_some(),
        "f2-first",
        "F2 opened no editor",
    );
    driving::stroke(ui.window(), Key::Escape);
    pump(300);
    ui.global::<ParametersModel>().invoke_show_panel(1);
    pump(300);
    ui.global::<ParametersModel>().invoke_show_panel(0);
    pump(600);
    if !click_second_step(ctx) {
        return;
    }
    driving::stroke(ui.window(), Key::F2);
    pump(300);
    ctx.expect(
        cell_editor(ctx.app).is_some(),
        "f2-after-return",
        "the first F2 after the Tiers tab was left opened no editor",
    );
    driving::stroke(ui.window(), Key::Escape);
    ctx.check_health("F2 after a panel change");
}

/// Fails when every row is built, when an open edit lives in a recycled row
/// (the text is gone or on another tier after scrolling), when an idle window reads or writes
/// rows, or when the resize timer keeps running.
fn large_tier_table(ctx: &mut Ctx<'_>) {
    let Some(ui) = template_table(ctx) else {
        return;
    };
    let Some(table) = thousand_tiers(&ui) else {
        ctx.expect(false, "large-tiers", "the design has no tier to copy");
        return;
    };
    let (built, _) = table.traffic();
    ctx.expect(
        built > 0 && built <= most_rows(&ui, TIER_PITCH),
        "large-rows-in-view",
        format!("{built} of {ROWS} tier rows were built"),
    );

    let redraws = count_viewport_redraws(&ui);
    table.forget();
    pump(800);
    ctx.expect(
        table.traffic() == (0, 0) && redraws.get() == 0,
        "large-idle",
        format!(
            "idle: {:?} rows read and written, {} viewport redraws",
            table.traffic(),
            redraws.get()
        ),
    );

    ctx.app.set_size(1100, 640);
    pump(500);
    let after_resize = redraws.get();
    table.forget();
    pump(800);
    ctx.expect(
        after_resize >= 1 && redraws.get() == after_resize && table.traffic() == (0, 0),
        "large-resize-settles",
        format!(
            "a resize redrew the viewport {after_resize} time(s), then {} more; idle traffic {:?}",
            redraws.get() - after_resize,
            table.traffic()
        ),
    );

    edit_survives_scrolling(ctx, &table);
    f2_opens_a_row_out_of_view(ctx);
    ctx.check_health("a thousand tiers");
}

/// Waits for startup recovery and then for the refresh of the opened panel. With an empty
/// library their queue status would otherwise be identical to its initial default.
fn open_empty_queue(ctx: &mut Ctx<'_>) -> Option<MainWindow> {
    let launch = ctx.app.relaunch_observed(ctx.profile, &ctx.seed, |_| Ok(()), |ui| {
        ui.global::<RenderJobsModel>().set_queue_status("Waiting for startup queue recovery".into());
    });
    let shutdown = ctx.app.take_shutdown_problems();
    if !ctx.expect(
        launch.is_ok() && shutdown.is_empty(),
        "large-queue-launch",
        format!("launch {launch:?}, previous window shutdown {shutdown:?}"),
    ) {
        return None;
    }
    let ui = ctx.app.ui().clone_strong();
    let jobs = ui.global::<RenderJobsModel>();
    let empty = || jobs.get_queue_status().is_empty() && jobs.get_rows().row_count() == 0
        && !jobs.get_queue_running() && !jobs.get_job_running();
    if !ctx.wait_for("startup publishes the empty render queue", VIEW_WAIT, || {
        !jobs.get_panel_open() && empty()
    }) {
        return None;
    }

    jobs.set_queue_status("Waiting for the open queue refresh".into());
    ui.global::<CommandModel>().invoke_run("jobs.open".into());
    let root = ctx.app.main_view().root;
    ctx.wait_for("the open Render Jobs panel publishes its empty queue", VIEW_WAIT, || {
        jobs.get_panel_open() && !jobs.get_pick_view_mode() && empty()
            && root.query_descendants().match_inherits("RenderJobsPanel").find_first().is_some()
    }).then_some(ui)
}

fn queue_card(root: &ElementHandle) -> Option<ElementHandle> {
    root.query_descendants()
        .match_inherits("RenderJobsPanel")
        .find_first()?
        .query_descendants()
        .match_inherits("JobRowCard")
        .find_first()
}

/// Fails when the queue builds a card per job, or reads or writes rows while idle.
fn large_render_queue(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_empty_queue(ctx) else {
        return;
    };
    let jobs = ui.global::<RenderJobsModel>();
    let rows: Vec<RenderJobRow> = (0..ROWS).zip(1..)
        .map(|(number, id)| RenderJobRow {
            id,
            label: format!("Harness job {number}").into(),
            ..RenderJobRow::default()
        })
        .collect();
    let queue = Watched::new(ModelRc::new(VecModel::from(rows)));
    let watched_model = ModelRc::from(Rc::clone(&queue));
    jobs.set_rows(watched_model.clone());
    let root = ctx.app.main_view().root;
    let watched_model_is_shown = || {
        let shown = jobs.get_rows();
        shown == watched_model && shown.row_count() == ROWS
    };
    if !ctx.wait_for("the first card of the watched queue is on screen", VIEW_WAIT, || {
        watched_model_is_shown() && queue_card(&root).is_some_and(|card| {
            card.accessible_label().as_deref() == Some("Card of Job 1")
        })
    }) {
        return;
    }
    let (built, _) = queue.traffic();
    ctx.expect(
        built > 0 && built <= most_rows(&ui, JOB_PITCH),
        "large-queue-in-view",
        format!("{built} of {ROWS} job cards were built"),
    );
    queue.forget();
    pump(800);
    ctx.expect(
        watched_model_is_shown() && queue.traffic() == (0, 0),
        "large-queue-idle",
        format!("idle: watched queue shown {}, {:?} cards read and written",
            watched_model_is_shown(), queue.traffic()),
    );
    let Some(card) = queue_card(&root) else {
        ctx.expect(false, "large-queue-card", "no job card is shown");
        return;
    };
    let at = LogicalPosition::new(
        card.size().width.mul_add(0.5, card.absolute_position().x),
        card.size().height.mul_add(0.5, card.absolute_position().y),
    );
    wheel(&ui, at, -40_000.0);
    let (paged, _) = queue.traffic();
    ctx.expect(
        watched_model_is_shown() && paged > 0
            && paged <= most_rows(&ui, JOB_PITCH)
            && queue.reads.borrow().iter().all(|&row| row > 100),
        "large-queue-paged",
        format!(
            "paging far down built {paged} cards: {:?}",
            queue.reads.borrow()
        ),
    );
    ctx.check_health("a thousand render jobs");
}
