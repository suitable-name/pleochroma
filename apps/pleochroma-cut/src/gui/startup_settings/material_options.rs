//! Material option lists shared by the renderer settings and Stone inspector.
use crate::{EditorModel, MainWindow, ViewportModel, gui::model_sync::set_options};
use pleochroma::optics::materials::GemMaterial;
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

/// Index in `new_options` of the name selected at `old_index` in `old_options`; 0 when that
/// name is gone.
fn preserved_material_index(old_options: &[String], old_index: i32, new_options: &[String]) -> i32 {
    usize::try_from(old_index)
        .ok()
        .and_then(|index| old_options.get(index))
        .and_then(|selected| {
            new_options
                .iter()
                .position(|option| option.eq_ignore_ascii_case(selected))
        })
        .and_then(|index| i32::try_from(index).ok())
        .unwrap_or(0)
}

/// Where `name` stands in `names`, ASCII case ignored; -1 for a missing or an empty name.
fn place_of(names: &[String], name: &str) -> i32 {
    if name.is_empty() {
        return -1;
    }
    names
        .iter()
        .position(|option| option.eq_ignore_ascii_case(name))
        .and_then(|index| i32::try_from(index).ok())
        .unwrap_or(-1)
}

/// Shows `name` as the material of the live view.
///
/// The name itself and its place in the list (-1 when the list does not hold it) are set
/// together; `""` when nothing can be traced. The name has a `changed` handler that reads the
/// library, so this is never called while the render context is locked.
pub(in crate::gui) fn show_traced_material(ui: &MainWindow, name: &str) {
    let viewport = ui.global::<ViewportModel>();
    let names: Vec<String> = viewport
        .get_material_options()
        .iter()
        .map(|option| option.to_string())
        .collect();
    viewport.set_view_material_name(name.into());
    viewport.set_selected_material_index(place_of(&names, name));
}

