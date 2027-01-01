//! What the window is given to show: the growth chart and list rows, the swatches, the form in
//! its order and the hex text of the picker.

use super::*;
use crate::{
    RoughPlanModel,
    gui::optics::physics_state::{ChartColumn, ChartLevel, CheckReasonView, FoundView},
};

fn chart_column(element: &str, caption: &str, estimated: bool) -> ChartColumn {
    ChartColumn {
        element: element.into(),
        caption: caption.into(),
        estimated,
    }
}

fn chart_level(column: usize, ev: f64, label: &str, estimated: bool) -> ChartLevel {
    ChartLevel {
        column,
        ev,
        label: label.into(),
        estimated,
    }
}

fn two_element_chart() -> GrowthView {
    GrowthView {
        columns: vec![
            chart_column("Cr", "50 ppma", false),
            chart_column("Ni", "3 ppma", true),
        ],
        levels: vec![
            chart_level(0, 4.5, "Cr4+/Cr3+", false),
            chart_level(1, 2.25, "Ni3+/Ni2+", true),
        ],
        reasons: vec![CheckReasonView {
            text: "Cracks above 1200 ppma".into(),
            source: "S1".into(),
            verdict: 2,
        }],
        ..GrowthView::default()
    }
}

#[test]
fn a_chart_level_keeps_its_column_energy_and_words() {
    let chart = two_element_chart();
    let column = |element: &str, caption: &str, estimated| PhysicsFermiColumn {
        element: element.into(),
        caption: caption.into(),
        estimated,
    };
    assert_eq!(
        column_rows(&chart),
        [
            column("Cr", "50 ppma", false),
            column("Ni", "3 ppma", true)
        ]
    );
    let level = |column, ev, label: &str, estimated| PhysicsFermiLevel {
        column,
        ev,
        label: label.into(),
        estimated,
    };
    assert_eq!(
        level_rows(&chart),
        [
            level(0, 4.5, "Cr4+/Cr3+", false),
            level(1, 2.25, "Ni3+/Ni2+", true)
        ]
    );
    assert_eq!(
        reason_rows(&chart),
        [PhysicsCheckReason {
            text: "Cracks above 1200 ppma".into(),
            source: "S1".into(),
            verdict: 2,
        }]
    );

    let empty = GrowthView::default();
    assert_eq!(column_rows(&empty), [] as [PhysicsFermiColumn; 0]);
    assert_eq!(level_rows(&empty), [] as [PhysicsFermiLevel; 0]);
    assert_eq!(reason_rows(&empty), [] as [PhysicsCheckReason; 0]);
}

#[test]
fn the_growth_chart_keeps_its_rows_while_an_amount_moves() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let model = ui.global::<PhysicscolorModel>();

        let mut chart = two_element_chart();
        push_chart(&model, &chart);
        let columns = model.get_fermi_columns();
        let levels = model.get_fermi_levels();
        let reasons = model.get_check_reasons();
        let same_chart_lists = || {
            assert_eq!(model.get_fermi_columns(), columns);
            assert_eq!(model.get_fermi_levels(), levels);
            assert_eq!(model.get_check_reasons(), reasons);
        };

        chart.levels[0].ev = 4.6;
        push_chart(&model, &chart);
        same_chart_lists();
        assert_eq!(levels.row_data(0).map(|row| row.ev), Some(4.6));

        chart.columns.insert(0, chart_column("Fe", "9 ppma", false));
        chart.levels[0].column = 1;
        chart.levels[1].column = 2;
        push_chart(&model, &chart);
        same_chart_lists();
        assert_eq!(columns.row_count(), 3);
        assert_eq!(columns.row_data(0).map(|row| row.element), Some("Fe".into()));
        let moved: Vec<i32> = levels.iter().map(|row| row.column).collect();
        assert_eq!(moved, [1, 2]);

        push_chart(&model, &GrowthView::default());
        same_chart_lists();
        assert_eq!(
            (
                columns.row_count(),
                levels.row_count(),
                reasons.row_count()
            ),
            (0, 0, 0)
        );

        let cat = ChromophoreCatalogue::global();
        let mut state = PhysicsState::open("", [0.0; 3], "Ruby", 0.0, cat, 0);
        state.set_mode(true, None, cat);
        assert!(state.select_host("corundum", cat));
        assert!(state.add_item("Cr", cat));
        push_lists(&model, &state.view(cat));
        let rows = model.get_rows();
        let options = model.get_add_options();
        let treatments = model.get_treatments();
        let found = model.get_found();
        let chromium = || {
            rows.iter()
                .find(|row| row.id == "Cr")
                .map(|row| row.amount_text)
                .expect("the Cr row")
        };
        let before = chromium();

        state.set_amount_pos("Cr", 0.9, cat);
        push_lists(&model, &state.view(cat));
        assert_eq!(model.get_rows(), rows);
        assert_eq!(model.get_add_options(), options);
        assert_eq!(model.get_treatments(), treatments);
        assert_eq!(model.get_found(), found);
        assert_ne!(chromium(), before);
    });
}

