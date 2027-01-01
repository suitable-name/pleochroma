//! The Stone tab's Color Pattern card and its stone window: typical zoning, Done, the Crystal
//! Axis gestures. The material target and the presets are in `color_pattern_save`.

use pleochroma_cut_core::{
    Design, MaterialSelection,
    material::pattern::{ColorPattern, PatternAxis, PatternColor, TemplateId, template},
};
use pleochroma_editor::{
    color_pattern::presets::gallery_templates,
    guide::viewing_events::{CRYSTAL_SECOND_AXIS_CHANGED, PATTERN_SAVED},
};
use pleochroma_web::{
    AxisCardModel, ColorPatternModel, GuideModel, PatternCardModel, StoneModel,
    harness::{Browser, Page},
};
use pleochroma_web_core::{
    host::native::workers::WorkerId,
    protocol::{ToWorker, WorkerRole},
    solve::SolveRequest,
    stone_tab::stone_material,
};
use slint::{ComponentHandle, Model};

use crate::{
    designs::{center_points_design, design_text, file_text, open},
    material_editor::{material, open_editor, open_stage, pick_material, put_raw, said},
};

/// The inspector's Stone tab.
const STONE: i32 = 5;
/// The lesson whose goal hears a pattern saved on the stone.
const ZONE_STEP: (&str, &str) = (
    "materials-zone-colors-from-variants",
    "Take the zone colors from variants",
);

/// A tourmaline, whose Crystal Axis lies in the table plane.
fn tourmaline() -> Design {
    let mut design = center_points_design(41.0);
    design.material = MaterialSelection {
        name: Some("Tourmaline".to_owned()),
        ..MaterialSelection::default()
    };
    design
}

fn show_stone_tab(page: &Page) {
    page.show_inspector_tab(STONE);
    page.settle();
}

fn design(page: &Page) -> Design {
    let app = page.app();
    let state = app.design.as_ref().expect("a design is open");
    state.session.design.clone()
}

fn undo_steps(page: &Page) -> usize {
    let app = page.app();
    let state = app.design.as_ref().expect("a design is open");
    state.session.history().len_undo()
}

/// The template of the pattern on the stone.
fn stone_template(page: &Page) -> Option<TemplateId> {
    design(page)
        .material
        .color_pattern_override
        .and_then(|pattern| pattern.template)
}

fn busy(page: &Page) -> bool {
    page.ui().global::<PatternCardModel>().get_typical_busy()
}

/// The oldest message of this Worker is a pattern's color solve.
const fn is_color_solve(message: &ToWorker) -> bool {
    matches!(
        message,
        ToWorker::Solve {
            request: SolveRequest::PatternColors { .. },
            ..
        }
    )
}

/// The Worker whose next message is a color solve.
fn color_worker(page: &Page) -> Option<WorkerId> {
    let workers = page.workers();
    let _ = workers.boot();
    workers
        .alive()
        .iter()
        .map(|worker| worker.id)
        .find(|&id| workers.inbox(id).first().is_some_and(is_color_solve))
}

/// Computes every color solve that waits.
pub fn finish_colors(page: &Page) {
    while let Some(id) = color_worker(page) {
        assert!(page.workers().run_next(id));
    }
}

/// Computes everything but color solves (the design's own solve).
fn finish_all_but_colors(page: &Page) {
    let workers = page.workers();
    loop {
        let _ = workers.boot();
        // The job Workers only: the render Workers would trace the picture for minutes.
        let next = workers
            .alive()
            .iter()
            .filter(|worker| worker.role == Some(WorkerRole::Solve))
            .map(|worker| worker.id)
            .find(|&id| {
                workers
                    .inbox(id)
                    .first()
                    .is_some_and(|message| !is_color_solve(message))
            });
        let Some(id) = next else {
            return;
        };
        assert!(workers.run_next(id));
    }
}

