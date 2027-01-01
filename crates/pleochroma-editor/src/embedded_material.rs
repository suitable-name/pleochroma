//! The custom material a design file carries for its own design, for every front end.
//!
//! A document can hold an **embedded** material: the file's data under a selection name of its
//! own, so a library material of the same name neither replaces it nor is replaced by it. The
//! design selects [`EmbeddedMaterial::selection_name`] while it is open; files and printed
//! sheets name [`EmbeddedMaterial::native_name`]. The front end keeps the material, and the
//! catalogue entry built from it, as long as the document is open.

use pleochroma::{
    optics::{materials::GemMaterial, zoning::ZonedAbsorption},
    render_setup::find_material,
};
use pleochroma_cut_core::{
    Design,
    material::{
        ColorModeError, ColorPattern, LibraryMaterial, decode_pattern, encode_pattern,
        pattern::apply_color_pattern,
    },
    native::{
        CustomMaterialSnapshot, SnapshotColor, snapshot_color,
        try_gem_material_from_custom_snapshot,
    },
};
use std::sync::Arc;

/// The stone width, in millimeters, a pattern is built at when the design states none.
pub(crate) const PATTERN_DEFAULT_WIDTH_MM: f64 = 7.0;

/// A design file's private material identity, distinct from a same-named library choice.
#[derive(Debug, Clone)]
pub struct EmbeddedMaterial {
    /// The name the design selects and the lists show.
    pub selection_name: String,
    /// The name the file states, which saves and sheets write.
    pub native_name: String,
    /// The file's material data.
    pub snapshot: Arc<CustomMaterialSnapshot>,
}

impl EmbeddedMaterial {
    /// Settles a color that an older version changed beside the recipe: `keep_recipe` keeps the
    /// recipe's color, else the edited color stays. Returns `false` when there is no conflict.
    pub fn resolve_color_conflict(&mut self, keep_recipe: bool) -> bool {
        if !matches!(
            snapshot_color(&self.snapshot),
            SnapshotColor::EditedElsewhere(_)
        ) {
            return false;
        }
        let snapshot = Arc::make_mut(&mut self.snapshot);
        if keep_recipe {
            snapshot.absorption_rgb = snapshot
                .color_recipe
                .as_ref()
                .map(|recipe| recipe.fallback_rgb);
        } else {
            snapshot.color_recipe = None;
        }
        true
    }

    /// Whether `design` selects this material.
    #[must_use]
    pub fn is_selected_by(&self, design: &Design) -> bool {
        design.material.name.as_deref() == Some(self.selection_name.as_str())
    }

    /// Gives a design that selects this material the name the file states.
    pub fn restore_native_name(&self, design: &mut Design) {
        if self.is_selected_by(design) {
            design.material.name = Some(self.native_name.clone());
        }
    }
}

/// Whether a selection name would shadow a built-in or a catalogue material.
///
/// Selection names resolve by exact name (`render_setup::find_material`), not by the
/// substring lookup of `GemMaterial::by_name`: a custom name that merely contains a built-in
/// name (e.g. "Custom Ruby") is not a collision, and treating it as one would make the
/// unique suffix meaningless.
#[must_use]
pub fn selection_name_taken(name: &str, catalogue: &[GemMaterial]) -> bool {
    find_material(catalogue, name).is_some()
}

/// The selection name for the material `name` of a design file: "`name` (from design file)",
/// with a suffix from `fresh_id` when that is taken.
pub fn reserve_selection_name(
    name: &str,
    catalogue: &[GemMaterial],
    mut fresh_id: impl FnMut() -> String,
) -> String {
    let candidate = format!("{name} (from design file)");
    if !selection_name_taken(&candidate, catalogue) {
        return candidate;
    }
    loop {
        let unique = format!("{candidate} [{}]", fresh_id());
        if !selection_name_taken(&unique, catalogue) {
            return unique;
        }
    }
}

