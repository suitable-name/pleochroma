//! Variant captures (an immutable copy of a design taken before any worker runs) and the
//! stale-safe opening of a loaded variant.
use crate::{app_state::AppState, design_state::DirtyScope, document};
use pleochroma_cut_core::{
    Design,
    native::{DesignExtras, LoadedDesign, design_to_string},
};
use pleochroma_editor::variants::{ReplacementSource, open_label, replacement_edit};
use pleochroma_web_core::custom_material::builtin_name_conflict;

/// Installed-document stamp captured before any asynchronous vault access.
#[derive(Clone, Copy)]
pub struct VariantStamp {
    document: u64,
    generation: u64,
}

impl VariantStamp {
    #[must_use]
    pub fn capture(state: &AppState) -> Self {
        Self {
            document: state.operations.document_id(),
            generation: state.session.current_generation(),
        }
    }

    #[must_use]
    pub fn is_current(self, state: &AppState) -> bool {
        self.document == state.operations.document_id()
            && self.generation == state.session.current_generation()
    }
}

pub struct VariantCapture {
    pub uuid: String,
    pub text: String,
    pub stamp: VariantStamp,
}

impl VariantCapture {
    /// Capture the chosen design now (current, historical, or validated candidate),
    /// before a worker can observe any subsequent live edits.
    ///
    /// # Errors
    ///
    /// A message when the design uses a custom material whose recipe is unavailable, or
    /// when the design cannot be encoded.
    pub fn capture(state: &mut AppState, design: &Design) -> Result<Self, String> {
        crate::document::ensure_document_id(state);
        // A variant is a file like any other: the material's own name, with its data.
        let custom = match design.material.name.as_deref() {
            Some(name) if builtin_name_conflict(name).is_none() => {
                Some(document::snapshot_named(state, name).ok_or_else(|| {
                    format!("The custom material {name:?} is unavailable. Restore its recipe before saving this variant.")
                })?)
            }
            _ => None,
        };
        let written = document::native_named(state, design.clone());
        let text = design_to_string(
            &written,
            state.session.printed_proportions().as_ref(),
            &DesignExtras {
                custom_material: custom.as_ref(),
                metadata: Some(&state.document.metadata),
                ..Default::default()
            },
        )
        .map_err(|error| error.to_string())?;
        Ok(Self {
            uuid: state.document.metadata.id.clone(),
            text,
            stamp: VariantStamp::capture(state),
        })
    }
}

