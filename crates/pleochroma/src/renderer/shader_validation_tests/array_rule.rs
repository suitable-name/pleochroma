//! The array rule of the WGSL units, checked on the naga IR.
//!
//! The rule is literal: no function holds, passes or returns an array. A function-scope variable
//! of an array type or of a struct type with an array member, a pointer parameter to such a value,
//! a by-value array or record parameter or result, and every expression that yields such a value
//! (a whole-array or whole-record load, a constructor, a zero value, a call result) are
//! violations. Arrays live in storage and uniform bindings and in module-scope `var<private>` and
//! `var<workgroup>` tables, which functions read and write element by element. Every
//! function-scope `var` carries an initialiser.
//!
//! [`array_rule_violations`] reports the breaches of one unit and [`scanned_units`] lists every
//! unit the crate builds. This is a child of `shader_validation_tests`.

use super::module_cache::validated;
use crate::shader_fixtures::shader_test_source;
use std::{collections::BTreeSet, fmt};

mod declarations;
use declarations::uninitialised_vars;
mod index;
use index::{assert_index_tables_have_one_writer, index_table_writes};

use naga::{
    AddressSpace, ArraySize, Expression, Function, Handle, Module, ScalarKind, Type, TypeInner,
    proc::TypeResolution,
    valid::{FunctionInfo, ModuleInfo},
};

/// Which form of the rule a breach is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArrayRuleKind {
    /// A function-scope variable that holds an array.
    Local,
    /// A parameter that is, or points to, a value that holds an array.
    Argument,
    /// A result that holds an array.
    Result,
    /// An expression that yields a value that holds an array.
    Value,
    /// A function-scope `var` without an initialiser.
    Uninitialised,
}

/// One breach of the array rule.
#[derive(Clone, Debug)]
pub struct ArrayRuleViolation {
    /// The unit the breach is in.
    pub unit: String,
    /// The function the breach is in.
    pub function: String,
    /// The form of the breach.
    pub kind: ArrayRuleKind,
    /// The variable or parameter, when the breach has one.
    pub name: Option<String>,
    /// The type, or for an uninitialised `var` its declaration.
    pub ty: String,
}

impl fmt::Display for ArrayRuleViolation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}: fn {}: {:?} {} of type {}",
            self.unit,
            self.function,
            self.kind,
            self.name.as_deref().unwrap_or("-"),
            self.ty
        )
    }
}

/// Whether a value of type `ty` is, or contains, an array.
fn holds_array(module: &Module, ty: Handle<Type>) -> bool {
    inner_holds_array(module, &module.types[ty].inner)
}

/// Whether a value of type `inner` is, or contains, an array.
fn inner_holds_array(module: &Module, inner: &TypeInner) -> bool {
    match inner {
        TypeInner::Array { .. } => true,
        TypeInner::Struct { members, .. } => members.iter().any(|m| holds_array(module, m.ty)),
        _ => false,
    }
}

/// The names of the module-scope `var<private>` tables of `module` that carry constant data: an
/// array-holding private variable whose initialiser is not a zero value. A private table is
/// scratch (it is per invocation); constant data comes from a buffer.
fn private_tables_with_data(module: &Module) -> Vec<String> {
    module
        .global_variables
        .iter()
        .filter(|(_, global)| {
            global.space == AddressSpace::Private && holds_array(module, global.ty)
        })
        .filter(|(_, global)| {
            global.init.is_some_and(|init| {
                !matches!(module.global_expressions[init], Expression::ZeroValue(_))
            })
        })
        .map(|(_, global)| global.name.clone().unwrap_or_else(|| "?".to_owned()))
        .collect()
}

/// The WGSL-like name of a type.
fn type_name(module: &Module, ty: Handle<Type>) -> String {
    let ty = &module.types[ty];
    ty.name
        .clone()
        .unwrap_or_else(|| inner_name(module, &ty.inner))
}

