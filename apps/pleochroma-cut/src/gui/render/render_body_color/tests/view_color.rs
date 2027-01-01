//! A color applied from the editor of the view color stays a view color.

use std::cell::Cell;

use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_editor::lch_color;

use super::*;

#[test]
fn a_matched_preview_color_never_edits_the_design() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let applied = Rc::new(Cell::new(0_u32));
        let counter = Rc::clone(&applied);
        let port = DesignColorPort {
            current: Box::new(|| Some(MaterialSelection::none())),
            apply: Box::new(move |_| {
                counter.set(counter.get() + 1);
                Ok(())
            }),
            saved_variants: Box::new(|_| Vec::new()),
        };
        let color = ViewColor::triple_only(YELLOW);
        let apply = |ctx: RenderContext| {
            let ctx = Arc::new(Mutex::new(ctx));
            let answer = apply_view_color(&ui, &ctx, &port, color.clone());
            let held = RenderContext::lock(&ctx);
            (answer, held.view_body_color.clone(), held.dirty)
        };
        let sapphire = || RenderContext {
            material_name: "Sapphire".to_owned(),
            follows: unlinked(),
            dirty: false,
            ..Default::default()
        };

        let design = RenderContext {
            planes_owner: PlanesOwner::Editor { generation: 1 },
            follows: ViewFollows {
                material_linked: true,
                ..ViewFollows::default()
            },
            ..Default::default()
        };
        let (answer, held, _) = apply(design);
        assert_eq!(answer, Err(PICTURE_SHOWS_DESIGN));
        assert_eq!(held, None);

        let (answer, held, dirty) = apply(sapphire());
        assert_eq!(answer, Ok(()));
        assert_eq!(held, Some(color.clone()));
        assert!(dirty);

        let own = RenderContext {
            custom_material_physics: Arc::new(vec!["Sapphire".to_owned()]),
            ..sapphire()
        };
        let (answer, held, _) = apply(own);
        assert_eq!(
            answer,
            Err("This material defines its own color, so the color was not applied.")
        );
        assert_eq!(held, None);

        assert_eq!(applied.get(), 0);
    });
}

#[test]
fn a_per_axis_custom_color_on_a_pleochroic_host_renders_pleochroic() {
    let solves = [fake_solve(460.0), fake_solve(580.0)];
    let choice = lch_color::custom_choice(TensorRank::Uniaxial, &solves, 5.0)
        .expect("two rows for a uniaxial host");
    let mut ctx = RenderContext {
        material_name: "Sapphire".to_string(),
        follows: unlinked(),
        ..Default::default()
    };
    ctx.view_body_color = Some(ViewColor::from_variant("Sapphire", choice.clone()));
    let tinted = ctx.tinted_material_override().expect("Sapphire resolves");
    assert!(
        tinted.absorption.is_pleochroic,
        "the view's Custom Color keeps o and e apart"
    );
    assert_eq!(tinted.absorption, choice.absorption);
    assert_eq!(tinted.absorption_unit, AbsorptionUnit::PerMm);
    assert_eq!(tinted.name, "Sapphire");
}

#[test]
fn a_legacy_view_color_on_a_pleochroic_host_flattens_exactly_as_saved() {
    let mut ctx = RenderContext {
        material_name: "Sapphire".to_string(),
        follows: unlinked(),
        ..Default::default()
    };
    ctx.view_body_color = Some(ViewColor::triple_only(YELLOW));
    let tinted = ctx.tinted_material_override().expect("Sapphire resolves");
    assert!(!tinted.absorption.is_pleochroic);
    assert_eq!(
        tinted.absorption,
        sapphire().with_body_color(YELLOW).absorption
    );
}

#[test]
fn the_view_hosts_and_selection_read_back_for_the_per_axis_editor() {
    let choice = named_choice();
    let ctx = RenderContext {
        material_name: "Sapphire".to_string(),
        follows: unlinked(),
        view_body_color: Some(ViewColor::from_variant("Sapphire", choice.clone())),
        ..Default::default()
    };
    let shared = Arc::new(Mutex::new(ctx));
    assert_eq!(
        view_host(&shared).expect("Sapphire resolves").name,
        "Sapphire"
    );
    assert_eq!(
        view_color_selection(&shared).color_variant_override,
        Some(choice)
    );
    RenderContext::lock(&shared).view_body_color = None;
    assert_eq!(view_color_selection(&shared), MaterialSelection::none());
}

#[test]
fn a_variant_of_another_material_is_dormant_and_shows_nothing() {
    let named = ViewColor::from_variant("Sapphire", named_choice());
    assert_eq!(
        applicable_view_color(Some(named.clone()), Some(&sapphire())),
        Some(named.clone())
    );
    assert_eq!(
        applicable_view_color(Some(named.clone()), Some(&diamond())),
        None,
        "a pleochroic variant does not fit an isotropic host"
    );
    assert_eq!(
        applicable_view_color(Some(named.clone()), None),
        Some(named),
        "with no host to check against it stays"
    );
    let legacy = ViewColor::triple_only(YELLOW);
    assert_eq!(
        applicable_view_color(Some(legacy.clone()), Some(&diamond())),
        Some(legacy),
        "a legacy color applies to every host"
    );
    assert_eq!(applicable_view_color(None, Some(&sapphire())), None);
}
