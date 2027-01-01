use super::super::test_designs::design_with_named_tiers;
use super::{
    gem_card::{GemChips, material_with_origin, gem_chips},
    *,
};
use glam::DVec3;
use pleochroma::optics::{
    absorption::{AbsorptionBand, AbsorptionTensor},
    materials::{AbsorptionUnit, body_color::BODY_COLOR_PRESETS},
    zoning::{Zone, ZoneAbsorption, ZoneShape, ZonedAbsorption},
};
use pleochroma_cut_core::{
    Edit, SurfaceFinish, SurfaceGrade, TierSurface, material::VariantChoice,
};
use pleochroma_cut_core::rough_plan::zoned_plan::make_relative;
use pleochroma_editor::color_pattern::records::install_decoded_zoning;
use pleochroma_editor::material::design_material_index_from_name;
use pleochroma_editor::material_reference::GemFacts;
use std::{cell::Cell, rc::Rc};

mod facts;
mod link;
mod topaz;

/// A 3 mm sapphire with a custom body color.
fn custom_colored_sapphire() -> Design {
    let mut design = EditorState::fresh().design.clone();
    design.material.name = Some("Sapphire".to_owned());
    design.material.body_color_override = Some([0.123, 0.456, 0.789]);
    design.girdle_diameter_mm = Some(3.0);
    design
}

#[test]
fn the_readout_and_the_link_use_the_stone_they_are_given() {
    let design = custom_colored_sapphire();
    let sapphire = traced_stone(&design, &[]).expect("a built-in");
    let mut ruby_design = design.clone();
    ruby_design.material.name = Some("Ruby".to_owned());
    let ruby = traced_stone(&ruby_design, &[]).expect("a built-in");

    let own = body_color_readout(&design, Ok(&sapphire));
    assert!(own.starts_with("Sapphire (Custom #"), "{own}");
    let given = body_color_readout(&design, Ok(&ruby));
    assert!(given.starts_with("Ruby (Custom #"), "{given}");
    assert_eq!(body_color_readout(&design, Err(&"no".to_owned())), "");

    let mut plain = design.clone();
    plain.material.body_color_override = None;
    assert_eq!(body_color_readout(&plain, Ok(&sapphire)), "");
    let preset = &BODY_COLOR_PRESETS[1];
    plain.material.body_color_override = Some(preset.absorption_rgb);
    assert_eq!(
        body_color_readout(&plain, Ok(&sapphire)),
        format!("Sapphire ({})", preset.label)
    );

    let mut varied = design;
    varied.material = varied
        .material
        .clone()
        .with_color_variant(Some(VariantChoice {
            key: "user.test".to_owned(),
            label: "Dusk".to_owned(),
            absorption: AbsorptionTensor::uniaxial(Vec::new(), Vec::new()),
            unit: AbsorptionUnit::PerMm,
            reference_path_mm: 7.0,
        }));
    assert_eq!(
        body_color_readout(&varied, Ok(&sapphire)),
        "Sapphire (Dusk)"
    );
}

/// The readout's hex follows the width of the design shown.
#[test]
fn the_color_readout_takes_the_incoming_design_width() {
    let mut design = custom_colored_sapphire();
    let stone = traced_stone(&design, &[]).expect("a built-in");
    let narrow = body_color_readout(&design, Ok(&stone));
    design.girdle_diameter_mm = Some(14.0);
    let wide = body_color_readout(&design, Ok(&stone));
    assert!(narrow.starts_with("Sapphire (Custom #"), "{narrow}");
    assert!(wide.starts_with("Sapphire (Custom #"), "{wide}");
    assert_ne!(narrow, wide, "a width change alone changes the hex");
}

