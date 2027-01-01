//! What applying a view color or a pick answers: whether it was carried out.

use std::cell::Cell;

use pleochroma::optics::{
    materials::GemMaterial,
    zoning::{ZoneAbsorption, ZonedAbsorption},
};
use pleochroma_cut_ui_units::on_ui_thread;

use super::super::wiring::apply_pick;
use super::*;

#[test]
fn entries_map_to_the_picks_they_stand_for() {
    assert_eq!(
        pick_for_entry(&ColorEntry::MaterialDefault, &[]),
        Some(Pick::MaterialDefault)
    );
    for (index, preset) in BODY_COLOR_PRESETS.iter().enumerate() {
        assert_eq!(
            pick_for_entry(&ColorEntry::Preset(index), &[]),
            Some(Pick::Triple(preset.absorption_rgb)),
            "{}",
            preset.label
        );
    }
    assert_eq!(
        pick_for_entry(&ColorEntry::Preset(BODY_COLOR_PRESETS.len()), &[]),
        None
    );
    assert_eq!(pick_for_entry(&ColorEntry::Custom, &[]), None);

    let variants = vec![saved_variant()];
    assert_eq!(
        pick_for_entry(
            &ColorEntry::Variant {
                key: "user.test".to_owned()
            },
            &variants
        ),
        Some(Pick::Variant {
            material: "Sapphire".to_owned(),
            choice: VariantChoice::from_variant(&saved_variant()),
        })
    );
    assert_eq!(
        pick_for_entry(
            &ColorEntry::Variant {
                key: "user.gone".to_owned()
            },
            &variants
        ),
        None,
        "a key the list does not hold is not a pick"
    );
}

#[test]
fn a_pick_carries_exactly_the_change_and_the_view_color_it_stands_for() {
    assert_eq!(Pick::MaterialDefault.change(), ColorChange::Legacy(None));
    assert_eq!(Pick::MaterialDefault.view_color(), None);

    let triple = Pick::Triple(YELLOW);
    assert_eq!(triple.change(), ColorChange::Legacy(Some(YELLOW)));
    assert_eq!(triple.view_color(), Some(ViewColor::triple_only(YELLOW)));

    let choice = named_choice();
    let variant = Pick::Variant {
        material: "Sapphire".to_owned(),
        choice: choice.clone(),
    };
    assert_eq!(variant.change(), ColorChange::Variant(choice.clone()));
    assert_eq!(
        variant.view_color(),
        Some(ViewColor::from_variant("Sapphire", choice))
    );
}

#[test]
fn applying_a_view_color_says_whether_it_was_stored() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let calls = Rc::new(Cell::new(0_u32));
        let refuse = Rc::new(Cell::new(false));
        let (counter, refusing) = (Rc::clone(&calls), Rc::clone(&refuse));
        let port = DesignColorPort {
            current: Box::new(|| Some(MaterialSelection::none())),
            apply: Box::new(move |_| {
                counter.set(counter.get() + 1);
                if refusing.get() {
                    Err("no".to_owned())
                } else {
                    Ok(())
                }
            }),
            saved_variants: Box::new(|_| Vec::new()),
        };
        let view = || RenderContext {
            material_name: "Sapphire".to_owned(),
            follows: unlinked(),
            ..Default::default()
        };
        let design = || RenderContext {
            planes_owner: PlanesOwner::Editor { generation: 1 },
            follows: ViewFollows {
                material_linked: true,
                ..ViewFollows::default()
            },
            ..Default::default()
        };
        let zoned = || {
            let zoning = ZonedAbsorption::new(ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(
                Vec::new(),
            )));
            let mut custom = GemMaterial::diamond().with_zoning(zoning);
            custom.name = "Zoned Rough".to_owned();
            RenderContext {
                material_name: "Zoned Rough".to_owned(),
                custom_materials: Arc::new(vec![custom]),
                ..view()
            }
        };
        let color = ViewColor::triple_only(YELLOW);

        let ctx = Arc::new(Mutex::new(view()));
        assert_eq!(apply_view_color(&ui, &ctx, &port, color.clone()), Ok(()));
        assert_eq!(
            RenderContext::lock(&ctx).view_body_color,
            Some(color.clone())
        );
        assert_eq!(calls.get(), 0);

        // On the design only a pick edits it, and says what the edit came to.
        let ctx = Arc::new(Mutex::new(design()));
        assert!(apply_view_color(&ui, &ctx, &port, color.clone()).is_err());
        assert!(apply_pick(&ui, &ctx, &port, &Pick::MaterialDefault));
        assert_eq!(calls.get(), 1);
        refuse.set(true);
        assert!(!apply_pick(&ui, &ctx, &port, &Pick::MaterialDefault));
        assert_eq!(calls.get(), 2);

        let ctx = Arc::new(Mutex::new(zoned()));
        assert!(apply_view_color(&ui, &ctx, &port, color).is_err());
        assert!(!apply_pick(&ui, &ctx, &port, &Pick::MaterialDefault));
        assert_eq!(calls.get(), 2);
        assert_eq!(RenderContext::lock(&ctx).view_body_color, None);
    });
}
