//! The background work over the whole library, and what it shares.
//!
//! Three batches compute one kind of result for many designs: [`preview`] the two preview pictures,
//! [`tilt`] the tilt curves, [`ri_range`] the range of refractive indices that work. They have the same
//! shape and stay separate modules, because their unit of work differs: one view of a design, the four
//! sweeps of a design, the poses of one range. [`regenerate_all`] is the question before a batch over
//! everything.
//!
//! What they share:
//! - [`batch_queue`]: the queue that local and remote lanes claim from;
//! - [`remote_dispatch`], [`remote_lanes_setting`], [`remote_backoff`], `remote_phases`: how many remote
//!   dispatchers run, the setting for it, the pause after failures, and the cancel and the deadline of
//!   one request;
//! - [`remote_peer`]: what a batch knows about its one coordinator;
//! - [`failures`]: why designs of a batch failed, for the summary line;
//! - [`catalogue_material`], [`material_choice`], [`stored_materials`]: the material a design is drawn
//!   and scored in, the comparison that picks one, and the library's materials read once per batch;
//! - [`frosting_scan`]: which stored results are missing or outdated;
//! - [`skipped_designs`]: the designs a batch leaves out, with the reason;
//! - [`design_tally`]: what became of each design, the counters and the summary line;
//! - `lanes`: the start of the lanes one by one, a lane that dies, and the words about both;
//! - [`preview_cache`]: the decoded pictures the design list draws;
//! - `batch_end`: how a batch ended, and the heading its dialog and the strip chip show;
//! - [`record_planes_with_frosting_for_batch`]: the geometry of a record.
//!
//! [`pattern_score`] is no library batch: it lets a render server score the final stage of a Design
//! Paths run.

mod batch_end;
pub mod batch_queue;
pub mod catalogue_material;
pub mod design_tally;
pub mod failures;
pub mod frosting_scan;
mod lanes;
pub mod material_choice;
pub mod pattern_score;
pub mod preview;
pub mod preview_cache;
pub mod regenerate_all;
pub mod remote_backoff;
pub mod remote_dispatch;
pub mod remote_lanes_setting;
pub mod remote_peer;
mod remote_phases;
pub mod ri_range;
#[cfg(test)]
pub(super) mod scripted_clock;
mod skipped_designs;
pub mod stored_materials;
#[cfg(test)]
pub(super) mod test_records;
#[cfg(test)]
pub(super) mod test_zoning;
pub mod tilt;

pub(in crate::gui) use batch_end::LibraryBatchEnd;

use crate::{
    LibraryBatchModel, MainWindow,
    gui::{
        editor::{CataloguePlanes, GeometryFidelity},
        messages::MessageKind,
        show_toast,
    },
};
use pleochroma_vault::{db::sqlite::Database, model::entry::FullDiagramRecord};
use slint::ComponentHandle;
use std::{
    collections::BTreeSet,
    sync::{Arc, Mutex, PoisonError, Weak},
};

/// The text of the chip of a hidden library batch of `kind` ("preview", "tilt" or "ri") that
/// runs, `""` for any other kind. The chip of a batch that is done shows its heading instead.
#[must_use]
fn batch_chip_text(kind: &str, completed: i32, total: i32) -> String {
    let name = match kind {
        "preview" => "Previews",
        "tilt" => "Tilt curves",
        "ri" => "RI ranges",
        _ => return String::new(),
    };
    format!("{name}: {completed} of {total}")
}

/// Answers `LibraryBatchModel.chip_text` for the chip of the status strip.
pub(in crate::gui) fn setup_library_batch_model(ui: &MainWindow) {
    ui.global::<LibraryBatchModel>()
        .on_chip_text(|kind, completed, total| batch_chip_text(&kind, completed, total).into());
}

/// Says the summary of a batch that ended while its dialog was `hidden`: an error when it could
/// not do its work, a warning when `designs_failed`, else a success message.
fn tell_hidden_end(
    ui: &MainWindow,
    hidden: bool,
    summary: &str,
    end: LibraryBatchEnd,
    designs_failed: bool,
) {
    if !hidden {
        return;
    }
    let kind = if end == LibraryBatchEnd::Failed {
        MessageKind::Error
    } else if designs_failed {
        MessageKind::Warning
    } else {
        MessageKind::Success
    };
    show_toast(ui, summary, kind);
}