/// The WGSL name of a scalar type (`f32`, `u32`, `bool`).
fn scalar_name(scalar: naga::Scalar) -> String {
    let kind = match scalar.kind {
        ScalarKind::Float => "f",
        ScalarKind::Sint => "i",
        ScalarKind::Uint => "u",
        ScalarKind::Bool => return "bool".to_owned(),
        _ => "?",
    };
    format!("{kind}{}", u32::from(scalar.width) * 8)
}

/// The WGSL-like name of an anonymous type.
fn inner_name(module: &Module, inner: &TypeInner) -> String {
    match inner {
        TypeInner::Scalar(scalar) => scalar_name(*scalar),
        TypeInner::Vector { size, scalar } => {
            format!("vec{}<{}>", *size as u8, scalar_name(*scalar))
        }
        TypeInner::Array { base, size, .. } => match size {
            ArraySize::Constant(n) => format!("array<{}, {n}>", type_name(module, *base)),
            _ => format!("array<{}>", type_name(module, *base)),
        },
        TypeInner::Pointer { base, space } => {
            format!("ptr<{space:?}, {}>", type_name(module, *base))
        }
        other => format!("{other:?}"),
    }
}

/// The name of a resolved expression type.
fn resolution_name(module: &Module, resolution: &TypeResolution) -> String {
    match resolution {
        TypeResolution::Handle(ty) => type_name(module, *ty),
        TypeResolution::Value(inner) => inner_name(module, inner),
    }
}

/// The breaches of one function the IR shows: locals, parameters, the result and values.
fn function_violations(
    unit: &str,
    module: &Module,
    name: &str,
    function: &Function,
    info: &FunctionInfo,
    out: &mut Vec<ArrayRuleViolation>,
) {
    let mut push = |kind, variable: Option<&String>, ty: String| {
        out.push(ArrayRuleViolation {
            unit: unit.to_owned(),
            function: name.to_owned(),
            kind,
            name: variable.cloned(),
            ty,
        });
    };
    for (_, local) in function.local_variables.iter() {
        if holds_array(module, local.ty) {
            push(
                ArrayRuleKind::Local,
                local.name.as_ref(),
                type_name(module, local.ty),
            );
        }
    }
    for argument in &function.arguments {
        let by_value = holds_array(module, argument.ty);
        let by_pointer = matches!(
            module.types[argument.ty].inner,
            TypeInner::Pointer { base, space: AddressSpace::Function } if holds_array(module, base)
        );
        if by_value || by_pointer {
            push(
                ArrayRuleKind::Argument,
                argument.name.as_ref(),
                type_name(module, argument.ty),
            );
        }
    }
    if let Some(result) = &function.result
        && holds_array(module, result.ty)
    {
        push(ArrayRuleKind::Result, None, type_name(module, result.ty));
    }
    let mut seen = BTreeSet::new();
    for (handle, _) in function.expressions.iter() {
        let resolution = &info[handle].ty;
        if inner_holds_array(module, resolution.inner_with(&module.types)) {
            let ty = resolution_name(module, resolution);
            if seen.insert(ty.clone()) {
                push(ArrayRuleKind::Value, None, ty);
            }
        }
    }
}

/// Every breach of the array rule in the WGSL unit `source`, named `unit`.
pub fn array_rule_violations(unit: &str, source: &str) -> Vec<ArrayRuleViolation> {
    let (module, info) = &*validated(unit, source);
    violations_of(unit, source, module, info)
}

/// Every breach of the array rule in the already validated unit `source`, named `unit`.
fn violations_of(
    unit: &str,
    source: &str,
    module: &Module,
    info: &ModuleInfo,
) -> Vec<ArrayRuleViolation> {
    let mut out = Vec::new();
    for (handle, function) in module.functions.iter() {
        let name = function.name.as_deref().unwrap_or("?");
        function_violations(unit, module, name, function, &info[handle], &mut out);
    }
    for (index, entry) in module.entry_points.iter().enumerate() {
        function_violations(
            unit,
            module,
            &entry.name,
            &entry.function,
            info.get_entry_point(index),
            &mut out,
        );
    }
    out.extend(uninitialised_vars(unit, source));
    out
}

