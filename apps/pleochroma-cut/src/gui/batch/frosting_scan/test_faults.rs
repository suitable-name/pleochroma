//! A file-backed library with a stored preview pair and curve set, and faults of the side
//! tables their fingerprints are made from.

use crate::gui::batch::{
    frosting_scan::{CurveInputs, RenderInputs},
    stored_materials::StoredMaterials,
    test_records::{design_file_text, flat_curves, store_design_file},
};
use pleochroma::optics::chromophore::{
    ChromophoreCatalogue, ColorRecipe, ResolvedBands, resolve,
};
use pleochroma_cut_core::material::{ColorMode, MaterialSelection};
use pleochroma_vault::{
    db::sqlite::{CustomMaterialParams, Database},
    model::{
        preview::{PreviewAxis, PreviewMaterialSource},
        surface_finish::{StoredSurfaceFinish, StoredSurfaceGrade, StoredTierSurface},
        zoning::MaterialPatternRow,
    },
};
use rusqlite::{Connection, types::Value};
use std::sync::{Mutex, PoisonError};

/// The custom material of the library's one design.
const MATERIAL: &str = "Fault Garnet";

/// The row of [`MATERIAL`] with the default crystal axis `axis` (tilt and azimuth) and the color
/// recipe `recipe`.
fn material(axis: Option<(f32, f32)>, recipe: Option<&str>) -> CustomMaterialParams<'_> {
    CustomMaterialParams {
        name: MATERIAL,
        refractive_index: 1.74,
        dispersion: 0.02,
        birefringence: 0.0,
        absorption_rgb: [0.0; 3],
        crystal_system: None,
        optical_character: None,
        biaxial_delta_beta_alpha: None,
        per_axis_dispersion_json: None,
        specific_gravity: None,
        color_recipe_json: recipe,
        dispersion_model_json: None,
        absorption_bands_json: None,
        c_axis_tilt_deg: axis.map(|(tilt, _)| tilt),
        c_axis_azimuth_deg: axis.map(|(_, azimuth)| azimuth),
        c_axis_second_azimuth_deg: None,
        inclusion_families_json: None,
        structure_json: None,
        gem_data_json: None,
    }
}

/// The stored text of a chromium color recipe.
fn chromium_recipe() -> String {
    let catalogue = ChromophoreCatalogue::global();
    let mut recipe = ColorRecipe::new("corundum", catalogue.data_version);
    recipe.set_amount("Cr", 0.3);
    let (tensor, _) = resolve(&recipe, catalogue).expect("the recipe resolves");
    recipe.resolved_bands = ResolvedBands::from_tensor(&tensor);
    ColorMode::physics(recipe, [0.0; 3])
        .try_to_json()
        .expect("the recipe serializes")
}

/// One stored input beside a design's row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SideInput {
    Frosting,
    DesignAxis,
    TierFinish,
    EdgeAbrasion,
    Inclusions,
    MaterialRow,
    ColorRecipe,
    Zones,
    Pattern,
}

impl SideInput {
    /// Every input of the digest.
    pub const ALL: [Self; 9] = [
        Self::Frosting,
        Self::DesignAxis,
        Self::TierFinish,
        Self::EdgeAbrasion,
        Self::Inclusions,
        Self::MaterialRow,
        Self::ColorRecipe,
        Self::Zones,
        Self::Pattern,
    ];

    /// The effects drawn on a picture: no input of the curves.
    pub const EFFECTS: [Self; 3] = [Self::TierFinish, Self::EdgeAbrasion, Self::Inclusions];

    /// The inputs of the curves, in the order of [`Self::ALL`].
    pub const CURVES: [Self; 6] = [
        Self::Frosting,
        Self::DesignAxis,
        Self::MaterialRow,
        Self::ColorRecipe,
        Self::Zones,
        Self::Pattern,
    ];

    /// Whether the input belongs to the material, which a batch takes from its launch snapshot.
    pub const fn is_material(self) -> bool {
        matches!(self, Self::MaterialRow | Self::ColorRecipe | Self::Zones | Self::Pattern)
    }

