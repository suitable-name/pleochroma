//! The Stone tab's Inclusions group: which preset waits for a Second Axis, and what a switch
//! between presets keeps.

use pleochroma_cut_core::{Design, StoneRenderEffects};
use pleochroma_web::{
    ClarityModel, StoneModel,
    harness::{Browser, Page},
};
use slint::{ComponentHandle, Model};

use crate::designs::{center_points_design, design_text, file_text, open};

/// The inspector's Stone tab.
const STONE: i32 = 5;

/// The wait sentence, split so that this file does not spell it whole.
const SECOND_AXIS_WAIT: &str = concat!(
    "Cat's-Eye Silk needs a Second Axis. ",
    "Set the Crystal Axis for this stone and set its Second Axis first."
);

fn in_material(name: &str, effects: StoneRenderEffects) -> Design {
    let mut design = center_points_design(41.0);
    design.material.name = Some(name.to_owned());
    design.render_effects = effects;
    design
}

pub fn show_card(page: &Page) {
    page.show_inspector_tab(STONE);
    page.ui().global::<StoneModel>().set_clarity_folded(false);
    // The inspector's poll fills the card of the tab just shown.
    page.wait_ms(300);
}

pub fn press(page: &Page, label: &str) {
    page.scroll_into_view(label);
    page.click_control(label);
    page.wait_ms(300);
}

fn effects(page: &Page) -> StoneRenderEffects {
    let app = page.app();
    let state = app.design.as_ref().expect("a design is open");
    state.session.design.render_effects
}

fn undo_steps(page: &Page) -> usize {
    let app = page.app();
    let state = app.design.as_ref().expect("a design is open");
    state.session.history().len_undo()
}

/// A Chrysoberyl's Cat's-Eye Silk waits with no
/// turn and with a stored inactive one, and not with an active zero turn; a waiting row is
/// disabled and its callback refuses. Fails when a stored turn counts while the axis is As
/// Material, or a zero turn counts as none.
#[test]
fn the_cats_eye_waits_for_an_active_second_turn() {
    let turn = |set: bool, degrees: Option<f64>| StoneRenderEffects {
        c_axis_override_enabled: set,
        c_axis_second_azimuth_deg: degrees,
        ..StoneRenderEffects::default()
    };
    for (what, start, waits) in [
        ("missing", turn(true, None), true),
        ("active zero", turn(true, Some(0.0)), false),
        ("inactive", turn(false, Some(40.0)), true),
    ] {
        Browser::new().page(|page| {
            open(
                page,
                &file_text(&in_material("Chrysoberyl (Yellow)", start)),
            );
            show_card(page);
            let card = page.ui().global::<ClarityModel>();
            let name = card.get_names().row_data(0).expect("a preset");
            assert_eq!(name, "Cat's-Eye Silk", "{what}");
            assert_eq!(card.get_blocked().row_data(0), Some(waits), "{what}");
            let note = if waits { SECOND_AXIS_WAIT } else { "" };
            assert_eq!(card.get_note(), note, "{what}");
            page.scroll_into_view(&name);
            assert_eq!(page.control_enabled(&name), Some(!waits), "{what}");

            let before = design_text(page);
            page.click_control(&name);
            card.invoke_preset_chosen(name.clone());
            page.wait_ms(300);
            if waits {
                assert_eq!(design_text(page), before, "{what}");
                assert_eq!(undo_steps(page), 0, "{what}");
            } else {
                assert_eq!(card.get_preset(), name, "{what}");
                assert_eq!(undo_steps(page), 1, "{what}");
            }
        });
    }
}

/// A switch from Star Silk to Fine Silk keeps the density, and
/// None removes the inclusions. Fails when the switch starts from the defaults again.
#[test]
fn a_preset_switch_keeps_the_density_and_none_clears() {
    Browser::new().page(|page| {
        open(
            page,
            &file_text(&in_material("Sapphire", StoneRenderEffects::default())),
        );
        show_card(page);
        let card = page.ui().global::<ClarityModel>();
        press(page, "Star Silk");
        assert_eq!(card.get_preset(), "Star Silk");
        // The Density slider's callbacks.
        card.invoke_density_moved(0.6);
        page.settle();
        card.invoke_density_released();
        page.settle();

        press(page, "Fine Silk");
        assert_eq!(card.get_preset(), "Fine Silk");
        assert!((card.get_density() - 0.6).abs() < 1e-4);
        let stored = effects(page).inclusions.expect("inclusions");
        assert!((stored.density - 0.6).abs() < 1e-4, "{}", stored.density);
        assert_eq!(undo_steps(page), 3);

        press(page, "None");
        assert_eq!(card.get_preset(), "");
        assert!(effects(page).inclusions.is_none());
        assert_eq!(undo_steps(page), 4);
    });
}
