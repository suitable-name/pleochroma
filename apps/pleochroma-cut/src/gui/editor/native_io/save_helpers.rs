//! Shared save and export helpers.
//!
//! They are the custom-material list and snapshot, the "not a closed
//! solid" header marker, the `.asc` writer that reuses a solve, the source-row footnote, and
//! the text of a `.psdd` design file.

use super::catalogue::DesignRow;
use crate::{
    MainWindow,
    bridge::render_thread::RenderContext,
    gui::{optics::crystal_optics::library_material, thread_start::start_thread},
};
use pleochroma::{
    geometry::{meet_solver::SolvedTier, stone_metrics::ExternalProportions},
    optics::materials::GemMaterial,
};
use pleochroma_cut_core::{
    Design, built_in_refractive_index,
    material::pattern::ColorPattern,
    native::{
        CatalogueAsc, CompatColorMemo, CustomMaterialSnapshot, DesignExtras, SaveError,
        catalogue_asc_extended, catalogue_asc_extended_from_solved, design_to_string_remembering,
    },
};
use pleochroma_editor::{
    color_pattern::records::stored_zones_pattern, embedded_material::material_snapshot,
};
use pleochroma_vault::db::sqlite::Database;
use slint::ComponentHandle as _;
use std::sync::{Arc, Mutex};


/// The recorded specific gravities of the registered custom library materials
/// (`RenderContext::custom_material_specific_gravity`), as a cheap `Arc` clone. Passed to the
/// cutting-sheet writers beside [`RenderContext::custom_catalog`], so a custom material's own
/// gravity reaches the sheet's carat estimate.
pub(super) fn snapshot_custom_specific_gravity(
    render_ctx: &Arc<Mutex<RenderContext>>,
) -> Arc<Vec<(String, f64)>> {
    Arc::clone(
        &render_ctx
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .custom_material_specific_gravity,
    )
}

/// Brings the leading "not a closed solid" header of `design` in line with this save: one
/// current marker when `problem` is set, none when the design closes. Distinct from
/// [`pleochroma_formats::asc::mark_reconstructed`]'s "RECONSTRUCTED" line. The rule lives in
/// the editor's `files::headers_with_closure_marker`, shared with web and mobile.
pub(super) fn apply_closure_marker(
    design: &mut pleochroma_cut_core::Design,
    problem: Option<&str>,
) {
    design.meta.headers =
        pleochroma_editor::files::headers_with_closure_marker(&design.meta.headers, problem);
}

/// The `.asc` text for `design`, reusing the masts of an earlier solve when it can.
///
/// `solved` is used as is when it is present and the design has tiers: the solve is not run
/// again. Otherwise this falls back to [`catalogue_asc_extended`], which solves internally.
/// That covers a design that does not solve (`solved` is `None`, and a `MissingAnchor` fails
/// fast) and a tier-less draft, which never solves.
///
/// The caller passes `custom_catalogue` from [`RenderContext::custom_catalog`], so a custom
/// material writes its own refractive index to the `I` line.
///
/// The "not a closed solid" question is asked separately, by `decide_write_status`.
pub(super) fn catalogue_asc_reusing_solve(
    design: &Design,
    solved: Option<&[SolvedTier]>,
    original_asc_text: Option<&str>,
    placeholder_note: Option<&str>,
    custom_catalogue: &[GemMaterial],
) -> Result<CatalogueAsc, SaveError> {
    match solved {
        Some(solved) if !design.tiers.is_empty() => catalogue_asc_extended_from_solved(
            design,
            solved,
            original_asc_text,
            placeholder_note,
            custom_catalogue,
        ),
        _ => catalogue_asc_extended(
            design,
            original_asc_text,
            placeholder_note,
            custom_catalogue,
        ),
    }
}

/// Sets (or clears) the source-row stamp in `footnotes` before a `.asc` is written.
/// The stamp holds the recorded row id plus the library and design identity of that row,
/// so a re-import links back to that row only when it is the same
/// design of the same library, rather than guessing from the title or trusting a bare row
/// number. Any earlier stamp (all of its lines, old or new) is removed first, so there is never
/// more than one. The reader is `save_imported_design` (`gui::library::local::import`), via
/// [`pleochroma_vault::local::parse_source_stamp`].
///
/// Called by both Export Edited .asc and Save: a plain export has no design file beside it,
/// so the `.asc` itself must carry the stamp.
pub(super) fn stamp_source_entry_footnote(
    footnotes: &mut Vec<String>,
    stamp: Option<&pleochroma_vault::local::SourceStamp>,
) {
    footnotes.retain(|f| !pleochroma_vault::local::is_source_stamp_footnote(f));
    if let Some(stamp) = stamp {
        footnotes.extend(pleochroma_vault::local::format_source_stamp(stamp));
    }
}

