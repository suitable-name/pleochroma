//! The load toast with its material and color pattern notes, and the refresh that follows a
//! loaded document replacing the editor state (steps of `apply_loaded_design`).

use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, Mutex},
};

use slint::ComponentHandle;

use super::super::misc::bump_form_reset_pulse;
use crate::{
    EditorModel, MainWindow,
    bridge::render_thread::RenderContext,
    gui::{
        editor::{
            callbacks::solve_actions::clear_analysis_results,
            landing::Landing,
            loading,
            material_lookup::EditorMaterialLookup,
            native_io,
            state::EditorState,
            view::{push_has_design, refresh_all_now},
        },
        messages::MessageKind,
    },
};

/// What `apply_loaded_design` tells the cutter in the load toast about the material and the
/// color pattern of the design that landed.
pub(super) struct LoadToastNotes {
    /// The library material the design now carries; `None` when it kept its own.
    pub(super) applied_library_material: Option<String>,
    /// The material note of the toast, with the library's notice appended.
    pub(super) material_note: Option<String>,
    /// Whether the material note is a warning.
    pub(super) material_problem: bool,
    /// The loader's notes followed by the color pattern's, in toast order.
    pub(super) pattern_note: String,
    /// Whether the pattern or loader notes make the toast a warning.
    pub(super) pattern_problem: bool,
    /// Whether the design has a material now, its own or the library's. Then no material is
    /// suggested.
    pub(super) design_has_material: bool,
}

/// Sets the material the library shows for the entry on `design` and gathers the toast notes.
///
/// The design carries the material the library shows for its entry, so the Stone tab is only
/// needed to CHANGE it. Set on the design BEFORE the session is built: no undo step, and the
/// fresh session is clean (not an unsaved change). A design file that names a material keeps its
/// own (`apply_library_material` leaves it alone). `material` is the note and the problem flag
/// the restored custom material already produced; `warnings` are what the loader set aside.
pub(super) fn apply_library_material_notes(
    render_ctx: &Arc<Mutex<RenderContext>>,
    design: &mut pleochroma_cut_core::Design,
    warnings: &[String],
    preview_material: Option<&str>,
    material: (Option<String>, bool),
) -> LoadToastNotes {
    let (material_note, material_problem) = material;
    let catalog = RenderContext::custom_catalog(render_ctx);
    let library_material = pleochroma_editor::loading::apply_library_material(
        design,
        preview_material,
        &EditorMaterialLookup::new(&catalog),
    );
    let applied_library_material = library_material.applied_name().map(str::to_owned);
    // A library material this catalog lacks is told in the load toast, which then is a warning.
    let library_notice = library_material.notice();
    let material_problem = material_problem || library_notice.is_some();
    let material_note = match (material_note, library_notice) {
        (Some(note), Some(notice)) => Some(format!("{note} {notice}")),
        (note, notice) => note.or(notice),
    };
    let design_has_material = design.material.name.is_some();
    // A color pattern this build cannot apply renders as the plain material; the load toast says so.
    let (pattern_note, pattern_problem) =
        pleochroma_editor::material_lookup::with_pattern_notice("", design);
    // What the loader set aside or repaired is told in the same toast, which then is a warning.
    let load_notes = loading::load_notes_suffix(warnings);
    LoadToastNotes {
        applied_library_material,
        material_note,
        material_problem,
        pattern_note: format!("{load_notes}{pattern_note}"),
        pattern_problem: pattern_problem || !load_notes.is_empty(),
        design_has_material,
    }
}

/// The toast of a loaded design and its kind; `None` when a click on a library row has nothing
/// to say. `recovery` is the sentence of a design that is not the designer's own file.
pub(super) fn load_notice(
    label: &str,
    recovery: Option<&str>,
    material_note: &str,
    pattern_note: &str,
    problem: bool,
    landing: Landing,
) -> Option<(String, MessageKind)> {
    if let Some(recovery) = recovery {
        let text = format!(
            "{recovery} Save writes a separate design file. The library entry stays as it \
             is.{material_note}{pattern_note}"
        );
        return Some((text, MessageKind::Warning));
    }
    let said = problem || !material_note.is_empty() || landing != Landing::FromSelection;
    said.then(|| {
        let text = format!("Loaded '{label}' into the editor.{material_note}{pattern_note}");
        let kind = if problem {
            MessageKind::Warning
        } else {
            MessageKind::Success
        };
        (text, kind)
    })
}

