//! Scenario: the Diagram view clicked and double-clicked with real pointer events.
//!
//! The targets are found through the readout, as a cutter finds them: the pointer walks over the
//! picture until the text under it names a facet, a tooth of the index wheel or nothing.

use super::{
    Scenario,
    editor::{Card, try_template},
    existing_install,
    hdr_lighting::open_design,
};
use crate::support::{
    Ctx, HarnessApp,
    app::{pump, wait_until},
    settle_solid_view,
};
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut::{
    EditorModel, MainWindow, ManipulateModel, SolidPreviewModel, ViewportModel, harness_support,
};
use pleochroma_cut_core::{
    Design,
    native::{DesignExtras, design_from_str, design_to_string},
};
use slint::{
    ComponentHandle, LogicalPosition, Model,
    platform::{PointerEventButton, WindowEvent},
};
use std::{fs, time::Duration};

/// How long a frame or a plan may take.
const SETTLE: Duration = Duration::from_secs(30);
/// The points of the search grid, across and down the picture.
const GRID: (u16, u16) = (48, 32);
/// Pointer events further apart than this are no double-click.
const APART: u64 = 600;

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "diagram_clicks_select_highlight_and_clear",
            seed: existing_install,
            run: diagram_clicks,
        },
        Scenario {
            name: "leaving_the_diagram_never_shows_an_older_stone",
            seed: existing_install,
            run: leaving_the_diagram_never_shows_an_older_stone,
        },
    ]
}

/// An edit made in the Diagram draws no Solid picture, so the Solid view calls the stored one
/// old until its own first frame has landed.
fn leaving_the_diagram_never_shows_an_older_stone(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    if let Err(reason) = set_up(ctx.app) {
        ctx.expect(false, "diagram-leave-setup", reason);
        return;
    }
    let solid = ui.global::<SolidPreviewModel>();
    if !ctx.wait_for("the diagram frame", SETTLE, || !solid.get_image_current()) {
        return;
    }
    let serial = solid.get_frame_serial();
    ui.global::<EditorModel>().invoke_nudge_angle(1, 0.5);
    if !ctx.wait_for("the edit's diagram", SETTLE, || {
        solid.get_frame_serial() != serial
    }) {
        return;
    }
    ctx.expect(
        !solid.get_image_current(),
        "diagram-leave-edit",
        "a Diagram frame left the Solid picture current",
    );
    solid.set_view_mode(0);
    ctx.expect(
        !solid.get_image_current(),
        "diagram-leave-switch",
        "the old Solid picture counts as current before a Solid frame landed",
    );
    ctx.wait_for("the Solid frame", SETTLE, || solid.get_image_current());
    ctx.check_health("leaving the Diagram");
}

/// Where the picture stands in the window.
#[derive(Clone, Copy)]
struct Area {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
}

/// What a point of the picture reads.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Wanted {
    Facet,
    Tooth,
    Background,
}

impl Wanted {
    fn reads(self, text: &str) -> bool {
        match self {
            Self::Facet => !text.is_empty() && !text.starts_with("Index "),
            Self::Tooth => text.starts_with("Index "),
            Self::Background => text.is_empty(),
        }
    }
}

fn readout(ui: &MainWindow) -> String {
    ui.global::<SolidPreviewModel>()
        .get_diagram_hover_text()
        .to_string()
}

fn selected_row(ui: &MainWindow) -> i32 {
    ui.global::<EditorModel>().get_selected_tier_index()
}

fn move_to(ui: &MainWindow, position: LogicalPosition) {
    ui.window()
        .dispatch_event(WindowEvent::PointerMoved { position });
    pump(20);
}

/// The first point of the grid, between the overlays, whose readout is `wanted`, with the
/// pointer left on it. `columns` is the part of the width searched.
fn find_point(
    ui: &MainWindow,
    area: Area,
    wanted: Wanted,
    columns: (f32, f32),
) -> Option<LogicalPosition> {
    let solid = ui.global::<SolidPreviewModel>();
    let top = area.y + solid.get_frame_top_cover();
    let height = area.height - solid.get_frame_top_cover() - solid.get_frame_bottom_cover();
    for row in 0..GRID.1 {
        for column in 0..GRID.0 {
            let across = (f32::from(column) + 0.5) / f32::from(GRID.0);
            if across < columns.0 || across >= columns.1 {
                continue;
            }
            let down = (f32::from(row) + 0.5) / f32::from(GRID.1);
            let at = LogicalPosition::new(
                area.width.mul_add(across, area.x),
                height.mul_add(down, top),
            );
            move_to(ui, at);
            if wanted.reads(&readout(ui)) {
                return Some(at);
            }
        }
    }
    None
}

