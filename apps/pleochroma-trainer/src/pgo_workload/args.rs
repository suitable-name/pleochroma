//! Hidden profiling options, independent of ordinary training configuration.

use std::{
    error::Error,
    fmt, fs, io,
    num::ParseIntError,
    path::{Path, PathBuf},
};

use serde::Serialize;

pub(super) const HELP: &str = "\
Trainer profiling workload (internal build tooling)

USAGE:
  pleochroma-trainer-cli --pgo --db PATH --output-dir NEW_DIRECTORY [OPTIONS]

  --device cuda|cpu|gpu       Actual training backend (default: cuda)
  --workers N                Rollout slots, 1-1024 (default: 4)
  --batch-size N             Steps per rollout, 16-4096 (default: 32)
  --mini-batch N             Update rows, 8-1024, at most batch size (default: 16)
  --iterations N             Iterations per case, 2-1000000 (default: 2)
  --validation-designs N     Held-out designs, 1-64 (default: 1)
  --max-tiers N              Design tier cap, 1-128 (default: 128)
  --design-dir PATH          Also load authored/native designs
  --full-fidelity            Profile Full training/validation (much slower)
  --help                    Show this internal help

Runs four actual CLI training cases and their recovery continuations. Outputs must
go to a new directory. Work is finite, but has no wall-clock deadline. Compiler
instrumentation environment is inherited by children. No existing run is resumed.
";

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Device {
    Cpu,
    Cuda,
    Gpu,
}

impl Device {
    pub(super) const fn argument(self) -> &'static str {
        match self {
            Self::Cpu => "cpu",
            Self::Cuda => "cuda",
            Self::Gpu => "gpu",
        }
    }

    pub(super) const fn label(self) -> &'static str {
        match self {
            Self::Cpu => crate::runner::CPU_LABEL,
            Self::Cuda => crate::runner::CUDA_LABEL,
            Self::Gpu => crate::runner::GPU_LABEL,
        }
    }
}

#[derive(Debug, Serialize)]
pub(super) struct Config {
    pub(super) db: PathBuf,
    pub(super) output_dir: PathBuf,
    pub(super) device: Device,
    pub(super) design_dir: Option<PathBuf>,
    pub(super) workers: usize,
    pub(super) batch_size: usize,
    pub(super) mini_batch: usize,
    pub(super) iterations: usize,
    pub(super) validation_designs: usize,
    pub(super) max_tiers: usize,
    pub(super) full_fidelity: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            db: PathBuf::new(),
            output_dir: PathBuf::new(),
            device: Device::Cuda,
            design_dir: None,
            workers: 4,
            batch_size: 32,
            mini_batch: 16,
            iterations: 2,
            validation_designs: 1,
            max_tiers: 128,
            full_fidelity: false,
        }
    }
}

#[derive(Debug)]
pub(super) struct OptionError {
    flag: String,
    reason: OptionErrorKind,
}

#[derive(Debug)]
enum OptionErrorKind {
    Unknown,
    MissingValue,
    Required,
    Device,
    Number(ParseIntError),
    Range { low: usize, high: usize },
    MiniBatchTooLarge,
    StepCountOverflow,
}

impl OptionError {
    fn new(flag: &str, reason: OptionErrorKind) -> Self {
        Self {
            flag: flag.to_owned(),
            reason,
        }
    }
}

impl fmt::Display for OptionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let flag = &self.flag;
        match &self.reason {
            OptionErrorKind::Unknown => write!(f, "Unknown profiling option: {flag}"),
            OptionErrorKind::MissingValue => write!(f, "Missing value for {flag}"),
            OptionErrorKind::Required => write!(f, "{flag} is required"),
            OptionErrorKind::Device => write!(f, "{flag} must be cuda, cpu or gpu"),
            OptionErrorKind::Number(error) => write!(f, "{flag} requires an integer: {error}"),
            OptionErrorKind::Range { low, high } => {
                write!(f, "{flag} must be between {low} and {high}")
            }
            OptionErrorKind::MiniBatchTooLarge => write!(f, "{flag} must not exceed --batch-size"),
            OptionErrorKind::StepCountOverflow => write!(f, "{flag} times --batch-size overflows"),
        }
    }
}

impl Error for OptionError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match &self.reason {
            OptionErrorKind::Number(error) => Some(error),
            _ => None,
        }
    }
}

