//! What `calibrate-precision` runs over a library: its designs in ascending entry id, one design
//! prepared for rating, the refusal of paths that could replace a file, and the run over several
//! designs at once with its results in id order.

use super::{
    census::load::{design_from_record, open_library},
    metrics::stone::ScoredStone,
};
use crate::{load::Loaded, materials::Catalogue, outcome::CliError, stone::analyze};
use pleochroma::{geometry::meet_solver::SolvedTier, share_out::start_helper};
use pleochroma_cut_core::Design;
use pleochroma_editor::{
    material_lookup::{EditorMaterialLookup, StoneMaterial, resolve_stone_material},
    solve_policy::design_to_gpu_planes_from_solved,
};
use pleochroma_vault::{
    db::sqlite::{Database, DisplayFilters},
    model::{entry::FullDiagramRecord, filter::RangeFilter, material::CustomMaterialRow},
};
use std::{
    collections::BTreeMap,
    panic::{AssertUnwindSafe, catch_unwind},
    path::{Path, PathBuf},
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
};

/// A design that is ready to be rated.
pub(super) struct Prepared {
    pub(super) design: Design,
    pub(super) solved: Vec<SolvedTier>,
    pub(super) material: StoneMaterial,
}

impl Prepared {
    /// The stone as the figures rate it.
    ///
    /// # Errors
    ///
    /// A sentence when the solve does not fit the design.
    pub(super) fn stone(&self) -> Result<ScoredStone, String> {
        let planes = design_to_gpu_planes_from_solved(&self.design, &self.solved);
        let gem = self.material.rated(&self.design, &planes);
        ScoredStone::with_gem(&self.design, &self.solved, |_| gem).map_err(|error| error.message)
    }
}

/// Opens, solves and resolves the design of a library record. `rows` are the custom materials
/// of the library and `catalogue` the catalogue of them alone.
///
/// # Errors
///
/// The reason the design cannot be used.
pub(super) fn prepare(
    full: &FullDiagramRecord,
    rows: &[CustomMaterialRow],
    catalogue: &Catalogue,
) -> Result<Prepared, String> {
    let (design, loaded, _) = design_from_record(full)?;
    let from_file = loaded
        .as_ref()
        .map(Loaded::file_material)
        .transpose()
        .map_err(|error| error.message)?
        .flatten();
    let own;
    let catalogue = match from_file {
        Some(gem) => {
            own = Catalogue::from_rows(rows, Some(gem)).map_err(|error| error.message)?;
            &own
        }
        None => catalogue,
    };
    let solved = analyze(&design)
        .require_stone(&design)
        .map_err(|error| error.message)?
        .to_vec();
    let material = resolve_stone_material(
        &design.material,
        design.meta.refractive_index,
        &EditorMaterialLookup::new(catalogue.custom()),
    )
    .map_err(|problem| problem.sentence())?;
    Ok(Prepared {
        design,
        solved,
        material,
    })
}

/// The entry as the library reads it, or why it cannot.
pub(super) type Record = Result<Option<FullDiagramRecord>, String>;

/// The open library and what every design of it is resolved against.
pub(super) struct Source {
    database: Mutex<Database>,
    materials: Vec<CustomMaterialRow>,
    catalogue: Catalogue,
}

impl Source {
    /// Reads the entry `id` and measures it. A panic while measuring is what `failed` says, not
    /// the end of the run.
    pub(super) fn measure<T>(
        &self,
        id: i64,
        measure: impl FnOnce(Record, &[CustomMaterialRow], &Catalogue) -> T,
        failed: impl FnOnce() -> T,
    ) -> T {
        let record = self
            .database
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get_diagram_full(id)
            .map_err(|error| format!("{error:#}"));
        catch_unwind(AssertUnwindSafe(|| {
            measure(record, &self.materials, &self.catalogue)
        }))
        .unwrap_or_else(|_| failed())
    }
}

/// The library opened and the designs of one run.
pub(super) struct Listing {
    pub(super) source: Source,
    /// The entry ids of the run, ascending.
    pub(super) ids: Vec<i64>,
    /// How many designs the library has, whatever `--limit` says.
    pub(super) designs_in_library: usize,
}

