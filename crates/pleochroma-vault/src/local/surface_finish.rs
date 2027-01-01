//! The surface finish a design file states, in the form the library stores
//! (`diagram_surface_finish`, `diagram_edge_abrasion`; see `crate::model::surface_finish`).
//!
//! Read from the file's tiers (`surface`, `surface_rq_nm`, `surface_lap_deg`, `surface_aniso`,
//! `surface_no_sweep`, `ground_alpha`, `surface_facets`) and from its `[render_effects]`
//! (`edge_abrasion_*`). A file that sets none of them reads as the default, empty finish.
//!
//! A facet entry names the slot whose index is the same wheel position on the file's gear: a
//! position at the gear is the position 0.

#[cfg(feature = "sqlite")]
use crate::model::frosting::StoredTierFrosting;
use crate::model::surface_finish::{
    StoredEdgeAbrasion, StoredSurfaceFinish, StoredSurfaceGrade, StoredTierSurface,
};
#[cfg(any(feature = "sqlite", test))]
use pleochroma_formats::native::SAME_INDEX_EPSILON;
use pleochroma_formats::native::{
    SurfaceFacetTable, TierTable, design::DesignFile, same_wheel_position,
};

#[cfg(feature = "sqlite")]
use super::native_design::frosting_of_with;
use super::native_design::parse_document;

/// The grade a tier's own keys state.
fn tier_grade(tier: &TierTable) -> StoredSurfaceGrade {
    StoredSurfaceGrade {
        surface: tier.surface.clone(),
        rq_nm: tier.surface_rq_nm,
        lap_deg: tier.surface_lap_deg,
        aniso: tier.surface_aniso,
        no_sweep: tier.surface_no_sweep,
        ground_alpha: tier.ground_alpha,
    }
}

/// The grade a facet entry states (an entry with nothing set is the ideal polish).
fn facet_grade(facet: &SurfaceFacetTable) -> StoredSurfaceGrade {
    StoredSurfaceGrade {
        surface: facet.surface.clone(),
        rq_nm: facet.rq_nm,
        lap_deg: facet.lap_deg,
        aniso: facet.aniso,
        no_sweep: facet.no_sweep,
        ground_alpha: facet.ground_alpha,
    }
}

/// How a file's facet position is matched to a slot of the tier's `indices`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WheelMatch {
    /// The editor's rule: the same position on the file's gear, where a position at the gear
    /// is the position `0` ([`same_wheel_position`]).
    OnGear,
    /// The mapping before the gear was applied (plain `|a - b| < SAME_INDEX_EPSILON`). Used
    /// only by the repair migration (`Database::migrate_gear_twin_facets`), to recognise the
    /// rows that mapping stored and that nobody has edited since.
    #[cfg(any(feature = "sqlite", test))]
    Exact,
}

impl WheelMatch {
    /// Whether the positions `a` and `b` are one facet on a wheel of `gear` teeth.
    pub fn same(self, a: f64, b: f64, gear: f64) -> bool {
        match self {
            Self::OnGear => same_wheel_position(a, b, gear),
            #[cfg(any(feature = "sqlite", test))]
            Self::Exact => (a - b).abs() < SAME_INDEX_EPSILON,
        }
    }
}

/// The surface of tier `tier`, with each facet entry named by its slot in the tier's `indices`
/// on a wheel of `gear` teeth. An entry whose position is none of the tier's `indices` names
/// nothing and is dropped.
///
/// With [`WheelMatch::OnGear`] the entries are ordered by position (stable) before they are
/// stored, so that when two land on one slot the larger position wins, as in the editor's
/// `normalised_on_gear` (the entry at the gear beats the one at `0`). [`WheelMatch::Exact`]
/// keeps the file's order, as the mapping did before the gear was applied.
fn tier_surface(
    position: u32,
    tier: &TierTable,
    gear: f64,
    matching: WheelMatch,
) -> StoredTierSurface {
    let indices = tier.indices.as_deref().unwrap_or_default();
    let mut named: Vec<(f64, u32, StoredSurfaceGrade)> = tier
        .surface_facets
        .iter()
        .filter_map(|facet| {
            let slot = indices
                .iter()
                .position(|&index| matching.same(index, facet.at, gear))?;
            Some((facet.at, u32::try_from(slot).ok()?, facet_grade(facet)))
        })
        .collect();
    if matching == WheelMatch::OnGear {
        named.sort_by(|a, b| a.0.total_cmp(&b.0));
    }
    StoredTierSurface {
        tier: position,
        grade: tier_grade(tier),
        facets: named
            .into_iter()
            .map(|(_, slot, grade)| (slot, grade))
            .collect(),
    }
}