/// The units `build.rs` generates, by file name, sorted.
#[cfg(feature = "gpu")]
fn generated_units() -> Vec<(String, String)> {
    let units: Vec<_> = crate::SHADER_UNIT_DIGESTS
        .iter()
        .map(|&(name, _)| {
            let path = std::path::Path::new(env!("OUT_DIR")).join(name);
            let text = std::fs::read_to_string(path).expect("a generated unit reads");
            (name.to_owned(), text)
        })
        .collect();
    assert!(units.len() > 30, "only {} generated units", units.len());
    units
}

#[cfg(not(feature = "gpu"))]
fn generated_units() -> Vec<(String, String)> {
    let units = crate::shader_fixtures::generated();
    assert!(units.len() > 30, "only {} generated units", units.len());
    units
        .iter()
        .map(|(name, source)| (name.clone(), source.clone()))
        .collect()
}

/// The standalone shaders and the units the library appends or concatenates without a builder.
fn standalone_units() -> Vec<(String, String)> {
    let mut units: Vec<(String, String)> = super::SHADERS
        .iter()
        .filter(|(name, _)| !name.ends_with(".generated.wgsl"))
        .map(|(name, text)| ((*name).to_owned(), (*text).to_owned()))
        .collect();
    let mut add = |name: &str, text: String| units.push((name.to_owned(), text));
    add(
        "reduce_xyz_resident.wgsl",
        include_str!("../shaders/reduce_xyz_resident.wgsl").to_owned(),
    );
    add(
        "adaptive_tile_error.wgsl",
        include_str!("../shaders/adaptive_tile_error.wgsl").to_owned(),
    );
    add(
        "optics_tables.wgsl + optics_tables_check.wgsl",
        format!(
            "{}\n{}",
            crate::optics::tables::OPTICS_TABLES_WGSL,
            include_str!("../shaders/transport_functions/optics_tables_check.wgsl")
        ),
    );
    add(
        "spectral_transport + tool_probe.wgsl",
        [
            super::SHADERS[0].1,
            include_str!("../shaders/tool_probe.wgsl"),
        ]
        .join("\n"),
    );
    add(
        "spectral_transport + nee_probe.wgsl",
        [
            super::SHADERS[0].1,
            include_str!("../shaders/nee_probe.wgsl"),
        ]
        .join("\n"),
    );
    add(
        "whitted + probe.wgsl",
        format!(
            "{}\n{}",
            shader_test_source!("whitted.generated.wgsl"),
            include_str!("../shaders/whitted/probe.wgsl")
        ),
    );
    add(
        "transport_functions + crystal_boundary_probe.wgsl",
        format!(
            "{}\n{}",
            shader_test_source!("transport_functions.generated.wgsl"),
            include_str!("../shaders/transport_functions/crystal_boundary_probe.wgsl")
        ),
    );
    units
}

/// The optics-table and live-pixel-list variants the frame builders compile: the megakernel, every
/// event wavefront kernel and `ew_generate`, and the path cache completion of the table variant.
#[cfg(feature = "gpu")]
fn table_and_live_units() -> Vec<(String, String)> {
    use crate::renderer::gpu::{
        event_wavefront::EwKernel,
        frame::{live_source, tables_source},
        path_cache::source,
    };

    let mut units = Vec::new();
    let mut add = |name: String, text: Option<&str>| {
        units.push((
            name.clone(),
            text.unwrap_or_else(|| panic!("{name} builds")).to_owned(),
        ));
    };
    add(
        "megakernel tables".to_owned(),
        tables_source::megakernel_tables_source(),
    );
    add(
        "live megakernel tables".to_owned(),
        tables_source::megakernel_live_tables_source(),
    );
    add(
        "live megakernel".to_owned(),
        live_source::megakernel_live_source(),
    );
    add(
        "live ew_generate tables".to_owned(),
        tables_source::event_wavefront_live_generate_tables_source(),
    );
    add(
        "live ew_generate".to_owned(),
        live_source::event_wavefront_live_generate_source(),
    );
    for kernel in EwKernel::ALL {
        add(
            format!("{} tables", kernel.entry_point()),
            tables_source::event_wavefront_tables_source(kernel),
        );
    }
    let completion = source::completion_variant(
        tables_source::megakernel_tables_source().expect("the table variant builds"),
    )
    .expect("the table variant's completion builds");
    units.push(("path cache completion tables".to_owned(), completion));
    units
}