/// `plain` with the color pattern of `snapshot` applied at the design's width, or `plain` and
/// the sentence that says the pattern could not be applied.
#[must_use]
pub fn apply_snapshot_pattern(
    plain: GemMaterial,
    snapshot: &CustomMaterialSnapshot,
    design_width_mm: Option<f64>,
) -> (GemMaterial, Option<&'static str>) {
    let Some(text) = snapshot.pattern.as_deref() else {
        return (plain, None);
    };
    let patterned = decode_pattern(text).ok().and_then(|pattern| {
        let width = design_width_mm
            .filter(|width| width.is_finite() && *width > 0.0)
            .unwrap_or(PATTERN_DEFAULT_WIDTH_MM);
        apply_color_pattern(plain.clone(), &pattern, width).ok()
    });
    patterned.map_or(
        (
            plain,
            Some("This version could not apply the embedded material pattern. The file's pattern is preserved."),
        ),
        |material| (material, None),
    )
}

/// The zones of the pattern `snapshot` carries, for a stone one unit wide, when the pattern
/// scales with the stone; `None` for a pattern in millimeters, none, or one this build cannot use.
#[must_use]
pub fn relative_pattern_zones(snapshot: &CustomMaterialSnapshot) -> Option<ZonedAbsorption> {
    let pattern = decode_pattern(snapshot.pattern.as_deref()?).ok()?;
    if !pattern.relative_to_stone {
        return None;
    }
    pattern.to_stored_zoned().ok().flatten()
}

/// The material `snapshot` describes, with its color pattern, under `name`.
///
/// # Errors
///
/// The sentence saying which number of the snapshot cannot be used, or that the pattern cannot
/// be applied.
pub fn embedded_optics(
    name: &str,
    snapshot: &CustomMaterialSnapshot,
    width_mm: Option<f64>,
) -> Result<GemMaterial, String> {
    let material =
        try_gem_material_from_custom_snapshot(name, snapshot).map_err(|error| error.to_string())?;
    let (material, warning) = apply_snapshot_pattern(material, snapshot, width_mm);
    if let Some(warning) = warning {
        return Err(warning.to_owned());
    }
    Ok(material)
}

/// What [`restore_embedded`] made of a design file's material data.
#[derive(Debug)]
pub struct RestoredEmbedded {
    /// The identity the document carries from now on, even for data this build cannot use, so
    /// a save preserves it and picking a local material changes the identity.
    pub embedded: EmbeddedMaterial,
    /// The catalogue material under the selection name, or why the data cannot be used.
    pub optics: Result<GemMaterial, String>,
    /// The sentence for a pattern that could not be applied.
    pub pattern_note: Option<&'static str>,
}

impl RestoredEmbedded {
    /// The sentence the open message adds.
    #[must_use]
    pub fn note(&self) -> String {
        let native = &self.embedded.native_name;
        match &self.optics {
            Ok(_) => {
                let mut note = format!("'{native}' uses the embedded material from this file.");
                if let Some(sentence) = self.pattern_note {
                    note.push(' ');
                    note.push_str(sentence);
                }
                note
            }
            Err(error) => format!("'{native}' could not be restored ({error})."),
        }
    }
}

/// Takes a design file's material data for `native_name` into a document: a selection name
/// that is free in `catalogue` and the material built from `snapshot` at `design_width_mm`.
pub fn restore_embedded(
    native_name: String,
    snapshot: CustomMaterialSnapshot,
    catalogue: &[GemMaterial],
    design_width_mm: Option<f64>,
    fresh_id: impl FnMut() -> String,
) -> RestoredEmbedded {
    let selection_name = reserve_selection_name(&native_name, catalogue, fresh_id);
    let (optics, pattern_note) =
        match try_gem_material_from_custom_snapshot(&selection_name, &snapshot) {
            Ok(plain) => {
                let (material, note) = apply_snapshot_pattern(plain, &snapshot, design_width_mm);
                (Ok(material), note)
            }
            Err(error) => (Err(error.to_string()), None),
        };
    RestoredEmbedded {
        embedded: EmbeddedMaterial {
            selection_name,
            native_name,
            snapshot: Arc::new(snapshot),
        },
        optics,
        pattern_note,
    }
}

