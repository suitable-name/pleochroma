//! Reader hints for the variant form.

use super::{set_form_mode, variants};
use pleochroma_cut_ui_units::{AccessibleRole, find, on_ui_thread, pump};

#[test]
fn the_variant_form_explains_the_name_and_note_fields() {
    on_ui_thread(|| {
        let (ui, _rows, _calls) = variants(&["Trial"]);
        set_form_mode(&ui, 1);
        pump(0);
        for (label, limit) in [
            ("Variant Name", "80 characters"),
            ("Variant Note", "400 characters"),
        ] {
            let said = find(&ui, AccessibleRole::TextInput, label)
                .accessible_description()
                .unwrap_or_default();
            assert!(said.contains(limit), "{label}: {said}");
        }
    });
}