pub(super) fn parse(raw: &[String]) -> Result<Config, OptionError> {
    let mut config = Config::default();
    let mut args = raw.iter();
    while let Some(flag) = args.next() {
        let mut value = || {
            args.next()
                .ok_or_else(|| OptionError::new(flag, OptionErrorKind::MissingValue))
        };
        match flag.as_str() {
            "--full-fidelity" => config.full_fidelity = true,
            "--db" => config.db = PathBuf::from(value()?),
            "--output-dir" => config.output_dir = PathBuf::from(value()?),
            "--design-dir" => config.design_dir = Some(PathBuf::from(value()?)),
            "--device" => {
                config.device = match value()?.as_str() {
                    "cpu" => Device::Cpu,
                    "cuda" => Device::Cuda,
                    "gpu" => Device::Gpu,
                    _ => return Err(OptionError::new(flag, OptionErrorKind::Device)),
                };
            }
            "--workers" => config.workers = number(flag, value()?, 1, 1024)?,
            "--batch-size" => config.batch_size = number(flag, value()?, 16, 4096)?,
            "--mini-batch" => config.mini_batch = number(flag, value()?, 8, 1024)?,
            "--iterations" => config.iterations = number(flag, value()?, 2, 1_000_000)?,
            "--validation-designs" => config.validation_designs = number(flag, value()?, 1, 64)?,
            "--max-tiers" => config.max_tiers = number(flag, value()?, 1, 128)?,
            _ => return Err(OptionError::new(flag, OptionErrorKind::Unknown)),
        }
    }
    config.validate_options()?;
    Ok(config)
}

fn number(flag: &str, text: &str, low: usize, high: usize) -> Result<usize, OptionError> {
    let value = text
        .parse()
        .map_err(|error| OptionError::new(flag, OptionErrorKind::Number(error)))?;
    if !(low..=high).contains(&value) {
        return Err(OptionError::new(flag, OptionErrorKind::Range { low, high }));
    }
    Ok(value)
}

#[derive(Debug)]
pub(super) struct PathError {
    flag: &'static str,
    path: PathBuf,
    source: io::Error,
}

impl PathError {
    fn new(flag: &'static str, path: &Path, source: io::Error) -> Self {
        Self {
            flag,
            path: path.to_path_buf(),
            source,
        }
    }
}

impl fmt::Display for PathError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} '{}': {}",
            self.flag,
            self.path.display(),
            self.source
        )
    }
}

impl Error for PathError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        Some(&self.source)
    }
}

fn resolve_input(
    flag: &'static str,
    path: &Path,
    valid_type: impl FnOnce(&fs::Metadata) -> bool,
    invalid_type: &str,
) -> Result<PathBuf, PathError> {
    let error = |source| PathError::new(flag, path, source);
    let canonical = fs::canonicalize(path).map_err(error)?;
    let metadata = fs::metadata(&canonical).map_err(error)?;
    if !valid_type(&metadata) {
        return Err(error(io::Error::new(
            io::ErrorKind::InvalidInput,
            invalid_type,
        )));
    }
    Ok(canonical)
}

impl Config {
    fn validate_options(&self) -> Result<(), OptionError> {
        for (flag, path) in [("--db", &self.db), ("--output-dir", &self.output_dir)] {
            if path.as_os_str().is_empty() {
                return Err(OptionError::new(flag, OptionErrorKind::Required));
            }
        }
        if self.mini_batch > self.batch_size {
            return Err(OptionError::new(
                "--mini-batch",
                OptionErrorKind::MiniBatchTooLarge,
            ));
        }
        self.iterations
            .checked_mul(self.batch_size)
            .ok_or_else(|| OptionError::new("--iterations", OptionErrorKind::StepCountOverflow))?;
        Ok(())
    }

    pub(super) fn resolve_paths(&mut self) -> Result<(), PathError> {
        self.db = resolve_input(
            "--db",
            &self.db,
            fs::Metadata::is_file,
            "must name a regular database file",
        )?;
        if let Some(directory) = &mut self.design_dir {
            *directory = resolve_input(
                "--design-dir",
                directory,
                fs::Metadata::is_dir,
                "must name a directory",
            )?;
        }
        self.output_dir = std::path::absolute(&self.output_dir)
            .map_err(|source| PathError::new("--output-dir", &self.output_dir, source))?;
        Ok(())
    }