/// "1 design", "12 designs".
#[must_use]
pub(in crate::gui) fn designs_text(count: usize) -> String {
    if count == 1 {
        "1 design".to_owned()
    } else {
        format!("{count} designs")
    }
}

/// Why a record has no geometry a batch may draw or measure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnusableGeometry {
    /// Neither the design file nor the angle table gives a plane.
    NoPlanes,
    /// The planes are not the designed stone; the sentence says why.
    Approximate(String),
}

/// What a batch engine renders or sweeps for `full` -- its facet planes, and with them
/// the material and stone size its design file records -- or the reason why there is no
/// geometry to use.
///
/// Resolved by `gui::editor::resolve_catalogue_planes`, the same function the
/// library detail view's 3D preview uses: the design file (`.asc`, else `.gem`,
/// else `.gcs`) first, the angle table only when the record has no usable design
/// file. A record that took the angle-table fallback is added to
/// `angle_table_entries` (a set, so a design resolved more than once -- two
/// preview views, or a remote attempt retried locally -- counts once), which the
/// batch's summary line reports.
///
/// The engines hand the result to [`catalogue_material::catalogue_material_checked`], which
/// decides the material and size the design is traced in.
///
/// The second value is the frosted planes of the stone: the ascending indices into the
/// returned planes that the design frosts
/// (`gui::editor::resolve_catalogue_planes_with_frosting`), the form
/// `bridge::preview_render::PreviewJob::frosted` takes so a traced preview renders the
/// frosted planes frosted, locally and on a remote worker. Empty for a polished design and
/// on the angle-table path.
///
/// All three batch engines resolve a record through this one function, so none can drop the
/// frosted list and render a frosted design polished.
///
/// # Errors
///
/// The reason why there is no geometry to use.
pub fn record_planes_with_frosting_for_batch(
    full: &FullDiagramRecord,
    angle_table_entries: &Mutex<BTreeSet<i64>>,
) -> Result<(CataloguePlanes, Vec<u32>), UnusableGeometry> {
    let (resolved, frosted) = crate::gui::editor::resolve_catalogue_planes_with_frosting(full);
    usable_geometry(resolved, frosted, full.entry_id, angle_table_entries)
}

/// Whether `resolved`'s planes may be drawn and measured; a design built from the angle table
/// is added to `angle_table_entries`.
fn usable_geometry(
    resolved: CataloguePlanes,
    frosted: Vec<u32>,
    entry_id: i64,
    angle_table_entries: &Mutex<BTreeSet<i64>>,
) -> Result<(CataloguePlanes, Vec<u32>), UnusableGeometry> {
    match resolved.fidelity() {
        GeometryFidelity::Approximate(reason) => {
            return Err(UnusableGeometry::Approximate(reason.to_owned()));
        }
        GeometryFidelity::Schedule => {
            angle_table_entries
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(entry_id);
        }
        GeometryFidelity::Measured => {}
    }
    if resolved.planes.is_empty() {
        return Err(UnusableGeometry::NoPlanes);
    }
    Ok((resolved, frosted))
}

/// How many designs [`record_planes_with_frosting_for_batch`] recorded in `angle_table_entries`.
#[must_use]
pub fn angle_table_count(angle_table_entries: &Mutex<BTreeSet<i64>>) -> usize {
    angle_table_entries
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .len()
}

/// The summary-line clause for `count` designs built from the angle table, empty
/// when there were none -- shared by the batches' summary lines.
#[must_use]
pub fn angle_table_summary(count: usize) -> String {
    if count == 0 {
        String::new()
    } else {
        format!(", {count} from the angle table (no usable design file)")
    }
}

/// The summary-line sentence for the first stored input that could not be read or written, empty
/// when there was none -- for the preview batch's summary line.
#[must_use]
pub fn unread_input_summary(sentence: Option<&str>) -> String {
    sentence.map_or_else(String::new, |sentence| {
        format!(" Not rendered or not saved: {sentence}.")
    })
}

