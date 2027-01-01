//! The texts the UI harness expects of Topaz are the app's own, and reach the model.

use super::*;
use crate::harness_effects::judges::stone_facts::TOPAZ;

#[test]
fn the_card_of_topaz_says_what_the_harness_expects() {
    let chips = chips_of("Topaz");
    let expected = (TOPAZ.sg, TOPAZ.mohs, TOPAZ.toughness, TOPAZ.cleavage);
    assert_eq!(
        (
            chips.sg.as_str(),
            chips.mohs.as_str(),
            chips.toughness.as_str(),
            chips.cleavage.as_str()
        ),
        expected
    );
    pleochroma_cut_ui_units::on_ui_thread(move || {
        let ui = MainWindow::new().expect("the window is built");
        let model = ui.global::<EditorModel>();
        push_gem_card(&ui, Some("Topaz"), &[], &[], &[]);
        assert_eq!(
            (
                model.get_gem_sg().as_str(),
                model.get_gem_mohs().as_str(),
                model.get_gem_toughness().as_str(),
                model.get_gem_cleavage().as_str()
            ),
            expected
        );
        assert_eq!(
            (
                model.get_gem_card_shown(),
                model.get_gem_name().as_str(),
                model.get_gem_cleavage_warns(),
                model.get_gem_empty()
            ),
            (true, "Topaz", true, false)
        );
        push_gem_card(&ui, None, &[], &[], &[]);
        assert_eq!(
            (model.get_gem_card_shown(), model.get_gem_sg().as_str()),
            (false, "")
        );
        crate::gui::window_local::release_all();
    });
}
