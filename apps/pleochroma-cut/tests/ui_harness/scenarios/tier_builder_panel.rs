//! Scenarios: the window of a Design Paths command floats beside the stone, leaves the whole
//! window usable and is there however the command was started.

use super::{
    Scenario, dialogs,
    editor::{Card, show_edit_tab, template_design},
    existing_install,
    library::{ensure_library_open, select_row},
};
use crate::support::{
    Ctx, FixtureDesign, HarnessApp, app::pump, driving, effects::Credit,
    fixtures::template_designs, settle_solid_view, wait_real,
};
use pleochroma::{geometry::meet_solver::Block, optics::materials::GemMaterial};
use pleochroma_cut_core::{
    Design,
    explore::{
        BaseAnalysis, GateRules, MoveFamily, check_stone, index_candidates,
        moves::culet::{self, CuletParams},
    },
    test_support::PENTALUME_FREED,
};
use pleochroma_cut::{
    CommandModel, EditorModel, LibraryModel, MainWindow, ParametersModel, PathBuilderModel,
    SolidPreviewModel, SolverState, ViewportModel,
    gui::{PreviewStatus, harness_design_generation, harness_source_entry_id},
    harness_routes::control::Control, harness_support,
};
use slint::{
    ComponentHandle, LogicalPosition, Model,
    platform::{Key, PointerEventButton, WindowEvent},
};
use std::{thread, time::Duration};
use uiprobe::AccessibleRole;

const CULET_FIXTURE: &str = "Pentalume Sapphire";
const CANCEL: &str = "Cancel the Command";
const WORKER: Duration = Duration::from_secs(60);

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "a_floating_panel_leaves_the_window_usable",
            seed: existing_install,
            run: panel_leaves_the_window_usable,
        },
        Scenario {
            name: "a_palette_command_always_has_its_window",
            seed: existing_install,
            run: palette_has_its_window,
        },
    ]
}

/// How many windows of a command are on screen with a size.
fn panels(app: &HarnessApp) -> usize {
    app.main_view()
        .root
        .query_descendants()
        .match_inherits("TierBuilderPanel")
        .find_all()
        .into_iter()
        .filter(|panel| panel.size().width > 0.0 && panel.size().height > 0.0)
        .count()
}

/// Waits until the open window holds a stone or a reason.
fn wait_for_stone(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let builder = ui.global::<PathBuilderModel>();
    ctx.wait_for("the window has a stone or a reason", WORKER, || {
        matches!(builder.get_builder_status(), 2 | 3)
    })
}

/// Opens "Add Culet Facets" from the Add Tier menu and waits for its stone.
fn open_culet_from_the_menu(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let menu = driving::pointer_press(ctx.app, Control::named("More Ways to Add a Tier"));
    pump(300);
    let listed = ctx.app.main_view().has("Add Culet Facets");
    let menu = menu.map(|credit| credit.judge(listed));
    let item = driving::pointer_press(ctx.app, Control::named("Add Culet Facets"));
    pump(300);
    let culet = ui.global::<PathBuilderModel>().get_builder_kind() == 1;
    let item = item.map(|credit| credit.judge(culet));
    ctx.expect(
        menu.is_ok() && item.is_ok(),
        "culet-menu",
        format!("Add Culet Facets could not be picked: menu {menu:?}, entry {item:?}"),
    ) && wait_for_stone(ctx, ui)
}

/// Drags over the stone, to the left of the window of the command, and turns the wheel there.
fn turn_the_stone(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let viewport = ctx
        .app
        .main_view()
        .root
        .query_descendants()
        .match_inherits("SolidViewportView")
        .find_first();
    let Some(viewport) = viewport else {
        return ctx.expect(false, "panel-viewport", "no viewport on screen");
    };
    let (origin, size) = (viewport.absolute_position(), viewport.size());
    let from = LogicalPosition::new(
        size.width.mul_add(0.4, origin.x),
        size.height.mul_add(0.5, origin.y),
    );
    let to = LogicalPosition::new(from.x + 40.0, from.y + 20.0);
    let window = ui.window();
    let button = PointerEventButton::Left;
    for event in [
        WindowEvent::PointerMoved { position: from },
        WindowEvent::PointerPressed {
            position: from,
            button,
        },
        WindowEvent::PointerMoved { position: to },
        WindowEvent::PointerReleased {
            position: to,
            button,
        },
        WindowEvent::PointerScrolled {
            position: to,
            delta_x: 0.0,
            delta_y: 60.0,
        },
    ] {
        window.dispatch_event(event);
        pump(100);
    }
    true
}

