//! The material a stored design brings along: naming it as the open document selects it,
//! opening a variant as one undo step, and the gem a comparison traces a side in.
//!
//! Preparing a material changes nothing but the design's material name. An open installs it
//! only after the session accepted the edit, so nothing ever has to be taken back; a comparison
//! installs it into a render context of its own and takes the gem from there.

use crate::{
    bridge::render_thread::RenderContext,
    gui::{
        editor::{
            compare::SideMaterial,
            native_io::install_restored,
            state::{EditorState, EmbeddedMaterial, fresh_design_uuid},
        },
        optics::physics_state::PHYSICS_COLOR_UI,
    },
};
use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::{Design, native::CustomMaterialSnapshot};
use pleochroma_editor::{
    embedded_material::{RestoredEmbedded, held_with, restore_embedded},
    session::{EditChange, TierIndexMap},
    variants::{ReplacementSource, open_label, replacement_edit, texts},
};

/// Names `design`'s material as the open document selects it and gives what is to be installed
/// for it; `None` when the library or the document (`held`) has the data already.
pub(super) fn prepare(
    design: &mut Design,
    data: Option<CustomMaterialSnapshot>,
    held: &[EmbeddedMaterial],
    catalog: &[GemMaterial],
) -> Option<RestoredEmbedded> {
    let data = data?;
    let native = design.material.name.clone()?;
    if let Some(held) = held_with(held, &native, &data) {
        design.material.name = Some(held.selection_name.clone());
        return None;
    }
    let restored = restore_embedded(
        native,
        data,
        catalog,
        design.girdle_diameter_mm,
        fresh_design_uuid,
    );
    design.material.name = Some(restored.embedded.selection_name.clone());
    Some(restored)
}

/// What an accepted open has still to do with the window.
pub(super) struct Opened {
    /// What the edit changed.
    pub(super) change: EditChange,
    /// Where each tier row went.
    pub(super) renumbering: TierIndexMap,
    /// The material the document does not hold yet.
    pub(super) install: Option<RestoredEmbedded>,
}

/// Makes `state`'s design the variant's as one undo step. `Ok(None)`: it is the same already.
/// On `Err` and on `Ok(None)` nothing of `state` has changed.
///
/// # Errors
///
/// The sentence for the cutter when the design cannot take the variant.
pub(super) fn open_into(
    state: &mut EditorState,
    catalog: &[GemMaterial],
    mut variant: Design,
    data: Option<CustomMaterialSnapshot>,
    name: &str,
) -> Result<Option<Opened>, String> {
    let install = prepare(
        &mut variant,
        data,
        state.file_extras.embedded_materials(),
        catalog,
    );
    let Some(edit) = replacement_edit(&state.design, &variant)
        .map_err(|refusal| refusal.sentence(ReplacementSource::Variant))?
    else {
        return Ok(None);
    };
    let label = open_label(name);
    let (change, renumbering) = state
        .session
        .try_apply_mapped(edit, Some(&label))
        .map_err(|error| texts::refusal_text(&error))?;
    Ok(Some(Opened {
        change,
        renumbering,
        install,
    }))
}

/// What an open would install for `restored`, for a comparison that installs nothing. `None`
/// for data this build cannot use.
pub(super) fn side_material(
    width_mm: Option<f64>,
    restored: RestoredEmbedded,
) -> Option<SideMaterial> {
    let mut ctx = RenderContext::default();
    install_restored(&mut ctx, width_mm, restored, PHYSICS_COLOR_UI);
    let gem = ctx.custom_materials.last()?.clone();
    let physics_color = ctx.physics_colors().of(&gem.name);
    Some(SideMaterial { gem, physics_color })
}

#[cfg(test)]
mod tests {
    use super::{
        super::tests::{linked_brilliant, round_brilliant, session_of, steeper_crown},
        *,
    };
    use pleochroma::optics::fluorescence::Fluorescence;
    use pleochroma_editor::variants::{capture::design_text, origin::edit_stamp};
    use std::sync::Arc;

    const NAME: &str = "Shared Material";
    const SELECTED: &str = "Shared Material (from design file)";

    fn snapshot(mean_ri: f64, birefringence: f64) -> CustomMaterialSnapshot {
        CustomMaterialSnapshot::new(mean_ri, 0.017, birefringence, None, "Cubic", "Isotropic")
    }

    fn named(mut design: Design, name: &str) -> Design {
        design.material.name = Some(name.to_owned());
        design
    }

