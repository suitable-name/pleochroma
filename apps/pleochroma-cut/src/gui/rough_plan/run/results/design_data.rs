//! What the library holds about the designs of a result list: their extents, tilt curves,
//! preview materials and front pictures, with the rough's geometry. It is read once per list and
//! kept with it, so a refresh of the rows opens no library connection.

use super::super::{shown::ShownPlan, stages};
use crate::gui::{
    background::run_parts,
    batch::batch_queue::local_lane_count,
    rough_plan::{
        format::{DesignData, effective_id},
        metrics::{ModelGeometry, decode_preview_pixels},
    },
};
use pleochroma_vault::db::sqlite::Database;
use slint::{Rgba8Pixel, SharedPixelBuffer};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Mutex,
};
use tracing::warn;

/// The decoded library previews by entry id.
pub(super) type Previews = BTreeMap<i64, SharedPixelBuffer<Rgba8Pixel>>;

/// What the rows of one list are formatted from. A re-fit or a turn keeps the designs, so it
/// holds for every refresh.
#[derive(Default)]
pub(in crate::gui::rough_plan) struct ListData {
    /// Extents, curves and preview materials of the designs.
    pub(super) designs: DesignData,
    /// The front pictures of the designs.
    pub(super) previews: Previews,
    /// The modelled rough, if it can be measured.
    pub(super) geometry: Option<ModelGeometry>,
}

impl ListData {
    /// Reads the data of the designs of `plan` and measures its rough.
    pub(super) fn load(db: &Mutex<Database>, plan: &ShownPlan) -> Self {
        let (designs, previews) =
            load_design_data(crate::gui::reader_path().as_deref(), db, &used_ids(plan));
        let geometry = plan.plan_model.as_ref().and_then(ModelGeometry::of);
        Self {
            designs,
            previews,
            geometry,
        }
    }
}

/// The entry ids whose previews, curves and extents the rows need.
fn used_ids(plan: &ShownPlan) -> BTreeSet<i64> {
    plan.layouts
        .iter()
        .flat_map(|layout| layout.stones.iter())
        .filter_map(|stone| effective_id(&plan.statuses, stone.entry_id))
        .collect()
}

/// Decodes the front preview PNGs on up to `local_lane_count()` lanes. A preview
/// that does not decode is left out.
pub(super) fn decode_fronts(fronts: &[(i64, Vec<u8>)]) -> Previews {
    decoded_with(fronts, decode_preview_pixels)
}

/// [`decode_fronts`] with the decoder given. A decoder that breaks down costs the pictures of
/// this list and no row.
pub(super) fn decoded_with(
    fronts: &[(i64, Vec<u8>)],
    decode: impl Fn(&[u8]) -> Option<SharedPixelBuffer<Rgba8Pixel>> + Sync,
) -> Previews {
    let lanes = local_lane_count().min(fronts.len()).max(1);
    let chunk = fronts.len().div_ceil(lanes).max(1);
    run_parts("rough-plan-fronts", fronts.len().div_ceil(chunk), |n| {
        stages::lower_thread_priority();
        fronts
            .chunks(chunk)
            .nth(n)
            .into_iter()
            .flatten()
            .filter_map(|(id, bytes)| decode(bytes).map(|pixels| (*id, pixels)))
            .collect::<Vec<_>>()
    })
    .map_or_else(
        |text| {
            warn!("Rough planner: the preview pictures could not be decoded: {text}");
            Previews::new()
        },
        |parts| parts.into_iter().flatten().collect(),
    )
}

/// Loads the extents, tilt curves, preview materials and decoded front previews of `ids`.
///
/// The reads (the front image alone, not the top one) go through a connection of their own to
/// `read_path`, so the shared lock is not taken once per design; the previews are decoded after
/// the last read, on several threads.
fn load_design_data(
    read_path: Option<&str>,
    db: &Mutex<Database>,
    ids: &BTreeSet<i64>,
) -> (DesignData, Previews) {
    let read = Database::with_read_connection_for(read_path, db, |library| {
        library.in_read_snapshot(|library| read_design_rows(library, ids))
    });
    let (data, fronts) = read.unwrap_or_else(|e| {
        warn!("Rough planner: could not read the design data: {e}");
        (DesignData::default(), Vec::new())
    });
    (data, decode_fronts(&fronts))
}