/// The row of the Watermelon chip of the card.
fn watermelon_chip(page: &Page) -> i32 {
    let row = page
        .ui()
        .global::<PatternCardModel>()
        .get_typical_chips()
        .iter()
        .position(|label| label == "Watermelon")
        .expect("tourmaline offers Watermelon");
    i32::try_from(row).expect("a row")
}

/// The gallery tile of `id` in the open Color Pattern window of the material `host`.
pub fn pick_template(page: &Page, host: &str, id: TemplateId) {
    let index = gallery_templates(host)
        .iter()
        .position(|entry| *entry == id)
        .expect("the gallery lists the template");
    page.ui()
        .global::<ColorPatternModel>()
        .invoke_template_picked(i32::try_from(index).expect("a tile"));
    page.settle();
}

/// Selects the layer in row `row` of the open window, the top layer first.
fn select_row(page: &Page, row: usize) {
    let window = page.ui().global::<ColorPatternModel>();
    let layer = window.get_zone_rows().row_data(row).expect("a layer");
    window.invoke_select_layer(layer.id);
    page.settle();
}

fn handle_positions(page: &Page) -> Vec<(i32, u32, u32)> {
    page.ui().global::<ColorPatternModel>().get_handle_points().iter()
        .map(|handle| (handle.kind, handle.x.to_bits(), handle.y.to_bits()))
        .collect()
}

fn covered_slice_handle(page: &Page) -> (f32, f32) {
    // At different panel widths the picker's left edge crosses the projected handles.
    for width in [1040, 1000, 980, 1120, 1280] {
        page.resize(width, 950);
        page.settle();
        let (x, y, w, h) = page.rect_of_id("ColorPatternDialog::pattern-picker");
        let (stage_x, stage_y, stage_w, stage_h) = page.rect_of_id("PatternStage::picture");
        let window = page.ui().global::<ColorPatternModel>();
        let covered = window.get_handle_points().iter().filter_map(|handle| {
            let at = (handle.x.mul_add(stage_w, stage_x), handle.y.mul_add(stage_h, stage_y));
            let inside = (x + 3.0..x + w - 3.0).contains(&at.0)
                && (y + 3.0..y + h - 3.0).contains(&at.1);
            inside.then_some((handle.kind, at))
        }).min_by_key(|(kind, at)| (*kind != 0, (at.0 - x).to_bits()));
        if let Some((_, point)) = covered {
            return point;
        }
    }
    panic!("the picker does not cover a rendered Slice handle");
}

fn check_open_picker_controls(page: &Page, window: &ColorPatternModel<'_>) {
    let (x, y, width, height) = page.rect_of_id("ColorPatternDialog::pattern-picker");
    let initial_slice = window.get_slice_pos();
    let (rail_x, rail_y, rail_width, rail_height) = page.rects_of("Slice position in percent")[0];
    let rail_middle = rail_width.mul_add(0.5, rail_x);
    let exposed = [0.08, 0.92].into_iter().map(|fraction| rail_height.mul_add(fraction, rail_y))
        .find(|at| !(x..x + width).contains(&rail_middle) || !(y..y + height).contains(at))
        .expect("an exposed part of the slice rail");
    page.click_at((rail_middle, exposed));
    assert!((window.get_slice_pos() - initial_slice).abs() > 0.05);
    assert!(window.get_picker_open());

    let initial_hue = window.get_picker_h();
    let (hue_x, hue_y, hue_width, hue_height) = page.rects_of("Hue")[0];
    let fraction = if initial_hue < 180.0 { 0.75 } else { 0.25 };
    page.click_at((hue_width.mul_add(fraction, hue_x), hue_height.mul_add(0.5, hue_y)));
    assert!((window.get_picker_h() - initial_hue).abs() > 1.0);

    let initial_lightness = window.get_picker_l();
    let (plane_x, plane_y, plane_width, plane_height) = page.rects_of("Chroma and lightness")[0];
    let fraction = if initial_lightness < 50.0 { 0.25 } else { 0.75 };
    page.click_at((plane_width.mul_add(0.5, plane_x), plane_height.mul_add(fraction, plane_y)));
    assert!((window.get_picker_l() - initial_lightness).abs() > 1.0);
    assert!(window.get_picker_open());
}