/// The stamp of row `id`: its id, the library's identity and the row's design identity, read
/// from `db` in one light lookup. A lookup that fails still stamps the row id alone (the older
/// stamp, which a re-import reads as unverified) and is logged.
pub(super) fn stamp_of_row(db: &Database, id: i64) -> pleochroma_vault::local::SourceStamp {
    db.source_stamp_for_entry(id).unwrap_or_else(|error| {
        tracing::warn!("Could not read the identity of entry #{id} for its stamp: {error}");
        pleochroma_vault::local::SourceStamp {
            entry_id: id,
            catalogue_id: None,
            design_uuid: None,
        }
    })
}

/// The stamp for a file derived from the design of `row`, only while the row still holds that
/// design ([`stamp_of_row`]). `None` without such a row; a row that cannot be judged is logged.
pub(super) fn source_stamp_for(
    db: &Arc<Mutex<Database>>,
    row: &DesignRow,
) -> Option<pleochroma_vault::local::SourceStamp> {
    let DesignRow::Bound(source) = row else {
        return None;
    };
    let db = db.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    match source.current_row(&db) {
        Ok(Some(_)) => Some(stamp_of_row(&db, source.row.id)),
        Ok(None) => None,
        Err(error) => {
            tracing::warn!(
                "Could not judge entry #{} for its stamp: {error:#}",
                source.row.id
            );
            None
        }
    }
}

/// [`source_stamp_for`] on a worker thread, then `then` on the window thread with the stamp.
///
/// The lookup does not run on the window thread. A design with no source row goes on at once.
pub(super) fn source_stamp_then(
    ui: &MainWindow,
    db: &Arc<Mutex<Database>>,
    row: DesignRow,
    then: impl FnOnce(&MainWindow, Option<pleochroma_vault::local::SourceStamp>) + Send + 'static,
) -> std::io::Result<()> {
    if matches!(row, DesignRow::None) {
        then(ui, None);
        return Ok(());
    }
    let db = Arc::clone(db);
    let ui_weak = ui.as_weak();
    start_thread("source-stamp", move || {
        let stamp = source_stamp_for(&db, &row);
        let _ = ui_weak.upgrade_in_event_loop(move |ui| then(&ui, stamp));
    })
    .map(drop)
}

/// Builds `design`'s [`CustomMaterialSnapshot`] for a save, so a design saved under a custom
/// material keeps its optics when reopened. An unchanged embedded selection uses the file's
/// snapshot. A named local custom material needs a readable library row and pattern.
///
/// # Errors
///
/// The save stops with a recoverable error when the named local material is unavailable, its
/// row or pattern cannot be read, or its optical data cannot be encoded.
///
/// Reads the database row, not a resolved `GemMaterial`: the row holds the typed numbers
/// directly, and re-deriving them from a resolved dispersion curve would refit the Cauchy
/// fit for nothing. `crystal_system` and `optical_character` are stored as their plain text
/// (`""` for rows that predate them). `try_gem_material_from_custom_snapshot` reads them back,
/// and falls back to the sign of `birefringence_delta` for an empty or unknown name.
pub(super) fn custom_material_snapshot_for_save(
    design: &Design,
    extras: &crate::gui::editor::state::DesignFileExtras,
    db: &Arc<Mutex<Database>>,
) -> Result<Option<CustomMaterialSnapshot>, String> {
    if let Some(snapshot) = extras.embedded_material_for(design) {
        if matches!(
            pleochroma_cut_core::native::snapshot_color(&snapshot.snapshot),
            pleochroma_cut_core::native::SnapshotColor::EditedElsewhere(_)
        ) {
            return Err(format!(
                "Choose which saved color to keep for '{}' before saving.",
                snapshot.native_name
            ));
        }
        return Ok(Some(snapshot.snapshot.as_ref().clone()));
    }
    let Some(name) = design.material.name.as_deref() else {
        return Ok(None);
    };
    if built_in_refractive_index(name).is_some() {
        return Ok(None);
    }
    let guard = db.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let row = guard
        .get_custom_material(name)
        .map_err(|error| format!("The material '{name}' could not be read: {error}"))?
        .ok_or_else(|| {
            format!("Select an available material before saving. '{name}' is unavailable.")
        })?;
    let pattern = stored_pattern(&guard, &row.name)?;
    drop(guard);
    material_snapshot(&row.name, &library_material(&row), pattern.as_ref()).map(Some)
}