    pub(super) fn create_output(&mut self) -> Result<(), PathError> {
        let error = |source| PathError::new("--output-dir", &self.output_dir, source);
        if let Some(parent) = self.output_dir.parent() {
            fs::create_dir_all(parent).map_err(error)?;
        }
        // This rejects existing directories and symlinks, even if apparently empty.
        fs::create_dir(&self.output_dir).map_err(error)?;
        self.output_dir = fs::canonicalize(&self.output_dir).map_err(error)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_flags(raw: &[&str]) -> Result<Config, OptionError> {
        parse(&raw.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>())
    }

    fn with_required_paths(raw: &[&str]) -> Result<Config, OptionError> {
        let mut args = vec!["--db", "designs.psdb", "--output-dir", "out"];
        args.extend_from_slice(raw);
        parse_flags(&args)
    }

    #[test]
    fn number_ranges_are_inclusive_and_reject_both_edges() {
        assert_eq!(with_required_paths(&["--workers", "1"]).unwrap().workers, 1);
        assert_eq!(
            with_required_paths(&["--workers", "1024"]).unwrap().workers,
            1024
        );
        for value in ["0", "1025"] {
            let error = with_required_paths(&["--workers", value]).unwrap_err();
            assert!(matches!(
                error.reason,
                OptionErrorKind::Range { low: 1, high: 1024 }
            ));
            assert_eq!(error.to_string(), "--workers must be between 1 and 1024");
        }
        let error = with_required_paths(&["--workers", "x"]).unwrap_err();
        assert!(matches!(&error.reason, OptionErrorKind::Number(_)));
        assert!(error.source().is_some());
        assert!(
            error
                .to_string()
                .starts_with("--workers requires an integer")
        );
    }

    #[test]
    fn device_flags_map_exactly_and_refuse_unknowns() {
        for text in ["cpu", "cuda", "gpu"] {
            let config = with_required_paths(&["--device", text]).unwrap();
            assert_eq!(config.device.argument(), text);
        }
        let error = with_required_paths(&["--device", "warp"]).unwrap_err();
        assert!(matches!(error.reason, OptionErrorKind::Device));
        assert_eq!(error.to_string(), "--device must be cuda, cpu or gpu");
    }

    #[test]
    fn mini_batch_above_the_batch_size_is_refused_and_unknown_flags_are_named() {
        let error = with_required_paths(&["--mini-batch", "1024"]).unwrap_err();
        assert!(matches!(error.reason, OptionErrorKind::MiniBatchTooLarge));
        assert_eq!(
            error.to_string(),
            "--mini-batch must not exceed --batch-size"
        );

        let error = with_required_paths(&["--unknown"]).unwrap_err();
        assert!(matches!(error.reason, OptionErrorKind::Unknown));
        assert_eq!(error.to_string(), "Unknown profiling option: --unknown");
    }

    #[test]
    fn missing_required_path_and_missing_value_are_distinct() {
        for (args, missing) in [
            (&["--output-dir", "out"][..], "--db"),
            (&["--db", "designs.psdb"][..], "--output-dir"),
        ] {
            let error = parse_flags(args).unwrap_err();
            assert!(matches!(error.reason, OptionErrorKind::Required));
            assert_eq!(error.to_string(), format!("{missing} is required"));
        }
        let error = parse_flags(&["--db"]).unwrap_err();
        assert!(matches!(error.reason, OptionErrorKind::MissingValue));
        assert_eq!(error.to_string(), "Missing value for --db");
    }

    #[test]
    fn input_and_output_setup_keep_the_io_error() {
        let directory = tempfile::tempdir().unwrap();
        let db = directory.path().join("designs.psdb");
        let mut config = Config {
            db: db.clone(),
            output_dir: directory.path().to_path_buf(),
            ..Config::default()
        };
        let error = config.resolve_paths().unwrap_err();
        assert_eq!(error.flag, "--db");
        assert_eq!(error.source.kind(), io::ErrorKind::NotFound);
        assert!(error.to_string().starts_with("--db '"));

        fs::write(db, b"{}").unwrap();
        config.resolve_paths().unwrap();
        let error = config.create_output().unwrap_err();
        assert_eq!(error.flag, "--output-dir");
        assert_eq!(error.source.kind(), io::ErrorKind::AlreadyExists);
        assert!(error.to_string().starts_with("--output-dir '"));
    }
}