const WHOLE: (f32, f32) = (0.0, 1.0);

/// One press and release at `at`, with `after` of mock time behind it.
fn click(ui: &MainWindow, at: LogicalPosition, after: u64) {
    let window = ui.window();
    let button = PointerEventButton::Left;
    move_to(ui, at);
    window.dispatch_event(WindowEvent::PointerPressed {
        position: at,
        button,
    });
    pump(50);
    window.dispatch_event(WindowEvent::PointerReleased {
        position: at,
        button,
    });
    pump(after);
}

/// A template design shown as the Diagram, with no tier selected.
fn set_up(app: &HarnessApp) -> Result<(), String> {
    try_template(app, Card::First)?;
    let ui = app.ui();
    settle_solid_view(ui)?;
    show_diagram(ui)?;
    ui.global::<EditorModel>().set_selected_tier_index(-1);
    pump(APART);
    Ok(())
}

fn show_diagram(ui: &MainWindow) -> Result<(), String> {
    let solid = ui.global::<SolidPreviewModel>();
    solid.set_view_mode(3);
    if wait_until(SETTLE, || solid.get_has_diagram()) {
        Ok(())
    } else {
        Err("no diagram was drawn".to_owned())
    }
}

fn picture_area(ctx: &mut Ctx<'_>) -> Option<Area> {
    let viewport = ctx
        .app
        .main_view()
        .root
        .query_descendants()
        .match_inherits("SolidViewportView")
        .find_first();
    let Some(viewport) = viewport else {
        ctx.expect(false, "diagram-viewport", "no viewport on screen");
        return None;
    };
    let (origin, size) = (viewport.absolute_position(), viewport.size());
    Some(Area {
        x: origin.x,
        y: origin.y,
        width: size.width,
        height: size.height,
    })
}

fn diagram_clicks(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    if let Err(reason) = set_up(ctx.app) {
        ctx.expect(false, "diagram-setup", reason);
        return;
    }
    let Some(area) = picture_area(ctx) else {
        return;
    };
    clicks_on_the_stone_and_beside_it(ctx, &ui, area);
    if clicks_while_a_slice_waits(ctx, &ui, area) {
        double_clicks(ctx, &ui, area);
        a_design_that_does_not_close(ctx, &ui, area);
    }
    ctx.check_health("clicks into the Diagram");
}

/// A facet, another row, a tooth and the background.
fn clicks_on_the_stone_and_beside_it(ctx: &mut Ctx<'_>, ui: &MainWindow, area: Area) {
    let background = find_point(ui, area, Wanted::Background, WHOLE);
    let facet = find_point(ui, area, Wanted::Facet, WHOLE);
    let (Some(background), Some(facet)) = (background, facet) else {
        ctx.expect(false, "diagram-targets", "no facet or no background found");
        return;
    };
    move_to(ui, facet);
    let label = readout(ui);
    click(ui, facet, APART);
    let row = selected_row(ui);
    let kept = wait_until(SETTLE, || readout(ui) == label);
    ctx.expect(
        row >= 0 && kept,
        "diagram-facet-click",
        format!("row {row}, readout {:?}, expected {label:?}", readout(ui)),
    );

    let rows = ui.global::<EditorModel>().get_tiers().row_count();
    let other = i32::from(row == 0);
    ui.global::<EditorModel>().set_selected_tier_index(other);
    pump(APART);
    move_to(ui, background);
    ctx.expect(
        rows > 1 && readout(ui).is_empty(),
        "diagram-other-row",
        format!("{rows} rows, the background reads {:?}", readout(ui)),
    );

    let Some(tooth) = find_point(ui, area, Wanted::Tooth, WHOLE) else {
        ctx.expect(false, "diagram-tooth", "no tooth found");
        return;
    };
    for attempt in 1..=2 {
        let before = harness_support::tooth_highlights();
        click(ui, tooth, APART);
        let added = harness_support::tooth_highlights() - before;
        ctx.expect(
            selected_row(ui) == other && added == 1,
            "diagram-tooth-click",
            format!(
                "click {attempt}: row {}, {added} highlights",
                selected_row(ui)
            ),
        );
    }

    let before = harness_support::tooth_highlights();
    click(ui, background, APART);
    let added = harness_support::tooth_highlights() - before;
    ctx.expect(
        selected_row(ui) == -1 && readout(ui).is_empty() && added == 1,
        "diagram-background-click",
        format!(
            "row {}, readout {:?}, {added} highlights",
            selected_row(ui),
            readout(ui)
        ),
    );
}