fn undo_by_key(ui: &MainWindow) {
    driving::stroke_held(ui.window(), Key::Control, "z", 400);
}

fn launch_with_culet_fixture(ctx: &mut Ctx<'_>) -> Option<(MainWindow, i32)> {
    let mut fixtures = template_designs();
    fixtures.push(FixtureDesign {
        title: CULET_FIXTURE,
        file_name: "pentalume_builder.asc",
        asc: PENTALUME_FREED.to_owned(),
    });
    if !ctx.relaunch_with_library(&fixtures) {
        return None;
    }
    ensure_library_open(ctx);
    let ui = ctx.app.ui().clone_strong();
    let library = ui.global::<LibraryModel>();
    if !ctx.wait_for("Pentalume and the two other library designs are listed", WORKER, || {
        let list = library.get_diagram_list();
        list.row_count() == fixtures.len() && list.iter().any(|row| row.title == CULET_FIXTURE)
    }) {
        return None;
    }
    let fixture = library.get_diagram_list().iter().position(|row| row.title == CULET_FIXTURE);
    let Some((opened, _)) = fixture.and_then(|index| select_row(ctx, index)) else {
        ctx.expect(false, "library-select", "the proven Culet fixture could not be selected");
        return None;
    };
    Some((ui, opened))
}

fn panel_leaves_the_window_usable(ctx: &mut Ctx<'_>) {
    let Some((ui, opened)) = launch_with_culet_fixture(ctx) else {
        return;
    };
    let viewport = ui.global::<ViewportModel>();
    let editor = ui.global::<EditorModel>();
    let builder = ui.global::<PathBuilderModel>();
    if !ctx.wait_for("the clicked design opens and solves in the editor", WORKER, || {
        harness_source_entry_id() == Some(i64::from(opened))
            && viewport.get_view_owner() == 1
            && editor.get_solve_state() == SolverState::Solved
            && editor.get_tiers().row_count() > 1
    }) || !choose_material_for_culet(ctx, &ui, opened) {
        return;
    }
    let Some(before_nudge) = harness_support::editor_design() else {
        ctx.expect(false, "culet-fixture", "the editor has no design to nudge");
        return;
    };
    if !check_culet_fixture(ctx, &before_nudge) || !nudge_fixture_crown(ctx, &ui, &before_nudge)
        || !ctx.expect(settle_solid_view(&ui).is_ok(), "solid-view", "the picture did not settle")
        || !open_culet_from_the_menu(ctx, &ui) || !expect_culet_preview(ctx, &ui)
    {
        return;
    }

    let before = harness_support::camera_pose();
    if !turn_the_stone(ctx, &ui) {
        return;
    }
    let after = harness_support::camera_pose();
    let turned = (after.0, after.1) != (before.0, before.1);
    let zoomed = after.2.to_bits() != before.2.to_bits();
    ctx.expect(
        turned && zoomed,
        "stone-usable",
        format!("the camera went from {before:?} to {after:?} under the window"),
    );
    let modes = ui.global::<SolidPreviewModel>();
    let segment = Control::named("Diagram").role(AccessibleRole::RadioButton);
    let diagram = driving::pointer_press(ctx.app, segment);
    let picked = modes.get_view_mode() == 3;
    let diagram = diagram.map(|credit| credit.judge(picked));
    ctx.expect(
        picked && diagram.is_ok() && builder.get_builder_kind() == 1,
        "view-usable",
        format!("the Diagram could not be picked with the window staying: {diagram:?}"),
    );
    pump(400);
    undo_by_key(&ui);
    let undone = wait_real(WORKER, || {
        harness_support::editor_design().is_some_and(|design| {
            design == before_nudge && design.tier_ids_eq(&before_nudge)
        }) && builder.get_builder_kind() == 0 && panels(ctx.app) == 0
    });
    if !ctx.expect(undone, "undo-closes", "Ctrl+Z did not undo the crown nudge and close the window") {
        return;
    }
    let solid = driving::pointer_press(ctx.app, Control::named("Solid"));
    pump(400);
    let back = modes.get_solid_selected();
    let solid = solid.map(|credit| credit.judge(back));
    ctx.expect(
        back && solid.is_ok(),
        "view-usable",
        format!("Solid could not be picked again: {solid:?}"),
    );

    a_library_design_closes_it(ctx, &ui, opened);
    an_edit_closes_a_refused_window(ctx, &ui);
    ctx.check_health("the floating window of a command");
}

