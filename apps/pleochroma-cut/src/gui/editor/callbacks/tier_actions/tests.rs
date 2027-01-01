//! Unit tests for the pure helpers scattered across this module group.

mod concave_form;
mod facet_finish;

mod selection_after;
mod settling;
mod size_edits;
mod tier_buttons;

use super::{
    materials_symmetry::explicit_edits,
    new_design::install_new_design,
    solid_picking::{
        contain_pick_transform, letterbox_margin, logical_to_pick_pixels, pick_pixel_in_frame,
        setup_solid_facet_click_callback, setup_solid_facet_hover_callback,
    },
    tier_form::tier_form_error_field,
};
use crate::{
    EditorModel, MainWindow, ManipulateModel, SolidPreviewModel,
    gui::{
        editor::{loading::parse_new_design_form, state::EditorState},
        solid_preview::{
            diagram_wiring::{
                DiagramShown, setup_diagram_hover_and_click_callbacks, test_diagrams::shown,
            },
            facet_selection,
            preview_state::{NullSink, SolidPickState, SolidPreviewState},
        },
    },
};
use glam::DVec3;
use pleochroma_cut_core::PreformSpec;
use pleochroma_editor::printed_proportions::{
    parse_printed_proportions_field, parse_printed_proportions_form,
};
use pleochroma_editor::rough_planner::hand_off::PlannedStone;
use slint::ComponentHandle;
use std::sync::{Arc, Mutex};

/// A planned stone with only the width and preform parts set, for the explicit-apply tests.
fn planned_stone(width_mm: Option<f64>, preform: Option<&PreformSpec>) -> PlannedStone {
    PlannedStone {
        entry_id: 0,
        title: String::new(),
        preform: preform.cloned(),
        girdle_mm: width_mm.unwrap_or(0.0),
        orientation: None,
        axis_plan: None,
        result_number: 0,
        stone_number: 0,
    }
}

// --- the Solid view's handlers and the picked facet ---

/// Pick buffers with nothing in them: every position misses the stone.
fn empty_pick_state(hover_text: Arc<Vec<String>>) -> SolidPickState {
    SolidPickState {
        pick: Arc::default(),
        hover_text: Arc::new(Mutex::new(hover_text)),
        facet_owners: Arc::default(),
        geometry: Arc::default(),
    }
}

/// With the pointer off the stone, both views show the label of the facet picked on this
/// stone and nothing else.
#[test]
fn the_readout_beside_the_stone_names_only_a_facet_picked_on_this_stone() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = MainWindow::new().expect("the main window builds");
        let state = SolidPreviewState::new(Arc::new(NullSink));
        let labels: Arc<Vec<String>> = Arc::new((0..30).map(|i| format!("facet {i}")).collect());
        setup_solid_facet_hover_callback(&ui, &empty_pick_state(Arc::clone(&labels)));
        let diagram = shown((480, 240));
        let diagram_label = diagram.label(20);
        let diagram: DiagramShown = Arc::new(Mutex::new(Some(diagram)));
        setup_diagram_hover_and_click_callbacks(&ui, &diagram, &state);
        facet_selection::note_drawn_numbering(1);
        facet_selection::select_clicked_facet(&state, 20, Some(2));
        let model = ui.global::<SolidPreviewModel>();
        model.set_viewport_width(480.0);
        model.set_viewport_height(240.0);
        let hovered = || {
            model.invoke_facet_hover(10.0, 10.0);
            // Off the picture, so the Diagram's readout is the picked facet's.
            model.invoke_diagram_facet_hover(-1.0, -1.0);
            (
                model.get_hover_text().to_string(),
                model.get_diagram_hover_text().to_string(),
            )
        };
        assert!(!diagram_label.is_empty(), "the premise: facet 20 has a label");
        let picked = ("facet 20".to_string(), diagram_label);
        let empty = (String::new(), String::new());

        assert_eq!(hovered(), picked);
        facet_selection::note_drawn_numbering(2);
        assert_eq!(hovered(), empty);
        facet_selection::note_drawn_numbering(1);
        facet_selection::forget_document();
        assert_eq!(hovered(), empty);
    });
}

