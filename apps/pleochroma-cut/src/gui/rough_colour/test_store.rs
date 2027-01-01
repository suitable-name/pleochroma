//! Fixtures of the rough color tests: one zoning, one stone, one library, and the writers the
//! application uses.
//!
//! A color is written the way Accept writes it (against a revision read just before), a stone is
//! adopted by staging and committing, and a legacy render-job row is written as the old builds
//! left it.

use super::store::{
    AdoptRequest, photos_of_rows, save_rough_colour_if_unchanged, stage_adoption,
    view_photo_rows,
};
use glam::DVec3;
use pleochroma::optics::{
    absorption::{AbsorptionBand, AbsorptionTensor},
    materials::GemMaterial,
    zoning::{Zone, ZoneAbsorption, ZoneShape, ZonedAbsorption},
};
use pleochroma_cut_core::rough_plan::{
    Axis, CutOrder, CutPlan, PlacedStone, RoughLayout,
    fit::StonePose,
    photometry::ResampledImage,
    zoned_plan::{RoughColour, ZONING_FORMAT_VERSION, encode_zoned, make_relative},
};
use pleochroma_vault::{
    db::sqlite::{CustomMaterialParams, Database},
    model::zoning::{
        MaterialZoningRow, PoseWrite, RoughColourPhotoRow, RoughColourRow, StonePoseChoiceRow,
    },
};
use std::{path::PathBuf, sync::Mutex};

/// An empty library in memory.
///
/// # Panics
///
/// The library cannot be created.
#[must_use]
pub fn memory_library() -> Database {
    Database::new(Some(":memory:")).expect("in-memory vault")
}

/// One isotropic absorption band of `peak` per millimeter at `center_nm`.
#[must_use]
pub fn absorber(center_nm: f32, peak: f32) -> ZoneAbsorption {
    ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(vec![AbsorptionBand::new(
        center_nm, 40.0, peak,
    )]))
}

/// A pale rind with a red rod along x through (y, z) = (-3, 0), 3 mm in radius.
#[must_use]
pub fn watermelon() -> ZonedAbsorption {
    let mut zoned = ZonedAbsorption::new(absorber(480.0, 0.05));
    zoned.zones.push(Zone {
        shape: ZoneShape::CoaxialCylinder {
            axis_point: DVec3::new(0.0, -3.0, 0.0),
            axis_dir: DVec3::X,
            r_in: 0.0,
            r_out: 3.0,
        },
        absorption: absorber(600.0, 0.9),
    });
    zoned
}

/// A 6 mm cube stone centered at `center_mm` in the identity pose, table facing +y.
#[must_use]
pub const fn stone_at(center_mm: [f64; 3]) -> PlacedStone {
    PlacedStone {
        entry_id: 1,
        piece_origin_mm: [-3.0; 3],
        piece_size_mm: [6.0; 3],
        stone_size_mm: [6.0; 3],
        table_axis: Axis::Y,
        carat: 1.0,
        volume_mm3: 100.0,
        pose: StonePose {
            center_mm,
            axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            mm_per_unit: 1.0,
        },
    }
}

/// A result of `stones`.
#[must_use]
pub const fn layout_of(stones: Vec<PlacedStone>, exact_fit: bool) -> RoughLayout {
    RoughLayout {
        cut_order: CutOrder::Xyz,
        stones,
        cut_plan: CutPlan { slabs: Vec::new() },
        total_carat: 1.0,
        total_volume_mm3: 100.0,
        yield_fraction: 0.5,
        exact_fit,
    }
}

/// A library file in a temporary folder with one saved plan and no color.
pub struct LibraryFile {
    /// The library file.
    pub path: PathBuf,
    /// The saved plan's id.
    pub plan: i64,
    /// Removes the folder when the fixture is dropped.
    _folder: tempfile::TempDir,
}

impl LibraryFile {
    /// Creates the folder, the library and the plan.
    ///
    /// # Panics
    ///
    /// The folder, the library or the plan cannot be created.
    #[must_use]
    pub fn new() -> Self {
        let folder = tempfile::tempdir().expect("a folder");
        let path = folder.path().join("library.sqlite");
        let db = Database::new(path.to_str()).expect("a library");
        let plan = db.save_rough_plan("Plan", 1, "{}", "s", 1).expect("a plan");
        Self {
            path,
            plan,
            _folder: folder,
        }
    }