/// The units the host builds at run time from the shipped text: the tray variants of the
/// megakernel, the path cache's phase B and completion units and the tray check kernels.
#[cfg(feature = "gpu")]
fn run_time_units() -> Vec<(String, String)> {
    use crate::renderer::gpu::{
        frame::{SHADER_SRC, material_class, tray_shadow_source},
        path_cache::source,
    };

    let mut units = Vec::new();
    let tray = material_class::TRAY_SHADOW | material_class::TRAY_MIRROR;
    for class in [
        0,
        material_class::OPTICS_TABLES,
        material_class::TRAY_SHADOW,
        material_class::TRAY_MIRROR,
        tray,
        tray | material_class::OPTICS_TABLES,
    ] {
        let plain = tray_shadow_source::megakernel_source_for(class).expect("anchors match");
        let label = if class == material_class::TRAY_SHADOW {
            "tray megakernel".to_owned()
        } else {
            format!("megakernel class {class}")
        };
        units.push((label, plain.into_owned()));
        let live = tray_shadow_source::megakernel_live_source_for(class).expect("anchors match");
        units.push((format!("live megakernel class {class}"), live.to_owned()));
    }
    units.push((
        "path cache phase B".to_owned(),
        source::phase_b_source().to_owned(),
    ));
    units.push((
        "path cache completion".to_owned(),
        source::completion_variant(SHADER_SRC).expect("the shipped unit builds"),
    ));
    units.extend(table_and_live_units());
    let lookup = tray_shadow_source::TRAY_SHADOW_WGSL
        .split("fn ts_environment(")
        .next()
        .expect("the lookup prefix");
    for (name, check) in [
        (
            "tray_shadow_check.wgsl",
            include_str!("../shaders/transport_functions/tray_shadow_check.wgsl"),
        ),
        (
            "tray_mirror_check.wgsl",
            include_str!("../shaders/transport_functions/tray_mirror_check.wgsl"),
        ),
    ] {
        units.push((name.to_owned(), format!("{lookup}\n{check}")));
    }
    units
}

/// Every unit the crate builds, as `(name, source)`.
pub fn scanned_units() -> &'static [(String, String)] {
    static UNITS: std::sync::LazyLock<Vec<(String, String)>> = std::sync::LazyLock::new(|| {
        let mut units = generated_units();
        units.extend(standalone_units());
        #[cfg(feature = "gpu")]
        units.extend(run_time_units());
        units
    });
    &UNITS
}

/// The unit list holds the generated units, the standalone shaders
/// and the run-time builds, so the global rule test has no unit it cannot see.
#[test]
fn the_scanned_units_hold_the_generated_the_standalone_and_the_run_time_units() {
    let units = scanned_units();
    let has = |name: &str| units.iter().any(|(unit, _)| unit == name);
    assert!(has("spectral_transport.generated.wgsl"));
    assert!(has("sorted_wavefront.generated.wgsl"));
    assert!(has("whitted.generated.wgsl"));
    assert!(has("reduce_xyz_resident.wgsl"));
    assert!(has("optics_tables.wgsl + optics_tables_check.wgsl"));
    #[cfg(feature = "gpu")]
    {
        assert!(has("path cache phase B"));
        assert!(has("path cache completion"));
        assert!(has("tray_shadow_check.wgsl"));
    }
}