#[test]
fn two_found_recipes_with_one_label_both_show() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let model = ui.global::<PhysicscolorModel>();
        let recipe = |delta_text: &str| FoundView {
            label: "Cr (Chromium)".into(),
            delta_text: delta_text.into(),
            current: false,
        };
        let view = |second: &str| PhysicsView {
            found: vec![recipe("dE 1.0"), recipe(second)],
            ..PhysicsView::default()
        };
        let deltas = || -> Vec<SharedString> {
            model.get_found().iter().map(|row| row.delta_text).collect()
        };

        push_lists(&model, &view("dE 2.0"));
        assert_eq!(deltas(), ["dE 1.0", "dE 2.0"]);
        push_lists(&model, &view("dE 3.0"));
        assert_eq!(deltas(), ["dE 1.0", "dE 3.0"]);
    });
}

/// The swatches start white, the color a recipe without swatches is shown with; the glows
/// start black and the Rough Planner's hover card gray.
#[test]
fn the_swatches_start_as_the_color_rust_pushes_for_none() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let model = ui.global::<PhysicscolorModel>();
        let white = slint::Color::from_rgb_u8(255, 255, 255);
        let swatches = [
            model.get_d65_unpol(),
            model.get_d65_o(),
            model.get_d65_e(),
            model.get_d65_beta(),
            model.get_a_unpol(),
            model.get_a_o(),
            model.get_a_e(),
            model.get_a_beta(),
            model.get_stone_d65(),
            model.get_stone_a(),
            model.get_target_color(),
        ];
        assert_eq!(swatches, [white; 11]);
        let black = slint::Color::from_rgb_u8(0, 0, 0);
        assert_eq!([model.get_glow365(), model.get_glow395()], [black; 2]);
        assert_eq!(
            ui.global::<RoughPlanModel>().get_hover_tip_color(),
            slint::Color::from_rgb_u8(0x88, 0x88, 0x88)
        );
    });
}

#[test]
fn the_setup_pushes_the_range_once() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let ctx = Arc::new(Mutex::new(RenderContext::default()));
        let _state = setup_physics_callbacks(&ui, &ctx, &DraftSession::default());
        let model = ui.global::<PhysicscolorModel>();
        assert_eq!(
            (model.get_path_min_mm(), model.get_path_max_mm()),
            PATH_RANGE_MM
        );
        assert_eq!(model.get_path_range_hint(), path_range_hint());
    });
}

#[test]
fn the_window_reads_and_writes_the_form_in_its_order() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let model = ui.global::<PhysicscolorModel>();
        let values = vec![1.0_f32, 2.0, 3.0, 4.0, 5.0];
        let choices: Vec<i32> = (0..9).collect();
        let texts: Vec<SharedString> = (0..30)
            .map(|n| SharedString::from(format!("c{n}")))
            .collect();
        model.set_draft_values(ModelRc::new(VecModel::from(values.clone())));
        model.set_draft_choices(ModelRc::new(VecModel::from(choices.clone())));
        model.set_draft_coefficients(ModelRc::new(VecModel::from(texts.clone())));
        let dispersion_left_at = vec![1.77, 0.018];
        let axes_left_at = vec![1.77, 0.018, -0.008, 0.0, 0.0];
        model.set_draft_dispersion_left_at(ModelRc::new(VecModel::from(dispersion_left_at.clone())));
        model.set_draft_axes_left_at(ModelRc::new(VecModel::from(axes_left_at.clone())));

        let form = read_draft_optics(&ui).expect("the form's shape");
        push_restored_optics(&ui, form);
        assert_eq!(
            model.get_restored_values().iter().collect::<Vec<_>>(),
            values
        );
        assert_eq!(
            model.get_restored_choices().iter().collect::<Vec<_>>(),
            choices
        );
        assert_eq!(
            model.get_restored_coefficients().iter().collect::<Vec<_>>(),
            texts
        );
        assert_eq!(
            model.get_restored_dispersion_left_at().iter().collect::<Vec<_>>(),
            dispersion_left_at
        );
        assert_eq!(
            model.get_restored_axes_left_at().iter().collect::<Vec<_>>(),
            axes_left_at
        );
        assert_eq!(model.get_restore_serial(), 1);

        let short: Vec<i32> = (0..8).collect();
        model.set_draft_choices(ModelRc::new(VecModel::from(short)));
        assert!(read_draft_optics(&ui).is_none());
    });
}