pub(in crate::gui) fn refresh_material_options(ui: &MainWindow, custom_mats: &[GemMaterial]) {
    // One alphabetical list of built-in and custom materials.
    let names = pleochroma_editor::material::render_material_options(custom_mats);
    let viewport = ui.global::<ViewportModel>();
    let render_options: Vec<SharedString> = names.into_iter().map(Into::into).collect();
    set_options(&viewport.get_material_options(), &render_options, |model| {
        viewport.set_material_options(model);
    });
    // Saving or deleting a custom material moves entries of this alphabetical list, so the
    // material is kept by NAME and its place is computed again.
    show_traced_material(ui, &viewport.get_view_material_name());

    let editor = ui.global::<EditorModel>();
    let current = editor.get_material_combo_options();
    let old_options: Vec<String> = current.iter().map(|name| name.to_string()).collect();
    let options = pleochroma_editor::material::design_material_options(custom_mats);
    let unchanged = old_options == options;
    if !unchanged {
        let index =
            preserved_material_index(&old_options, editor.get_material_combo_index(), &options);
        editor.set_material_combo_options(ModelRc::new(VecModel::from(
            options
                .iter()
                .cloned()
                .map(SharedString::from)
                .collect::<Vec<_>>(),
        )));
        // Refreshing choices is presentation-only. Keep the same displayed option selected
        // without calling the design-material apply callback.
        editor.set_material_combo_index(index);
    }
    // The New Design dialog's material combo follows the catalogue too, by name.
    crate::gui::editor::template_catalogue_changed(ui, custom_mats);
    // A kept Paths result may be rated in the old form of a material.
    crate::gui::editor::paths_materials_changed(ui);
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_cut_ui_units::pump;
    use std::{cell::Cell, rc::Rc};

    /// The render combo's list is one alphabetical list, and a custom material saved into it
    /// moves entries: the place of a material is found by its name.
    #[test]
    fn the_place_is_found_by_name_and_minus_one_when_it_is_gone() {
        let before = pleochroma_editor::material::render_material_options(&[]);
        assert!(
            before
                .windows(2)
                .all(|pair| pair[0].to_lowercase() <= pair[1].to_lowercase()),
            "{before:?}"
        );
        let custom = GemMaterial::new_custom("Aaa first", 1.5, 0.01, 0.0, [0.0; 3]);
        let after = pleochroma_editor::material::render_material_options(&[custom]);
        assert_eq!(after[0], "Aaa first");
        let old = place_of(&before, "Quartz");
        let new = place_of(&after, "Quartz");
        assert_eq!(new - old, 1);
        assert_eq!(before[usize::try_from(old).expect("listed")], "Quartz");
        assert_eq!(after[usize::try_from(new).expect("listed")], "Quartz");
        assert_eq!(place_of(&after, "quartz"), new);
        assert_eq!(place_of(&after, "Mystery"), -1);
        assert_eq!(place_of(&after, ""), -1);
        assert_eq!(place_of(&[], "Quartz"), -1);
    }

    #[test]
    fn the_name_and_the_place_are_set_together() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let ui = MainWindow::new().expect("a window");
            let viewport = ui.global::<ViewportModel>();
            // The view's name, the entry at its place, the label.
            let shown = || {
                let place = viewport.get_selected_material_index();
                let at_place = usize::try_from(place)
                    .ok()
                    .and_then(|row| viewport.get_material_options().row_data(row))
                    .unwrap_or_default();
                (
                    viewport.get_view_material_name().to_string(),
                    at_place.to_string(),
                    viewport.get_traced_material_text().to_string(),
                )
            };
            let all = |name: &str| (name.to_owned(), name.to_owned(), name.to_owned());
            let asked = Rc::new(Cell::new(0_u32));
            let counter = Rc::clone(&asked);
            viewport.on_selected_material_changed(move || counter.set(counter.get() + 1));

            refresh_material_options(&ui, &[]);
            show_traced_material(&ui, "Quartz");
            assert_eq!(shown(), all("Quartz"));
            let before = viewport.get_selected_material_index();

            let custom = GemMaterial::new_custom("Aaa first", 1.5, 0.01, 0.0, [0.0; 3]);
            refresh_material_options(&ui, &[custom]);
            assert_eq!(shown(), all("Quartz"));
            assert_eq!(viewport.get_selected_material_index(), before + 1);

            pump(0);
            asked.set(0);
            show_traced_material(&ui, "Mystery");
            let missing = ("Mystery".to_owned(), String::new(), "Mystery".to_owned());
            assert_eq!(shown(), missing);
            refresh_material_options(&ui, &[]);
            assert_eq!(viewport.get_selected_material_index(), -1);
            assert_eq!(shown(), missing);
            pump(0);
            assert_eq!(asked.get(), 1, "one request for the new name");
            show_traced_material(&ui, "Mystery");
            pump(0);
            assert_eq!(asked.get(), 1, "the same name asks for nothing");

            show_traced_material(&ui, "");
            assert_eq!(viewport.get_selected_material_index(), -1);
            assert_eq!(
                shown(),
                (String::new(), String::new(), "No Material".to_owned())
            );
            assert_eq!(viewport.get_traced_material_name().as_str(), "");

            viewport.set_job_material_name("Ruby".into());
            assert_eq!(viewport.get_traced_material_name().as_str(), "Ruby");
            assert_eq!(viewport.get_view_material_name().as_str(), "");
            crate::gui::window_local::release_all();
        });
    }

    #[test]
    fn adding_a_custom_material_preserves_the_custom_ri_selection() {
        use pleochroma_editor::material::MATERIAL_CUSTOM_RI_LABEL;

        let previous = pleochroma_editor::material::design_material_options(&[]);
        let custom = GemMaterial::new_custom("Tutorial glass", 1.5, 0.01, 0.0, [0.0; 3]);
        let refreshed = pleochroma_editor::material::design_material_options(&[custom]);
        let previous_sentinel = previous
            .iter()
            .position(|name| name == MATERIAL_CUSTOM_RI_LABEL)
            .expect("Custom RI option exists before refresh");
        let selected = preserved_material_index(
            &previous,
            i32::try_from(previous_sentinel).expect("small option index"),
            &refreshed,
        );

        let selected = usize::try_from(selected).expect("a refreshed selection is an index");

        assert!(refreshed.iter().any(|name| name == "Tutorial glass"));
        assert_eq!(refreshed[selected], MATERIAL_CUSTOM_RI_LABEL);
        assert_ne!(selected, previous_sentinel);
    }
}