/// The same 38.5-degree Culet and highest-ranked viable corner as the independent
/// floating Pentalume golden case. Check the actual library geometry before opening the panel.
fn proven_culet(design: &Design) -> Result<(), String> {
    let material = GemMaterial::by_name("Sapphire").ok_or("Sapphire is missing")?;
    let base = BaseAnalysis::build(design, &material, None)
        .ok_or("the Pentalume fixture did not solve and close in Sapphire")?;
    let pavilion = base.tiers_of_block(Block::Pavilion);
    let sets = index_candidates(&base, Block::Pavilion, &pavilion);
    let indices = [0.0_f64, 16.0, 32.0, 48.0, 64.0];
    if sets.first().is_none_or(|first| !first.iter().map(|tooth| tooth.to_bits()).eq(indices.map(f64::to_bits))) {
        return Err("the first index set is not Pentalume's five broad mains".to_owned());
    }
    let seed = culet::build(&base, &CuletParams {
        index_set: indices.to_vec(),
        shallower_by_deg: 2.0,
        corner_rank: 1,
    }).map_err(|why| format!("the fixture could not build the 38.5° Culet: {why:?}"))?;
    check_stone(&base, &seed.design, MoveFamily::Culet, GateRules::default())
        .map_err(|why| format!("the fixture's 38.5° Culet failed the gate: {why:?}"))?;
    Ok(())
}

fn check_culet_fixture(ctx: &mut Ctx<'_>, design: &Design) -> bool {
    let Some(source) = harness_source_entry_id() else {
        return ctx.expect(false, "culet-fixture", "the open fixture has no library source");
    };
    let Some(generation) = harness_design_generation() else {
        return ctx.expect(false, "culet-fixture", "the open fixture has no design generation");
    };
    let snapshot = design.clone();
    let worker = match thread::Builder::new()
        .name("harness-culet-preflight".into())
        .spawn(move || proven_culet(&snapshot))
    {
        Ok(worker) => worker,
        Err(error) => {
            return ctx.expect(false, "culet-fixture", format!("starting the Culet preflight: {error}"));
        }
    };
    if !wait_real(WORKER, || worker.is_finished()) {
        return ctx.expect(false, "culet-fixture", "the Culet preflight did not finish in time");
    }
    if let Err(reason) = worker
        .join()
        .unwrap_or_else(|_| Err("the Culet preflight worker panicked".to_owned()))
    {
        return ctx.expect(false, "culet-fixture", reason);
    }
    let unchanged = harness_source_entry_id() == Some(source)
        && harness_design_generation() == Some(generation)
        && harness_support::editor_design()
            .is_some_and(|live| live == *design && live.tier_ids_eq(design));
    ctx.expect(unchanged, "culet-fixture", "the open design changed during the Culet preflight")
}

fn nudge_fixture_crown(ctx: &mut Ctx<'_>, ui: &MainWindow, before: &Design) -> bool {
    // Move the 34° crown bezel, leaving all pavilion corners as authored.
    let Some((index, row)) = before.tiers.iter().position(|tier| {
        tier.angle_deg.to_bits() == 34.0_f64.to_bits()
    }).and_then(|index| i32::try_from(index).ok().map(|row| (index, row))) else {
        return ctx.expect(false, "edit-design", "the fixture lost its 34° crown bezel");
    };
    let credit = Credit::callback("EditorModel.nudge_angle");
    ui.global::<EditorModel>().invoke_nudge_angle(row, 0.1);
    let changed = wait_real(Duration::from_secs(5), || {
        harness_support::editor_design().is_some_and(|mut after| {
            let Some(tier) = after.tiers.get_mut(index) else { return false; };
            let moved = (tier.angle_deg - 34.1).abs() < 0.000_001;
            tier.angle_deg = 34.0;
            moved && after == *before && after.tier_ids_eq(before)
        })
    });
    credit.judge(changed);
    if !ctx.expect(changed, "edit-design", "the crown nudge did not change only the 34° bezel") {
        return false;
    }
    let Some(design) = harness_support::editor_design() else {
        return ctx.expect(false, "culet-fixture", "the nudged fixture is no longer open");
    };
    check_culet_fixture(ctx, &design)
}