/// The Solid view's click asks the one decision, and does nothing without a preview state.
#[test]
fn a_click_in_the_solid_view_clears_or_does_nothing() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = MainWindow::new().expect("the main window builds");
        setup_solid_facet_click_callback(&ui, &empty_pick_state(Arc::default()));
        let editor = ui.global::<EditorModel>();
        let model = ui.global::<SolidPreviewModel>();
        editor.set_selected_tier_index(2);
        model.set_hover_text("old".into());
        let click = || {
            model.invoke_facet_click(10.0, 10.0);
            (
                editor.get_selected_tier_index(),
                model.get_hover_text().to_string(),
            )
        };
        let untouched = (2, "old".to_string());

        assert_eq!(click(), untouched, "no preview state, no frame");

        let state = SolidPreviewState::new(Arc::new(NullSink));
        let activity = crate::gui::editor::activity::ActivityRegistry::new(&ui);
        crate::gui::editor::auto_solve::init(
            &state,
            &Arc::default(),
            &Arc::default(),
            &activity,
        );
        let manipulate = ui.global::<ManipulateModel>();
        manipulate.set_provisional_active(true);
        assert_eq!(click(), untouched, "a slice waits");
        manipulate.set_provisional_active(false);
        facet_selection::note_drawn_held_over(true);
        assert_eq!(click(), untouched, "the frame is held over");
        facet_selection::note_drawn_held_over(false);
        assert_eq!(click(), (-1, String::new()));
        crate::gui::window_local::release_all();
    });
}

// --- parse_printed_proportions_form/_field  ---

#[test]
fn parse_printed_proportions_field_treats_blank_text_as_none() {
    assert_eq!(parse_printed_proportions_field("L/W", ""), Ok(None));
    assert_eq!(parse_printed_proportions_field("L/W", "   "), Ok(None));
}

#[test]
fn parse_printed_proportions_field_parses_a_positive_number() {
    assert_eq!(
        parse_printed_proportions_field("L/W", "1.05"),
        Ok(Some(1.05))
    );
}

#[test]
fn parse_printed_proportions_field_rejects_unparsable_text() {
    assert!(parse_printed_proportions_field("L/W", "abc").is_err());
}

#[test]
fn parse_printed_proportions_field_rejects_zero_and_negative() {
    assert!(parse_printed_proportions_field("L/W", "0").is_err());
    assert!(parse_printed_proportions_field("L/W", "-1.0").is_err());
}

#[test]
fn parse_printed_proportions_form_builds_every_field() {
    let props = parse_printed_proportions_form("1.30", "1.05", "0.61", "0.43", "0.60").unwrap();
    assert_eq!(props.vol_w3, Some(1.30));
    assert_eq!(props.lw, Some(1.05));
    assert_eq!(props.cw, Some(0.61));
    assert_eq!(props.pw, Some(0.43));
    assert_eq!(props.hw, Some(0.60));
}

#[test]
fn parse_printed_proportions_form_allows_every_field_blank() {
    let props = parse_printed_proportions_form("", "", "", "", "").unwrap();
    assert_eq!(props.vol_w3, None);
    assert_eq!(props.lw, None);
    assert_eq!(props.cw, None);
    assert_eq!(props.pw, None);
    assert_eq!(props.hw, None);
}

#[test]
fn parse_printed_proportions_form_names_the_failing_field() {
    let err =
        parse_printed_proportions_form("1.30", "not a number", "0.61", "0.43", "0.60").unwrap_err();
    assert!(err.contains("L/W"), "error should name the field: {err}");
}

// --- a pick after a resize uses the frame size ---