/// Draws a slice line across the upper third of the stone in the Solid view.
fn draw_slice(ui: &MainWindow, area: Area) -> Result<(), String> {
    ui.global::<SolidPreviewModel>().set_view_mode(0);
    pump(APART);
    settle_solid_view(ui)?;
    let manipulate = ui.global::<ManipulateModel>();
    manipulate.set_slice_mode(true);
    manipulate.invoke_slice_toggled();
    pump(100);
    let (min_x, min_y, max_x, max_y) = harness_support::solid_stone_bounds(ui)
        .ok_or_else(|| "the stone has no bounds".to_owned())?;
    let y = area.y + (max_y - min_y).mul_add(0.32, min_y);
    let right = (area.x + max_x + 24.0).min(area.x + area.width - 4.0);
    let left = (area.x + min_x - 24.0).max(area.x + 4.0);
    let button = PointerEventButton::Left;
    let window = ui.window();
    let from = LogicalPosition::new(right, y);
    move_to(ui, from);
    window.dispatch_event(WindowEvent::PointerPressed {
        position: from,
        button,
    });
    pump(50);
    move_to(ui, LogicalPosition::new(f32::midpoint(left, right), y));
    let to = LogicalPosition::new(left, y);
    move_to(ui, to);
    window.dispatch_event(WindowEvent::PointerReleased {
        position: to,
        button,
    });
    pump(APART);
    if wait_until(SETTLE, || manipulate.get_provisional_active()) {
        Ok(())
    } else {
        Err("the slice line made no provisional facet".to_owned())
    }
}

/// While a slice waits, no click into the Diagram changes anything.
fn clicks_while_a_slice_waits(ctx: &mut Ctx<'_>, ui: &MainWindow, area: Area) -> bool {
    let Some(facet) = find_point(ui, area, Wanted::Facet, WHOLE) else {
        return ctx.expect(false, "diagram-slice-setup", "no facet found");
    };
    click(ui, facet, APART);
    ctx.expect(
        selected_row(ui) >= 0,
        "diagram-facet-again",
        "a facet selected no tier",
    );
    if let Err(reason) = draw_slice(ui, area).and_then(|()| show_diagram(ui)) {
        return ctx.expect(false, "diagram-slice-setup", reason);
    }
    let row = selected_row(ui);
    let manipulate = ui.global::<ManipulateModel>();
    for (name, wanted) in [
        ("the background", Wanted::Background),
        ("a facet", Wanted::Facet),
        ("a tooth", Wanted::Tooth),
    ] {
        let Some(at) = find_point(ui, area, wanted, WHOLE) else {
            ctx.expect(false, "diagram-slice-targets", format!("{name} not found"));
            continue;
        };
        click(ui, at, APART);
        ctx.expect(
            manipulate.get_provisional_active() && selected_row(ui) == row,
            "diagram-slice-click",
            format!(
                "{name}: provisional {}, row {} instead of {row}",
                manipulate.get_provisional_active(),
                selected_row(ui)
            ),
        );
    }
    let planned = harness_support::hover_diagnostic_snapshot().frames.planned_applied;
    let generation = harness_support::editor_generation();
    let solid = ui.global::<SolidPreviewModel>();
    manipulate.invoke_slice_discard();
    manipulate.set_slice_mode(false);
    manipulate.invoke_slice_toggled();
    if ctx.wait_for("Discard restores the committed Diagram frame", SETTLE, || {
        let frames = harness_support::hover_diagnostic_snapshot().frames;
        !manipulate.get_provisional_active() && !solid.get_shows_provisional()
            && solid.get_has_diagram() && frames.planned_applied > planned
            && frames.last_planned.is_some_and(|frame| {
                Some(frame.generation) == generation && frame.has_masts && frame.has_diagram
            })
    }) {
        return true;
    }
    let frames = harness_support::hover_diagnostic_snapshot().frames;
    ctx.expect(
        false,
        "diagram-slice-discard",
        format!(
            "expected generation {generation:?}, prior planned count {planned}, slice {}, provisional {}{}",
            manipulate.get_provisional_active(), solid.get_shows_provisional(), frames.describe(),
        ),
    )
}