fn expect_culet_preview(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let builder = ui.global::<PathBuilderModel>();
    if !ctx.expect(
        builder.get_builder_status() == 2 && builder.get_builder_index_set() == 0
            && builder.get_builder_angle().parse::<f64>().is_ok_and(|angle| angle.to_bits() == 38.5_f64.to_bits()),
        "culet-ready",
        format!("the proven Culet fixture had status {}, angle {:?}, index set {}, refusal {:?}",
            builder.get_builder_status(), builder.get_builder_angle(), builder.get_builder_index_set(),
            builder.get_builder_refusal()),
    ) {
        return false;
    }
    ctx.wait_for("the Culet command shows its preview", WORKER, || {
        ui.global::<ViewportModel>().get_view_owner() == 1
            && harness_support::harness_stone_status(ui).is_some_and(|(owner, status)| {
                owner == "Tier command" && status == PreviewStatus::Shown
            })
    })
}

fn choose_material_for_culet(ctx: &mut Ctx<'_>, ui: &MainWindow, opened: i32) -> bool {
    let editor = ui.global::<EditorModel>();
    if !ctx.expect(
        editor.invoke_apply_named_material("Sapphire".into(), 0.0) == 0,
        "culet-material",
        "the editor refused Sapphire for the seeded design",
    ) {
        return false;
    }
    ctx.wait_for("the same open design is solved in Sapphire", WORKER, || {
        harness_source_entry_id() == Some(i64::from(opened))
            && editor.get_solve_state() == SolverState::Solved && !editor.get_solve_running()
            && harness_support::solved_masts_match_design()
            && harness_support::editor_design()
                .is_some_and(|design| design.material.name.as_deref() == Some("Sapphire"))
    })
}

fn a_library_design_closes_it(ctx: &mut Ctx<'_>, ui: &MainWindow, opened: i32) {
    let builder = ui.global::<PathBuilderModel>();
    let editor = ui.global::<EditorModel>();
    let library = ui.global::<LibraryModel>();
    let viewport = ui.global::<ViewportModel>();
    let before = harness_support::editor_design();
    let title = "Culet Preview Handover";
    let problem = editor.invoke_commit_design_title(title.into());
    let unchanged_tiers = before.zip(harness_support::editor_design()).is_some_and(|(before, after)| {
        before.tiers == after.tiers && before.tier_ids_eq(&after)
    });
    if !ctx.expect(
        problem.is_empty() && unchanged_tiers && editor.get_design_title() == title && editor.get_is_dirty(),
        "edit-design",
        format!("the title edit must be unsaved and preserve the pavilion: {problem:?}"),
    ) || !open_culet_from_the_menu(ctx, ui) || !expect_culet_preview(ctx, ui) {
        return;
    }
    let edited = harness_support::editor_design_dump();
    let other = library.get_diagram_list().iter().position(|row| row.id != opened);
    let Some((picked, _)) = other.and_then(|index| select_row(ctx, index)) else {
        ctx.expect(false, "library-select", "the library has no second row");
        return;
    };
    if !ctx.expect(picked != opened, "distinct-library-row", "both picks addressed one row")
        || !ctx.wait_for("the second row's detail commits", WORKER, || {
            library.get_selected_entry_id() == picked
        })
    {
        return;
    }
    let arrived = ctx.wait_for("the second row's stone is built or refused", WORKER, || {
        library.get_detail_geometry_ready() || library.get_detail_geometry_failed()
    });
    let shown = arrived && ctx.expect(
        library.get_detail_geometry_ready() && viewport.get_view_owner() == 2,
        "library-picture",
        format!(
            "selected {}, geometry ready {}, failed {}, picture owner {}, view-only reason {}",
            library.get_selected_entry_id(), library.get_detail_geometry_ready(),
            library.get_detail_geometry_failed(), viewport.get_view_owner(),
            viewport.get_view_only_reason(),
        ),
    );
    if shown {
        let closed = ctx.wait_for("the lost preview closes the window", WORKER, || {
            builder.get_builder_kind() == 0 && harness_support::harness_stone_status(ui).is_none()
        });
        ctx.expect(
            closed && panels(ctx.app) == 0
                && viewport.get_view_owner() == 2
                && harness_source_entry_id() == Some(i64::from(opened))
                && edited.is_some() && harness_support::editor_design_dump() == edited,
            "library-closes-preview",
            "the command window, the library picture, or the unsaved editor design changed incorrectly",
        );
    }
    ui.invoke_edit_view_entered();
    ctx.wait_for("the editor has the picture again", WORKER, || {
        viewport.get_view_owner() == 1
    });
}