/// The gear of `file`'s wheel as the comparison wants it.
fn gear_of(file: &DesignFile) -> f64 {
    f64::from(file.schedule.gear_teeth.unsigned_abs())
}

/// The surface finish `file` states: its tiers' grades by schedule position, and the edge
/// abrasion of its render effects. Empty for a file that states none.
#[must_use]
pub fn surface_finish_of(file: &DesignFile) -> StoredSurfaceFinish {
    surface_finish_with(file, WheelMatch::OnGear)
}

/// [`surface_finish_of`] with the wheel rule chosen.
fn surface_finish_with(file: &DesignFile, matching: WheelMatch) -> StoredSurfaceFinish {
    let gear = gear_of(file);
    let tiers = file
        .tiers
        .iter()
        .enumerate()
        .filter_map(|(position, tier)| {
            Some(tier_surface(
                u32::try_from(position).ok()?,
                tier,
                gear,
                matching,
            ))
        })
        .collect();
    let edge = file
        .render_effects
        .as_ref()
        .map(|effects| StoredEdgeAbrasion {
            width: effects.edge_abrasion_width,
            alpha: effects.edge_abrasion_alpha,
            halo_rq_nm: effects.edge_abrasion_halo_rq_nm,
        });
    StoredSurfaceFinish { tiers, edge }.normalised()
}

/// The surface finish a stored design file states, as [`surface_finish_of`] reads it.
///
/// The bytes are a `.psdd` file; empty for bytes that are not a readable
/// design file. Used to backfill the finish tables and to follow a mirrored design's
/// attached file.
#[must_use]
pub fn surface_finish_of_bytes(bytes: &[u8]) -> StoredSurfaceFinish {
    parse_document(bytes).map_or_default(|file| surface_finish_of(&file))
}

/// The finish and frosting rows of one design file, mapped by both wheel rules.
///
/// `legacy_*` is what a build that compared positions without the gear stored, `fixed_*` what
/// is stored now. For `Database::migrate_gear_twin_facets`, which repairs the rows of designs
/// where the two differ and nobody has edited the rows since the import.
#[cfg(feature = "sqlite")]
#[derive(Debug, Clone, PartialEq)]
pub struct GearTwinRows {
    /// The finish as the pre-gear mapping stored it.
    pub legacy_finish: StoredSurfaceFinish,
    /// The finish as the mapping stores it now.
    pub fixed_finish: StoredSurfaceFinish,
    /// The frosting as the pre-gear mapping stored it.
    pub legacy_frosting: Vec<StoredTierFrosting>,
    /// The frosting as the mapping stores it now.
    pub fixed_frosting: Vec<StoredTierFrosting>,
}

/// Both mappings of the design file `bytes`; `None` for bytes that are not a readable design
/// file.
#[cfg(feature = "sqlite")]
#[must_use]
pub fn gear_twin_rows(bytes: &[u8]) -> Option<GearTwinRows> {
    let file = parse_document(bytes)?;
    Some(GearTwinRows {
        legacy_finish: surface_finish_with(&file, WheelMatch::Exact),
        fixed_finish: surface_finish_with(&file, WheelMatch::OnGear),
        legacy_frosting: frosting_of_with(&file, WheelMatch::Exact),
        fixed_frosting: frosting_of_with(&file, WheelMatch::OnGear),
    })
}

#[cfg(test)]
pub mod tests {
    use super::{
        super::native_design::tests::{design_file_of as file_of, sample_tier},
        *,
    };
    use pleochroma_formats::native::{SurfaceColumns, design};

    /// A tier at 41 degrees with four indices, the one every test here builds on.
    fn tier(name: &str) -> TierTable {
        sample_tier(name, 41.0)
    }

    fn commercial() -> SurfaceColumns {
        SurfaceColumns {
            surface: Some("Commercial".to_string()),
            ..SurfaceColumns::default()
        }
    }

    /// The text of a one-tier design file whose tier has a Commercial finish and whose render
    /// effects abrade the edges (`surface_set`), or of a plain one (not), for the vault's
    /// migration and storage tests (so only with the `sqlite` feature).
    #[cfg(feature = "sqlite")]
    pub fn surface_design_text(surface_set: bool) -> String {
        let mut file = file_of(vec![if surface_set {
            tier("C1").with_surface(commercial())
        } else {
            tier("C1")
        }]);
        if surface_set {
            file = file.with_render_effects(design::RenderEffectsTable {
                edge_abrasion_width: 0.02,
                edge_abrasion_alpha: 0.3,
                ..design::RenderEffectsTable::default()
            });
        }
        design::to_string(&file).expect("serializes")
    }