/// The rows of [`load_design_data`], the front previews still encoded.
///
/// The stored tilt curves are those of the current figure model (the vault reads a row of
/// another as no curves, so a card says "not generated yet").
fn read_design_rows(db: &Database, ids: &BTreeSet<i64>) -> (DesignData, Vec<(i64, Vec<u8>)>) {
    let list: Vec<i64> = ids.iter().copied().collect();
    let mut data = DesignData::default();
    match db.solid_extents_for(&list) {
        Ok(rows) => {
            data.extents = rows
                .into_iter()
                .filter_map(|(id, row)| row.extents.map(|extents| (id, extents)))
                .collect();
        }
        Err(e) => warn!("Rough planner: could not read the design extents: {e}"),
    }

    let mut fronts = Vec::new();
    for &id in ids {
        if let Ok(Some(material)) = db.get_preview_material(id) {
            data.materials.insert(id, material);
        }
        if let Ok(Some(front)) = db.get_front_preview(id) {
            fronts.push((id, front));
        }
        if let Ok(Some(curves)) = db.get_tilt_curves(id) {
            data.curves.insert(id, curves);
        }
    }
    (data, fronts)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::gui::rough_plan::{
        format::{RowContext, group_rows},
        saved::fixtures::sample_layout,
    };
    use pleochroma_cut_core::rough_plan::PlanSettings;
    use pleochroma_vault::model::{
        entry::FacetingDiagramEntry,
        solid_extents::{SolidExtents, SolidExtentsSource},
        tilt_curves::{
            AxisTiltCurves, TILT_CURVE_AXIS_COUNT, TILT_CURVE_POINTS_PER_AXIS, TILT_FIGURE_MODEL,
            TiltPerformanceCurves,
        },
    };

    /// The designs 1 and 2 (those of the fixture layout) with stored curves of the figure models
    /// `models`.
    fn library_of(models: [u32; 2]) -> Database {
        let db = Database::new(Some(":memory:")).expect("opens");
        let flat = [40.0; TILT_CURVE_POINTS_PER_AXIS];
        let curves = TiltPerformanceCurves {
            axes: [AxisTiltCurves {
                brilliance_pct: flat,
                extinction_pct: flat,
                windowing_pct: flat,
            }; TILT_CURVE_AXIS_COUNT],
        };
        let saved: Vec<i64> = ["current", "older"]
            .iter()
            .map(|title| {
                db.save_diagram_entry(
                    &FacetingDiagramEntry {
                        title: (*title).to_owned(),
                        url: format!("local://{title}.asc"),
                        design_id: String::new(),
                    },
                    "local-import",
                )
                .expect("entry saved")
            })
            .collect();
        assert_eq!(saved, [1, 2]);
        for (id, model) in [1, 2].into_iter().zip(models) {
            let revision = db.entry_updated_at(id).expect("reads");
            assert!(
                db.save_tilt_curves(id, &curves, 1, "fp", model, revision)
                    .expect("stores")
            );
        }
        db
    }

    /// A library with the designs of the fixture layout, both with curves of the current figure
    /// model.
    pub(in super::super) fn library_with_curves() -> Mutex<Database> {
        Mutex::new(library_of([TILT_FIGURE_MODEL; 2]))
    }

    /// The design library's lock: the data of the shown designs is read through a connection of
    /// its own, so it arrives while another holder keeps the shared lock. It fails (no answer
    /// while the lock is held) when the rows are read through the handle.
    #[test]
    fn the_design_data_is_read_without_the_library_lock() {
        let dir = tempfile::tempdir().expect("a temporary folder");
        let path = dir.path().join("library.sqlite");
        let path = path.to_str().expect("a UTF-8 path");
        let library = Database::new(Some(path)).expect("opens");
        let id = library
            .save_diagram_entry(
                &FacetingDiagramEntry {
                    title: "Shown".to_owned(),
                    url: "local://shown.asc".to_owned(),
                    design_id: String::new(),
                },
                "local-import",
            )
            .expect("entry saved");
        let extents = SolidExtents {
            width_caliper: 1.0,
            length_caliper: 1.5,
            width_axis: 1.0,
            length_axis: 1.5,
            height: 0.7,
            volume: 0.9,
        };
        library
            .save_solid_extents_and_hull(
                id,
                Some(extents),
                SolidExtentsSource::DesignFile,
                None,
                1,
            )
            .expect("stored");
        let db = Mutex::new(library);
        let ids = BTreeSet::from([id]);
        let expected = BTreeMap::from([(id, extents)]);

        let found = crate::gui::answer_while_locked(&db, || {
            load_design_data(Some(path), &db, &ids).0.extents
        });
        assert_eq!(found, Some(expected.clone()));
        // Control: the same rows through the shared handle.
        assert_eq!(load_design_data(None, &db, &ids).0.extents, expected);
    }

    /// A design whose stored curves are of an older figure model shows "not generated yet" on
    /// its card; a design with current curves shows its figures. Fails when the card reads stored
    /// numbers of another model than it shows.
    #[test]
    fn a_design_with_outdated_curves_shows_not_generated_yet() {
        // The fixture layout cuts the designs 1 and 2.
        let db = library_of([TILT_FIGURE_MODEL, 1]);
        let ids = BTreeSet::from([1, 2]);
        let optics = || -> Vec<(i32, String)> {
            let (designs, _) = read_design_rows(&db, &ids);
            let empty = BTreeMap::new();
            let settings = PlanSettings::default();
            let ctx = RowContext {
                titles: &empty,
                statuses: &BTreeMap::new(),
                shapes: &BTreeMap::new(),
                settings: &settings,
                weighed_ct: None,
                model: None,
                rough_extents: None,
                designs: &designs,
            };
            let mut lines: Vec<(i32, String)> = group_rows(&sample_layout(), &ctx)
                .into_iter()
                .map(|group| {
                    let line = group
                        .metrics
                        .iter()
                        .find(|(label, _)| label == "Optics")
                        .map(|(_, value)| value.clone())
                        .expect("every group has an Optics line");
                    (group.entry_id, line)
                })
                .collect();
            lines.sort();
            lines
        };
        let shown = optics();
        assert_ne!(shown[0].1, "not generated yet", "{shown:?}");
        assert_eq!(shown[1], (2, "not generated yet".to_owned()));
    }
}