/// The records that carry the per-bounce and per-ray state: none holds an array.
const ARRAY_FREE_RECORDS: [&str; 6] = [
    "IndexSetup",
    "BounceHit",
    "BouncePark",
    "BounceRay",
    "GeneratedRay",
    "RayConstants",
];

/// The variable names the index and direction arrays had as locals and parameters.
const FORMER_ARRAY_HOLDERS: [&str; 9] = [
    "entry_dirs",
    "scalar_dirs",
    "dirs",
    "raw_dirs",
    "idx",
    "h",
    "next_hit",
    "s",
    "park",
];

/// The private tables of the index setup and the hit record, with the lane count of the element
/// (1 = `f32`, 3 = `vec3<f32>`, 4 = `vec4<f32>`).
const INDEX_AND_HIT_TABLES: [(&str, u32); 10] = [
    ("IDX_N_EFF", 1),
    ("IDX_N_E_RAW", 1),
    ("IDX_N_BIAX_A", 1),
    ("IDX_N_BIAX_B", 1),
    ("IDX_N_ALPHA", 1),
    ("IDX_N_BETA", 1),
    ("IDX_N_GAMMA", 1),
    ("IDX_N_MEDIUM", 1),
    ("HIT_SPLIT_DIR", 4),
    ("EXIT_DIRS", 3),
];

/// Whether `ty` is an array of eight `f32` (`lanes` 1) or of eight float vectors of `lanes`.
fn is_float_table(module: &Module, ty: Handle<Type>, lanes: u32) -> bool {
    let TypeInner::Array {
        base,
        size: ArraySize::Constant(count),
        ..
    } = &module.types[ty].inner
    else {
        return false;
    };
    if u32::from(*count) != 8 {
        return false;
    }
    match &module.types[*base].inner {
        TypeInner::Scalar(scalar) => lanes == 1 && scalar.kind == ScalarKind::Float,
        TypeInner::Vector { size, scalar } => {
            scalar.kind == ScalarKind::Float && *size as u32 == lanes
        }
        _ => false,
    }
}

/// Checks all named records and their former array holders in one validated shader.
fn check_array_free_records(
    unit: &str,
    source: &str,
    module: &Module,
    found: &mut BTreeSet<String>,
) {
    for (_, ty) in module.types.iter() {
        if let TypeInner::Struct { members, .. } = &ty.inner
            && let Some(name) = ty.name.as_deref()
            && ARRAY_FREE_RECORDS.contains(&name)
        {
            found.insert(name.to_owned());
            for member in members {
                assert!(
                    !holds_array(module, member.ty),
                    "{unit}: {name} holds the array {:?}",
                    member.name
                );
            }
        }
    }
    for v in array_rule_violations(unit, source) {
        let by_form = matches!(
            v.kind,
            ArrayRuleKind::Local | ArrayRuleKind::Argument | ArrayRuleKind::Result
        );
        let record = ARRAY_FREE_RECORDS.iter().any(|r| v.ty.contains(r));
        let holder = v
            .name
            .as_deref()
            .is_some_and(|n| FORMER_ARRAY_HOLDERS.contains(&n));
        assert!(!(by_form && (record || holder)), "{v}");
    }
}

/// Asserts that `module` declares `narrow_compat` with two scalar parameters (the valid and the
/// hero-match masks): no pointer and no array.
fn assert_narrow_compat_takes_masks(unit: &str, module: &Module) {
    let (_, function) = module
        .functions
        .iter()
        .find(|(_, f)| f.name.as_deref() == Some("narrow_compat"))
        .unwrap_or_else(|| panic!("{unit}: the IR has no narrow_compat"));
    assert_eq!(
        function.arguments.len(),
        2,
        "{unit}: narrow_compat arguments"
    );
    for argument in &function.arguments {
        assert!(
            matches!(module.types[argument.ty].inner, TypeInner::Scalar(_)),
            "{unit}: narrow_compat takes {:?} of type {}",
            argument.name,
            type_name(module, argument.ty)
        );
    }
}

