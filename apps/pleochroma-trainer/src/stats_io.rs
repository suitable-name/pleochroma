//! File persistence and compatibility validation for run telemetry.

use std::io::{BufWriter, Write};
#[cfg(any(feature = "gui", test))]
use std::{fs::File, io::BufReader};

use super::TrainingRunStats;
#[cfg(any(feature = "gui", test))]
use super::{STATS_VERSION, observations};

/// Errors reading a stats file.
#[cfg(any(feature = "gui", test))]
#[derive(Debug)]
pub enum StatsError {
    /// The file could not be opened or read.
    Io(std::io::Error),
    /// The file is not valid stats JSON.
    Json(serde_json::Error),
    /// An observation has invalid attribution or counts.
    InvalidObservations,
    /// The file was written by an incompatible major version.
    Version {
        /// Version in the file.
        file: String,
        /// Version of this build.
        current: &'static str,
    },
}

#[cfg(any(feature = "gui", test))]
impl std::fmt::Display for StatsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "{e}"),
            Self::Json(e) => write!(f, "not a valid stats file: {e}"),
            Self::InvalidObservations => {
                f.write_str("invalid version or counts in run observations")
            }
            Self::Version { file, current } => write!(
                f,
                "stats file version {file} is not compatible with this build ({current})"
            ),
        }
    }
}

#[cfg(any(feature = "gui", test))]
impl std::error::Error for StatsError {}

#[cfg(any(feature = "gui", test))]
pub(super) fn major(version: &str) -> &str {
    version.split('.').next().unwrap_or(version)
}

impl TrainingRunStats {
    /// Writes the run statistics to `path` as pretty JSON (an existing file is replaced). The
    /// GUI worker takes a path from the file dialog, which need not be valid UTF-8.
    ///
    /// # Errors
    ///
    /// The I/O or serialization error, as [`std::io::Error`].
    pub fn save_to_path(&self, path: &std::path::Path) -> std::io::Result<()> {
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| std::path::Path::new("."));
        let mut temp = tempfile::NamedTempFile::new_in(parent)?;
        {
            let mut writer = BufWriter::new(temp.as_file_mut());
            serde_json::to_writer_pretty(&mut writer, self)?;
            writer.flush()?;
        }
        temp.as_file().sync_all()?;
        temp.persist(path).map_err(|error| error.error)?;
        Ok(())
    }

    /// Load run statistics from a JSON file on disk.
    ///
    /// # Errors
    ///
    /// [`StatsError`] for IO failures, invalid JSON, or a major-version mismatch.
    #[cfg(any(feature = "gui", test))]
    pub fn load_from_file(path: &str) -> Result<Self, StatsError> {
        let file = File::open(path).map_err(StatsError::Io)?;
        let stats: Self =
            serde_json::from_reader(BufReader::new(file)).map_err(StatsError::Json)?;
        if major(&stats.version) != major(STATS_VERSION) {
            return Err(StatsError::Version {
                file: stats.version,
                current: STATS_VERSION,
            });
        }
        let typed_without_ledger = stats.telemetry.is_none()
            && stats.metrics_history.iter().any(|point| {
                point.imitation_loss_availability.is_some()
                    || point.update_counts.is_some()
                    || point.update_generation.is_some()
            });
        if typed_without_ledger
            || stats.telemetry.as_ref().is_some_and(|telemetry| {
                !telemetry.valid(&stats.algo, stats.total_iterations)
                    || stats.metrics_history.iter().any(|point| {
                        let Some(availability) = point.imitation_loss_availability else {
                            return point.update_counts.is_some()
                                || point.update_generation.is_some();
                        };
                        let event = point
                            .update_of_iteration
                            .zip(point.update_generation)
                            .and_then(|identity| {
                                telemetry
                                    .updates
                                    .binary_search_by_key(&identity, |event| {
                                        (event.rollout, event.adam_generation)
                                    })
                                    .ok()
                                    .map(|index| &telemetry.updates[index])
                            });
                        event.map_or_else(
                            || {
                                point.update_of_iteration.is_some()
                                    || point.update_generation.is_some()
                                    || point.update_counts.is_some()
                                    || availability != observations::LossAvailability::NoUpdate
                            },
                            |event| {
                                availability != event.imitation_loss()
                                    || point.update_counts != event.counts()
                                    || availability.value().is_some_and(|loss| {
                                        loss.to_bits() != point.imitation_loss.to_bits()
                                    })
                            },
                        )
                    })
            })
        {
            return Err(StatsError::InvalidObservations);
        }
        Ok(stats)
    }
}