/// Uses the external name and optics of a selected embedded material in an exported document.
///
/// # Errors
///
/// `custom` holds no material under the selection name (data this build cannot use).
pub fn normalize_export_material(
    design: &mut Design,
    custom: &mut Arc<Vec<GemMaterial>>,
    embedded: Option<&EmbeddedMaterial>,
) -> Result<(), String> {
    let Some(embedded) = embedded else {
        return Ok(());
    };
    let mut resolved = custom
        .iter()
        .find(|gem| gem.name == embedded.selection_name)
        .cloned()
        .ok_or_else(|| {
            format!(
                "Cannot export with the unresolved embedded material '{}'.",
                embedded.native_name
            )
        })?;
    resolved.name.clone_from(&embedded.native_name);
    let list = Arc::make_mut(custom);
    list.retain(|gem| !gem.name.eq_ignore_ascii_case(&embedded.native_name));
    list.push(resolved);
    design.material.name = Some(embedded.native_name.clone());
    Ok(())
}

/// [`normalize_export_material`] for a Save of the design file.
///
/// A Save keeps the file's data whatever this build can do with it: without a material under
/// the selection name, the design still takes the file's name, and `custom` loses every
/// material of that name, so no other material's optics are written for it.
pub fn normalize_save_material(
    design: &mut Design,
    custom: &mut Arc<Vec<GemMaterial>>,
    embedded: Option<&EmbeddedMaterial>,
) {
    if normalize_export_material(design, custom, embedded).is_ok() {
        return;
    }
    if let Some(embedded) = embedded {
        Arc::make_mut(custom).retain(|gem| !gem.name.eq_ignore_ascii_case(&embedded.native_name));
        embedded.restore_native_name(design);
    }
}

/// The refusal for a library material named like one of the open document's private
/// materials (`selection_names`): the library's entry would take its place.
#[must_use]
pub fn embedded_name_problem<'a>(
    name: &str,
    selection_names: impl IntoIterator<Item = &'a str>,
) -> Option<&'static str> {
    selection_names
        .into_iter()
        .any(|taken| taken.eq_ignore_ascii_case(name.trim()))
        .then_some(
            "Choose a different name. The open design uses this name for its embedded material.",
        )
}

/// The private material among `held` that carries exactly `snapshot` for `native_name`, so a
/// stored design with that data selects it instead of taking a second copy.
pub fn held_with<'a>(
    held: impl IntoIterator<Item = &'a EmbeddedMaterial>,
    native_name: &str,
    snapshot: &CustomMaterialSnapshot,
) -> Option<&'a EmbeddedMaterial> {
    held.into_iter().find(|material| {
        material.native_name.eq_ignore_ascii_case(native_name) && *material.snapshot == *snapshot
    })
}

/// The data a design file carries for the library material `name`: the numbers, model and
/// colors of `material`, with its color `pattern`.
///
/// # Errors
///
/// The sentence for a color or a pattern that cannot be written: a file saved without it would
/// open without it.
pub fn material_snapshot(
    name: &str,
    material: &LibraryMaterial<'_>,
    pattern: Option<&ColorPattern>,
) -> Result<CustomMaterialSnapshot, String> {
    let pattern = pattern
        .map(encode_pattern)
        .transpose()
        .map_err(|error| format!("The pattern for '{name}' could not be saved: {error}"))?;
    color_snapshot(name, material.try_snapshot()).map(|snapshot| snapshot.with_pattern(pattern))
}

