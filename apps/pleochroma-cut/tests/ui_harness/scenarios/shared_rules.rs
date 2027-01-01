//! Scenarios: the desktop's real callbacks give the results of the rules it shares with the
//! browser (`pleochroma-editor`): the Interface Scale entries, the command palette, and the
//! size and selection hint of the Solid view's drag handles.

use super::{
    Scenario,
    editor::{Card, template_design},
    existing_install,
};
use crate::support::{
    Ctx,
    app::{pump, wait_until},
};
use pleochroma_cut::{
    CommandPaletteModel, EditorModel, MainWindow, ManipulateModel, PreferencesModel, RelationModel,
    SolidPreviewModel, ViewportModel, gui::preferences::saved_ui_scale_factor, harness_support,
};
use slint::{ComponentHandle, Model};
use std::time::Duration;

/// How long a solve, a frame or a saved setting may take.
const SETTLE: Duration = Duration::from_secs(30);
/// The unscaled grab radius of a handle, logical pixels.
const BASE_RADIUS: f32 = 12.0;

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "shared_rules_interface_scale_entries",
            seed: existing_install,
            run: interface_scale_entries,
        },
        Scenario {
            name: "shared_rules_command_palette",
            seed: existing_install,
            run: command_palette,
        },
        Scenario {
            name: "shared_rules_handle_size_and_hints",
            seed: existing_install,
            run: handle_size_and_hints,
        },
        Scenario {
            name: "shared_rules_handles_only_where_facets_are_drawn",
            seed: existing_install,
            run: handles_and_their_hint_only_where_facets_are_drawn,
        },
        Scenario {
            name: "shared_rules_reason_for_hidden_handles",
            seed: existing_install,
            run: the_reason_for_hidden_handles_is_the_one_the_placement_gives,
        },
    ]
}

/// The dialog offers Automatic then 75 to 200 % in this order, 125 % is
/// entry 5 and 200 % entry 8, and a saved 125 % is what the next start scales the window by.
/// Fails when a label moves or 125 % is not kept.
fn interface_scale_entries(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let prefs = ui.global::<PreferencesModel>();
    let labels: Vec<String> = prefs
        .get_ui_scale_options()
        .iter()
        .map(|label| label.to_string())
        .collect();
    ctx.expect(
        labels
            == [
                "Automatic",
                "75 %",
                "90 %",
                "100 %",
                "110 %",
                "125 %",
                "150 %",
                "175 %",
                "200 %",
            ],
        "scale-labels",
        format!("the combo lists {labels:?}"),
    );
    prefs.invoke_ui_scale_changed(5);
    let path = harness_support::settings_path();
    let saved = wait_until(SETTLE, || {
        std::fs::read_to_string(&path).is_ok_and(|text| text.contains("ui_scale_percent = 125"))
    });
    ctx.expect(
        saved,
        "scale-saved",
        "125 % was not written to the settings",
    );
    // A `SLINT_SCALE_FACTOR` the user set wins over the saved scale.
    if std::env::var_os("SLINT_SCALE_FACTOR").is_none() {
        let factor = saved_ui_scale_factor();
        ctx.expect(
            factor.as_deref() == Some("1.25"),
            "scale-next-start",
            format!("the next start would scale by {factor:?}"),
        );
    }
    prefs.invoke_ui_scale_changed(0);
}

/// Types `query` into the open palette and returns its rows as (title, reason).
fn palette_rows(ui: &MainWindow, query: &str) -> Vec<(String, String)> {
    let palette = ui.global::<CommandPaletteModel>();
    palette.set_query(query.into());
    palette.invoke_query_changed();
    pump(100);
    palette
        .get_rows()
        .iter()
        .map(|row| (row.title.to_string(), row.reason.to_string()))
        .collect()
}

/// Opens the palette and returns the rows for `query`.
fn open_palette(ui: &MainWindow, query: &str) -> Vec<(String, String)> {
    ui.global::<CommandPaletteModel>().invoke_open_palette();
    pump(100);
    palette_rows(ui, query)
}

/// The reason of the row titled `title`; `None` when it is not listed.
fn reason_of<'a>(rows: &'a [(String, String)], title: &str) -> Option<&'a str> {
    rows.iter()
        .find(|(name, _)| name == title)
        .map(|(_, reason)| reason.as_str())
}

