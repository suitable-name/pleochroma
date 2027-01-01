//! The material editor's toasts and confirmation texts, shared by both dialogs.

use crate::material::custom_material_name_problem;

/// Where the color behind the "Keep" swatch comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeptFrom {
    /// The color the material was opened with.
    Saved,
    /// The color applied last in the color editor.
    Picked,
    /// The color of the material's physics recipe.
    Recipe,
}

impl KeptFrom {
    /// The swatch's hint.
    #[must_use]
    pub const fn hint(self) -> &'static str {
        match self {
            Self::Saved => {
                "Use the color this material was saved with. It matches none of the swatches."
            }
            Self::Picked => "Use the color you picked in the color editor.",
            Self::Recipe => "Use the color of this material's physics recipe as a fixed color.",
        }
    }
}

/// The title of the delete confirmation.
pub const DELETE_TITLE: &str = "Delete Material";

/// The delete confirmation's message for the custom material called `name`.
#[must_use]
pub fn delete_text(name: &str) -> String {
    format!(
        "Permanently delete the custom material \"{name}\"? This cannot be undone. If the open \
         design uses it, the traced picture stops until you pick another material in the Stone \
         tab."
    )
}

/// The title of the overwrite confirmation.
pub const OVERWRITE_TITLE: &str = "Overwrite Material";

/// The overwrite confirmation's message for the custom material called `name`.
#[must_use]
pub fn overwrite_text(name: &str) -> String {
    format!(
        "A custom material named \"{name}\" already exists. Overwrite it with these values? A \
         color pattern and saved color variants it has of its own stay. Any design currently using \
         it will pick up the change."
    )
}

/// The title of the discard confirmation.
pub const DISCARD_TITLE: &str = "Discard Changes?";

/// The discard confirmation's message.
pub const DISCARD_TEXT: &str = "This custom material has unsaved edits. Discard them?";

/// The caption of the birefringence slider for the optical character at combo index
/// `character_index`: a biaxial stone (3 and 4) has no `ne` and `no`.
#[must_use]
pub const fn birefringence_label(character_index: i32) -> &'static str {
    match character_index {
        3 | 4 => "Birefringence (Δn = nγ − nα):",
        _ => "Birefringence (Δn = ne − no):",
    }
}

/// The hint of the birefringence slider for the optical character at combo index
/// `character_index`.
#[must_use]
pub const fn birefringence_hint(character_index: i32) -> &'static str {
    match character_index {
        3 | 4 => {
            "Double refraction: the difference between the highest and the lowest of the three refractive indices of a two-axis stone. Typically up to 0.05. See the glossary."
        }
        _ => {
            "Double refraction: the difference between the two refractive indices of a stone that splits light in two. 0 for isotropic gems, typically up to 0.05 for most species (higher for zircon or calcite). See the glossary."
        }
    }
}

/// The note under the template combo while a template is selected.
pub const TEMPLATES_NOTE: &str = "Templates fill the optics only. Other gem data stays as entered.";

/// The template combo's hint: picking a gem loads its template.
pub const PICK_APPLY_HINT: &str = "Pick a gem to start from.";

/// The sentence for a save of the material called `name` that failed for `reason`, the one of
/// both dialogs.
///
/// The name rule's own refusal ([`custom_material_name_problem`]) is returned as it is: it
/// already speaks about the name, which may be blank.
#[must_use]
pub fn save_failed_text(name: &str, reason: &str) -> String {
    if custom_material_name_problem(name).as_deref() == Some(reason) {
        return reason.to_owned();
    }
    format!("Could not save '{name}': {reason}")
}

/// The success toast after a save: whether the material overwrote a stored one, whether it
/// was also applied to the live render, and the recorded specific gravity to two decimals.
#[must_use]
pub fn saved_toast(
    name: &str,
    overwrote: bool,
    applied: bool,
    specific_gravity: Option<f32>,
) -> String {
    let verb = if overwrote { "Overwrote" } else { "Saved" };
    let suffix = if applied { " and applied" } else { "" };
    let sg_suffix = specific_gravity.map_or_else(String::new, |sg| format!(" (SG {sg:.2})"));
    format!("{verb}{suffix} custom material '{name}'{sg_suffix}")
}

/// The toast after a custom material was deleted.
#[must_use]
pub fn deleted_toast(name: &str) -> String {
    format!("Deleted material '{name}'")
}