#[test]
fn an_unchanged_design_replaces_no_list() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let ctx = Arc::new(Mutex::new(RenderContext::default()));
        let mut state = EditorState::fresh();
        state.design.tiers = design_with_named_tiers(&["P1"]).tiers;
        state.design.material.name = Some("Sapphire".to_owned());
        let model = ui.global::<EditorModel>();
        let refresh = |state: &EditorState| {
            let _ = refresh_design_settings(&ui, &ctx, state, state.record_scratch_push());
        };
        let lists = || {
            (
                model.get_body_color_swatches(),
                model.get_body_color_swatches_across(),
                model.get_body_color_tips(),
                model.get_new_material_options(),
            )
        };
        let swatches = || model.get_body_color_swatches().iter().collect::<Vec<_>>();

        push_new_material_options(&ui);
        refresh(&state);
        let kept = lists();
        let sapphire = swatches();

        state.design.tiers[0].angle_deg += 1.0;
        refresh(&state);
        assert!(lists() == kept, "an edit of an angle replaces no list");

        state.design.material.name = Some("Ruby".to_owned());
        refresh(&state);
        assert!(lists() == kept, "another material keeps the list objects");
        assert_ne!(swatches(), sapphire, "with other rows");
        let offered: Vec<String> = model
            .get_new_material_options()
            .iter()
            .map(|name| name.to_string())
            .collect();
        assert_eq!(offered, builtin_preset_names());
        crate::gui::window_local::release_all();
    });
}

/// A rod along the girdle plane, for a stone 6 mm wide.
fn rod_zones() -> ZonedAbsorption {
    let absorber = |centre_nm: f32| {
        ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(vec![AbsorptionBand::new(
            centre_nm, 40.0, 0.5,
        )]))
    };
    let mut zoned = ZonedAbsorption::new(absorber(480.0));
    zoned.zones.push(Zone {
        shape: ZoneShape::CoaxialCylinder {
            axis_point: DVec3::new(0.0, -3.0, 0.0),
            axis_dir: DVec3::X,
            r_in: 0.0,
            r_out: 3.0,
        },
        absorption: absorber(600.0),
    });
    zoned
}

#[test]
fn the_width_comes_before_the_stone() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let unit = make_relative(&rod_zones(), 6.0).expect("a unit rod");
        let mut plain = GemMaterial::diamond();
        plain.name = "Zoned Rod".to_owned();
        let mut material = plain.clone();
        install_decoded_zoning(&mut material, &unit, true, 7.0).expect("sizes");

        let ui = MainWindow::new().expect("the window is built");
        let ctx = Arc::new(Mutex::new(RenderContext {
            custom_materials: Arc::new(vec![material.clone()]),
            planes_owner: PlanesOwner::Editor { generation: 1 },
            ..RenderContext::default()
        }));
        RenderContext::lock(&ctx)
            .relative_zones
            .set("Zoned Rod", Some(unit.clone()));
        ui.global::<ViewportModel>()
            .set_viewport_material_linked(true);
        let mut state = EditorState::fresh();
        state.design.material.name = Some("Zoned Rod".to_owned());
        let expected = |design: &Design, width: f32| {
            let mut sized = plain.clone();
            install_decoded_zoning(&mut sized, &unit, true, f64::from(width)).expect("sizes");
            design_stone_material(design, std::slice::from_ref(&sized))
                .expect("the material resolves")
                .rendered(f64::from(width))
        };

        state.design.girdle_diameter_mm = Some(6.0);
        let _ = refresh_design_settings(&ui, &ctx, &state, state.record_scratch_push());
        let narrow = expected(&state.design, 6.0);
        assert_eq!(RenderContext::lock(&ctx).material_override, Some(narrow.clone()));

        state.design.girdle_diameter_mm = Some(12.0);
        let _ = refresh_design_settings(&ui, &ctx, &state, state.record_scratch_push());
        let wide = expected(&state.design, 12.0);
        assert!(wide != narrow, "the zones follow the stone");
        assert_eq!(RenderContext::lock(&ctx).material_override, Some(wide));

        let viewport = ui.global::<ViewportModel>();
        let shown = usize::try_from(viewport.get_selected_material_index())
            .ok()
            .and_then(|index| viewport.get_material_options().row_data(index));
        assert_eq!(shown.as_deref(), Some("Zoned Rod"));
        crate::gui::window_local::release_all();
    });
}