/// The viewport is 400x200 logical but the frame on screen was drawn at 200x100 (before the
/// resize), so it is shown contain-scaled by 2: the last shown pixel maps to the last frame
/// pixel, one past it maps to nothing, and the transform inverts the same placement.
#[test]
fn a_pick_after_a_resize_maps_through_the_old_frames_size() {
    let viewport = (400.0, 200.0);
    let frame = (200, 100);
    assert_eq!(
        pick_pixel_in_frame((0.0, 0.0), viewport, frame),
        Some((0, 0))
    );
    assert_eq!(
        pick_pixel_in_frame((399.9, 199.9), viewport, frame),
        Some((199, 99)),
        "the last shown pixel is the last frame pixel"
    );
    assert_eq!(pick_pixel_in_frame((400.0, 100.0), viewport, frame), None);
    assert_eq!(pick_pixel_in_frame((-0.1, 100.0), viewport, frame), None);

    // A wider viewport letterboxes the frame: bars at the sides are no pick.
    let wide = (600.0, 200.0);
    assert_eq!(pick_pixel_in_frame((99.0, 100.0), wide, frame), None);
    assert_eq!(pick_pixel_in_frame((100.0, 0.0), wide, frame), Some((0, 0)));
    assert_eq!(
        pick_pixel_in_frame((499.9, 199.9), wide, frame),
        Some((199, 99))
    );
    assert_eq!(pick_pixel_in_frame((500.0, 100.0), wide, frame), None);

    // At a scale factor of 2 the plain multiplication lands outside the old frame: the
    // mapping through the frame's size is another thing.
    let (x, y) = logical_to_pick_pixels((399.9, 199.9), 2.0, (0.0, 0.0));
    assert!((x - 799.8).abs() < 0.001 && (y - 399.8).abs() < 0.001);
    assert!(x >= 200.0 && y >= 100.0);

    // The scale/margin transform agrees with it.
    let (scale, margin) = contain_pick_transform(wide, frame).expect("a fit");
    assert!((scale - 0.5).abs() < 1e-6);
    assert!((margin.0 - 50.0).abs() < 1e-4 && margin.1.abs() < 1e-4);
    assert!(contain_pick_transform((0.0, 100.0), frame).is_none());
}

// --- letterbox_margin  ---

#[test]
fn letterbox_margin_is_zero_when_the_pick_buffer_fills_the_viewport() {
    assert_eq!(letterbox_margin((800, 600), (800, 600)), (0.0, 0.0));
}

#[test]
fn letterbox_margin_is_half_the_leftover_on_each_side() {
    // A 1920x1080 (16:9) render letterboxed into an 800x600 (4:3) viewport --
    // `contained_request_size` would fit the width and shrink the height.
    assert_eq!(letterbox_margin((800, 600), (800, 450)), (0.0, 75.0));
}

#[test]
fn letterbox_margin_never_goes_negative_if_the_pick_buffer_is_larger() {
    assert_eq!(letterbox_margin((800, 600), (900, 700)), (0.0, 0.0));
}

// --- tier_form_error_field  ---

#[test]
fn tier_form_error_field_classifies_every_documented_message_shape() {
    // The parser's errors carry their own field (`FormError::field`), so the text classifier
    // only handles the plain-text errors of a save and of an edit. A parser sentence is not
    // sorted by its wording.
    assert_eq!(tier_form_error_field("Angle '41x' is not a number."), "");
    assert_eq!(
        tier_form_error_field(
            "Another tier is already named 'P1' -- facet names must be unique so meet \
             constraints resolve to the right tier."
        ),
        "name"
    );
    for parser_sentence in [
        "Index '99' is off the gear. Indices run from 0 to 96 on this gear.",
        "\"Meet named\" needs at least one facet name.",
        "Scale reference 'x' is not a number.",
        "Unknown constraint kind 7.",
    ] {
        assert_eq!(
            tier_form_error_field(parser_sentence),
            "",
            "{parser_sentence}"
        );
    }
    assert_eq!(
        tier_form_error_field("No facet named 'C1' -- check the Meets field."),
        "constraint"
    );
}

#[test]
fn tier_form_error_field_is_empty_for_an_unrecognized_message() {
    assert_eq!(
        tier_form_error_field("Failed to remap this design's indices to the new gear."),
        ""
    );
}

// --- install_new_design ---

/// The worked example's New Design form: Cylinder 1.50/1.00/1.50, 96 teeth,
/// 8-fold, mirror on, no starting material.
pub(super) fn worked_example_spec() -> pleochroma_cut_core::FreshDesignSpec {
    let preform = PreformSpec::cylinder(96, 1.5, 1.0, 1.5);
    parse_new_design_form(96, preform, "8", true, 0).expect("the worked example's form parses")
}

