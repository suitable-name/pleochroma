//! Conventions of the data tables under `data/`: one spelling for a missing value,
//! no row below the instrument range, clipped ranges named in the header, and byte-exact CSV
//! files in Git.
//!
//! A reduced checkout lists the four checks as ignored tests, since it omits the raw spectra.

#[cfg(not(pleochroma_reduced_spectral_fixtures))]
use std::path::{Path, PathBuf};

/// A listed test for each check of the raw spectra: ignored with the reason, and failing when
/// it is run anyway, so it never counts as passed.
#[cfg(pleochroma_reduced_spectral_fixtures)]
macro_rules! pending_checks {
    ($($name:ident),* $(,)?) => {$(
        #[test]
        #[ignore = "pending: needs the owner-only raw spectra, which this checkout omits"]
        fn $name() {
            panic!("{} cannot be proven in a reduced checkout", stringify!($name));
        }
    )*};
}

#[cfg(pleochroma_reduced_spectral_fixtures)]
pending_checks!(
    a_missing_value_in_a_spectrum_is_an_empty_cell,
    a_spectrum_has_no_row_below_the_instrument_range,
    a_clipped_absorbance_range_is_named_in_the_header,
    git_keeps_the_bytes_of_the_csv_data_tables,
);

#[cfg(not(pleochroma_reduced_spectral_fixtures))]
fn crate_dir() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

/// Every `.csv` file of `data/reference_spectra`, sorted by name.
#[cfg(not(pleochroma_reduced_spectral_fixtures))]
fn spectrum_files() -> Vec<PathBuf> {
    let folder = crate_dir().join("data/reference_spectra");
    let mut files: Vec<PathBuf> = std::fs::read_dir(&folder)
        .expect("the reference spectra folder exists")
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("csv"))
        })
        .collect();
    files.sort();
    files
}

/// A spectrum file split into its comment lines, its header cells and its data rows.
#[cfg(not(pleochroma_reduced_spectral_fixtures))]
struct Table {
    name: String,
    comments: Vec<String>,
    header: Vec<String>,
    rows: Vec<Vec<String>>,
}

#[cfg(not(pleochroma_reduced_spectral_fixtures))]
fn read_table(path: &Path) -> Table {
    let name = path
        .file_name()
        .expect("a file name")
        .to_string_lossy()
        .into_owned();
    let text = std::fs::read_to_string(path).expect("the spectrum is UTF-8 text");
    let mut comments = Vec::new();
    let mut header = Vec::new();
    let mut rows = Vec::new();
    for line in text.lines().map(str::trim_end).filter(|l| !l.is_empty()) {
        if line.starts_with('#') {
            comments.push(line.to_owned());
            continue;
        }
        let cells: Vec<String> = line.split(',').map(|c| c.trim().to_owned()).collect();
        if header.is_empty() {
            header = cells;
        } else {
            rows.push(cells);
        }
    }
    Table {
        name,
        comments,
        header,
        rows,
    }
}

/// A missing value is an empty cell and nothing else. Every cell that is not empty is a
/// finite number (`nan`, `NaN`, `-` and `n/a` are not), so a reader that parses a cell with
/// `parse::<f32>()` and skips the empty ones never meets a NaN or a parse error.
#[cfg(not(pleochroma_reduced_spectral_fixtures))]
#[test]
fn a_missing_value_in_a_spectrum_is_an_empty_cell() {
    let files = spectrum_files();
    assert!(files.len() >= 100, "the spectra are found: {}", files.len());
    let mut empty_cells = 0_usize;
    for path in &files {
        let table = read_table(path);
        assert!(!table.header.is_empty(), "{}: has a header row", table.name);
        for (index, row) in table.rows.iter().enumerate() {
            for cell in row {
                if cell.is_empty() {
                    empty_cells += 1;
                    continue;
                }
                let value: f64 = cell.parse().unwrap_or_else(|_| {
                    panic!("{}: data row {index}: {cell:?} is no number", table.name)
                });
                assert!(
                    value.is_finite(),
                    "{}: data row {index}: {cell:?} is not finite (a missing value is an empty cell)",
                    table.name
                );
            }
            assert!(
                !row[0].is_empty(),
                "{}: data row {index} has no wavelength",
                table.name
            );
        }
    }
    assert!(empty_cells > 0, "the files that miss values were read");
}

/// No row of a wavelength table lies below the instruments' range. The source file of
/// `variant_zircon_redbrown_eparc.csv` began with a row at 76 nm, a typo for an ultraviolet
/// wavelength, and the table now starts at 300 nm.
#[cfg(not(pleochroma_reduced_spectral_fixtures))]
#[test]
fn a_spectrum_has_no_row_below_the_instrument_range() {
    for path in spectrum_files() {
        let table = read_table(&path);
        if table.header.first().map(String::as_str) != Some("lambda_nm") {
            continue;
        }
        for (index, row) in table.rows.iter().enumerate() {
            let nm: f64 = row[0].parse().expect("a wavelength");
            assert!(
                nm >= 150.0,
                "{}: data row {index} lies at {nm} nm, below any instrument",
                table.name
            );
        }
    }
    let zircon =
        read_table(&crate_dir().join("data/reference_spectra/variant_zircon_redbrown_eparc.csv"));
    let first: f64 = zircon.rows[0][0].parse().expect("a wavelength");
    assert!(first >= 300.0, "the typo row is gone: {first}");
}

/// A table whose absorbance is clipped at the instrument limit (a value of exactly 12.0)
/// says so in its header notes, so a fit script knows to leave the clipped range out.
#[cfg(not(pleochroma_reduced_spectral_fixtures))]
#[test]
fn a_clipped_absorbance_range_is_named_in_the_header() {
    let mut clipped_files = 0_usize;
    for path in spectrum_files() {
        let table = read_table(&path);
        let absorbance_table = table
            .header
            .get(1)
            .is_some_and(|name| name.starts_with('A'));
        if !absorbance_table {
            continue;
        }
        let clipped = table.rows.iter().any(|row| {
            row.iter()
                .skip(1)
                .any(|cell| cell.parse::<f64>().is_ok_and(|v| v == 12.0))
        });
        if clipped {
            clipped_files += 1;
            assert!(
                table
                    .comments
                    .iter()
                    .any(|c| c.starts_with("# note:") && c.contains("saturated")),
                "{}: holds values clipped at 12 but its note does not say saturated",
                table.name
            );
        }
    }
    assert!(clipped_files >= 2, "the clipped files were found");
}

/// Git keeps the bytes of the measured CSV tables (`-text` in `.gitattributes`), so the
/// MD5 that `cie_illum_leds_5nm.csv` cites for the CIE's 1 nm file does not depend on a machine's
/// line-ending settings.
#[cfg(not(pleochroma_reduced_spectral_fixtures))]
#[test]
fn git_keeps_the_bytes_of_the_csv_data_tables() {
    let root = crate_dir().join("../../.gitattributes");
    let text = std::fs::read_to_string(&root).expect("the repository has a .gitattributes");
    let has_rule = text.lines().any(|line| {
        let mut parts = line.split_whitespace();
        parts.next() == Some("crates/pleochroma/data/**/*.csv") && parts.any(|attr| attr == "-text")
    });
    assert!(has_rule, "the data tables are -text");
    // The two CIE tables of the checksum citation exist under the names the citation uses.
    let data = crate_dir().join("data");
    assert!(data.join("CIE_illum_LEDs_1nm.csv").is_file());
    assert!(data.join("cie_illum_leds_5nm.csv").is_file());
}