#[test]
fn a_design_whose_material_is_unknown_names_nothing() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let ctx = Arc::new(Mutex::new(RenderContext::default()));
        let mut state = EditorState::fresh();
        state.design.material.name = Some("Unobtainium".to_owned());
        let _ = refresh_design_settings(&ui, &ctx, &state, state.record_scratch_push());
        assert_eq!(ui.global::<ViewportModel>().get_design_material_name(), "");
        assert_eq!(ui.global::<EditorModel>().get_body_color_readout(), "");
        let held = RenderContext::lock(&ctx);
        let sentence = held.material_unresolved.as_deref().unwrap_or_default();
        assert!(
            sentence.starts_with("Material Unobtainium is not in the library."),
            "{sentence}"
        );
        assert!(held.material_override.is_none());
        drop(held);
        crate::gui::window_local::release_all();
    });
}

#[test]
fn the_link_leaves_an_unlinked_view_and_a_library_row_alone() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let design = custom_colored_sapphire();
        let stone = traced_stone(&design, &[]);
        let mut ctx = RenderContext::default();
        let name = ctx.material_name.clone();
        for (linked, owner) in [
            (false, PlanesOwner::Editor { generation: 1 }),
            (true, PlanesOwner::Catalogue { entry_id: 1 }),
        ] {
            ui.global::<ViewportModel>()
                .set_viewport_material_linked(linked);
            ctx.planes_owner = owner;
            ctx.dirty = false;
            assert_eq!(
                sync_viewport_material_link(&ui, &mut ctx, &design, &stone),
                None
            );
            assert_eq!(ctx.material_name, name);
            assert!(ctx.material_override.is_none());
            assert!(!ctx.dirty);
        }
        crate::gui::window_local::release_all();
    });
}

#[test]
fn the_stone_tab_lists_what_landed() {
    use crate::gui::optics::color_variant_store::hold_saved_variants;
    use pleochroma::optics::materials::variants::{ColorVariant, VariantProvenance};
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let ctx = Arc::new(Mutex::new(RenderContext::default()));
        let mut state = EditorState::fresh();
        state.design.material.name = Some("Sapphire".to_owned());
        let variant = |label: &str| ColorVariant {
            key: "user.test".to_owned(),
            label: label.to_owned(),
            material: "Sapphire".to_owned(),
            absorption: AbsorptionTensor::uniaxial(Vec::new(), Vec::new()),
            unit: AbsorptionUnit::PerMm,
            reference_path_mm: 7.0,
            provenance: VariantProvenance::User,
        };
        let offered = || {
            ui.global::<EditorModel>()
                .get_body_color_options()
                .iter()
                .map(|label| label.to_string())
                .collect::<Vec<_>>()
                .join("\n")
        };

        hold_saved_variants(&ui, "Sapphire", vec![variant("Mine")]);
        refresh_body_colors(&ui, &ctx, &state);
        assert!(offered().contains("Mine"), "{}", offered());
        hold_saved_variants(&ui, "Sapphire", vec![variant("Dusk")]);
        refresh_body_colors(&ui, &ctx, &state);
        assert!(offered().contains("Dusk") && !offered().contains("Mine"), "{}", offered());
        state.design.material.name = None;
        refresh_body_colors(&ui, &ctx, &state);
        assert!(!offered().contains("Dusk"), "{}", offered());
        crate::gui::window_local::release_all();
    });
}

/// Sapphire and its list, pushed into the window once with the swatch `swatch`.
fn push_list(ui: &MainWindow, state: &EditorState, swatch: Option<[u8; 3]>) {
    let shown = body_color_combo::shown_colors(&state.body_color_list, &state.design, &[], &[]);
    push_body_color_fields(
        ui,
        &state.design,
        String::new(),
        (false, false),
        &shown,
        swatch,
    );
}