#[test]
fn a_press_on_the_picker_stays_on_the_picker() {
    Browser::new().page(|page| {
        page.resize(1280, 950);
        open(page, &file_text(&tourmaline()));
        show_stone_tab(page);
        // Watermelon is Tourmaline's typical pattern and is offered on its Stone card.
        click_chip(page);
        assert!(busy(page));
        finish_colors(page);
        assert_eq!(stone_template(page), Some(TemplateId::Watermelon));
        page.scroll_into_view("Color Pattern...");
        page.click_control("Color Pattern...");
        finish_colors(page);
        page.click_control("Slice");
        select_row(page, 0);
        let window = page.ui().global::<ColorPatternModel>();
        assert_eq!(window.get_view(), 1);
        let tile = window.get_color_tiles().row_data(0).expect("a layer color");
        page.click_control(&format!("{} color", tile.caption));
        assert!(window.get_picker_open());

        let handle = covered_slice_handle(page);
        let destination = (handle.0 + 14.0, handle.1 + 16.0);
        let (x, y, _, _) = page.rect_of_id("ColorPatternDialog::pattern-picker");
        let (stage_x, stage_y, stage_width, stage_height) = page.rect_of_id("PatternStage::picture");
        let (title_x, title_y, _, title_height) = page.rect_of_id("PatternPicker::picker-title");
        let pad = (x + 5.0, y + 32.0);
        let title_press_position = (title_x + 6.0, title_height.mul_add(0.5, title_y));
        let on_stage = |(px, py): (f32, f32)| {
            (stage_x..stage_x + stage_width).contains(&px)
                && (stage_y..stage_y + stage_height).contains(&py)
        };
        assert!(
            on_stage(pad) && on_stage(title_press_position),
            "both presses are over the stone stage"
        );

        page.click_control("Hex color");
        let layer = window.get_selected_row();
        let handles = handle_positions(page);
        assert!(!handles.is_empty(), "the Slice view has handles");
        let distance = page.app().view.distance.to_bits();
        assert_eq!(page.focused_label().as_deref(), Some("Hex color"));
        for from in [pad, title_press_position] {
            page.drag(from, (from.0, from.1 + 20.0));
            assert_eq!(page.focused_label().as_deref(), Some("Hex color"), "{from:?}");
        }
        page.scroll(pad.0, pad.1, 0.0, 40.0);
        page.drag(handle, destination);
        assert!(window.get_picker_open());
        assert_eq!(window.get_selected_row(), layer);
        assert_eq!(handle_positions(page), handles);
        assert_eq!(page.app().view.distance.to_bits(), distance);

        page.click_id("PatternPicker::picker-close");
        assert!(!window.get_picker_open());
        assert_eq!(handle_positions(page), handles);
        page.drag(handle, destination);
        page.settle();
        assert_ne!(handle_positions(page), handles, "the same uncovered handle moves");

        let tile = window.get_color_tiles().row_data(0).expect("a layer color");
        page.click_control(&format!("{} color", tile.caption));
        assert!(window.get_picker_open());
        check_open_picker_controls(page, &window);
    });
}

