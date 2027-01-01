//! A material pick on the Stone tab brings the material's own look and takes the left one
//! away, as on the desktop.

use pleochroma_cut_core::StoneRenderEffects;
use pleochroma_web::{
    StructureCardModel,
    harness::{Browser, Page},
};
use slint::ComponentHandle;

use crate::{
    designs::center_points,
    material_editor::{open_stage, pick_material, undo_steps},
};

fn effects(page: &Page) -> StoneRenderEffects {
    let app = page.app();
    let state = app.design.as_ref().expect("a design is open");
    state.session.design.render_effects
}

fn material_name(page: &Page) -> Option<String> {
    let app = page.app();
    let state = app.design.as_ref().expect("a design is open");
    state.session.design.material.name.clone()
}

/// What the Play-of-Color card shows: title, pattern, shortest and longest color, purity,
/// coverage and seed; `None` while the card is hidden or off.
fn card(page: &Page) -> Option<(String, i32, [f32; 4], String)> {
    let model = page.ui().global::<StructureCardModel>();
    (model.get_shown() && model.get_on()).then(|| {
        (
            model.get_title().to_string(),
            model.get_pattern(),
            [
                model.get_low_nm(),
                model.get_high_nm(),
                model.get_purity(),
                model.get_coverage(),
            ],
            model.get_seed().to_string(),
        )
    })
}

/// Diamond, white Opal, Labradorite and Sapphire picked in turn.
/// Each look arrives with its own defaults, the left one goes and one Undo restores the step
/// before; the same pick keeps a changed setting and Reseed changes the seed only. Fails when
/// the browser keeps the previous look, commits the effects apart from the material or
/// resets a setting on a repeated pick.
///
/// The picks go through the Material list's callback: arrow keys would also apply every
/// entry they pass.
#[test]
fn material_picks_carry_each_materials_own_look() {
    Browser::new().page(|page| {
        open_stage(page, &center_points(41.0));
        pick_material(page, "Diamond");
        let plain = effects(page);
        assert_eq!(card(page), None);

        pick_material(page, "Precious Opal (White)");
        let opal = Some((
            "Play-of-Color".to_owned(),
            1,
            [440.0, 680.0, 0.05, 0.8],
            "12345".to_owned(),
        ));
        assert_eq!(card(page), opal);
        assert!(effects(page).inclusion_sigma_s > 0.0);

        let steps = undo_steps(page);
        pick_material(page, "Labradorite");
        let labradorite = Some((
            "Schiller".to_owned(),
            2,
            [400.0, 560.0, 0.06, 0.9],
            "12345".to_owned(),
        ));
        assert_eq!(card(page), labradorite);
        assert_eq!(undo_steps(page), steps + 1, "one step");
        page.click("Undo");
        // The inspector's cards follow an Undo at their next refresh.
        page.wait_ms(300);
        assert_eq!(
            material_name(page).as_deref(),
            Some("Precious Opal (White)")
        );
        assert_eq!(card(page), opal);

        pick_material(page, "Labradorite");
        pick_material(page, "Sapphire");
        assert_eq!(effects(page), plain, "no inherited schiller or haze");
        assert_eq!(card(page), None);

        pick_material(page, "Labradorite");
        page.ui().global::<StructureCardModel>().set_folded(false);
        page.settle();
        page.scroll_into_view("Pinfire");
        page.click_control("Pinfire");
        let changed = effects(page);
        assert_eq!(card(page).map(|shown| shown.1), Some(0));
        let steps = undo_steps(page);
        pick_material(page, "Labradorite");
        assert_eq!(effects(page), changed, "the cutter's pattern stays");
        assert_eq!(undo_steps(page), steps);

        let before = card(page).expect("shown");
        page.scroll_into_view("Reseed");
        page.click_control("Reseed");
        let after = card(page).expect("shown");
        assert_ne!(after.3, before.3);
        assert_eq!(
            (&after.0, after.1, after.2),
            (&before.0, before.1, before.2)
        );
        assert_eq!(undo_steps(page), steps + 1);
        page.click("Undo");
        assert_eq!(effects(page), changed);
    });
}