    #[test]
    fn a_file_without_surface_keys_states_no_finish() {
        let file = file_of(vec![tier("P1"), tier("C1")]);
        assert!(surface_finish_of(&file).is_empty());
        let text = design::to_string(&file).expect("serializes");
        assert!(surface_finish_of_bytes(text.as_bytes()).is_empty());
        assert!(surface_finish_of_bytes(b"not a design").is_empty());
        assert!(surface_finish_of_bytes(&[0xFF, 0xFE]).is_empty());
    }

    #[test]
    fn tiers_and_facets_are_read_by_position_and_slot() {
        let facets = vec![
            SurfaceFacetTable {
                at: 48.0,
                surface: Some("Fine".to_string()),
                ..SurfaceFacetTable::default()
            },
            // Restores the ideal polish on one facet.
            SurfaceFacetTable {
                at: 24.0,
                ..SurfaceFacetTable::default()
            },
            // Names no facet of the tier: dropped.
            SurfaceFacetTable {
                at: 13.0,
                surface: Some("Mirror".to_string()),
                ..SurfaceFacetTable::default()
            },
        ];
        let file = file_of(vec![
            tier("P1"),
            tier("C1").with_surface(SurfaceColumns {
                facets,
                ..commercial()
            }),
            tier("C2").with_surface(SurfaceColumns {
                surface: Some("Custom".to_string()),
                rq_nm: Some(3.5),
                lap_deg: Some(90.0),
                aniso: Some(2.0),
                no_sweep: true,
                ..SurfaceColumns::default()
            }),
        ]);
        let finish = surface_finish_of(&file);
        assert_eq!(finish.edge, None);
        assert_eq!(finish.tiers.len(), 2);

        let c1 = &finish.tiers[0];
        assert_eq!(c1.tier, 1);
        assert_eq!(c1.grade.surface.as_deref(), Some("Commercial"));
        assert_eq!(
            c1.facets,
            vec![
                (1, StoredSurfaceGrade::default()),
                (
                    2,
                    StoredSurfaceGrade {
                        surface: Some("Fine".to_string()),
                        ..StoredSurfaceGrade::default()
                    }
                ),
            ]
        );

        let c2 = &finish.tiers[1];
        assert_eq!(c2.tier, 2);
        assert_eq!(c2.grade.rq_nm, Some(3.5));
        assert_eq!(c2.grade.lap_deg, Some(90.0));
        assert_eq!(c2.grade.aniso, Some(2.0));
        assert!(c2.grade.no_sweep);
    }

    fn facet_at(at: f64, surface: &str) -> SurfaceFacetTable {
        SurfaceFacetTable {
            at,
            surface: Some(surface.to_string()),
            ..SurfaceFacetTable::default()
        }
    }

    fn graded(surface: &str) -> StoredSurfaceGrade {
        StoredSurfaceGrade {
            surface: Some(surface.to_string()),
            ..StoredSurfaceGrade::default()
        }
    }

    /// An entry named by the gear twin of an index (96 for
    /// the zero tooth of a 96 gear) keeps its slot instead of being dropped.
    #[test]
    fn a_facet_named_by_the_gear_twin_of_an_index_keeps_its_slot() {
        let file = file_of(vec![tier("C1").with_surface(SurfaceColumns {
            facets: vec![facet_at(96.0, "Commercial")],
            ..SurfaceColumns::default()
        })]);
        let finish = surface_finish_of(&file);
        assert_eq!(finish.tiers.len(), 1);
        assert_eq!(finish.tiers[0].facets, vec![(0, graded("Commercial"))]);
        // The mapping before the gear dropped it.
        assert!(surface_finish_with(&file, WheelMatch::Exact).is_empty());
    }

    /// Two entries on one wheel position keep the one at the
    /// gear, the winner of the editor's `normalised_on_gear`, whatever their order in the file.
    #[test]
    fn two_entries_on_one_wheel_position_keep_the_one_at_the_gear() {
        for entries in [
            vec![facet_at(0.0, "Fine"), facet_at(96.0, "Commercial")],
            vec![facet_at(96.0, "Commercial"), facet_at(0.0, "Fine")],
        ] {
            let file = file_of(vec![tier("C1").with_surface(SurfaceColumns {
                facets: entries,
                ..SurfaceColumns::default()
            })]);
            let finish = surface_finish_of(&file);
            assert_eq!(finish.tiers[0].facets, vec![(0, graded("Commercial"))]);
        }
    }

    #[test]
    fn the_finish_survives_the_file_text() {
        let file = file_of(vec![tier("C1").with_surface(commercial())]);
        let text = design::to_string(&file).expect("serializes");
        assert_eq!(
            surface_finish_of_bytes(text.as_bytes()),
            surface_finish_of(&file)
        );
        assert!(!surface_finish_of_bytes(text.as_bytes()).is_empty());
    }
}