/// Fails when the one slider of the Simple interface is not named after what the shape of the
/// selected layer lets it set.
#[test]
fn a_split_layer_has_a_position_and_no_size() {
    Browser::new().page(|page| {
        let mut sapphire = center_points_design(41.0);
        sapphire.material = MaterialSelection {
            name: Some("Sapphire".to_owned()),
            ..MaterialSelection::default()
        };
        open(page, &file_text(&sapphire));
        show_stone_tab(page);
        page.scroll_into_view("Color Pattern...");
        page.click_control("Color Pattern...");
        finish_colors(page);

        pick_template(page, "Sapphire", TemplateId::Split);
        finish_colors(page);
        select_row(page, 0);
        assert_eq!(page.control_enabled("Position"), Some(true));
        assert_eq!(page.control_enabled("Size"), None);

        pick_template(page, "Sapphire", TemplateId::Sectors);
        finish_colors(page);
        select_row(page, 0);
        assert_eq!(page.control_enabled("Angle"), Some(true));
        assert_eq!(page.control_enabled("Size"), None);

        // The base layer is the last row.
        let rows = page
            .ui()
            .global::<ColorPatternModel>()
            .get_zone_rows()
            .row_count();
        select_row(page, rows - 1);
        assert_eq!(page.control_enabled("Size"), Some(false));
        assert_eq!(
            page.ui().global::<ColorPatternModel>().get_size_hint(),
            "The base layer fills everything the other layers do not cover."
        );
    });
}

fn click_chip(page: &Page) {
    page.scroll_into_view("Watermelon");
    page.click_control("Watermelon");
}

/// A typical Watermelon and the Crystal Axis through the table are
/// one edit: one Undo takes both back, one Redo brings both. Fails when the axis is a second
/// step.
#[test]
fn a_typical_watermelon_and_its_axis_are_one_undo_step() {
    Browser::new().page(|page| {
        open(page, &file_text(&tourmaline()));
        show_stone_tab(page);
        let original = design_text(page);
        assert!(!design(page).render_effects.c_axis_override_enabled);

        click_chip(page);
        assert!(busy(page), "matching");
        assert_eq!(design_text(page), original, "not before the colors");
        finish_colors(page);

        assert!(!busy(page));
        assert_eq!(stone_template(page), Some(TemplateId::Watermelon));
        let effects = design(page).render_effects;
        assert!(effects.c_axis_override_enabled);
        assert_eq!(effects.c_axis_tilt_deg, 0.0);
        assert_eq!(undo_steps(page), 1);
        let applied = design_text(page);

        page.click("Undo");
        assert_eq!(design_text(page), original);
        page.click("Redo");
        assert_eq!(design_text(page), applied);
    });
}

/// A material's color solve takes the lane of a typical match; the
/// card is released and the stone stays as it was. Closing a window that asked for no colors
/// leaves the match alone. Fails when "Matching..." stays after the replaced request ends.
#[test]
fn a_replaced_typical_match_releases_the_card() {
    for submits in [true, false] {
        let mut browser = Browser::new();
        browser.page(|_| {
            let mut held = material("Gamma", 1.7);
            held.record.absorption_bands_json =
                pleochroma_cut_core::material::absorption_bands_to_json(&[[450.0, 40.0, 0.2]]);
            put_raw(
                "Gamma",
                &pleochroma_web_core::custom_material_store::encode(&held),
            );
        });
        browser.page(|page| {
            open_stage(page, &file_text(&tourmaline()));
            pick_material(page, "Gamma");
            open_editor(page);
            // The editor keeps showing Gamma while the stone becomes a tourmaline again.
            pick_material(page, "Tourmaline");
            page.workers().finish_solves();
            let original = design_text(page);
            let steps = undo_steps(page);
            let row = watermelon_chip(page);
            page.ui()
                .global::<PatternCardModel>()
                .invoke_typical_chosen(row);
            page.settle();
            assert!(busy(page));

            page.click_control("Add Pattern...");
            let window = page.ui().global::<ColorPatternModel>();
            assert!(window.get_open());
            if submits {
                pick_template(page, "Gamma", TemplateId::Watermelon);
            }
            window.invoke_cancel();
            window.invoke_discard_confirmed();
            page.settle();
            assert!(!window.get_open());
            finish_colors(page);

            assert!(!busy(page), "submits: {submits}");
            if submits {
                assert_eq!(design_text(page), original);
                assert_eq!(undo_steps(page), steps);
            } else {
                assert_eq!(stone_template(page), Some(TemplateId::Watermelon));
                assert_eq!(undo_steps(page), steps + 1);
            }
        });
    }
}