/// Template 0 ("Empty") yields a zero-tier design, which still counts as a design.
#[test]
fn creating_from_the_empty_template_marks_the_design_as_present() {
    let mut st = EditorState::fresh();
    assert!(!st.has_design, "the startup placeholder is not a design");
    install_new_design(&mut st, worked_example_spec(), 0).expect("the spec is usable");
    assert!(st.has_design);
    assert_eq!(st.design.tiers.len(), 0, "no template tiers were seeded");
    assert!(st.is_dirty(), "a design the user created is unsaved");
    st.session.mark_saved();
    assert!(!st.is_dirty(), "saving makes it clean");
}

#[test]
fn creating_from_a_template_seeds_its_tiers_and_marks_the_design_as_present() {
    for template_index in
        1..=i32::try_from(pleochroma_cut_core::templates::TEMPLATES.len()).unwrap()
    {
        let mut st = EditorState::fresh();
        install_new_design(&mut st, worked_example_spec(), template_index)
            .expect("the spec is usable");
        assert!(st.has_design);
        assert!(
            !st.design.tiers.is_empty(),
            "template {template_index} seeded no tiers"
        );
    }
    // A stale index past the end is treated as Empty -- still a real design.
    let mut st = EditorState::fresh();
    install_new_design(&mut st, worked_example_spec(), 99).expect("the spec is usable");
    assert!(st.has_design);
    assert_eq!(st.design.tiers.len(), 0, "no template tiers were seeded");
}

/// A spec with no gear teeth is refused and the editor keeps its design, its undo history
/// and its generation.
#[test]
fn a_gearless_spec_is_refused_and_leaves_the_editor_state_as_it_was() {
    use pleochroma_cut_core::{Edit, FreshDesignError};

    let mut st = EditorState::fresh();
    st.apply(Edit::SetGirdleDiameterMm {
        girdle_diameter_mm: Some(6.5),
    })
    .expect("the width applies");
    let preform = st.design.preform.clone();
    let gear_teeth = st.design.meta.gear_teeth;
    let generation = st.session.current_generation();
    let has_design = st.has_design;
    let dirty = st.is_dirty();

    let mut spec = worked_example_spec();
    spec.gear_teeth = 0;
    for template_index in [0, 1, 99] {
        let error = install_new_design(&mut st, spec.clone(), template_index)
            .expect_err("a gearless spec cannot start a design");
        assert_eq!(error, FreshDesignError::NoGearTeeth);
        assert_eq!(st.design.preform, preform, "template {template_index}");
        assert_eq!(st.design.meta.gear_teeth, gear_teeth);
        assert_eq!(st.design.girdle_diameter_mm, Some(6.5));
        assert_eq!(st.session.current_generation(), generation);
        assert_eq!(st.has_design, has_design);
        assert_eq!(st.is_dirty(), dirty);
    }
    assert!(st.undo().expect("the width edit is still on the history").is_some());
    assert_eq!(st.design.girdle_diameter_mm, None);
}

/// The state constructor refuses a gearless spec itself, for every template index.
#[test]
fn fresh_from_template_refuses_a_gearless_spec() {
    use pleochroma_cut_core::FreshDesignError;

    let mut spec = worked_example_spec();
    spec.gear_teeth = 0;
    for template_index in [0, 1, 99] {
        let error = EditorState::fresh_from_template(spec.clone(), template_index)
            .err()
            .unwrap_or_else(|| panic!("template {template_index}: a gearless spec was accepted"));
        assert_eq!(error, FreshDesignError::NoGearTeeth);
    }
}

// --- a group delete and a completed orbit ---

