//! The CIE tables of the WGSL units.
//!
//! The observer table and the D65 spectrum exist once, as the Rust files `src/color/cie1931/table.rs` and
//! `src/optics/raytracer/environment/spectral/d65_table.rs`. This module writes the WGSL struct
//! `CieTables` and the uniform binding `cie_tables` (`@group(0) @binding(220)`); the host fills the
//! buffer from the same Rust tables (`renderer::gpu::cie_tables`).
//!
//! No file under `shaders/` declares the struct or the binding. The generated unit
//! (`cie_tables.generated.wgsl`) is the first piece of every assembled transport unit and of the
//! standalone check shaders (`environment.generated.wgsl`, `furnace.generated.wgsl`).
//!
//! The struct takes its lengths from the constants of this module, and [`verify_table_files`]
//! holds the two files against them at build time. Neither file is compiled into this crate: it
//! is packaged on its own, without the `src/` of `pleochroma`, so the files are read from the
//! directory of that crate.

use std::{fs, path::Path};

/// The file of the observer table, relative to the directory of the `pleochroma` crate. It
/// declares `color::cie1931::CIE_1931_TABLE`: `[x_bar, y_bar, z_bar]` from 380 nm in 5 nm steps.
pub const CMF_FILE: &str = "src/color/cie1931/table.rs";

/// The file of the D65 spectrum, relative to the directory of the `pleochroma` crate. It
/// declares both D65 segments: relative spectral power from 300 nm in 10 nm steps.
pub const D65_FILE: &str = "src/optics/raytracer/environment/spectral/d65_table.rs";

/// The number of `[x_bar, y_bar, z_bar]` rows of the observer table.
const CMF_ROWS: usize = 81;

/// The number of values in each D65 segment, both including 380 nm.
const D65_VALUES: usize = 41;
const D65_UV_VALUES: usize = 9;

/// The numeric literals between the outer `[` and `]` of the array const `name` in `text`, in
/// order. Line comments (`// 380nm`) are dropped.
///
/// # Panics
///
/// When the const, its brackets or a literal is missing, or when the count is not `expected`.
fn array_literals(text: &str, name: &str, expected: usize) -> Vec<f32> {
    let marker = format!("const {name}:");
    let start = text
        .find(&marker)
        .unwrap_or_else(|| panic!("cie_tables: `{marker}` is not in the table file"));
    let rest = &text[start..];
    let open = rest
        .find("= [")
        .unwrap_or_else(|| panic!("cie_tables: `{name}` has no array literal"))
        + 2;
    let close = rest[open..]
        .find("];")
        .unwrap_or_else(|| panic!("cie_tables: the array literal of `{name}` is not closed"))
        + open;
    let mut values = Vec::with_capacity(expected);
    for line in rest[open..=close].lines() {
        let code = line.split("//").next().unwrap_or_default();
        let tokens = code
            .split(|c: char| matches!(c, '[' | ']' | ',') || c.is_whitespace())
            .filter(|token| !token.is_empty());
        for token in tokens {
            let value = token.parse::<f32>().unwrap_or_else(|e| {
                panic!("cie_tables: `{token}` in `{name}` is not an f32 literal ({e})")
            });
            values.push(value);
        }
    }
    assert_eq!(
        values.len(),
        expected,
        "cie_tables: `{name}` holds {} literals, expected {expected}",
        values.len()
    );
    values
}

/// The observer table in `text`, the text of [`CMF_FILE`]: `[x_bar, y_bar, z_bar]` from 380 nm
/// in 5 nm steps.
///
/// # Panics
///
/// When the text does not hold exactly 81 rows of three literals.
#[must_use]
pub fn cmf_table(text: &str) -> [[f32; 3]; CMF_ROWS] {
    let values = array_literals(text, "CIE_1931_TABLE", CMF_ROWS * 3);
    std::array::from_fn(|row| [values[3 * row], values[3 * row + 1], values[3 * row + 2]])
}

/// The D65 relative spectral power in `text`, the text of [`D65_FILE`], from 380 nm in 10 nm
/// steps.
///
/// # Panics
///
/// When the text does not hold exactly 41 literals.
#[must_use]
pub fn d65_table(text: &str) -> [f32; D65_VALUES] {
    let values = array_literals(text, "CIE_D65_SPD_380_780_10NM", D65_VALUES);
    std::array::from_fn(|i| values[i])
}

/// The UV D65 segment in `text`, the text of [`D65_FILE`], from 300 nm in 10 nm steps, including
/// the shared 380 nm endpoint.
///
/// # Panics
///
/// When the text does not hold exactly nine UV literals.
#[must_use]
pub fn d65_uv_table(text: &str) -> [f32; D65_UV_VALUES] {
    let values = array_literals(text, "CIE_D65_SPD_300_380_10NM", D65_UV_VALUES);
    std::array::from_fn(|i| values[i])
}

/// Reads both table files of the `pleochroma` crate in `crate_dir` and checks that each table
/// holds the count [`tables_unit`] declares.
///
/// # Panics
///
/// When a file cannot be read, or a table does not hold exactly its count of literals.
pub fn verify_table_files(crate_dir: &Path) {
    let read = |file: &str| {
        let path = crate_dir.join(file);
        fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("cie_tables: cannot read {}: {e}", path.display()))
    };
    let d65 = read(D65_FILE);
    let _ = cmf_table(&read(CMF_FILE));
    let _ = d65_table(&d65);
    let _ = d65_uv_table(&d65);
}