/// A match asked again after the window forgot the first one stays
/// busy until its own answer and applies once; a chosen chip while busy asks nothing. Fails
/// when the older answer releases or edits anything.
#[test]
fn an_older_match_does_not_release_a_newer_one() {
    Browser::new().page(|page| {
        open(page, &file_text(&tourmaline()));
        show_stone_tab(page);
        let original = design_text(page);
        click_chip(page);
        page.scroll_into_view("Color Pattern...");
        page.click_control("Color Pattern...");
        page.ui().global::<ColorPatternModel>().invoke_cancel();
        page.settle();
        assert!(!page.ui().global::<ColorPatternModel>().get_open());
        assert!(!busy(page));

        click_chip(page);
        let row = watermelon_chip(page);
        page.ui()
            .global::<PatternCardModel>()
            .invoke_typical_chosen(row);
        page.settle();

        let older = color_worker(page).expect("the first match is computing");
        assert!(page.workers().run_next(older));
        assert!(busy(page), "the newer match is still out");
        assert_eq!(design_text(page), original);

        finish_colors(page);
        assert!(!busy(page));
        assert_eq!(stone_template(page), Some(TemplateId::Watermelon));
        assert_eq!(undo_steps(page), 1);
    });
}

/// Opens the stone's Color Pattern window, picks the typical Watermelon (the first typical
/// tile of a tourmaline) and solves its colors.
fn watermelon_window(page: &Page) {
    page.scroll_into_view("Color Pattern...");
    page.click_control("Color Pattern...");
    let window = page.ui().global::<ColorPatternModel>();
    assert!(window.get_open());
    window.invoke_typical_picked(0);
    page.settle();
    finish_colors(page);
}

fn saw(page: &Page, event: &str) -> bool {
    page.lesson_events().iter().any(|seen| seen == event)
}

/// Done puts the pattern on the stone as one step, renders it and
/// reports the save; a Done that changes nothing only closes. Fails when an unchanged Done
/// reports a save.
#[test]
fn done_applies_the_pattern_once_and_an_unchanged_done_only_closes() {
    Browser::new().page(|page| {
        open(page, &file_text(&tourmaline()));
        show_stone_tab(page);
        let original = design_text(page);
        watermelon_window(page);
        page.enter_lesson_step(ZONE_STEP.0, ZONE_STEP.1);
        page.click_control("Done");

        assert!(!page.ui().global::<ColorPatternModel>().get_open());
        assert_eq!(stone_template(page), Some(TemplateId::Watermelon));
        let traced = stone_material(&design(page), &[]).expect("the stone resolves");
        assert!(traced.zoning.is_some(), "the picture has zones");
        assert_eq!(undo_steps(page), 1);
        assert!(saw(page, PATTERN_SAVED));
        assert!(said(
            page,
            "success",
            "Saved the color pattern to this stone."
        ));

        page.scroll_into_view("Color Pattern...");
        page.click_control("Color Pattern...");
        finish_colors(page);
        page.enter_lesson_step(ZONE_STEP.0, ZONE_STEP.1);
        page.click_control("Done");
        assert!(!page.ui().global::<ColorPatternModel>().get_open());
        assert_eq!(undo_steps(page), 1);
        assert!(!saw(page, PATTERN_SAVED));

        page.click("Undo");
        assert_eq!(design_text(page), original);
    });
}