/// The palette ranks overlapping titles in a fixed order, shows the first
/// failing requirement (the guide's lock before the missing design), runs an available
/// command once, lists it first and once afterwards, and keeps the desktop's own conditions
/// (the editor's design on the picture, the page on screen). Fails when the desktop checks
/// its requirements in another order or runs a command twice.
fn command_palette(ctx: &mut Ctx<'_>) {
    const SNAP: &str = "Toggle Snap for Angle and Depth";
    let ui = ctx.app.ui().clone_strong();
    let palette = ui.global::<CommandPaletteModel>();
    let rows = open_palette(&ui, "save");
    let first: Vec<&str> = rows
        .iter()
        .take(2)
        .map(|(title, _)| title.as_str())
        .collect();
    ctx.expect(
        first == ["Save", "Save As..."],
        "palette-order",
        format!("\"save\" lists {first:?} first"),
    );
    ctx.expect(
        reason_of(&rows, "Save") == Some("Open or create a design first"),
        "palette-missing-design",
        format!("Save without a design says {:?}", reason_of(&rows, "Save")),
    );
    let mark = harness_support::message_mark();
    palette.invoke_activate(0);
    ctx.expect(
        palette.get_open(),
        "palette-blocked-stays",
        "a blocked command closed the palette",
    );
    ctx.expect_message(
        mark,
        "info",
        "Save is not available right now. Open or create a design first.",
    );

    let guide = ui.global::<pleochroma_cut::GuideModel>();
    guide.set_open(true);
    let locked = palette_rows(&ui, "save");
    ctx.expect(
        reason_of(&locked, "Save") == Some("Locked by the guide"),
        "palette-locked",
        format!("a locked Save says {:?}", reason_of(&locked, "Save")),
    );
    guide.set_open(false);
    palette.invoke_close_palette();

    if !template_design(ctx, Card::First) {
        return;
    }
    let manipulate = ui.global::<ManipulateModel>();
    let was_off = manipulate.get_snap_off();
    for run in 0..2 {
        let rows = open_palette(&ui, if run == 0 { "snap for angle" } else { "" });
        let listed = rows.iter().filter(|(title, _)| title == SNAP).count();
        ctx.expect(
            listed == 1 && rows.first().is_some_and(|(title, _)| title == SNAP),
            "palette-recent",
            format!("run {run}: {SNAP} is listed {listed} time(s), not first"),
        );
        let before = manipulate.get_snap_off();
        palette.invoke_activate(0);
        pump(200);
        ctx.expect(
            manipulate.get_snap_off() != before && !palette.get_open(),
            "palette-runs-once",
            format!(
                "run {run}: the command did not run exactly once: snap off {before} became {}, \
                 palette open {}, reason {:?}",
                manipulate.get_snap_off(),
                palette.get_open(),
                reason_of(&rows, SNAP)
            ),
        );
    }
    ctx.expect(
        manipulate.get_snap_off() == was_off,
        "palette-runs-once",
        "two activations did not toggle twice",
    );

    let viewport = ui.global::<ViewportModel>();
    let owner = viewport.get_view_owner();
    viewport.set_view_owner(2);
    let library = open_palette(&ui, "add tier");
    ctx.expect(
        reason_of(&library, "Add Tier") == Some("Go back to your own design first"),
        "palette-editor-design",
        format!("Add Tier says {:?}", reason_of(&library, "Add Tier")),
    );
    palette.invoke_close_palette();
    viewport.set_view_owner(owner);
    ui.set_active_tab(2);
    let files = open_palette(&ui, "add tier");
    ctx.expect(
        reason_of(&files, "Add Tier").is_none(),
        "palette-page",
        "Add Tier is listed on the Files tab",
    );
    palette.invoke_close_palette();
    ui.set_active_tab(0);
}

/// One tier of the table: its row number and the name its hints open with.
#[derive(Clone)]
struct Tier {
    index: i32,
    label: String,
}

impl Tier {
    fn new(index: i32, name: &str) -> Self {
        let label = if name.is_empty() {
            format!("Tier {}", index + 1)
        } else {
            let mut chars = name.chars();
            chars
                .next()
                .map_or_default(|first| first.to_uppercase().chain(chars).collect())
        };
        Self { index, label }
    }

    fn free_hint(&self) -> String {
        format!(
            "{} selected. Drag A to tilt it, D to move it in or out, or I to turn it around \
             the index wheel.",
            self.label
        )
    }
}

/// Selects `index` and waits for its handles.
fn select(ui: &MainWindow, index: i32) -> bool {
    ui.global::<EditorModel>().set_selected_tier_index(index);
    pump(100);
    let model = ui.global::<ManipulateModel>();
    let ready = wait_until(SETTLE, || {
        model.get_handles_visible()
            && model.get_depth_visible()
            && harness_support::solved_masts_match_design()
    });
    pump(200);
    ready
}