/// Index setup and hit record: `IndexSetup`, `BounceHit`, `BouncePark`, `BounceRay`,
/// `GeneratedRay` and `RayConstants` hold no array, no local, parameter or result of those records
/// or of the former direction arrays remains, the eight `IDX_` tables, `HIT_SPLIT_DIR` and
/// `EXIT_DIRS` are private globals with initialisers, `PARK_INDEX` is gone, `narrow_compat` takes
/// the two masks only, `bounce_index_setup` is the only writer of the `IDX_` tables (a parked
/// bounce keeps them), `transport_bounce_back` restores the scalar setup from `park` without a
/// new setup, and the hit record keeps its 240 bytes. A build that keeps `idx.n_eff_ch`
/// members or `split_dir` in `BounceHit` fails the record checks.
#[test]
fn the_index_setup_and_hit_record_hold_no_array() {
    use super::perf_pins::{body, code, has};

    let floor = "a[0] = 1.0; IDX_N_EFF[k] = 1.0; IDX_N_EFF[k] == 2.0; IDX_N_BETA[a[1]]  =x;";
    let tables: Vec<String> = index_table_writes(floor)
        .into_iter()
        .map(|(_, t)| t)
        .collect();
    assert_eq!(tables, ["IDX_N_EFF", "IDX_N_BETA"], "the write scanner");

    let mut found = BTreeSet::new();
    let mut megakernel_written = BTreeSet::new();
    let mut narrow_compat_units = 0usize;
    for (unit, source) in scanned_units() {
        let (module, _) = &*validated(unit, source);
        check_array_free_records(unit, source, module, &mut found);
        assert!(
            module
                .global_variables
                .iter()
                .all(|(_, g)| g.name.as_deref() != Some("PARK_INDEX")),
            "{unit} declares PARK_INDEX"
        );
        if module
            .functions
            .iter()
            .any(|(_, f)| f.name.as_deref() == Some("narrow_compat"))
        {
            narrow_compat_units += 1;
            assert_narrow_compat_takes_masks(unit, module);
        }
        let written = assert_index_tables_have_one_writer(unit, source);
        if unit == "spectral_transport.generated.wgsl" {
            megakernel_written = written;
            for (table, lanes) in INDEX_AND_HIT_TABLES {
                let (_, global) = module
                    .global_variables
                    .iter()
                    .find(|(_, g)| g.name.as_deref() == Some(table))
                    .unwrap_or_else(|| panic!("{unit} declares no {table}"));
                assert_eq!(global.space, AddressSpace::Private, "{table} space");
                assert!(global.init.is_some(), "{table} has no initialiser");
                assert!(is_float_table(module, global.ty, lanes), "{table} type");
            }
        }
    }
    assert_eq!(
        found.len(),
        ARRAY_FREE_RECORDS.len(),
        "records found: {found:?}"
    );
    assert!(narrow_compat_units > 0, "no unit declares narrow_compat");
    for (table, _) in INDEX_AND_HIT_TABLES {
        if table.starts_with("IDX_N_") {
            assert!(
                megakernel_written.contains(table),
                "bounce_index_setup does not write {table}"
            );
        }
    }

    let (_, megakernel) = scanned_units()
        .iter()
        .find(|(unit, _)| unit == "spectral_transport.generated.wgsl")
        .expect("the megakernel unit is scanned");
    let back = body(megakernel, "transport_bounce_back");
    assert!(
        !has(&back, "bounce_index_setup("),
        "the back half sets the index up again"
    );
    assert!(has(&back, "h.idx = park.idx;"));
    assert!(has(&back, "h.idx_valid = park.idx_valid;"));
    assert!(
        !code(megakernel).contains("split_dir"),
        "the hit record still names split_dir"
    );

    #[cfg(feature = "gpu")]
    assert_eq!(
        size_of::<crate::renderer::buffers::EwHit>(),
        240,
        "the hit record grew"
    );
}

#[cfg(all(not(target_arch = "wasm32"), feature = "gpu"))]
mod cli;
mod global;
mod ownership;
mod snippets;
mod tables;
