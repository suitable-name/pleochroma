//! `retarget` to another material carries the material looks into the saved design.

use super::{apply, execute};
use crate::{
    args::{MaterialArg, Mode, RetargetArgs},
    load::{Loaded, from_bytes},
    materials::Catalogue,
    outcome::EXIT_OK,
    testing,
};
use pleochroma_cut_core::{Design, Edit, MaterialSelection, ObjectivePreset, StoneRenderEffects};
use pleochroma_editor::retarget::CrownShift;
use std::path::PathBuf;

/// The 1.72 brilliant in `material`, with that material's look.
fn design_in(material: &str) -> Design {
    let mut design = testing::brilliant_at_172();
    design.material.name = Some(material.to_owned());
    design.render_effects = look_of(material);
    design
}

fn look_of(material: &str) -> StoneRenderEffects {
    let plain = StoneRenderEffects::default();
    plain.with_material_look(material).unwrap_or(plain)
}

/// Runs the command with `--material name --out` and returns the saved design.
fn retargeted(design: Design, name: &str) -> Design {
    let args = RetargetArgs {
        design: PathBuf::new(),
        target: MaterialArg::Named(name.to_owned()),
        mode: Mode::Shift,
        crown: CrownShift {
            fraction: 0.33,
            scale_by_ratio: false,
            follow_pavilion: false,
        },
        preset: ObjectivePreset::Balanced,
        range_deg: None,
        budget: None,
        seed: 0,
        keep_look: true,
        girdle_allowance: false,
        json: false,
        out: Some(PathBuf::from("looks.psdd")),
        db: None,
    };
    let loaded = Loaded::in_memory(design, "looks.psdd");
    let outcome = execute(&loaded, &Catalogue::default(), &args).expect("retargets");
    assert_eq!(outcome.exit, EXIT_OK, "{}", outcome.stdout);
    let saved = testing::file_text(&outcome, "looks.psdd").expect("saved");
    from_bytes("looks.psdd", saved.as_bytes())
        .expect("opens")
        .design
}

/// The saved design has lost the schiller of the Labradorite it left. Fails on a plain
/// `SetMaterial`, which saves a sapphire with schiller.
#[test]
fn leaving_labradorite_saves_no_schiller() {
    let after = retargeted(design_in("Labradorite"), "Sapphire");
    assert_eq!(after.material.name.as_deref(), Some("Sapphire"));
    assert_eq!(after.render_effects, StoneRenderEffects::default());
}

/// A changed setting stays, and a retarget within one material changes no effects.
#[test]
fn changed_settings_are_saved_as_they_are() {
    let mut changed = design_in("Labradorite");
    changed
        .render_effects
        .structure
        .as_mut()
        .expect("schiller")
        .coverage = 0.5;
    let kept = changed.render_effects.structure;
    let after = retargeted(changed, "Sapphire");
    assert_eq!(after.render_effects.structure, kept);

    let mut same = design_in("Sapphire");
    same.render_effects.girdle_frosted = true;
    let effects = same.render_effects;
    let after = retargeted(same, "Sapphire");
    assert_eq!(after.render_effects, effects);
}

/// Arriving at Labradorite brings its default schiller, through the application the
/// command and its search share. Fails on a plain `SetMaterial`.
#[test]
fn arriving_at_labradorite_brings_the_schiller() {
    let target = MaterialSelection {
        name: Some("Labradorite".to_owned()),
        refractive_index_override: Some(1.7681),
        ..MaterialSelection::default()
    };
    let after =
        apply(&design_in("Sapphire"), Edit::Batch(Vec::new()), &target).expect("a closed stone");
    assert_eq!(after.render_effects, look_of("Labradorite"));
}