/// Turns "Larger Handles" on or off as the dialog's switch does.
fn set_large(ui: &MainWindow, large: bool) {
    let prefs = ui.global::<PreferencesModel>();
    prefs.set_large_handles(large);
    prefs.invoke_large_handles_changed(large);
}

/// A point or a direction in the view.
type Point = (f32, f32);

/// The visible, grabbable handle farthest from the others: its kind, tip and the unit
/// direction from the anchor to the tip.
fn lone_handle(ui: &MainWindow) -> Option<(i32, Point, Point)> {
    let model = ui.global::<ManipulateModel>();
    let anchor = (model.get_anchor_x(), model.get_anchor_y());
    let handles: Vec<(i32, (f32, f32))> = [
        (
            0,
            model.get_angle_visible(),
            (model.get_angle_tip_x(), model.get_angle_tip_y()),
        ),
        (
            1,
            model.get_depth_visible(),
            (model.get_depth_tip_x(), model.get_depth_tip_y()),
        ),
        (
            2,
            model.get_index_visible(),
            (model.get_index_tip_x(), model.get_index_tip_y()),
        ),
    ]
    .into_iter()
    .filter(|&(_, visible, _)| visible)
    .map(|(kind, _, tip)| (kind, tip))
    .collect();
    let apart = |kind: i32, tip: (f32, f32)| {
        handles
            .iter()
            .filter(|&&(other, _)| other != kind)
            .map(|&(_, other)| (other.0 - tip.0).hypot(other.1 - tip.1))
            .fold(f32::INFINITY, f32::min)
    };
    let (kind, tip) = handles
        .iter()
        .copied()
        .filter(|&(kind, tip)| model.invoke_handle_hit_test(tip.0, tip.1) == kind)
        .max_by(|a, b| apart(a.0, a.1).total_cmp(&apart(b.0, b.1)))?;
    let (dx, dy) = (tip.0 - anchor.0, tip.1 - anchor.1);
    let length = dx.hypot(dy);
    (length > 1.0).then_some((kind, tip, (dx / length, dy / length)))
}

/// Presses 0.9, 1.3 and 1.7 base radii beyond a handle's tip: a normal handle is grabbed by
/// the first only, a large one (1.6 times) by the first two.
fn expect_radius(ctx: &mut Ctx<'_>, ui: &MainWindow, large: bool, zoom: f32, view: &str) {
    let Some((kind, tip, direction)) = lone_handle(ui) else {
        ctx.expect(false, "handle-probe", format!("{view}: no handle to probe"));
        return;
    };
    let model = ui.global::<ManipulateModel>();
    for (factor, inside) in [(0.9, true), (1.3, large), (1.7, false)] {
        let distance = factor * BASE_RADIUS / zoom;
        let hit = model.invoke_handle_hit_test(
            direction.0.mul_add(distance, tip.0),
            direction.1.mul_add(distance, tip.1),
        );
        ctx.expect(
            hit == if inside { kind } else { -1 },
            "handle-radius",
            format!("{view}, large {large}: {distance} px beyond handle {kind} hit {hit}"),
        );
    }
}

/// Moves the pointer onto a handle and off again, which rewords the hint line.
fn hover_and_leave(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let Some((_, tip, _)) = lone_handle(ui) else {
        ctx.expect(false, "handle-hover", "no handle to hover");
        return;
    };
    let model = ui.global::<ManipulateModel>();
    model.invoke_handle_hover(tip.0, tip.1);
    model.invoke_handle_hover(-1000.0, -1000.0);
    pump(200);
}