/// The data a file carries for the library material `name`, read from `db`; `None` when the
/// library holds none of that name.
///
/// # Errors
///
/// The row or its pattern cannot be read, or its optical data cannot be encoded.
pub(in crate::gui::editor) fn library_snapshot(
    db: &Database,
    name: &str,
) -> Result<Option<CustomMaterialSnapshot>, String> {
    let row = db
        .get_custom_material(name)
        .map_err(|error| format!("The material '{name}' could not be read: {error}"))?;
    let Some(row) = row else {
        return Ok(None);
    };
    let pattern = stored_pattern(db, &row.name)?;
    material_snapshot(&row.name, &library_material(&row), pattern.as_ref()).map(Some)
}

/// The color pattern a file carries for the library material `name`: its stored pattern, else
/// its stored color zones as one.
fn stored_pattern(db: &Database, name: &str) -> Result<Option<ColorPattern>, String> {
    let unreadable = |error: &dyn std::fmt::Display| {
        format!("The pattern for '{name}' could not be read: {error}")
    };
    let pattern =
        crate::gui::color_pattern::load_pattern(db, name).map_err(|error| unreadable(&error))?;
    if pattern.is_some() {
        return Ok(pattern);
    }
    db.load_material_zoning(name)
        .map_err(|error| unreadable(&error))?
        .map(|zones| stored_zones_pattern(name, &zones.zoned_json, zones.relative_to_stone))
        .transpose()
}

/// The text of `design`'s self-contained `.psdd` file: every tier in full plus
/// the custom-material snapshot, history trail, `[meta]` table and attachments
/// `extras` carries, and the printed proportions of the library row the design came
/// from. `draft` records that the design did not solve when it was saved.
///
/// # Errors
///
/// A ready-to-toast message: a `[meta]` value or an attachment the file format refuses
/// (a bad or repeated name, a total over the size limit), or a design the writer's checks
/// refuse (a version below what the content needs, a value out of range).
pub(super) fn design_file_text_remembering(
    design: &Design,
    printed_proportions: Option<&ExternalProportions>,
    extras: &DesignExtras<'_>,
    draft: bool,
    compat_color: &CompatColorMemo,
) -> Result<String, String> {
    design_to_string_remembering(design, printed_proportions, extras, draft, compat_color)
        .map_err(|e| e.to_string())
}

/// [`design_file_text_remembering`] for a design with no open document behind it.
#[cfg(test)]
pub(super) fn design_file_text(
    design: &Design,
    printed_proportions: Option<&ExternalProportions>,
    extras: &DesignExtras<'_>,
    draft: bool,
) -> Result<String, String> {
    let memo = CompatColorMemo::default();
    design_file_text_remembering(design, printed_proportions, extras, draft, &memo)
}

#[cfg(test)]
mod zone_tests {
    use super::*;
    use crate::gui::editor::state::EditorState;
    use pleochroma_cut_core::{
        material::pattern::decode_pattern, rough_plan::zoned_plan::encode_zoned,
    };
    use pleochroma_vault::{db::sqlite::CustomMaterialParams, model::zoning::MaterialZoningRow};

    /// Fails if a material stored with color zones and no pattern is saved as one color: the
    /// file must carry the zones as a pattern.
    #[test]
    fn zones_stored_without_a_pattern_reach_the_saved_file() {
        let zones = GemMaterial::by_name("Ametrine")
            .expect("a built-in")
            .zoning
            .expect("zoned");
        let vault = Database::new(Some(":memory:")).expect("an in-memory library");
        vault
            .save_custom_material(&CustomMaterialParams {
                name: "Zoned Quartz",
                refractive_index: 1.544,
                dispersion: 0.013,
                birefringence: 0.009,
                absorption_rgb: [0.0; 3],
                crystal_system: Some("Trigonal"),
                optical_character: Some("UniaxialPositive"),
                biaxial_delta_beta_alpha: None,
                per_axis_dispersion_json: None,
                specific_gravity: None,
                color_recipe_json: None,
                dispersion_model_json: None,
                absorption_bands_json: None,
                c_axis_tilt_deg: None,
                c_axis_azimuth_deg: None,
                c_axis_second_azimuth_deg: None,
                inclusion_families_json: None,
                structure_json: None,
                gem_data_json: None,
            })
            .expect("the material saves");
        vault
            .save_material_zoning(&MaterialZoningRow {
                material_name: "Zoned Quartz".to_owned(),
                relative_to_stone: false,
                version: 1,
                zoned_json: encode_zoned(&zones).expect("encodes"),
            })
            .expect("the zones save");
        let mut editor = EditorState::fresh();
        editor.design.material.name = Some("Zoned Quartz".to_owned());

        let snapshot = custom_material_snapshot_for_save(
            &editor.design,
            &editor.file_extras,
            &Arc::new(Mutex::new(vault)),
        )
        .expect("the snapshot is made")
        .expect("a custom material");

        let pattern = decode_pattern(snapshot.pattern.as_deref().expect("a pattern"))
            .expect("a readable pattern");
        assert_eq!(pattern.zones.len(), zones.zones.len());
    }
}
