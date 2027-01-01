use super::*;
use crate::gui::optics::dialog_color::DialogColor;
use pleochroma::optics::materials::{AbsorptionUnit, GemMaterial, OpticalCharacter};
use pleochroma_cut_ui_units::{Calls, on_ui_thread};
use std::cell::Cell;

use super::super::{
    dialog_rows::{dialog_rank, dialog_rows},
    tests::{YELLOW, fake_solve, sapphire},
};
use super::hosting::show_held;

/// A solve is stored only for the rows it was made for; one that
/// arrives for other rows (an edit landed meanwhile) changes nothing and is refused.
#[test]
fn a_solve_is_bound_to_the_rows_it_was_made_for() {
    let first = [[50.0, 20.0, 80.0], [60.0, 10.0, 200.0]];
    let mut state = AxisState::closed();
    state.lch = first.to_vec();
    state.solves = vec![None; 2];
    let solved: Vec<LchSolve> = first.iter().copied().map(fake_solve).collect();

    // The second row was edited after the solve started.
    let mut edited = first;
    edited[1][0] = 70.0;
    state.lch = edited.to_vec();
    assert!(!super::super::accept_solves(
        &mut state,
        &first,
        solved.clone()
    ));
    assert!(
        state.solves.iter().all(Option::is_none),
        "nothing was stored"
    );

    // The rows it was made for take it; a wrong row count never does.
    state.lch = first.to_vec();
    assert!(!super::super::accept_solves(
        &mut state,
        &first,
        solved[..1].to_vec()
    ));
    assert!(super::super::accept_solves(&mut state, &first, solved));
    assert!(state.solves.iter().all(Option::is_some));
}

/// Typing a new color into the active row drops that row's finished solve at once, so
/// Apply cannot store the old color under the new target.
#[test]
fn an_edit_drops_the_finished_solve_of_the_active_row() {
    let mut state = AxisState::closed();
    state.lch = vec![[50.0, 20.0, 80.0], [60.0, 10.0, 200.0]];
    state.solves = state
        .lch
        .iter()
        .copied()
        .map(fake_solve)
        .map(Some)
        .collect();
    state.active = 1;
    super::super::invalidate_active_solve(&mut state);
    assert!(state.solves[0].is_some(), "the other row keeps its solve");
    assert!(state.solves[1].is_none());
}

/// Rows opened for one material do not belong to a design that names another, even when
/// both have the same rank (and so the same row count).
#[test]
fn rows_belong_to_the_material_they_were_opened_for() {
    let ruby = MaterialSelection {
        name: Some("Ruby".to_owned()),
        ..MaterialSelection::none()
    };
    assert!(rows_belong_to(Some("Ruby"), &ruby));
    assert!(!rows_belong_to(Some("Sapphire"), &ruby));
    assert!(!rows_belong_to(None, &ruby));
}

/// A stone with one clear direction keeps its per-ray rows (the clear ray carries the
/// explicit clear row, zero absorption) instead of falling back to a face-up triple.
#[test]
fn a_mixed_clear_and_colored_stone_keeps_its_per_ray_rows() {
    let colored = fake_solve([50.0, 20.0, 80.0]);
    let mut clear = fake_solve([95.0, 0.0, 0.0]);
    clear.bands = Vec::new();
    let held = dialog_rows(TensorRank::Uniaxial, &[colored, clear], 10.5).expect("rows");
    let rays = held.rays.expect("the per-ray rows are kept");
    assert!(!rays.o.is_empty() && !rays.e.is_empty());
    assert_eq!(
        rays.e,
        vec![pleochroma::optics::absorption::CLEAR_RAY_ROW],
        "the clear ray is the explicit zero-absorption row"
    );
}

/// The rows an untouched "Convert" holds: the seed, solved as it stands.
fn converted(material: &MaterialSelection, host: &GemMaterial) -> Option<MaterialSelection> {
    let seed = lch_color::seed_axis_lch(material, host, 7.0);
    let solves: Vec<LchSolve> = seed.iter().copied().map(fake_solve).collect();
    applied_selection(
        material,
        &AppliedRows {
            host_known: true,
            rank: host_rank(host),
            stone_width_mm: 7.0,
            lch: &seed,
            solves: &solves,
            opened: Some(&seed),
        },
    )
}