    /// The words a refusal names the input with when it cannot be read.
    pub const fn named(self) -> &'static str {
        match self {
            Self::Frosting => "the frosting could not be read",
            Self::DesignAxis => "the crystal axis could not be read",
            // One read gives the tiers' finish and the abraded edge.
            Self::TierFinish | Self::EdgeAbrasion => "the surface finish could not be read",
            Self::Inclusions => "the inclusion effects could not be read",
            Self::MaterialRow | Self::ColorRecipe => "the custom material 'Fault Garnet'",
            Self::Zones => "the color zones of 'Fault Garnet'",
            Self::Pattern => "the Color Pattern of 'Fault Garnet'",
        }
    }

    /// The statements that replace the input's table by one its read cannot use.
    const fn breaking_sql(self) -> &'static str {
        match self {
            Self::Frosting => {
                "DROP TABLE diagram_frosting; CREATE TABLE diagram_frosting (entry_id INTEGER);"
            }
            Self::Zones => {
                "DROP TABLE material_zoning; CREATE TABLE material_zoning (material_name TEXT);"
            }
            Self::DesignAxis => {
                "DROP TABLE diagram_preview_axes; \
                 CREATE TABLE diagram_preview_axes (entry_id INTEGER);"
            }
            Self::MaterialRow | Self::ColorRecipe => {
                "DROP TABLE custom_gem_materials; CREATE TABLE custom_gem_materials (name TEXT);"
            }
            Self::TierFinish => {
                "DROP TABLE diagram_surface_finish; \
                 CREATE TABLE diagram_surface_finish (entry_id INTEGER);"
            }
            Self::EdgeAbrasion => {
                "DROP TABLE diagram_edge_abrasion; \
                 CREATE TABLE diagram_edge_abrasion (entry_id INTEGER);"
            }
            Self::Pattern => {
                "DROP TABLE material_pattern; CREATE TABLE material_pattern (material_name TEXT);"
            }
            Self::Inclusions => {
                "DROP TABLE diagram_inclusion_effects; \
                 CREATE TABLE diagram_inclusion_effects (entry_id INTEGER);"
            }
        }
    }
}

/// A library on disk holding one design in a custom material, with no side-table rows.
pub struct Library {
    pub db: Mutex<Database>,
    pub entry_id: i64,
    /// The library's materials as a launch reads them.
    pub materials: StoredMaterials,
    /// A second connection: it changes and breaks tables without moving the row's stamp.
    raw: Connection,
    _folder: tempfile::TempDir,
}

impl Library {
    /// The library, with a preview pair and a curve set already stored for the design.
    pub fn with_prior_results() -> Self {
        let folder = tempfile::tempdir().expect("a temporary folder");
        let path = folder.path().join("vault.sqlite");
        let db = Database::new(Some(path.to_str().expect("a UTF-8 path"))).expect("opens");
        db.save_custom_material(&material(None, None))
            .expect("the material saves");
        let materials = StoredMaterials::read_from(&db).expect("the materials read");
        let selection = MaterialSelection {
            name: Some(MATERIAL.to_string()),
            ..MaterialSelection::none()
        };
        let text = design_file_text(selection, Some(9.0), None);
        let entry_id = store_design_file(&db, "faulted.psdd", text.into_bytes());
        db.set_preview_material(
            entry_id,
            MATERIAL,
            Some(9.0),
            PreviewMaterialSource::DesignFile,
        )
        .expect("the material state stores");
        let stamp = db.entry_updated_at(entry_id).expect("the stamp reads");
        assert!(
            db.save_preview_images(
                entry_id,
                Some(b"prior-front".as_slice()),
                Some(b"prior-top".as_slice()),
                1,
                "prior-preview",
                stamp,
            )
            .expect("the images save")
        );
        assert!(
            db.save_tilt_curves(
                entry_id,
                &flat_curves(1.0),
                1,
                "prior-curves",
                pleochroma_vault::model::tilt_curves::TILT_FIGURE_MODEL,
                stamp,
            )
            .expect("the curves save")
        );
        let raw = Connection::open(&path).expect("a second connection opens");
        raw.execute_batch("PRAGMA foreign_keys = OFF;")
            .expect("the pragma applies");
        Self {
            db: Mutex::new(db),
            entry_id,
            materials,
            raw,
            _folder: folder,
        }
    }

    /// Writes a readable value into `input`, which the launch found absent.
    pub fn change(&self, input: SideInput) {
        let id = self.entry_id;
        let db = || self.db.lock().unwrap_or_else(PoisonError::into_inner);
        match input {
            SideInput::Frosting => self.raw_batch(&format!(
                "INSERT INTO diagram_frosting (entry_id, tier, facet_slots) VALUES ({id}, 1, '');"
            )),
            SideInput::Zones => self.raw_batch(
                "INSERT INTO material_zoning (material_name, relative_to_stone, version, \
                 zoned_json) VALUES ('Fault Garnet', 0, 1, '{}');",
            ),
            SideInput::DesignAxis => db()
                .set_preview_axis(
                    id,
                    Some(PreviewAxis {
                        tilt_deg: 30.0,
                        azimuth_deg: 120.0,
                        second_deg: None,
                    }),
                )
                .expect("the axis stores"),
            SideInput::MaterialRow => db()
                .save_custom_material(&material(Some((30.0, 120.0)), None))
                .expect("the material saves"),
            SideInput::ColorRecipe => {
                let recipe = chromium_recipe();
                db().save_custom_material(&material(None, Some(&recipe)))
                    .expect("the material saves");
            }
            SideInput::Pattern => db()
                .save_material_pattern(&MaterialPatternRow {
                    material_name: MATERIAL.into(),
                    version: 1,
                    pattern_json: "{}".into(),
                })
                .expect("the pattern stores"),
            SideInput::TierFinish => {
                let finish = StoredSurfaceFinish {
                    tiers: vec![StoredTierSurface {
                        tier: 1,
                        grade: StoredSurfaceGrade {
                            surface: Some("Commercial".to_string()),
                            ..StoredSurfaceGrade::default()
                        },
                        facets: Vec::new(),
                    }],
                    edge: None,
                };
                db().set_diagram_surface_finish(id, &finish)
                    .expect("the finish stores");
            }
            SideInput::EdgeAbrasion => self.raw_batch(&format!(
                "INSERT INTO diagram_edge_abrasion (entry_id, width, alpha, halo_rq_nm) \
                 VALUES ({id}, 0.2, 0.5, 100.0);"
            )),
            SideInput::Inclusions => db()
                .set_diagram_inclusion_effects(id, Some("silk"))
                .expect("the choice stores"),
        }
    }