/// The ids of the library in the order the designs are reported: ascending.
///
/// # Errors
///
/// [`CliError::design`] for an id listed twice, which would count a design twice.
pub(super) fn stable_ids(mut ids: Vec<i64>) -> Result<Vec<i64>, CliError> {
    ids.sort_unstable();
    if let Some([twice, _]) = ids.windows(2).find(|pair| pair[0] == pair[1]) {
        return Err(CliError::design(format!(
            "the library lists the entry id {twice} twice"
        )));
    }
    Ok(ids)
}

/// Opens the library at `path` read-only and lists its designs, only the first `limit` of them
/// when a limit is given.
///
/// # Errors
///
/// [`CliError::io`] for a library that cannot be opened or listed.
pub(super) fn open_listing(path: &Path, limit: Option<usize>) -> Result<Listing, CliError> {
    let database = open_library(path)?;
    let cannot = |what: &str, error: String| {
        CliError::io(format!(
            "cannot {what} of the design library {}: {error}",
            path.display()
        ))
    };
    let materials = database
        .get_custom_materials()
        .map_err(|error| cannot("read the materials", format!("{error:#}")))?;
    let catalogue = Catalogue::from_rows(&materials, None)?;
    let ids = database
        .matching_entry_ids(
            "",
            None,
            None,
            &RangeFilter::default(),
            DisplayFilters::default(),
        )
        .map_err(|error| cannot("list the designs", format!("{error:#}")))?;
    let mut ids = stable_ids(ids)?;
    let designs_in_library = ids.len();
    if let Some(limit) = limit {
        ids.truncate(limit);
    }
    Ok(Listing {
        source: Source {
            database: Mutex::new(database),
            materials,
            catalogue,
        },
        ids,
        designs_in_library,
    })
}

/// The words a closing note adds for a run `--limit` cut short; empty for a whole run.
pub(super) fn limit_note(limit: Option<usize>, designs_in_library: usize) -> String {
    limit.map_or_else(String::new, |limit| {
        format!(
            "; the run was limited by --limit {limit}, the library has {designs_in_library} designs"
        )
    })
}

/// Measures every id on `workers` threads and hands the results to `take` in the order of
/// `ids`. An error of `take` ends the run.
///
/// A worker the system refuses is missing; without any, this thread measures the designs itself,
/// one after the other.
///
/// # Errors
///
/// The first error of `take`.
pub(super) fn in_id_order<T: Send>(
    ids: &[i64],
    workers: usize,
    measure: impl Fn(i64) -> T + Sync,
    mut take: impl FnMut(i64, T) -> Result<(), CliError>,
) -> Result<(), CliError> {
    let next = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        // Inside the scope, so that leaving it early closes the channel and the workers stop.
        let (send, receive) = mpsc::channel::<(usize, T)>();
        let mut started = 0_usize;
        for _ in 0..workers.clamp(1, ids.len().max(1)) {
            let send = send.clone();
            let (measure, next) = (&measure, &next);
            let worker = start_helper(scope, move || {
                loop {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    let Some(&id) = ids.get(index) else {
                        break;
                    };
                    if send.send((index, measure(id))).is_err() {
                        break;
                    }
                }
            });
            if worker.is_err() {
                break;
            }
            started += 1;
        }
        drop(send);
        if started == 0 {
            return ids.iter().try_for_each(|&id| take(id, measure(id)));
        }
        // Results arrive as they finish; they are taken up in id order.
        let mut waiting = BTreeMap::new();
        let mut taken = 0;
        for (index, result) in receive {
            waiting.insert(index, result);
            while let Some(result) = waiting.remove(&taken) {
                take(ids[taken], result)?;
                taken += 1;
            }
        }
        Ok(())
    })
}