    /// Another connection to the library.
    ///
    /// # Panics
    ///
    /// The library cannot be opened.
    #[must_use]
    pub fn open(&self) -> Database {
        Database::new(self.path.to_str()).expect("a connection")
    }

    /// A connection as a window holds it.
    #[must_use]
    pub fn window(&self) -> Mutex<Database> {
        Mutex::new(self.open())
    }
}

impl Default for LibraryFile {
    fn default() -> Self {
        Self::new()
    }
}

/// Stores a plain custom material called `name`.
///
/// # Panics
///
/// The vault fails.
pub fn save_custom(db: &Database, name: &str) {
    db.save_custom_material(&CustomMaterialParams {
        name,
        refractive_index: 1.74,
        dispersion: 0.02,
        birefringence: 0.0,
        absorption_rgb: [0.0; 3],
        crystal_system: None,
        optical_character: None,
        biaxial_delta_beta_alpha: None,
        per_axis_dispersion_json: None,
        specific_gravity: Some(4.0),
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
    .expect("the material is stored");
}

/// Stores the zones of custom material `name` in millimeters.
///
/// # Panics
///
/// The zones do not validate, or the vault fails.
pub fn store_zones(db: &Database, name: &str, zoning: &ZonedAbsorption) {
    store_zone_row(db, name, zoning, false);
}

/// Stores the zones of custom material `name` relative to the stone's width: `zoning_mm` is the
/// geometry for a stone `stone_width_mm` wide, stored as that of a stone one unit wide.
///
/// # Panics
///
/// The width is not positive, the zones do not validate, or the vault fails.
pub fn store_relative_zones(
    db: &Database,
    name: &str,
    zoning_mm: &ZonedAbsorption,
    stone_width_mm: f64,
) {
    let unit = make_relative(zoning_mm, stone_width_mm).expect("a positive stone width");
    store_zone_row(db, name, &unit, true);
}

/// Stores `zoning` as it is, as the row of custom material `name`: with `relative_to_stone` the
/// geometry is that of a stone one unit wide.
///
/// # Panics
///
/// The zones do not validate, or the vault fails.
pub fn store_zone_row(
    db: &Database,
    name: &str,
    zoning: &ZonedAbsorption,
    relative_to_stone: bool,
) {
    db.save_material_zoning(&MaterialZoningRow {
        material_name: name.to_owned(),
        zoned_json: encode_zoned(zoning).expect("valid zones"),
        relative_to_stone,
        version: ZONING_FORMAT_VERSION,
    })
    .expect("the zones are stored");
}

/// Stores `colour` and the photos of `views` as an Accept does.
///
/// # Panics
///
/// The vault fails, or the write is refused.
pub fn save_colour(
    db: &Database,
    plan_id: i64,
    colour: &RoughColour,
    views: &[(u32, &ResampledImage)],
) {
    let expected = db.colour_revision(plan_id).expect("a revision");
    let written = save_rough_colour_if_unchanged(db, plan_id, colour, views, &expected)
        .expect("the color is stored");
    assert!(written.is_some(), "nothing wrote in between");
}

/// The cached image of view `view`, read and decoded as the wizard's restore does; `None` when
/// the view is not cached.
///
/// # Panics
///
/// The vault fails or the cached blobs are damaged.
pub fn cached_photo(db: &Database, plan_id: i64, view: u32) -> Option<ResampledImage> {
    let rows = view_photo_rows(db, plan_id, view).expect("the rows read");
    photos_of_rows(view, &rows).expect("the rows decode")
}

/// Stores the vault rows of a color and its photos through the checked writer.
///
/// # Panics
///
/// The vault fails, or the write is refused.
pub fn save_rows(db: &Database, row: &RoughColourRow, photos: &[RoughColourPhotoRow]) {
    let expected = db.colour_revision(row.plan_id).expect("a revision");
    let written = db
        .replace_rough_colour_if_unchanged(row, photos, &expected)
        .expect("the rows are stored");
    assert!(written.is_some(), "nothing wrote in between");
}

/// Stores the color wizard's pose of the stones of result `layout_index` (`poses[i]` is stone
/// `i`'s) with the checked write the pose job commits through.
///
/// # Panics
///
/// The vault fails or the write is refused.
pub fn save_wizard_poses(db: &Database, plan_id: i64, layout_index: u32, poses: &[u8]) {
    let choices: Vec<StonePoseChoiceRow> = (0_u32..)
        .zip(poses)
        .map(|(stone_index, &pose)| StonePoseChoiceRow {
            layout_index,
            stone_index,
            pose,
        })
        .collect();
    let expected = db.pose_revision(plan_id).expect("a revision");
    let best_color = poses.iter().any(|pose| *pose != 0);
    let stored = db
        .set_stone_pose_choices_if_unchanged(plan_id, &expected, &choices, best_color, &|| true)
        .expect("the poses are stored");
    assert_eq!(stored, PoseWrite::Stored, "nothing wrote in between");
}

/// The side-table zones an older build kept for queued job `job_id`, which the job queue still
/// reads.
///
/// # Panics
///
/// `material` has no zones, or the vault fails.
pub fn save_legacy_job_zoning(db: &Database, job_id: i64, material: &GemMaterial) {
    let zoning = material.zoning.as_ref().expect("a zoned material");
    let text = encode_zoned(zoning).expect("valid zones");
    db.save_render_job_zoning(job_id, ZONING_FORMAT_VERSION, &text)
        .expect("the legacy row is stored");
}

/// Adopts one stone: [`stage_adoption`] and its commit. Returns the material's name and
/// whether it replaced an earlier color.
///
/// # Errors
///
/// As [`stage_adoption`] and `StagedAdoption::commit`.
pub fn adopt_stone(db: &Database, request: &AdoptRequest<'_>) -> anyhow::Result<(String, bool)> {
    let staged = stage_adoption(db, request)?;
    staged.commit(db)?;
    Ok((staged.material_name().to_owned(), staged.replaces()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::rough_colour::store::{load_material_zoning, load_rough_colour};
    use pleochroma_cut_core::rough_plan::zoned_plan::{PoseGoal, choose_pose};

    #[test]
    fn the_fixture_writers_store_what_the_program_reads() {
        let db = memory_library();
        store_zones(&db, "Fixed", &watermelon());
        store_relative_zones(&db, "Scaled", &watermelon(), 6.0);

        let fixed = load_material_zoning(&db, "Fixed")
            .expect("read")
            .expect("stored");
        assert_eq!(fixed.zoning, watermelon());
        assert!(!fixed.relative_to_stone);

        let scaled = load_material_zoning(&db, "Scaled")
            .expect("read")
            .expect("stored");
        assert!(scaled.relative_to_stone);
        let ZoneShape::CoaxialCylinder { r_out, .. } = scaled.zoning.zones[0].shape else {
            panic!("the rod is a cylinder");
        };
        assert!((r_out - 0.5).abs() < 1e-9, "{r_out}");
    }

    #[test]
    fn the_shared_zoning_has_a_core_that_a_turn_can_show() {
        watermelon().validate().expect("a usable zoning");
        let stone = stone_at([0.0; 3]);
        let goal = PoseGoal::MostOfZone(1);
        assert_eq!(choose_pose(&watermelon(), &stone, false, goal), 1);
        assert_eq!(choose_pose(&watermelon(), &stone, true, goal), 0);
        let layout = layout_of(vec![stone_at([0.0; 3]); 2], false);
        assert_eq!(layout.stones.len(), 2);
        assert!(!layout.exact_fit);
        assert_eq!(layout.cut_plan.slabs, [] as [pleochroma_cut_core::rough_plan::SlabCut; 0]);
    }

    #[test]
    fn the_library_fixture_is_one_file_for_every_window() {
        let library = LibraryFile::new();
        let db = library.open();
        assert!(
            db.get_saved_rough_plan(library.plan)
                .expect("read")
                .is_some()
        );
        let window = library.window();
        assert!(
            load_rough_colour(&window.lock().expect("vault"), library.plan)
                .expect("read")
                .is_none()
        );
        let colour = RoughColour {
            zoned: watermelon(),
            fit_json: "{}".to_owned(),
            version: ZONING_FORMAT_VERSION,
            created: 1,
        };
        save_colour(&db, library.plan, &colour, &[]);
        assert_eq!(
            load_rough_colour(&window.lock().expect("vault"), library.plan).expect("read"),
            Some(colour)
        );
        let path = library.path.clone();
        drop(window);
        drop(db);
        drop(library);
        assert!(!path.exists());
    }
}