/// "Convert" on a legacy single color (a preset triple, or band rows) of a pleochroic host
/// stores a per-axis Custom Color even when the editor was not touched, and keeps it
/// pleochroic. The legacy fields and the pattern are cleared.
#[test]
fn an_untouched_convert_stores_a_per_axis_custom_color() {
    let host = GemMaterial::sapphire();
    let banded =
        sapphire().with_body_color_bands(Some(YELLOW), Some(vec![[460.0, 3000.0, 0.25]]), None);
    for legacy in [sapphire().with_body_color(Some(YELLOW)), banded] {
        let stored = converted(&legacy, &host).expect("Convert is an edit");
        let choice = stored.color_variant_override.expect("a Custom Color");
        assert_eq!(
            choice.key,
            pleochroma_cut_core::material::CUSTOM_VARIANT_KEY
        );
        assert!(choice.absorption.is_pleochroic);
        assert_eq!(choice.unit, AbsorptionUnit::PerMm);
        assert!(
            (choice.reference_path_mm - 7.0).abs() < 1e-6,
            "a stone width"
        );
        assert_eq!(stored.body_color_override, None);
        assert_eq!(stored.body_color_bands_override, None);
    }
}

/// An untouched open on a stored Custom Color (a variant) is not an edit, and neither is one
/// on the band rows of a one-color host.
#[test]
fn an_untouched_open_on_a_stored_color_stores_nothing() {
    let host = GemMaterial::sapphire();
    let legacy = sapphire().with_body_color(Some(YELLOW));
    let stored = converted(&legacy, &host).expect("Convert is an edit");
    assert_eq!(converted(&stored, &host), None, "the Custom Color stays");
    let diamond = GemMaterial::diamond();
    let banded = MaterialSelection {
        name: Some("Diamond".to_owned()),
        ..MaterialSelection::none()
    }
    .with_body_color_bands(Some(YELLOW), Some(vec![[460.0, 3000.0, 0.25]]), None);
    assert_eq!(converted(&banded, &diamond), None);
}

/// The editor opens on the host's own color, not black. The seed of a plain Sapphire is its
/// two rays at the face-up path, and an untouched "Apply Color" on a plain design stores
/// those colors.
#[test]
fn the_seed_of_a_plain_built_in_is_not_black() {
    let host = GemMaterial::sapphire();
    let size = StoneSize::of_girdle(Some(7.0));
    let seed = lch_color::seed_axis_lch(&sapphire(), &host, size.width_mm);
    assert_eq!(seed.len(), 2);
    assert!(seed.iter().all(|row| row[0] > 20.0), "{seed:?}");
}

#[test]
fn the_design_and_the_view_have_rows_and_the_dialog_only_for_an_anisotropic_material() {
    use pleochroma_editor::material_editor::form::optical_character_to_index;
    let closed: SharedAxes = Arc::new(Mutex::new(AxisState::closed()));
    let open: SharedAxes = Arc::new(Mutex::new(AxisState::closed()));
    lock_axes(&open).lch = vec![[50.0, 30.0, 265.0]; 2];
    for (target, without_rows, with_rows) in [
        (0, true, true),
        (TARGET_VIEW, true, true),
        (TARGET_DIALOG, false, true),
        (3, true, true),
    ] {
        assert_eq!(rows_active(target, &closed), without_rows, "{target}");
        assert_eq!(rows_active(target, &open), with_rows, "{target}");
    }
    let rows = [
        OpticalCharacter::Isotropic,
        OpticalCharacter::UniaxialPositive,
        OpticalCharacter::UniaxialNegative,
        OpticalCharacter::BiaxialPositive,
        OpticalCharacter::BiaxialNegative,
    ]
    .map(|character| {
        lch_color::axis_rows(dialog_rank(optical_character_to_index(character))).len()
    });
    assert_eq!(rows, [1, 2, 2, 3, 3]);
}

/// The state of a uniaxial editor with both rows solved and the second one chosen.
fn solved_axes() -> AxisState {
    let lch = vec![[50.0, 20.0, 80.0], [30.0, 20.0, 80.0]];
    AxisState {
        host_known: true,
        rank: TensorRank::Uniaxial,
        solves: lch.iter().copied().map(fake_solve).map(Some).collect(),
        lch,
        active: 1,
        ..AxisState::closed()
    }
}