/// The WGSL text of the table buffer: the struct `CieTables` (observer rows and both D65
/// segments, one `vec4<f32>` per row) and the uniform binding the shader code indexes.
///
/// The lengths are the row counts of this module; [`verify_table_files`] holds the table files
/// against them.
#[must_use]
pub fn tables_unit() -> String {
    let cmf_len = CMF_ROWS;
    let d65_len = D65_VALUES;
    let d65_uv_len = D65_UV_VALUES;
    format!(
        "// GENERATED by build.rs from {CMF_FILE} and {D65_FILE}.\n\
         // Do not edit this text -- edit the data files instead.\n\
         struct CieTables {{\n\
         \x20   cmf: array<vec4<f32>, {cmf_len}>, // xyz = x_bar, y_bar, z_bar; w = 0\n\
         \x20   d65: array<vec4<f32>, {d65_len}>, // x = D65 power from 380 nm; yzw = 0\n\
         \x20   d65_uv: array<vec4<f32>, {d65_uv_len}>, // x = D65 power from 300 nm; yzw = 0\n\
         }}\n\
         @group(0) @binding(220) var<uniform> cie_tables: CieTables;\n",
    )
}

/// Writes the two standalone check shaders that need the tables to `out_dir`.
///
/// They are `environment.generated.wgsl` and `furnace.generated.wgsl` (the tables unit `tables`
/// plus `shaders/<name>.wgsl`). Their sources hold no table.
pub fn emit_standalone_units(
    read: &dyn Fn(&str) -> String,
    emit: &mut dyn FnMut(&str, String),
    tables: &str,
) {
    for name in ["environment", "furnace"] {
        // `environment` is three units (`environment.wgsl`, `environment_sun.wgsl`, then
        // `environment_b.wgsl`) that concatenate to the one source text; `furnace` is a single unit.
        let units: &[&str] = if name == "environment" {
            &[
                "environment.wgsl",
                "environment_sun.wgsl",
                "environment_b.wgsl",
            ]
        } else {
            &["furnace.wgsl"]
        };
        let body: String = units.iter().map(|unit| read(unit)).collect();
        let generated = format!(
            "// GENERATED by build.rs: the CIE tables ({CMF_FILE}, {D65_FILE}) + \
             shaders/{name}.wgsl.\n\
             // Do not edit this file -- edit the sources above instead.\n\n{tables}\n{body}"
        );
        emit(&format!("{name}.generated.wgsl"), generated);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The directory of the `pleochroma` crate, which holds the table files: this crate sits in
    /// its `build/` directory.
    fn pleochroma_dir() -> &'static Path {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("the build crate sits in the pleochroma crate directory")
    }

    /// The text of the table file `file` of the `pleochroma` crate.
    fn table_text(file: &str) -> String {
        fs::read_to_string(pleochroma_dir().join(file)).expect("a table file of the crate")
    }

    /// The parser keeps the values and drops the `// 380nm` comments: the ends of both tables.
    #[test]
    fn the_table_files_parse_to_their_published_ends() {
        let cmf = cmf_table(&table_text(CMF_FILE));
        assert_eq!(cmf[0], [0.0014, 0.0000, 0.0065]);
        assert_eq!(cmf[54], [0.2835, 0.1070, 0.0000], "650 nm");
        assert_eq!(cmf[80], [0.0, 0.0, 0.0]);
        let d65_text = table_text(D65_FILE);
        let d65 = d65_table(&d65_text);
        assert_eq!(d65[0], 49.9755);
        assert_eq!(d65[40], 63.3828);
        let uv = d65_uv_table(&d65_text);
        assert_eq!(uv[0], 0.0341);
        assert_eq!(uv[8].to_bits(), d65[0].to_bits());
    }

    /// The table files of the crate hold the counts the WGSL struct declares, so the check of
    /// the build script passes on this tree.
    #[test]
    fn the_table_files_hold_the_counts_the_struct_declares() {
        verify_table_files(pleochroma_dir());
        let unit = tables_unit();
        for declared in [
            "cmf: array<vec4<f32>, 81>",
            "d65: array<vec4<f32>, 41>",
            "d65_uv: array<vec4<f32>, 9>",
        ] {
            assert!(unit.contains(declared), "{declared}");
        }
    }

    /// A crate directory without the table files fails the check with the path it could not
    /// read. The folder used here holds test files only.
    #[test]
    #[should_panic(expected = "cie_tables: cannot read")]
    fn a_missing_table_file_fails_the_check_with_its_path() {
        verify_table_files(&Path::new(env!("CARGO_MANIFEST_DIR")).join("source_files"));
    }

    /// A wrong count is refused with the const name and both counts instead of a short table.
    #[test]
    #[should_panic(expected = "holds 3 literals, expected 4")]
    fn a_wrong_literal_count_panics_with_the_name() {
        let _ = array_literals("pub const T: [f32; 4] = [1.0, 2.0, 3.0]; // x", "T", 4);
    }
}
