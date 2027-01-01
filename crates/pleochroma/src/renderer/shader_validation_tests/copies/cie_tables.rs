//! Pins of the generated CIE tables unit: it holds the only WGSL text of the observer and D65
//! tables, its uniform block has the layout of the host rows, and the host rows hold the same
//! numbers as the Rust tables.
//!
//! This is a child of `shader_validation_copies_tests`.

use crate::optics::raytracer::environment::{CIE_D65_SPD_300_380_10NM, CIE_D65_SPD_380_780_10NM};

/// The generated tables unit (`build.rs`, `build/cie_tables.rs`): the only place either CIE
/// table exists as WGSL text. It is written from the Rust data files, `color/cie1931/table.rs`
/// and `optics/raytracer/environment/spectral/d65_table.rs`.
fn cie_tables_unit() -> &'static str {
    crate::shader_fixtures::shader_test_source!("cie_tables.generated.wgsl")
}

/// The text of a table file of the crate, by its path relative to the crate directory.
fn table_text(file: &str) -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(file);
    std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()))
}

/// Every `.wgsl` file under `dir`, as `(path, text)`, in path order.
fn wgsl_files_under(dir: &std::path::Path, out: &mut Vec<(String, String)>) {
    let mut paths: Vec<std::path::PathBuf> = std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("cannot list {}: {e}", dir.display()))
        .map(|entry| entry.expect("a directory entry").path())
        .collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            wgsl_files_under(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "wgsl") {
            let text = std::fs::read_to_string(&path)
                .unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
            out.push((path.display().to_string(), text));
        }
    }
}

/// The CMF table and the D65 spectrum have one source and no WGSL `const` array.
/// No file under `shaders/` and no generated unit holds either table as a `const`; the generated
/// unit declares the one `cie_tables` uniform exactly once; and every assembled unit that defines
/// `cie_1931_cmf` or `d65_relative_spectral_power` holds that declaration exactly once.
///
/// Fails when the generated unit holds both tables as `const` arrays that the lookups
/// indexed at run time, which makes the compiler copy the array into a function-local variable.
#[test]
fn the_cie_tables_have_one_source() {
    let cmf = "const CIE_15_2004_CMF_TABLE";
    let visible_d65 = "const CIE_D65_SPD_380_780_10NM";
    let uv_d65 = "const CIE_D65_SPD_300_380_10NM";
    let declaration = "var<uniform> cie_tables";
    let mut files = Vec::new();
    let shaders = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/renderer/shaders");
    wgsl_files_under(&shaders, &mut files);
    assert!(
        files.len() > 30,
        "the walk found {} shader files",
        files.len()
    );
    for (path, text) in &files {
        for needle in [cmf, visible_d65, uv_d65] {
            assert!(!text.contains(needle), "{path} holds `{needle}`");
        }
    }
    for needle in [cmf, visible_d65, uv_d65] {
        assert!(
            !cie_tables_unit().contains(needle),
            "the generated unit holds `{needle}`"
        );
    }
    assert_eq!(
        cie_tables_unit().matches(declaration).count(),
        1,
        "the generated unit declares the tables uniform once"
    );
    let mut checked = 0;
    for &(label, text) in super::super::SHADERS.iter() {
        assert!(
            [cmf, visible_d65, uv_d65].into_iter().all(|needle| !text.contains(needle)),
            "{label}: a table const"
        );
        for function in ["fn cie_1931_cmf(", "fn d65_relative_spectral_power("] {
            if text.contains(function) {
                assert_eq!(
                    text.matches(declaration).count(),
                    1,
                    "{label}: `{declaration}` once"
                );
                checked += 1;
            }
        }
    }
    assert!(checked >= 5, "only {checked} units use a table");
}

/// The uniform block of the generated unit has the layout the host buffer has: the
/// struct spans `cie_table_rows().len()` rows of 16 bytes. The two D65 segments follow the
/// observer rows. Parsed from the generated WGSL with naga, so a change
/// of the struct without the host rows (or the reverse) fails here, not on a device.
///
/// Fails when the unit has no `CieTables` struct.
#[test]
fn the_cie_tables_block_has_the_layout_of_the_host_rows() {
    use naga::TypeInner;

    let validated = crate::renderer::shader_validation_tests::module_cache::validated(
        "cie_tables.generated.wgsl",
        cie_tables_unit(),
    );
    let module = &validated.0;
    let (members, span) = module
        .types
        .iter()
        .find_map(|(_, ty)| match (&ty.name, &ty.inner) {
            (Some(name), TypeInner::Struct { members, span }) if name == "CieTables" => {
                Some((members, *span))
            }
            _ => None,
        })
        .expect("the generated unit declares `CieTables`");
    let rows = crate::renderer::buffers::cie_table_rows().len();
    assert_eq!(rows, 81 + 41 + 9, "observer, visible D65, then UV D65");
    assert_eq!(span as usize, rows * 16, "the struct spans every row");
    assert_eq!(span, 2096);
    let offsets: Vec<u32> = members.iter().map(|member| member.offset).collect();
    assert_eq!(offsets, [0, 1296, 1952], "observer and both D65 segments");
}