#[test]
fn a_held_editor_shows_everything_it_held() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let model = ui.global::<BodyColorEditorModel>();
        model.set_tone(70.0);
        model.set_target(TARGET_DIALOG);
        let axes: SharedAxes = Arc::new(Mutex::new(AxisState::closed()));
        let held = HeldEditor {
            axes: solved_axes(),
            target: 0,
            sliders: [30.0, 20.0, 80.0],
        };
        show_held(&ui, &axes, &held);
        assert_eq!(
            [model.get_tone(), model.get_chroma(), model.get_hue()].map(f32::to_bits),
            [30.0_f32, 20.0, 80.0].map(f32::to_bits)
        );
        assert_eq!(model.get_target(), 0);
        assert_eq!(model.get_axis_active(), 1);
        let labels = model.get_axis_labels();
        assert_eq!(
            slint::Model::iter(&labels)
                .map(|label| label.to_string())
                .collect::<Vec<_>>(),
            ["Along the Axis", "Across the Axis"]
        );
        assert_eq!(slint::Model::row_count(&model.get_axis_swatches()), 2);
        assert!(model.get_has_solution());
        assert!(model.get_can_save_variant());
        assert_eq!(lock_axes(&axes).lch, held.axes.lch);

        let held = HeldEditor {
            axes: AxisState::closed(),
            target: TARGET_DIALOG,
            sliders: [60.0, 10.0, 120.0],
        };
        show_held(&ui, &axes, &held);
        assert_eq!(slint::Model::row_count(&model.get_axis_labels()), 0);
        assert_eq!(model.get_tone().to_bits(), 60.0_f32.to_bits());
        assert!(!model.get_can_save_variant());
    });
}

/// The screen color the sliders' values stand for.
fn screen(lch: [f64; 3]) -> slint::Color {
    let [r, g, b] = pleochroma_editor::color_pattern::colors::lch_to_rgb(lch);
    slint::Color::from_rgb_u8(r, g, b)
}

#[test]
fn the_sliders_and_the_picker_color_move_together() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let model = ui.global::<BodyColorEditorModel>();
        let sliders_read = || {
            [model.get_tone(), model.get_chroma(), model.get_hue()].map(f32::to_bits)
        };

        push_sliders(&model, [45.0, 40.0, 265.0]);
        assert_eq!(sliders_read(), [45.0_f32, 40.0, 265.0].map(f32::to_bits));
        assert_eq!(model.get_edited_color(), screen([45.0, 40.0, 265.0]));

        push_edited_color(&model, [60.0, 20.0, 140.0]);
        assert_eq!(sliders_read(), [45.0_f32, 40.0, 265.0].map(f32::to_bits));
        assert_eq!(model.get_edited_color(), screen([60.0, 20.0, 140.0]));

        let mut state = AxisState::closed();
        state.lch = vec![[45.0, 40.0, 265.0], [60.0, 40.0, 140.0]];
        let axes: SharedAxes = Arc::new(Mutex::new(state));
        register_axis_selected(&ui, &axes);
        for row in [1, 2, -1] {
            model.invoke_axis_selected(row);
            assert_eq!(model.get_axis_active(), 1, "{row}");
            assert_eq!(sliders_read(), [60.0_f32, 40.0, 140.0].map(f32::to_bits));
            assert_eq!(model.get_edited_color(), screen([60.0, 40.0, 140.0]));
        }
    });
}

#[test]
fn a_press_before_the_match_is_no_success() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let drafts = DraftSession::default();
        let picked = Calls::<()>::default();
        let sink = picked.sink();
        ui.global::<PhysicscolorModel>()
            .on_fixed_color_picked(move |_, _, _| sink(()));

        let mut state = solved_axes();
        state.path_mm = 10.5;
        state.solves[1] = None;
        let axes: SharedAxes = Arc::new(Mutex::new(state));
        assert!(!apply_dialog_rows(&ui, &drafts, &axes));
        assert_eq!(drafts.color(), DialogColor::default());
        assert_eq!(picked.take().len(), 0);

        let mut other = fake_solve([30.0, 20.0, 80.0]);
        other.bands = vec![[620.0, 1500.0, 0.3]];
        lock_axes(&axes).solves[1] = Some(other);
        assert!(apply_dialog_rows(&ui, &drafts, &axes));
        assert!(drafts.color().rays.is_some());
        assert_eq!(picked.take().len(), 1);

        let last: LastSolve = Arc::default();
        assert!(!apply_single(&ui, &drafts, &last));
        assert_eq!(picked.take().len(), 0);
        *last.lock().unwrap_or_else(PoisonError::into_inner) =
            Some(fake_solve([50.0, 20.0, 80.0]));
        assert!(apply_single(&ui, &drafts, &last));
        assert!(drafts.color().bands.is_some());
        assert_eq!(picked.take().len(), 1);
    });
}

