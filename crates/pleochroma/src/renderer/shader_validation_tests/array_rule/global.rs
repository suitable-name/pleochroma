//! The global array rule test and the proof that every shader file is part of a scanned
//! unit. The rule: no function-scope local arrays (AMD Vulkan pipeline creation and FXC). There is no allow list, no filter by unit, function or
//! kind. This is a child of `shader_array_rule_tests`.

use std::path::{Path, PathBuf};

use super::{array_rule_violations, scanned_units};

/// Every `.wgsl` file under `src/renderer/shaders`, in the folders below it too.
pub(super) fn shader_files() -> Vec<PathBuf> {
    let mut folders = vec![Path::new(env!("CARGO_MANIFEST_DIR")).join("src/renderer/shaders")];
    let mut files = Vec::new();
    while let Some(folder) = folders.pop() {
        let entries = std::fs::read_dir(&folder)
            .unwrap_or_else(|e| panic!("cannot list {}: {e}", folder.display()));
        for entry in entries {
            let path = entry
                .unwrap_or_else(|e| panic!("cannot list {}: {e}", folder.display()))
                .path();
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|e| e == "wgsl") {
                files.push(path);
            }
        }
    }
    files.sort();
    files
}

/// No function of any unit the crate builds holds, passes or
/// returns an array, and every `var` carries an initialiser. Reports every breach, one per line.
#[test]
fn no_function_holds_passes_or_returns_an_array() {
    let units = scanned_units();
    assert!(units.len() > 30, "only {} units are scanned", units.len());
    let has = |name: &str| units.iter().any(|(unit, _)| unit == name);
    for name in [
        "spectral_transport.generated.wgsl",
        "sorted_wavefront.generated.wgsl",
        "sorted_prepare.generated.wgsl",
        "whitted.generated.wgsl",
        "optics_tables.wgsl + optics_tables_check.wgsl",
    ] {
        assert!(has(name), "the unit {name} is not scanned");
    }
    let event_units = units.iter().filter(|(u, _)| u.starts_with("ew_")).count();
    assert!(
        event_units >= 18,
        "only {event_units} event wavefront units"
    );
    #[cfg(feature = "gpu")]
    for name in [
        "path cache phase B",
        "path cache completion",
        "megakernel class 0",
        "live megakernel class 0",
        "tray_shadow_check.wgsl",
    ] {
        assert!(has(name), "the unit {name} is not scanned");
    }
    let all: Vec<String> = units
        .iter()
        .flat_map(|(unit, source)| array_rule_violations(unit, source))
        .map(|v| v.to_string())
        .collect();
    assert!(
        all.is_empty(),
        "{} breaches of the array rule:\n{}",
        all.len(),
        all.join("\n")
    );
}

/// No unit declares a `const` of array type, and the two CIE lookups (`cie_1931_cmf`,
/// `d65_relative_spectral_power`) breach no form of the array rule. A `const` array that a
/// function indexes with a run-time value is copied into a function-local array by the shader
/// compiler, so the tables are the `cie_tables` uniform binding instead.
///
/// Fails when both tables are `const` arrays of the generated tables unit; the two lookups are
/// then reported as breaches (`Value`).
#[test]
fn no_unit_declares_a_const_array_and_the_cie_lookups_hold_no_array() {
    // Every WGSL `const` is an entry of `module.constants`; module-scope array expressions that
    // are not constants are the initialisers of the private tables, the allowed form.
    let units = scanned_units();
    assert!(units.len() > 30, "only {} units are scanned", units.len());
    let mut breaches = Vec::new();
    for (unit, source) in units {
        let (module, info) = &*super::validated(unit, source);
        for (_, constant) in module.constants.iter() {
            if super::holds_array(module, constant.ty) {
                breaches.push(format!(
                    "{unit}: const {} is an array",
                    constant.name.as_deref().unwrap_or("?")
                ));
            }
        }
        breaches.extend(
            super::violations_of(unit, source, module, info)
                .into_iter()
                .filter(|v| {
                    v.function == "cie_1931_cmf" || v.function == "d65_relative_spectral_power"
                })
                .map(|v| v.to_string()),
        );
    }
    assert!(
        breaches.is_empty(),
        "{} breaches:\n{}",
        breaches.len(),
        breaches.join("\n")
    );
}

/// The rule that a private table is scratch: no unit carries constant data in a `var<private>`
/// array (`ZONE_GL_X` and `ZONE_GL_W` were such tables). Every private array starts as a zero
/// value; constant data comes from a buffer, like the zone table's `gauss` field.
#[test]
fn no_private_table_carries_constant_data() {
    let units = scanned_units();
    assert!(units.len() > 30, "only {} units are scanned", units.len());
    let mut breaches = Vec::new();
    for (unit, source) in units {
        let (module, _) = &*super::validated(unit, source);
        breaches.extend(
            super::private_tables_with_data(module)
                .into_iter()
                .map(|name| format!("{unit}: var<private> {name} carries constant data")),
        );
    }
    assert!(
        breaches.is_empty(),
        "{} private tables carry constant data:\n{}",
        breaches.len(),
        breaches.join("\n")
    );
}
