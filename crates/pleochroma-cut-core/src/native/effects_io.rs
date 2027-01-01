//! Converts the render-physics parts of the design file: the inclusion and structure subtables
//! of `[render_effects]`, and a tier's surface columns.
//!
//! Everything here is written only when set, so a design that does not use the features keeps
//! its bytes. A name this build does not know (an inclusion preset, a pattern, a grade) reads as
//! "not set" for that part; the rest of the file still loads. The table the name came from is
//! kept on the design ([`super::UnknownFileKeys`]) and written back by a save while the design
//! still holds what was read from it: the `*_held_whole` functions say whether a table needs
//! keeping, the `*_to_write` functions pick between the kept table and the design's own value.

use crate::design::{
    Design, InclusionEffects, StructureEffects, SurfaceFinish, SurfaceGrade, TierSurface,
    effects_spec::{
        canonical_preset, pattern_from_word, sheen_from_word, sheen_word, silk_color_from_word,
        silk_color_word,
    },
    surface::DEFAULT_CUSTOM_RQ_NM,
};
use pleochroma_formats::native::{
    SurfaceColumns, SurfaceFacetTable,
    design::{InclusionEffectsTable, StructureEffectsTable},
};

/// The file table of an inclusion choice.
pub(super) fn inclusion_table(effects: &InclusionEffects) -> InclusionEffectsTable {
    InclusionEffectsTable {
        preset: effects.preset.to_owned(),
        density: effects.density,
        turn_deg: effects.turn_deg,
        sheen: effects.sheen.map(|sheen| sheen_word(sheen).to_owned()),
        color: effects.color.map(|color| silk_color_word(color).to_owned()),
        unknown: toml::Table::new(),
    }
}

/// The inclusion choice a file table states, `None` for a preset the catalogue does not have.
pub(super) fn inclusions_from_table(table: &InclusionEffectsTable) -> Option<InclusionEffects> {
    Some(
        InclusionEffects {
            preset: canonical_preset(&table.preset)?,
            density: table.density,
            turn_deg: table.turn_deg,
            sheen: table.sheen.as_deref().and_then(sheen_from_word),
            color: table.color.as_deref().and_then(silk_color_from_word),
        }
        .sanitised(),
    )
}

/// Whether the design reads all of `table`: no word this build does not know, no number it
/// brings into range and no unknown key, so that writing the design's value back gives `table`.
pub(super) fn inclusions_held_whole(table: &InclusionEffectsTable) -> bool {
    inclusions_from_table(table)
        .map(|effects| inclusion_table(&effects))
        .as_ref()
        == Some(table)
}

/// The `[render_effects.inclusions]` table a save writes for `effects`. `parked` is the table
/// the opened file held when this build could not read all of it: it is written back as read
/// while `effects` is still what was read from it, and only its unknown keys stay once the
/// inclusions have changed. Clearing inclusions that were readable clears the table.
pub(super) fn inclusions_to_write(
    effects: Option<&InclusionEffects>,
    parked: Option<&InclusionEffectsTable>,
) -> Option<InclusionEffectsTable> {
    let table = effects.map(inclusion_table);
    let Some(parked) = parked else {
        return table;
    };
    if inclusions_from_table(parked).as_ref() == effects {
        return Some(parked.clone());
    }
    table.map(|mut table| {
        table.unknown.clone_from(&parked.unknown);
        table
    })
}

/// The file table of a play-of-color choice.
pub(super) fn structure_table(effects: &StructureEffects) -> StructureEffectsTable {
    StructureEffectsTable {
        pattern: effects.pattern.label().to_owned(),
        seed: effects.seed,
        size: effects.size,
        color_low_nm: effects.color_low_nm,
        color_high_nm: effects.color_high_nm,
        purity: effects.purity,
        coverage: effects.coverage,
        unknown: toml::Table::new(),
    }
}

/// The play-of-color choice a file table states, `None` for a pattern this build does not know.
pub(super) fn structure_from_table(table: &StructureEffectsTable) -> Option<StructureEffects> {
    Some(
        StructureEffects {
            pattern: pattern_from_word(&table.pattern)?,
            seed: table.seed,
            size: table.size,
            color_low_nm: table.color_low_nm,
            color_high_nm: table.color_high_nm,
            purity: table.purity,
            coverage: table.coverage,
        }
        .sanitised(),
    )
}

/// Whether the design reads all of `table`; see [`inclusions_held_whole`].
pub(super) fn structure_held_whole(table: &StructureEffectsTable) -> bool {
    structure_from_table(table)
        .map(|effects| structure_table(&effects))
        .as_ref()
        == Some(table)
}

/// The `[render_effects.structure]` table a save writes for `effects`; see
/// [`inclusions_to_write`].
pub(super) fn structure_to_write(
    effects: Option<&StructureEffects>,
    parked: Option<&StructureEffectsTable>,
) -> Option<StructureEffectsTable> {
    let table = effects.map(structure_table);
    let Some(parked) = parked else {
        return table;
    };
    if structure_from_table(parked).as_ref() == effects {
        return Some(parked.clone());
    }
    table.map(|mut table| {
        table.unknown.clone_from(&parked.unknown);
        table
    })
}