/// The ports of an editor over a plain Sapphire design whose matches never run: both starters
/// only count in `started`.
fn open_ports(started: &Rc<Cell<usize>>) -> Rc<LchOpenPorts> {
    let mut state = EditorState::fresh();
    state.design.material = sapphire();
    let (single, rows) = (Rc::clone(started), Rc::clone(started));
    Rc::new(LchOpenPorts {
        state: Rc::new(RefCell::new(state)),
        render_ctx: Arc::new(Mutex::new(RenderContext::default())),
        start: Rc::new(move |_: &MainWindow, _: [f64; 3]| single.set(single.get() + 1)),
        start_axes: Rc::new(move |_: &MainWindow| rows.set(rows.get() + 1)),
        last: Arc::default(),
        size_of: Rc::new(|_: i32| StoneSize::of_girdle(None)),
        axes: Arc::new(Mutex::new(AxisState::closed())),
        drafts: DraftSession::default(),
        opening: Question::default(),
        naming: Question::default(),
        hosts: RefCell::default(),
        matching: Question::default(),
        worker: Rc::new(matching::worker(|_, _| None, Arc::new(|_, _| ()))),
    })
}

#[test]
fn a_second_host_takes_the_editor_and_gives_it_back() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let model = ui.global::<BodyColorEditorModel>();
        let labels = || slint::Model::row_count(&model.get_axis_labels());
        let picked = Calls::<()>::default();
        let sink = picked.sink();
        ui.global::<PhysicscolorModel>()
            .on_fixed_color_picked(move |_, _, _| sink(()));
        let started = Rc::new(Cell::new(0));
        let ports = open_ports(&started);

        open_editor(&ui, &ports, ColorEditorHost::StoneTab);
        assert_eq!(model.get_open_host(), ColorEditorHost::StoneTab);
        assert_eq!((model.get_target(), labels(), started.get()), (0, 2, 1));
        model.set_tone(30.0);
        lock_axes(&ports.axes).lch[0][0] = 30.0;
        let save = ports.opening.ask();

        model.set_dialog_character_idx(0);
        open_editor(&ui, &ports, ColorEditorHost::MaterialDialog);
        model.set_tone(70.0);
        model.set_naming(true);
        model.set_busy(true);
        assert_eq!(model.get_open_host(), ColorEditorHost::MaterialDialog);
        assert_eq!(
            (model.get_target(), labels(), started.get()),
            (TARGET_DIALOG, 0, 2)
        );
        assert!(!save.still_wanted());

        let edits = Rc::new(Cell::new(0));
        let counted = Rc::clone(&edits);
        let edit: MaterialEdit = Rc::new(move |_| {
            counted.set(counted.get() + 1);
            Ok(())
        });
        let port = Rc::new(DesignColorPort {
            current: Box::new(|| None),
            apply: Box::new(|_| Ok(())),
            saved_variants: Box::new(|_| Vec::new()),
        });
        let last: LastSolve = Arc::new(Mutex::new(Some(fake_solve([50.0, 20.0, 80.0]))));
        register_lch_apply(
            &ui,
            LchApplyPorts {
                open: Rc::clone(&ports),
                edit,
                port,
            },
            last,
        );
        model.invoke_apply_requested(ColorEditorHost::StoneTab);
        assert_eq!((picked.take().len(), edits.get()), (0, 0));
        assert_eq!(model.get_open_host(), ColorEditorHost::MaterialDialog);
        assert_eq!(ports.state.borrow().design.material, sapphire());

        close_editor(&ui, &ports, ColorEditorHost::Picture);
        assert_eq!(model.get_open_host(), ColorEditorHost::MaterialDialog);
        assert_eq!(started.get(), 2);

        close_editor(&ui, &ports, ColorEditorHost::MaterialDialog);
        assert_eq!(model.get_open_host(), ColorEditorHost::StoneTab);
        assert_eq!((model.get_target(), labels(), started.get()), (0, 2, 3));
        assert_eq!(model.get_tone().to_bits(), 30.0_f32.to_bits());
        assert!(!model.get_naming() && !model.get_busy());

        close_editor(&ui, &ports, ColorEditorHost::StoneTab);
        assert_eq!(model.get_open_host(), ColorEditorHost::None);
        assert_eq!((labels(), started.get()), (0, 3));
        assert!(!model.get_can_save_variant());
    });
}