#[test]
fn recipe_callbacks_restore_the_coefficient_comparisons() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let ctx = Arc::new(Mutex::new(RenderContext::default()));
        let state = setup_physics_callbacks(&ui, &ctx, &DraftSession::default());
        let catalogue = ChromophoreCatalogue::global();
        let host_index = |id| {
            let index = catalogue.hosts.iter().position(|host| host.id == id).unwrap();
            i32::try_from(index).expect("a host list index")
        };
        {
            let mut state = lock(&state);
            let _ = state.set_mode(true, None, catalogue);
            state.select_host("corundum", catalogue);
        }

        let model = ui.global::<PhysicscolorModel>();
        let values = vec![1.77, 0.018, -0.008, 4.0, 0.0];
        let main = vec![1.77, 0.018];
        let rays = vec![1.77, 0.018, -0.008, 0.0, 0.0];
        model.set_draft_values(ModelRc::new(VecModel::from(values)));
        model.set_draft_choices(ModelRc::new(VecModel::from(vec![0; 9])));
        model.set_draft_coefficients(ModelRc::new(VecModel::from(vec![
            SharedString::from("1.77");
            30
        ])));
        model.set_draft_dispersion_left_at(ModelRc::new(VecModel::from(main.clone())));
        model.set_draft_axes_left_at(ModelRc::new(VecModel::from(rays.clone())));
        model.invoke_host_selected(host_index("garnet_pyralspite"));

        model.set_draft_dispersion_left_at(ModelRc::default());
        model.set_draft_axes_left_at(ModelRc::default());
        model.invoke_undo();
        assert_eq!(lock(&state).recipe().unwrap().host, "corundum");
        assert_eq!(
            model.get_restored_dispersion_left_at().iter().collect::<Vec<_>>(),
            main
        );
        assert_eq!(
            model.get_restored_axes_left_at().iter().collect::<Vec<_>>(),
            rays
        );

        model.set_draft_dispersion_left_at(model.get_restored_dispersion_left_at());
        model.set_draft_axes_left_at(model.get_restored_axes_left_at());
        model.invoke_redo();
        assert_eq!(lock(&state).recipe().unwrap().host, "garnet_pyralspite");
        assert_eq!(model.get_restored_dispersion_left_at().row_count(), 0);
        assert_eq!(model.get_restored_axes_left_at().row_count(), 0);
    });
}

#[test]
fn hex_formats_and_parses() {
    assert_eq!(
        format_hex(slint::Color::from_rgb_u8(255, 0, 128)),
        "#ff0080"
    );
    assert_eq!(parse_hex("#ff0080"), Some([255, 0, 128]));
    assert_eq!(parse_hex("FF0080"), Some([255, 0, 128]));
    assert_eq!(parse_hex(" #f08 "), Some([255, 0, 136]));
    assert_eq!(parse_hex("#ff00"), None);
    assert_eq!(parse_hex("#gg0000"), None);
    assert_eq!(parse_hex(""), None);
}

/// The picker tells valid, incomplete and invalid hex text apart; Apply and Enter are
/// gated on `Valid` (the picker reads `PhysicscolorModel.hex_state`), so invalid text can never
/// submit the previous color. `Valid` agrees with `parse_hex` for every probe.
#[test]
fn hex_drafts_are_classified_valid_incomplete_or_invalid() {
    for (text, expected) in [
        ("#ff0080", HexDraft::Valid),
        ("FF0080", HexDraft::Valid),
        (" #f08 ", HexDraft::Valid),
        ("", HexDraft::Incomplete),
        ("#", HexDraft::Incomplete),
        ("#ff", HexDraft::Incomplete),
        ("#ff00", HexDraft::Incomplete),
        ("#ff008", HexDraft::Incomplete),
        ("#gg0000", HexDraft::Invalid),
        ("#ff00800", HexDraft::Invalid),
        ("red", HexDraft::Invalid),
        ("##", HexDraft::Invalid),
        ("##fff", HexDraft::Invalid),
        ("##ff0080", HexDraft::Invalid),
        ("+f+f+f", HexDraft::Invalid),
        ("#\u{e9}\u{e9}\u{e9}", HexDraft::Invalid),
    ] {
        assert_eq!(hex_draft(text), expected, "{text:?}");
        assert_eq!(
            hex_draft(text) == HexDraft::Valid,
            parse_hex(text).is_some(),
            "{text:?} agrees with parse_hex"
        );
    }
    assert_eq!(HexDraft::Valid.code(), 0);
    assert_eq!(HexDraft::Incomplete.code(), 1);
    assert_eq!(HexDraft::Invalid.code(), 2);
}