/// The observer table the CPU integrates with (`color::cie1931`) and the rows the
/// host uploads to the `cie_tables` binding hold the same numbers, bit for bit: rows 0 to 80 are
/// `[x, y, z, 0]`, and every pad lane is zero.
///
/// Fails when the host rows of `cie_table_rows` are not these.
#[test]
fn the_shader_observer_table_is_the_rust_one() {
    let rows = crate::renderer::buffers::cie_table_rows();
    let cpu = &crate::color::cie1931::CIE_1931_TABLE;
    assert!(rows.len() >= cpu.len(), "{} rows", rows.len());
    for (i, (row, entry)) in rows.iter().zip(cpu).enumerate() {
        for (lane, (host, rust)) in row.iter().zip(entry).enumerate() {
            assert_eq!(
                host.to_bits(),
                rust.to_bits(),
                "observer row {i} lane {lane}: host {host:?}, Rust {rust:?}"
            );
        }
        assert_eq!(row[3].to_bits(), 0.0_f32.to_bits(), "observer row {i} pad");
    }
}

/// The D65 spectrum the CPU integrates with (`optics::raytracer::environment`) and
/// the host rows after the observer rows hold the same numbers, bit for bit: lane 0 is the power,
/// every pad lane is zero, and no row follows the last.
///
/// Fails when the host rows of `cie_table_rows` are not these.
#[test]
fn the_shader_d65_table_is_the_rust_one() {
    let rows = crate::renderer::buffers::cie_table_rows();
    let visible = &CIE_D65_SPD_380_780_10NM;
    let uv = &CIE_D65_SPD_300_380_10NM;
    let first = crate::color::cie1931::CIE_1931_TABLE.len();
    assert_eq!(rows.len(), first + visible.len() + uv.len(), "row count");
    assert_eq!(uv[8].to_bits(), visible[0].to_bits(), "shared 380 nm endpoint");
    for (i, (row, value)) in rows[first..].iter().zip(visible.iter().chain(uv)).enumerate() {
        assert_eq!(
            row[0].to_bits(),
            value.to_bits(),
            "d65 row {i}: host {:?}, Rust {value:?}",
            row[0]
        );
        for pad in &row[1..] {
            assert_eq!(pad.to_bits(), 0.0_f32.to_bits(), "d65 row {i} pad");
        }
    }
}

/// The build crate reads both table files as text (`pleochroma_build::cie_tables::cmf_table` and
/// `d65_table`, no `include!` of Rust syntax) and the numbers it parses are the library consts,
/// bit for bit, so the row counts its build check holds are those of the numbers the CPU
/// integrates with.
#[test]
fn the_build_crate_parses_the_library_tables_bit_for_bit() {
    use pleochroma_build::cie_tables::{CMF_FILE, D65_FILE};

    let cmf = pleochroma_build::cie_tables::cmf_table(&table_text(CMF_FILE));
    assert_eq!(cmf.len(), crate::color::cie1931::CIE_1931_TABLE.len());
    for (i, (parsed, rust)) in cmf
        .iter()
        .zip(&crate::color::cie1931::CIE_1931_TABLE)
        .enumerate()
    {
        for lane in 0..3 {
            assert_eq!(
                parsed[lane].to_bits(),
                rust[lane].to_bits(),
                "observer row {i} lane {lane}: parsed {:?}, Rust {:?}",
                parsed[lane],
                rust[lane]
            );
        }
    }
    let d65_text = table_text(D65_FILE);
    let visible = pleochroma_build::cie_tables::d65_table(&d65_text);
    let uv = pleochroma_build::cie_tables::d65_uv_table(&d65_text);
    for (name, parsed, rust) in [
        ("visible", visible.as_slice(), CIE_D65_SPD_380_780_10NM.as_slice()),
        ("UV", uv.as_slice(), CIE_D65_SPD_300_380_10NM.as_slice()),
    ] {
        assert_eq!(parsed.len(), rust.len(), "{name}");
        for (i, (parsed, rust)) in parsed.iter().zip(rust).enumerate() {
            assert_eq!(parsed.to_bits(), rust.to_bits(), "{name} D65 value {i}");
        }
    }
}