/// A double-click enlarges the Crown panel and the next one goes back.
fn double_clicks(ctx: &mut Ctx<'_>, ui: &MainWindow, area: Area) {
    let solid = ui.global::<SolidPreviewModel>();
    pump(APART);
    let Some(crown) = find_point(ui, area, Wanted::Facet, (0.0, 1.0 / 3.0)) else {
        ctx.expect(false, "diagram-crown", "no facet in the left panel");
        return;
    };
    for wanted in [0, -1] {
        click(ui, crown, 50);
        click(ui, crown, APART);
        ctx.expect(
            solid.get_diagram_enlarged_panel() == wanted,
            "diagram-double-click",
            format!(
                "the enlarged panel is {}, not {wanted}",
                solid.get_diagram_enlarged_panel()
            ),
        );
    }
}
/// The fixture's real authored constraints must survive the round trip and the editor open.
fn has_zero_mast_constraints(design: &Design) -> bool {
    design.tier_targets.is_empty()
        && !design.tiers.is_empty()
        && design.tiers.iter().all(|tier| {
            matches!(tier.constraint, MeetConstraint::ScaleReference(mast) if mast.to_bits() == 0.0_f64.to_bits())
        })
}

/// The live solve and render stages at the start of Open or at a failed wait.
#[derive(Debug)]
struct ReplacementStages {
    revision: Option<(u64, u64)>,
    serial: i32,
    solves_dispatched: usize,
    solves_applied: usize,
    replans: usize,
}

impl ReplacementStages {
    fn before_open(ui: &MainWindow) -> Self {
        Self {
            revision: harness_support::design_revision(),
            serial: ui.global::<SolidPreviewModel>().get_frame_serial(),
            solves_dispatched: harness_support::solve_entries().background,
            solves_applied: harness_support::solve_generation(),
            replans: harness_support::replan_requests(0).len(),
        }
    }

    fn detail(&self, ui: &MainWindow) -> String {
        let editor = ui.global::<EditorModel>();
        format!(
            "background solve dispatches {} to {}, accepted {} to {}, state {:?} (running {}, {:?}); \
             replans since Open {:?}, view owner {}, render stage {:?}",
            self.solves_dispatched,
            harness_support::solve_entries().background,
            self.solves_applied,
            harness_support::solve_generation(),
            editor.get_solve_state(),
            editor.get_solve_running(),
            editor.get_status_text(),
            harness_support::replan_requests(self.replans),
            ui.global::<ViewportModel>().get_view_owner(),
            harness_support::solid_view_unsettled(),
        )
    }
}

/// A repaint alone does not prove that the loaded stone reached the viewport. The window
/// must have applied a planned frame of the exact replacement generation, with its own masts.
fn wait_for_replaced_diagram(
    ctx: &mut Ctx<'_>,
    ui: &MainWindow,
    start: &ReplacementStages,
) -> bool {
    let solid = ui.global::<SolidPreviewModel>();
    let before = start.revision;
    let serial = start.serial;
    if ctx.wait_for("the replaced design's planned placeholder frame", SETTLE, || {
        let last = harness_support::hover_diagnostic_snapshot().frames.last_planned;
        harness_support::design_revision().zip(before).is_some_and(|(now, old)| {
            now.0 != old.0 && last.is_some_and(|frame| {
                frame.generation == now.1 && frame.has_masts && !frame.has_diagram
            })
        })
            && solid.get_frame_serial() != serial
            && !solid.get_has_diagram() && !solid.get_has_solid() && !solid.get_status().is_empty()
    }) {
        return true;
    }
    let frames = harness_support::hover_diagnostic_snapshot().frames;
    let live = harness_support::editor_design();
    let constraints = live.as_ref().map(|design| {
        let tiers = design.tiers.iter().map(|tier| &tier.constraint).collect::<Vec<_>>();
        (design.tier_targets.len(), tiers)
    });
    let solved = live.as_ref().map(|design| {
        design.solve().map(|tiers| tiers.iter().map(|tier| tier.mast).collect::<Vec<_>>())
    });
    ctx.expect(
        false,
        "diagram-replaced",
        format!(
            "revision {before:?} to {:?}, cached mast generation {:?}, constraints {constraints:?}, \
             live fixture solve {solved:?}, serial {serial} to {}, solid {}, diagram {}, status {:?}; {}{}",
            harness_support::design_revision(), harness_support::solved_masts_generation(),
            solid.get_frame_serial(), solid.get_has_solid(), solid.get_has_diagram(),
            solid.get_status(), start.detail(ui), frames.describe(),
        ),
    )
}

