//! Tests of what the New Design material list shows after the catalogue changed, on the real
//! window's model.

use super::{
    catalogue_changed, material_labels, material_note_for, string_model, tests::garnet,
};
use crate::{EditorModel, MainWindow, TemplateGalleryModel};
use pleochroma::optics::materials::GemMaterial;
use pleochroma_editor::templates::template_spec;
use slint::{ComponentHandle as _, Model as _};

/// The position of `name` in the list the dialog shows.
fn at(labels: &[String], name: &str) -> i32 {
    i32::try_from(labels.iter().position(|label| label == name).expect(name))
        .expect("the list is short")
}

/// The list the combo holds.
fn shown(gallery: &TemplateGalleryModel<'_>) -> Vec<String> {
    gallery
        .get_material_options()
        .iter()
        .map(|label| label.to_string())
        .collect()
}

/// Sets the dialog's list, choice and note.
fn set_up(gallery: &TemplateGalleryModel<'_>, labels: Vec<String>, index: i32, note: &str) {
    gallery.set_material_options(string_model(labels));
    gallery.set_material_index(index);
    gallery.set_material_note(note.into());
}

#[test]
fn a_removed_material_leaves_no_choice() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        ui.global::<EditorModel>().set_new_template_index(6);
        let gallery = ui.global::<TemplateGalleryModel>();
        let with_garnet = material_labels(&[garnet()]);

        // The chosen material is removed.
        set_up(
            &gallery,
            with_garnet.clone(),
            at(&with_garnet, "MyGarnet"),
            "kept",
        );
        catalogue_changed(&ui, &[]);
        assert_eq!(gallery.get_material_index(), -1);
        assert_eq!(
            gallery.get_material_note().as_str(),
            "'MyGarnet' was removed from your materials. Pick another material."
        );

        // A material listed in front moves the chosen one down by one.
        let mut first = GemMaterial::diamond();
        first.name = "AAA First".to_string();
        let custom = [garnet(), first];
        let quartz = at(&with_garnet, "Quartz");
        set_up(&gallery, with_garnet.clone(), quartz, "kept");
        catalogue_changed(&ui, &custom);
        let moved = at(&material_labels(&custom), "Quartz");
        assert_eq!(moved, quartz + 1);
        assert_eq!(gallery.get_material_index(), moved);
        let oval = template_spec(6).expect("the oval");
        assert_eq!(
            gallery.get_material_note().as_str(),
            material_note_for(oval, moved, &custom)
        );

        // Nothing chosen stays nothing.
        set_up(&gallery, with_garnet.clone(), -1, "kept");
        catalogue_changed(&ui, &[]);
        assert_eq!(gallery.get_material_index(), -1);
        assert_eq!(gallery.get_material_note().as_str(), "kept");

        // The same list again, and a dialog that never opened: nothing is written.
        for labels in [material_labels(&[]), Vec::new()] {
            set_up(&gallery, labels.clone(), 2, "kept");
            catalogue_changed(&ui, &[]);
            assert_eq!(shown(&gallery), labels);
            assert_eq!(gallery.get_material_index(), 2);
            assert_eq!(gallery.get_material_note().as_str(), "kept");
        }

        // The blank design has no template: the choice moves, the note stays.
        ui.global::<EditorModel>().set_new_template_index(0);
        set_up(&gallery, with_garnet, quartz, "kept");
        catalogue_changed(&ui, &custom);
        assert_eq!(gallery.get_material_index(), moved);
        assert_eq!(gallery.get_material_note().as_str(), "kept");
    });
}
