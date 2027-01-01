//! The "Keep" swatch: offered only while the dialog holds a color that no swatch stands for.

use super::*;

#[test]
fn the_dialog_knows_whether_there_is_a_color_to_keep() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let ctx = Arc::new(Mutex::new(RenderContext::default()));
        let drafts = DraftSession::default();
        let state = setup_physics_callbacks(&ui, &ctx, &drafts);
        let model = ui.global::<PhysicscolorModel>();
        let keep = || (model.get_keep_offered(), model.get_keep_hint().to_string());
        let offered = |from: KeptFrom| (true, from.hint().to_string());

        model.invoke_dialog_opened();
        assert_eq!(keep(), (false, String::new()));

        drafts.hold_pick(DialogColor {
            bands: Some(vec![[500.0, 40.0, 0.25]]),
            triple: Some([0.4, 0.5, 0.6]),
            rays: None,
        });
        model.invoke_fixed_color_picked(0.4, 0.5, 0.6);
        assert_eq!(keep(), offered(KeptFrom::Picked));
        assert_eq!(model.get_fantasy_idx(), CUSTOM_KEEP_COLOR_INDEX);

        model.invoke_color_preset_chosen(1);
        assert_eq!(keep(), offered(KeptFrom::Picked));

        let saved = DialogColor {
            triple: Some([0.4, 0.5, 0.6]),
            ..DialogColor::default()
        };
        drafts.open_with_color(saved, Some(KeptFrom::Saved));
        model.invoke_dialog_opened();
        assert_eq!(keep(), offered(KeptFrom::Saved));

        let cat = ChromophoreCatalogue::global();
        let mut recipe = ColorRecipe::new("corundum", cat.data_version);
        recipe.set_amount("Cr", 0.3);
        let (tensor, _) = resolve(&recipe, cat).expect("ruby resolves");
        recipe.resolved_bands = ResolvedBands::from_tensor(&tensor);
        let json = ColorMode::physics(recipe, [0.0; 3])
            .try_to_json()
            .expect("the mode serializes");
        let viewport = ui.global::<ViewportModel>();
        viewport.set_selected_custom_material_valid(true);
        viewport.set_selected_custom_material_color_recipe_json(json.into());
        drafts.open_with_color(DialogColor::default(), None);
        model.invoke_dialog_opened();
        assert_eq!(keep(), offered(KeptFrom::Recipe));

        let shown = model.invoke_set_mode(false, CUSTOM_KEEP_COLOR_INDEX);
        let fantasy = state.lock().unwrap().mode.fantasy_rgb;
        assert_eq!(shown, idx_for_rgb(fantasy));
        if shown == CUSTOM_KEEP_COLOR_INDEX {
            assert_eq!(drafts.color().triple, Some(fantasy));
        }
        assert_eq!(keep(), offered(KeptFrom::Recipe));
    });
}