    #[test]
    fn a_refused_open_leaves_the_state_and_the_context_as_they_were() {
        let mut state = EditorState::fresh_from_session(session_of(round_brilliant()));
        let notes = |state: &EditorState| {
            (
                design_text(&state.design).expect("written"),
                edit_stamp(&state.session),
                state.file_extras.embedded_materials().len(),
            )
        };
        let before = notes(&state);

        let mut unholdable = named(linked_brilliant(34.5), NAME);
        let relation = unholdable
            .parse_relation("[Crown Main] + 60")
            .expect("the relation reads");
        let id = unholdable.tier_ids[3];
        unholdable.tier_relations.insert(id, relation);
        unholdable.tiers[3].angle_deg = 41.0;
        let refused = open_into(
            &mut state,
            &[],
            unholdable,
            Some(snapshot(1.62, 0.0)),
            "Unholdable",
        );
        let reason = refused.err().expect("refused");
        assert!(
            reason.starts_with("The design cannot take this variant."),
            "{reason}"
        );
        assert_eq!(notes(&state), before);

        let same = state.design.clone();
        let outcome = open_into(&mut state, &[], same, None, "Same").expect("no refusal");
        assert!(outcome.is_none());
        assert_eq!(notes(&state), before);

        let variant = named(steeper_crown(), NAME);
        let opened = open_into(
            &mut state,
            &[],
            variant,
            Some(snapshot(1.62, 0.0)),
            "Steeper",
        )
        .expect("accepted")
        .expect("a change");
        let install = opened.install.expect("to be installed");
        assert_eq!(install.embedded.selection_name, SELECTED);
        assert_eq!(state.design.material.name.as_deref(), Some(SELECTED));
        assert_eq!(state.session.history_entries().len(), 1);
        assert_eq!(state.file_extras.embedded_materials().len(), 0);
    }

    #[test]
    fn only_the_install_writes_the_render_context() {
        let mut ctx = RenderContext {
            pending_color_choice: Some((
                "Other".to_owned(),
                GemMaterial::sapphire(),
                Fluorescence::new(Vec::new()),
            )),
            ..RenderContext::default()
        };
        let list = Arc::clone(&ctx.custom_materials);
        let mut design = named(round_brilliant(), NAME);
        let restored = prepare(
            &mut design,
            Some(snapshot(1.62, 0.0)),
            &[],
            &ctx.custom_materials,
        )
        .expect("foreign data");
        assert!(Arc::ptr_eq(&list, &ctx.custom_materials));
        assert!(
            ctx.pending_color_choice
                .as_ref()
                .is_some_and(|(name, _, _)| name == "Other")
        );

        let installed = install_restored(&mut ctx, None, restored, false);
        assert_eq!(ctx.custom_materials.len(), 1);
        assert_eq!(ctx.custom_materials[0].name, SELECTED);
        assert!(ctx.pending_color_choice.is_none());
        assert!(!installed.problem);
    }

    #[test]
    fn a_design_names_the_material_the_document_or_the_library_has() {
        let mut design = named(round_brilliant(), NAME);
        assert!(prepare(&mut design, None, &[], &[]).is_none());
        assert_eq!(design.material.name.as_deref(), Some(NAME));

        let mut unnamed = round_brilliant();
        unnamed.material.name = None;
        assert!(prepare(&mut unnamed, Some(snapshot(1.62, 0.0)), &[], &[]).is_none());

        let held = [EmbeddedMaterial {
            selection_name: SELECTED.to_owned(),
            native_name: NAME.to_owned(),
            snapshot: Arc::new(snapshot(1.62, 0.0)),
        }];
        let mut design = named(round_brilliant(), NAME);
        assert!(prepare(&mut design, Some(snapshot(1.62, 0.0)), &held, &[]).is_none());
        assert_eq!(design.material.name.as_deref(), Some(SELECTED));

        let mut taken = GemMaterial::sapphire();
        taken.name = SELECTED.to_owned();
        let mut design = named(round_brilliant(), NAME);
        let other = prepare(&mut design, Some(snapshot(1.70, 0.0)), &held, &[taken])
            .expect("other data");
        assert!(
            other
                .embedded
                .selection_name
                .starts_with("Shared Material (from design file) ["),
            "{}",
            other.embedded.selection_name
        );

        let mut design = named(round_brilliant(), NAME);
        let broken = prepare(&mut design, Some(snapshot(1.5, -0.9)), &[], &[])
            .expect("unusable data keeps its identity");
        assert!(broken.optics.is_err());
    }

    #[test]
    fn a_side_brings_the_material_an_open_would_install() {
        let mut design = named(round_brilliant(), NAME);
        let restored =
            prepare(&mut design, Some(snapshot(1.62, 0.0)), &[], &[]).expect("foreign data");
        let own = side_material(None, restored).expect("usable");
        assert_eq!(own.gem.name, SELECTED);
        assert!(own.physics_color.is_none());

        let mut ctx = RenderContext::default();
        let mut again = named(round_brilliant(), NAME);
        let restored =
            prepare(&mut again, Some(snapshot(1.62, 0.0)), &[], &[]).expect("foreign data");
        install_restored(&mut ctx, None, restored, PHYSICS_COLOR_UI);
        assert_eq!(own.gem, ctx.custom_materials[0]);

        let list = [own.gem];
        let mut second = named(round_brilliant(), NAME);
        let restored = prepare(&mut second, Some(snapshot(1.70, 0.0)), &[], &list)
            .expect("foreign data");
        let other = side_material(None, restored).expect("usable");
        assert!(
            other
                .gem
                .name
                .starts_with("Shared Material (from design file) ["),
            "{}",
            other.gem.name
        );

        let mut broken = named(round_brilliant(), NAME);
        let restored =
            prepare(&mut broken, Some(snapshot(1.5, -0.9)), &[], &[]).expect("identity");
        assert!(side_material(None, restored).is_none());
    }
}