/// Completing a tier's orbit and deleting the selected tiers are one undo step each.
#[test]
fn a_group_delete_and_a_completed_orbit_are_one_undo_step_each() {
    use pleochroma::geometry::meet_solver::MeetConstraint;
    use pleochroma_cut_core::{ConstraintTier, Edit};

    let mut st = EditorState::fresh();
    install_new_design(&mut st, worked_example_spec(), 0).expect("the spec is usable");
    for (name, indices) in [("A", vec![1.0, 5.0]), ("B", vec![0.0]), ("C", vec![0.0])] {
        let tier = ConstraintTier {
            angle_deg: -40.0,
            name: name.to_string(),
            indices,
            constraint: MeetConstraint::ScaleReference(0.6),
            imported_meet: None,
            original_notes: None,
            detached: Vec::new(),
        };
        let index = st.design.tiers.len();
        st.apply(Edit::AddTier { index, tier })
            .expect("the tier is added");
    }

    let steps = st.history().len_undo();
    assert!(st.complete_orbit(0).expect("completes").is_some());
    assert_eq!(st.history().len_undo(), steps + 1);
    assert!(st.design.tiers[0].indices.len() > 2);
    assert!(st.undo().expect("undoes").is_some());
    assert_eq!(st.design.tiers[0].indices, [1.0, 5.0]);

    st.multi_selected = std::collections::BTreeSet::from([1, 2]);
    let steps = st.history().len_undo();
    assert!(st.remove_multi_selected_with(false).expect("removes").is_some());
    assert_eq!(st.history().len_undo(), steps + 1);
    assert_eq!(st.design.tiers.len(), 1);
    assert!(st.undo().expect("undoes").is_some());
    let names: Vec<&str> = st.design.tiers.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["A", "B", "C"]);
}

// --- the Stone tab is the design: no silent unlink, one stone width ---

/// The Stone tab's width field and the Preform tab's Girdle Width field are one value:
/// both go through `parse_yield_form` into `Edit::SetGirdleDiameterMm`, so the same text gives
/// the same width (arithmetic included), and the design holds exactly that one number.
#[test]
fn the_stone_tab_and_the_preform_field_edit_the_same_design_width() {
    use pleochroma_cut_core::Edit;
    use pleochroma_editor::material::parse_yield_form;

    let mut state = EditorState::fresh();
    assert_eq!(state.design.girdle_diameter_mm, None);
    let current = state.design.material.clone();

    // The Stone tab sends the width alone; the Preform tab sends it with its specific gravity.
    let (from_stone, _) = parse_yield_form("6.5+0.25", "", &current).expect("parses");
    let (from_preform, _) = parse_yield_form("6.5+0.25", "3.52", &current).expect("parses");
    assert_eq!(from_stone, Some(6.75));
    assert_eq!(from_stone, from_preform);

    state
        .apply(Edit::SetGirdleDiameterMm {
            girdle_diameter_mm: from_stone,
        })
        .expect("the width applies");
    assert_eq!(state.design.girdle_diameter_mm, Some(6.75));
    assert!(state.undo().expect("undoes").is_some());
    assert_eq!(state.design.girdle_diameter_mm, None);

    assert!(
        parse_yield_form("0", "", &current).is_err(),
        "a zero width is refused"
    );
    assert!(parse_yield_form("abc", "", &current).is_err());
}

/// A design refresh pushes the design's values into the forms only for the groups that
/// changed since the last push. A material edit leaves the width group alone (so a width the
/// user is still typing is never overwritten), a width edit flags only the width, and a
/// refresh with nothing changed flags nothing.
#[test]
fn a_design_refresh_never_flags_a_group_the_edit_did_not_touch() {
    use pleochroma_cut_core::{Edit, MaterialSelection};
    use pleochroma_editor::scratch::ScratchGroup::{Girdle, Material, Preform};

    let mut state = EditorState::fresh();
    let first = state.record_scratch_push();
    assert!(
        first.changed(Material) && first.changed(Girdle),
        "the first push seeds every group"
    );

    state
        .apply(Edit::SetMaterial {
            material: Box::new(MaterialSelection {
                name: Some("Ruby".to_string()),
                ..MaterialSelection::default()
            }),
        })
        .expect("the material applies");
    let after_material = state.record_scratch_push();
    assert!(after_material.changed(Material));
    assert!(
        !after_material.changed(Girdle),
        "a pending width edit survives a material change"
    );

    state
        .apply(Edit::SetGirdleDiameterMm {
            girdle_diameter_mm: Some(7.0),
        })
        .expect("the width applies");
    let after_width = state.record_scratch_push();
    assert!(after_width.changed(Girdle));
    assert!(!after_width.changed(Material));

    let unchanged = state.record_scratch_push();
    assert!(unchanged.is_empty());
    assert!(!unchanged.changed(Preform));
}