/// The folder `path` is in, `.` for a bare file name.
fn folder_of(path: &Path) -> &Path {
    path.parent()
        .filter(|folder| !folder.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}

/// Refuses an `--out` path that could replace a file, the library among them, or could not be
/// written after the run.
///
/// A file that exists is refused whatever its spelling, so no other name of the library (a
/// relative path, a link) can be written over. The files the library keeps beside itself may not
/// exist yet and are refused by name.
///
/// # Errors
///
/// [`CliError::io`] naming the flag, the path and what is wrong with it.
pub(super) fn check_out_path(library: &Path, out: &Path) -> Result<(), CliError> {
    let refused = |why: &str| Err(CliError::io(format!("--out {}: {why}", out.display())));
    if out.file_name().is_none() {
        return refused("this is not a file name");
    }
    if out.symlink_metadata().is_ok() {
        return refused("the file exists; name a file that does not");
    }
    if !folder_of(out).is_dir() {
        return refused("its folder does not exist");
    }
    if is_a_library_file(library, out) {
        return refused("the library itself uses a file of this name");
    }
    Ok(())
}

/// Whether `out` names the library `library` or a file SQLite keeps beside it.
fn is_a_library_file(library: &Path, out: &Path) -> bool {
    let library: PathBuf = library
        .canonicalize()
        .unwrap_or_else(|_| library.to_path_buf());
    let folder = |path: &Path| folder_of(path).canonicalize().ok();
    // Case and trailing dots or blanks do not tell names apart on every file system.
    let name = |path: &Path| {
        path.file_name().map(|name| {
            name.to_string_lossy()
                .trim_end_matches(['.', ' '])
                .to_lowercase()
        })
    };
    let (Some(kept), Some(wanted)) = (name(&library), name(out)) else {
        return false;
    };
    folder(&library).is_some_and(|found| folder(out) == Some(found))
        && ["", "-wal", "-shm", "-journal"]
            .iter()
            .any(|suffix| wanted == format!("{kept}{suffix}"))
}

#[cfg(test)]
mod tests {
    use super::in_id_order;
    use crate::outcome::CliError;
    use pleochroma::share_out::refuse_helpers;
    use std::{
        collections::HashSet,
        sync::{Mutex, PoisonError},
        thread::{self, ThreadId},
    };

    /// The ids of the run, in the order they are listed.
    const IDS: [i64; 5] = [40, 10, 30, 20, 50];

    #[test]
    fn designs_are_measured_in_order_without_a_worker() {
        let rows: [(&[i64], usize, Option<usize>); 5] = [
            (&IDS, 3, None),
            (&IDS, 3, Some(1)),
            (&IDS, 3, Some(0)),
            (&IDS, 0, None),
            (&[], 3, None),
        ];
        for (ids, workers, granted) in rows {
            let guard = granted.map(refuse_helpers);
            let threads = Mutex::new(HashSet::<ThreadId>::new());
            let mut taken = Vec::new();
            let measure = |id: i64| {
                threads
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .insert(thread::current().id());
                2 * id
            };
            let ended = in_id_order(ids, workers, measure, |id, value| {
                taken.push((id, value));
                Ok(())
            });
            assert_eq!(ended, Ok(()), "{workers} workers, {granted:?}");
            let expected: Vec<(i64, i64)> = ids.iter().map(|&id| (id, 2 * id)).collect();
            assert_eq!(taken, expected, "{workers} workers, {granted:?}");
            if let Some(guard) = &guard {
                // The first refusal ends the starting.
                assert_eq!(guard.refused(), usize::from(!ids.is_empty()), "{granted:?}");
            }
            if granted == Some(0) {
                let threads = threads.into_inner().unwrap_or_else(PoisonError::into_inner);
                assert_eq!(threads, HashSet::from([thread::current().id()]));
            }
        }
    }

    #[test]
    fn an_error_of_take_ends_the_run_with_and_without_workers() {
        for granted in [None, Some(0)] {
            let _guard = granted.map(refuse_helpers);
            let measured = Mutex::new(0_usize);
            let mut taken = 0;
            let measure = |id: i64| {
                *measured.lock().unwrap_or_else(PoisonError::into_inner) += 1;
                id
            };
            let ended = in_id_order(&IDS, 3, measure, |_, _| {
                taken += 1;
                if taken == 2 {
                    Err(CliError::design("full"))
                } else {
                    Ok(())
                }
            });
            assert_eq!(ended, Err(CliError::design("full")), "{granted:?}");
            assert_eq!(taken, 2, "{granted:?}");
            if granted == Some(0) {
                let measured = *measured.lock().unwrap_or_else(PoisonError::into_inner);
                assert_eq!(measured, 2);
            }
        }
    }
}