#[test]
fn the_panel_shows_the_stale_marker_it_worked_out() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let shown = |stale_variant| body_color_combo::ShownColors {
            items: Rc::new(Vec::new()),
            across: Rc::new(Vec::new()),
            selected: 0,
            legacy_note: false,
            stale_variant,
        };
        for stale in [true, false] {
            push_body_color_fields(
                &ui,
                &design_with_named_tiers(&[]),
                String::new(),
                (false, false),
                &shown(stale),
                None,
            );
            assert_eq!(
                ui.global::<EditorModel>().get_body_color_variant_stale(),
                stale
            );
        }
    });
}

#[test]
fn every_refresh_writes_the_designs_own_color_row() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let mut state = EditorState::fresh();
        state.design.material.name = Some("Sapphire".to_owned());
        let editor = ui.global::<EditorModel>();
        push_list(&ui, &state, None);
        editor.set_body_color_index(2);
        push_list(&ui, &state, None);
        assert_eq!(editor.get_body_color_index(), 0);

        state.design.material.body_color_override = Some([0.31, 0.47, 1.9]);
        push_list(&ui, &state, None);
        let last = i32::try_from(editor.get_body_color_options().row_count() - 1);
        assert_eq!(Ok(editor.get_body_color_index()), last);
    });
}

#[test]
fn the_card_takes_the_designs_swatch() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let mut state = EditorState::fresh();
        state.design.material.name = Some("Sapphire".to_owned());
        let editor = ui.global::<EditorModel>();
        push_list(&ui, &state, Some([10, 20, 30]));
        assert_eq!(
            editor.get_design_color_swatch(),
            slint::Color::from_rgb_u8(10, 20, 30)
        );
        push_list(&ui, &state, None);
        assert_eq!(editor.get_design_color_swatch().alpha(), 0);
    });
}

#[test]
fn the_material_row_shows_what_the_design_has() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let options = pleochroma_editor::material::design_material_options(&[]);
        let sapphire = design_material_index_from_name(Some("Sapphire"), &options);
        let editor = ui.global::<EditorModel>();
        let mut design = EditorState::fresh().design.clone();
        editor.set_material_combo_index(5);
        for (name, index, row, text) in [
            (Some("Sapphire"), None, sapphire, ""),
            (Some("Sapphire"), Some(1.9), sapphire, "1.9000"),
            (None, None, 0, ""),
            (Some("My Stone"), None, 0, ""),
        ] {
            design.material.name = name.map(str::to_owned);
            design.material.refractive_index_override = index;
            push_material_row(&ui, &design, &options, false);
            assert_eq!(editor.get_material_combo_index(), row, "{name:?}");
            assert_eq!(editor.get_design_ri_override_text(), text, "{name:?}");
        }
    });
}

#[test]
fn the_panel_shows_the_open_question() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let options = pleochroma_editor::material::design_material_options(&[]);
        let sapphire = design_material_index_from_name(Some("Sapphire"), &options);
        let last = i32::try_from(options.len() - 1).expect("a small index");
        let editor = ui.global::<EditorModel>();
        let mut design = EditorState::fresh().design.clone();
        for (name, index, pending, shown) in [
            (
                Some("Sapphire"),
                Some(1.9),
                false,
                (sapphire, "1.9000", "Sapphire", false, false, false),
            ),
            (
                Some("Sapphire"),
                Some(1.9),
                true,
                (last, "", "Sapphire", true, false, true),
            ),
            (
                None,
                Some(1.66),
                false,
                (last, "1.6600", "Custom RI", false, true, true),
            ),
            (None, None, false, (0, "", "", false, false, false)),
        ] {
            design.material.name = name.map(str::to_owned);
            design.material.refractive_index_override = index;
            push_material_row(&ui, &design, &options, pending);
            let text = editor.get_design_ri_override_text();
            let title = editor.get_material_title();
            assert_eq!(
                (
                    editor.get_material_combo_index(),
                    text.as_str(),
                    title.as_str(),
                    editor.get_custom_ri_pending(),
                    editor.get_custom_ri_set(),
                    editor.get_custom_ri(),
                ),
                shown,
                "{name:?} {index:?} {pending}"
            );
        }
    });
}