    /// Makes the read of `input` fail.
    pub fn make_unreadable(&self, input: SideInput) {
        self.raw_batch(input.breaking_sql());
    }

    /// Makes the read of the design's persisted material state fail; the stored pictures stay.
    pub fn make_material_unreadable(&self) {
        self.raw_batch(&format!(
            "UPDATE diagram_previews SET preview_girdle_mm = 'unreadable' WHERE entry_id = {};",
            self.entry_id
        ));
    }

    /// The design's stored pictures, curves, fingerprints and stamps.
    pub fn stored(&self) -> Vec<Value> {
        let mut values = self.row(
            "SELECT preview_front, preview_top, preview_generated_at, params_fingerprint \
             FROM diagram_previews WHERE entry_id = ?1",
        );
        values.extend(self.row(
            "SELECT curves, params_fingerprint, generated_at \
             FROM diagram_tilt_curves WHERE entry_id = ?1",
        ));
        values.extend(self.row("SELECT updated_at FROM diagram_entries WHERE id = ?1"));
        values
    }

    fn row(&self, sql: &str) -> Vec<Value> {
        self.raw
            .query_row(sql, [self.entry_id], |row| {
                (0..row.as_ref().column_count())
                    .map(|column| row.get(column))
                    .collect()
            })
            .expect("the stored row reads")
    }

    fn raw_batch(&self, sql: &str) {
        self.raw.execute_batch(sql).expect("the statements run");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The cases of each field of `inputs`, in the order of the fields. The fields are taken
    /// apart without a rest pattern, so a new input needs a case here to compile.
    fn cases_of(inputs: &RenderInputs) -> [&'static [SideInput]; 4] {
        let RenderInputs {
            curves:
                CurveInputs {
                    frosting: _,
                    axis: _,
                    optics: _,
                },
            effects: _,
        } = inputs;
        [
            &[SideInput::Frosting],
            &[SideInput::DesignAxis],
            &[
                SideInput::MaterialRow,
                SideInput::ColorRecipe,
                SideInput::Zones,
                SideInput::Pattern,
            ],
            &SideInput::EFFECTS,
        ]
    }

    #[test]
    fn every_stored_input_has_a_fault_case() {
        let cases = cases_of(&RenderInputs::default());
        let mut listed = cases.concat();
        listed.sort_by_key(|input| SideInput::ALL.iter().position(|other| other == input));
        assert_eq!(listed, SideInput::ALL);

        let mut split = [&SideInput::CURVES[..], &SideInput::EFFECTS[..]].concat();
        split.sort_by_key(|input| SideInput::ALL.iter().position(|other| other == input));
        assert_eq!(split, SideInput::ALL);

        for input in SideInput::ALL {
            assert_eq!(input.is_material(), cases[2].contains(&input), "{input:?}");
            let library = Library::with_prior_results();
            let read = || {
                let db = library.db.lock().unwrap_or_else(PoisonError::into_inner);
                let machine = pleochroma::optics::raytracer::surface::FacetingMachine::DEFAULT;
                let picture =
                    RenderInputs::read(&db, library.entry_id, Some(MATERIAL), &machine)
                        .expect("the inputs read");
                let curves = CurveInputs::read(&db, library.entry_id, Some(MATERIAL))
                    .expect("the inputs read");
                drop(db);
                (picture, curves)
            };
            let (before, curves_before) = read();
            library.change(input);
            let (after, curves_after) = read();
            let differs = [
                before.curves.frosting != after.curves.frosting,
                before.curves.axis != after.curves.axis,
                before.curves.optics != after.curves.optics,
                before.effects != after.effects,
            ];
            let expected: [bool; 4] = std::array::from_fn(|field| cases[field].contains(&input));
            assert_eq!(differs, expected, "{input:?}");
            assert_ne!(before, after, "{input:?}");
            assert_eq!(
                curves_before != curves_after,
                SideInput::CURVES.contains(&input),
                "{input:?}"
            );
        }
    }
}