/// `snapshot`, or the sentence that says the color of the material `name` cannot be saved and
/// why (the [`ColorModeError`]'s own words).
fn color_snapshot(
    name: &str,
    snapshot: Result<CustomMaterialSnapshot, ColorModeError>,
) -> Result<CustomMaterialSnapshot, String> {
    snapshot.map_err(|error| {
        format!("The color of the material \"{name}\" cannot be saved with the design: {error}.")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_cut_core::material::pattern::{PatternAxis, TemplateId, template};

    fn snapshot(mean_ri: f64) -> CustomMaterialSnapshot {
        CustomMaterialSnapshot::new(mean_ri, 0.017, 0.0, None, "Cubic", "Isotropic")
    }

    /// The pattern of template `id` with every color solved.
    fn solved(id: TemplateId, relative_to_stone: bool) -> ColorPattern {
        let mut pattern = template(id, PatternAxis::TABLE_NORMAL);
        for at in pattern.unsolved_colors() {
            assert!(pattern.set_color_bands(at, vec![[600.0, 40.0, 0.5]]));
        }
        pattern.relative_to_stone = relative_to_stone;
        pattern
    }

    #[test]
    fn only_a_pattern_that_scales_gives_unit_zones() {
        let carrying = |text: Option<String>| snapshot(1.62).with_pattern(text);
        let encoded =
            |pattern: &ColorPattern| carrying(Some(encode_pattern(pattern).expect("encodes")));

        let relative = solved(TemplateId::Watermelon, true);
        let zones = relative.to_stored_zoned().expect("usable").expect("zones");
        assert_eq!(relative_pattern_zones(&encoded(&relative)), Some(zones));

        let in_mm = solved(TemplateId::Watermelon, false);
        assert_eq!(relative_pattern_zones(&encoded(&in_mm)), None);
        assert_eq!(relative_pattern_zones(&carrying(None)), None);
        assert_eq!(
            relative_pattern_zones(&carrying(Some("{".to_owned()))),
            None
        );
        let uniform = solved(TemplateId::Uniform, true);
        assert_eq!(relative_pattern_zones(&encoded(&uniform)), None);
    }

    /// Fails when a taken label is reused for the file's material.
    #[test]
    fn a_colliding_label_does_not_replace_a_library_material() {
        let mut local = GemMaterial::diamond();
        local.name = "Shared (from design file)".to_owned();
        let unique = reserve_selection_name("Shared", &[local], || "one".to_owned());
        assert_eq!(unique, "Shared (from design file) [one]");
    }

    /// Fails when a name that only contains a built-in's counts as taken.
    #[test]
    fn a_name_containing_a_builtin_material_gets_its_own_identity() {
        let name = reserve_selection_name("Harness Physics Ruby", &[], || "one".to_owned());
        assert_eq!(name, "Harness Physics Ruby (from design file)");
        assert!(selection_name_taken("Ruby", &[]));
        assert!(selection_name_taken("ruby", &[]));
        assert!(!selection_name_taken(&name, &[]));
    }

    /// Fails when unusable data loses its identity or is built into a material.
    #[test]
    fn unusable_data_keeps_the_identity_and_builds_no_material() {
        let restored =
            restore_embedded("My Glass".to_owned(), snapshot(f64::NAN), &[], None, || {
                "one".to_owned()
            });
        assert!(restored.optics.is_err());
        assert_eq!(
            restored.embedded.selection_name,
            "My Glass (from design file)"
        );
        assert!(
            restored
                .note()
                .starts_with("'My Glass' could not be restored (")
        );
    }

    /// Fails when the export keeps the selection name or the library's optics of that name.
    #[test]
    fn an_export_names_the_file_material_with_its_own_optics() {
        let restored = restore_embedded("My Glass".to_owned(), snapshot(1.62), &[], None, || {
            "one".to_owned()
        });
        let mine = restored.optics.clone().expect("usable data");
        let mut library =
            try_gem_material_from_custom_snapshot("My Glass", &snapshot(1.9)).expect("usable");
        library.name = "My Glass".to_owned();
        let mut custom = Arc::new(vec![library, mine.clone()]);
        let mut design = pleochroma_cut_core::Design::new(
            pleochroma_cut_core::PreformSpec::block(2.0, 1.0, 2.0),
            pleochroma_cut_core::ScheduleMeta::standard_round_brilliant(),
            Vec::new(),
        );
        design.material.name = Some(restored.embedded.selection_name.clone());

        normalize_export_material(&mut design, &mut custom, Some(&restored.embedded))
            .expect("exports");
        assert_eq!(design.material.name.as_deref(), Some("My Glass"));
        let named: Vec<&GemMaterial> = custom.iter().filter(|gem| gem.name == "My Glass").collect();
        assert_eq!(named.len(), 1);
        assert_eq!(named[0].dispersion, mine.dispersion);
    }

    /// Fails when a color that cannot be written gives a snapshot, or a sentence that does not
    /// name the material and the cause.
    #[test]
    fn a_color_that_cannot_be_snapshotted_is_reported_not_swallowed() {
        let message = color_snapshot(
            "My Ruby",
            Err(ColorModeError::NonFinite {
                field: "last_recipe.strength",
            }),
        )
        .expect_err("the failure is reported");
        assert!(message.contains("\"My Ruby\""), "{message}");
        assert!(message.contains("cannot be saved"), "{message}");
        assert!(
            message.contains("not a number in last_recipe.strength"),
            "{message}"
        );
    }
}