#[test]
fn a_design_without_a_known_material_asks_nothing() {
    use crate::gui::optics::color_variant_store::no_list_is_held;
    pleochroma_cut_ui_units::on_ui_thread(|| {
        crate::gui::window_local::release_all();
        let ui = MainWindow::new().expect("the window is built");
        let ctx = Arc::new(Mutex::new(RenderContext::default()));
        let mut state = EditorState::fresh();
        state.design.meta.refractive_index = 1.77;
        for name in [None, Some("  ".to_owned())] {
            state.design.material.name = name;
            refresh_body_colors(&ui, &ctx, &state);
            assert!(no_list_is_held(), "{:?}", state.design.material.name);
        }
        crate::gui::window_local::release_all();
    });
}

#[test]
fn the_design_gear_reaches_the_dials_and_the_sheet() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let model = ui.global::<EditorModel>();
        let shown = || {
            (
                model.get_gear_teeth(),
                model.get_gear_segment(),
                model.get_gear_custom_text().to_string(),
            )
        };
        let mut state = EditorState::fresh();
        for (teeth, segment) in [
            (96, 4),
            (80, 3),
            (77, 2),
            (72, 1),
            (64, 0),
            (120, 5),
            (100, 6),
        ] {
            state.design.meta.gear_teeth = teeth;
            push_sheet_fields(&ui, &state, ScratchGroups::ALL);
            assert_eq!(shown(), (teeth, segment, teeth.to_string()));
        }
        state.design.meta.gear_teeth = 72;
        push_sheet_fields(&ui, &state, ScratchGroups::default());
        assert_eq!(shown(), (100, 6, "100".to_owned()), "no group changed");
    });
}

#[test]
fn the_width_is_announced_when_the_picture_takes_it() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let ctx = Arc::new(Mutex::new(RenderContext {
            planes_owner: PlanesOwner::Editor { generation: 1 },
            ..RenderContext::default()
        }));
        let asked = Rc::new(Cell::new(0_u32));
        let counter = Rc::clone(&asked);
        ui.global::<ViewportModel>()
            .on_render_color_refresh(move || counter.set(counter.get() + 1));
        let mut design = EditorState::fresh().design.clone();
        // The pulse and the width of the picture after one push.
        let pushed = |design: &Design| {
            push_stone_fields(&ui, &ctx, design);
            (
                ui.global::<EditorModel>().get_stone_width_pulse(),
                crate::gui::render::stone_width::shown_width(&ctx),
            )
        };

        design.girdle_diameter_mm = Some(4.0);
        assert_eq!(pushed(&design), (1, 4.0), "a new width");
        assert_eq!(pushed(&design), (1, 4.0), "the same width");
        design.girdle_diameter_mm = Some(14.0);
        assert_eq!(pushed(&design), (2, 14.0), "another width");
        {
            let mut held = RenderContext::lock(&ctx);
            held.planes_owner = PlanesOwner::Catalogue { entry_id: 1 };
            held.stone_width_mm = 9.0;
        }
        assert_eq!(pushed(&design), (2, 9.0), "a library design is on view");
        RenderContext::lock(&ctx).planes_owner = PlanesOwner::Editor { generation: 2 };
        assert_eq!(pushed(&design), (3, 14.0), "back from the library design");
        ui.global::<EditorModel>().set_stone_width_pulse(i32::MAX);
        design.girdle_diameter_mm = Some(5.0);
        assert_eq!(pushed(&design), (i32::MIN, 5.0), "the counter wraps");
        assert_eq!(asked.get(), 0, "no refresh is asked for directly");
        crate::gui::window_local::release_all();
    });
}