/// The catalogue a background staleness scan reads, without a strong reference to the
/// window's shared database handle.
///
/// A scan runs on a thread of its own that no window joins. Holding the shared
/// `Arc<Mutex<Database>>` would keep the library handle (and its file) alive after its window
/// was let go, so a file-backed library is read through a dedicated read-only connection
/// opened in the scan thread; only a library without a file (the in-memory fallback, which
/// exists only inside the shared handle) is reached through a weak reference instead.
pub(super) enum ScanDb {
    /// The file the library's shared handle has open.
    File(String),
    /// A library without a file: the shared handle, weakly.
    Shared(Weak<Mutex<Database>>),
}

impl ScanDb {
    /// How a new thread reaches `db`, taking no strong reference to it.
    pub(super) fn of(db: &Arc<Mutex<Database>>) -> Self {
        crate::gui::db_path().map_or_else(|| Self::Shared(Arc::downgrade(db)), Self::File)
    }

    /// Runs `read` against the catalogue; `None` when the file cannot be opened or the
    /// shared handle's window is already gone.
    pub(super) fn read<T>(&self, read: impl FnOnce(&Database) -> T) -> Option<T> {
        match self {
            Self::File(path) => match Database::open_read_only(path) {
                Ok(db) => Some(read(&db)),
                Err(error) => {
                    tracing::warn!(
                        "could not open a read-only connection to the library for a scan: {error}"
                    );
                    None
                }
            },
            Self::Shared(shared) => {
                let shared = shared.upgrade()?;
                let guard = shared.lock().unwrap_or_else(PoisonError::into_inner);
                Some(read(&guard))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    /// The chip counts while the batch runs.
    #[test]
    fn the_chip_counts() {
        for (kind, completed, total, expected) in [
            ("preview", 120, 2103, "Previews: 120 of 2103"),
            ("tilt", 3, 10, "Tilt curves: 3 of 10"),
            ("ri", 0, 10, "RI ranges: 0 of 10"),
            ("x", 1, 2, ""),
        ] {
            assert_eq!(super::batch_chip_text(kind, completed, total), expected);
        }
    }

    #[test]
    fn the_designs_text_counts_one_and_many() {
        assert_eq!(super::designs_text(0), "0 designs");
        assert_eq!(super::designs_text(1), "1 design");
        assert_eq!(super::designs_text(12), "12 designs");
    }

    use super::{test_records::{angle_table_record, gem_record}, *};
    use crate::gui::editor::resolve_catalogue_planes;

    #[test]
    fn planes_are_usable_only_when_they_are_the_designed_stone() {
        let measured = resolve_catalogue_planes(&gem_record());
        let table = resolve_catalogue_planes(&angle_table_record());
        let answer = |planes: &CataloguePlanes| {
            let set = Mutex::new(BTreeSet::new());
            let got = usable_geometry(planes.clone(), vec![1, 4], 7, &set)
                .map(|(_, frosted)| frosted);
            (got, set.into_inner().expect("the set is not poisoned"))
        };
        let approximate = |reason: &str| Err(UnusableGeometry::Approximate(reason.to_owned()));

        assert_eq!(answer(&measured), (Ok(vec![1, 4]), BTreeSet::new()));
        assert_eq!(answer(&table), (Ok(vec![1, 4]), BTreeSet::from([7])));
        let concave = CataloguePlanes {
            concave_error: Some("the groove misses the stone".into()),
            ..measured.clone()
        };
        assert_eq!(
            answer(&concave),
            (approximate("the groove misses the stone"), BTreeSet::new())
        );
        let recovered = CataloguePlanes {
            recovery_notice: Some("Recovered from a crash".into()),
            ..measured.clone()
        };
        assert_eq!(answer(&recovered).0, approximate("Recovered from a crash"));
        let empty = CataloguePlanes {
            planes: Vec::new(),
            ..measured
        };
        assert_eq!(answer(&empty).0, Err(UnusableGeometry::NoPlanes));
    }
}