/// The values of one finish as file columns: `(grade word, Rq, angle, anisotropy, no sweep,
/// ground alpha)`. The Rq and anisotropy are written for a Custom grade only.
type FinishColumns = (
    Option<String>,
    Option<f64>,
    Option<f64>,
    Option<f64>,
    bool,
    Option<f64>,
);

fn finish_columns(finish: &SurfaceFinish) -> FinishColumns {
    let custom = finish.grade == SurfaceGrade::Custom;
    (
        (finish.grade != SurfaceGrade::Ideal).then(|| finish.grade.label().to_owned()),
        custom.then_some(finish.rq_nm),
        finish.lap_deg,
        (custom && finish.aniso > 1.0).then_some(finish.aniso),
        finish.no_sweep,
        finish.ground_alpha,
    )
}

fn finish_from_columns(columns: &FinishColumns) -> SurfaceFinish {
    let (grade, rq_nm, lap_deg, aniso, no_sweep, ground_alpha) = columns;
    let grade = grade
        .as_deref()
        .and_then(SurfaceGrade::from_label)
        .unwrap_or(SurfaceGrade::Ideal);
    SurfaceFinish {
        grade,
        rq_nm: rq_nm.unwrap_or(if grade == SurfaceGrade::Custom {
            DEFAULT_CUSTOM_RQ_NM
        } else {
            0.0
        }),
        aniso: aniso.unwrap_or(1.0),
        lap_deg: *lap_deg,
        no_sweep: *no_sweep,
        ground_alpha: *ground_alpha,
    }
    .sanitised()
}

/// The surface columns of a tier record for `surface` (nothing written for `None`).
pub(super) fn surface_columns(surface: Option<&TierSurface>) -> SurfaceColumns {
    let Some(surface) = surface else {
        return SurfaceColumns::default();
    };
    let (grade, rq_nm, lap_deg, aniso, no_sweep, ground_alpha) = finish_columns(&surface.finish);
    SurfaceColumns {
        surface: grade,
        rq_nm,
        lap_deg,
        aniso,
        no_sweep,
        ground_alpha,
        facets: surface
            .facets
            .iter()
            .map(|(at, finish)| {
                let (grade, rq_nm, lap_deg, aniso, no_sweep, ground_alpha) = finish_columns(finish);
                SurfaceFacetTable {
                    at: *at,
                    surface: grade,
                    rq_nm,
                    lap_deg,
                    aniso,
                    no_sweep,
                    ground_alpha,
                    unknown: toml::Table::new(),
                }
            })
            .collect(),
    }
}

/// Whether the design reads all of `columns`: writing the surface it reads from them gives
/// `columns` again (no grade label this build does not know, no value brought into range).
pub(super) fn surface_columns_held_whole(columns: &SurfaceColumns, gear: f64) -> bool {
    surface_columns(tier_surface_from_columns(columns, gear).as_ref()) == *columns
}

/// The surface columns a save writes for a tier whose surface is `surface`. `parked` holds the
/// columns the opened file had for this tier when this build could not read all of them: they
/// are written back as read while `surface` is still what was read from them.
pub(super) fn surface_columns_to_write(
    surface: Option<&TierSurface>,
    parked: Option<&SurfaceColumns>,
    gear: f64,
) -> SurfaceColumns {
    match parked {
        Some(parked) if tier_surface_from_columns(parked, gear).as_ref() == surface => {
            parked.clone()
        }
        _ => surface_columns(surface),
    }
}

/// The surface a tier record's columns state on a wheel of `gear` teeth (a facet stored at the
/// gear and one stored at `0` are one facet), `None` when they state nothing.
pub(super) fn tier_surface_from_columns(
    columns: &SurfaceColumns,
    gear: f64,
) -> Option<TierSurface> {
    TierSurface {
        finish: finish_from_columns(&(
            columns.surface.clone(),
            columns.rq_nm,
            columns.lap_deg,
            columns.aniso,
            columns.no_sweep,
            columns.ground_alpha,
        )),
        facets: columns
            .facets
            .iter()
            .map(|facet| {
                (
                    facet.at,
                    finish_from_columns(&(
                        facet.surface.clone(),
                        facet.rq_nm,
                        facet.lap_deg,
                        facet.aniso,
                        facet.no_sweep,
                        facet.ground_alpha,
                    )),
                )
            })
            .collect(),
    }
    .normalised_on_gear(gear)
}

/// Restores `design.tier_surfaces` from `raw` (the tiers' surface columns, captured before the
/// file's `tiers` array was consumed), each entry keyed by the id its tier ended up with. A
/// tier whose columns state nothing is ideal, as is a file with no surface columns. Must run
/// after the tier ids are applied.
pub(super) fn apply_tier_surfaces(design: &mut Design, raw: &[SurfaceColumns]) {
    design.tier_surfaces.clear();
    let gear = f64::from(design.meta.gear_teeth_abs());
    for (columns, &id) in raw.iter().zip(&design.tier_ids) {
        if let Some(surface) = tier_surface_from_columns(columns, gear) {
            design.tier_surfaces.insert(id, surface);
        }
    }
}