/// The settle step's wired window with the two yield callbacks.
fn yield_window() -> crate::gui::editor::callbacks::test_window::TestWindow {
    let w = super::settle::tests::wired();
    super::viewport_material::setup_stone_tab_callbacks(
        &w.ui,
        &w.state,
        &w.render_ctx,
        &w.preview_state,
        &w.solid_last_solved,
    );
    super::design_forms::setup_commit_specific_gravity_callback(&w.ui, &w.state, &w.render_ctx);
    w
}

/// Every answer of the two yield callbacks, one undo step each.
#[test]
fn the_width_and_the_gravity_answer_with_their_sentence() {
    use pleochroma_cut_ui_units::on_ui_thread;
    use slint::SharedString;

    use crate::gui::editor::BUSY_EDIT_TEXT;

    on_ui_thread(|| {
        let w = yield_window();
        let editor = w.ui.global::<EditorModel>();
        let quiet = w.message();
        let width = |text: &str| editor.invoke_commit_stone_width(text.into()).to_string();
        let gravity = |text: &str| editor.invoke_commit_specific_gravity(text.into()).to_string();
        let design = || w.state.borrow().design.clone();
        let steps = || w.state.borrow().history().len_undo();
        let shown = |text: SharedString| text.to_string();

        assert_eq!(width("6.5+0.25"), "");
        assert_eq!(design().girdle_diameter_mm, Some(6.75));
        assert_eq!(steps(), 1);
        assert_eq!(shown(editor.get_design_girdle_diameter_text()), "6.7500");
        assert_eq!(width("6.5+0.25"), "");
        assert_eq!(steps(), 1);
        assert_eq!(width("-1"), "Girdle width must be a positive, finite number.");
        assert_eq!(width("abc"), "Girdle width 'abc' is not a number.");
        assert_eq!(width(""), "");
        assert_eq!(design().girdle_diameter_mm, None);
        assert_eq!(shown(editor.get_design_girdle_diameter_text()), "");
        assert_eq!(width("6,5"), "");
        assert_eq!(design().girdle_diameter_mm, Some(6.5));

        let before = steps();
        assert_eq!(gravity("3.5"), "");
        assert_eq!(design().material.specific_gravity_override, Some(3.5));
        assert_eq!(design().girdle_diameter_mm, Some(6.5));
        assert_eq!(shown(editor.get_design_specific_gravity_text()), "3.5000");
        assert_eq!(gravity("3.5"), "");
        assert_eq!(steps(), before + 1);
        assert_eq!(
            gravity("-1"),
            "Specific gravity override must be a positive, finite number."
        );
        assert_eq!(gravity(""), "");
        assert_eq!(design().material.specific_gravity_override, None);
        assert_eq!(shown(editor.get_design_specific_gravity_text()), "");

        let (kept, history) = (design(), steps());
        {
            let held = w.state.borrow_mut();
            assert_eq!(width("4"), BUSY_EDIT_TEXT);
            assert_eq!(gravity("4"), BUSY_EDIT_TEXT);
            drop(held);
        }
        editor.on_flush_pending_nudges(|| true);
        assert_eq!(width("4"), BUSY_EDIT_TEXT);
        assert_eq!(gravity("4"), BUSY_EDIT_TEXT);
        assert_eq!(design(), kept);
        assert_eq!(steps(), history);
        assert_eq!(w.message(), quiet);
    });
}

// --- explicit_edits: the one apply path of "use this material / width / preform" ---

/// A planned piece of rough as the Rough Planner hands it over: the box `|x|, |y|, |z| <= 1`.
fn planned_piece() -> PreformSpec {
    let planes = vec![
        (DVec3::X, 1.0),
        (DVec3::NEG_X, 1.0),
        (DVec3::Y, 1.0),
        (DVec3::NEG_Y, 1.0),
        (DVec3::Z, 1.0),
        (DVec3::NEG_Z, 1.0),
    ];
    PreformSpec::from_planes(planes, "Rough plan, layout 1, stone 1".to_owned())
        .expect("a closed box is a preform")
}