/// Another design, another width or another material under the
/// open window refuse Done: nothing is written, the window stays and no save is reported. Fails
/// when Done applies the pattern to whatever is open.
#[test]
fn done_refuses_a_stone_that_changed_under_the_window() {
    for change in ["document", "width", "material"] {
        Browser::new().page(|page| {
            open(page, &file_text(&tourmaline()));
            show_stone_tab(page);
            watermelon_window(page);
            match change {
                "document" => {
                    let mut other = tourmaline();
                    other.tiers[1].angle_deg = -43.0;
                    page.drop_file("other.psdd", file_text(&other).into_bytes());
                    page.wait_ms(300);
                    finish_all_but_colors(page);
                }
                "width" => {
                    page.ui()
                        .global::<StoneModel>()
                        .invoke_width_entered("9".into());
                    page.settle();
                }
                _ => pick_material(page, "Sapphire"),
            }
            let changed = design_text(page);
            let steps = undo_steps(page);

            page.enter_lesson_step(ZONE_STEP.0, ZONE_STEP.1);
            page.click_control("Done");

            let window = page.ui().global::<ColorPatternModel>();
            assert!(window.get_open(), "{change}");
            assert_eq!(design_text(page), changed, "{change}");
            assert_eq!(undo_steps(page), steps, "{change}");
            assert!(said(page, "error", "material changed"), "{change}");
            assert!(!saw(page, PATTERN_SAVED), "{change}");
        });
    }
}

/// Renames the layer in row `row` through the name field.
fn rename_layer(page: &Page, row: usize, name: &str) {
    let window = page.ui().global::<ColorPatternModel>();
    let layer = window.get_zone_rows().row_data(row).expect("a layer");
    window.invoke_start_rename(layer.id);
    window.set_rename_text(name.into());
    window.invoke_commit_rename();
    page.settle();
}

/// Picks `variant` in the From variant list of the layer in row `row`. The list marks an
/// estimated built-in variant after its name.
fn color_from_variant(page: &Page, row: usize, variant: &str) {
    select_row(page, row);
    let window = page.ui().global::<ColorPatternModel>();
    let estimated = format!("{variant} (Estimated)");
    let index = window
        .get_variant_labels()
        .iter()
        .position(|label| label == variant || label == estimated.as_str())
        .unwrap_or_else(|| panic!("the list has no {variant}"));
    window.invoke_variant_picked(i32::try_from(index).expect("an entry"));
    page.settle();
}

/// The variant keys of the core and of the rim (the base) of the pattern on the stone.
fn saved_keys(page: &Page) -> [String; 2] {
    let pattern = design(page)
        .material
        .color_pattern_override
        .expect("a pattern on the stone");
    [&pattern.zones[0], &pattern.base].map(|zone| match &zone.color {
        PatternColor::Variant { key, .. } => key.clone(),
        _ => String::new(),
    })
}

/// The zone lesson reads the saved layers by where they lie. Fails when it reads their names:
/// a stone colored inside out under exchanged names would then finish the step, or the right
/// colors under exchanged names would not.
#[test]
fn the_zone_lesson_reads_the_saved_roles_and_not_the_names() {
    Browser::new().page(|page| {
        open(page, &file_text(&tourmaline()));
        show_stone_tab(page);
        watermelon_window(page);
        page.enter_lesson_step(ZONE_STEP.0, ZONE_STEP.1);
        let guide = page.ui().global::<GuideModel>();
        let step = guide.get_step_index();
        let unmet = || {
            page.wait_ms(3_000);
            !guide.get_step_done() && guide.get_step_index() == step
        };

        // Row 0 is the core, row 1 the rim. The colors are exchanged, then the names
        // through a third one, so every label reads as the lesson asks.
        color_from_variant(page, 0, "Verdelite");
        color_from_variant(page, 1, "Rubellite");
        rename_layer(page, 1, "Spare");
        rename_layer(page, 0, "Rim");
        rename_layer(page, 1, "Core");
        assert!(unmet(), "a draft is not saved");
        page.click_control("Done");
        assert_eq!(
            saved_keys(page),
            ["tourmaline.verdelite", "tourmaline.rubellite"]
        );
        assert!(unmet(), "the stone is inside out");

        // The right colors under the exchanged names.
        page.scroll_into_view("Color Pattern...");
        page.click_control("Color Pattern...");
        finish_colors(page);
        color_from_variant(page, 0, "Rubellite");
        color_from_variant(page, 1, "Verdelite");
        assert!(unmet(), "a draft is not saved");
        page.click_control("Done");
        assert_eq!(
            saved_keys(page),
            ["tourmaline.rubellite", "tourmaline.verdelite"]
        );
        assert!(!unmet(), "the roles are right");
    });
}