/// The refresh after a loaded document replaced the editor state: analysis and save status
/// cleared, every view refreshed, the selection and dirty flag reset, the window title set to
/// `asc_filename`.
pub(super) fn refresh_after_landing(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    asc_filename: String,
) {
    clear_analysis_results(ui);
    native_io::clear_save_status(ui);
    refresh_all_now(ui, render_ctx, state, true);
    // The `EditorState` was replaced, so a selected tier index names at best an
    // unrelated row. Both halves of the selection reset: the property (for the overlay tint)
    // and the pulse (so `EditorView`'s form blanks even when the index was already `-1`).
    ui.global::<EditorModel>().set_selected_tier_index(-1);
    bump_form_reset_pulse(ui);
    // A freshly replaced state is clean by construction.
    ui.global::<EditorModel>().set_is_dirty(false);
    // A loaded design is a real design: the empty-state card grid gives way to it.
    push_has_design(ui, &state.borrow());
    // The window title names whichever design is open -- `native_io` sets this on
    // every Save/Open, and this is the matching Load Selected path.
    ui.set_loaded_design_name(asc_filename.into());
}

#[cfg(test)]
mod tests {
    use pleochroma::optics::materials::GemMaterial;

    use super::*;
    use crate::gui::editor::callbacks::test_window::round_brilliant;

    #[test]
    fn the_message_of_a_load_says_what_happened_to_the_design() {
        const KEPT: &str = "R. Save writes a separate design file. The library entry stays as \
             it is.";
        let shown = Landing::ShowEditView;
        let row = Landing::FromSelection;
        let load = |recovery, material, pattern, problem, landing| {
            load_notice("Oval", recovery, material, pattern, problem, landing)
        };
        let warning = |text: &str| Some((text.to_owned(), MessageKind::Warning));
        let success = |text: &str| Some((text.to_owned(), MessageKind::Success));

        assert_eq!(
            load(Some("R."), " M.", " P.", false, shown),
            warning(&format!("{KEPT} M. P."))
        );
        assert_eq!(load(Some("R."), "", "", false, row), warning(KEPT));
        assert_eq!(
            load(None, "", "", false, shown),
            success("Loaded 'Oval' into the editor.")
        );
        assert_eq!(
            load(None, " M.", "", false, row),
            success("Loaded 'Oval' into the editor. M.")
        );
        assert_eq!(
            load(None, "", " P.", true, row),
            warning("Loaded 'Oval' into the editor. P.")
        );
        assert_eq!(load(None, "", "", false, row), None);
    }

    #[test]
    fn a_library_material_leaves_nothing_to_suggest() {
        let ctx = Arc::new(Mutex::new(RenderContext::default()));
        // No built-in material has this index, so none is inferred for an unnamed design.
        let load = |own: Option<&str>, preview: Option<&str>| {
            let mut design = round_brilliant();
            design.meta.refractive_index = 9.0;
            design.material.name = own.map(str::to_owned);
            design.material.refractive_index_override = None;
            let notes =
                apply_library_material_notes(&ctx, &mut design, &[], preview, (None, false));
            (notes, design.material.name)
        };

        let (applied, _) = load(None, Some("Sapphire"));
        assert!(applied.design_has_material);
        assert_eq!(applied.applied_library_material.as_deref(), Some("Sapphire"));

        let (unnamed, _) = load(None, None);
        assert!(!unnamed.design_has_material);
        assert_eq!(unnamed.applied_library_material, None);

        let (own, name) = load(Some("Ruby"), Some("Sapphire"));
        assert!(own.design_has_material);
        assert_eq!(own.applied_library_material, None);
        assert_eq!(name.as_deref(), Some("Ruby"));

        let (unknown, _) = load(None, Some("No Such Gem"));
        assert!(!unknown.design_has_material);
        assert_eq!(unknown.applied_library_material, None);
        assert!(unknown.material_problem);
        let note = unknown.material_note.expect("a note about the material");
        assert!(note.contains("No Such Gem"), "{note}");
    }

    #[test]
    fn a_library_material_is_found_in_the_shared_list() {
        let mut melon = GemMaterial::diamond();
        melon.name = "Melon - Round color".to_owned();
        let ctx = Arc::new(Mutex::new(RenderContext {
            custom_materials: Arc::new(vec![melon]),
            ..RenderContext::default()
        }));
        let notes_for = |name: &str| {
            let mut design = round_brilliant();
            design.material.name = None;
            apply_library_material_notes(&ctx, &mut design, &[], Some(name), (None, false))
        };
        let check = || {
            let found = notes_for("Melon - Round color");
            assert_eq!(
                found.applied_library_material.as_deref(),
                Some("Melon - Round color")
            );
            assert!(!found.material_problem);
            let missing = notes_for("No Such Gem");
            assert_eq!(missing.applied_library_material, None);
            assert!(missing.material_problem);
        };
        check();

        std::thread::scope(|scope| {
            let poisoner = scope.spawn(|| {
                let _guard = ctx.lock().expect("sound until now");
                panic!("wanted");
            });
            assert!(poisoner.join().is_err());
        });
        assert!(ctx.is_poisoned());
        check();
    }
}