/// The grab radius is 12 px, 1.6 times that with Larger Handles, in the 3D
/// view and at two Diagram zooms; a free selection is explained only with Larger Handles and
/// a driven one at either size, each once. Fails when the desktop scales its radius by
/// another factor or words the hint again for an unchanged selection.
fn handle_size_and_hints(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    if !template_design(ctx, Card::First) {
        return;
    }
    let editor = ui.global::<EditorModel>();
    let crowns: Vec<Tier> = editor
        .get_tiers()
        .iter()
        .filter(|row| row.block == "Crown" && !row.indices_full.trim().is_empty())
        .map(|row| Tier::new(row.index, row.name.as_str()))
        .collect();
    let [first, second, ..] = crowns.as_slice() else {
        ctx.expect(
            false,
            "handle-crowns",
            "the template has under two crown tiers",
        );
        return;
    };
    let model = ui.global::<ManipulateModel>();
    set_large(&ui, false);
    if !ctx.expect(
        select(&ui, first.index),
        "handle-place",
        "no handles for the first crown tier",
    ) {
        return;
    }
    ctx.expect(
        model.get_hint_text() != first.free_hint().as_str(),
        "hint-small-quiet",
        "normal handles were given the free selection hint",
    );
    expect_radius(ctx, &ui, false, 1.0, "3D view");

    set_large(&ui, true);
    ctx.expect(
        (model.get_handle_scale() - 1.6).abs() < 1.0e-6,
        "handle-scale",
        format!("Larger Handles draws at {}", model.get_handle_scale()),
    );
    select(&ui, second.index);
    let explained = wait_until(SETTLE, || {
        model.get_hint_text() == second.free_hint().as_str()
    });
    ctx.expect(
        explained,
        "hint-large-shown",
        format!("the line reads {:?}", model.get_hint_text()),
    );
    expect_radius(ctx, &ui, true, 1.0, "3D view");
    hover_and_leave(ctx, &ui);
    ctx.expect(
        model.get_hint_text() != second.free_hint().as_str(),
        "hint-once",
        "an unchanged selection was explained again",
    );

    let solid = ui.global::<SolidPreviewModel>();
    solid.set_view_mode(3);
    let drawn = wait_until(SETTLE, || {
        solid.get_has_diagram() && model.get_handles_visible()
    });
    if ctx.expect(drawn, "handle-diagram", "no handles in the Diagram view") {
        pump(300);
        for zoom in [1.0, 2.0] {
            model.set_view_zoom(zoom);
            expect_radius(ctx, &ui, true, zoom, "Diagram view");
            set_large(&ui, false);
            expect_radius(ctx, &ui, false, zoom, "Diagram view");
            set_large(&ui, true);
        }
        model.set_view_zoom(1.0);
    }
    solid.set_view_mode(0);
    pump(300);
    driven_hint(ctx, &ui, first);
}

/// In the traced views (Path-Traced and Ray-Traced alone) no handle is shown or grabbed and
/// the line does not explain any; back in the Solid view both are there again. Fails when the
/// handles are placed or explained over a picture that draws no facets.
fn handles_and_their_hint_only_where_facets_are_drawn(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    if !template_design(ctx, Card::First) {
        return;
    }
    let crowns: Vec<Tier> = ui
        .global::<EditorModel>()
        .get_tiers()
        .iter()
        .filter(|row| row.block == "Crown" && !row.indices_full.trim().is_empty())
        .map(|row| Tier::new(row.index, row.name.as_str()))
        .collect();
    let [first, second, ..] = crowns.as_slice() else {
        ctx.expect(
            false,
            "facets-crowns",
            "the template has under two crown tiers",
        );
        return;
    };
    let model = ui.global::<ManipulateModel>();
    let solid = ui.global::<SolidPreviewModel>();
    set_large(&ui, true);
    for mode in [1, 4] {
        select(&ui, first.index);
        if !ctx.expect(
            select(&ui, second.index),
            "facets-place",
            "no handles for the second crown tier",
        ) {
            break;
        }
        let tip = (model.get_angle_tip_x(), model.get_angle_tip_y());
        select(&ui, first.index);
        solid.set_view_mode(mode);
        ui.global::<EditorModel>()
            .set_selected_tier_index(second.index);
        ctx.expect(
            wait_until(SETTLE, || !model.get_handles_visible()),
            "facets-hidden",
            format!("view {mode}: the handles stay"),
        );
        pump(300);
        let hit = model.invoke_handle_hit_test(tip.0, tip.1);
        ctx.expect(
            hit == -1,
            "facets-no-hit",
            format!("view {mode}: handle {hit} can be grabbed"),
        );
        ctx.expect(
            model.get_hint_text() != second.free_hint().as_str(),
            "facets-no-hint",
            format!("view {mode}: the line reads {:?}", model.get_hint_text()),
        );
        solid.set_view_mode(0);
        ctx.expect(
            wait_until(SETTLE, || {
                model.get_handles_visible()
                    && model.get_hint_text() == second.free_hint().as_str()
            }),
            "facets-back",
            format!("after view {mode} the line reads {:?}", model.get_hint_text()),
        );
    }
    set_large(&ui, false);
}

/// Waits until the harness's reason for hidden handles opens with `opening`.
fn expect_reason(ctx: &mut Ctx<'_>, ui: &MainWindow, opening: &str, step: &str) {
    let found = wait_until(SETTLE, || {
        harness_support::handles_hidden_reason(ui).starts_with(opening)
    });
    ctx.expect(
        found,
        "hidden-reason",
        format!(
            "{step}: the reason reads {:?}, not {opening:?}",
            harness_support::handles_hidden_reason(ui)
        ),
    );
}