#[test]
fn every_refresh_writes_the_figures_the_design_has() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let mut state = EditorState::fresh();
        state.session.seed_printed_proportions(Some(ExternalProportions {
            vol_w3: Some(1.3),
            lw: Some(1.05),
            cw: Some(0.1),
            pw: Some(1.333_333_333_333_333_3),
            hw: Some(0.6),
        }));
        let texts = || {
            let model = ui.global::<EditorModel>();
            [
                model.get_printed_vol_w3_text(),
                model.get_printed_lw_text(),
                model.get_printed_cw_text(),
                model.get_printed_pw_text(),
                model.get_printed_hw_text(),
            ]
            .map(|text| text.to_string())
        };
        let push = |state: &EditorState| {
            push_sheet_fields(&ui, state, state.record_scratch_push());
        };
        let stored = ["1.3", "1.05", "0.1", "1.3333333333333333", "0.6"];

        push(&state);
        assert_eq!(texts(), stored);

        ui.global::<EditorModel>().set_printed_lw_text("1.3".into());
        state
            .apply(Edit::SetGirdleDiameterMm {
                girdle_diameter_mm: Some(6.0),
            })
            .expect("the width applies");
        push(&state);
        assert_eq!(texts(), ["1.3", "1.3", "0.1", "1.3333333333333333", "0.6"]);

        let changed = PrintedFigure::Lw.with(state.session.printed_proportions(), Some(1.31));
        state
            .session
            .set_printed_proportions(changed)
            .expect("the step applies");
        push(&state);
        assert_eq!(texts()[1], "1.31");

        state.session.undo().expect("undo").expect("a step");
        push(&state);
        assert_eq!(texts()[1], "1.05");

        state.replace_wholesale(EditorState::fresh());
        push(&state);
        assert_eq!(texts(), [""; 5]);
        crate::gui::window_local::release_all();
    });
}

// --- selected_tier_chips ---

#[test]
fn selected_tier_chips_is_empty_when_nothing_is_selected() {
    let design = design_with_named_tiers(&["G1"]);
    assert_eq!(selected_tier_chips(&design, -1).len(), 0);
}

#[test]
fn selected_tier_chips_is_empty_for_an_out_of_range_index() {
    let design = design_with_named_tiers(&["G1"]);
    assert_eq!(selected_tier_chips(&design, 5).len(), 0);
}

#[test]
fn selected_tier_chips_reads_the_selected_tiers_own_indices_and_detached_set() {
    let mut design = design_with_named_tiers(&["G1", "P1"]);
    design.tiers[1].indices = vec![0.0, 24.0];
    design.tiers[1].detached = vec![24.0];
    let chips = selected_tier_chips(&design, 1);
    assert_eq!(chips.len(), 2);
    assert!(!chips[0].detached);
    assert!(chips[1].detached);
}

#[test]
fn the_inspector_tells_how_the_selected_tier_is_finished() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let mut state = EditorState::fresh();
        state.design.tiers = design_with_named_tiers(&["P1", "P2", "P3"]).tiers;
        state
            .apply(Edit::SetTierFrosting {
                index: 1,
                frosting: Some(TierFrosting::Tier),
            })
            .expect("frosted");
        let coarse = SurfaceFinish::of_grade(SurfaceGrade::GroundCoarse);
        state
            .apply(Edit::SetTierSurface {
                index: 2,
                surface: Some(TierSurface::of_tier(coarse)),
            })
            .expect("ground");
        let ground =
            "This tier is ground: Ground (Coarse). Choose Polished or Frosted to change it.";
        let cases = [
            (0, (0, "", false)),
            (1, (1, "", false)),
            (2, (2, ground, true)),
            (-1, (0, "", false)),
            (3, (0, "", false)),
        ];
        for (selected, (finish, note, hides)) in cases {
            let model = ui.global::<EditorModel>();
            model.set_selected_tier_index(selected);
            push_selected_tier_chips(&ui, &state);
            assert_eq!(model.get_selected_tier_finish(), finish, "{selected}");
            assert_eq!(model.get_selected_tier_ground_note(), note, "{selected}");
            assert_eq!(model.get_selected_tier_hides_values(), hides, "{selected}");
        }
    });
}

// --- the identity card's material facts ---

fn chips_of(name: &str) -> GemChips {
    let (material, origin) = material_with_origin(name, &[]).expect("built-in material");
    let facts = GemFacts::for_material(&material.name, false, None);
    gem_chips(&material.name, material, origin, &facts, None)
}
