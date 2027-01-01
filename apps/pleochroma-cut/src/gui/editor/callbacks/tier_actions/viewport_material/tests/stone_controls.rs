//! One control of each Stone-tab file reaches the commit handler, which alone decides whether
//! there is something to write.

use super::*;
use crate::{
    RenderEffectsModel,
    gui::{
        editor::callbacks::test_window::{TestWindow, round_brilliant},
        render::material::setup_material_effect_override_callbacks,
    },
};
use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_ui_units::on_ui_thread;

/// The frosted girdle switch, the abraded edge width and a Crystal Axis preset: one control of
/// each of the three files that drive the picture.
const CONTROLS: [fn(&TestWindow); 3] = [
    |w| {
        let settings = w.ui.global::<SettingsModel>();
        settings.set_girdle_frosted(true);
        settings.invoke_girdle_frosted_changed(true);
    },
    |w| {
        let effects = w.ui.global::<RenderEffectsModel>();
        effects.set_edge_width(0.02);
        effects.invoke_edges_edited();
    },
    |w| {
        w.ui.global::<CrystalAxisModel>()
            .invoke_geometry_preset_chosen(0);
    },
];

/// The wired Stone tab with the picture owned by `view_owner`.
fn wired(view_owner: i32) -> TestWindow {
    let w = stone_tab(round_brilliant());
    setup_material_effect_override_callbacks(&w.ui, &w.render_ctx);
    w.ui.global::<ViewportModel>().set_view_owner(view_owner);
    w
}

/// Gives the picture a material with a crystal axis; a commit takes the design's again.
fn trace_sapphire(w: &TestWindow) {
    let sapphire = GemMaterial::by_name("Sapphire").expect("a built-in material");
    RenderContext::lock(&w.render_ctx).material_override = Some(sapphire);
}

fn pending(w: &TestWindow) -> bool {
    w.ui.global::<EditorModel>().get_live_effect_edit_pending()
}

fn flush(w: &TestWindow) -> i32 {
    w.ui.global::<SettingsModel>().invoke_flush_pending_effects()
}

fn undo_steps(w: &TestWindow) -> usize {
    w.state.borrow().history().len_undo()
}

#[test]
fn a_stone_control_waits_for_its_commit_on_a_design_and_not_on_a_library_view() {
    on_ui_thread(|| {
        let design = wired(1);
        for control in CONTROLS {
            trace_sapphire(&design);
            let before = undo_steps(&design);
            control(&design);
            assert!(pending(&design));
            assert_eq!(flush(&design), 0);
            assert!(!pending(&design));
            assert_eq!(undo_steps(&design), before + 1);
        }

        let library = wired(2);
        for (index, control) in CONTROLS.into_iter().enumerate() {
            trace_sapphire(&library);
            control(&library);
            assert!(!pending(&library));
            assert_eq!(flush(&library), 0);
            assert_eq!(undo_steps(&library), 0);
            assert!(library.state.borrow().design.render_effects.is_default());
            if index == 0 {
                assert!(
                    RenderContext::lock(&library.render_ctx)
                        .switches
                        .girdle_frosted
                );
            }
        }
    });
}
