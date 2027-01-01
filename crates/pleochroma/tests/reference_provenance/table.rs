//! Independently parses the archived input without the renderer loader or its defaults.

use std::{collections::BTreeSet, fs, path::Path};

const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0100_0000_01b3;
const CIE_ORIGINAL: &str = "data/CIE_illum_LEDs_1nm.csv";
const CIE_HEADER: &str =
    "lambda_nm,LED-B1,LED-B2,LED-B3,LED-B4,LED-B5,LED-BH1,LED-RGB1,LED-V1,LED-V2";

pub fn crate_root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

pub fn read(path: &str) -> String {
    fs::read_to_string(crate_root().join(path)).unwrap_or_else(|error| panic!("{path}: {error}"))
}

pub fn files_under(path: &Path) -> BTreeSet<String> {
    let mut files = BTreeSet::new();
    for entry in fs::read_dir(path).unwrap_or_else(|error| panic!("{}: {error}", path.display())) {
        let entry = entry.unwrap();
        let kind = entry.file_type().unwrap();
        let path = entry.path();
        if kind.is_dir() {
            files.extend(files_under(&path));
        } else {
            assert!(kind.is_file(), "not a regular input: {}", path.display());
            let rel = path.strip_prefix(crate_root()).unwrap();
            files.insert(rel.to_str().unwrap().replace('\\', "/"));
        }
    }
    files
}

fn hash_bytes(hash: u64, bytes: &[u8]) -> u64 {
    bytes.iter().fold(hash, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(FNV_PRIME)
    })
}

pub fn source_digest(raw: &str) -> u64 {
    raw.lines().fold(FNV_OFFSET, |hash, line| {
        hash_bytes(hash_bytes(hash, line.as_bytes()), b"\n")
    })
}

fn number(cell: &str) -> Result<Option<f64>, String> {
    if cell.is_empty() {
        return Ok(None);
    }
    let value = cell
        .parse::<f64>()
        .map_err(|error| format!("{cell}: {error}"))?;
    if value.is_finite() {
        Ok(Some(value))
    } else {
        Err(format!("nonfinite value {cell}"))
    }
}

#[derive(Debug)]
pub struct Table<'a> {
    pub(super) comments: Vec<&'a str>,
    pub(super) header: &'a str,
    pub(super) rows: Vec<Vec<Option<f64>>>,
}

impl Table<'_> {
    pub(super) fn metadata(&self, prefix: &str) -> &str {
        self.comments
            .iter()
            .find_map(|line| line.strip_prefix(prefix))
            .unwrap_or_default()
    }

    pub(super) const fn nm(row: &[Option<f64>]) -> f64 {
        row[0].unwrap()
    }

    #[cfg(not(pleochroma_reduced_spectral_fixtures))]
    pub(super) fn count_in(&self, start_nm: f64, end_nm: f64) -> usize {
        self.rows
            .iter()
            .filter(|row| (start_nm..=end_nm).contains(&Self::nm(row)))
            .count()
    }

    pub(super) fn numeric_digest(&self) -> u64 {
        let mut digest = FNV_OFFSET;
        for row in &self.rows {
            for cell in row {
                digest = cell.map_or_else(
                    || hash_bytes(digest, &[0]),
                    |value| hash_bytes(hash_bytes(digest, &[1]), &value.to_le_bytes()),
                );
            }
            digest = hash_bytes(digest, &[2]);
        }
        digest
    }
}

pub fn parse_table<'a>(path: &str, raw: &'a str) -> Result<Table<'a>, String> {
    let mut lines = raw.lines().peekable();
    let mut comments = Vec::new();
    while lines.peek().is_some_and(|line| line.starts_with('#')) {
        comments.push(lines.next().unwrap());
    }
    let header = if path == CIE_ORIGINAL {
        CIE_HEADER
    } else if path == "data/cie_illum_leds_5nm.csv" {
        comments
            .iter()
            .find_map(|line| line.strip_prefix("# Columns: "))
            .ok_or("missing LED axis labels")?
    } else {
        lines.next().ok_or("missing header")?.trim()
    };
    let names = header.split(',').map(str::trim).collect::<Vec<_>>();
    if names.len() < 2 || names.contains(&"") || names[0].parse::<f64>().is_ok() {
        return Err(format!("invalid header: {header:?}"));
    }

    let mut rows = Vec::new();
    let mut previous_nm = 0.0;
    for line in lines {
        let cells = line
            .split(',')
            .map(|cell| number(cell.trim()))
            .collect::<Result<Vec<_>, _>>()?;
        if cells.len() != names.len() {
            return Err(format!("row {} width differs from header", rows.len() + 1));
        }
        let nm = cells[0].ok_or("missing wavelength")?;
        if nm <= previous_nm {
            return Err(format!("wavelength {nm} must follow {previous_nm}"));
        }
        previous_nm = nm;
        rows.push(cells);
    }
    if rows.is_empty() {
        return Err("table has no numeric rows".into());
    }
    Ok(Table {
        comments,
        header,
        rows,
    })
}