/// A design with a block preform and no girdle width, as a freshly loaded library design is.
fn state_with_a_block_preform() -> EditorState {
    use pleochroma_cut_core::Edit;

    let mut state = EditorState::fresh();
    state
        .apply(Edit::SetPreform {
            preform: PreformSpec::block(1.0, 1.0, 1.0),
        })
        .expect("the block applies");
    assert_eq!(state.design.girdle_diameter_mm, None);
    assert!(!state.design.preform.is_plane_set());
    state
}

#[test]
fn an_explicit_apply_lists_the_material_then_the_width_then_the_preform() {
    use pleochroma_cut_core::Edit;

    let mut state = state_with_a_block_preform();
    let piece = planned_piece();

    let edits = explicit_edits(
        &state.design,
        Some("Melon - Round color"),
        &planned_stone(Some(6.5), Some(&piece)),
    );
    assert_eq!(edits.len(), 3, "{edits:?}");
    assert!(matches!(edits[0], Edit::SetMaterial { .. }), "{edits:?}");
    assert_eq!(
        edits[1],
        Edit::SetGirdleDiameterMm {
            girdle_diameter_mm: Some(6.5)
        }
    );
    assert_eq!(
        edits[2],
        Edit::SetPreform {
            preform: piece.clone()
        }
    );

    // A design whose preform was shifted gets the shift put back: the planes place the piece.
    state
        .apply(Edit::SetPreformYOffset { y_offset: 0.25 })
        .expect("the offset applies");
    let material_before = state.design.material.clone();
    let preform_before = state.design.preform.clone();
    let _ = state.record_scratch_push();
    let shifted = explicit_edits(
        &state.design,
        Some("Melon - Round color"),
        &planned_stone(Some(6.5), Some(&piece)),
    );
    assert_eq!(shifted.len(), 4, "{shifted:?}");
    assert_eq!(shifted[3], Edit::SetPreformYOffset { y_offset: 0.0 });

    // The whole action is ONE undo step, and it reaches the Preform tab's form.
    state
        .apply(Edit::Batch(shifted))
        .expect("the batch applies");
    assert_eq!(
        state.design.material.name.as_deref(),
        Some("Melon - Round color")
    );
    assert_eq!(state.design.girdle_diameter_mm, Some(6.5));
    assert_eq!(state.design.preform, piece);
    assert_eq!(state.design.preform_y_offset, 0.0);
    assert!(
        state
            .record_scratch_push()
            .changed(pleochroma_editor::scratch::ScratchGroup::Preform)
    );
    assert!(state.undo().expect("undoes").is_some());
    assert_eq!(state.design.material, material_before);
    assert_eq!(state.design.girdle_diameter_mm, None);
    assert_eq!(state.design.preform, preform_before);
    assert_eq!(state.design.preform_y_offset, 0.25);
}

#[test]
fn an_explicit_apply_the_design_already_has_makes_no_edit() {
    use pleochroma_cut_core::Edit;

    let mut state = state_with_a_block_preform();
    let piece = planned_piece();
    let first = explicit_edits(
        &state.design,
        Some("Melon - Round color"),
        &planned_stone(Some(6.5), Some(&piece)),
    );
    state.apply(Edit::Batch(first)).expect("the batch applies");
    assert!(
        explicit_edits(
            &state.design,
            Some("Melon - Round color"),
            &planned_stone(Some(6.5), Some(&piece))
        )
        .is_empty(),
        "the second apply finds everything in place"
    );

    // What is not asked for is not touched.
    assert!(
        explicit_edits(&state.design, None, &planned_stone(None, None)).is_empty(),
        "no request asks for no edits"
    );
    // A width that is no width asks nothing.
    for width in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        assert!(
            explicit_edits(&state.design, None, &planned_stone(Some(width), None)).is_empty(),
            "{width}"
        );
    }
    // Another width is the one edit.
    assert_eq!(
        explicit_edits(&state.design, None, &planned_stone(Some(7.0), None)),
        vec![Edit::SetGirdleDiameterMm {
            girdle_diameter_mm: Some(7.0)
        }]
    );
}
