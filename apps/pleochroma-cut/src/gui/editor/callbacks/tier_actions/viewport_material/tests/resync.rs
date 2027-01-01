//! What a save in the material editor brings up to date for the open design: the Stone tab's
//! material figures, and a replan when the design's own material changed.

use super::*;
use crate::{
    gui::{
        editor::{
            auto_solve::take_matching_design,
            verdict::{on_solved, setup_verdict},
        },
        solid_preview::preview_state::{PreviewFrame, PreviewSink},
        window_local,
    },
};
use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::{Design, History};
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_editor::EditorSession;

/// A generation of this test's own, so no replan stashed by another one is taken for its own.
const GENERATION: u64 = 4_100;

/// A picture sink that drops every frame.
struct NullSink;

impl PreviewSink for NullSink {
    fn apply(&self, _frame: PreviewFrame) {}
}

/// The data of built-in material `from` under the name of a custom material.
fn custom(from: usize, name: &str) -> GemMaterial {
    let mut material = GemMaterial::all_materials()[from].clone();
    name.clone_into(&mut material.name);
    material
}

#[test]
fn a_save_refreshes_what_the_designs_own_material_decides() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let mut design = Design::concave_fixture();
        design.material.name = Some("Mine".to_owned());
        // A typed index would stand for every material; here the material decides.
        design.material.refractive_index_override = None;
        let state = Rc::new(RefCell::new(EditorState::fresh_from_session(
            EditorSession::with_history(design.clone(), History::new()),
        )));
        state.borrow().generation.store(GENERATION, Ordering::Relaxed);
        let render_ctx = Arc::new(Mutex::new(RenderContext::default()));
        let preview_state = SolidPreviewState::new(Arc::new(NullSink));
        let cache = SolidLastSolved::default();
        setup_verdict(&ui, &state, &render_ctx, &preview_state, &cache);
        setup_resync_material_callback(&ui, &state, &render_ctx, &preview_state, &cache);
        let publish = |materials: Vec<GemMaterial>, gravity: f64| {
            let mut ctx = RenderContext::lock(&render_ctx);
            ctx.custom_materials = Arc::new(materials);
            ctx.custom_material_specific_gravity = Arc::new(vec![("Mine".to_owned(), gravity)]);
        };
        // Saves, and tells whether the design was replanned.
        let resync = || {
            ui.global::<EditorModel>().invoke_resync_render_material();
            take_matching_design(GENERATION).is_some()
        };
        // The figures were last worked out with what the context holds now.
        let solved = || {
            let n_d = design
                .effective_refractive_index_with(&RenderContext::custom_catalog(&render_ctx));
            on_solved(&ui, &design, None, n_d);
        };
        let model = ui.global::<EditorModel>();
        let texts = || {
            (
                model.get_effective_ri_text(),
                model.get_critical_angle_text(),
                model.get_gem_sg(),
            )
        };

        publish(vec![custom(0, "Mine"), custom(0, "Other")], 3.0);
        solved();
        assert!(!resync(), "a save that changes nothing");
        let first = texts();

        publish(vec![custom(0, "Mine"), custom(1, "Other")], 3.0);
        assert!(!resync(), "another material");
        assert_eq!(texts(), first);

        publish(vec![custom(0, "Mine")], 3.5);
        assert!(resync(), "only the specific gravity");
        let heavier = texts();
        assert_eq!((&heavier.0, &heavier.1), (&first.0, &first.1));
        assert_ne!(heavier.2, first.2, "the Gem Data card");
        solved();

        publish(vec![custom(1, "Mine")], 3.5);
        assert!(resync(), "other optics");
        let n_d = design.effective_refractive_index_with(&[custom(1, "Mine")]);
        let other = texts();
        assert_eq!(other.0.as_str(), format!("{n_d:.4}"));
        assert_ne!(other.0, heavier.0);
        assert_ne!(other.1, heavier.1, "the critical angle");
        window_local::release_all();
    });
}