/// The card's Lay Axis in Table Plane and Reset to Material Pattern are one step each. Fails
/// when either button is not connected.
#[test]
fn lay_axis_and_reset_edit_the_stone() {
    Browser::new().page(|page| {
        let mut start = tourmaline();
        let mut pattern: ColorPattern =
            template(TemplateId::Bicolor, PatternAxis::FollowsCrystalAxis);
        for at in pattern.unsolved_colors() {
            assert!(pattern.set_color_bands(at, vec![[520.0, 40.0, 0.3]]));
        }
        start.material.color_pattern_override = Some(pattern);
        start.render_effects.c_axis_override_enabled = true;
        start.render_effects.c_axis_tilt_deg = 20.0;
        open(page, &file_text(&start));
        show_stone_tab(page);

        page.scroll_into_view("Lay Axis in Table Plane");
        page.click_control("Lay Axis in Table Plane");
        assert_eq!(design(page).render_effects.c_axis_tilt_deg, 90.0);
        assert_eq!(undo_steps(page), 1);

        page.scroll_into_view("Reset to Material Pattern");
        page.click_control("Reset to Material Pattern");
        assert_eq!(design(page).material.color_pattern_override, None);
        assert_eq!(undo_steps(page), 2);
    });
}

/// In the Crystal Axis card: an Undo or another design retires a slider gesture, so its
/// later moves and release edit and announce nothing, and two moves of one gesture are one
/// step. Fails when a gesture is not bound to the design it started on.
///
/// The moves and releases are the sliders' own callbacks: a held pointer cannot also press Undo
/// or open a design.
#[test]
fn an_undo_or_another_design_retires_the_axis_slider_gestures() {
    Browser::new().page(|page| {
        let mut start = center_points_design(41.0);
        start.material.name = Some("Tanzanite".to_owned());
        open(page, &file_text(&start));
        show_stone_tab(page);
        let card = page.ui().global::<AxisCardModel>();
        card.invoke_set_for_stone_chosen(true);
        page.settle();
        let set = design_text(page);
        assert_eq!(undo_steps(page), 1);

        card.invoke_angles_moved(20.0, 10.0);
        card.invoke_angles_moved(25.0, 10.0);
        page.settle();
        assert_eq!(undo_steps(page), 2, "one gesture, one step");
        page.press("Ctrl+Z");
        card.invoke_angles_moved(40.0, 10.0);
        card.invoke_angles_released();
        page.settle();
        assert_eq!(design_text(page), set, "tilt after Undo");
        assert_eq!(undo_steps(page), 1);

        card.invoke_second_axis_chosen(true);
        page.settle();
        card.invoke_second_turn_moved(30.0);
        page.settle();

        let mut other = center_points_design(44.0);
        other.material.name = Some("Tanzanite".to_owned());
        page.drop_file("other.psdd", file_text(&other).into_bytes());
        page.click_control("Discard");
        page.wait_ms(300);
        page.workers().finish_solves();
        show_stone_tab(page);
        let second = design_text(page);
        // Entered after the drop: a lesson locks the file operations.
        page.enter_lesson_step("viewing-live-render", "The stone's material");
        card.invoke_second_turn_moved(70.0);
        card.invoke_second_turn_released();
        page.settle();
        assert_eq!(design_text(page), second, "turn after another design");
        assert_eq!(undo_steps(page), 0);
        assert!(!saw(page, CRYSTAL_SECOND_AXIS_CHANGED));
    });
}