/// Opens a loaded variant as one labeled edit.
///
/// Caller confirms replacing a dirty working copy before requesting the load.
/// The family UUID and redo semantics stay put. Custom-material data the variant carries
/// that differs from the session's material of that name is the document's own, under
/// "<name> (from design file)", as at an open: the step selects it and Undo selects the
/// material before.
///
/// # Errors
///
/// A message when the design changed while the variant loaded, or the replacement cannot be
/// built or applied.
pub fn open(
    state: &mut AppState,
    stamp: VariantStamp,
    loaded: &LoadedDesign,
    name: &str,
) -> Result<bool, String> {
    if !stamp.is_current(state) {
        return Err("The design changed while loading this variant. Open it again.".into());
    }
    let mut variant = loaded.design.clone();
    let data = loaded.restorable_custom_material.clone();
    let added = document::hold_stored_material(state, &mut variant, data);
    let before = state.session.current_generation();
    let applied = replacement_edit(&state.session.design, &variant)
        .map_err(|refusal| refusal.sentence(ReplacementSource::Variant))
        .and_then(|edit| {
            let Some(edit) = edit else {
                return Ok(false);
            };
            state
                .session
                .try_apply_mapped(edit, Some(&open_label(name)))
                .map_err(|error| error.to_string())?;
            Ok(true)
        });
    if !matches!(applied, Ok(true)) {
        if let Some(added) = added {
            document::release_stored_material(state, &added);
        }
        return applied;
    }
    state.selected_tier = None;
    state.session.selected_concave = None;
    state.session.multi_selected.clear();
    state
        .solve
        .note_edit(before, state.session.current_generation(), DirtyScope::All);
    state.operations.invalidate();
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        design_props::{CustomMaterialInput, add_custom_material},
        platform_mock::MockPlatform,
    };
    use pleochroma_cut_core::{native::design_from_str, templates::TEMPLATES};
    use pleochroma_editor::EditorSession;
    use std::sync::Arc;

    /// A session on the first template whose design uses a custom material "Zorbium" of
    /// refractive index `ri`.
    fn state_with_recipe(ri: &str) -> AppState {
        let mut state = AppState::new(Arc::new(MockPlatform::default()));
        let template = &TEMPLATES[0];
        state.session = EditorSession::from_template(
            template.fresh_spec(template.default_material_selection()),
            1,
        );
        add_custom_material(
            &mut state,
            &CustomMaterialInput {
                name: "Zorbium".to_owned(),
                ri: ri.to_owned(),
                ..CustomMaterialInput::default()
            },
        )
        .expect("the material is accepted");
        state
    }

    /// The variant file of `source`'s design as a saved variant would hold it.
    fn variant_of(source: &mut AppState) -> LoadedDesign {
        let design = source.session.design.clone();
        let capture = VariantCapture::capture(source, &design).expect("captures");
        design_from_str(&capture.text).expect("the saved text loads")
    }

    /// The selection name and the index of the data the design is cut from.
    fn selected(state: &AppState) -> (String, f64) {
        let name = state
            .session
            .design
            .material
            .name
            .clone()
            .expect("a material");
        let data = document::snapshot_named(state, &name).expect("its data");
        (name, data.mean_ri)
    }

    /// Fails if a variant's other definition replaces the session's material, is not the one
    /// the opened step selects, or survives Undo.
    #[test]
    fn a_variant_with_another_recipe_is_the_documents_own_in_one_undoable_step() {
        let mut working = state_with_recipe("1.70");
        let mut other = state_with_recipe("1.85");
        other.session.design.tiers[0].angle_deg += 2.0;
        let loaded = variant_of(&mut other);
        assert_eq!(loaded.design.material.name.as_deref(), Some("Zorbium"));
        let angle_before = working.session.design.tiers[0].angle_deg;

        let stamp = VariantStamp::capture(&working);
        assert_eq!(open(&mut working, stamp, &loaded, "Variant"), Ok(true));
        let (name, index) = selected(&working);
        assert_eq!(name, "Zorbium (from design file)");
        assert!((index - 1.85).abs() < 1e-4);
        let mine = working.props.snapshot_for("Zorbium").expect("kept");
        assert!((mine.mean_ri - 1.70).abs() < 1e-4);

        let _ = crate::design_state::undo(&mut working);
        assert_eq!(selected(&working).0, "Zorbium");
        assert_eq!(working.session.design.tiers[0].angle_deg, angle_before);
        let _ = crate::design_state::redo(&mut working);
        assert_eq!(selected(&working).0, "Zorbium (from design file)");

        // Saved again as a variant, it names the material as files do and keeps its data.
        let saved = variant_of(&mut working);
        assert_eq!(saved.design.material.name.as_deref(), Some("Zorbium"));
        let data = saved.restorable_custom_material.expect("carried");
        assert!((data.mean_ri - 1.85).abs() < 1e-4);
    }

    /// Fails if a variant that differs in its material's data alone cannot be opened.
    #[test]
    fn the_same_design_with_another_recipe_opens_on_that_recipe() {
        let mut working = state_with_recipe("1.70");
        let mut other = state_with_recipe("1.85");
        let loaded = variant_of(&mut other);
        let stamp = VariantStamp::capture(&working);
        assert_eq!(open(&mut working, stamp, &loaded, "Variant"), Ok(true));
        assert!((selected(&working).1 - 1.85).abs() < 1e-4);
    }

    /// Fails if a refused open speaks in the words of another action.
    #[test]
    fn a_variant_that_cannot_be_placed_is_refused_in_the_variants_words() {
        let mut working = state_with_recipe("1.70");
        let mut other = state_with_recipe("1.70");
        let mut loaded = variant_of(&mut other);
        let tier = loaded.design.tiers[0].clone();
        loaded.design.tiers.push(tier);
        working.session.design.ensure_tier_ids();
        working.session.design.next_tier_id = u64::MAX;
        let stamp = VariantStamp::capture(&working);
        assert_eq!(
            open(&mut working, stamp, &loaded, "Variant"),
            Err("No new tier identity is available. Open the variant as its own design.".to_owned())
        );
    }

    /// Fails if a variant with the session's own definition takes a copy of it.
    #[test]
    fn a_variant_with_the_sessions_own_recipe_keeps_the_name() {
        let mut working = state_with_recipe("1.70");
        let mut other = state_with_recipe("1.70");
        other.session.design.tiers[0].angle_deg += 2.0;
        let loaded = variant_of(&mut other);
        let stamp = VariantStamp::capture(&working);
        assert_eq!(open(&mut working, stamp, &loaded, "Variant"), Ok(true));
        assert_eq!(selected(&working).0, "Zorbium");
        assert!(working.document.carried.is_empty());
    }
}
