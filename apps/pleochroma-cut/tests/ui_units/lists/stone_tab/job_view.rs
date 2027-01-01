//! The Stone tab while the picture shows a render job, beside the tab of a design and of a
//! library design.

use pleochroma_cut_ui_units::{
    AccessibleRole, EditorModel, SettingsModel, StoneTabUnit, ViewportModel, exists, find,
    on_ui_thread, pump,
};
use slint::ComponentHandle;

/// The sentence of the card of a render job's view.
const JOB: &str =
    "To change the job's material, press Edit... in its row of the Render Jobs window.";

/// The description of the chip that reads `label`.
fn chip_hint(ui: &StoneTabUnit, label: &str) -> String {
    find(ui, AccessibleRole::Text, label)
        .accessible_description()
        .map_or_default(|text| text.to_string())
}

#[test]
fn the_stone_tab_of_a_job_view_offers_no_material() {
    on_ui_thread(|| {
        let ui = StoneTabUnit::new().expect("the unit is built");
        let editor = ui.global::<EditorModel>();
        editor.set_enabled(true);
        editor.set_has_design(true);
        ui.global::<SettingsModel>()
            .set_job_width_note("9 mm, from the job.".into());
        let viewport = ui.global::<ViewportModel>();
        for owner in [3, 2, 1, 0] {
            viewport.set_view_owner(owner);
            viewport.set_shows_editor_design(owner == 1);
            viewport.set_job_material_name(if owner == 3 { "Sapphire" } else { "" }.into());
            pump(0);
            let note = viewport.get_effects_note();
            match owner {
                3 => {
                    assert!(exists(&ui, JOB));
                    assert!(exists(&ui, "9 mm, from the job."));
                    assert!(
                        find(&ui, AccessibleRole::Text, "Render job: shown in Sapphire")
                            .size()
                            .height
                            > 0.0
                    );
                    assert_eq!(
                        chip_hint(&ui, "View only"),
                        "This is the stone of a render job. Your own design is not changed."
                    );
                    assert!(!exists(&ui, "Show the Library Design As"));
                    assert_eq!(
                        note.as_str(),
                        "\nShown only: Update Job from This View puts it into the job."
                    );
                    assert_eq!(
                        chip_hint(&ui, "Not saved"),
                        "These effects change the picture only. Update Job from This View puts them into the job."
                    );
                }
                1 => {
                    assert!(!exists(&ui, JOB));
                    assert!(!exists(&ui, "Show the Library Design As"));
                    assert!(!exists(&ui, "Not saved"));
                    assert!(exists(&ui, "Girdle Width in Millimeters"));
                    assert_eq!(note.as_str(), "\nSaved in the design.");
                }
                _ => {
                    assert!(!exists(&ui, JOB), "owner {owner}");
                    assert!(exists(&ui, "Show the Library Design As"), "owner {owner}");
                    assert_eq!(
                        note.as_str(),
                        "\nNot saved: view only for a library design.",
                        "owner {owner}"
                    );
                    assert!(
                        chip_hint(&ui, "Not saved")
                            .starts_with("These effects are for looking only."),
                        "owner {owner}"
                    );
                }
            }
        }
    });
}