/// The retained raster gives no readout, selection, or layout change while the new solve waits.
fn check_held_diagram(ctx: &mut Ctx<'_>, ui: &MainWindow, point: LogicalPosition) {
    let solid = ui.global::<SolidPreviewModel>();
    if !ctx.expect(
        solid.get_has_diagram() && readout(ui).is_empty(),
        "diagram-old-readout-retired",
        format!("the retained diagram reads {:?}", readout(ui)),
    ) {
        return;
    }
    let panel = solid.get_diagram_enlarged_panel();
    pump(APART);
    move_to(ui, point);
    let hover = readout(ui);
    click(ui, point, 50);
    click(ui, point, APART);
    ctx.expect(
        solid.get_has_diagram()
            && hover.is_empty()
            && readout(ui).is_empty()
            && selected_row(ui) == -1
            && solid.get_diagram_enlarged_panel() == panel,
        "diagram-retained-frame-inert",
        format!(
            "hover {hover:?}, readout {:?}, row {}, panel {} (was {panel})",
            readout(ui), selected_row(ui), solid.get_diagram_enlarged_panel(),
        ),
    );
}

/// The placeholder of a newly opened, non-closing document cannot pick the previous stone.
fn a_design_that_does_not_close(ctx: &mut Ctx<'_>, ui: &MainWindow, area: Area) {
    let Some(mut design) = harness_support::editor_design() else {
        ctx.expect(false, "diagram-open-stone-setup", "no design is open");
        return;
    };
    // Targets normally replace these placeholder masts when solved. Here every cut is
    // explicitly through the origin, leaving no volume between crown and pavilion.
    design.tier_targets.clear();
    for tier in &mut design.tiers {
        tier.constraint = MeetConstraint::ScaleReference(0.0);
    }
    let path = ctx.scratch_file("diagram-open-stone.psdd");
    let written = design_to_string(&design, None, &DesignExtras::default())
        .map_err(|error| error.to_string())
        .and_then(|text| {
            let loaded = design_from_str(&text).map_err(|error| error.to_string())?.design;
            let solved = loaded.solve().map_err(|error| error.to_string())?;
            if !has_zero_mast_constraints(&loaded)
                || solved.is_empty()
                || solved.iter().any(|tier| tier.mast.to_bits() != 0.0_f64.to_bits())
                || loaded.stone_walk(&solved).is_some()
            {
                return Err("the serialized fixture must solve to given zero masts with no closed solid".to_owned());
            }
            fs::write(&path, text).map_err(|error| error.to_string())
        });
    if !ctx.expect(
        written.is_ok(),
        "diagram-open-stone-setup",
        format!("the non-closing fixture could not be written: {written:?}"),
    ) {
        return;
    }
    let Some(point) = find_point(ui, area, Wanted::Facet, WHOLE) else {
        ctx.expect(false, "diagram-before-open", "the old diagram has no live facet readout");
        return;
    };
    let start = ReplacementStages::before_open(ui);
    let solid = ui.global::<SolidPreviewModel>();
    let opened = harness_support::opened_designs().len();
    let held = harness_support::AUTO_SOLVE_WORKERS.block();
    if !open_design(ctx, ui, &path) {
        return;
    }
    solid.set_view_mode(3);
    let receipt = harness_support::opened_designs();
    let live_fixture = harness_support::editor_design().as_ref().is_some_and(has_zero_mast_constraints);
    if !ctx.expect(
        live_fixture && receipt.get(opened..) == Some(&[path.display().to_string()][..]),
        "diagram-opened-zero-mast-fixture",
        format!(
            "zero-mast fixture {live_fixture}, {} open receipts",
            receipt.len().saturating_sub(opened),
        ),
    ) || !ctx.wait_for("the replacement's own solve reaches its gate", SETTLE, || {
        held.waiting() > 0
            && ui.global::<EditorModel>().get_solve_running()
            && harness_support::solve_entries().background > start.solves_dispatched
            && harness_support::solve_generation() == start.solves_applied
            && harness_support::design_revision()
                .zip(start.revision)
                .is_some_and(|(now, old)| now.0 != old.0)
    }) {
        ctx.expect(false, "diagram-open-solve-not-parked", start.detail(ui));
        return;
    }
    check_held_diagram(ctx, ui, point);
    held.release();
    if !wait_for_replaced_diagram(ctx, ui, &start) {
        return;
    }

    move_to(ui, point);
    click(ui, point, APART);
    ctx.expect(
        readout(ui).is_empty() && selected_row(ui) == -1,
        "diagram-old-point-cleared",
        format!("the previous design's facet reads {:?} at row {}", readout(ui), selected_row(ui)),
    );
    let named = find_point(ui, area, Wanted::Facet, WHOLE)
        .or_else(|| find_point(ui, area, Wanted::Tooth, WHOLE));
    ctx.expect(
        named.is_none(),
        "diagram-placeholder-readout",
        format!("the placeholder reads {:?}", readout(ui)),
    );
}