fn an_edit_closes_a_refused_window(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let builder = ui.global::<PathBuilderModel>();
    let viewport = ui.global::<ViewportModel>();
    if !open_culet_from_the_menu(ctx, ui) {
        return;
    }
    builder.set_builder_angle("abc".into());
    builder.invoke_builder_update();
    let refused = ctx.wait_for("the angle is refused", WORKER, || {
        builder.get_builder_status() == 3 && builder.get_builder_refusal_on_angle()
            && harness_support::harness_stone_status(ui).is_none()
    });
    if !ctx.expect(
        refused && !builder.get_builder_refusal().is_empty() && panels(ctx.app) == 1
            && viewport.get_view_owner() == 1,
        "refused-stays",
        "a refused angle did not keep one window with its reason and the editor on the stone",
    ) {
        return;
    }
    let before = harness_design_generation();
    let edited = dialogs::nudge_first_tier(ui);
    let after = harness_design_generation();
    if !ctx.expect(
        edited && before.zip(after).is_some_and(|(old, new)| new > old),
        "edit-refused-command-design",
        format!("the tier nudge did not advance the open design: {before:?} to {after:?}"),
    ) {
        return;
    }
    let closed = ctx.wait_for("an edit closes the window", WORKER, || {
        builder.get_builder_kind() == 0
    });
    ctx.expect(
        closed && panels(ctx.app) == 0 && viewport.get_view_owner() == 1
            && harness_support::harness_stone_status(ui).is_none(),
        "edit-closes-refused-command",
        "the refused command window or a preview remained after the editor's design changed",
    );
}

fn palette_has_its_window(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    let builder = ui.global::<PathBuilderModel>();
    let commands = ui.global::<CommandModel>();
    let panel = ui.global::<ParametersModel>();
    let pavilion = editor
        .get_tiers()
        .iter()
        .filter(|row| row.angle_deg.starts_with('-') || row.block == "Pavilion")
        .last()
        .map_or(0, |row| row.index);
    for id in [
        "tiers.split",
        "tiers.merge",
        "tiers.add_culet_facets",
        "tiers.add_break_facets",
    ] {
        editor.set_selected_tier_index(pavilion);
        panel.invoke_show_panel(2);
        pump(400);
        commands.invoke_run(id.into());
        pump(400);
        ctx.expect(
            builder.get_builder_kind() != 0 && panels(ctx.app) == 1,
            "palette-window",
            format!(
                "{id}: kind {}, {} windows",
                builder.get_builder_kind(),
                panels(ctx.app)
            ),
        );
        if !wait_for_stone(ctx, &ui) {
            return;
        }
        let cancel = driving::pointer_press(ctx.app, Control::named(CANCEL));
        pump(400);
        let cancelled = builder.get_builder_kind() == 0;
        let cancel = cancel.map(|credit| credit.judge(cancelled));
        ctx.expect(
            cancelled && cancel.is_ok(),
            "palette-cancel",
            format!("{id}: the window could not be cancelled: {cancel:?}"),
        );
        ctx.expect(
            harness_support::harness_stone_status(&ui).is_none(),
            "palette-ghost",
            format!("{id}: a preview stayed on the stone"),
        );
    }
    an_unsolved_design_reads_in_the_window(ctx, &ui);
    ctx.check_health("the windows of the palette commands");
}

/// Without any tier there is no stone to cut: the reason stands in the window, not in a message.
fn an_unsolved_design_reads_in_the_window(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let editor = ui.global::<EditorModel>();
    let builder = ui.global::<PathBuilderModel>();
    while editor.get_tiers().row_count() > 0 {
        let count = editor.get_tiers().row_count();
        editor.invoke_remove_tier(0);
        pump(200);
        if editor.get_tiers().row_count() >= count {
            break;
        }
    }
    let mark = harness_support::message_mark();
    ui.global::<CommandModel>()
        .invoke_run("tiers.add_culet_facets".into());
    if !wait_for_stone(ctx, ui) {
        return;
    }
    let said = harness_support::messages_since(mark);
    ctx.expect(
        !builder.get_builder_refusal().is_empty() && said.is_empty(),
        "palette-refusal",
        format!(
            "the refusal reads {:?}, the messages are {said:?}",
            builder.get_builder_refusal()
        ),
    );
}