/// The reason the harness prints is the placement's own: no tier in the Solid view and in the
/// Diagram, a placeable crown tier, a traced view and an armed Pick Meet. Fails when the
/// harness checks on its own and words another cause.
fn the_reason_for_hidden_handles_is_the_one_the_placement_gives(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    if !template_design(ctx, Card::First) {
        return;
    }
    let editor = ui.global::<EditorModel>();
    let solid = ui.global::<SolidPreviewModel>();
    let manipulate = ui.global::<ManipulateModel>();
    editor.set_selected_tier_index(-1);
    expect_reason(ctx, &ui, "no tier is selected", "Solid view");
    solid.set_view_mode(3);
    expect_reason(ctx, &ui, "no tier is selected", "Diagram");
    solid.set_view_mode(0);
    let crown = editor
        .get_tiers()
        .iter()
        .find(|row| row.block == "Crown" && !row.indices_full.trim().is_empty())
        .map(|row| row.index);
    let Some(crown) = crown else {
        ctx.expect(false, "reason-crown", "the template has no crown tier");
        return;
    };
    if !ctx.expect(
        select(&ui, crown),
        "reason-place",
        "no handles for the crown tier",
    ) {
        return;
    }
    expect_reason(ctx, &ui, "placeable", "crown tier");
    solid.set_view_mode(1);
    expect_reason(
        ctx,
        &ui,
        "this view draws no facets of the design",
        "traced view",
    );
    solid.set_view_mode(0);
    expect_reason(ctx, &ui, "placeable", "back in the Solid view");
    let rows: Vec<i32> = editor.get_tiers().iter().map(|row| row.index).collect();
    let pickable = rows.into_iter().find(|&row| {
        editor.set_selected_tier_index(row);
        pump(100);
        manipulate.get_pick_available()
    });
    if !ctx.expect(
        pickable.is_some(),
        "reason-pickable",
        "no tier of the template can take a pick",
    ) {
        return;
    }
    manipulate.set_pick_mode(true);
    manipulate.invoke_pick_toggled();
    expect_reason(
        ctx,
        &ui,
        "pick mode shows the stone before the tier is cut",
        "Pick Meet armed",
    );
    manipulate.set_pick_mode(false);
    manipulate.invoke_pick_toggled();
}

/// The driven half of [`handle_size_and_hints`]: a tier of a linked step series is explained
/// with normal and with large handles, once per selection.
fn driven_hint(ctx: &mut Ctx<'_>, ui: &MainWindow, free: &Tier) {
    let editor = ui.global::<EditorModel>();
    let Some(base) = editor.get_tiers().row_data(0) else {
        return;
    };
    let angle: String = base
        .angle_full
        .chars()
        .filter(|c| c.is_ascii_digit() || *c == '.' || *c == '-')
        .collect();
    let Ok(angle) = angle.parse::<f64>() else {
        ctx.expect(false, "driven-setup", format!("no angle in {angle:?}"));
        return;
    };
    let indices = base
        .indices_full
        .replace(',', " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(",");
    ui.global::<RelationModel>()
        .invoke_generate_step_series_linked(
            "L".into(),
            format!("{:.2}", angle + 3.0).into(),
            "1.5".into(),
            "3".into(),
            indices.as_str().into(),
            "".into(),
        );
    let following = || {
        editor
            .get_tiers()
            .iter()
            .find(|row| !row.relation_text.is_empty())
            .map(|row| Tier::new(row.index, row.name.as_str()))
    };
    if !ctx.wait_for("a tier follows the relation", SETTLE, || following().is_some()) {
        return;
    }
    let Some(driven) = following() else {
        ctx.expect(false, "driven-setup", "no tier follows a relation");
        return;
    };
    let model = ui.global::<ManipulateModel>();
    let opening = format!("{0} follows a relation ({0} = ", driven.label);
    let explained = || {
        let hint = model.get_hint_text();
        hint.starts_with(&opening) && hint.contains("so it has no angle handle.")
    };
    for large in [false, true] {
        set_large(ui, large);
        select(ui, free.index);
        if !ctx.expect(
            select(ui, driven.index),
            "driven-place",
            "no handles for the driven tier",
        ) {
            return;
        }
        ctx.expect(
            wait_until(SETTLE, explained) && !model.get_angle_visible(),
            "driven-hint",
            format!("large {large}: the line reads {:?}", model.get_hint_text()),
        );
        hover_and_leave(ctx, ui);
        ctx.expect(
            !explained(),
            "driven-hint-once",
            format!("large {large}: the explanation came back without a new selection"),
        );
    }
    set_large(ui, false);
}
